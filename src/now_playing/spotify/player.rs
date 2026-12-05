//! SpotifyControls' player: what Spotify plays on the account (`GET /v1/me/player`) and the
//! controls (`/v1/me/player/*`), with the token of the account's Spotify connection like the rest
//! of `spotify`. The backend task (`backend/spotify.rs` `player`) polls only while the plugin is
//! on: every `POLL_PLAYING` while a song plays (and once at its end), every `POLL_IDLE` otherwise;
//! between polls the UI counts the position on (`Player::position`). A control is one request
//! per click; Spotify takes them from Premium accounts only (`GET /v1/me` says which one this is).
//! The state lives here, behind a mutex, for the UI to read once per pass.

use super::{API, Failure, client, failed, valid_track_id};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often Spotify is asked while a song plays, and while nothing plays or it is paused.
pub const POLL_PLAYING: Duration = Duration::from_secs(15);
pub const POLL_IDLE: Duration = Duration::from_secs(30);
/// Back past this point, Previous starts the song over (as Spotify's own button does).
const RESTART_MS: u64 = 3_000;

/// Spotify's repeat modes, in the order the button steps through them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    Context,
    Track,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Repeat::Off => Repeat::Context,
            Repeat::Context => Repeat::Track,
            Repeat::Track => Repeat::Off,
        }
    }

    pub fn api(self) -> &'static str {
        match self {
            Repeat::Off => "off",
            Repeat::Context => "context",
            Repeat::Track => "track",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "context" => Repeat::Context,
            "track" => Repeat::Track,
            _ => Repeat::Off,
        }
    }
}

/// One control, as the UI asks for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Play,
    Pause,
    Next,
    Previous,
    Seek(u64),
    Shuffle(bool),
    Repeat(Repeat),
    Volume(u8),
}

/// What a local player takes from other apps (Spotify takes all; Premium stays `locked`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
    pub shuffle: bool,
    pub repeat: bool,
}

/// Where the song plays: on the Spotify account, or in Apple Music on this computer (read from the
/// system, never sent anywhere).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Spotify,
    AppleMusic(Caps),
}

/// What plays on the account (or in Apple Music), as the last poll found it.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub source: Source,
    /// None for a local file (no Open in Spotify then).
    pub track_id: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    /// The album picture (about 300 px) and its smallest size, as `i.scdn.co` URLs.
    pub cover: Option<String>,
    pub cover_small: Option<String>,
    pub duration_ms: u64,
    /// The position at `at`.
    pub progress_ms: u64,
    pub at: Instant,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// None when the device has no volume Spotify can set.
    pub volume: Option<u8>,
}

impl Player {
    /// The position at `now`: counted on from the last poll while playing, never past the end.
    pub fn position(&self, now: Instant) -> u64 {
        let run = if self.playing { u64::try_from(now.saturating_duration_since(self.at).as_millis()).unwrap_or(u64::MAX) } else { 0 };
        self.progress_ms.saturating_add(run).min(self.duration_ms)
    }

    /// Time until the song ends while it plays.
    pub fn until_end(&self, now: Instant) -> Option<Duration> {
        self.playing.then(|| Duration::from_millis(self.duration_ms - self.position(now)))
    }

    pub fn artist_line(&self) -> String {
        self.artists.join(", ")
    }

    /// The song on open.spotify.com (OpenInApp turns it into the app's link).
    pub fn url(&self) -> Option<String> {
        self.track_id.as_ref().map(|id| format!("https://open.spotify.com/track/{id}"))
    }

    /// Why this player can't take `op` (None: it can). Spotify takes everything (Premium is `locked`'s
    /// business); Apple Music takes what its app lets other apps do, and no volume.
    pub fn refuses(&self, op: &Op) -> Option<&'static str> {
        let Source::AppleMusic(c) = self.source else { return None };
        let ok = match op {
            Op::Play | Op::Pause => true,
            Op::Previous => c.previous,
            Op::Next => c.next,
            Op::Seek(_) => c.seek,
            Op::Shuffle(_) => c.shuffle,
            Op::Repeat(_) => c.repeat,
            Op::Volume(_) => false,
        };
        (!ok).then_some("Apple Music doesn't take this from other apps")
    }

    /// What the Previous button sends at `now`. Spotify has no restart of its own, so past 3 s it seeks
    /// to 0; a local app's own Previous restarts the song first.
    pub fn previous(&self, now: Instant) -> Op {
        match self.source {
            Source::Spotify => previous_op(self.position(now)),
            Source::AppleMusic(_) => Op::Previous,
        }
    }

    /// Whether `new` (read at `new.at`) is the same song in the same state, with a position that agrees
    /// with the counted-on one: less than `ahead_ms` ahead of it and less than 1.5 s behind it.
    pub fn keeps(&self, new: &Player, ahead_ms: u64) -> bool {
        let (counted, read) = (self.position(new.at), new.progress_ms);
        self == &Player { at: self.at, progress_ms: self.progress_ms, ..new.clone() } && read.saturating_sub(counted) < ahead_ms && counted.saturating_sub(read) < 1_500
    }

    /// The state right after `op` went out, shown until the next poll says otherwise.
    pub fn after(&mut self, op: &Op, now: Instant) {
        let pos = self.position(now);
        (self.progress_ms, self.at) = (pos, now);
        match *op {
            Op::Play => self.playing = true,
            Op::Pause => self.playing = false,
            Op::Seek(ms) => self.progress_ms = ms.min(self.duration_ms),
            Op::Shuffle(on) => self.shuffle = on,
            Op::Repeat(r) => self.repeat = r,
            Op::Volume(v) => self.volume = self.volume.map(|_| v.min(100)),
            // Another song: the poll that follows brings it.
            Op::Next | Op::Previous => {}
        }
    }
}

/// When to poll next after `p` was read at `now`: at the song's end while it plays (not sooner than
/// 2 s), at most `POLL_PLAYING` on; `POLL_IDLE` while paused or nothing plays.
pub fn poll_after(p: Option<&Player>, now: Instant) -> Duration {
    match p.and_then(|p| p.until_end(now)) {
        Some(end) => POLL_PLAYING.min((end + Duration::from_millis(800)).max(Duration::from_secs(2))),
        None => POLL_IDLE,
    }
}

/// What the Previous button does at `position_ms`: back to the start, or the song before.
pub fn previous_op(position_ms: u64) -> Op {
    if position_ms > RESTART_MS { Op::Seek(0) } else { Op::Previous }
}

/// The `/v1/me/player` answer as a `Player` fetched at `at`; None without a song (no device,
/// an ad, an episode).
// shortcut: podcasts are left out (they need `additional_types=episode`); add them if asked for.
pub fn parse(v: &Value, at: Instant) -> Option<Player> {
    let item = &v["item"];
    if v["currently_playing_type"] != "track" || item["type"] != "track" {
        return None;
    }
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let images: Vec<String> = item["album"]["images"].as_array().map(|l| l.iter().filter_map(|i| i["url"].as_str().filter(|u| image_url(u)).map(str::to_owned)).collect()).unwrap_or_default();
    let device = &v["device"];
    let volume = (device["supports_volume"] != false).then(|| device["volume_percent"].as_u64()).flatten().map(|p| p.min(100) as u8);
    Some(Player {
        source: Source::Spotify,
        track_id: item["id"].as_str().filter(|id| valid_track_id(id)).map(str::to_owned),
        title: text(&item["name"]),
        artists: item["artists"].as_array().map(|l| l.iter().map(|a| text(&a["name"])).filter(|n| !n.is_empty()).collect()).unwrap_or_default(),
        album: text(&item["album"]["name"]),
        // Largest first: the middle one is about 300 px.
        cover: images.get(1).or(images.first()).cloned(),
        cover_small: images.last().cloned(),
        duration_ms: item["duration_ms"].as_u64()?,
        progress_ms: v["progress_ms"].as_u64().unwrap_or(0),
        at,
        playing: v["is_playing"] == true,
        shuffle: v["shuffle_state"] == true,
        repeat: Repeat::parse(v["repeat_state"].as_str().unwrap_or_default()),
        volume,
    })
}

/// Only Spotify's own image host, as the image cache allows.
fn image_url(u: &str) -> bool {
    u.strip_prefix("https://i.scdn.co/image/").is_some_and(|id| !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The method and URL of `op`.
pub fn request(op: &Op) -> (reqwest::Method, String) {
    use reqwest::Method as M;
    match op {
        Op::Play => (M::PUT, format!("{API}/play")),
        Op::Pause => (M::PUT, format!("{API}/pause")),
        Op::Next => (M::POST, format!("{API}/next")),
        Op::Previous => (M::POST, format!("{API}/previous")),
        Op::Seek(ms) => (M::PUT, format!("{API}/seek?position_ms={ms}")),
        Op::Shuffle(on) => (M::PUT, format!("{API}/shuffle?state={on}")),
        Op::Repeat(r) => (M::PUT, format!("{API}/repeat?state={}", r.api())),
        Op::Volume(v) => (M::PUT, format!("{API}/volume?volume_percent={}", v.min(&100))),
    }
}

/// What the player says when a control failed (sentence case, never the body).
pub fn message(f: &Failure) -> String {
    match f {
        Failure::Premium => "Controlling Spotify needs Spotify Premium.".into(),
        Failure::NoDevice => "Spotify isn't playing on any of your devices right now.".into(),
        Failure::Limited(_) => "Spotify is busy. Try again in a moment.".into(),
        f => f.message(),
    }
}

// ----- the shared state

#[derive(Default)]
struct Shared {
    player: Option<Player>,
    /// From `GET /v1/me` (None: not known, the controls stay on until Spotify refuses one).
    premium: Option<bool>,
    /// The last failed control, for one toast.
    error: Option<String>,
    /// What Apple Music plays on this computer (the listener thread in `now_playing` fills it).
    local: Option<Player>,
    /// Whether the local song was the one shown last (when both play or both are paused, it stays).
    last_local: bool,
    /// The local cover: its generation, at 96 px and at 5 px.
    art: Option<(u64, Arc<egui::ColorImage>, Arc<egui::ColorImage>)>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { player: None, premium: None, error: None, local: None, last_local: false, art: None });
static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// The prefix of a local cover's key in `Player::cover` (`local-art:<generation>`): the picture comes
/// from `local_art`, never from the image cache or the network.
pub const LOCAL_ART: &str = "local-art:";
/// A local read this far ahead of the counted-on position moves it. Apple Music reports whole seconds,
/// which can only read behind the truth, so a read that is ahead proves the count is late.
const LOCAL_AHEAD_MS: u64 = 250;

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    f(&mut SHARED.lock().unwrap_or_else(|e| e.into_inner()))
}

fn repaint() {
    if let Some(ctx) = super::CTX.get() {
        ctx.request_repaint_after_for(Duration::from_millis(1), egui::ViewportId::ROOT);
    }
}

/// Which song shows: `Some(true)` the local one. Exactly one playing wins; both or neither: the one
/// shown last (it starts on Spotify), so nothing flips back and forth.
fn pick(spotify_playing: Option<bool>, local_playing: Option<bool>, last_local: bool) -> Option<bool> {
    match (spotify_playing, local_playing) {
        (None, None) => None,
        (Some(_), None) => Some(false),
        (None, Some(_)) => Some(true),
        (Some(s), Some(l)) => Some(if s == l { last_local } else { l }),
    }
}

/// `pick` on the stored players; remembers the choice.
fn shown(s: &mut Shared) -> Option<bool> {
    let local = pick(s.player.as_ref().map(|p| p.playing), s.local.as_ref().map(|p| p.playing), s.last_local)?;
    s.last_local = local;
    Some(local)
}

/// The shown player and whether the account has Premium (None for a local song: nothing is locked).
pub fn get() -> (Option<Player>, Option<bool>) {
    with(get_in)
}

fn get_in(s: &mut Shared) -> (Option<Player>, Option<bool>) {
    match shown(s) {
        Some(true) => (s.local.clone(), None),
        Some(false) => (s.player.clone(), s.premium),
        None => (None, s.premium),
    }
}

/// Stores `p` in `slot` unless it keeps what is counted on (see `Player::keeps`); whether it changed.
fn store(slot: &mut Option<Player>, p: Option<Player>, ahead_ms: u64) -> bool {
    // Same song, same state: only the clock moved, keep what is counted on.
    let same = match (&*slot, &p) {
        (Some(a), Some(b)) => a.keeps(b, ahead_ms),
        (None, None) => true,
        _ => false,
    };
    if !same {
        *slot = p;
    }
    !same
}

/// A poll's answer; wakes the UI only when it changed. Never touches the local song.
pub fn set(p: Option<Player>) {
    if with(|s| store(&mut s.player, p, 1_500)) {
        repaint();
    }
}

/// What Apple Music plays now (None: nothing, or the app is closed); wakes the UI only when it changed.
pub fn set_local(p: Option<Player>) {
    if with(|s| store(&mut s.local, p, LOCAL_AHEAD_MS)) {
        repaint();
    }
}

/// A new local cover at 96 px and at 5 px; the key to put in `Player::cover` and `cover_small`.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows reader sets it so far
pub fn set_local_art(big: egui::ColorImage, small: egui::ColorImage) -> String {
    with(|s| {
        let generation = s.art.as_ref().map_or(0, |a| a.0) + 1;
        s.art = Some((generation, Arc::new(big), Arc::new(small)));
        format!("{LOCAL_ART}{generation}")
    })
}

/// The local cover of `key`, only while it is the current one.
pub fn local_art(key: &str, small: bool) -> Option<Arc<egui::ColorImage>> {
    let generation: u64 = key.strip_prefix(LOCAL_ART)?.parse().ok()?;
    with(|s| s.art.as_ref().filter(|a| a.0 == generation).map(|a| if small { a.2.clone() } else { a.1.clone() }))
}

pub fn set_premium(p: Option<bool>) {
    if with(|s| std::mem::replace(&mut s.premium, p) != p) {
        repaint();
    }
}

/// Shows `op` at once (before the app answers) on the shown song; true when that is the local one.
pub fn apply(op: &Op) -> bool {
    with(|s| apply_at(s, op, Instant::now()))
}

fn apply_at(s: &mut Shared, op: &Op, now: Instant) -> bool {
    let Some(local) = shown(s) else { return false };
    if let Some(p) = if local { s.local.as_mut() } else { s.player.as_mut() } {
        p.after(op, now);
    }
    local
}

pub fn fail(why: String) {
    with(|s| s.error = Some(why));
    repaint();
}

pub fn take_error() -> Option<String> {
    with(|s| s.error.take())
}

/// Wakes the poll (the plugin was switched, a control went out, the connections changed).
pub fn wake() {
    WAKE.notify_one();
}

pub async fn woken() {
    WAKE.notified().await;
}

// ----- the calls

/// What plays on the account (None: no active device or nothing to show).
pub async fn fetch(token: &crate::auth::Secret) -> Result<Option<Player>, Failure> {
    let r = client().map_err(|_| Failure::Other(0))?.get(API).bearer_auth(token.expose()).send().await.map_err(|_| Failure::Other(0))?;
    match r.status().as_u16() {
        204 => Ok(None),
        200 => Ok(parse(&r.json::<Value>().await.map_err(|_| Failure::Other(200))?, Instant::now())),
        _ => Err(failed(r).await),
    }
}

/// Whether the account has Premium (`GET /v1/me` `product`).
pub async fn premium(token: &crate::auth::Secret) -> Result<bool, Failure> {
    let r = client().map_err(|_| Failure::Other(0))?.get("https://api.spotify.com/v1/me").bearer_auth(token.expose()).send().await.map_err(|_| Failure::Other(0))?;
    if !r.status().is_success() {
        return Err(failed(r).await);
    }
    Ok(r.json::<Value>().await.map_err(|_| Failure::Other(200))?["product"] == "premium")
}

/// One control. Only ever called from a click.
pub async fn send(token: &crate::auth::Secret, op: &Op) -> Result<(), Failure> {
    let (method, url) = request(op);
    let r = client().map_err(|_| Failure::Other(0))?.request(method, url).bearer_auth(token.expose()).header(reqwest::header::CONTENT_LENGTH, 0).send().await.map_err(|_| Failure::Other(0))?;
    if r.status().is_success() { Ok(()) } else { Err(failed(r).await) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer() -> Value {
        json!({
            "is_playing": true, "progress_ms": 60000, "currently_playing_type": "track", "shuffle_state": true, "repeat_state": "context",
            "device": {"volume_percent": 64, "supports_volume": true},
            "item": {
                "id": "4uLU6hMCjMI75M1A2tKUQC", "type": "track", "name": "Borrow Checker Blues", "duration_ms": 180000,
                "artists": [{"name": "The Lifetimes"}, {"name": "Ferris"}],
                "album": {"name": "Ownership", "images": [
                    {"url": "https://i.scdn.co/image/big"}, {"url": "https://i.scdn.co/image/mid"}, {"url": "https://i.scdn.co/image/small"}]}
            }
        })
    }

    #[test]
    fn the_player_answer_parses_with_its_modes() {
        let p = parse(&answer(), Instant::now()).unwrap();
        assert_eq!((p.title.as_str(), p.artist_line().as_str(), p.duration_ms, p.progress_ms), ("Borrow Checker Blues", "The Lifetimes, Ferris", 180_000, 60_000));
        assert_eq!((p.playing, p.shuffle, p.repeat, p.volume), (true, true, Repeat::Context, Some(64)));
        assert_eq!((p.cover.as_deref(), p.cover_small.as_deref()), (Some("https://i.scdn.co/image/mid"), Some("https://i.scdn.co/image/small")));
        assert_eq!(p.url().as_deref(), Some("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"));
        let mut a = answer();
        a["device"]["supports_volume"] = json!(false);
        a["item"]["album"]["images"] = json!([{"url": "https://evil.example/x"}]);
        a["item"]["id"] = Value::Null;
        let p = parse(&a, Instant::now()).unwrap();
        assert_eq!((p.volume, p.cover.as_deref(), p.url()), (None, None, None), "no volume, foreign art and a local file");
        a["currently_playing_type"] = json!("episode");
        assert!(parse(&a, Instant::now()).is_none());
        assert!(parse(&Value::Null, Instant::now()).is_none());
    }

    #[test]
    fn the_position_counts_on_while_playing_and_stops_at_the_end() {
        let at = Instant::now();
        let mut p = parse(&answer(), at).unwrap();
        assert_eq!(p.position(at + Duration::from_millis(2_500)), 62_500);
        assert_eq!(p.position(at + Duration::from_secs(600)), 180_000, "never past the end");
        assert_eq!(p.until_end(at + Duration::from_secs(20)), Some(Duration::from_secs(100)));
        p.after(&Op::Pause, at + Duration::from_secs(1));
        assert_eq!((p.position(at + Duration::from_secs(9)), p.until_end(at)), (61_000, None), "paused: it stands");
        p.after(&Op::Seek(999_999), at + Duration::from_secs(2));
        assert_eq!(p.position(at + Duration::from_secs(3)), 180_000);
        p.after(&Op::Play, at + Duration::from_secs(2));
        p.after(&Op::Seek(10_000), at + Duration::from_secs(2));
        assert_eq!(p.position(at + Duration::from_secs(3)), 11_000);
        p.after(&Op::Volume(250), at);
        assert_eq!(p.volume, Some(100));
    }

    fn apple(c: Caps, playing: bool, at: Instant) -> Player {
        Player { source: Source::AppleMusic(c), track_id: None, volume: None, playing, ..parse(&answer(), at).unwrap() }
    }

    const NONE: Caps = Caps { previous: false, next: false, seek: false, shuffle: false, repeat: false };

    #[test]
    fn keeps_follows_the_window_of_its_source() {
        let at = Instant::now();
        let a = parse(&answer(), at).unwrap();
        let read = |ms: u64, later: u64| Player { at: at + Duration::from_millis(later), progress_ms: 60_000 + ms, ..a.clone() };
        // After 1 s the count is at 61 s: a read 1.4 s ahead or behind it is the same, 1.5 s is a new read.
        assert!(a.keeps(&read(2_400, 1_000), 1_500) && a.keeps(&read(0, 1_499), 1_500));
        assert!(!a.keeps(&read(2_500, 1_000), 1_500) && !a.keeps(&read(0, 1_500), 1_500));
        // A local read re-anchors on a lead of 250 ms, still on a lag of 1.5 s.
        assert!(a.keeps(&read(1_249, 1_000), LOCAL_AHEAD_MS) && !a.keeps(&read(1_250, 1_000), LOCAL_AHEAD_MS));
        assert!(a.keeps(&read(0, 1_499), LOCAL_AHEAD_MS) && !a.keeps(&read(0, 1_500), LOCAL_AHEAD_MS));
        assert!(!a.keeps(&Player { title: "Other".into(), ..read(0, 0) }, 1_500), "another song");
        assert!(!a.keeps(&Player { playing: false, ..read(0, 0) }, 1_500), "another state");
        assert!(!a.keeps(&Player { source: Source::AppleMusic(NONE), ..read(0, 0) }, 1_500), "another source");
    }

    #[test]
    fn the_shown_song_is_the_playing_one_else_the_last_shown() {
        // (spotify, local, last_local) -> local shown?
        assert_eq!(pick(None, None, true), None);
        assert_eq!(pick(Some(false), None, true), Some(false));
        assert_eq!(pick(None, Some(true), false), Some(true));
        assert_eq!(pick(Some(true), Some(false), true), Some(false), "only Spotify plays");
        assert_eq!(pick(Some(false), Some(true), false), Some(true), "only Apple Music plays");
        for last in [false, true] {
            assert_eq!(pick(Some(true), Some(true), last), Some(last), "both play: the last stays");
            assert_eq!(pick(Some(false), Some(false), last), Some(last), "both paused: the last stays");
        }
    }

    #[test]
    fn apple_music_refuses_what_its_caps_do_not_allow() {
        let at = Instant::now();
        let spotify = parse(&answer(), at).unwrap();
        for op in [Op::Play, Op::Next, Op::Seek(5), Op::Volume(3), Op::Shuffle(true), Op::Repeat(Repeat::Track)] {
            assert_eq!(spotify.refuses(&op), None);
        }
        let all = Caps { previous: true, next: true, seek: true, shuffle: true, repeat: true };
        let (a, b) = (apple(all, true, at), apple(Caps { previous: true, next: true, ..NONE }, true, at));
        let ops = [Op::Previous, Op::Next, Op::Seek(5), Op::Shuffle(true), Op::Repeat(Repeat::Off)];
        assert!(ops.iter().all(|op| a.refuses(op).is_none()));
        assert_eq!(ops.iter().map(|op| b.refuses(op).is_some()).collect::<Vec<_>>(), [false, false, true, true, true]);
        assert_eq!(a.refuses(&Op::Volume(5)), Some("Apple Music doesn't take this from other apps"));
        assert!([Op::Play, Op::Pause].iter().all(|op| apple(NONE, false, at).refuses(op).is_none()), "play and pause always");
    }

    #[test]
    fn previous_restarts_only_on_spotify() {
        let at = Instant::now();
        let (s, a) = (parse(&answer(), at).unwrap(), apple(NONE, true, at));
        assert_eq!((s.previous(at), a.previous(at)), (Op::Seek(0), Op::Previous), "a minute in");
        assert_eq!(Player { progress_ms: 1_000, ..s }.previous(at), Op::Previous);
    }

    #[test]
    fn the_shown_song_is_the_one_a_control_and_the_premium_flag_reach() {
        let at = Instant::now();
        let mut s = Shared { player: Some(Player { playing: false, ..parse(&answer(), at).unwrap() }), premium: Some(false), ..Shared::default() };
        assert_eq!(get_in(&mut s).1, Some(false));
        assert!(!apply_at(&mut s, &Op::Shuffle(false), at), "Spotify shown");
        s.local = Some(apple(NONE, true, at));
        let (p, premium) = get_in(&mut s);
        assert_eq!((p.map(|p| p.source), premium), (Some(Source::AppleMusic(NONE)), None), "no Premium lock on a local song");
        assert!(apply_at(&mut s, &Op::Pause, at), "the local one is shown");
        assert!(!s.local.as_ref().unwrap().playing);
        // Both paused now: the local one stays shown; a Spotify that plays takes over.
        assert!(get_in(&mut s).0.is_some_and(|p| p.source != Source::Spotify));
        s.player.as_mut().unwrap().playing = true;
        assert_eq!(get_in(&mut s).0.map(|p| p.source), Some(Source::Spotify));
        s.player = None;
        s.local = None;
        assert_eq!((get_in(&mut s).0, apply_at(&mut s, &Op::Play, at)), (None, false));
    }

    #[test]
    fn a_local_song_and_its_cover_are_stored_apart_from_spotifys() {
        let at = Instant::now();
        let mut s = Shared::default();
        let a = apple(NONE, true, at);
        assert!(store(&mut s.local, Some(a.clone()), LOCAL_AHEAD_MS) && !store(&mut s.local, Some(a), LOCAL_AHEAD_MS));
        assert!(store(&mut s.local, None, LOCAL_AHEAD_MS) && s.player.is_none(), "Spotify's slot is not touched");
        let img = |n| egui::ColorImage::filled([n, n], egui::Color32::RED);
        set_local_art(img(2), img(1));
        let key = set_local_art(img(4), img(3));
        assert!(key.starts_with(LOCAL_ART));
        assert_eq!(local_art(&key, false).map(|i| i.size), Some([4, 4]));
        assert_eq!(local_art(&key, true).map(|i| i.size), Some([3, 3]));
        assert!(local_art(&format!("{LOCAL_ART}1"), false).is_none(), "an old key");
        assert!(local_art("https://i.scdn.co/image/a", false).is_none() && local_art("local-art:x", false).is_none());
    }

    #[test]
    fn repeat_steps_off_context_track_and_back() {
        let mut r = Repeat::default();
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(r);
            r = r.next();
        }
        assert_eq!(seen, [Repeat::Off, Repeat::Context, Repeat::Track, Repeat::Off]);
        for r in [Repeat::Off, Repeat::Context, Repeat::Track] {
            assert_eq!(Repeat::parse(r.api()), r);
        }
    }

    #[test]
    fn every_control_has_its_request() {
        use reqwest::Method as M;
        assert_eq!(request(&Op::Play), (M::PUT, format!("{API}/play")));
        assert_eq!(request(&Op::Previous), (M::POST, format!("{API}/previous")));
        assert_eq!(request(&Op::Seek(61_000)).1, format!("{API}/seek?position_ms=61000"));
        assert_eq!(request(&Op::Shuffle(false)).1, format!("{API}/shuffle?state=false"));
        assert_eq!(request(&Op::Repeat(Repeat::Track)).1, format!("{API}/repeat?state=track"));
        assert_eq!(request(&Op::Volume(130)).1, format!("{API}/volume?volume_percent=100"));
        assert_eq!((previous_op(2_000), previous_op(40_000)), (Op::Previous, Op::Seek(0)), "back to the start past 3 s");
        let at = Instant::now();
        let p = parse(&answer(), at).unwrap();
        assert_eq!(poll_after(Some(&p), at), POLL_PLAYING, "two minutes left");
        assert_eq!(poll_after(Some(&p), at + Duration::from_millis(115_000)), Duration::from_millis(5_800), "once at the end");
        assert_eq!(poll_after(Some(&p), at + Duration::from_secs(200)), Duration::from_secs(2), "stuck at the end: not faster");
        assert_eq!(poll_after(Some(&Player { playing: false, ..p }), at), POLL_IDLE);
        assert_eq!(poll_after(None, at), POLL_IDLE);
        assert!(message(&Failure::Premium).contains("Premium") && !message(&Failure::Other(500)).contains('{'));
    }
}
