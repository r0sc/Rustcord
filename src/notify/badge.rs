//! Notifications > Enable unread message badge: the count of unread direct messages and
//! mentions on the app's taskbar button (Windows overlay icon, plus the tray tooltip), Dock tile
//! (macOS) or launcher entry (Linux, the Unity LauncherEntry signal that docks and shells read).
//! The OS is told only when the count changes; nothing polls.

use crate::config::Settings;
use crate::state::AppState;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The badge's "something unread, nothing addressed to me": a plain dot instead of a number.
pub const DOT: u32 = u32::MAX;

/// Unread direct messages (a mention counts as many as it has) plus mentions in servers; the
/// message requests box is not counted, as on the Home badge. Unread server channels without
/// a mention are the `DOT`.
pub fn total(state: &AppState) -> u32 {
    let unread = state.guild_unreads();
    let servers: u32 = unread.values().map(|(_, mentions)| *mentions).sum();
    let dms: u32 = state
        .dm_order
        .iter()
        .filter(|&&id| !state.is_message_request(id))
        .map(|&id| match state.mention_count(id) {
            0 => u32::from(state.is_unread(id)),
            n => n,
        })
        .sum();
    match servers.saturating_add(dms) {
        0 if unread.iter().any(|(g, (any, _))| *any && !crate::spaces::quiet(state.quiet_scope.as_deref(), Some(*g), false)) => DOT,
        n => n,
    }
}

/// What the badge says: nothing for 0, the number up to 9, then "9+" (the icon is 16 px).
pub fn text(count: u32) -> String {
    match count {
        0 | DOT => String::new(),
        1..=9 => count.to_string(),
        _ => "9+".into(),
    }
}

/// What a screen reader hears: the whole number.
#[cfg_attr(not(windows), allow(dead_code, reason = "only the Windows overlay and tray tooltip read it"))]
pub fn description(count: u32) -> String {
    match count {
        1 => "1 unread".into(),
        DOT => "Unread messages".into(),
        _ => format!("{count} unread"),
    }
}

/// 3 x 5 glyphs of the digits and the plus, one row per entry, bit 2 = left.
const GLYPHS: [[u8; 5]; 11] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
    [0, 2, 7, 2, 0],
];

pub const SIDE: usize = 32;
const RED: [u8; 3] = [214, 40, 57];

/// The badge as a 32 x 32 BGRA bitmap (straight alpha): a red disc with the count in white.
pub fn bitmap(count: u32) -> Vec<u8> {
    let label = text(count);
    let glyphs: Vec<usize> = label.bytes().map(|b| if b == b'+' { 10 } else { usize::from(b - b'0') }).collect();
    let mut px = vec![0u8; SIDE * SIDE * 4];
    if count == 0 {
        return px;
    }
    // The dot is a smaller disc without glyphs.
    let radius = if glyphs.is_empty() { SIDE as f32 / 3.2 } else { SIDE as f32 / 2.0 };
    // One digit: 4 px per dot; "9+": 3 px, so both fit the disc.
    let scale = if glyphs.len() > 1 { 3 } else { 4 };
    let width = (glyphs.len() * 4).saturating_sub(1) * scale;
    let (left, top) = ((SIDE - width) / 2, (SIDE - 5 * scale) / 2);
    let mid = (SIDE as f32 - 1.0) / 2.0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let dist = ((x as f32 - mid).powi(2) + (y as f32 - mid).powi(2)).sqrt();
            let alpha = (radius - dist).clamp(0.0, 1.0);
            let white = x >= left && y >= top && y < top + 5 * scale && {
                let (gx, gy) = ((x - left) / scale, (y - top) / scale);
                // Glyphs are 3 wide with one blank column between them.
                gx % 4 < 3 && gx / 4 < glyphs.len() && (GLYPHS[glyphs[gx / 4]][gy] >> (2 - gx % 4)) & 1 == 1
            };
            let rgb = if white { [255, 255, 255] } else { RED };
            let o = (y * SIDE + x) * 4;
            px[o..o + 4].copy_from_slice(&[rgb[2], rgb[1], rgb[0], (alpha * 255.0) as u8]);
        }
    }
    px
}

/// Each frame (`App::logic`): the badge as the setting and the state want it now. The OS is
/// called once per change; a call that could not be made yet (no taskbar button, no bus) is
/// made again on a later frame.
pub fn sync(state: &AppState, settings: &Settings) {
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    let want = if settings.unread_badge { total(state) } else { 0 };
    if want == SHOWN.load(Relaxed) {
        return;
    }
    // Offline test hook: the bitmap as a PNG.
    if crate::config::offline_mode()
        && let Some(path) = std::env::var_os("RUSTCORD_BADGE_PNG")
    {
        let _ = image::save_buffer(path, &bitmap_rgba(want), SIDE as u32, SIDE as u32, image::ColorType::Rgba8);
    }
    if apply(want) {
        SHOWN.store(want, Relaxed);
    }
}

/// `bitmap` as RGBA, for the PNG hook.
fn bitmap_rgba(count: u32) -> Vec<u8> {
    let mut px = bitmap(count);
    px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    px
}

#[cfg(windows)]
fn apply(count: u32) -> bool {
    // The tray is told once per change; only the overlay is retried while the window is hidden.
    static TRAY: AtomicU32 = AtomicU32::new(0);
    if TRAY.swap(count, Relaxed) != count {
        super::imp::set_unread(count);
    }
    win::overlay(count)
}

#[cfg(windows)]
mod win {
    use super::{SIDE, bitmap, description};
    use std::cell::RefCell;
    use std::ptr::null_mut;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
    use windows::core::PCWSTR;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, EnumThreadWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, ICONINFO, IsWindowVisible, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    thread_local! {
        static LIST: RefCell<Option<ITaskbarList3>> = const { RefCell::new(None) };
    }

    /// The main window: this thread's visible top-level window with a taskbar button (the overlay
    /// panes are tool windows, the tray's window lives on its own thread).
    fn main_window() -> Option<HWND> {
        unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> i32 {
            // SAFETY: plain queries on a window of this thread; `found` is the slot below.
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() && style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 {
                    *(found as *mut HWND) = hwnd;
                    return 0;
                }
            }
            1
        }
        let mut found: HWND = null_mut();
        // SAFETY: the callback runs inside this call and only writes `found`.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), (&raw mut found) as LPARAM) };
        (!found.is_null()).then_some(found)
    }

    /// The overlay icon of the taskbar button (none for 0). False when there is no button yet.
    pub fn overlay(count: u32) -> bool {
        let Some(hwnd) = main_window() else { return false };
        LIST.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                // SAFETY: COM on the UI thread; winit has usually started it already (the call then reports so).
                let list = unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                };
                *slot = list.ok();
            }
            let Some(list) = slot.as_ref() else { return false };
            let icon = if count == 0 { null_mut() } else { make_icon(count) };
            let text: Vec<u16> = description(count).encode_utf16().chain(Some(0)).collect();
            let desc = if count == 0 { PCWSTR::null() } else { PCWSTR(text.as_ptr()) };
            // SAFETY: a window of this thread and an icon made above; the shell copies the icon.
            let ok = unsafe { list.SetOverlayIcon(windows::Win32::Foundation::HWND(hwnd), windows::Win32::UI::WindowsAndMessaging::HICON(icon), desc) }.is_ok();
            if !icon.is_null() {
                // SAFETY: made by `make_icon`, destroyed once.
                unsafe { DestroyIcon(icon) };
            }
            ok
        })
    }

    fn make_icon(count: u32) -> *mut core::ffi::c_void {
        let color = bitmap(count);
        // SAFETY: `color` holds SIDE x SIDE x 4 bytes; the bitmaps are freed once the icon owns copies.
        unsafe {
            let hbm_color = CreateBitmap(SIDE as i32, SIDE as i32, 1, 32, color.as_ptr().cast());
            let hbm_mask = CreateBitmap(SIDE as i32, SIDE as i32, 1, 1, [0u8; SIDE / 8 * SIDE].as_ptr().cast());
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: hbm_mask, hbmColor: hbm_color };
            let icon = CreateIconIndirect(&info);
            DeleteObject(hbm_color);
            DeleteObject(hbm_mask);
            icon
        }
    }
}

#[cfg(target_os = "macos")]
fn apply(count: u32) -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{MainThreadMarker, msg_send};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    // The UI thread is the main thread here; anywhere else the tile cannot be touched.
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let app = NSApplication::sharedApplication(mtm);
    // shortcut: `dockTile` / `setBadgeLabel:` by message, so objc2-app-kit's NSDockTile feature stays off.
    // SAFETY: both are plain NSApplication / NSDockTile messages; the label is nil to clear.
    unsafe {
        let tile: Option<&AnyObject> = msg_send![&*app, dockTile];
        let Some(tile) = tile else { return false };
        let text = match count {
            0 => None,
            super::badge::DOT => Some("•".to_owned()),
            1..=99 => Some(count.to_string()),
            _ => Some("99+".to_owned()),
        };
        let label = text.map(|t| NSString::from_str(&t));
        let _: () = msg_send![tile, setBadgeLabel: label.as_deref()];
    }
    true
}

#[cfg(target_os = "linux")]
fn apply(count: u32) -> bool {
    use std::collections::HashMap;
    use zbus::zvariant::Value;
    let Some(conn) = super::linux::bus() else { return false };
    let props = HashMap::from([("count", Value::from(i64::from(if count == DOT { 0 } else { count }))), ("count-visible", Value::from(count > 0 && count != DOT))]);
    // The launcher entry of the .desktop file (assets/linux/rustcord.desktop).
    conn.emit_signal(None::<&str>, "/com/rustcord/launcher", "com.canonical.Unity.LauncherEntry", "Update", &("application://rustcord.desktop", props)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_is_the_number_then_nine_plus() {
        assert_eq!([text(0), text(1), text(9), text(10), text(500), text(DOT)], ["", "1", "9", "9+", "9+", ""]);
        assert_eq!([description(1), description(12), description(DOT)], ["1 unread", "12 unread", "Unread messages"]);
    }

    #[test]
    fn the_icon_is_a_red_disc_with_white_digits() {
        let at = |px: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&px[(y * SIDE + x) * 4..][..4]).unwrap();
        assert!(bitmap(0).iter().all(|&b| b == 0), "nothing to show: empty");
        for n in [1, 7, 12] {
            let px = bitmap(n);
            assert_eq!(at(&px, 0, 0)[3], 0, "corners are clear");
            assert_eq!(at(&px, SIDE / 2, 3), [57, 40, 214, 255], "red near the top edge (BGRA)");
            assert!(px.as_chunks::<4>().0.contains(&[255, 255, 255, 255]), "white digit pixels for {n}");
        }
        let dot = bitmap(DOT);
        assert_eq!(at(&dot, SIDE / 2, SIDE / 2), [57, 40, 214, 255], "the dot is red all through");
        assert_eq!(at(&dot, SIDE / 2, 3)[3], 0, "and smaller than the disc");
        assert_ne!(bitmap(1), bitmap(2));
        assert_eq!(bitmap(10), bitmap(99), "9+ for both");
        let rgba = bitmap_rgba(3);
        assert_eq!(&rgba[(SIDE / 2 * SIDE + 1) * 4..][..4], &[214, 40, 57, 255][..], "RGBA order for the PNG");
    }

    #[test]
    fn the_count_is_dms_and_mentions_without_requests() {
        use crate::model::{Channel, Id, ReadState};
        let mut s = AppState::default();
        assert_eq!(total(&s), 0);
        let dm = |id: u64| Channel { id: Id(id), kind: 1, last_message_id: Some(Id(50)), ..Default::default() };
        let read = |id: u64, mentions: u32, last: u64| ReadState { id: Id(id), mention_count: mentions, last_message_id: Some(Id(last)), ..Default::default() };
        for id in 1..=3 {
            s.channels.insert(Id(id), dm(id));
            s.dm_order.push(Id(id));
        }
        // An unread DM (1), a DM with 4 mentions (4), a read one (0).
        s.read_states.insert(Id(1), read(1, 0, 10));
        s.read_states.insert(Id(2), read(2, 4, 10));
        s.read_states.insert(Id(3), read(3, 0, 50));
        assert_eq!(total(&s), 5);
        s.channels.get_mut(&Id(2)).unwrap().is_message_request = true;
        assert_eq!(total(&s), 1, "message requests are not counted");
    }

    #[test]
    fn a_quiet_space_takes_the_dot_of_other_servers_but_not_their_mentions() {
        use crate::model::{Channel, Guild, Id, ReadState, User};
        let mut s = AppState::default();
        s.me = Some(User { id: Id(1), ..Default::default() });
        s.guilds.push(Guild { id: Id(100), owner_id: Id(1), ..Default::default() });
        s.channels.insert(Id(200), Channel { id: Id(200), kind: 0, guild_id: Some(Id(100)), last_message_id: Some(Id(50)), ..Default::default() });
        s.read_states.insert(Id(200), ReadState { id: Id(200), last_message_id: Some(Id(10)), ..Default::default() });
        assert_eq!(total(&s), DOT, "unread, no mention");
        s.quiet_scope = Some(vec![Id(100)]);
        assert_eq!(total(&s), DOT, "the server is in the space");
        s.quiet_scope = Some(vec![Id(7)]);
        assert_eq!(total(&s), 0, "outside the quiet space");
        s.read_states.get_mut(&Id(200)).unwrap().mention_count = 2;
        assert_eq!(total(&s), 2, "a mention still counts");
    }

    /// `RUSTCORD_BADGE_OUT=<dir> cargo test badge_samples -- --ignored`: the icons as PNGs to look at.
    #[test]
    #[ignore = "writes files"]
    fn badge_samples() {
        let Some(dir) = std::env::var_os("RUSTCORD_BADGE_OUT") else { return };
        for (name, n) in [("1", 1), ("7", 7), ("12", 12), ("dot", DOT)] {
            let path = std::path::Path::new(&dir).join(format!("badge-{name}.png"));
            image::save_buffer(path, &bitmap_rgba(n), SIDE as u32, SIDE as u32, image::ColorType::Rgba8).unwrap();
        }
    }
}
