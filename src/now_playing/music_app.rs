//! macOS: what the Music app plays, for SpotifyControls' player (`spotify::player::set_local`), and
//! its controls. macOS has no public API for another app's player, so this asks Music itself through
//! AppleScript, on a thread of its own: `/usr/bin/osascript` is spawned with `-e` (no shell) once per
//! poll, and only while Music already runs (checked in this process first, without an Apple event, so
//! Music is never launched and no permission prompt shows for an app that is closed). The first Apple
//! event makes macOS ask once to let Rustcord control Music; a "no" stops the polling (one toast says
//! where to change it). Only numbers and enum values go into a script, never text from outside. The song
//! stays on this computer: it is never logged and goes nowhere but the LRCLIB lookup.
//! The pure parts (`parse`, `data_literal`, `command`) build on every target, so they are tested on all.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use super::art;
use super::spotify::player::{Caps, Op, Player, Repeat, Source, set_local_art};
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use super::Msg;
#[cfg(target_os = "macos")]
use super::spotify::player::{fail, set_local};
#[cfg(target_os = "macos")]
use std::sync::mpsc;

/// Between polls while a song plays (shorter near its end), while nothing plays or Music is closed,
/// and while it is paused. A control polls again sooner, so the buttons show their effect.
// shortcut: polled, not event driven; switch to the `com.apple.Music.playerInfo` distributed notification
// (needs a run-loop thread) if track changes must show at once.
const IDLE: Duration = Duration::from_secs(5);
const PAUSED: Duration = Duration::from_secs(15);
const AFTER_OP: Duration = Duration::from_millis(300);
/// The largest cover read, as the bytes of the picture (the same cap `art` has).
const MAX_ART: usize = 2 * 1024 * 1024;

/// The state line: player state, then (with a current track) title, artist, album, length and position
/// in whole milliseconds (integers, so a decimal comma cannot break the parse), shuffle and repeat,
/// separated by character 31. `try` covers a track that is not readable (a stream not in the library).
const POLL: &str = r#"if application id "com.apple.Music" is running then
  with timeout of 3 seconds
    tell application id "com.apple.Music"
      set out to {player state as text}
      try
        set t to current track
        set out to out & {name of t, artist of t, album of t}
        try
          set out to out & {(duration of t * 1000) as integer, (player position * 1000) as integer, shuffle enabled, song repeat as text}
        end try
      end try
    end tell
  end timeout
  set AppleScript's text item delimiters to character id 31
  return out as text
end if"#;

/// The picture of the current track, as the `«data …»` literal osascript prints.
const COVER: &str = r#"if application id "com.apple.Music" is running then
  with timeout of 5 seconds
    tell application id "com.apple.Music"
      try
        return raw data of artwork 1 of current track
      end try
    end tell
  end timeout
end if"#;

/// Why a script did not give an answer.
enum Fail {
    /// The user refused the Automation permission (-1743).
    Denied,
    Other,
}

/// What the last song's cover read was keyed on (title, artist, album), so it is asked once per song.
#[derive(Default)]
struct Cache {
    key: Option<(String, String, String)>,
    cover: Option<String>,
}

/// Runs an AppleScript and returns what it printed.
fn osa(script: &str) -> Result<Vec<u8>, Fail> {
    let out = Command::new("/usr/bin/osascript").arg("-e").arg(script).output().map_err(|_| Fail::Other)?;
    if out.status.success() {
        Ok(out.stdout)
    } else if String::from_utf8_lossy(&out.stderr).contains("-1743") {
        Err(Fail::Denied)
    } else {
        Err(Fail::Other)
    }
}

/// The answer of `POLL` as a `Player` read at `at`; None without a song (stopped, closed, or a stream
/// the library does not know). A song with no length (radio) has duration 0.
fn parse(line: &str, at: Instant) -> Option<Player> {
    let fields: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\u{1f}').collect();
    let [state, title, artist, album, rest @ ..] = fields.as_slice() else { return None };
    if title.is_empty() || *state == "stopped" {
        return None;
    }
    let num = |i: usize| rest.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let duration_ms = num(0);
    Some(Player {
        source: Source::AppleMusic(Caps { previous: true, next: true, seek: true, shuffle: true, repeat: true }),
        track_id: None,
        title: (*title).to_owned(),
        artists: if artist.is_empty() { Vec::new() } else { vec![(*artist).to_owned()] },
        album: (*album).to_owned(),
        cover: None,
        cover_small: None,
        duration_ms,
        progress_ms: num(1).min(duration_ms),
        at,
        playing: *state == "playing",
        shuffle: rest.get(2) == Some(&"true"),
        repeat: match rest.get(3) {
            Some(&"one") => Repeat::Track,
            Some(&"all") => Repeat::Context,
            _ => Repeat::Off,
        },
        volume: None,
    })
}

/// The bytes inside osascript's `«data XXXX<hex>»` (XXXX: the picture's type code); None when there is
/// no such literal or the picture is over 2 MB. Read as bytes, so the encoding of « and » does not matter.
fn data_literal(out: &[u8]) -> Option<Vec<u8>> {
    let tail = out.get(out.windows(5).position(|w| w == b"data ")? + 5 + 4..)?;
    let hex = &tail[..tail.iter().take_while(|c| c.is_ascii_hexdigit()).count()];
    if hex.is_empty() || hex.len() % 2 != 0 || hex.len() > 2 * MAX_ART {
        return None;
    }
    let nibble = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    hex.as_chunks::<2>().0.iter().map(|[hi, lo]| Some(nibble(*hi)? << 4 | nibble(*lo)?)).collect()
}

/// The AppleScript command of a control (None: Music has none the UI would send). The seek position is
/// always written with a dot.
fn command(op: &Op) -> Option<String> {
    Some(match op {
        Op::Play => "play".into(),
        Op::Pause => "pause".into(),
        Op::Next => "next track".into(),
        Op::Previous => "back track".into(),
        Op::Seek(ms) => format!("set player position to {}.{:03}", ms / 1000, ms % 1000),
        Op::Shuffle(on) => format!("set shuffle enabled to {on}"),
        Op::Repeat(r) => format!("set song repeat to {}", match r {
            Repeat::Off => "off",
            Repeat::Context => "all",
            Repeat::Track => "one",
        }),
        Op::Volume(_) => return None,
    })
}

/// How long to wait after reading `p`: until the song's end while it plays (when it has a length), so
/// the next one shows at once; longer while paused.
fn wait_after(p: Option<&Player>, now: Instant) -> Duration {
    match p {
        Some(p) if p.playing && p.duration_ms > 0 => p.until_end(now).map_or(IDLE, |end| IDLE.min(end + Duration::from_millis(800)).max(Duration::from_secs(1))),
        Some(p) if !p.playing => PAUSED,
        _ => IDLE,
    }
}

/// The current track's cover at 96 px and 5 px, stored as the local cover; None without a usable picture.
fn cover() -> Option<String> {
    let bytes = data_literal(&osa(COVER).ok()?)?;
    Some(set_local_art(art(&bytes, 96)?, art(&bytes, 5)?))
}

/// Whether the Music app runs: asked of the system in this process, so no Apple event goes out.
#[cfg(target_os = "macos")]
fn running() -> bool {
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    objc2::rc::autoreleasepool(|_| NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str("com.apple.Music")).count() > 0)
}

/// The listener thread: polls Music while the plugin is on and Music runs, and sends it the controls.
#[cfg(target_os = "macos")]
pub fn run(_ctx: &egui::Context, _tx: &mpsc::Sender<Msg>, rx: &mpsc::Receiver<Msg>) {
    let mut cache = Cache::default();
    let mut wait = IDLE;
    loop {
        match rx.recv_timeout(wait) {
            Ok(Msg::Op(op)) => {
                if let Some(c) = command(&op) {
                    // The answer is ignored; the next poll shows what happened.
                    let _ = osa(&format!(r#"if application id "com.apple.Music" is running then tell application id "com.apple.Music" to {c}"#));
                }
                wait = AFTER_OP;
                continue;
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        wait = IDLE;
        if !crate::plugins::enabled(crate::plugins::Plugin::SpotifyControls) || !running() {
            set_local(None);
            cache = Cache::default();
            continue;
        }
        let t0 = Instant::now();
        let line = match osa(POLL) {
            Ok(out) => String::from_utf8_lossy(&out).into_owned(),
            Err(Fail::Denied) => {
                set_local(None);
                fail("Rustcord can't see Music. Allow it in System Settings › Privacy & Security › Automation.".into());
                return;
            }
            Err(Fail::Other) => continue,
        };
        // The position was read about halfway through the script's run.
        let mut player = parse(&line, t0 + t0.elapsed() / 2);
        if let Some(p) = &mut player {
            let key = (p.title.clone(), p.artist_line(), p.album.clone());
            if cache.key.as_ref() != Some(&key) {
                cache = Cache { cover: cover(), key: Some(key) };
            }
            (p.cover, p.cover_small) = (cache.cover.clone(), cache.cover.clone());
        }
        wait = wait_after(player.as_ref(), Instant::now());
        set_local(player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEP: char = '\u{1f}';

    fn line(parts: &[&str]) -> String {
        format!("{}\n", parts.join(&SEP.to_string()))
    }

    #[test]
    fn a_playing_song_parses_with_every_control_on() {
        let at = Instant::now();
        let p = parse(&line(&["playing", "Rewriting it in Rust", "Ferris", "Crabs", "215000", "61500", "true", "all"]), at).expect("a song");
        assert_eq!((p.title.as_str(), p.artist_line().as_str(), p.album.as_str()), ("Rewriting it in Rust", "Ferris", "Crabs"));
        assert_eq!((p.duration_ms, p.progress_ms, p.at), (215_000, 61_500, at));
        assert!(p.playing && p.shuffle && p.volume.is_none() && p.track_id.is_none());
        assert_eq!(p.repeat, Repeat::Context);
        assert_eq!(p.source, Source::AppleMusic(Caps { previous: true, next: true, seek: true, shuffle: true, repeat: true }));
        assert!(!parse(&line(&["paused", "T", "A", "B", "1000", "10", "false", "one"]), at).unwrap().playing);
        assert_eq!(parse(&line(&["paused", "T", "A", "B", "1000", "10", "false", "one"]), at).unwrap().repeat, Repeat::Track);
    }

    #[test]
    fn a_line_without_a_song_or_a_length_still_reads_right() {
        let at = Instant::now();
        assert!(parse(&line(&["stopped"]), at).is_none(), "no track");
        assert!(parse(&line(&["playing", "", "A", "B"]), at).is_none(), "no title");
        assert!(parse("", at).is_none());
        // Radio: a title but no length, position or modes.
        let radio = parse(&line(&["playing", "Station", "", "", "", "", "", ""]), at).unwrap();
        assert_eq!((radio.duration_ms, radio.progress_ms), (0, 0));
        assert!(radio.artists.is_empty() && !radio.shuffle);
        assert_eq!(radio.repeat, Repeat::Off);
        // A position past the length is held at the end.
        assert_eq!(parse(&line(&["playing", "T", "A", "B", "1000", "2500", "false", "off"]), at).unwrap().progress_ms, 1000);
    }

    #[test]
    fn the_cover_literal_is_read_as_bytes_and_capped() {
        assert_eq!(data_literal("«data JPEGFFD8ff00»\n".as_bytes()), Some(vec![0xFF, 0xD8, 0xFF, 0x00]));
        assert_eq!(data_literal(b"\xabdata PNGf89504e4\xbb"), None, "odd number of digits");
        assert_eq!(data_literal(b"\xabdata PNGf89504E47\xbb"), Some(vec![0x89, 0x50, 0x4E, 0x47]));
        assert_eq!(data_literal(b"missing value"), None);
        assert_eq!(data_literal(b"\xabdata JPEG\xbb"), None, "no digits");
        let big = format!("«data JPEG{}»", "00".repeat(MAX_ART + 1));
        assert_eq!(data_literal(big.as_bytes()), None, "over 2 MB");
        let edge = format!("«data JPEG{}»", "00".repeat(MAX_ART));
        assert_eq!(data_literal(edge.as_bytes()).map(|v| v.len()), Some(MAX_ART));
    }

    #[test]
    fn controls_become_numbers_and_enum_words_only() {
        let c = |op| command(&op).unwrap();
        assert_eq!((c(Op::Play).as_str(), c(Op::Pause).as_str(), c(Op::Next).as_str(), c(Op::Previous).as_str()), ("play", "pause", "next track", "back track"));
        assert_eq!(c(Op::Seek(61_500)), "set player position to 61.500");
        assert_eq!(c(Op::Seek(5)), "set player position to 0.005");
        assert_eq!(c(Op::Seek(3_600_000)), "set player position to 3600.000");
        assert_eq!(c(Op::Shuffle(true)), "set shuffle enabled to true");
        assert_eq!(c(Op::Shuffle(false)), "set shuffle enabled to false");
        assert_eq!((c(Op::Repeat(Repeat::Off)).as_str(), c(Op::Repeat(Repeat::Context)).as_str(), c(Op::Repeat(Repeat::Track)).as_str()), ("set song repeat to off", "set song repeat to all", "set song repeat to one"));
        assert!(command(&Op::Volume(50)).is_none());
    }

    #[test]
    fn the_wait_follows_the_song() {
        let now = Instant::now();
        let song = |playing, duration_ms, progress_ms| Player { playing, duration_ms, progress_ms, at: now, ..parse(&line(&["playing", "T", "A", "B", "1", "0", "false", "off"]), now).unwrap() };
        assert_eq!(wait_after(Some(&song(true, 200_000, 10_000)), now), IDLE);
        assert_eq!(wait_after(Some(&song(true, 200_000, 198_000)), now), Duration::from_millis(2_800));
        assert_eq!(wait_after(Some(&song(true, 200_000, 200_000)), now), Duration::from_secs(1), "at the end: not sooner than a second");
        assert_eq!(wait_after(Some(&song(true, 0, 0)), now), IDLE, "radio has no end");
        assert_eq!(wait_after(Some(&song(false, 200_000, 10_000)), now), PAUSED);
        assert_eq!(wait_after(None, now), IDLE);
    }
}
