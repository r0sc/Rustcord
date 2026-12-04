//! Spotify: what the user plays on Spotify as their activity, and Listen along on a friend's.
//! Both use the access token of the account's Spotify connection (`GET /users/@me/connections/
//! spotify/{id}/access-token`, `ApiClient::spotify_token`). The token lives in memory only, in
//! `auth::Secret` (redacted in `Debug`): never in the config, the cache, a log, a snapshot or an
//! error text. Spotify is spoken to with its own HTTP client, never the Discord one, so no
//! Discord header or token goes there.
//!
//! - My activity: the manager (`backend/spotify.rs`) goes by READY's connections (read again only after a
//!   change); while the Spotify one has
//!   "Display Spotify as your status" on (`show_activity`, the Connections page's switch), it asks
//!   Spotify what plays every `POLL`, and `own_activity()` holds the matching type 2 activity.
//!   The gateway (`gateway/conn.rs`) puts it into op 3 and sends at most one such update per
//!   `MIN_PRESENCE_GAP`. Nothing is sent while nothing plays or the status is Invisible.
//! - Listen along: one click on a friend's Spotify activity starts that track on the user's own
//!   Spotify at the same point (`PUT /v1/me/player/play`).
//!   Spotify allows it for Premium accounts only; the answer says so.
//! - SpotifyControls (`player`): while that plugin is on, what plays on the account and its
//!   controls, one request per click. Nothing else ever controls Spotify.
//!
//! UNCONFIRMED against a live account: the shape of the activity Discord accepts from a client
//! (`activity()`), and whether the Spotify token Discord hands out carries the playback scopes.
//!
//! OWNERSHIP: social engineer (docs/SOCIAL_DESIGN.md).

use crate::model::ConnectedAccount;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub mod player;

/// How often Spotify is asked what plays while the activity is on.
pub const POLL: Duration = Duration::from_secs(10);
/// The gateway's presence limit is 5 per 20 s; Spotify changes are sent at most this often.
pub const MIN_PRESENCE_GAP: Duration = Duration::from_secs(12);
/// A seek or a late poll shifts the start by more than this: the activity is sent again.
const DRIFT_MS: i64 = 3_000;
const API: &str = "https://api.spotify.com/v1/me/player";

/// What Spotify says plays (`GET /v1/me/player/currently-playing`).
#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    pub track_id: String,
    pub title: String,
    /// (id, name) in order.
    pub artists: Vec<(String, String)>,
    pub album: String,
    pub album_id: String,
    /// The id of the album picture on `i.scdn.co/image/`.
    pub image: Option<String>,
    pub duration_ms: u64,
    pub progress_ms: u64,
    pub context_uri: Option<String>,
}

/// A track id is 22 base-62 characters.
pub fn valid_track_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The track in an answer of the currently-playing endpoint; None when nothing plays right
/// now (paused, an ad, an episode, a local file, nothing).
pub fn parse_playback(v: &Value) -> Option<Playback> {
    if v["is_playing"] != true || v["currently_playing_type"] != "track" {
        return None;
    }
    let item = &v["item"];
    let track_id = item["id"].as_str().filter(|id| valid_track_id(id))?.to_owned();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let artists = item["artists"].as_array()?.iter().filter_map(|a| Some((a["id"].as_str()?.to_owned(), text(&a["name"])))).collect();
    let image = item["album"]["images"].as_array().and_then(|l| l.iter().find_map(|i| image_id(i["url"].as_str()?)));
    Some(Playback {
        track_id,
        title: text(&item["name"]),
        artists,
        album: text(&item["album"]["name"]),
        album_id: text(&item["album"]["id"]),
        image,
        duration_ms: item["duration_ms"].as_u64()?,
        progress_ms: v["progress_ms"].as_u64().unwrap_or(0),
        context_uri: v["context"]["uri"].as_str().map(str::to_owned),
    })
}

/// `https://i.scdn.co/image/<id>` -> the id (40 hex characters, as Discord's `spotify:` art).
fn image_id(url: &str) -> Option<String> {
    let id = url.strip_prefix("https://i.scdn.co/image/")?;
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_owned())
}

/// When the song began, as the activity says (Unix ms).
fn started_at(p: &Playback, now_ms: u64) -> u64 {
    now_ms.saturating_sub(p.progress_ms)
}

/// The type 2 activity for `p` at `now_ms`, the way Discord shows Spotify: the song as details,
/// the artists as state, the album art as `spotify:<image>`, the track as `sync_id`.
pub fn activity(p: &Playback, user_id: u64, now_ms: u64) -> Value {
    let start = started_at(p, now_ms);
    let artists = p.artists.iter().map(|a| a.1.as_str()).collect::<Vec<_>>().join("; ");
    let mut a = json!({
        "type": 2,
        "name": "Spotify",
        "details": p.title,
        "state": artists,
        "timestamps": {"start": start, "end": start + p.duration_ms},
        "sync_id": p.track_id,
        "party": {"id": format!("spotify:{user_id}")},
        // SYNC (16) and PLAY (32): others may listen along and play it.
        "flags": 48,
        "metadata": {
            "context_uri": p.context_uri,
            "album_id": p.album_id,
            "artist_ids": p.artists.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(),
        },
    });
    if let Some(image) = &p.image {
        a["assets"] = json!({"large_image": format!("spotify:{image}"), "large_text": p.album});
    }
    a
}

/// Whether the activity has to be sent again: another song, or the start moved (a seek).
/// `old` is what was last published with the time it was.
pub fn changed(old: Option<(&Playback, u64)>, new: Option<(&Playback, u64)>) -> bool {
    match (old, new) {
        (None, None) => false,
        (Some((a, at_a)), Some((b, at_b))) => {
            a.track_id != b.track_id || (started_at(a, at_a) as i64 - started_at(b, at_b) as i64).abs() > DRIFT_MS
        }
        _ => true,
    }
}

// ----- what the gateway reads

/// The activity op 3 carries; None while nothing plays or the activity is off.
static OWN: Mutex<Option<Value>> = Mutex::new(None);
static CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// Asks the manager to read the connection again (a Connections change, a Listen along).
static RECHECK: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// "Share detected activity" (settings 11.3): the song is part of it, so off means no activity.
static ALLOWED: AtomicBool = AtomicBool::new(true);

pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

/// Follows the sharing switch; a change wakes the manager and the gateway.
pub fn allow(on: bool) {
    if ALLOWED.swap(on, Ordering::Relaxed) != on {
        RECHECK.notify_one();
        CHANGED.notify_one();
    }
}

pub fn own_activity() -> Option<Value> {
    OWN.lock().ok()?.clone().filter(|_| allowed())
}

/// Sets what op 3 carries and wakes the gateway when it differs from before.
pub fn set_own(a: Option<Value>) {
    let Ok(mut slot) = OWN.lock() else { return };
    if *slot != a {
        *slot = a;
        CHANGED.notify_one();
    }
}

/// Resolves when `own_activity` changed.
pub async fn own_changed() {
    CHANGED.notified().await;
}

/// What the session told about me: my user id and my connections (READY's `connected_accounts`).
/// A USER_CONNECTIONS_UPDATE or a Connections change marks the list stale; the manager (or the
/// SpotifyControls player, which runs without the sharing switch) then reads it once
/// (`GET /users/@me/connections`) and stores the answer here.
#[derive(Debug)]
struct Known {
    me: u64,
    accounts: Vec<ConnectedAccount>,
    stale: bool,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn mark_stale(k: &mut Option<Known>) {
    if let Some(k) = k {
        k.stale = true;
    }
}

/// My id and my connections, the latter None while they are stale (to be read again).
fn view(k: Option<&Known>) -> Option<(u64, Option<Vec<ConnectedAccount>>)> {
    k.map(|k| (k.me, (!k.stale).then(|| k.accounts.clone())))
}

/// A new session (READY) brought my id and my connections (None: READY had no list, so it is
/// read once).
pub fn note_ready(me: u64, accounts: Option<Vec<ConnectedAccount>>) {
    if let Ok(mut k) = KNOWN.lock() {
        *k = Some(Known { me, stale: accounts.is_none(), accounts: accounts.unwrap_or_default() });
    }
    RECHECK.notify_one();
    player::wake();
}

/// The session ended: the next one starts from nothing (not with this account's id and connections).
pub fn forget() {
    if let Ok(mut k) = KNOWN.lock() {
        *k = None;
    }
}

/// My id, and my connections unless they must be read again; None before the first READY.
pub fn known() -> Option<(u64, Option<Vec<ConnectedAccount>>)> {
    view(KNOWN.lock().ok()?.as_ref())
}

/// The list the manager just read.
pub fn note_list(accounts: Vec<ConnectedAccount>) {
    if let Ok(mut k) = KNOWN.lock()
        && let Some(k) = k.as_mut()
    {
        (k.accounts, k.stale) = (accounts, false);
    }
    player::wake();
}

/// My connections changed (USER_CONNECTIONS_UPDATE, a Connections toggle): read them again.
pub fn recheck() {
    if let Ok(mut k) = KNOWN.lock() {
        mark_stale(&mut k);
    }
    RECHECK.notify_one();
    player::wake();
}

pub async fn rechecked() {
    RECHECK.notified().await;
}

// ----- Listen along

/// How a click on Listen along went.
#[derive(Clone, Debug, PartialEq)]
pub enum Along {
    Starting,
    Started,
    Failed(String),
}

/// Per user: the song the click was for, and how it went.
static ALONG: Mutex<Option<HashMap<u64, (String, Along)>>> = Mutex::new(None);
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Lets the backend wake the UI when a Listen along answers; called by the card that shows it.
pub fn attach(ctx: &egui::Context) {
    CTX.get_or_init(|| ctx.clone());
}

/// How the last Listen along on `user`'s song `track_id` went; None for another song.
pub fn along(user: u64, track_id: &str) -> Option<Along> {
    let m = ALONG.lock().ok()?;
    m.as_ref()?.get(&user).filter(|(t, _)| t == track_id).map(|(_, a)| a.clone())
}

pub fn set_along(user: u64, track_id: &str, state: Along) {
    if let Ok(mut m) = ALONG.lock() {
        m.get_or_insert_with(HashMap::new).insert(user, (track_id.to_owned(), state));
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Where in the song a click at `now_ms` lands, for a song that began at `start_ms` and lasts
/// until `end_ms`; None when it is over already.
pub fn along_position(start_ms: u64, end_ms: u64, now_ms: u64) -> Option<u64> {
    (now_ms < end_ms.saturating_sub(1_000)).then(|| now_ms.saturating_sub(start_ms))
}

/// The body of `PUT /v1/me/player/play`.
pub fn play_body(track_id: &str, position_ms: u64) -> Value {
    json!({"uris": [format!("spotify:track:{track_id}")], "position_ms": position_ms})
}

/// Why a Spotify call failed.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// 401: the token ran out, ask Discord for a new one.
    Token,
    /// 403 PREMIUM_REQUIRED.
    Premium,
    /// 404 NO_ACTIVE_DEVICE.
    NoDevice,
    /// 429 with Retry-After seconds.
    Limited(u64),
    Other(u16),
}

/// The failure a Spotify answer stands for. `body` is the error JSON (`{"error":{"reason":…}}`).
pub fn failure(status: u16, retry_after: Option<u64>, body: &str) -> Failure {
    let reason = serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"]["reason"].as_str().map(str::to_owned));
    match (status, reason.as_deref()) {
        (401, _) => Failure::Token,
        (_, Some("PREMIUM_REQUIRED")) => Failure::Premium,
        (_, Some("NO_ACTIVE_DEVICE")) | (404, _) => Failure::NoDevice,
        (429, _) => Failure::Limited(retry_after.unwrap_or(5).clamp(1, 120)),
        (s, _) => Failure::Other(s),
    }
}

impl Failure {
    /// What the card says (sentence case, no token, no raw body).
    pub fn message(&self) -> String {
        match self {
            Failure::Premium => "Listening along needs Spotify Premium.".into(),
            Failure::NoDevice => "Open Spotify on one of your devices first, then try again.".into(),
            Failure::Token => "Spotify did not accept the link to your account. Connect Spotify again in Connections.".into(),
            Failure::Limited(_) => "Spotify is busy. Try again in a moment.".into(),
            Failure::Other(s) => format!("Spotify answered with an error ({s})."),
        }
    }
}

// ----- the calls (Spotify's own client, the access token as a bearer only)

fn client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c.clone());
    }
    let c = reqwest::Client::builder().timeout(Duration::from_secs(10)).user_agent("Rustcord").build().map_err(|_| "no HTTP client".to_owned())?;
    Ok(CLIENT.get_or_init(|| c).clone())
}

async fn failed(r: reqwest::Response) -> Failure {
    let status = r.status().as_u16();
    let retry = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let body = r.text().await.unwrap_or_default();
    failure(status, retry, &body)
}

/// What plays now (None: nothing). A read only.
pub async fn current(token: &crate::auth::Secret) -> Result<Option<Playback>, Failure> {
    let r = client().map_err(|_| Failure::Other(0))?.get(format!("{API}/currently-playing")).bearer_auth(token.expose()).send().await.map_err(|_| Failure::Other(0))?;
    match r.status().as_u16() {
        204 => Ok(None),
        200 => Ok(parse_playback(&r.json::<Value>().await.map_err(|_| Failure::Other(200))?)),
        _ => Err(failed(r).await),
    }
}

/// Starts `track_id` at `position_ms` on the user's own Spotify. Only ever called from a click.
pub async fn play(token: &crate::auth::Secret, track_id: &str, position_ms: u64) -> Result<(), Failure> {
    let r = client().map_err(|_| Failure::Other(0))?.put(format!("{API}/play")).bearer_auth(token.expose()).json(&play_body(track_id, position_ms)).send().await.map_err(|_| Failure::Other(0))?;
    if r.status().is_success() { Ok(()) } else { Err(failed(r).await) }
}

#[cfg(test)]
mod known_tests {
    use super::*;

    #[test]
    fn a_new_session_starts_without_the_old_ones_id() {
        note_ready(42, Some(Vec::new()));
        assert!(matches!(known(), Some((42, Some(_)))));
        note_ready(43, None);
        assert!(matches!(known(), Some((43, None))), "no list in READY: to be read");
        forget();
        assert!(known().is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: &str = "4uLU6hMCjMI75M1A2tKUQC";
    const ART: &str = "ab67616d0000b2734f8ef2c2c1b3a9a1c4d5e6f7";

    #[test]
    fn the_song_is_not_published_while_activity_sharing_is_off() {
        set_own(Some(json!({"type": 2})));
        assert!(own_activity().is_some());
        allow(false);
        assert!(!allowed() && own_activity().is_none(), "11.3 off: nothing goes out");
        allow(true);
        assert!(own_activity().is_some());
        set_own(None);
    }

    fn answer() -> Value {
        json!({
            "is_playing": true, "progress_ms": 60000, "currently_playing_type": "track",
            "context": {"uri": "spotify:playlist:37i9dQZF1DX"},
            "item": {
                "id": TRACK, "name": "Borrow Checker Blues", "duration_ms": 180000, "type": "track",
                "artists": [{"id": "a1", "name": "The Lifetimes"}, {"id": "a2", "name": "Ferris"}],
                "album": {"id": "alb", "name": "Ownership", "images": [{"url": format!("https://i.scdn.co/image/{ART}"), "height": 640}]}
            }
        })
    }

    #[test]
    fn a_playing_track_parses_and_everything_else_is_nothing() {
        let p = parse_playback(&answer()).unwrap();
        assert_eq!((p.track_id.as_str(), p.title.as_str(), p.duration_ms, p.progress_ms), (TRACK, "Borrow Checker Blues", 180_000, 60_000));
        assert_eq!((p.artists.len(), p.image.as_deref(), p.context_uri.as_deref()), (2, Some(ART), Some("spotify:playlist:37i9dQZF1DX")));
        for (key, v) in [("is_playing", json!(false)), ("currently_playing_type", json!("episode")), ("currently_playing_type", json!("ad"))] {
            let mut a = answer();
            a[key] = v;
            assert_eq!(parse_playback(&a), None, "{key}");
        }
        let mut local = answer();
        local["item"]["id"] = Value::Null;
        assert_eq!(parse_playback(&local), None, "a local file has no id");
        let mut odd = answer();
        odd["item"]["album"]["images"] = json!([{"url": "https://evil.example/image/abc"}]);
        assert_eq!(parse_playback(&odd).unwrap().image, None, "only Spotify's own image host");
        assert_eq!(parse_playback(&Value::Null), None);
    }

    #[test]
    fn the_activity_has_the_shape_discord_shows() {
        let p = parse_playback(&answer()).unwrap();
        let a = activity(&p, 42, 1_000_000);
        assert_eq!((&a["type"], &a["name"], &a["details"], &a["state"]), (&json!(2), &json!("Spotify"), &json!("Borrow Checker Blues"), &json!("The Lifetimes; Ferris")));
        assert_eq!((&a["timestamps"]["start"], &a["timestamps"]["end"]), (&json!(940_000), &json!(1_120_000)));
        assert_eq!((&a["sync_id"], &a["party"]["id"], &a["flags"]), (&json!(TRACK), &json!("spotify:42"), &json!(48)));
        assert_eq!((&a["assets"]["large_image"], &a["assets"]["large_text"]), (&json!(format!("spotify:{ART}")), &json!("Ownership")));
        assert_eq!(a["metadata"]["artist_ids"], json!(["a1", "a2"]));
        // The art parses back to the CDN URL the cache allows.
        assert_eq!(crate::api::cdn::activity_asset_url(None, a["assets"]["large_image"].as_str().unwrap(), 64).unwrap(), format!("https://i.scdn.co/image/{ART}"));
    }

    #[test]
    fn it_is_sent_again_for_another_song_or_a_seek_only() {
        let p = parse_playback(&answer()).unwrap();
        let later = Playback { progress_ms: 70_000, ..p.clone() };
        // Ten seconds on, ten seconds further: the same start.
        assert!(!changed(Some((&p, 1_000_000)), Some((&later, 1_010_000))));
        // Ten seconds on, but 30 s further: seeked.
        assert!(changed(Some((&p, 1_000_000)), Some((&Playback { progress_ms: 90_000, ..p.clone() }, 1_010_000))));
        assert!(changed(Some((&p, 1)), Some((&Playback { track_id: "x".repeat(22), ..p.clone() }, 1))));
        assert!(changed(None, Some((&p, 1))) && changed(Some((&p, 1)), None) && !changed(None, None), "start and stop");
    }

    #[test]
    fn listen_along_lands_where_the_friend_is_and_only_while_it_plays() {
        assert_eq!(along_position(1_000, 181_000, 61_000), Some(60_000));
        assert_eq!(along_position(1_000, 181_000, 180_500), None, "about to end");
        assert_eq!(along_position(5_000, 185_000, 2_000), Some(0), "a clock a little behind");
        assert_eq!(play_body(TRACK, 60_000), json!({"uris": [format!("spotify:track:{TRACK}")], "position_ms": 60_000}));
        assert!(valid_track_id(TRACK) && !valid_track_id("../x") && !valid_track_id(&TRACK[1..]));
    }

    #[test]
    fn failures_say_what_to_do_and_never_show_the_body() {
        let premium = r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#;
        let no_device = r#"{"error":{"status":404,"message":"x","reason":"NO_ACTIVE_DEVICE"}}"#;
        assert_eq!(failure(403, None, premium), Failure::Premium);
        assert_eq!(failure(404, None, no_device), Failure::NoDevice);
        assert_eq!(failure(404, None, ""), Failure::NoDevice);
        assert_eq!(failure(401, None, "{}"), Failure::Token);
        assert_eq!(failure(429, Some(9999), ""), Failure::Limited(120));
        assert_eq!(failure(500, None, "<html>secret</html>"), Failure::Other(500));
        assert!(Failure::Premium.message().contains("Premium") && !Failure::Other(500).message().contains("secret"));
    }

    #[test]
    fn a_listen_along_answer_belongs_to_its_song() {
        set_along(7_001, TRACK, Along::Started);
        assert_eq!(along(7_001, TRACK), Some(Along::Started));
        assert_eq!(along(7_001, "otherotherotherother22"), None, "the friend moved on to another song");
        assert_eq!(along(7_002, TRACK), None);
    }

    #[test]
    fn my_connections_are_read_only_after_a_change() {
        let c = |kind: &str| ConnectedAccount { kind: kind.into(), ..Default::default() };
        let mut k = None;
        assert!(view(k.as_ref()).is_none(), "before READY nothing is known");
        mark_stale(&mut k);
        assert!(k.is_none());
        k = Some(Known { me: 7, accounts: vec![c("spotify")], stale: false });
        let (me, list) = view(k.as_ref()).unwrap();
        assert_eq!((me, list.map(|l| l.len())), (7, Some(1)), "READY's list is used as it is");
        mark_stale(&mut k);
        assert_eq!(view(k.as_ref()).map(|(me, list)| (me, list.is_none())), Some((7, true)), "stale: read again");
    }

    #[test]
    fn the_token_never_prints() {
        let t = crate::auth::Secret::new("BQDsecretaccesstoken".into());
        assert!(!format!("{t:?}").contains("secret"));
    }
}
