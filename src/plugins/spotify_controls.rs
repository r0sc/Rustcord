//! SpotifyControls (Vencord's plugin of that name): while Spotify plays on the account, a player
//! above the user panel in place of its music row (`bar.rs`, `chip.rs`) and, from its lyrics
//! button, the song's lyrics in a tab of their own (`lyrics.rs`; LRCLIB through `lrc.rs`). What plays and the controls are
//! `now_playing::spotify::player`, polled by the backend only while this plugin is on. Spotify
//! takes the controls from Premium accounts only: without it they stay off and say so.
//!
//! Test hook `RUSTCORD_DEMO_SPOTIFY=<comma list>` (offline only, nothing is sent; it turns the
//! plugin on for the run): a made-up song playing at 0:59 with shuffle on and repeat on the
//! playlist. `paused`, `free` (no Premium: the controls off), `track` (repeat the song), `lyrics`
//! (the lyrics tab in front on its synced lyrics), `plain` (plain lyrics), `nolyrics` (none),
//! `loading` (still looking), `failed` (LRCLIB unreachable), `behind` (the tab behind the chat).

use super::{Plugin, enabled};
use crate::backend::{Command, SpotifyCommand};
use crate::now_playing::spotify::player::{self as pl, Op, Player, Repeat};
use crate::ui::UiCx;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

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

/// The player stands in for the user panel's music row when Spotify's own app plays: the plugin is
/// on and Spotify is linked to the account (or the links are being read again).
pub fn replaces_music_row() -> bool {
    on() && crate::now_playing::spotify::known().is_some_and(|(_, list)| list.is_none_or(|l| l.iter().any(|c| c.kind == "spotify")))
}

/// A control from the bar or a lyric line: shown at once, then sent (not in the demo).
fn control(ctx: &egui::Context, cx: &UiCx<'_>, op: Op) {
    pl::apply(&op);
    if demo().is_none() {
        cx.cmd.send(Command::Spotify(SpotifyCommand::Player(op)));
    }
    ctx.request_repaint();
}

/// Why a control is off, or None when it may be used.
fn locked(premium: Option<bool>) -> Option<&'static str> {
    (premium == Some(false)).then_some("Controlling Spotify needs Spotify Premium")
}

/// The album picture: the demo's own gradient, else `url` from the image cache at `px`.
fn cover(ctx: &egui::Context, cx: &mut UiCx<'_>, url: Option<&str>, px: u32) -> Option<egui::TextureId> {
    if demo().is_some() {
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
    cx.images.get(ctx, url?, px, false).map(|t| t.id)
}

/// The made-up song of the demo, and its lyrics (written for it).
fn demo_player(now: Instant) -> Player {
    Player {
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
    if demo().is_some() {
        if demo_has("loading") {
            return lrc::Found::Loading;
        }
        if demo_has("failed") {
            return lrc::Found::Failed("Couldn't reach LRCLIB. Check your connection, then try again.".into());
        }
        let lyrics = if demo_has("nolyrics") {
            lrc::Lyrics::Missing
        } else if demo_has("plain") {
            lrc::Lyrics::Plain(lrc::parse_lrc(DEMO_LRC).into_iter().map(|l| l.text).collect())
        } else {
            lrc::Lyrics::Synced(lrc::with_intro(lrc::parse_lrc(DEMO_LRC)))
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
    if demo().is_some() {
        static SEEDED: OnceLock<()> = OnceLock::new();
        SEEDED.get_or_init(|| {
            pl::set(Some(demo_player(Instant::now())));
            pl::set_premium(Some(!demo_has("free")));
            if demo_has("lyrics") || demo_has("plain") || demo_has("nolyrics") || demo_has("loading") || demo_has("failed") {
                lyrics::front(ctx, cx);
            }
            if demo_has("behind") {
                lyrics::front(ctx, cx);
                lyrics::back(ctx);
            }
        });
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
