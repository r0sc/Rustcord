//! Auto idle and the push timeout, like the official client's. After the push timeout (1 min
//! unless changed) without input anywhere on the system (Windows `GetLastInputInfo`, macOS
//! CoreGraphics) my session goes away with one op 3 (`afk: true`, the status stays) so Discord
//! sends mobile pushes; after the idle timeout (10 min) an Online status becomes Idle with one
//! more; the first input restores Online with one more. Only my own presence changes (a status I
//! set myself, Idle or Invisible, only gets the away mark, never another status): never a
//! message, never a settings write, a no-op on Linux.
//! The two times are kept on this device in a file of their own (`auto-idle`); the CustomIdle
//! plugin's timeout, while the plugin is on, replaces the idle one (PLUGINS_NOTES S45).

use super::{Plugin, enabled, opt_int};
use crate::backend::{ChatCommand, Command, CommandSender};
use crate::model::UserStatus;
use crate::state::AppState;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How far away I am: the session is marked away (pushes go to the phone), or the status is Idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Away {
    /// Only the session is marked away; the status (the one named) stays.
    Afk(UserStatus),
    Idle,
}

/// While away: how far, and so what to undo.
static RESTORE: Mutex<Option<Away>> = Mutex::new(None);

/// How often an away session looks for the user's return (input in any app counts, and
/// nothing wakes a window that input doesn't reach).
const RETURN_POLL: Duration = Duration::from_secs(5);

/// The `watch_return` thread is running.
static WATCHING: AtomicBool = AtomicBool::new(false);

/// Minutes until Idle, and until pushes go to the phone; 0 = never. Defaults like the official client's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    pub idle: u32,
    pub push: u32,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self { idle: 10, push: 1 }
    }
}

/// The choices of the idle timeout (minutes, 0 = never) and of the push timeout.
pub const IDLE_CHOICES: [u32; 6] = [0, 5, 10, 15, 30, 60];
/// The push timeout's choices, 1 to 10 minutes (docs/SETTINGS_NOTES.md, Notifications).
pub const PUSH_CHOICES: [u32; 4] = [1, 2, 5, 10];

static TIMEOUTS: Mutex<Option<Timeouts>> = Mutex::new(None);

fn file() -> std::path::PathBuf {
    crate::config::paths().config_dir.join("auto-idle")
}

/// `idle push` in minutes, one line; anything else is the defaults.
fn parse(text: &str) -> Timeouts {
    let mut it = text.split_whitespace().map(str::parse::<u32>);
    match (it.next(), it.next()) {
        (Some(Ok(idle)), Some(Ok(push))) if IDLE_CHOICES.contains(&idle) && PUSH_CHOICES.contains(&push) => Timeouts { idle, push },
        _ => Timeouts::default(),
    }
}

/// The times in use: read from the file once per run, then what `set_timeouts` set.
pub fn timeouts() -> Timeouts {
    let mut t = TIMEOUTS.lock().unwrap_or_else(|e| e.into_inner());
    *t.get_or_insert_with(|| std::fs::read_to_string(file()).map(|s| parse(&s)).unwrap_or_default())
}

/// Sets the times for this run and saves them.
pub fn set_timeouts(t: Timeouts) -> Result<(), String> {
    *TIMEOUTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
    crate::config::write_atomic(&file(), format!("{} {}\n", t.idle, t.push).as_bytes())
}

/// The idle and push times in force (None = off). The plugin's own timeout replaces the idle
/// one while it is on; a push time that is not before the idle one never gets its turn.
fn limits_of(t: Timeouts, plugin_idle: Option<u32>) -> (Option<Duration>, Option<Duration>) {
    let mins = |m: u32| (m > 0).then(|| Duration::from_secs(u64::from(m) * 60));
    let idle = mins(plugin_idle.unwrap_or(t.idle));
    (idle, mins(t.push).filter(|p| idle.is_none_or(|i| *p < i)))
}

fn limits() -> (Option<Duration>, Option<Duration>) {
    let plugin = enabled(Plugin::CustomIdle).then(|| opt_int(Plugin::CustomIdle, "idleTimeout").clamp(0, 60) as u32);
    limits_of(timeouts(), plugin)
}

/// Called from `App::logic` (also while minimized) on the main screen.
pub fn logic(ctx: &egui::Context, state: &AppState, cmd: &CommandSender) {
    let (idle_t, push_t) = limits();
    let mut restore = RESTORE.lock().unwrap_or_else(|e| e.into_inner());
    if idle_t.is_none() && push_t.is_none() && restore.is_none() {
        return;
    }
    let Some(idle) = system_idle() else { return };
    if state.conn != crate::backend::ConnState::Connected {
        return;
    }
    if let Some((status, afk)) = step(&mut restore, state.chat.my_status, idle, idle_t, push_t) {
        cmd.send(Command::Chat(ChatCommand::SetStatus { status, afk }));
    }
    let soonest = [idle_t, push_t].into_iter().flatten().min();
    if let (Some(_), Some(t)) = (*restore, soonest) {
        watch_return(ctx, t);
    }
    if let Some(wait) = next_wake(*restore, state.chat.my_status, idle, idle_t, push_t) {
        ctx.request_repaint_after(wait);
    }
}

/// When the UI must look again for a move that no input will bring: the next time still ahead
/// that can change something (while nothing is sent yet, the push and the idle time; after the
/// push stage from Online, only the idle one).
fn next_wake(restore: Option<Away>, status: Option<UserStatus>, idle: Duration, idle_t: Option<Duration>, push_t: Option<Duration>) -> Option<Duration> {
    let times = match restore {
        None if can_push(status) => [idle_t, push_t],
        Some(Away::Afk(UserStatus::Online)) if status == Some(UserStatus::Online) => [idle_t, None],
        _ => return None,
    };
    times.into_iter().flatten().filter(|t| *t > idle).min().map(|next| next - idle + Duration::from_secs(1))
}

/// The session may be marked away (pushes go to the phone) whatever of these my status is.
fn can_push(status: Option<UserStatus>) -> bool {
    matches!(status, Some(UserStatus::Online | UserStatus::Idle | UserStatus::Invisible))
}

/// While away: polls the system idle time off the UI thread and wakes the UI only once input
/// was seen (a 5 s repaint would run a full UI pass for as long as the user is away).
fn watch_return(ctx: &egui::Context, timeout: Duration) {
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    let woken = ctx.clone();
    let watch = move || {
        loop {
            std::thread::sleep(RETURN_POLL);
            let ended = RESTORE.lock().unwrap_or_else(|e| e.into_inner()).is_none();
            let back = !ended && system_idle().is_none_or(|idle| idle < timeout);
            if ended || back {
                // Before the wake-up, so the frame it brings may start the next watcher.
                WATCHING.store(false, Ordering::Relaxed);
                if back {
                    woken.request_repaint_of(egui::ViewportId::ROOT);
                }
                return;
            }
        }
    };
    if std::thread::Builder::new().name("idle-return".into()).spawn(watch).is_err() {
        WATCHING.store(false, Ordering::Relaxed);
        ctx.request_repaint_after(RETURN_POLL);
    }
}

/// One check: the op 3 (status, afk) to send, if this is a transition. A time of None is off
/// (an away state still in force is ended).
fn step(restore: &mut Option<Away>, status: Option<UserStatus>, idle: Duration, idle_t: Option<Duration>, push_t: Option<Duration>) -> Option<(UserStatus, bool)> {
    let reached = |t: Option<Duration>| t.is_some_and(|t| idle >= t);
    let want = if reached(idle_t) {
        Some(Away::Idle)
    } else if reached(push_t) {
        Some(Away::Afk(UserStatus::Online))
    } else {
        None
    };
    match (*restore, want, status) {
        // Idle only from Online.
        (None, Some(level), Some(UserStatus::Online)) => {
            *restore = Some(level);
            Some((if level == Away::Idle { UserStatus::Idle } else { UserStatus::Online }, true))
        }
        // From a status I set (Idle, Invisible) only the session is marked away, the status stays.
        (None, Some(_), Some(s)) if can_push(Some(s)) => {
            *restore = Some(Away::Afk(s));
            Some((s, true))
        }
        (Some(Away::Afk(UserStatus::Online)), Some(Away::Idle), Some(UserStatus::Online)) => {
            *restore = Some(Away::Idle);
            Some((UserStatus::Idle, true))
        }
        // Back (or the times were switched off): as before, unless the user picked another
        // status meanwhile (the echo of my op 3 may not have arrived yet: still the old one then).
        (Some(level), None, _) => {
            *restore = None;
            match level {
                Away::Idle => (status == Some(UserStatus::Idle)).then_some((UserStatus::Online, false)),
                Away::Afk(s) => (status == Some(s)).then_some((s, false)),
            }
        }
        _ => None,
    }
}

#[cfg(windows)]
fn system_idle() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: plain Win32 calls; `info` is a correctly sized out struct.
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return None;
    }
    // SAFETY: no arguments; both tick counts wrap after ~49.7 days together.
    let now = unsafe { GetTickCount() };
    Some(Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime))))
}

/// Seconds since any input (keyboard, mouse) in the HID system state.
#[cfg(target_os = "macos")]
fn system_idle() -> Option<Duration> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    // SAFETY: a pure query; 1 = kCGEventSourceStateHIDSystemState, !0 = any input event type.
    let secs = unsafe { CGEventSourceSecondsSinceLastEventType(1, u32::MAX) };
    Duration::try_from_secs_f64(secs).ok()
}

// shortcut: no idle time on Linux (X11 would need the screensaver extension); add it with x11rb.
#[cfg(not(any(windows, target_os = "macos")))]
fn system_idle() -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use UserStatus::*;

    const MIN: Duration = Duration::from_secs(60);
    fn mins(m: u32) -> Option<Duration> {
        Some(MIN * m)
    }

    #[test]
    fn idle_and_push_transitions() {
        let (i, p) = (mins(10), mins(5));
        let mut r = None;
        // Active, or not online: nothing.
        assert_eq!(step(&mut r, Some(Online), 4 * MIN, i, p), None);
        assert_eq!(step(&mut r, Some(Dnd), 11 * MIN, i, p), None);
        assert_eq!(step(&mut r, Some(Online), 11 * MIN, None, None), None);
        // Five minutes: marked away, still Online (pushes go to the phone), once.
        assert_eq!(step(&mut r, Some(Online), 5 * MIN, i, p), Some((Online, true)));
        assert_eq!(step(&mut r, Some(Online), 7 * MIN, i, p), None);
        // Ten: Idle, once.
        assert_eq!(step(&mut r, Some(Online), 10 * MIN, i, p), Some((Idle, true)));
        assert_eq!(step(&mut r, Some(Idle), 30 * MIN, i, p), None);
        // Input: one Online, not away.
        assert_eq!(step(&mut r, Some(Idle), Duration::ZERO, i, p), Some((Online, false)));
        assert_eq!(step(&mut r, Some(Online), Duration::ZERO, i, p), None);
        // Back after only the push stage: Online, not away.
        assert_eq!(step(&mut r, Some(Online), 6 * MIN, i, p), Some((Online, true)));
        assert_eq!(step(&mut r, Some(Online), Duration::ZERO, i, p), Some((Online, false)));
        // A long absence in one go skips the push stage.
        assert_eq!(step(&mut r, Some(Online), 40 * MIN, i, p), Some((Idle, true)));
        // The user picked Do Not Disturb while away: kept.
        assert_eq!(step(&mut r, Some(Dnd), Duration::ZERO, i, p), None);
        assert_eq!(r, None);
        // Never idle, but still the push time.
        assert_eq!(step(&mut r, Some(Online), 60 * MIN, None, p), Some((Online, true)));
        // Switched off while away: back online.
        assert_eq!(step(&mut r, Some(Online), 20 * MIN, None, None), Some((Online, false)));
        assert_eq!(step(&mut r, Some(Online), 10 * MIN, i, None), Some((Idle, true)));
        assert_eq!(step(&mut r, Some(Idle), 20 * MIN, None, None), Some((Online, false)));
    }

    #[test]
    fn a_status_i_set_myself_gets_the_away_mark_only() {
        let (i, p) = (mins(10), mins(5));
        for s in [Idle, Invisible] {
            let mut r = None;
            assert_eq!(step(&mut r, Some(s), 5 * MIN, i, p), Some((s, true)));
            assert_eq!(step(&mut r, Some(s), 12 * MIN, i, p), None);
            assert_eq!(step(&mut r, Some(s), Duration::ZERO, i, p), Some((s, false)));
            assert_eq!(r, None);
        }
        // Do Not Disturb never.
        assert_eq!(step(&mut None, Some(Dnd), 30 * MIN, i, p), None);
    }

    #[test]
    fn the_idle_time_is_scheduled_after_the_push_stage() {
        let (i, p) = (mins(10), mins(5));
        let s = Duration::from_secs(1);
        // Nothing sent yet: the push time, then (once past) the idle one.
        assert_eq!(next_wake(None, Some(Online), MIN, i, p), Some(4 * MIN + s));
        assert_eq!(next_wake(None, Some(Online), 6 * MIN, i, p), Some(4 * MIN + s));
        // Marked away from Online: the idle time, which no input will bring.
        assert_eq!(next_wake(Some(Away::Afk(Online)), Some(Online), 5 * MIN, i, p), Some(5 * MIN + s));
        // Nothing left ahead, or nothing to move.
        assert_eq!(next_wake(Some(Away::Afk(Online)), Some(Online), 11 * MIN, i, p), None);
        assert_eq!(next_wake(Some(Away::Afk(Idle)), Some(Idle), 5 * MIN, i, p), None);
        assert_eq!(next_wake(None, Some(Dnd), MIN, i, p), None);
    }

    #[test]
    fn the_times_come_from_one_line_and_a_late_push_time_is_dropped() {
        assert_eq!(parse("15 2\n"), Timeouts { idle: 15, push: 2 });
        assert_eq!(parse("0 10"), Timeouts { idle: 0, push: 10 });
        for bad in ["", "x y", "7 5", "10 0", "10"] {
            assert_eq!(parse(bad), Timeouts::default(), "{bad:?}");
        }
        // The push time must come before the idle one; the plugin's timeout replaces the idle one.
        assert_eq!(limits_of(Timeouts { idle: 5, push: 10 }, None), (mins(5), None));
        assert_eq!(limits_of(Timeouts { idle: 10, push: 5 }, None), (mins(10), mins(5)));
        assert_eq!(limits_of(Timeouts { idle: 10, push: 5 }, Some(0)), (None, mins(5)));
        assert_eq!(limits_of(Timeouts { idle: 10, push: 5 }, Some(3)), (mins(3), None));
    }
}
