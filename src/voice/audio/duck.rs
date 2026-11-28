//! Attenuation (Settings > Voice & Video > Attenuation): other applications get quieter while
//! people talk. Windows only: the per-application volume of each audio session on the default
//! output (`ISimpleAudioVolume`, the same knob as the Volume Mixer) is lowered by the chosen
//! percentage and put back a second after the talking stops, when the call ends, when the audio
//! engine stops, and at the next start after a crash (`recover`: the original volumes are kept in
//! `duck-restore.txt` next to the cache while they are lowered). Sessions are told apart by their
//! session identifier (the same for an app that quits and starts again, unlike the instance id),
//! and the original of an app that quit while lowered is kept until the app is seen again, since
//! Windows remembers a lowered volume for it. Rustcord's own session is never
//! touched. Linux and macOS have no such API without a new dependency: no-op there.
//! The COM calls run on their own thread so the audio thread never waits for them.

use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Ducked volumes come back this long after the last voice.
const HOLD: Duration = Duration::from_secs(1);
/// While ducked the sessions are listed again this often (an app that starts playing meanwhile).
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows only"))]
#[cfg_attr(all(windows, test), allow(dead_code))]
const RESCAN: Duration = Duration::from_secs(1);

/// The settings as one word (`audio::set_attenuation`): percent | when I speak << 8 | when others speak << 9.
pub fn pack(percent: u8, me: bool, others: bool) -> u32 {
    u32::from(percent.min(100)) | u32::from(me) << 8 | u32::from(others) << 9
}

/// How much to lower other apps right now (`None` = not at all) for the packed settings.
pub fn wanted(packed: u32, i_speak: bool, others_speak: bool) -> Option<u8> {
    let percent = (packed & 0xFF) as u8;
    let on = (packed >> 8 & 1 == 1 && i_speak) || (packed >> 9 & 1 == 1 && others_speak);
    (percent > 0 && on).then_some(percent)
}

/// `volume` lowered by `percent` (100 = silent).
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows only"))]
pub fn lowered(volume: f32, percent: u8) -> f32 {
    volume * (1.0 - f32::from(percent.min(100)) / 100.0)
}

/// Recovery file lines: `<session id>\t<original volume>`.
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows only"))]
fn encode(saved: &[(String, f32)]) -> String {
    saved.iter().map(|(id, v)| format!("{id}\t{v}\n")).collect()
}

#[cfg_attr(not(windows), allow(dead_code, reason = "Windows only"))]
fn decode(text: &str) -> Vec<(String, f32)> {
    text.lines().filter_map(|l| l.rsplit_once('\t')).filter_map(|(id, v)| Some((id.to_owned(), v.parse::<f32>().ok()?.clamp(0.0, 1.0)))).collect()
}

#[cfg_attr(not(windows), allow(dead_code, reason = "Windows only"))]
fn restore_file() -> std::path::PathBuf {
    crate::config::paths().cache_dir.join("duck-restore.txt")
}

/// Owned by the audio engine: tells the COM thread how far to lower the other apps.
pub struct Ducker {
    tx: Option<mpsc::Sender<Option<u8>>>,
    /// What the thread was last told.
    sent: Option<u8>,
    /// Ducked until then (the hold after the last voice).
    until: Option<Instant>,
    /// The COM thread: dropping waits for it, so quitting puts the volumes back before the process ends.
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ducker {
    pub fn new() -> Ducker {
        Ducker { tx: None, sent: None, until: None, thread: None }
    }

    /// Once per audio tick: `want` from `wanted`. The thread starts with the first request.
    pub fn update(&mut self, now: Instant, want: Option<u8>) {
        let level = match want {
            Some(p) => {
                self.until = Some(now + HOLD);
                Some(p)
            }
            None if self.until.is_some_and(|t| now < t) => self.sent,
            None => None,
        };
        if level == self.sent {
            return;
        }
        self.sent = level;
        if level.is_some() && self.tx.is_none() {
            (self.tx, self.thread) = spawn().unzip();
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(level);
        }
    }
}

impl Drop for Ducker {
    /// Dropping the sender makes the thread put every volume back.
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join(); // puts every volume back first (a few COM calls)
        }
    }
}

/// No thread off Windows, and none in unit tests (they must not touch the machine's volumes).
#[cfg(any(not(windows), test))]
fn spawn() -> Option<(mpsc::Sender<Option<u8>>, std::thread::JoinHandle<()>)> {
    None
}

/// At startup: puts back the volumes a crashed run left lowered.
#[cfg(not(windows))]
pub fn recover() {}

#[cfg(windows)]
pub fn recover() {
    if !restore_file().exists() {
        return;
    }
    // COM starts on the thread that uses it: not on the UI thread, which owns its own apartment.
    let _ = std::thread::Builder::new().name("rustcord-duck-recover".into()).spawn(|| {
        let Ok(text) = std::fs::read_to_string(restore_file()) else { return };
        win::init();
        let mut saved = decode(&text);
        win::put_back(&mut saved);
        save_file(&saved);
    });
}

/// The recovery file holds what is still lowered or not yet seen again (none: no file).
#[cfg(windows)]
#[cfg_attr(test, allow(dead_code, reason = "only the thread calls it"))]
fn save_file(saved: &[(String, f32)]) {
    if saved.is_empty() {
        let _ = std::fs::remove_file(restore_file());
    } else {
        let _ = std::fs::write(restore_file(), encode(saved));
    }
}

#[cfg(all(windows, not(test)))]
fn spawn() -> Option<(mpsc::Sender<Option<u8>>, std::thread::JoinHandle<()>)> {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new().name("rustcord-duck".into()).spawn(move || run(&rx)).ok()?;
    Some((tx, thread))
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code, reason = "unit tests start no thread"))]
fn run(rx: &mpsc::Receiver<Option<u8>>) {
    win::init();
    // Originals of apps that quit while lowered (left by `recover`) are known from the start.
    let mut saved = decode(&std::fs::read_to_string(restore_file()).unwrap_or_default());
    let mut level: Option<u8> = None;
    loop {
        let (gone, changed) = match rx.recv_timeout(RESCAN) {
            Ok(l) => {
                level = l;
                (false, true)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (false, false),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                level = None;
                (true, true)
            }
        };
        match level {
            Some(p) => {
                if win::lower(&mut saved, p) {
                    save_file(&saved);
                }
            }
            // shortcut: apps still missing stay in `saved` and are put back at the next end of
            // ducking (no polling while idle).
            None if changed && !saved.is_empty() => {
                win::put_back(&mut saved);
                save_file(&saved);
            }
            None => {}
        }
        if gone {
            return;
        }
    }
}

#[cfg(windows)]
mod win {
    use windows::Win32::Media::Audio::{IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::core::Interface;

    pub fn init() {
        // SAFETY: plain COM initialisation of this thread; a repeat or a different mode is harmless.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    /// The other applications' sessions on the default output: (session id, volume control).
    fn sessions() -> windows::core::Result<Vec<(String, ISimpleAudioVolume)>> {
        // SAFETY: COM calls on interfaces this function created; the id string is freed once.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let manager: IAudioSessionManager2 = en.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            let me = std::process::id();
            let mut out = Vec::new();
            for i in 0..list.GetCount()? {
                let Ok(control) = list.GetSession(i) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                if control2.GetProcessId().unwrap_or(0) == me || control2.IsSystemSoundsSession().0 == 0 {
                    continue;
                }
                let (Ok(id), Ok(volume)) = (control2.GetSessionIdentifier(), control.cast::<ISimpleAudioVolume>()) else { continue };
                let text = id.to_string().ok();
                CoTaskMemFree(Some(id.0.cast()));
                if let Some(text) = text {
                    out.push((text, volume));
                }
            }
            Ok(out)
        }
    }

    /// Lowers every other session by `percent`, remembering the volume it had in `saved`. True
    /// when a session was added to `saved`.
    #[cfg_attr(test, allow(dead_code, reason = "only the thread calls it"))]
    pub fn lower(saved: &mut Vec<(String, f32)>, percent: u8) -> bool {
        let Ok(list) = sessions() else { return false };
        let mut added = false;
        for (id, volume) in list {
            // SAFETY: volume is a live ISimpleAudioVolume; a null event context is allowed.
            unsafe {
                let original = match saved.iter().find(|(s, _)| *s == id) {
                    Some((_, v)) => *v,
                    None => {
                        let Ok(v) = volume.GetMasterVolume() else { continue };
                        saved.push((id, v));
                        added = true;
                        v
                    }
                };
                let _ = volume.SetMasterVolume(super::lowered(original, percent), std::ptr::null());
            }
        }
        added
    }

    /// Puts the remembered volumes back and forgets those it reached; the sessions that are not
    /// there (the app quit) stay in `saved` for when they come back.
    pub fn put_back(saved: &mut Vec<(String, f32)>) {
        let Ok(list) = sessions() else { return };
        let mut reached = Vec::new();
        for (id, volume) in list {
            if let Some((_, original)) = saved.iter().find(|(s, _)| *s == id) {
                // SAFETY: as in `lower`.
                let _ = unsafe { volume.SetMasterVolume(*original, std::ptr::null()) };
                reached.push(id);
            }
        }
        saved.retain(|(s, _)| !reached.contains(s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_decide_who_ducks_the_other_apps() {
        let both = pack(60, true, true);
        assert_eq!([wanted(both, true, false), wanted(both, false, true), wanted(both, false, false)], [Some(60), Some(60), None]);
        let others = pack(40, false, true);
        assert_eq!([wanted(others, true, false), wanted(others, false, true)], [None, Some(40)]);
        assert_eq!(wanted(pack(0, true, true), true, true), None, "0 % is off");
        assert_eq!(pack(250, false, false) & 0xFF, 100);
    }

    #[test]
    fn volumes_are_lowered_by_the_percentage() {
        assert_eq!([lowered(1.0, 0), lowered(1.0, 100), lowered(0.8, 50)], [1.0, 0.0, 0.4]);
    }

    #[test]
    fn the_recovery_file_round_trips_and_skips_junk() {
        let saved = vec![("{0}|\\Device\\x|%b{1}".to_owned(), 0.75), ("other".to_owned(), 1.0)];
        assert_eq!(decode(&encode(&saved)), saved);
        assert_eq!(decode("no tab here\nid\tnot a number\nok\t7\n"), [("ok".to_owned(), 1.0)]);
    }

    #[test]
    fn the_hold_keeps_the_apps_lowered_for_a_second_after_the_voice() {
        let (t0, mut d) = (Instant::now(), Ducker::new());
        d.update(t0, Some(50));
        assert_eq!(d.sent, Some(50));
        d.update(t0 + Duration::from_millis(900), None);
        assert_eq!(d.sent, Some(50), "still held");
        d.update(t0 + Duration::from_millis(1100), None);
        assert_eq!(d.sent, None);
    }

    /// Run by hand with music playing: `cargo test live_duck -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "changes other apps' volumes for a moment"]
    fn live_duck_lowers_and_restores_the_sessions() {
        win::init();
        let mut saved = Vec::new();
        assert!(win::lower(&mut saved, 50) || saved.is_empty());
        println!("lowered {} sessions: {saved:?}", saved.len());
        win::put_back(&mut saved);
        assert!(saved.is_empty());
    }
}
