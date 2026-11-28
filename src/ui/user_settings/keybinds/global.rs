//! Keybinds that work while another app is in front (Windows). Only the keys the user has bound
//! AND switched to "Background" on the Keybinds page are registered (`RegisterHotKey`, the OS's
//! own hotkey list: no keyboard hook, nothing that sees other keys), only while Rustcord runs and
//! the app lock is open, and never while a shortcut is being recorded. A press reaches the window's
//! `logic` through `take` (and wakes it, also from the tray). The key then belongs to Rustcord
//! system-wide, so a combination another app already holds is reported (`failed`) and keeps
//! working only while Rustcord is in front, like on the other systems: Linux and macOS have no
//! hotkey API that needs no extra permission or crate, their keybinds stay window-only.
//! OWNERSHIP: user-settings engineer.

use super::Bind;
use crate::config::Settings;
use std::sync::{Mutex, PoisonError};

/// The binds that may work in the background: the ones that act on the call.
pub(in crate::ui) fn can_be_global(b: Bind) -> bool {
    cfg!(windows) && matches!(b, Bind::ToggleMute | Bind::ToggleDeafen | Bind::ToggleVad | Bind::Disconnect | Bind::JoinVoice)
}

/// `Settings::keybinds` entry of a bind's Background switch ("1" = on).
fn flag(b: Bind) -> String {
    format!("{}.global", b.name())
}

pub(in crate::ui) fn is_global(s: &Settings, b: Bind) -> bool {
    can_be_global(b) && s.keybinds.get(&flag(b)).is_some_and(|v| v == "1")
}

pub(in crate::ui) fn set_global(s: &mut Settings, b: Bind, on: bool) {
    if on {
        s.keybinds.insert(flag(b), "1".into());
    } else {
        s.keybinds.remove(&flag(b));
    }
}

/// One registered combination: modifier flags (`MOD_*`) and a virtual-key code.
type Combo = (Bind, u32, u32);

#[derive(Default)]
struct Shared {
    /// What should be registered.
    wanted: Vec<Combo>,
    /// Presses not yet taken.
    pressed: Vec<Bind>,
    /// Binds the OS refused (another app holds the combination).
    failed: Vec<Bind>,
    #[cfg(windows)]
    thread: Option<u32>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { wanted: Vec::new(), pressed: Vec::new(), failed: Vec::new(), #[cfg(windows)] thread: None });

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the settings ask to register now: nothing while locked or recording.
fn wanted(s: &Settings, paused: bool) -> Vec<Combo> {
    if paused {
        return Vec::new();
    }
    Bind::ALL.into_iter().filter(|&b| is_global(s, b)).filter_map(|b| super::shortcut(s, b).and_then(|k| combo(b, &k))).collect()
}

/// Every pass of the window's `logic`: registers what the settings want, once it changed.
pub(in crate::ui) fn sync(ctx: &egui::Context, s: &Settings, paused: bool) {
    let wanted = wanted(s, paused);
    if shared().wanted != wanted {
        apply(ctx, wanted);
    }
}

/// The global presses since the last call.
pub(in crate::ui) fn take() -> Vec<Bind> {
    std::mem::take(&mut shared().pressed)
}

/// The OS refused this bind's combination (another app holds it).
pub(in crate::ui) fn failed(b: Bind) -> bool {
    shared().failed.contains(&b)
}

#[cfg(not(windows))]
fn combo(_: Bind, _: &egui::KeyboardShortcut) -> Option<Combo> {
    None
}

/// Push to mute: the key and modifiers `voice::audio::set_mute_chord` watches. Linux, macOS: only the
/// modifiers matter (the window reports the key, `set_mute_held`), so any key code will do.
#[cfg(not(windows))]
pub(in crate::ui) fn chord(k: &egui::KeyboardShortcut) -> Option<(u16, u8)> {
    Some((0xFF, chord_mods(k)))
}

#[cfg(not(windows))]
fn apply(_: &egui::Context, wanted: Vec<Combo>) {
    shared().wanted = wanted;
}

#[cfg(windows)]
use win::{apply, combo};
#[cfg(windows)]
pub(in crate::ui) use win::chord;

/// The `voice::audio::CHORD_*` bits of a shortcut's modifiers.
fn chord_mods(k: &egui::KeyboardShortcut) -> u8 {
    use crate::voice::audio::{CHORD_ALT, CHORD_CTRL, CHORD_SHIFT};
    let m = k.modifiers;
    [(m.ctrl || m.command, CHORD_CTRL), (m.shift, CHORD_SHIFT), (m.alt, CHORD_ALT)].into_iter().filter(|c| c.0).fold(0, |a, c| a | c.1)
}

#[cfg(windows)]
mod win {
    use super::{Bind, Combo, shared};
    use egui::{Key, KeyboardShortcut};
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_USER};

    /// The thread applies `Shared::wanted`.
    const APPLY: u32 = WM_APP + 1;

    /// Windows virtual-key code of an egui key (letters, digits, F1-F24, navigation, US punctuation).
    fn vk(key: Key) -> Option<u32> {
        use Key::*;
        let (k, between) = (key as u32, |a: Key, b: Key| (a as u32..=b as u32).contains(&(key as u32)));
        Some(match key {
            _ if between(A, Z) => 0x41 + k - A as u32,
            _ if between(Num0, Num9) => 0x30 + k - Num0 as u32,
            _ if between(F1, F24) => 0x70 + k - F1 as u32,
            Space => 0x20,
            Tab => 0x09,
            Backspace => 0x08,
            Enter => 0x0D,
            Insert => 0x2D,
            Delete => 0x2E,
            Home => 0x24,
            End => 0x23,
            PageUp => 0x21,
            PageDown => 0x22,
            ArrowLeft => 0x25,
            ArrowUp => 0x26,
            ArrowRight => 0x27,
            ArrowDown => 0x28,
            Backtick => 0xC0,
            Minus => 0xBD,
            Equals => 0xBB,
            OpenBracket => 0xDB,
            CloseBracket => 0xDD,
            Backslash => 0xDC,
            Semicolon => 0xBA,
            Quote => 0xDE,
            Comma => 0xBC,
            Period => 0xBE,
            Slash => 0xBF,
            _ => return None,
        })
    }

    /// Push to mute: the virtual-key code of the shortcut's key and its modifier bits.
    pub(in crate::ui) fn chord(k: &KeyboardShortcut) -> Option<(u16, u8)> {
        Some((vk(k.logical_key)? as u16, super::chord_mods(k)))
    }

    /// A global hotkey needs a modifier: a bare letter would swallow typing everywhere.
    pub(super) fn combo(b: Bind, k: &KeyboardShortcut) -> Option<Combo> {
        let m = k.modifiers;
        let mods = [(m.ctrl || m.command, MOD_CONTROL), (m.shift, MOD_SHIFT), (m.alt, MOD_ALT)].into_iter().filter(|c| c.0).fold(0, |a, c| a | c.1);
        (mods != 0).then(|| vk(k.logical_key).map(|v| (b, mods | MOD_NOREPEAT, v))).flatten()
    }

    /// Records what is wanted and has the hotkey thread (started on first use) register it.
    pub(super) fn apply(ctx: &egui::Context, wanted: Vec<Combo>) {
        let empty = wanted.is_empty();
        shared().wanted = wanted;
        let thread = shared().thread;
        let thread = match thread {
            Some(t) => t,
            // Nothing wanted and no thread yet: nothing to do.
            None if empty => return,
            None => match spawn(ctx.clone()) {
                Some(t) => t,
                None => return,
            },
        };
        // SAFETY: a plain thread message to our own hotkey thread; it only reads `Shared::wanted`.
        unsafe { PostThreadMessageW(thread, APPLY, 0, 0) };
    }

    fn spawn(ctx: egui::Context) -> Option<u32> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("rustcord-hotkeys".into()).spawn(move || run(ctx, &tx)).ok()?;
        let id = rx.recv_timeout(std::time::Duration::from_secs(2)).ok()?;
        shared().thread = Some(id);
        Some(id)
    }

    /// The hotkey thread: its own message queue, `RegisterHotKey` without a window (the thread's
    /// queue gets WM_HOTKEY), blocked in `GetMessageW` between presses.
    fn run(ctx: egui::Context, ready: &std::sync::mpsc::Sender<u32>) {
        let mut msg = MSG::default();
        // SAFETY: the first PeekMessage makes this thread's queue, so thread messages posted after
        // `ready` arrive; the registered ids are only used on this thread.
        unsafe {
            PeekMessageW(&mut msg, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
            let _ = ready.send(GetCurrentThreadId());
            let mut registered: Vec<Bind> = Vec::new();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                match msg.message {
                    WM_HOTKEY => {
                        if let Some(&b) = registered.get(msg.wParam.wrapping_sub(1)) {
                            shared().pressed.push(b);
                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                    }
                    APPLY => {
                        for i in 0..registered.len() {
                            UnregisterHotKey(null_mut(), i as i32 + 1);
                        }
                        let wanted = shared().wanted.clone();
                        let mut failed = Vec::new();
                        registered = wanted.iter().map(|c| c.0).collect();
                        for (i, &(b, mods, key)) in wanted.iter().enumerate() {
                            if RegisterHotKey(null_mut(), i as i32 + 1, mods, key) == 0 {
                                failed.push(b);
                            }
                        }
                        shared().failed = failed;
                    }
                    _ => {}
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn thread_id() -> Option<u32> {
        shared().thread
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use egui::{Key, KeyboardShortcut, Modifiers};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_HOTKEY};

    #[test]
    fn a_global_key_needs_a_modifier_and_a_known_key() {
        let k = |m, key| combo(Bind::ToggleMute, &KeyboardShortcut::new(m, key));
        assert_eq!(k(Modifiers::COMMAND | Modifiers::SHIFT, Key::M), Some((Bind::ToggleMute, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 0x4D)));
        assert_eq!(k(Modifiers::NONE, Key::M), None, "a bare key would swallow typing in every app");
        assert_eq!(k(Modifiers::ALT, Key::F24), Some((Bind::ToggleMute, 1 | MOD_NOREPEAT, 0x87)));
        assert_eq!(k(Modifiers::COMMAND, Key::Escape), None, "no virtual key known");
    }

    #[test]
    fn only_bound_and_switched_on_binds_are_registered_and_never_while_paused() {
        let mut s = Settings::default();
        assert!(wanted(&s, false).is_empty(), "the defaults stay inside the window");
        set_global(&mut s, Bind::ToggleMute, true);
        assert_eq!(wanted(&s, false).len(), 1);
        assert!(wanted(&s, true).is_empty(), "locked or recording");
        s.keybinds.insert("toggle_mute".into(), String::new());
        assert!(wanted(&s, false).is_empty(), "switched on but unbound");
        s.keybinds.insert("toggle_mute".into(), "Ctrl+Alt+Shift+F24".into());
        set_global(&mut s, Bind::ToggleDeafen, true);
        s.keybinds.insert("toggle_deafen".into(), "Ctrl+Alt+Shift+F24".into());
        assert_eq!(wanted(&s, false).len(), 2);
        set_global(&mut s, Bind::ToggleDeafen, false);
        assert_eq!(wanted(&s, false).len(), 1);
        assert!(!is_global(&s, Bind::Inbox), "only call keys can work in the background");
    }

    /// The hotkey thread against the real OS list: the same combination twice, so the second
    /// is refused whatever else runs here; a WM_HOTKEY posted to the thread (no key is pressed,
    /// nothing is injected) arrives as a press.
    #[test]
    fn the_hotkey_thread_registers_reports_a_refusal_and_delivers_a_press() {
        let ctx = egui::Context::default();
        let combo = (MOD_CONTROL | MOD_SHIFT | 1 | MOD_NOREPEAT, 0x87);
        apply(&ctx, vec![(Bind::ToggleMute, combo.0, combo.1), (Bind::ToggleDeafen, combo.0, combo.1)]);
        let wait = |ok: &dyn Fn() -> bool| (0..200).any(|_| ok() || { std::thread::sleep(std::time::Duration::from_millis(10)); false });
        assert!(wait(&|| failed(Bind::ToggleDeafen)), "the same combination twice: the second is refused");
        let thread = win::thread_id().expect("started");
        // SAFETY: a thread message to our own hotkey thread, as the OS posts for a registered hotkey (id 1 = first bind).
        unsafe { PostThreadMessageW(thread, WM_HOTKEY, 1, 0) };
        assert!(wait(&|| !shared().pressed.is_empty()));
        assert_eq!(take(), [Bind::ToggleMute]);
        assert!(take().is_empty());
        apply(&ctx, Vec::new());
        assert!(wait(&|| !failed(Bind::ToggleDeafen)), "nothing wanted: everything unregistered");
    }
}
