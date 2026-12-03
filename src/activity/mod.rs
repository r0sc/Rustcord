//! Activities like the official desktop client: game detection (a background thread lists
//! processes, `scan.rs`, and matches them against the detectable-games list, `detect.rs`, plus
//! the games I added), my game, and Rustcord's own "Playing Rustcord" (a local switch), in op 3 while "Share detected activity" (settings 11.3) is on,
//! and a picture for everyone's activity: rich-presence art, Spotify album art, else the
//! application's icon, else the type icon (drawn by the UI).
//!
//! Traffic, all through the rate limiter: `GET /games/detectable` at most once a day (saved
//! compact on disk), `GET /applications/public` once per application id that is shown without
//! art (batched; answers saved on disk), and one op 3 per change of the game I share or of Rustcord's own presence. The
//! Registered Games list stays on this device. A game's own rich presence comes from `crate::rpc`
//! (the local game pipe) and goes into the same op 3, before my detected game.
//!
//! OWNERSHIP: activities engineer.

pub mod hang;
mod detect;
mod scan;

pub use detect::Table;
pub use scan::{Service, Window, table_path};
// The game overlay's foreground watcher asks the same two questions as the scan (ui/overlay).
#[cfg(windows)]
pub(crate) use scan::{image as process_image, processes};

use crate::api::cdn;
use crate::backend::{Command, CommandSender, ConnState};
use crate::model::{Activity, Id, RichPresence};
use crate::rpc::RpcRequest;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

pub use detect::{file_name, stale as table_stale};

/// Past this many answered app icons the memory cache starts over.
const MAX_ICONS: usize = 2000;
/// App icons asked for but not sent yet (rows shown while connected).
const MAX_WANTED: usize = 100;
/// A button whose URLs come later than this after the click is not opened any more.
const OPEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Whose rich-presence buttons: (user, presence session, application).
pub type ButtonKey = (Id, String, Id);

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// My game as op 3 carries it (type 0).
#[derive(Clone, Debug, PartialEq)]
pub struct GameActivity {
    pub name: String,
    pub application_id: Option<Id>,
    /// When the game's process started (unix ms).
    pub start_ms: u64,
}

impl GameActivity {
    /// As a presence shows it.
    pub fn to_activity(&self) -> Activity {
        let rich = RichPresence { start: Some(self.start_ms), application_id: self.application_id, ..Default::default() };
        Activity { kind: 0, name: self.name.clone(), rich: Some(Box::new(rich)) }
    }
}

/// What op 3 says about Rustcord itself (type 0, after my game): see `FEATURES_NOTES` §1.3.
pub const APP_DETAILS: &str = "Third-party client, built in Rust";
/// Rustcord's presence button: label and link.
pub const APP_BUTTON: (&str, &str) = ("Get Rustcord", "https://getrustcord.netlify.app/");
/// Rustcord's own Discord application (the R icon): its presence uses it unless the user set
/// their own in Settings > Activity privacy.
pub const RUSTCORD_APP_ID: Id = Id(1575590836601753835);

/// When this process started (unix ms): a reconnect keeps the timer.
static STARTED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// "Playing Rustcord" as op 3 carries it. Nothing personal: version and uptime only.
#[derive(Clone, Debug, PartialEq)]
pub struct AppActivity {
    /// Only when the user set one (Settings > Activity privacy): its icon becomes the picture.
    pub application_id: Option<Id>,
    pub start_ms: u64,
}

impl AppActivity {
    /// As a presence shows it. The "Get Rustcord" button only with an Application ID: others'
    /// clients look its link up by application (`FEATURES_NOTES` §1.3).
    pub fn to_activity(&self) -> Activity {
        let state = format!("Version {}", env!("CARGO_PKG_VERSION"));
        let button = |s: &str| self.application_id.map(|_| s.to_owned()).into_iter().collect();
        let rich = RichPresence {
            details: Some(APP_DETAILS.into()),
            state: Some(state),
            start: Some(self.start_ms),
            application_id: self.application_id,
            buttons: button(APP_BUTTON.0),
            button_urls: button(APP_BUTTON.1),
            ..Default::default()
        };
        Activity { kind: 0, name: crate::config::APP_NAME.into(), rich: Some(Box::new(rich)) }
    }
}

/// Whether `a` is Rustcord's own presence (not a game that happens to be named Rustcord).
pub fn is_rustcord(a: &Activity) -> bool {
    a.kind == 0 && a.name == crate::config::APP_NAME && a.rich.as_ref().is_some_and(|r| r.details.as_deref() == Some(APP_DETAILS))
}

/// A program I added on the Registered Games page ("Add it!").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddedGame {
    pub name: String,
    /// `detect::normalize`d full path.
    pub exe: String,
}

#[derive(Debug)]
pub enum ActivityCommand {
    /// A game's own presence (over the local pipe), my game and Rustcord's own presence in op 3
    /// (None: not shown), keeping my status and custom status, in that order.
    SetActivities { game: Option<GameActivity>, app: Option<AppActivity>, rpc: Option<crate::rpc::Presence> },
    /// `GET /applications/public` for one id -> `RpcEvent::AppName`: a game's application name.
    FetchAppName(Id),
    /// `GET /applications/public` for these ids (≤ 25) -> `ActivityEvent::Apps`.
    FetchApps(Vec<Id>),
    /// Someone's button URLs, after a click on one -> `ActivityEvent::Buttons`.
    FetchButtons(ButtonKey),
    /// Save my added games (local only) and scan again.
    SetAdded(Vec<AddedGame>),
    /// The windows the "Add it!" picker offers -> `ActivityEvent::Windows`.
    ListWindows,
}

#[derive(Debug)]
pub enum ActivityEvent {
    /// The games list (from disk, or fetched).
    Table(Arc<Table>),
    /// The game I am playing changed.
    Detected(Option<GameActivity>),
    /// My added games (at start).
    Added(Vec<AddedGame>),
    /// App icon hashes (None: none, or unknown app).
    Apps(Vec<(Id, Option<String>)>),
    /// Button URLs (None: the request failed, so a later click asks again).
    Buttons(ButtonKey, Option<Vec<String>>),
    Windows(Vec<Window>),
    /// A broadcasting program (OBS, XSplit) started or stopped running.
    Broadcaster(bool),
}

/// `AppState::activity`.
#[derive(Debug, Default)]
pub struct ActivityState {
    pub table: Option<Arc<Table>>,
    /// The game running now (shared or not).
    pub detected: Option<GameActivity>,
    pub added: Vec<AddedGame>,
    /// The detected game's eye is closed (Registered games): it is not shared; set each frame by `logic`.
    pub hidden: bool,
    /// The game whose own presence is newest has a closed eye: it is not shared either; set each frame by `logic`.
    rpc_hidden: bool,
    /// OBS or XSplit runs (from the process scan; local, never sent anywhere).
    pub broadcaster: bool,
    /// The scan answered at least once.
    broadcaster_known: bool,
    /// What `streamer_step` last saw of `broadcaster`.
    streamer_seen: Option<bool>,
    /// The "Add it!" picker's list, once answered.
    pub windows: Option<Vec<Window>>,
    /// `/applications/public` answers; None = no icon, or asked and not answered yet.
    icons: HashMap<Id, Option<String>>,
    /// Asked for by drawn rows, sent by `logic`.
    wanted: Vec<Id>,
    /// Rustcord's own presence as the settings want it now (set each frame, also offline).
    pub app: Option<AppActivity>,
    /// What my session's presence carries (the last `SetActivities`).
    sent: (Option<GameActivity>, Option<AppActivity>, Option<crate::rpc::Presence>),
    /// Fetched button URLs.
    button_urls: HashMap<ButtonKey, Vec<String>>,
    /// The button clicked while its URLs are on their way (also: asked, do not ask again).
    opening: Option<(ButtonKey, usize, std::time::Instant)>,
}

impl ActivityState {
    /// Streamer mode follows OBS or XSplit when `s.auto_on` (the user's switch): on when one starts
    /// running (or the switch turns on while one runs), off again when it quits, but only a mode
    /// this turned on (`s.by_scan`, kept in the settings so a restart still ends it). A mode the user
    /// turned off while it runs stays off. Waits for the first scan. Returns the new `s.enabled` when it changes.
    pub fn streamer_step(&mut self, s: &mut crate::config::StreamerMode) -> Option<bool> {
        if !s.enabled {
            s.by_scan = false;
        }
        if !s.auto_on {
            self.streamer_seen = None;
            s.by_scan = false;
            return None;
        }
        if !self.broadcaster_known {
            return None;
        }
        // The first look after a start: a mode the scan turned on before the restart counts as seen running.
        let seen = self.streamer_seen.unwrap_or(s.by_scan);
        self.streamer_seen = Some(self.broadcaster);
        if self.broadcaster && !seen && !s.enabled {
            s.by_scan = true;
            s.enabled = true;
            return Some(true);
        }
        if !self.broadcaster && seen && s.by_scan {
            s.by_scan = false;
            s.enabled = false;
            return Some(false);
        }
        None
    }

    /// Returns a clicked button's URL to open now, once its answer came in time.
    pub fn apply(&mut self, ev: ActivityEvent) -> Option<String> {
        match ev {
            ActivityEvent::Table(t) => self.table = Some(t),
            ActivityEvent::Detected(g) => self.detected = g,
            ActivityEvent::Added(a) => self.added = a,
            ActivityEvent::Apps(list) => {
                if self.icons.len() + list.len() > MAX_ICONS {
                    self.icons.clear();
                }
                self.icons.extend(list);
            }
            ActivityEvent::Windows(w) => self.windows = Some(w),
            ActivityEvent::Broadcaster(on) => (self.broadcaster, self.broadcaster_known) = (on, true),
            ActivityEvent::Buttons(key, urls) => {
                let click = self.opening.take_if(|(k, ..)| *k == key);
                let urls = urls?;
                let open = click.filter(|(.., at)| at.elapsed() < OPEN_WITHIN).and_then(|(_, i, _)| urls.get(i).cloned());
                if self.button_urls.len() >= MAX_ICONS {
                    self.button_urls.clear();
                }
                self.button_urls.insert(key, urls);
                return open;
            }
        }
        None
    }

    /// What survives a logout: this device's games, not the account's session or its friends'
    /// app icons.
    pub fn after_logout(self) -> Self {
        Self { table: self.table, detected: self.detected, added: self.added, ..Default::default() }
    }

    /// Application `id`'s icon hash from the games list or an answer; else it is asked for
    /// (when `ask`). Returns (hash, newly asked).
    fn app_icon(&mut self, id: Id, ask: bool) -> (Option<String>, bool) {
        if let Some(h) = self.table.as_ref().and_then(|t| t.icon(id)) {
            return (Some(h), false);
        }
        match self.icons.get(&id) {
            Some(h) => (h.clone(), false),
            None if ask && !self.wanted.contains(&id) && self.wanted.len() < MAX_WANTED => {
                self.wanted.push(id);
                (None, true)
            }
            None => (None, false),
        }
    }
}

/// "Share detected activity" (settings proto 11.3, default on).
pub fn sharing(state: &AppState) -> bool {
    state.account.settings.proto_varint(11, &[3], true).is_none_or(|v| v != 0)
}

/// My detected game while I share it, as others see it.
pub fn my_game(state: &AppState) -> Option<Activity> {
    state.activity.detected.as_ref().filter(|_| sharing(state) && !state.activity.hidden).map(GameActivity::to_activity)
}

/// A game's application name: the games list's, else a `/applications/public` answer.
fn rpc_name(state: &AppState, app: Id) -> Option<String> {
    state.activity.table.as_ref().and_then(|t| t.app(app)).map(|a| a.name.to_string()).or_else(|| state.rpc.name(app).map(str::to_owned))
}

/// A game's own activity (over the local pipe) while I share activity: the newest one, once its
/// application's name is known (the games list, else a `/applications/public` answer).
fn my_rpc(state: &AppState) -> Option<crate::rpc::Presence> {
    if !sharing(state) {
        return None;
    }
    let (app, activity) = state.rpc.newest()?;
    let name = rpc_name(state, app)?;
    if state.activity.rpc_hidden {
        return None;
    }
    // "Friends can join my activities" (8.1) and "Voice channel members can join" (8.2), default on.
    let allowed = |field| state.account.settings.proto_varint(8, &[field], true).is_none_or(|v| v != 0);
    let privacy = crate::rpc::Privacy { friends: allowed(1), voice: allowed(2) };
    // https images are what the media proxy answered; those it has not (yet) are left out.
    let activity = activity.clone().proxied(|url| state.rpc.proxy_path(app, url));
    Some(crate::rpc::Presence { app, name, privacy, activity: Box::new(activity) })
}

/// Someone's activity as rows and cards show it: their presence's; mine falls back to my game's
/// own presence (over the local pipe), my shared game, then Rustcord's own (my presence echo
/// lags, and offline it never comes).
pub fn activity_of(state: &AppState, user: Id) -> Option<Cow<'_, Activity>> {
    if let Some(a) = state.presence_of(user).and_then(|p| p.activity.as_ref()) {
        return Some(Cow::Borrowed(a));
    }
    state.me.as_ref().filter(|m| m.id == user)?;
    my_rpc(state).map(|p| p.to_activity()).or_else(|| my_game(state)).or_else(|| state.activity.app.as_ref().map(AppActivity::to_activity)).map(Cow::Owned)
}

/// A click on custom button `i` of `user`'s activity `a`: its URL when known (my own, or fetched
/// before), else one metadata request (while connected) whose answer opens it. The caller opens
/// web links only.
pub fn button_url(state: &mut AppState, cmd: &CommandSender, user: Id, a: &Activity, i: usize) -> Option<String> {
    let r = a.rich.as_deref()?;
    if let Some(u) = r.button_urls.get(i) {
        return Some(u.clone());
    }
    let key = (user, r.session_id.clone()?, r.application_id?);
    if let Some(urls) = state.activity.button_urls.get(&key) {
        return urls.get(i).cloned();
    }
    let asked = state.activity.opening.as_ref().is_some_and(|(k, ..)| *k == key);
    if online(state) {
        if !asked {
            cmd.send(Command::Activity(ActivityCommand::FetchButtons(key.clone())));
        }
        state.activity.opening = Some((key, i, std::time::Instant::now()));
    }
    None
}

pub(crate) fn online(state: &AppState) -> bool {
    state.conn == ConnState::Connected && !crate::config::offline_mode()
}

/// The picture of `a` for a `px` square: its rich-presence image (Spotify album art included),
/// else its application's icon; None = draw the type icon. An unknown application is asked
/// for once (batched by `logic` on the next frame).
pub fn art_url(ctx: &egui::Context, state: &mut AppState, a: &Activity, px: u32) -> Option<String> {
    if let Some(url) = cdn::activity_image_url(a, false, px) {
        return Some(url);
    }
    let id = a.rich.as_ref()?.application_id?;
    let ask = online(state);
    let (hash, asked) = state.activity.app_icon(id, ask);
    if asked {
        ctx.request_repaint();
    }
    cdn::app_icon_url(id, &hash?, px)
}

/// Each frame (`App::logic`, also while minimized), only while connected (READY's settings are
/// in by then): one op 3 when the game to share or Rustcord's presence changed, and the batched
/// app-icon request.
pub fn logic(state: &mut AppState, settings: &crate::config::Settings, cmd: &CommandSender) {
    let p = &settings.rustcord_presence;
    state.activity.app = p.enabled.then(|| AppActivity { application_id: Some(p.application_id.unwrap_or(RUSTCORD_APP_ID)), start_ms: *STARTED.get_or_init(now_ms) });
    // Offline mode (screenshots, measurements) never takes the pipe.
    crate::rpc::pump(state, cmd);
    state.activity.hidden = state.activity.detected.as_ref().is_some_and(|g| settings.game_hidden(&g.name, g.application_id));
    state.activity.rpc_hidden = state.rpc.newest().is_some_and(|(app, _)| rpc_name(state, app).is_some_and(|n| settings.game_hidden(&n, Some(app))));
    state.rpc.sync(settings.game_connection && !crate::config::offline_mode(), state.me.as_ref(), cmd);
    if !online(state) {
        return;
    }
    // A game's activity waits for its application's name, asked for once.
    let unnamed = state.rpc.newest().map(|n| n.0).filter(|&app| state.activity.table.as_ref().is_none_or(|t| t.app(app).is_none()) && state.rpc.name(app).is_none());
    if let Some(app) = unnamed
        && state.rpc.ask_name(app)
    {
        cmd.send(Command::Activity(ActivityCommand::FetchAppName(app)));
    }
    // Its https images go to the media proxy once; the op 3 change waits for the answer.
    if let Some((app, urls)) = state.rpc.proxy_wanted() {
        cmd.send(Command::RpcRequest(RpcRequest::ProxyImages { app, urls }));
    }
    // The game's own presence replaces my detected game of the same application, or one found by name only (no application id) when it plays.
    let rpc = my_rpc(state);
    let replaced = |g: &GameActivity| rpc.as_ref().is_some_and(|r| g.application_id == Some(r.app) || (g.application_id.is_none() && r.activity.kind == 0));
    let want = (state.activity.detected.clone().filter(|g| sharing(state) && !state.activity.hidden && !replaced(g)), state.activity.app.clone(), rpc.clone());
    if state.rpc.images_ready() && want != state.activity.sent {
        state.activity.sent = want.clone();
        cmd.send(Command::Activity(ActivityCommand::SetActivities { game: want.0, app: want.1, rpc: want.2 }));
    }
    let a = &mut state.activity;
    if !a.wanted.is_empty() {
        let ids: Vec<Id> = a.wanted.drain(..a.wanted.len().min(crate::api::apps::MAX_APP_IDS)).collect();
        // Asked once: an unknown app or a failed request is not asked again this session.
        a.icons.extend(ids.iter().map(|&id| (id, None)));
        cmd.send(Command::Activity(ActivityCommand::FetchApps(ids)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::settings_proto::SettingValue;

    fn sent(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Command>) -> Vec<String> {
        std::iter::from_fn(|| rx.try_recv().ok()).map(|c| format!("{c:?}")).collect()
    }

    fn set(game: Option<&GameActivity>, app: Option<AppActivity>) -> String {
        format!("{:?}", Command::Activity(ActivityCommand::SetActivities { game: game.cloned(), app, rpc: None }))
    }

    #[test]
    fn op3_once_per_change_and_only_while_shared() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        // The game connection has its own test: its commands would show up here.
        let mut cfg = crate::config::Settings { game_connection: false, ..Default::default() };
        let game = GameActivity { name: "Factorio".into(), application_id: Some(Id(7)), start_ms: 5 };
        s.activity.apply(ActivityEvent::Detected(Some(game.clone())));
        logic(&mut s, &cfg, &cmd);
        assert!(sent(&mut rx).is_empty(), "not connected: READY's settings may not be in");
        s.conn = ConnState::Connected;
        logic(&mut s, &cfg, &cmd);
        let app = s.activity.app.clone();
        assert_eq!(app.as_ref().and_then(|a| a.application_id), Some(RUSTCORD_APP_ID), "on by default, with Rustcord's app");
        assert_eq!(sent(&mut rx), [set(Some(&game), app.clone())]);
        logic(&mut s, &cfg, &cmd);
        assert!(sent(&mut rx).is_empty(), "no change, no op 3");
        // Sharing switched off: the game goes, once; Rustcord stays.
        s.account.settings.set_local(11, &[(vec![3], SettingValue::Wrapped(0))]);
        assert!(my_game(&s).is_none());
        logic(&mut s, &cfg, &cmd);
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), [set(None, app.clone())]);
        // While off, a new game sends nothing.
        s.activity.apply(ActivityEvent::Detected(Some(GameActivity { name: "Celeste".into(), ..game.clone() })));
        logic(&mut s, &cfg, &cmd);
        assert!(sent(&mut rx).is_empty());
        // Rustcord's switch off: one op 3 without it; an Application ID: one with it.
        cfg.rustcord_presence.enabled = false;
        logic(&mut s, &cfg, &cmd);
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), [set(None, None)]);
        cfg.rustcord_presence.enabled = true;
        cfg.rustcord_presence.application_id = Some(Id(123456789012345678));
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), [set(None, Some(AppActivity { application_id: Some(Id(123456789012345678)), ..app.clone().unwrap() }))]);
        // A new login starts without a presence: sent again once.
        s.account.settings.set_local(11, &[(vec![3], SettingValue::Wrapped(1))]);
        s.activity = std::mem::take(&mut s.activity).after_logout();
        assert!(s.activity.table.is_none() && s.activity.detected.is_some());
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx).len(), 1);
        // Offline: nothing is sent, but my own views still know the activity.
        s.conn = ConnState::Offline;
        s.activity.sent = Default::default();
        logic(&mut s, &cfg, &cmd);
        assert!(sent(&mut rx).is_empty() && s.activity.app.is_some());
    }

    #[test]
    fn a_hidden_games_own_presence_is_not_shared_either() {
        use crate::rpc::{RpcEvent, test_presence};
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        s.conn = ConnState::Connected;
        let mut cfg = crate::config::Settings { rustcord_presence: crate::config::RustcordPresence { enabled: false, ..Default::default() }, ..Default::default() };
        s.me = Some(crate::model::User { id: Id(1), ..Default::default() });
        let at = std::time::Instant::now();
        s.rpc.apply(RpcEvent::Connected { conn: 1, app: Id(77) });
        s.rpc.apply(RpcEvent::Activity { conn: 1, activity: Some(test_presence(Id(77), "Halo", serde_json::json!({"state": "In a match"})).activity), at });
        s.rpc.apply(RpcEvent::AppName(Id(77), Some("Halo".into())));
        logic(&mut s, &cfg, &cmd);
        assert!(sent(&mut rx).iter().any(|c| c.contains(r#"name: "Halo""#)), "shared while the eye is open");
        cfg.note_game("Halo", Some(Id(77)));
        cfg.known_games[0].hidden = true;
        logic(&mut s, &cfg, &cmd);
        let out = sent(&mut rx);
        assert!(out.len() == 1 && !out[0].contains("Halo") && my_rpc(&s).is_none(), "the eye closes: the presence goes: {out:?}");
    }

    #[test]
    fn streamer_mode_follows_a_broadcaster_only_when_allowed_and_only_what_it_turned_on() {
        let mut a = ActivityState::default();
        let mut st = crate::config::StreamerMode::default();
        let mut run = |a: &mut ActivityState, on, allowed, enabled| {
            a.apply(ActivityEvent::Broadcaster(on));
            (st.auto_on, st.enabled) = (allowed, enabled);
            a.streamer_step(&mut st)
        };
        assert_eq!(run(&mut a, true, false, false), None, "not allowed: nothing");
        assert_eq!(run(&mut a, true, true, false), Some(true), "allowed while it runs: on");
        assert_eq!(run(&mut a, true, true, true), None);
        assert_eq!(run(&mut a, false, true, true), Some(false), "it quits: off again");
        // The user turned the mode on himself: quitting leaves it on.
        assert_eq!(run(&mut a, true, true, true), None);
        assert_eq!(run(&mut a, false, true, true), None);
        // Turned off by hand while it runs: stays off.
        assert_eq!(run(&mut a, true, true, false), Some(true));
        assert_eq!(run(&mut a, true, true, false), None);
        assert_eq!(run(&mut a, false, true, false), None);
    }

    #[test]
    fn a_mode_the_scan_turned_on_ends_after_a_restart_without_the_broadcaster() {
        let mut st = crate::config::StreamerMode { auto_on: true, enabled: true, by_scan: true, ..Default::default() };
        let mut a = ActivityState::default();
        assert_eq!(a.streamer_step(&mut st), None, "no scan answer yet");
        a.apply(ActivityEvent::Broadcaster(false));
        assert_eq!(a.streamer_step(&mut st), Some(false));
        assert!(!st.enabled && !st.by_scan);
        // A mode the user turned on stays through a restart.
        let mut st = crate::config::StreamerMode { auto_on: true, enabled: true, ..Default::default() };
        let mut a = ActivityState::default();
        a.apply(ActivityEvent::Broadcaster(false));
        assert_eq!(a.streamer_step(&mut st), None);
    }

    #[test]
    fn a_game_with_a_closed_eye_is_not_shared() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        s.conn = ConnState::Connected;
        let mut cfg = crate::config::Settings { game_connection: false, rustcord_presence: crate::config::RustcordPresence { enabled: false, ..Default::default() }, ..Default::default() };
        let game = GameActivity { name: "Factorio".into(), application_id: Some(Id(7)), start_ms: 5 };
        s.activity.apply(ActivityEvent::Detected(Some(game.clone())));
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), [set(Some(&game), None)]);
        cfg.note_game("Factorio", Some(Id(7)));
        cfg.known_games[0].hidden = true;
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), [set(None, None)], "the eye closes: the game goes, once");
        assert!(s.activity.hidden && my_game(&s).is_none() && s.activity.detected.is_some(), "still detected for the page");
        cfg.known_games[0].hidden = false;
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), [set(Some(&game), None)]);
    }

    #[test]
    fn a_games_own_presence_goes_before_my_detected_game() {
        use crate::rpc::{RpcEvent, test_presence};
        use serde_json::json;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        let mut cfg = crate::config::Settings { rustcord_presence: crate::config::RustcordPresence { enabled: false, ..Default::default() }, ..Default::default() };
        s.me = Some(crate::model::User { id: Id(1), ..Default::default() });
        s.conn = ConnState::Connected;
        logic(&mut s, &cfg, &cmd);
        let first = sent(&mut rx);
        assert!(first.len() == 2 && first[0] == "Rpc(Enable(true))" && first[1].starts_with("Rpc(Me(Some("), "the setting and the user, once: {first:?}");
        logic(&mut s, &cfg, &cmd);
        assert!(sent(&mut rx).is_empty());
        // A game connects and sets an activity: its name is asked for once and the activity waits.
        let halo = |extra: serde_json::Value| {
            let mut a = json!({"state": "In a match", "secrets": {"join": "s3cret"}, "party": {"id": "p"}});
            a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            test_presence(Id(77), "Halo", a).activity
        };
        let at = std::time::Instant::now();
        s.rpc.apply(RpcEvent::Connected { conn: 1, app: Id(77) });
        s.rpc.apply(RpcEvent::Activity { conn: 1, activity: Some(halo(json!({}))), at });
        logic(&mut s, &cfg, &cmd);
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), ["Activity(FetchAppName(77))"]);
        assert!(s.activity.sent.2.is_none() && activity_of(&s, Id(1)).is_none());
        s.rpc.apply(RpcEvent::AppName(Id(77), Some("Halo".into())));
        logic(&mut s, &cfg, &cmd);
        let out = sent(&mut rx);
        assert!(out.len() == 1 && out[0].contains(r#"name: "Halo""#) && !out[0].contains("s3cret"), "{out:?}");
        assert_eq!(activity_of(&s, Id(1)).map(|a| a.name.clone()).as_deref(), Some("Halo"), "my own card too");
        // My detected game: replaced by the same application, or by a type 0 one when found by name only; else both go.
        let game = |id| GameActivity { name: "Factorio".into(), application_id: id, start_ms: 5 };
        let both = |s: &AppState| (s.activity.sent.0.is_some(), s.activity.sent.2.is_some());
        for (detected, want) in [(Some(Id(77)), (false, true)), (None, (false, true)), (Some(Id(5)), (true, true))] {
            s.activity.apply(ActivityEvent::Detected(Some(game(detected))));
            logic(&mut s, &cfg, &cmd);
            assert_eq!(both(&s), want, "{detected:?}");
        }
        s.rpc.apply(RpcEvent::Activity { conn: 1, activity: Some(halo(json!({"type": 2}))), at });
        s.activity.apply(ActivityEvent::Detected(Some(game(None))));
        logic(&mut s, &cfg, &cmd);
        assert_eq!(both(&s), (true, true), "a listening activity does not hide a game found by name");
        // The newest game wins and the games list's name beats a question; not sharing removes it.
        s.rpc.apply(RpcEvent::Connected { conn: 2, app: Id(88) });
        s.rpc.apply(RpcEvent::Activity { conn: 2, activity: Some(halo(json!({}))), at: at + std::time::Duration::from_secs(1) });
        s.activity.apply(ActivityEvent::Table(Arc::new(Table::from_json(br#"[{"id":"88","name":"Table Game","icon_hash":"0123456789abcdef0123456789abcdef"}]"#).unwrap())));
        logic(&mut s, &cfg, &cmd);
        assert_eq!(s.activity.sent.2.as_ref().map(|p| (p.app, p.name.as_str())), Some((Id(88), "Table Game")));
        assert!(!sent(&mut rx).iter().any(|c| c.contains("FetchAppName")), "the list knows it");
        s.account.settings.set_local(11, &[(vec![3], SettingValue::Wrapped(0))]);
        logic(&mut s, &cfg, &cmd);
        assert_eq!(both(&s), (false, false));
        // The setting off: the server stops and the activity goes, once.
        s.account.settings.set_local(11, &[(vec![3], SettingValue::Wrapped(1))]);
        cfg.game_connection = false;
        logic(&mut s, &cfg, &cmd);
        assert!(s.activity.sent.2.is_none() && s.rpc.newest().is_none());
        assert!(sent(&mut rx).iter().any(|c| c == "Rpc(Enable(false))"));
        // Logging out: the server's user goes, once.
        s.rpc = std::mem::take(&mut s.rpc).after_logout();
        s.me = None;
        logic(&mut s, &cfg, &cmd);
        assert_eq!(sent(&mut rx), ["Rpc(Me(None))"]);
    }

    #[test]
    fn a_games_image_urls_wait_for_the_media_proxy() {
        use crate::rpc::{RpcEvent, test_presence};
        use serde_json::json;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        let cfg = crate::config::Settings { rustcord_presence: crate::config::RustcordPresence { enabled: false, ..Default::default() }, ..Default::default() };
        s.me = Some(crate::model::User { id: Id(1), ..Default::default() });
        s.conn = ConnState::Connected;
        s.rpc.apply(RpcEvent::AppName(Id(77), Some("Halo".into())));
        let game = |large: &str| test_presence(Id(77), "Halo", json!({"state": "In a match", "assets": {"large_image": large, "small_image": "key"}})).activity;
        let (a, b) = ("https://x.example/a.png", "https://x.example/b.png");
        let at = std::time::Instant::now();
        let set_sent = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Command>| sent(rx).into_iter().filter(|c| c.contains("SetActivities") || c.contains("ProxyImages")).collect::<Vec<_>>();
        logic(&mut s, &cfg, &cmd);
        sent(&mut rx);
        s.rpc.apply(RpcEvent::Connected { conn: 1, app: Id(77) });
        s.rpc.apply(RpcEvent::Activity { conn: 1, activity: Some(game(a)), at });
        logic(&mut s, &cfg, &cmd);
        logic(&mut s, &cfg, &cmd);
        let out = set_sent(&mut rx);
        assert_eq!(out.len(), 1, "one request, and the op 3 change is held until it is answered: {out:?}");
        assert!(out[0].contains("ProxyImages") && out[0].contains(a), "{out:?}");
        assert!(s.activity.sent.2.is_none());
        // The answer: op 3 carries the mp: path, the key stays.
        s.rpc.apply(RpcEvent::Images(Id(77), vec![(a.into(), Some("77/https/x.example/a.png".into()))]));
        logic(&mut s, &cfg, &cmd);
        let out = set_sent(&mut rx);
        assert!(out.len() == 1 && out[0].contains("SetActivities") && out[0].contains("mp:77/https/x.example/a.png") && !out[0].contains("https://x.example"), "{out:?}");
        // The same URL is not asked again; another one is, once, and is held.
        s.rpc.apply(RpcEvent::Activity { conn: 1, activity: Some(game(a)), at: at + std::time::Duration::from_secs(1) });
        logic(&mut s, &cfg, &cmd);
        assert!(set_sent(&mut rx).is_empty());
        s.rpc.apply(RpcEvent::Activity { conn: 1, activity: Some(game(b)), at: at + std::time::Duration::from_secs(5) });
        logic(&mut s, &cfg, &cmd);
        logic(&mut s, &cfg, &cmd);
        let out = set_sent(&mut rx);
        assert!(out.len() == 1 && out[0].contains("ProxyImages") && out[0].contains(b), "{out:?}");
        // A failed request: the image goes, the rest of the activity is sent.
        s.rpc.apply(RpcEvent::Images(Id(77), vec![(b.into(), None)]));
        logic(&mut s, &cfg, &cmd);
        let out = set_sent(&mut rx);
        assert!(out.len() == 1 && out[0].contains("SetActivities") && out[0].contains("In a match") && !out[0].contains("x.example") && !out[0].contains("mp:"), "{out:?}");
        // Logging out forgets the answers.
        s.rpc = std::mem::take(&mut s.rpc).after_logout();
        assert!(s.rpc.proxy_path(Id(77), a).is_none());
    }

    #[test]
    fn rustcord_activity_is_recognised_and_my_fallback() {
        let app = AppActivity { application_id: None, start_ms: 9 };
        let a = app.to_activity();
        assert!(is_rustcord(&a));
        let rich = a.rich.as_deref().unwrap();
        assert_eq!((rich.details.as_deref(), rich.state.as_deref(), rich.start), (Some(APP_DETAILS), Some(concat!("Version ", env!("CARGO_PKG_VERSION"))), Some(9)));
        assert!(rich.buttons.is_empty() && rich.button_urls.is_empty(), "no app id: others could not open it");
        let with_id = AppActivity { application_id: Some(Id(5)), ..app.clone() }.to_activity();
        let rich = with_id.rich.as_deref().unwrap();
        assert_eq!((&rich.buttons[..], &rich.button_urls[..]), (&["Get Rustcord".to_owned()][..], &["https://getrustcord.netlify.app/".to_owned()][..]));
        assert!(is_rustcord(&with_id));
        let game = GameActivity { name: "Rustcord".into(), application_id: None, start_ms: 1 }.to_activity();
        assert!(!is_rustcord(&game), "a game named Rustcord is not it");
        let mut s = AppState::default();
        s.me = Some(crate::model::User { id: Id(1), ..Default::default() });
        assert!(activity_of(&s, Id(1)).is_none());
        s.activity.app = Some(app.clone());
        assert_eq!(activity_of(&s, Id(1)).as_deref(), Some(&a));
        assert!(activity_of(&s, Id(2)).is_none(), "only mine falls back");
        s.activity.apply(ActivityEvent::Detected(Some(GameActivity { name: "Celeste".into(), application_id: None, start_ms: 1 })));
        assert_eq!(activity_of(&s, Id(1)).map(|a| a.name.clone()).as_deref(), Some("Celeste"));
    }

    #[test]
    fn button_urls_are_fetched_on_a_click_and_opened_once() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        let rich = RichPresence { buttons: vec!["Watch".into(), "Site".into()], session_id: Some("abc".into()), application_id: Some(Id(8)), ..Default::default() };
        let a = Activity { kind: 0, name: "Red Eclipse".into(), rich: Some(Box::new(rich)) };
        let key: ButtonKey = (Id(2), "abc".into(), Id(8));
        assert_eq!(button_url(&mut s, &cmd, Id(2), &a, 1), None);
        assert!(sent(&mut rx).is_empty(), "offline: nothing is asked");
        s.conn = ConnState::Connected;
        assert_eq!(button_url(&mut s, &cmd, Id(2), &a, 0), None);
        assert_eq!(button_url(&mut s, &cmd, Id(2), &a, 1), None);
        assert_eq!(sent(&mut rx), [format!("{:?}", Command::Activity(ActivityCommand::FetchButtons(key.clone())))], "asked once");
        let urls = vec!["https://twitch.tv/x".to_owned(), "https://x.example".to_owned()];
        assert_eq!(s.activity.apply(ActivityEvent::Buttons(key.clone(), Some(urls.clone()))).as_deref(), Some("https://x.example"), "the last click opens");
        assert_eq!(s.activity.apply(ActivityEvent::Buttons(key.clone(), Some(urls))), None, "once");
        assert_eq!(button_url(&mut s, &cmd, Id(2), &a, 0).as_deref(), Some("https://twitch.tv/x"), "known now");
        assert!(sent(&mut rx).is_empty());
        // A failed request is asked again on the next click; a late answer opens nothing.
        let other: ButtonKey = (Id(3), "abc".into(), Id(8));
        assert_eq!(button_url(&mut s, &cmd, Id(3), &a, 0), None);
        assert_eq!(s.activity.apply(ActivityEvent::Buttons(other.clone(), None)), None);
        assert_eq!(button_url(&mut s, &cmd, Id(3), &a, 0), None);
        assert_eq!(sent(&mut rx).len(), 2);
        s.activity.opening.as_mut().unwrap().2 -= OPEN_WITHIN;
        assert_eq!(s.activity.apply(ActivityEvent::Buttons(other, Some(vec!["https://y.example".into()]))), None, "too late");
        // My own presence carries its URLs; without a session or an app id nothing is asked.
        let mine = Activity { rich: Some(Box::new(RichPresence { buttons: vec!["Get".into()], button_urls: vec!["https://own.example".into()], ..Default::default() })), ..Default::default() };
        assert_eq!(button_url(&mut s, &cmd, Id(1), &mine, 0).as_deref(), Some("https://own.example"));
        assert_eq!(button_url(&mut s, &cmd, Id(1), &mine, 1), None);
        assert!(sent(&mut rx).is_empty());
    }

    #[test]
    fn app_icons_are_asked_once_in_batches() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        // Rustcord's own presence is not under test here.
        let off = crate::config::Settings { rustcord_presence: crate::config::RustcordPresence { enabled: false, ..Default::default() }, game_connection: false, ..Default::default() };
        s.conn = ConnState::Connected;
        let ctx = egui::Context::default();
        let game = |id: u64| GameActivity { name: "x".into(), application_id: Some(Id(id)), start_ms: 0 }.to_activity();
        for id in [1, 2, 1, 3, 2] {
            assert_eq!(art_url(&ctx, &mut s, &game(id), 64), None);
        }
        logic(&mut s, &off, &cmd);
        assert_eq!(sent(&mut rx), ["Activity(FetchApps([1, 2, 3]))"]);
        for id in [1, 2, 3] {
            assert_eq!(art_url(&ctx, &mut s, &game(id), 64), None);
        }
        logic(&mut s, &off, &cmd);
        assert!(sent(&mut rx).is_empty(), "asked: not again, even before the answer");
        s.activity.apply(ActivityEvent::Apps(vec![(Id(1), Some("abc".into())), (Id(2), None)]));
        assert_eq!(art_url(&ctx, &mut s, &game(1), 64).as_deref(), Some("https://cdn.discordapp.com/app-icons/1/abc.png?size=64"));
        // The games list answers without a request.
        let json = r#"[{"id":"9","name":"x","icon_hash":"0123456789abcdef0123456789abcdef"}]"#;
        s.activity.apply(ActivityEvent::Table(Arc::new(Table::from_json(json.as_bytes()).unwrap())));
        assert!(art_url(&ctx, &mut s, &game(9), 64).is_some_and(|u| u.contains("/app-icons/9/0123456789abcdef0123456789abcdef.png")));
        // Rich-presence art first; offline nothing is asked.
        let mut spotify = game(4);
        spotify.rich.as_mut().unwrap().large_image = Some("spotify:ab67616d0000b2734f8ef2c2c1b3a9a1c4d5e6f7".into());
        assert!(art_url(&ctx, &mut s, &spotify, 64).is_some_and(|u| u.starts_with("https://i.scdn.co/image/")));
        s.conn = ConnState::Offline;
        assert_eq!(art_url(&ctx, &mut s, &game(5), 64), None);
        s.conn = ConnState::Connected;
        logic(&mut s, &off, &cmd);
        assert!(sent(&mut rx).is_empty());
    }
}
