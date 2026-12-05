//! Windows: the system media session (GlobalSystemMediaTransportControls). The manager and the
//! current session raise events; each one only wakes the loop below, which blocks on a channel
//! (no polling). Any error reads as "no session": the row hides, nothing is shown to the user.
//! The Apple Music (or iTunes) session is read as well, even while another app is the current one: it
//! feeds SpotifyControls' player (`spotify::player::set_local`). It stays on this computer.

use super::spotify::player::{Caps, Op, Player, Repeat, Source, set_local, set_local_art};
use super::{Msg, Track, art, publish};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Foundation::TypedEventHandler;
use windows::Media::MediaPlaybackAutoRepeatMode as Mode;
use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionMediaProperties as Props, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status, GlobalSystemMediaTransportControlsSessionTimelineProperties as Timeline};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// The session whose events are wired: its app id and the event tokens (the third: the timeline's).
struct Wired {
    session: Session,
    app: String,
    tokens: (i64, i64, Option<i64>),
}

/// The last picture read, kept while title and artist stay the same.
#[derive(Default)]
struct ArtCache {
    key: (String, String),
    art: Option<Arc<egui::ColorImage>>,
}

/// What the Apple Music session showed last: the song, its length and its cover's key in the player's local art.
#[derive(Default)]
struct AppleCache {
    key: (String, String),
    duration_ms: u64,
    cover: Option<String>,
}

pub(super) fn run(ctx: &egui::Context, tx: &mpsc::Sender<Msg>, rx: &mpsc::Receiver<Msg>) {
    // SAFETY: plain COM start-up on this thread, once.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    let Some(mgr) = Manager::RequestAsync().and_then(|op| op.join()).ok() else { return };
    let wake = |tx: mpsc::Sender<Msg>| move || drop(tx.send(Msg::Changed));
    let on_session = wake(tx.clone());
    let _ = mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        on_session();
        Ok(())
    }));
    // Apple Music opening or closing while another app is the current session.
    let on_sessions = wake(tx.clone());
    let _ = mgr.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        on_sessions();
        Ok(())
    }));
    let (mut wired, mut wired_apple, mut cache, mut apple_cache): (Option<Wired>, Option<Wired>, ArtCache, AppleCache) = (None, None, ArtCache::default(), AppleCache::default());
    let _ = tx.send(Msg::Changed);
    while let Ok(m) = rx.recv() {
        match m {
            Msg::Changed => {
                wire(mgr.GetCurrentSession().ok(), tx, &mut wired, false);
                let session = apple(&mgr);
                wire(session.clone(), tx, &mut wired_apple, true);
                publish(ctx, read(&mgr, &mut cache));
                set_local(session.and_then(|s| read_apple(&s, &mut apple_cache)));
            }
            Msg::Toggle => drop(mgr.GetCurrentSession().and_then(|s| s.TryTogglePlayPauseAsync()).and_then(|op| op.join())),
            Msg::Next => drop(mgr.GetCurrentSession().and_then(|s| s.TrySkipNextAsync()).and_then(|op| op.join())),
            // The result is ignored: the session's own events bring what really happened.
            Msg::Op(op) => {
                if let Some(s) = apple(&mgr) {
                    control(&s, &op);
                }
            }
        }
    }
}

/// Moves the property and playback event handlers (and the timeline's, for `timeline`) to `session`.
fn wire(session: Option<Session>, tx: &mpsc::Sender<Msg>, wired: &mut Option<Wired>, timeline: bool) {
    let app = session.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|a| a.to_string());
    if wired.as_ref().map(|w| &w.app) == app.as_ref() {
        return;
    }
    if let Some(w) = wired.take() {
        let _ = w.session.RemoveMediaPropertiesChanged(w.tokens.0);
        let _ = w.session.RemovePlaybackInfoChanged(w.tokens.1);
        if let Some(t) = w.tokens.2 {
            let _ = w.session.RemoveTimelinePropertiesChanged(t);
        }
    }
    let (Some(session), Some(app)) = (session, app) else { return };
    let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
    let props = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = a.send(Msg::Changed);
        Ok(())
    }));
    let info = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        let _ = b.send(Msg::Changed);
        Ok(())
    }));
    // Apple Music reports its position about once a second while it plays.
    let line = timeline
        .then(|| {
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = c.send(Msg::Changed);
                Ok(())
            }))
        })
        .and_then(Result::ok);
    if let (Ok(p), Ok(i)) = (props, info) {
        *wired = Some(Wired { session, app, tokens: (p, i, line) });
    }
}

/// Apple Music's media session or iTunes', by its app id (Apple Music: `AppleInc.AppleMusicWin_...!App`).
fn is_apple(aumid: &str) -> bool {
    let a = aumid.to_ascii_lowercase();
    a.starts_with("appleinc.applemusicwin") || a.contains("itunes")
}

/// The Apple Music session, whether or not it is the current one.
fn apple(mgr: &Manager) -> Option<Session> {
    mgr.GetSessions().ok()?.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|a| is_apple(&a.to_string())))
}

/// Apple Music for Windows puts "Artist — Album" into the artist and leaves the album empty (the
/// first em dash splits it; an en dash is part of a name). With an album given, nothing is split.
fn split_artist(artist: &str, album: &str) -> (String, String) {
    match artist.split_once(" \u{2014} ") {
        Some((a, b)) if album.is_empty() => (a.to_string(), b.to_string()),
        _ => (artist.to_string(), album.to_string()),
    }
}

/// Now as a Windows FILETIME (100 ns since 1601), the clock of the timeline's `LastUpdatedTime`.
fn now_filetime() -> i64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from((d.as_secs() + 11_644_473_600) * 10_000_000 + u64::from(d.subsec_nanos() / 100)).unwrap_or(0)
}

/// ms from the timeline: `pos` as of `updated` (100 ns, FILETIME), counted on to `now` while playing; a
/// stamp older than 3 s (or ahead of now) is frozen, then `pos` alone (counting on would overshoot).
fn anchor(pos: i64, updated: i64, now: i64, playing: bool) -> u64 {
    let age = now - updated;
    let run = if playing && (0..=30_000_000).contains(&age) { age } else { 0 };
    u64::try_from((pos + run) / 10_000).unwrap_or(0)
}

fn repeat_of(m: Option<Mode>) -> Repeat {
    match m {
        Some(Mode::Track) => Repeat::Track,
        Some(Mode::List) => Repeat::Context,
        _ => Repeat::Off,
    }
}

fn mode_of(r: Repeat) -> Mode {
    match r {
        Repeat::Off => Mode::None,
        Repeat::Context => Mode::List,
        Repeat::Track => Mode::Track,
    }
}

/// The song's length in ms: the timeline's end minus its start.
fn length_ms(tl: &Timeline) -> u64 {
    let (start, end) = (tl.StartTime().map_or(0, |t| t.Duration), tl.EndTime().map_or(0, |t| t.Duration));
    u64::try_from((end - start) / 10_000).unwrap_or(0)
}

/// The Apple Music session as the player's local song (None: no song loaded).
fn read_apple(session: &Session, cache: &mut AppleCache) -> Option<Player> {
    let load = || Some((session.TryGetMediaPropertiesAsync().ok()?.join().ok()?, session.GetTimelineProperties().ok()?));
    let (mut props, mut tl) = load()?;
    let song = |p: &Props| (p.Title().map(|t| t.to_string()).unwrap_or_default(), p.Artist().map(|t| t.to_string()).unwrap_or_default());
    let mut duration_ms = length_ms(&tl);
    // After a skip the timeline can still hold the last song's length for a moment: look once more.
    if cache.key != song(&props) && duration_ms > 0 && duration_ms == cache.duration_ms {
        std::thread::sleep(Duration::from_millis(500));
        (props, tl) = load()?;
        duration_ms = length_ms(&tl);
    }
    let (title, artist) = song(&props);
    if title.is_empty() {
        return None;
    }
    cache.duration_ms = duration_ms;
    if cache.key != (title.clone(), artist.clone()) {
        cache.key = (title.clone(), artist.clone());
        cache.cover = thumbnail(&props).and_then(|b| Some(set_local_art(art(&b, 96)?, art(&b, 5)?)));
    }
    let (artist, album) = split_artist(&artist, &props.AlbumTitle().map(|a| a.to_string()).unwrap_or_default());
    let info = session.GetPlaybackInfo().ok()?;
    let playing = info.PlaybackStatus().ok()? == Status::Playing;
    let c = info.Controls().ok()?;
    let can = |f: windows::core::Result<bool>| f.unwrap_or(false);
    let caps = Caps { previous: can(c.IsPreviousEnabled()), next: can(c.IsNextEnabled()), seek: can(c.IsPlaybackPositionEnabled()), shuffle: can(c.IsShuffleEnabled()), repeat: can(c.IsRepeatEnabled()) };
    let start = tl.StartTime().map_or(0, |t| t.Duration);
    let pos = tl.Position().map_or(0, |t| t.Duration) - start;
    let updated = tl.LastUpdatedTime().map_or(0, |t| t.UniversalTime);
    Some(Player {
        source: Source::AppleMusic(caps),
        track_id: None,
        title,
        artists: if artist.is_empty() { Vec::new() } else { vec![artist] },
        album,
        cover: cache.cover.clone(),
        cover_small: cache.cover.clone(),
        duration_ms,
        progress_ms: anchor(pos, updated, now_filetime(), playing).min(duration_ms),
        at: Instant::now(),
        playing,
        shuffle: info.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false),
        repeat: repeat_of(info.AutoRepeatMode().and_then(|r| r.Value()).ok()),
        volume: None,
    })
}

/// Sends `op` to the Apple Music session and waits for its answer, which is ignored.
fn control(s: &Session, op: &Op) {
    let done = match op {
        Op::Play => s.TryPlayAsync().and_then(|o| o.join()),
        Op::Pause => s.TryPauseAsync().and_then(|o| o.join()),
        Op::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
        Op::Previous => s.TrySkipPreviousAsync().and_then(|o| o.join()),
        Op::Seek(ms) => {
            let start = s.GetTimelineProperties().and_then(|t| t.StartTime()).map_or(0, |t| t.Duration);
            s.TryChangePlaybackPositionAsync(i64::try_from(*ms).unwrap_or(0) * 10_000 + start).and_then(|o| o.join())
        }
        Op::Shuffle(on) => s.TryChangeShuffleActiveAsync(*on).and_then(|o| o.join()),
        Op::Repeat(r) => s.TryChangeAutoRepeatModeAsync(mode_of(*r)).and_then(|o| o.join()),
        // Volume is None for this source: the UI never sends it.
        Op::Volume(_) => return,
    };
    drop(done);
}

fn read(mgr: &Manager, cache: &mut ArtCache) -> Option<Track> {
    let session = mgr.GetCurrentSession().ok()?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    let artist = props.Artist().map(|a| a.to_string()).unwrap_or_default();
    if title.is_empty() {
        return None;
    }
    let info = session.GetPlaybackInfo().ok()?;
    let playing = info.PlaybackStatus().ok()? == Status::Playing;
    let can_next = info.Controls().and_then(|c| c.IsNextEnabled()).unwrap_or(false);
    if cache.key != (title.clone(), artist.clone()) {
        cache.key = (title.clone(), artist.clone());
        cache.art = thumbnail(&props).and_then(|b| art(&b, 48)).map(Arc::new);
    }
    let spotify = session.SourceAppUserModelId().is_ok_and(|a| a.to_string().to_ascii_lowercase().contains("spotify"));
    Some(Track { title, artist, art: cache.art.clone(), can_next, playing, spotify })
}

/// The session's picture, at most 2 MB.
fn thumbnail(props: &Props) -> Option<Vec<u8>> {
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = u32::try_from(stream.Size().ok()?).ok().filter(|s| *s <= 2 * 1024 * 1024)?;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size).ok()?.join().ok()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads this computer's media session: run by hand"]
    fn the_media_session_reads_without_panicking() {
        // SAFETY: COM start-up of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mgr = Manager::RequestAsync().unwrap().join().unwrap();
        let _ = read(&mgr, &mut ArtCache::default());
        // The Apple Music session, numbers only (never a title): run it with Apple Music playing.
        if let Some(s) = apple(&mgr) {
            let p = read_apple(&s, &mut AppleCache::default());
            let tl = s.GetTimelineProperties().unwrap();
            println!("aumid {:?}", s.SourceAppUserModelId().map(|a| a.to_string()));
            println!("source {:?}", p.as_ref().map(|p| p.source));
            println!("start {} end {} position {} (100 ns)", tl.StartTime().unwrap().Duration, tl.EndTime().unwrap().Duration, tl.Position().unwrap().Duration);
            println!("last updated {} ms ago", (now_filetime() - tl.LastUpdatedTime().unwrap().UniversalTime) / 10_000);
            println!("read: playing {:?} progress {:?} of {:?} ms", p.as_ref().map(|p| p.playing), p.as_ref().map(|p| p.progress_ms), p.as_ref().map(|p| p.duration_ms));
        }
    }

    #[test]
    fn the_apple_music_session_is_told_by_its_app_id() {
        assert!(is_apple("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"));
        assert!(is_apple("AppleInc.iTunes_nzyj5cx40ttqa!iTunes"));
        assert!(is_apple("iTunes.exe"));
        assert!(!is_apple("Spotify.exe"));
        assert!(!is_apple("MSEdge"));
    }

    #[test]
    fn the_artist_is_split_only_when_the_album_is_empty() {
        let split = |a, b| split_artist(a, b);
        assert_eq!(split("Wilmette \u{2014} Hyperfocused", ""), ("Wilmette".into(), "Hyperfocused".into()));
        // The first em dash only.
        assert_eq!(split("A \u{2014} B \u{2014} C", ""), ("A".into(), "B \u{2014} C".into()));
        assert_eq!(split("A \u{2013} B", ""), ("A \u{2013} B".into(), String::new()));
        assert_eq!(split("A \u{2014} B", "Album"), ("A \u{2014} B".into(), "Album".into()));
        assert_eq!(split("Solo", ""), ("Solo".into(), String::new()));
    }

    #[test]
    fn the_position_is_counted_on_from_a_fresh_stamp_only() {
        let s = 10_000_000;
        // Playing: the age is added (100 ns to ms).
        assert_eq!(anchor(5 * s, 100 * s, 100 * s + s / 2, true), 5_500);
        // Paused adds nothing.
        assert_eq!(anchor(5 * s, 100 * s, 100 * s + s / 2, false), 5_000);
        // A stamp older than 3 s, or ahead of now, is frozen.
        assert_eq!(anchor(5 * s, 100 * s, 104 * s, true), 5_000);
        assert_eq!(anchor(5 * s, 100 * s, 99 * s, true), 5_000);
        // Before the start reads as 0.
        assert_eq!(anchor(-s, 100 * s, 100 * s, true), 0);
    }

    #[test]
    fn the_repeat_modes_map_both_ways() {
        for r in [Repeat::Off, Repeat::Context, Repeat::Track] {
            assert_eq!(repeat_of(Some(mode_of(r))), r);
        }
        assert_eq!(repeat_of(None), Repeat::Off);
    }

    #[test]
    fn the_filetime_clock_is_in_this_century() {
        let year = 365 * 24 * 3600 * 10_000_000_i64;
        // 1601 to 2025 is 424 years, 2200 is far off.
        assert!((424 * year..600 * year).contains(&now_filetime()));
    }
}
