//! SpotifyControls (Vencord's plugin of that name): while Spotify plays on the account (or Apple Music
//! on this computer), a player above the user panel in place of its music row (`bar.rs`, `chip.rs`) and, from its lyrics
//! button, the song's lyrics in a tab of their own (`lyrics.rs`; LRCLIB through `lrc.rs`). What plays and the controls are
//! `now_playing::spotify::player`, polled by the backend only while this plugin is on. Spotify
//! takes the controls from Premium accounts only: without it they stay off and say so.
//!
//! Test hook `RUSTCORD_DEMO_SPOTIFY=<comma list>` (offline only, nothing is sent; it turns the
//! plugin on for the run): a made-up song playing at 0:59 with shuffle on and repeat on the
//! playlist. `paused`, `free` (no Premium: the controls off), `track` (repeat the song), `lyrics`
//! (the lyrics tab in front on its synced lyrics), `plain` (plain lyrics), `nolyrics` (none),
//! `loading` (still looking), `failed` (LRCLIB unreachable), `behind` (the tab behind the chat),
//! `split` (the lyrics in the split pane beside the open chat), `apple` (the song plays in Apple
//! Music on this computer instead: previous and next only, no volume, shuffle, repeat and seek off;
//! it asks Spotify for nothing and takes no Premium lock).
//! With `RUSTCORD_DEMO_SPOTIFY_FROM=<file>` the demo plays the song of a dump instead (title, artists,
//! album, cover URLs, length, position, play state, shuffle, repeat, volume, Premium and its lyrics;
//! the words above still apply on top). The dump comes from an online `RUSTCORD_SCREENSHOT` run with
//! `RUSTCORD_DUMP=<file>` (written on the screenshot frame, with the cache snapshot saved then; its
//! lyrics and small cover are fetched in that run): `{"spotify": {"player": {track_id, title, artists,
//! album, cover, cover_small, duration_ms, progress_ms, playing, shuffle, repeat ("off" | "context" |
//! "track"), volume}, "premium": bool|null, "lyrics": {"kind": "synced", "lines": [{at_ms, text}]} |
//! {"kind": "plain", "lines": [text]} | {"kind": "instrumental"} | null}}`. No token or credential
//! goes in.

use super::{Plugin, enabled};
use crate::backend::{Command, SpotifyCommand};
use crate::now_playing::spotify::player::{self as pl, Caps, Op, Player, Repeat, Source};
use crate::ui::UiCx;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// The dumped song, its Premium flag and lyrics (`RUSTCORD_DEMO_SPOTIFY_FROM`, offline only, with the demo hook).
type Dumped = (Player, Option<bool>, Arc<lrc::Lyrics>);

mod bar;
mod chip;
mod lrc;
pub mod lyrics;

pub use bar::{bar, reserve};
pub use lyrics::{is_open as lyrics_open, show as lyrics};

/// The demo hook's list (offline runs only).
fn demo() -> Option<&'static str> {
    static D: OnceLock<Option<String>> = OnceLock::new();
    D.get_or_init(|| std::env::var("RUSTCORD_DEMO_SPOTIFY").ok().filter(|_| crate::config::offline_mode())).as_deref()
}

/// The dump the demo plays instead of its made-up song, read once.
fn dumped() -> Option<&'static Dumped> {
    static D: OnceLock<Option<Dumped>> = OnceLock::new();
    D.get_or_init(|| {
        let path = std::env::var_os("RUSTCORD_DEMO_SPOTIFY_FROM").filter(|_| demo().is_some())?;
        let v = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
        let d = v.and_then(|v| from_dump(&v, crate::config::clock_now()));
        if d.is_none() {
            eprintln!("rustcord: RUSTCORD_DEMO_SPOTIFY_FROM: can't read {}", std::path::Path::new(&path).display());
        }
        d
    })
    .as_ref()
}

fn demo_has(word: &str) -> bool {
    demo().is_some_and(|d| d.split(',').any(|w| w.trim() == word))
}

pub fn on() -> bool {
    enabled(Plugin::SpotifyControls) || demo().is_some()
}

/// What plays (None while the plugin is off) and whether the account has Premium.
fn player() -> (Option<Player>, Option<bool>) {
    if on() { pl::get() } else { (None, None) }
}

/// The bar shows: the plugin is on and Spotify plays (or is paused) on the account.
pub fn shown() -> bool {
    player().0.is_some()
}

/// A song plays right now (not paused): the music row steps aside for it.
#[allow(dead_code)] // the music row asks it in a later step
pub fn playing() -> bool {
    player().0.is_some_and(|p| p.playing)
}

/// The player stands in for the user panel's music row when Spotify's own app plays: the plugin is
/// on and Spotify is linked to the account (or the links are being read again).
pub fn replaces_music_row() -> bool {
    on() && crate::now_playing::spotify::known().is_some_and(|(_, list)| list.is_none_or(|l| l.iter().any(|c| c.kind == "spotify")))
}

/// A control from the bar or a lyric line: shown at once, then sent (not in the demo): to Apple
/// Music on this computer when that is the song shown, else to Spotify.
fn control(ctx: &egui::Context, cx: &UiCx<'_>, op: Op) {
    let local = pl::apply(&op);
    if demo().is_none() {
        if local {
            crate::now_playing::control(op);
        } else {
            cx.cmd.send(Command::Spotify(SpotifyCommand::Player(op)));
        }
    }
    ctx.request_repaint();
}

/// Why a control is off, or None when it may be used.
fn locked(premium: Option<bool>) -> Option<&'static str> {
    (premium == Some(false)).then_some("Controlling Spotify needs Spotify Premium")
}

/// The album picture: the demo's own gradient (no URL), Apple Music's own (a `local-art:` key), else
/// `url` from the image cache at `px`.
fn cover(ctx: &egui::Context, cx: &mut UiCx<'_>, url: Option<&str>, px: u32) -> Option<egui::TextureId> {
    if demo().is_some() && url.is_none() {
        let id = egui::Id::unique("rc_spotify_demo_cover");
        let tex = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
            let c = |r, g, b| egui::Color32::from_rgb(r, g, b);
            let px = vec![c(238, 96, 84), c(246, 164, 82), c(148, 72, 178), c(232, 92, 128), c(64, 52, 140), c(108, 64, 160), c(24, 112, 150), c(40, 60, 120), c(76, 40, 110)];
            let tex = ctx.load_texture("rc_spotify_demo_cover", egui::ColorImage::new([3, 3], px), egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
            tex
        });
        return Some(tex.id());
    }
    // The cache would hand an unknown URL to the loader, so a local key never reaches it.
    if let Some(key) = url.filter(|u| u.starts_with(pl::LOCAL_ART)) {
        let small = px <= 8;
        let id = egui::Id::unique("rc_local_cover").with(small);
        let held = ctx.data_mut(|d| d.get_temp::<(String, egui::TextureHandle)>(id)).filter(|(k, _)| k == key);
        let (_, tex) = match held {
            Some(h) => h,
            None => {
                let img = pl::local_art(key, small)?;
                let tex = ctx.load_texture(if small { "rc_local_cover_small" } else { "rc_local_cover" }, (*img).clone(), egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(id, (key.to_owned(), tex.clone())));
                (key.to_owned(), tex)
            }
        };
        return Some(tex.id());
    }
    cx.images.get(ctx, url?, px, false).map(|t| t.id)
}

/// The made-up song of the demo, and its lyrics (written for it).
fn demo_player(now: Instant) -> Player {
    if let Some((p, ..)) = dumped() {
        return Player { playing: p.playing && !demo_has("paused"), repeat: if demo_has("track") { Repeat::Track } else { p.repeat }, ..p.clone() };
    }
    Player {
        source: Source::Spotify,
        track_id: Some("4uLU6hMCjMI75M1A2tKUQC".into()),
        title: "Rewriting it in Rust".into(),
        artists: vec!["Ferris and the Crabs".into()],
        album: "Zero-Cost Abstractions".into(),
        cover: None,
        cover_small: None,
        duration_ms: 221_000,
        progress_ms: 59_000,
        at: now,
        playing: !demo_has("paused"),
        shuffle: true,
        repeat: if demo_has("track") { Repeat::Track } else { Repeat::Context },
        volume: Some(64),
    }
}

const DEMO_LRC: &str = "[00:09.00]Woke up to the compiler humming in the light
[00:14.40]Every borrow checked and every lifetime right
[00:19.80]I wrote it once in C and it fell apart at night
[00:25.20]So I'm rewriting it in Rust
[00:31.00]
[00:36.50]Ferris on the shoreline with his claws held high
[00:41.90]Values moving out of scope, I never say goodbye
[00:47.30]Nothing left dangling when the threads run by
[00:52.70]Fearless, fearless, oh
[00:58.10]Hold my reference, don't you let it go
[01:03.40]Mutable or shared, but never both, you know
[01:08.80]The cargo's packed and ready and the tests are all aglow
[01:14.20]We're rewriting it in Rust
[01:20.00]
[01:25.60]Unsafe in the basement, locked behind a door
[01:31.00]Panics only when there's nothing left to unwrap for
[01:36.40]Zero-cost abstractions, give me nothing more
[01:41.80]Rewriting it in Rust";

/// The lyrics of `p`: the demo's, else LRCLIB's (one fetch per song, started here).
fn found(ctx: &egui::Context, p: &Player) -> lrc::Found {
    // No length (radio, a stream): LRCLIB would never match it, so nothing is sent.
    if p.duration_ms == 0 {
        return lrc::Found::Ready(Arc::new(lrc::Lyrics::Missing));
    }
    if demo().is_some() {
        if demo_has("loading") {
            return lrc::Found::Loading;
        }
        if demo_has("failed") {
            return lrc::Found::Failed("Couldn't reach LRCLIB. Check your connection, then try again.".into());
        }
        let lyrics = dumped().map_or_else(|| lrc::Lyrics::Synced(lrc::with_intro(lrc::parse_lrc(DEMO_LRC))), |d| (*d.2).clone());
        let lyrics = match lyrics {
            _ if demo_has("nolyrics") => lrc::Lyrics::Missing,
            lrc::Lyrics::Synced(l) if demo_has("plain") => lrc::Lyrics::Plain(l.into_iter().map(|l| l.text).skip_while(String::is_empty).collect()),
            l => l,
        };
        return lrc::Found::Ready(Arc::new(lyrics));
    }
    lrc::for_song(ctx, &song(p))
}

fn song(p: &Player) -> lrc::Song {
    lrc::Song { title: p.title.clone(), artist: p.artists.first().cloned().unwrap_or_default(), album: p.album.clone(), duration_ms: p.duration_ms }
}

/// Once per frame on the main screen: the UI wake for the backend, the demo's song, a failed
/// control as a toast.
pub fn frame(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if !on() {
        return;
    }
    crate::now_playing::spotify::attach(ctx);
    // The Apple Music session is read by the music listener (event driven; the music row may have started it).
    if demo().is_none() {
        crate::now_playing::start(ctx);
    }
    if demo().is_some() {
        static SEEDED: OnceLock<()> = OnceLock::new();
        SEEDED.get_or_init(|| {
            if demo_has("apple") {
                let caps = Caps { previous: true, next: true, seek: false, shuffle: false, repeat: false };
                pl::set_local(Some(Player { source: Source::AppleMusic(caps), track_id: None, volume: None, shuffle: false, repeat: Repeat::Off, ..demo_player(crate::config::clock_now()) }));
            } else {
                pl::set(Some(demo_player(crate::config::clock_now())));
            }
            pl::set_premium(Some(!demo_has("free") && dumped().is_none_or(|d| d.1 != Some(false))));
            if demo_has("lyrics") || demo_has("plain") || demo_has("nolyrics") || demo_has("loading") || demo_has("failed") {
                lyrics::front(ctx, cx);
            }
            if demo_has("behind") {
                lyrics::front(ctx, cx);
                lyrics::back(ctx);
            }
            if demo_has("split") {
                lyrics::split(ctx);
            }
        });
    }
    // RUSTCORD_DUMP (online screenshot runs): the dump's lyrics and small cover are fetched as the lyrics view would, without it open.
    static DUMP: OnceLock<bool> = OnceLock::new();
    if *DUMP.get_or_init(|| std::env::var_os("RUSTCORD_DUMP").is_some() && std::env::var_os("RUSTCORD_SCREENSHOT").is_some() && !crate::config::offline_mode())
        && let Some(p) = player().0
    {
        let _ = (lrc::for_song(ctx, &song(&p)), cover(ctx, cx, p.cover_small.as_deref(), 5));
    }
    if let Some(e) = pl::take_error() {
        cx.view.toast(e, true);
    }
    // Rustcord design: while the lyrics are open the cover's colours wash the aurora behind every pane (in over
    // LARGE, out over BASE).
    if crate::theme::is_rustcord() {
        let p = player().0;
        let t = crate::ui::motion::anim(ctx, egui::Id::unique("rc_lyrics_aurora"), p.is_some() && lyrics::is_open(cx), crate::ui::motion::LARGE, crate::ui::motion::BASE);
        if t > 0.0
            && let Some(tex) = p.and_then(|p| cover(ctx, cx, p.cover_small.as_deref(), 5))
        {
            crate::ui::glass::set_wash(ctx, tex, 0.55 * t);
        }
    }
}

/// RUSTCORD_DUMP: what plays, Premium and the lyrics the view holds for it, as the demo reads them back.
pub fn dump_json(p: &Player, premium: Option<bool>, lyrics: Option<&lrc::Lyrics>, now: Instant) -> serde_json::Value {
    use lrc::Lyrics::*;
    let lyrics = lyrics.and_then(|l| match l {
        Synced(lines) => Some(serde_json::json!({"kind": "synced", "lines": lines.iter().map(|l| serde_json::json!({"at_ms": l.at_ms, "text": l.text})).collect::<Vec<_>>()})),
        Plain(lines) => Some(serde_json::json!({"kind": "plain", "lines": lines})),
        Instrumental => Some(serde_json::json!({"kind": "instrumental"})),
        Missing => None,
    });
    serde_json::json!({"spotify": {
        "player": {"track_id": p.track_id, "title": p.title, "artists": p.artists, "album": p.album, "cover": p.cover, "cover_small": p.cover_small,
            "duration_ms": p.duration_ms, "progress_ms": p.position(now), "playing": p.playing, "shuffle": p.shuffle, "repeat": p.repeat.api(), "volume": p.volume},
        "premium": premium, "lyrics": lyrics}})
}

/// Writes the dump of what plays now (nothing when nothing plays); the login token is not part of it.
pub fn dump(path: &std::path::Path) {
    let (Some(p), premium) = pl::get() else { return eprintln!("rustcord: RUSTCORD_DUMP: nothing plays on Spotify") };
    let lyrics = match lrc::peek(&song(&p)) {
        Some(lrc::Found::Ready(l)) => Some((*l).clone()),
        _ => {
            eprintln!("rustcord: RUSTCORD_DUMP: the lyrics aren't loaded yet, use a later RUSTCORD_SCREENSHOT_FRAME");
            None
        }
    };
    if let Ok(s) = serde_json::to_string_pretty(&dump_json(&p, premium, lyrics.as_ref(), Instant::now()))
        && let Err(e) = std::fs::write(path, s)
    {
        eprintln!("rustcord: RUSTCORD_DUMP: {e}");
    }
}

/// The dump read back, its position counting on from `now`.
fn from_dump(v: &serde_json::Value, now: Instant) -> Option<Dumped> {
    let (s, p) = (&v["spotify"], &v["spotify"]["player"]);
    let text = |k: &str| p[k].as_str().map(str::to_owned);
    let lines = |l: &serde_json::Value| l["lines"].as_array().cloned().unwrap_or_default();
    let lyrics = match s["lyrics"]["kind"].as_str() {
        Some("synced") => lrc::Lyrics::Synced(lines(&s["lyrics"]).iter().map(|l| lrc::Line { at_ms: l["at_ms"].as_u64().unwrap_or(0), text: l["text"].as_str().unwrap_or_default().to_owned() }).collect()),
        Some("plain") => lrc::Lyrics::Plain(lines(&s["lyrics"]).iter().map(|l| l.as_str().unwrap_or_default().to_owned()).collect()),
        Some("instrumental") => lrc::Lyrics::Instrumental,
        _ => lrc::Lyrics::Missing,
    };
    let player = Player {
        source: Source::Spotify,
        track_id: text("track_id"),
        title: text("title")?,
        artists: p["artists"].as_array()?.iter().filter_map(|a| a.as_str().map(str::to_owned)).collect(),
        album: text("album").unwrap_or_default(),
        cover: text("cover"),
        cover_small: text("cover_small"),
        duration_ms: p["duration_ms"].as_u64()?,
        progress_ms: p["progress_ms"].as_u64().unwrap_or(0),
        at: now,
        playing: p["playing"].as_bool().unwrap_or(true),
        shuffle: p["shuffle"].as_bool().unwrap_or(false),
        repeat: Repeat::parse(p["repeat"].as_str().unwrap_or("off")),
        volume: p["volume"].as_u64().map(|v| v.min(100) as u8),
    };
    Some((player, s["premium"].as_bool(), Arc::new(lyrics)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_without_a_length_asks_for_no_lyrics() {
        let p = Player { duration_ms: 0, ..demo_player(Instant::now()) };
        assert!(matches!(found(&egui::Context::default(), &p), lrc::Found::Ready(l) if matches!(*l, lrc::Lyrics::Missing)));
    }

    #[test]
    fn dump_reads_back_the_same_player_and_lyrics() {
        let now = Instant::now();
        let at = now.checked_sub(std::time::Duration::from_secs(2)).unwrap_or(now);
        let p = Player { progress_ms: 12_000, at, playing: true, cover: Some("https://i.scdn.co/image/a".into()), cover_small: Some("https://i.scdn.co/image/b".into()), ..demo_player(now) };
        let lyrics = lrc::Lyrics::Synced(vec![lrc::Line { at_ms: 0, text: String::new() }, lrc::Line { at_ms: 9_000, text: "one".into() }]);
        let json = dump_json(&p, Some(false), Some(&lyrics), now);
        let (q, premium, l) = from_dump(&serde_json::from_str(&json.to_string()).unwrap(), now).unwrap();
        assert_eq!(q.progress_ms, 14_000); // the dump holds the position at its moment
        assert_eq!((premium, &*l), (Some(false), &lyrics));
    }
}
