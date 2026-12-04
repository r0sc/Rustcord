//! The activity thread: loads the saved games list, app icons and my added games, then every
//! `SCAN_EVERY` lists the running processes (Windows: one Toolhelp snapshot; Linux: `/proc`;
//! macOS: libproc; the full path only of processes whose file name is a known game) and
//! reports my game when it changes. On Windows only a game whose window is in front counts (or
//! was, `FRONT_GRACE_MS` ago); Linux and macOS have no foreground window to ask from here, so
//! every running game counts there. It never touches the network or the UI thread; it only
//! sends `ActivityEvent`s.

use super::detect::{Table, file_name};
use super::{ActivityEvent, AddedGame, GameActivity};
use crate::backend::{BackendEvent, EventSink};
use crate::model::Id;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// Like the official client: a new game shows within ~15 s.
const SCAN_EVERY: Duration = Duration::from_secs(15);
/// A game stays my activity this long after a scan last saw it in front: the one scan that
/// catches a quick Alt+Tab keeps it, the next one (15 s on) drops it.
const FRONT_GRACE_MS: u64 = SCAN_EVERY.as_millis() as u64 + 5_000;
/// Past this many lines the saved app icons start over (they are only a cache).
const MAX_SAVED_APPS: usize = 4000;

/// A window the "Add it!" picker offers: its title and its program.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub title: String,
    /// `detect::normalize`d path.
    pub exe: String,
}

enum Msg {
    Table(Arc<Table>),
    Added(Vec<AddedGame>),
    Windows,
    SaveApps(Vec<(Id, Option<String>)>),
}

/// Handle of the activity thread (the backend keeps it); the thread ends with the last handle.
#[derive(Clone)]
pub struct Service(mpsc::Sender<Msg>);

fn file(name: &str) -> PathBuf {
    let p = crate::config::paths();
    if name == GAMES_FILE { p.config_dir.join(name) } else { p.cache_dir.join(name) }
}

pub const TABLE_FILE: &str = "detectable.tsv";
const APPS_FILE: &str = "app_icons.tsv";
const GAMES_FILE: &str = "games.json";

/// Where the games list is saved (the backend checks its age).
pub fn table_path() -> PathBuf {
    file(TABLE_FILE)
}

impl Service {
    pub fn spawn(sink: EventSink) -> Service {
        let (tx, rx) = mpsc::channel();
        let run = move || run(&rx, &sink);
        if let Err(e) = std::thread::Builder::new().name("rustcord-activity".into()).spawn(run) {
            eprintln!("rustcord: game detection unavailable: {e}");
        }
        Service(tx)
    }

    /// A freshly fetched games list (already saved).
    pub fn table(&self, t: Arc<Table>) {
        let _ = self.0.send(Msg::Table(t));
    }

    /// My added games changed: saved, and a scan follows at once.
    pub fn set_added(&self, games: Vec<AddedGame>) {
        let _ = self.0.send(Msg::Added(games));
    }

    /// Answer with `ActivityEvent::Windows`.
    pub fn list_windows(&self) {
        let _ = self.0.send(Msg::Windows);
    }

    /// App icons from `/applications/public` (None: the app has none or is unknown); an empty
    /// list forgets the saved ones (logout).
    pub fn save_apps(&self, apps: Vec<(Id, Option<String>)>) {
        let _ = self.0.send(Msg::SaveApps(apps));
    }
}

fn run(rx: &mpsc::Receiver<Msg>, sink: &EventSink) {
    let send = |ev| sink.send(BackendEvent::Activity(ev));
    let mut table = Table::load(&file(TABLE_FILE)).map(Arc::new);
    if let Some(t) = &table {
        send(ActivityEvent::Table(t.clone()));
    }
    let apps = load_apps();
    if !apps.is_empty() {
        send(ActivityEvent::Apps(apps));
    }
    let mut added: Vec<AddedGame> = std::fs::read(file(GAMES_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    send(ActivityEvent::Added(added.clone()));
    // Test hook: that game, started 47 minutes ago.
    let fake = std::env::var("RUSTCORD_FAKE_GAME").ok().filter(|n| !n.is_empty()).map(|n| (n, super::now_ms().saturating_sub(47 * 60_000)));
    // Test hook: a broadcasting program is running.
    let fake_broadcaster = std::env::var_os("RUSTCORD_FAKE_BROADCASTER").is_some();
    let mut current: Option<GameActivity> = None;
    // The last game picked, also while it is behind other windows (it keeps its start time), and when one was last in front (unix ms).
    let (mut last, mut front_at): (Option<GameActivity>, u64) = (None, 0);
    let mut broadcasting: Option<bool> = None;
    let mut scan = true;
    loop {
        if scan {
            let procs = os::processes();
            let running = fake_broadcaster || broadcaster(&procs);
            if broadcasting != Some(running) {
                send(ActivityEvent::Broadcaster(running));
                broadcasting = Some(running);
            }
            let found = match &fake {
                Some((name, start_ms)) => {
                    let application_id = table.as_ref().and_then(|t| t.by_name(name)).map(|a| a.id);
                    Some(GameActivity { name: name.clone(), application_id, start_ms: *start_ms })
                }
                None => {
                    let picked = pick(&procs, table.as_deref(), &added, last.as_ref(), os::front().as_deref(), os::image);
                    last = picked.as_ref().map(|(g, _)| g.clone());
                    gate(picked, super::now_ms(), &mut front_at)
                }
            };
            if found != current {
                send(ActivityEvent::Detected(found.clone()));
                current = found;
            }
        }
        scan = match rx.recv_timeout(SCAN_EVERY) {
            Ok(Msg::Table(t)) => {
                table = Some(t);
                true
            }
            Ok(Msg::Added(games)) => {
                match serde_json::to_vec_pretty(&games) {
                    Ok(b) => {
                        if let Err(e) = crate::config::write_atomic(&file(GAMES_FILE), &b) {
                            eprintln!("rustcord: could not save the added games: {e}");
                        }
                    }
                    Err(e) => eprintln!("rustcord: could not save the added games: {e}"),
                }
                added = games;
                true
            }
            Ok(Msg::Windows) => {
                send(ActivityEvent::Windows(os::windows()));
                false
            }
            Ok(Msg::SaveApps(apps)) => {
                save_apps(&apps);
                false
            }
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

/// File names (lowercase) of broadcasting programs: Streamer mode may follow them.
const BROADCASTERS: &[&str] = &["obs64.exe", "obs32.exe", "obs.exe", "obs", "xsplit.core.exe", "xsplit.gamecaster.exe", "xsplit.broadcaster.exe"];

/// OBS or XSplit is among `procs`.
fn broadcaster(procs: &[(u32, String)]) -> bool {
    procs.iter().any(|(_, n)| BROADCASTERS.contains(&n.as_str()))
}

/// My game among `procs` (pid, lowercase file name), and whether it is in front: an added game
/// (by its full path) before the list's. `front` is the foreground window's process, then its
/// parents (None: this OS can't tell, every game counts as in front); the game nearest it wins,
/// then `current` (picked last) while it still runs, then the one started first. With none in
/// front: `current` while it still runs, not in front. `current` keeps its first start time.
/// `image` gives a process's normalized path and start time (unix ms); a process that won't tell
/// (protected, e.g. under an anti-cheat) still counts by its file name alone, from now.
fn pick(procs: &[(u32, String)], table: Option<&Table>, added: &[AddedGame], current: Option<&GameActivity>, front: Option<&[u32]>, mut image: impl FnMut(u32) -> Option<(String, u64)>) -> Option<(GameActivity, bool)> {
    let shown = |g: &GameActivity| current.is_some_and(|c| c.name == g.name && c.application_id == g.application_id);
    let mut found: Vec<(Option<usize>, GameActivity)> = Vec::new();
    for (pid, name) in procs {
        let mine = added.iter().any(|g| file_name(&g.exe) == name);
        if !mine && !table.is_some_and(|t| t.has_file(name)) {
            continue;
        }
        let (path, start_ms) = image(*pid).unwrap_or_else(|| (name.clone(), super::now_ms()));
        let game = match added.iter().find(|g| g.exe == path) {
            Some(g) => Some(GameActivity { name: g.name.clone(), application_id: None, start_ms }),
            None => table.and_then(|t| t.find(&path)).map(|a| GameActivity { name: a.name.to_string(), application_id: Some(a.id), start_ms }),
        };
        let Some(mut game) = game else { continue };
        if let Some(c) = current.filter(|_| shown(&game)) {
            game.start_ms = c.start_ms;
        }
        found.push((front.map_or(Some(0), |f| f.iter().position(|p| p == pid)), game));
    }
    match found.iter().filter_map(|(rank, g)| rank.map(|r| (r, g))).min_by_key(|(r, g)| (*r, !shown(g), g.start_ms)) {
        Some((_, g)) => Some((g.clone(), true)),
        None => found.into_iter().find(|(_, g)| shown(g)).map(|(_, g)| (g, false)),
    }
}

/// What the scan reports of `pick`'s game: one in front at once (noting the time in `front_at`,
/// unix ms), one behind other windows only within `FRONT_GRACE_MS` of that.
fn gate(picked: Option<(GameActivity, bool)>, now: u64, front_at: &mut u64) -> Option<GameActivity> {
    match picked? {
        (g, true) => {
            *front_at = now;
            Some(g)
        }
        (g, false) => (now.saturating_sub(*front_at) < FRONT_GRACE_MS).then_some(g),
    }
}

fn load_apps() -> Vec<(Id, Option<String>)> {
    let text = std::fs::read_to_string(file(APPS_FILE)).unwrap_or_default();
    let line = |l: &str| {
        let (id, icon) = l.split_once('\t')?;
        Some((Id(id.parse().ok()?), Some(icon.to_owned()).filter(|i| !i.is_empty())))
    };
    text.lines().take(MAX_SAVED_APPS).filter_map(line).collect()
}

fn save_apps(apps: &[(Id, Option<String>)]) {
    use std::io::Write;
    let path = file(APPS_FILE);
    if apps.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    let full = std::fs::read_to_string(&path).is_ok_and(|t| t.lines().count() >= MAX_SAVED_APPS);
    let lines: String = apps.iter().map(|(id, icon)| format!("{id}\t{}\n", icon.as_deref().filter(|i| !i.contains(char::is_control)).unwrap_or_default())).collect();
    let file = std::fs::OpenOptions::new().create(true).append(!full).write(true).truncate(full).open(&path);
    if let Err(e) = file.and_then(|mut f| f.write_all(lines.as_bytes())) {
        eprintln!("rustcord: could not save app icons: {e}");
    }
}

#[cfg(windows)]
pub(crate) use os::{image, processes};

#[cfg(windows)]
mod os {
    use super::Window;
    use crate::activity::detect::normalize;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW};
    use windows_sys::core::BOOL;

    /// (pid, lowercase exe file name) of every process.
    pub fn processes() -> Vec<(u32, String)> {
        snapshot().into_iter().map(|(pid, _, name)| (pid, name)).collect()
    }

    /// The process owning the foreground window, then its parent and grandparent (a game's
    /// window may belong to a child of the detected process); empty while nothing or Rustcord
    /// is in front.
    pub fn front() -> Option<Vec<u32>> {
        let mut pid = 0u32;
        // SAFETY: plain queries; without a foreground window `pid` stays 0.
        unsafe {
            let hwnd = GetForegroundWindow();
            if !hwnd.is_null() {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
        }
        if pid == 0 || pid == std::process::id() {
            return Some(Vec::new());
        }
        let parents: std::collections::HashMap<u32, u32> = snapshot().into_iter().map(|(p, parent, _)| (p, parent)).collect();
        // shortcut: a parent that quit may have left its pid to a newer process; compare start times if that ever picks a wrong game.
        Some(std::iter::successors(Some(pid), |p| parents.get(p).copied().filter(|&q| q != 0)).take(3).collect())
    }

    /// (pid, parent pid, lowercase exe file name) of every process.
    fn snapshot() -> Vec<(u32, u32, String)> {
        let mut out = Vec::new();
        // SAFETY: plain Toolhelp calls on a snapshot handle this function owns and closes.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase()));
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    /// A process's full path (normalized) and start time (unix ms); None when it is gone or
    /// not ours to query.
    pub fn image(pid: u32) -> Option<(String, u64)> {
        // SAFETY: the handle is checked, used with buffers that live through the calls, closed.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let path = (QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]));
            let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            let ok = GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user) != 0;
            CloseHandle(h);
            // 100 ns ticks since 1601 -> unix ms.
            let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            let start = if ok { (ticks / 10_000).saturating_sub(11_644_473_600_000) } else { super::super::now_ms() };
            Some((normalize(&path?), start))
        }
    }

    /// Visible top-level app windows (not tool windows, not owned dialogs), one per process,
    /// mine left out, sorted by title.
    pub fn windows() -> Vec<Window> {
        unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> BOOL {
            // SAFETY: `list` is the Vec passed below, alive for the whole EnumWindows call.
            unsafe { (*(list as *mut Vec<HWND>)).push(hwnd) };
            1
        }
        let mut hwnds: Vec<HWND> = Vec::new();
        let mut out: Vec<(u32, Window)> = Vec::new();
        // SAFETY: the callback only pushes into `hwnds`; each HWND is only queried.
        unsafe {
            EnumWindows(Some(each), &mut hwnds as *mut Vec<HWND> as LPARAM);
            for hwnd in hwnds {
                let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
                if IsWindowVisible(hwnd) == 0 || tool || !GetWindow(hwnd, GW_OWNER).is_null() {
                    continue;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid == std::process::id() || out.iter().any(|(p, _)| *p == pid) {
                    continue;
                }
                let mut buf = [0u16; 256];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                let title = String::from_utf16_lossy(&buf[..len]).trim().to_owned();
                if let (false, Some((exe, _))) = (title.is_empty(), image(pid)) {
                    out.push((pid, Window { title, exe }));
                }
            }
        }
        let mut list: Vec<Window> = out.into_iter().map(|(_, w)| w).collect();
        list.sort_by_key(|w| w.title.to_lowercase());
        list
    }
}

/// `/proc` (Wine / Proton games by their Windows path).
#[cfg(target_os = "linux")]
#[path = "scan/linux.rs"]
mod os;

/// libproc (games by their `.app` bundle).
#[cfg(target_os = "macos")]
#[path = "scan/macos.rs"]
mod os;

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Table, Vec<(u32, String)>) {
        let json = r#"[{"id":"1","name":"Factorio","executables":[{"name":"factorio.exe","os":"win32"}]},
                        {"id":"2","name":"Celeste","executables":[{"name":"celeste/celeste.exe","os":"win32"}]}]"#;
        // Windows entries on every OS: on macOS `from_json` keeps only darwin ones.
        let t = Table::from_json_for(json.as_bytes(), &["win32"]).unwrap();
        (t, [(1, "explorer.exe"), (2, "factorio.exe"), (3, "celeste.exe"), (4, "mygame.exe")].map(|(p, n)| (p, n.to_owned())).to_vec())
    }

    fn paths(pid: u32) -> Option<(String, u64)> {
        match pid {
            2 => Some(("c:/games/factorio/bin/factorio.exe".to_owned(), 300)),
            3 => Some(("d:/celeste/celeste.exe".to_owned(), 200)),
            4 => Some(("c:/my/mygame.exe".to_owned(), 100)),
            _ => panic!("only candidates are looked up, not pid {pid}"),
        }
    }

    fn game(name: &str, id: Option<u64>, start: u64) -> GameActivity {
        GameActivity { name: name.into(), application_id: id.map(Id), start_ms: start }
    }

    #[test]
    fn picks_added_games_first_and_keeps_the_shown_one() {
        let (t, procs) = fixture();
        // No foreground to ask (Linux, macOS): every game counts as in front.
        let front = |g| Some((g, true));
        // The one started first.
        assert_eq!(pick(&procs, Some(&t), &[], None, None, paths), front(game("Celeste", Some(2), 200)));
        // The shown one stays while it runs, with its first start time.
        let shown = game("Factorio", Some(1), 5);
        assert_eq!(pick(&procs, Some(&t), &[], Some(&shown), None, paths), front(shown.clone()));
        // An added game wins.
        let added = [AddedGame { name: "My Game".into(), exe: "c:/my/mygame.exe".into() }];
        assert_eq!(pick(&procs, Some(&t), &added, None, None, paths), front(game("My Game", None, 100)));
        // An added game elsewhere on disk doesn't count; no list: only added games.
        let elsewhere = [AddedGame { name: "My Game".into(), exe: "e:/mygame.exe".into() }];
        assert_eq!(pick(&procs[3..], None, &elsewhere, None, None, paths), None);
        assert_eq!(pick(&procs[..1], Some(&t), &[], Some(&shown), None, paths), None, "game quit");
        // A protected process: its name alone, never for a list entry that needs its folder.
        let hidden = |_| None;
        assert_eq!(pick(&procs[1..2], Some(&t), &[], Some(&shown), None, hidden), front(shown.clone()));
        assert_eq!(pick(&procs[2..3], Some(&t), &[], None, None, hidden), None);
    }

    #[test]
    fn only_a_game_in_front_counts() {
        let (t, procs) = fixture();
        let shown = game("Factorio", Some(1), 5);
        // The browser (9, a child of explorer) is in front: no game; the shown one only as behind.
        assert_eq!(pick(&procs, Some(&t), &[], None, Some(&[9, 1]), paths), None);
        assert_eq!(pick(&procs, Some(&t), &[], Some(&shown), Some(&[9, 1]), paths), Some((shown.clone(), false)));
        // Nothing or Rustcord in front.
        assert_eq!(pick(&procs, Some(&t), &[], Some(&shown), Some(&[]), paths), Some((shown.clone(), false)));
        // Factorio's own window, with its first start time.
        assert_eq!(pick(&procs, Some(&t), &[], Some(&shown), Some(&[2, 1]), paths), Some((shown.clone(), true)));
        // A child of Celeste owns the window: Celeste, over the shown game.
        assert_eq!(pick(&procs, Some(&t), &[], Some(&shown), Some(&[7, 3, 1]), paths), Some((game("Celeste", Some(2), 200), true)));
        // Celeste started by Factorio (a launcher): the nearest one, not the parent.
        assert_eq!(pick(&procs, Some(&t), &[], Some(&shown), Some(&[3, 2]), paths), Some((game("Celeste", Some(2), 200), true)));
    }

    #[test]
    fn a_game_behind_other_windows_stays_for_the_grace_only() {
        let g = game("Factorio", Some(1), 5);
        let mut front_at = 0;
        assert_eq!(gate(Some((g.clone(), true)), 1_000, &mut front_at), Some(g.clone()));
        assert_eq!(front_at, 1_000);
        // A quick Alt+Tab caught by one scan keeps it, and so does a scan back in front.
        assert_eq!(gate(Some((g.clone(), false)), 1_000 + FRONT_GRACE_MS - 1, &mut front_at), Some(g.clone()));
        assert_eq!(front_at, 1_000, "only a game in front moves the time");
        assert_eq!(gate(Some((g.clone(), false)), 1_000 + FRONT_GRACE_MS, &mut front_at), None);
        assert_eq!(gate(None, 1_000, &mut front_at), None);
        // More than one scan apart, so the next scan behind other windows drops it.
        assert!(FRONT_GRACE_MS > SCAN_EVERY.as_millis() as u64 && FRONT_GRACE_MS < 2 * SCAN_EVERY.as_millis() as u64);
    }

    #[test]
    fn finds_obs_and_xsplit_by_file_name() {
        let procs = |names: &[&str]| names.iter().enumerate().map(|(i, n)| (i as u32, (*n).to_owned())).collect::<Vec<_>>();
        assert!(broadcaster(&procs(&["explorer.exe", "obs64.exe"])) && broadcaster(&procs(&["xsplit.core.exe"])));
        assert!(!broadcaster(&procs(&["explorer.exe", "obsidian.exe", "obs-notes.exe"])) && !broadcaster(&[]));
    }

    #[test]
    fn lists_this_process_with_its_path_and_start() {
        let me = std::process::id();
        let (_, name) = os::processes().into_iter().find(|(pid, _)| *pid == me).expect("this process is listed");
        let (path, start) = os::image(me).unwrap();
        assert!(path.ends_with(&format!("/{name}")) && path == crate::activity::detect::normalize(&path), "{path} / {name}");
        let now = crate::activity::now_ms();
        assert!(start <= now && now - start < 3_600_000, "started {start}, now {now}");
        assert!(os::windows().iter().all(|w| !w.title.is_empty() && w.exe.contains('/')));
        // Windows asks the foreground window (whatever is in front during the test); the others can't.
        assert_eq!(os::front().map(|f| f.len() <= 3), cfg!(windows).then_some(true));
    }
}
