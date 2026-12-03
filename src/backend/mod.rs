//! UI <-> network boundary.
//!
//! The UI thread owns all application state (`state::AppState`). It sends `Command`s to the
//! backend (a tokio task) and drains `BackendEvent`s once per frame. The backend never
//! touches UI state; it only performs I/O and reports results. Every event send wakes the
//! UI via `egui::Context::request_repaint_after` (`EventSink`).
//!
//! OWNERSHIP: the enums/structs here are a shared contract (integrator only).
//! `spawn`/`run` bodies belong to the api/ implementer.

use crate::auth::{Secret, Token};
use crate::model::{
    Ban, Channel, Emoji, GatewayEvent, GifItem, GuildFolder, Id, Invite, Member, Message, Overwrite, PinsPage, SearchPage, ThreadPage,
    User, UserProfile, UserStatus,
};
use std::path::PathBuf;
use std::sync::mpsc;
use tokio::sync::mpsc as tmpsc;

/// What the UI asks the backend to do. All requests are user-initiated (or the
/// official-client-equivalent read ack); the backend never sends anything on its own.
#[derive(Debug)]
pub enum Command {
    /// Validate the token (GET /users/@me), store it in the keyring on success, then
    /// connect the gateway. `remember=false` skips the keyring (token kept in memory only).
    Login { token: Token, remember: bool },
    /// Token already came from the keyring at startup: connect without re-validating.
    Resume { token: Token },
    /// Email/phone + password login (POST /auth/login). Answered with `LoginStep`s; on
    /// success the received token goes through the same path as `Login`.
    /// `captcha`: the answer to the captcha Discord asked for (set by the backend, never the UI).
    LoginPassword { login: String, password: Secret, remember: bool, captcha: Option<CaptchaAnswer> },
    /// Forgot your password: Discord emails a reset link to this address (`POST /auth/forgot`, one
    /// request per click). Answered with `LoginStep::ResetSent` or `Failed`; a captcha is the login card's.
    ForgotPassword { login: String, captcha: Option<CaptchaAnswer> },
    /// Answer the 2FA challenge of the last `LoginPassword`.
    SubmitMfa { method: MfaMethod, code: Secret, captcha: Option<CaptchaAnswer> },
    /// Text me the 2FA code (only offered when `MfaRequired` lists `Sms`).
    SendMfaSms { captcha: Option<CaptchaAnswer> },
    /// Backend only: buy the token for an approved QR login's ticket.
    QrExchange { ticket: Secret, keys: Arc<RaKeys>, remember: bool, captcha: Option<CaptchaAnswer> },
    /// How the captcha in the login card ended (`LoginStep::Captcha`): the widget's token, the card's
    /// Cancel or the 10-minute cap, or no webview.
    Captcha(CaptchaReply),
    /// How the widget of a friend request, a new DM or a send ended (`captcha_desk`): that request goes
    /// out once more with the answer, or fails when the user gave up.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))] // only the webview sends it
    CaptchaFor { id: u64, reply: CaptchaReply },
    /// A bot's profile asks for its app (where to add it, what data it reads): the answer lands in `slot`.
    AppInfo { app: Id, slot: AppInfoSlot },
    /// One request of the App Directory (a click in it): the answer lands in `slot`.
    Directory { req: crate::api::apps::directory::DirReq, guild: Option<Id>, slot: crate::api::apps::directory::DirSlot },
    /// The user dismissed a DM's safety banner: one POST with the warning ids (wire format unverified).
    AckSafety { channel_id: Id, ids: Vec<String> },
    /// Start a QR-code (remote auth) login; replaces a running one.
    StartQrLogin { remember: bool },
    /// Stop the QR login (other tab chosen / login screen left).
    CancelQrLogin,
    /// Disconnect, drop the token from memory and delete the signed-in account's keyring entries (`user`: who that
    /// is, when the UI knows; the session's own token names it otherwise).
    /// `revoke`: also end the token at Discord (a click on Log out; a token Discord rejected is not sent back).
    Logout { user: Option<u64>, revoke: bool },
    /// Sign in as another saved account (one click): its token goes under `user-token`, `from`'s (the open account,
    /// when its token is filed) under its own entry, the old session ends and the new one starts. Answered by
    /// `Switched`; an error leaves the open session as it is.
    Switch { from: Option<u64>, to: u64 },
    /// File the open account's token under its own entry (Add account), before the login that takes `user-token`.
    Remember { user: u64 },
    /// Take an account off this device (token, cache, drafts, list entry). Answered by `Forgot`.
    Forget { user: u64, name: String },
    FetchMessages { channel_id: Id, before: Option<Id>, limit: u8 },
    SendMessage { channel_id: Id, content: String, nonce: String, reply: Option<ReplyTo> },
    EditMessage { channel_id: Id, message_id: Id, content: String },
    DeleteMessage { channel_id: Id, message_id: Id },
    AddReaction { channel_id: Id, message_id: Id, emoji: Emoji },
    RemoveReaction { channel_id: Id, message_id: Id, emoji: Emoji },
    /// Mark read up to `message_id` (POST .../ack). The UI debounces this.
    Ack { channel_id: Id, message_id: Id },
    /// `Ack` for a thread (types 10/11/12): same call with read-state `flags` 3.
    AckThread { channel_id: Id, message_id: Id },
    /// Gateway op 37 guild subscription: member sidebar + typing for the viewed guild channel.
    SubscribeMemberList { guild_id: Id, channel_id: Id },
    /// Ctrl+R: the gateway closes its socket and opens a new one (a click's worth; the gateway
    /// ignores a second one within 10 s). Nothing while logged out.
    Reconnect,
    /// Fetch (disk cache, then network) and decode an image. `max_side` is the largest
    /// pixel dimension the UI will draw it at; decoding downsizes to that.
    LoadImage { url: String, max_side: u32 },
    // Voice (answered with `BackendEvent::Voice`). Only ever sent on a user click.
    /// Join or switch to a voice channel; `guild_id` None = DM/group call (also accepts an
    /// incoming call).
    JoinVoice { guild_id: Option<Id>, channel_id: Id },
    LeaveVoice,
    /// DM call I started (VOICE_NOTES §1.4), sent once its CALL_CREATE arrived:
    /// `POST /channels/{id}/call/ring` (`recipients` None = everyone); `check_ringable` (1:1 DM
    /// with a non-friend) asks `GET /channels/{id}/call` first and rings only if `ringable`.
    /// Failures: `ActionFailed`.
    RingCall { channel_id: Id, recipients: Option<Vec<Id>>, check_ringable: bool },
    /// `POST /channels/{id}/call/stop-ringing`; `recipients` None = me (decline an incoming call).
    StopRinging { channel_id: Id, recipients: Option<Vec<Id>> },
    SetSelfMute(bool),
    /// Deafen also mutes.
    SetSelfDeaf(bool),
    /// cpal device names (from `VoiceEvent::Devices`); None = system default.
    SetVoiceDevices { input: Option<String>, output: Option<String> },
    /// Voice activity (threshold) or push-to-talk.
    SetVoiceInputMode(crate::voice::InputMode),
    /// Answered with `VoiceEvent::Devices`.
    ListVoiceDevices,
    /// Let's check in Settings > Voice & Video: plays the microphone back, no call (local, no request).
    MicTest(bool),
    /// Camera, screen share, Go Live (docs/VIDEO_DESIGN.md); answered with
    /// `BackendEvent::Voice(VoiceEvent::Video(..))`. Frames: `BackendHandle::video`.
    Video(crate::voice::video::VideoCommand),
    /// The soundboard picker's list: Discord's default sounds (`GET /soundboard-default-sounds`) or
    /// one server's (`GET /guilds/{g}/soundboard-sounds`). The answer goes into
    /// `voice::soundboard::store` and wakes the UI; a failure is kept there for the picker.
    LoadSounds(crate::voice::soundboard::Source),
    /// One click on a sound in the picker: `POST /channels/{c}/send-soundboard-sound`
    /// (`source_guild_id` when the sound is another server's). Failures: `ActionFailed`.
    PlaySound { channel_id: Id, sound_id: Id, source_guild_id: Option<Id> },
    /// Save the status under a voice channel's name (`None` clears it): one
    /// `PUT /channels/{c}/voice-status` per Save click. The new status arrives as a gateway
    /// event; a failure is `ActionFailed`.
    SetVoiceStatus { channel_id: Id, status: Option<String> },
    /// A live stream's thumbnail (`GET /streams/{key}/preview`), asked when the pointer rests on
    /// the streamer (at most once a minute per stream, `AppState::want_stream_preview`). The
    /// answer arrives as `VoiceInfoEvent::StreamPreview` through the gateway event path.
    LoadStreamPreview { stream_key: String },
    /// Chat essentials (uploads, typing, status, pins, search, GIFs, message extras); answered
    /// with `BackendEvent::Chat`. docs/CHAT_ESSENTIALS_DESIGN.md.
    Chat(ChatCommand),
    /// Threads, forums, friends, DMs, inbox, profiles; answered with `BackendEvent::Social`
    /// (or `ActionFailed`). docs/SOCIAL_DESIGN.md.
    Social(SocialCommand),
    /// Settings proto, own profile, server administration, invites, notification settings;
    /// answered with `BackendEvent::Account`. docs/ACCOUNT_SERVER_DESIGN.md.
    Account(AccountCommand),
    /// Moderation and server features (timeouts, voice moderation, clone channel, Mod View,
    /// friend invites): failures arrive as `ActionFailed`, what the UI waits on in a slot it
    /// holds (`backend/community.rs`).
    Community(CommunityCommand),
    /// Game detection and activity icons (`crate::activity`); answered with
    /// `BackendEvent::Activity`.
    Activity(crate::activity::ActivityCommand),
    /// The game connection (`crate::rpc`): the setting and the logged-in user.
    Rpc(crate::rpc::RpcCommand),
    /// What the game connection asks of Discord (image proxy; joining); answered with
    /// `BackendEvent::Rpc` or `ActionFailed`.
    RpcRequest(crate::rpc::RpcRequest),
    /// Quests list, accept, claim, reward code, video progress (`crate::quests`); answered
    /// with `BackendEvent::Quests`. docs/QUESTS_NOTES.md.
    Quests(crate::quests::QuestCommand),
    /// Listen along on a friend's Spotify song (`backend/spotify.rs`); answered through
    /// `now_playing::spotify::along`, not an event.
    Spotify(SpotifyCommand),
}

mod account;
mod chat;
mod community;
mod social;
mod spotify;
pub mod switcher;

pub use account::*;
pub use chat::*;
pub use community::*;
pub use social::*;
pub use spotify::SpotifyCommand;
mod app_info;
mod directory;
mod captcha_desk;
pub use app_info::AppInfoSlot;
use account::handle_account;
use chat::{ChatBackend, handle_chat};
use community::handle_community;
use social::handle_social;
use spotify::handle_spotify;


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MfaMethod {
    /// Authenticator app code.
    Totp,
    Sms,
    /// One of the account's backup codes.
    Backup,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoginStep {
    /// Discord asked for a captcha: the login card shows hCaptcha's widget for this sitekey (and
    /// rqdata) and the login waits for the user.
    Captcha { sitekey: String, rqdata: Option<String> },
    /// Password accepted; a second factor is needed (methods the account allows).
    MfaRequired { methods: Vec<MfaMethod> },
    /// SMS code sent to this (masked) phone number.
    SmsSent { phone: String },
    /// Discord took the reset request: an email with a link goes to this address when an account uses it.
    ResetSent { email: String },
    /// Show this URL as a QR code (`https://discord.com/ra/<fingerprint>`).
    QrCode { url: String },
    /// The code was scanned; waiting for the confirmation on the phone.
    QrScanned { username: String, avatar_url: Option<String> },
    /// QR code expired or the phone cancelled; the UI offers a new code.
    QrExpired,
    /// The attempt failed (wrong password/code, captcha required, network…). User-facing text.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConnState {
    /// No token / logged out.
    Offline,
    Connecting,
    Connected,
    /// Waiting before the next reconnect attempt.
    Reconnecting { attempt: u32, in_secs: u32 },
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // a few events per frame; boxing buys nothing
pub enum BackendEvent {
    Conn(ConnState),
    /// Login validated; gateway is connecting.
    LoggedIn,
    /// Token rejected (401 / gateway close 4004). The UI shows the login screen. `user`: whose session it was
    /// (read from its token), so a late one of an earlier session is told from the open one's.
    AuthFailed { user: Option<u64>, message: String },
    /// `Switch` finished (the other account's session is starting) or failed.
    Switched(Result<switcher::Switched, String>),
    /// `Forget` finished.
    Forgot { name: String, result: Result<(), String> },
    /// Progress of an email/password or QR login (login screen only).
    LoginStep(LoginStep),
    Gateway(GatewayEvent),
    MessagesLoaded { channel_id: Id, before: Option<Id>, result: Result<Vec<Message>, String> },
    /// Result of SendMessage; on success the MESSAGE_CREATE also arrives via the gateway.
    SendResult { channel_id: Id, nonce: String, result: Result<Message, String> },
    /// Edit/delete/reaction/ack failures worth a toast.
    ActionFailed(String),
    ImageLoaded { url: String, result: Result<DecodedImage, String> },
    /// Voice connection status, speaking indicators, devices.
    Voice(crate::voice::VoiceEvent),
    /// Chat-essentials answers; the UI hands them to `AppState::apply_chat`.
    Chat(ChatEvent),
    /// Social answers; the UI hands them to `AppState::apply_social`.
    Social(SocialEvent),
    /// Account/server answers; the UI hands them to `AppState::apply_account`.
    Account(AccountEvent),
    /// The activity thread and its fetches; the UI hands them to `AppState::activity`.
    Activity(crate::activity::ActivityEvent),
    /// Games on the local pipe and application names; the UI hands them to `AppState::rpc`.
    Rpc(crate::rpc::RpcEvent),
    /// Quest answers; the UI hands them to `AppState::quests`.
    Quests(crate::quests::QuestEvent),
}

/// Decoded image ready for texture upload. Static images have exactly one frame.
#[derive(Debug)]
pub struct DecodedImage {
    pub frames: Vec<ImageFrame>,
    /// A streamed animation (profile effects and banners, `cache::images::stream_frames`): `frames` holds the first frame, the rest
    /// arrive here.
    pub stream: Option<FrameStream>,
}

/// The rest of a streamed animation: frames in order, looping, decoded just ahead, each with the
/// number of the pass it belongs to. Bumping `rewind` makes the decoder start a new pass at the
/// first frame; dropping `rx` stops it.
#[derive(Debug)]
pub struct FrameStream {
    pub rx: std::sync::mpsc::Receiver<(u32, ImageFrame)>,
    pub rewind: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

#[derive(Debug)]
pub struct ImageFrame {
    pub image: egui::ColorImage,
    /// Display time for animated frames; 0 for static images.
    pub delay_ms: u32,
}

/// Backend -> UI channel that also wakes the UI.
#[derive(Clone)]
pub struct EventSink {
    tx: mpsc::Sender<BackendEvent>,
    ctx: egui::Context,
}

impl EventSink {
    pub fn new(tx: mpsc::Sender<BackendEvent>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }

    /// Wakes the UI for one pass, for an answer the backend wrote into a slot the UI holds.
    pub fn wake(&self) {
        self.ctx.request_repaint_after_for(Duration::from_millis(1), egui::ViewportId::ROOT);
    }

    /// Wakes the UI for one pass, shared by a burst; a plain `request_repaint` would cost two.
    /// The UI adds a settle pass itself when the event moved a widget (`ui::RustcordApp::ui`).
    pub fn send(&self, ev: BackendEvent) {
        self.send_after(ev, Duration::from_millis(1));
    }

    /// Like `send`, but the UI wakes within `delay`; egui keeps the earliest pending wake, so a
    /// burst of these costs one pass.
    pub fn send_after(&self, ev: BackendEvent, delay: Duration) {
        if self.tx.send(ev).is_ok() {
            self.ctx.request_repaint_after_for(delay, egui::ViewportId::ROOT);
        }
    }
}

/// UI -> backend handle. Cheap to clone.
#[derive(Clone)]
pub struct CommandSender(pub tmpsc::UnboundedSender<Command>);

impl CommandSender {
    pub fn send(&self, cmd: Command) {
        let _ = self.0.send(cmd);
    }
}

pub struct BackendHandle {
    pub cmd: CommandSender,
    pub events: mpsc::Receiver<BackendEvent>,
    /// Latest frame of each shown video (camera, Go Live, my previews); read per paint, see
    /// `VideoFrames::latest` and docs/VIDEO_DESIGN.md.
    pub video: Arc<crate::voice::video::VideoFrames>,
}

/// Starts the backend task on `rt`. Must be called once, from the eframe app creator.
pub fn spawn(rt: &tokio::runtime::Handle, ctx: egui::Context) -> BackendHandle {
    let (cmd_tx, cmd_rx) = tmpsc::unbounded_channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let video = Arc::new(crate::voice::video::VideoFrames::new(ctx.clone()));
    // In-app media (src/media): the same runtime, no new one.
    crate::media::net::init(rt.clone());
    let sink = EventSink::new(ev_tx, ctx);
    // Weak, so the loop still ends when the UI drops its sender.
    rt.spawn(run(cmd_rx, cmd_tx.downgrade(), sink, video.clone()));
    BackendHandle { cmd: CommandSender(cmd_tx), events: ev_rx, video }
}

// ---------------------------------------------------------------------------
// Backend loop (api implementer)
// ---------------------------------------------------------------------------

use crate::api::auth::{
    AuthClient, CAPTCHA_CANCELLED, CAPTCHA_REJECTED, CaptchaAnswer, CaptchaChallenge, EXPIRED, LoginError, LoginOutcome,
};
use crate::captcha::CaptchaReply;
use crate::gateway::remote_auth::RaKeys;
use crate::api::props::ClientProps;
use crate::api::{ApiClient, ApiError};
use crate::gateway::{GatewayCommand, GatewayHandle};
use crate::voice::VoiceManager;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

/// Typing indicator resend interval (FEATURES_NOTES §0.1 #8: the remote side shows it 10 s).
pub(crate) const TYPING_RESEND: Duration = Duration::from_secs(8);

/// A logged-in account: REST client + gateway connection.
struct Session {
    api: Arc<ApiClient>,
    gateway: GatewayHandle,
    /// REST tasks of this session. Dropping the set aborts them, so nothing from a
    /// logged-out session reaches the UI.
    tasks: tokio::task::JoinSet<()>,
    /// Only the first 401 of a session is reported as AuthFailed.
    auth_reported: Arc<AtomicBool>,
    voice: VoiceManager,
    /// This login is in the keyring: a rotated token replaces it there (`TokenSwap`).
    remember: bool,
    /// The token it started with: `Logout` deletes `user-token` only when it is this account's.
    token: Token,
    /// The gated action waiting for its 2FA re-check (`FinishMfa` / `CancelMfa`).
    mfa: Arc<std::sync::Mutex<Option<PendingMfa>>>,
    /// Set by `handle_account` for the `spawn` of the command it handles.
    gate: Option<Gate>,
    /// The captchas of friend requests, new DMs and sends (`api::with_captcha`).
    captchas: Arc<captcha_desk::CaptchaDesk>,
}

/// A gated action that got 60003: its ticket, the methods, and the command to retry.
struct PendingMfa {
    ticket: Secret,
    methods: Vec<crate::api::account::MfaKind>,
    op: AccountOp,
    cmd: Retry,
    /// Tells this entry apart from a later one (the expiry only drops its own).
    at: Instant,
}

/// A gated command kept for its retry.
enum Retry {
    Account(Box<AccountCommand>),
    Community(CommunityCommand),
}

/// The command a `spawn` runs may be gated: its op, a copy to keep for the retry, and (when it
/// is that retry) the re-check to pass first.
struct Gate {
    op: AccountOp,
    retry: Retry,
    finish: Option<MfaFinish>,
}

/// The re-check of a retry: ticket, the ticket's methods (to ask again), and the typed answer.
/// `Instant`: the pending entry's `at`, kept through a wrong-code retry so its TTL still ends it.
type MfaFinish = (Secret, Vec<crate::api::account::MfaKind>, crate::api::account::MfaKind, Secret, Instant);

/// A 60003 ticket lives about 5 minutes: the kept command (maybe holding passwords) goes then.
const MFA_TICKET_TTL: Duration = Duration::from_secs(300);

fn mfa_slot(m: &std::sync::Mutex<Option<PendingMfa>>) -> std::sync::MutexGuard<'_, Option<PendingMfa>> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn mfa_prompt(p: Option<MfaPrompt>) -> BackendEvent {
    BackendEvent::Account(AccountEvent::Mfa(p))
}

/// Where a rotated login token goes (FEATURES_NOTES §3.2): REST, the gateway, the keyring only
/// for a remembered login. Never a file, a log or an error text.
struct TokenSwap {
    gateway: tmpsc::UnboundedSender<GatewayCommand>,
    remember: bool,
    sink: EventSink,
}

impl TokenSwap {
    async fn apply(self, api: Arc<ApiClient>, token: Token) {
        let (gateway, remember) = (self.gateway, self.remember);
        let saved = tokio::task::spawn_blocking(move || swap_token(&api, &gateway, remember, token, crate::auth::save_token)).await;
        if let Some(e) = match saved {
            Ok(r) => r.err(),
            Err(_) => Some("credential store task failed".into()),
        } {
            self.sink.send(BackendEvent::ActionFailed(format!("Your login changed, but the new one could not be remembered ({e}).")));
        }
    }
}

/// Puts `token` in place of the session's: REST client, gateway (`SetToken` re-identifies),
/// and `save` (the keyring) only when `remember`. Returns `save`'s error.
fn swap_token(
    api: &ApiClient,
    gateway: &tmpsc::UnboundedSender<GatewayCommand>,
    remember: bool,
    token: Token,
    save: impl FnOnce(&Token) -> Result<(), String>,
) -> Result<(), String> {
    api.set_token(&token);
    // Gateway first: it holds the old token's 4004 only so long, and the keyring may block.
    let _ = gateway.send(GatewayCommand::SetToken(token.clone()));
    if remember { save(&token) } else { Ok(()) }
}

impl Session {
    fn start(api: Arc<ApiClient>, token: Token, remember: bool, props: &Arc<ClientProps>, sink: &EventSink, voice: &VoiceManager) -> Self {
        social::new_session();
        let gateway = crate::gateway::spawn(token.clone(), props.clone(), sink.clone(), voice.feed());
        voice.attach_gateway(Some(gateway.tx.clone()));
        let (mut tasks, auth_reported) = (tokio::task::JoinSet::new(), Arc::new(AtomicBool::new(false)));
        // Keeps my Spotify activity current while the Spotify connection shows it (idle otherwise).
        tasks.spawn(spotify::manager(api.clone()));
        Self { api, gateway, tasks, auth_reported, voice: voice.clone(), remember, token, mfa: Default::default(), gate: None, captchas: Default::default() }
    }

    fn token_swap(&self, sink: &EventSink) -> TokenSwap {
        TokenSwap { gateway: self.gateway.tx.clone(), remember: self.remember, sink: sink.clone() }
    }

    /// Ask the gateway to close (ending any call); returns its task so a caller can wait for it.
    fn shutdown(self) -> tokio::task::JoinHandle<()> {
        self.voice.attach_gateway(None);
        self.gateway.send(GatewayCommand::Shutdown);
        self.gateway.task
    }

    /// Run one REST call in its own task (the rate limiter serializes per bucket).
    /// `report` turns the outcome into an event (None = nothing to tell the UI).
    /// 401s become AuthFailed instead. A gated command (`gate`) that gets 60003 is kept for
    /// the 2FA prompt instead of being reported; its retry passes the re-check first.
    fn spawn<T: Send + 'static>(
        &mut self,
        sink: &EventSink,
        call: impl Future<Output = Result<T, ApiError>> + Send + 'static,
        report: impl FnOnce(Result<T, String>) -> Option<BackendEvent> + Send + 'static,
    ) {
        let sink = sink.clone();
        let auth_reported = self.auth_reported.clone();
        let user = self.token.user_id();
        let (api, slot, gate) = (self.api.clone(), self.mfa.clone(), self.gate.take());
        let call = crate::api::with_captcha(self.captchas.asker(&sink), call);
        self.tasks.spawn(async move {
            let (outcome, gate) = match gate {
                Some(Gate { op, retry, finish: Some((ticket, methods, kind, code, at)) }) => match api.mfa_finish(&ticket, kind, &code).await {
                    Ok(jwt) => {
                        sink.send(mfa_prompt(None));
                        (crate::api::with_mfa(&jwt, call).await, None)
                    }
                    // Wrong code: the ticket still works, ask again.
                    Err((e, Some(c))) if crate::api::account::WRONG_MFA_CODE.contains(&c) => {
                        let prompt = MfaPrompt { op, methods: methods.clone(), sms_phone: None, error: Some(e.to_string()), busy: false };
                        *mfa_slot(&slot) = Some(PendingMfa { ticket, methods, op, cmd: retry, at });
                        sink.send(mfa_prompt(Some(prompt)));
                        return;
                    }
                    Err((e, _)) => {
                        sink.send(mfa_prompt(None));
                        (Err(e), None)
                    }
                },
                gate => (call.await, gate),
            };
            let result = match (outcome, gate) {
                (Ok(v), _) => Ok(v),
                (Err(ApiError::Unauthorized), _) => {
                    if !auth_reported.swap(true, Ordering::Relaxed) {
                        sink.send(BackendEvent::AuthFailed { user, message: ApiError::Unauthorized.to_string() });
                    }
                    return;
                }
                (Err(ApiError::MfaRequired(ch)), Some(Gate { op, retry, .. })) if !ch.methods.is_empty() => {
                    let at = Instant::now();
                    let prompt = MfaPrompt { op, methods: ch.methods.clone(), sms_phone: None, error: None, busy: false };
                    *mfa_slot(&slot) = Some(PendingMfa { ticket: ch.ticket, methods: ch.methods, op, cmd: retry, at });
                    sink.send(mfa_prompt(Some(prompt)));
                    // Not passed in time: the ticket is dead, so drop the command (and its passwords).
                    tokio::time::sleep(MFA_TICKET_TTL).await;
                    let expired = {
                        let mut s = mfa_slot(&slot);
                        let mine = s.as_ref().is_some_and(|p| p.at == at);
                        mine && s.take().is_some()
                    };
                    if !expired {
                        return;
                    }
                    sink.send(mfa_prompt(None));
                    Err("The two-factor check timed out. Try again.".to_owned())
                }
                (Err(e), _) => Err(e.to_string()),
            };
            if let Some(ev) = report(result) {
                sink.send(ev);
            }
        });
    }
}

fn failed(what: &'static str) -> impl FnOnce(Result<(), String>) -> Option<BackendEvent> {
    move |r| r.err().map(|e| BackendEvent::ActionFailed(format!("{what}: {e}")))
}

/// Runs a REST call in the session, or (logged out) answers `report` with "Not connected" at
/// once, so every request gets its answer event.
fn rest<T: Send + 'static, F>(
    session: &mut Option<Session>,
    sink: &EventSink,
    call: impl FnOnce(Arc<ApiClient>) -> F,
    report: impl FnOnce(Result<T, String>) -> Option<BackendEvent> + Send + 'static,
) where
    F: Future<Output = Result<T, ApiError>> + Send + 'static,
{
    match session {
        Some(s) => {
            let fut = call(s.api.clone());
            s.spawn(sink, fut, report);
        }
        None => {
            if let Some(ev) = report(Err("Not connected".into())) {
                sink.send(ev);
            }
        }
    }
}



/// Acks are automatic: failures stay silent (except 401, handled in `spawn`); nothing while
/// logged out.
fn ack(session: &mut Option<Session>, sink: &EventSink, channel_id: Id, message_id: Id, thread: bool) {
    if let Some(s) = session {
        let api = s.api.clone();
        s.spawn(sink, async move { api.ack(channel_id, message_id, thread).await }, |_| None);
    }
}

/// Pending 2FA challenge of the last `LoginPassword` (Debug-safe: the ticket is a Secret).
#[derive(Debug)]
struct MfaTicket {
    ticket: Secret,
    login_instance_id: Option<String>,
    remember: bool,
}

/// A captcha nobody answers is given up after this (the parked request holds the password).
const CAPTCHA_TIMEOUT: Duration = Duration::from_secs(600);

/// A login request that waits for the user to solve Discord's captcha; its answer goes with the same
/// request again. The task is the 10-minute cap.
struct Parked {
    cmd: Command,
    challenge: CaptchaChallenge,
    /// What to show when the card cannot show the captcha (no webview).
    fallback: String,
    task: tokio::task::JoinHandle<()>,
}

type ParkedSlot = Arc<std::sync::Mutex<Option<Parked>>>;

fn unpark(slot: &ParkedSlot) {
    if let Some(p) = lock(slot).take() {
        p.task.abort();
    }
}

fn set_answer(cmd: &mut Command, answer: CaptchaAnswer) {
    match cmd {
        Command::LoginPassword { captcha, .. }
        | Command::ForgotPassword { captcha, .. }
        | Command::SubmitMfa { captcha, .. }
        | Command::SendMfaSms { captcha }
        | Command::QrExchange { captcha, .. } => *captcha = Some(answer),
        _ => {}
    }
}

/// A login request failed. A captcha the user can solve goes to the login card and parks `retry` (the
/// same request); an answered one that Discord still refuses is final: the next try is the user's click.
fn fail_or_park(slot: &ParkedSlot, again: &tmpsc::WeakUnboundedSender<Command>, sink: &EventSink, e: LoginError, retry: Command, answered: bool) {
    let challenge = match e.captcha {
        Some(ch) if crate::captcha::supported() => *ch,
        _ => return sink.send(login_step(LoginStep::Failed(e.message))),
    };
    if answered {
        return sink.send(login_step(LoginStep::Failed(CAPTCHA_REJECTED.into())));
    }
    let again = again.clone();
    let task = tokio::spawn(async move {
        tokio::time::sleep(CAPTCHA_TIMEOUT).await;
        if let Some(tx) = again.upgrade() {
            let _ = tx.send(Command::Captcha(CaptchaReply::Cancelled));
        }
    });
    let step = LoginStep::Captcha { sitekey: challenge.sitekey.clone(), rqdata: challenge.rqdata.clone() };
    if let Some(old) = lock(slot).replace(Parked { cmd: retry, challenge, fallback: e.message, task }) {
        old.task.abort();
    }
    sink.send(login_step(step));
}

/// A finished email/QR login re-enters the normal token path (validate, keyring, gateway).
fn relogin(again: &tmpsc::WeakUnboundedSender<Command>, token: Token, remember: bool) {
    if let Some(tx) = again.upgrade() {
        let _ = tx.send(Command::Login { token, remember });
    }
}

/// The login screen's unauthenticated client: one `/experiments` fingerprint (fetched by its first
/// request) and Discord's device cookies, shared by the email and QR flows (a new code reuses it).
fn login_client(slot: &mut Option<Arc<AuthClient>>, props: &ClientProps) -> Arc<AuthClient> {
    if let Some(c) = slot {
        return c.clone();
    }
    let c = Arc::new(AuthClient::new(props, Some(crate::config::paths().device_file())));
    *slot = Some(c.clone());
    c
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn login_step(step: LoginStep) -> BackendEvent {
    BackendEvent::LoginStep(step)
}

/// `Command::Activity`: op 3 through the gateway, icon fetches through the limiter, the rest
/// to the activity thread (local only).
fn handle_activity(cmd: crate::activity::ActivityCommand, session: &mut Option<Session>, sink: &EventSink, activity: &crate::activity::Service) {
    use crate::activity::{ActivityCommand as C, ActivityEvent};
    match cmd {
        // Without a session there is no presence to change; the UI sends it again after login.
        C::SetActivities { game, app, rpc } => {
            if let Some(s) = session {
                s.gateway.send(GatewayCommand::SetActivities { game, app, rpc });
            }
        }
        C::FetchApps(ids) => {
            let (asked, service) = (ids.clone(), activity.clone());
            rest(session, sink, move |api| async move { api.public_apps(&asked).await }, move |r| {
                let found = r.map_err(|e| eprintln!("rustcord: app icons: {e}")).ok()?;
                // Every asked id is answered (None: unknown app), so none is asked again.
                let icons: Vec<(Id, Option<String>)> = ids.iter().map(|&id| (id, found.iter().find(|a| a.id == id).and_then(|a| a.icon.clone()))).collect();
                service.save_apps(icons.clone());
                Some(BackendEvent::Activity(ActivityEvent::Apps(icons)))
            });
        }
        C::FetchAppName(id) => rest(session, sink, move |api| async move { api.public_apps(&[id]).await }, move |r| {
            let found = r.map_err(|e| eprintln!("rustcord: app name: {e}")).ok()?;
            Some(BackendEvent::Rpc(crate::rpc::RpcEvent::AppName(id, found.into_iter().find(|a| a.id == id).and_then(|a| a.name))))
        }),
        C::FetchButtons(key) => {
            let (user, sid, app) = key.clone();
            rest(session, sink, move |api| async move { api.activity_button_urls(user, &sid, app).await }, move |r| {
                Some(BackendEvent::Activity(ActivityEvent::Buttons(key, r.map_err(|e| eprintln!("rustcord: activity buttons: {e}")).ok())))
            });
        }
        C::SetAdded(games) => activity.set_added(games),
        C::ListWindows => activity.list_windows(),
    }
}

/// `Command::RpcRequest`: through the limiter, one request per game URL set or per click.
fn handle_rpc(req: crate::rpc::RpcRequest, session: &mut Option<Session>, sink: &EventSink, rpc: &crate::rpc::Service) {
    use crate::rpc::{RpcEvent, RpcRequest as R};
    match req {
        // A failed or late answer still answers (None per URL): the held op 3 goes without the pictures.
        R::ProxyImages { app, urls } => {
            let asked = urls.clone();
            let call = move |api: Arc<ApiClient>| async move {
                tokio::time::timeout(crate::rpc::IMAGE_WAIT, api.external_assets(app, &asked)).await.unwrap_or_else(|_| Err(ApiError::Network("timed out".into())))
            };
            rest(session, sink, call, move |r| {
                let found = r.map_err(|e| eprintln!("rustcord: game images: {e}")).unwrap_or_default();
                let path = |u: &String| found.iter().find(|f| f.0 == *u).map(|f| f.1.clone());
                Some(BackendEvent::Rpc(RpcEvent::Images(app, urls.iter().map(|u| (u.clone(), path(u))).collect())))
            });
        }
        // The secret never leaves the `Secret`: from the answer to the pipe write.
        R::Join { user, session_id, app, invite } => {
            let rpc = rpc.clone();
            rest(session, sink, move |api| async move { api.activity_secret(user, &session_id, app, invite).await }, move |r| {
                failed("Couldn't join")(r.map(|secret| rpc.send(crate::rpc::RpcCommand::Dispatch { app, secret })))
            });
        }
        // One message per call: to a channel (the "+" menu) or to a person's DM (a game's answer).
        R::InviteToPlay { to, app, party_id, session_id, nonce } => rest(
            session,
            sink,
            move |api| async move {
                let channel = match to {
                    crate::rpc::InviteTo::Channel(c) => c,
                    crate::rpc::InviteTo::User(u) => api.open_dm(u).await?.id,
                };
                api.invite_to_play(channel, app, &session_id, &party_id, &nonce).await
            },
            failed("Couldn't send the invite"),
        ),
        R::AskToJoin { user, app, party_id, session_id, nonce } => rest(
            session,
            sink,
            move |api| async move {
                let dm = api.open_dm(user).await?;
                api.ask_to_join(dm.id, app, &session_id, &party_id, &nonce).await
            },
            failed("Couldn't ask to join"),
        ),
    }
}

/// `Command::Quests` (docs/QUESTS_NOTES.md): one request per click, the page open's fetch, or one
/// video progress send per 10 s of real play. Logged out: every one is answered "Not connected".
/// Errors are already quest copy (`api::quests`: captcha, 401 without logout).
fn handle_quests(cmd: crate::quests::QuestCommand, session: &mut Option<Session>, sink: &EventSink) {
    use crate::quests::{QuestCommand as C, QuestEvent as E};
    let ev = |e: E| Some(BackendEvent::Quests(e));
    let failed = move |quest_id: Id, stop_video: bool| move |message: String| ev(E::Failed { quest_id, message, stop_video });
    match cmd {
        C::Fetch => {
            rest(session, sink, |api| async move { api.quests_me().await }, move |r| ev(E::Loaded(r)));
            // The header just stays without a balance if this fails.
            rest(session, sink, |api| async move { api.orbs_balance().await }, move |r| {
                r.map_err(|e| eprintln!("rustcord: Orbs balance: {e}")).ok().and_then(|n| ev(E::Orbs(n)))
            });
        }
        C::Enroll { quest_id, sealed } => rest(session, sink, |api| async move { api.quest_enroll(quest_id, sealed.as_deref()).await }, move |r| {
            r.map_or_else(failed(quest_id, false), |s| ev(E::Status(Box::new(s))))
        }),
        C::VideoProgress { quest_id, timestamp } => {
            rest(session, sink, |api| async move { api.quest_video_progress(quest_id, timestamp).await }, move |r| match r {
                Ok(s) => ev(E::VideoSaved(Box::new(s))),
                Err(e) => {
                    eprintln!("rustcord: quest video progress: {e}");
                    failed(quest_id, true)(crate::quests::VIDEO_FAILED.into())
                }
            })
        }
        C::Claim { quest_id, platform, sealed } => rest(session, sink, |api| async move { api.quest_claim(quest_id, platform, sealed.as_deref()).await }, move |r| {
            r.map_or_else(failed(quest_id, false), |a| {
                let error = a.errors.into_iter().map(|e| e.message).find(|m| !m.is_empty());
                ev(E::Claimed { quest_id, claimed_at: a.claimed_at, error })
            })
        }),
        C::RewardCode { quest_id } => rest(session, sink, |api| async move { api.quest_reward_code(quest_id).await }, move |r| {
            ev(E::Code { quest_id, code: r.map(Arc::new) })
        }),
    }
}

/// After a login: fetch the detectable-games list when the saved one is missing or a day old,
/// once per run (a failure waits for the next start), a little after the session's own start.
fn refresh_detectable(session: &mut Option<Session>, sink: &EventSink, activity: &crate::activity::Service, fetched: &mut bool) {
    use crate::activity::{ActivityEvent, Table};
    let path = crate::activity::table_path();
    if *fetched || crate::config::offline_mode() || !crate::activity::table_stale(&path) {
        return;
    }
    *fetched = true;
    let service = activity.clone();
    rest(
        session,
        sink,
        move |api| async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let body = api.detectable_games().await?;
            // ~13 MB of JSON: parsed and saved on a blocking thread, the body dropped after.
            let parsed = tokio::task::spawn_blocking(move || {
                let t = Table::from_json(&body)?;
                t.save(&path);
                Ok::<_, String>(Arc::new(t))
            });
            parsed.await.map_err(|e| ApiError::Decode(e.to_string()))?.map_err(ApiError::Decode)
        },
        move |r| match r {
            Ok(t) => {
                service.table(t.clone());
                Some(BackendEvent::Activity(ActivityEvent::Table(t)))
            }
            Err(e) => {
                eprintln!("rustcord: games list: {e}");
                None
            }
        },
    );
}

async fn run(
    mut cmds: tmpsc::UnboundedReceiver<Command>,
    again: tmpsc::WeakUnboundedSender<Command>,
    sink: EventSink,
    video: Arc<crate::voice::video::VideoFrames>,
) {
    let props = Arc::new(ClientProps::new(&crate::config::Settings::load()));
    let images = crate::cache::images::ImageLoader::new();
    // Outlives logins: device and input-mode choices are kept for the next call.
    let voice = VoiceManager::spawn(sink.clone(), video);
    // Game detection (its own thread; local files only) and the games list fetched once a run.
    let activity = crate::activity::Service::spawn(sink.clone());
    // The game connection: off until the UI sends the setting.
    let rpc = crate::rpc::Service::spawn(sink.clone(), crate::rpc::BASE.into());
    let mut detectable_fetched = false;
    let mut session: Option<Session> = None;
    let not_connected = || BackendEvent::ActionFailed("Not connected".into());
    // Login screen state: unauthenticated client (+ fingerprint), 2FA ticket, running QR flow.
    let mut auth_client: Option<Arc<AuthClient>> = None;
    // Shared with the spawned password login, which may finish while other commands run.
    let mfa: Arc<std::sync::Mutex<Option<MfaTicket>>> = Default::default();
    let mut qr: Option<tokio::task::JoinHandle<()>> = None;
    // A login request waiting for the captcha in the card; shared with the tasks that run the requests.
    let parked: ParkedSlot = Default::default();
    // Shown as a toast once the password login's token is accepted.
    let notice: Arc<std::sync::Mutex<Option<&'static str>>> = Default::default();
    let mut chat = ChatBackend::default();

    while let Some(cmd) = cmds.recv().await {
        if let Some(s) = &mut session {
            while s.tasks.try_join_next().is_some() {}
        }
        match cmd {
            Command::Login { token, remember } => {
                let api = Arc::new(ApiClient::new(token.clone(), props.clone()));
                match api.me().await {
                    Ok(_) => {
                        // Only a token that works ends the session that is open (Add account keeps its account
                        // usable until here); bounded, so no event of the old connection arrives after LoggedIn.
                        if let Some(old) = session.take() {
                            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), old.shutdown()).await;
                        }
                        // LoggedIn first: the UI shows an ActionFailed that arrives while the
                        // login card is busy as a login error, which would hide the toast below.
                        sink.send(BackendEvent::LoggedIn);
                        // Logged in (maybe through another tab): drop leftover login-screen credentials.
                        *lock(&mfa) = None;
                        unpark(&parked);
                        auth_client = None;
                        // Like the web client: a login ends the fingerprint, the device cookies stay.
                        tokio::task::spawn_blocking(|| crate::api::auth::forget_fingerprint(&crate::config::paths().device_file()));
                        if let Some(n) = lock(&notice).take() {
                            sink.send(BackendEvent::ActionFailed(n.into()));
                        }
                        session = Some(Session::start(api, token.clone(), remember, &props, &sink, &voice));
                        refresh_detectable(&mut session, &sink, &activity, &mut detectable_fetched);
                        if remember {
                            let t = token.clone();
                            let saved = tokio::task::spawn_blocking(move || crate::auth::save_token(&t)).await;
                            let err = match saved {
                                Ok(Ok(())) => None,
                                Ok(Err(e)) => Some(e),
                                Err(_) => Some("credential store task failed".to_owned()),
                            };
                            if let Some(e) = err {
                                sink.send(BackendEvent::ActionFailed(format!(
                                    "Logged in, but the login could not be remembered ({e})."
                                )));
                            }
                        }
                    }
                    // Not AuthFailed: that is a signed-in session's token being rejected (the UI then logs it out).
                    // This token never signed in anything, and another account may be open behind the login card.
                    Err(ApiError::Unauthorized) => {
                        *lock(&notice) = None;
                        sink.send(login_step(LoginStep::Failed("That token was rejected.".into())))
                    }
                    // Network, 5xx, rate limit: the login card shows this inline too.
                    Err(e) => {
                        *lock(&notice) = None;
                        sink.send(BackendEvent::ActionFailed(format!("Could not log in: {e}")))
                    }
                }
            }
            Command::Resume { token } => {
                if let Some(old) = session.take() {
                    old.shutdown();
                }
                let api = Arc::new(ApiClient::new(token.clone(), props.clone()));
                // Resume runs with the token the keyring held: a rotated one goes back there.
                session = Some(Session::start(api, token, true, &props, &sink, &voice));
                refresh_detectable(&mut session, &sink, &activity, &mut detectable_fetched);
            }
            // One user action = one request, never retried. The password login runs in its own task:
            // its first request may fetch the fingerprint first, which must not stall other commands.
            Command::LoginPassword { login, password, remember, captcha } => {
                unpark(&parked);
                *lock(&mfa) = None;
                let retry = Command::LoginPassword { login: login.clone(), password: password.clone(), remember, captcha: None };
                // Test hook: a captcha without a request to Discord (docs/AUTH_NOTES.md section 0).
                if std::env::var_os("RUSTCORD_CAPTCHA_DEMO").is_some() {
                    match &captcha {
                        None => fail_or_park(&parked, &again, &sink, crate::api::auth::demo_captcha(), retry, false),
                        Some(a) => {
                            let n = crate::api::auth::captcha_headers(a).len();
                            sink.send(login_step(LoginStep::Failed(format!("Captcha demo: Discord would now get the answer in {n} header(s)."))));
                        }
                    }
                    continue;
                }
                let client = login_client(&mut auth_client, &props);
                let (sink, again, mfa, notice, parked) = (sink.clone(), again.clone(), mfa.clone(), notice.clone(), parked.clone());
                tokio::spawn(async move {
                    match client.login(&login, &password, captcha.as_ref()).await {
                        Ok(LoginOutcome::Token { token, update_password }) => {
                            *lock(&notice) =
                                update_password.then_some("Discord asks you to change your password. Do it in the official app.");
                            relogin(&again, token, remember);
                        }
                        Ok(LoginOutcome::Mfa { ticket, login_instance_id, methods }) => {
                            *lock(&mfa) =
                                Some(MfaTicket { ticket, login_instance_id, remember });
                            sink.send(login_step(LoginStep::MfaRequired { methods }));
                        }
                        Err(e) => fail_or_park(&parked, &again, &sink, e, retry, captcha.is_some()),
                    }
                });
            }
            Command::ForgotPassword { login, captcha } => {
                unpark(&parked);
                let retry = Command::ForgotPassword { login: login.clone(), captcha: None };
                let client = login_client(&mut auth_client, &props);
                let (sink, again, parked) = (sink.clone(), again.clone(), parked.clone());
                tokio::spawn(async move {
                    match client.forgot_password(&login, captcha.as_ref()).await {
                        Ok(()) => sink.send(login_step(LoginStep::ResetSent { email: login.trim().to_owned() })),
                        Err(e) => fail_or_park(&parked, &again, &sink, e, retry, captcha.is_some()),
                    }
                });
            }
            Command::SubmitMfa { method, code, captcha } => {
                let ticket = lock(&mfa).take();
                match (ticket, &auth_client) {
                    (Some(t), Some(client)) => {
                        match client.verify_mfa(method, &code, &t.ticket, t.login_instance_id.as_deref(), captcha.as_ref()).await {
                            Ok(token) => {
                                auth_client = None;
                                relogin(&again, token, t.remember);
                            }
                            Err(e) => {
                                if e.keep_ticket {
                                    *lock(&mfa) = Some(t);
                                }
                                let retry = Command::SubmitMfa { method, code, captcha: None };
                                fail_or_park(&parked, &again, &sink, e, retry, captcha.is_some());
                            }
                        }
                    }
                    _ => sink.send(login_step(LoginStep::Failed(EXPIRED.into()))),
                }
            }
            Command::SendMfaSms { captcha } => {
                let ticket = lock(&mfa).as_ref().map(|t| t.ticket.clone());
                match (ticket, &auth_client) {
                    (Some(ticket), Some(client)) => match client.send_mfa_sms(&ticket, captcha.as_ref()).await {
                        Ok(phone) => sink.send(login_step(LoginStep::SmsSent { phone })),
                        Err(e) => {
                            if !e.keep_ticket {
                                *lock(&mfa) = None;
                            }
                            fail_or_park(&parked, &again, &sink, e, Command::SendMfaSms { captcha: None }, captcha.is_some());
                        }
                    },
                    _ => sink.send(login_step(LoginStep::Failed(EXPIRED.into()))),
                }
            }
            Command::StartQrLogin { remember } => {
                if let Some(old) = qr.take() {
                    old.abort();
                }
                unpark(&parked);
                // Created now so the exchange after the scan has the device's cookies and fingerprint.
                login_client(&mut auth_client, &props);
                let (props, sink, again) = (props.clone(), sink.clone(), again.clone());
                qr = Some(tokio::spawn(async move {
                    if let Some((ticket, keys)) = crate::gateway::remote_auth::run(props, sink).await
                        && let Some(tx) = again.upgrade()
                    {
                        let _ = tx.send(Command::QrExchange { ticket, keys: Arc::new(keys), remember, captcha: None });
                    }
                }));
            }
            // The phone approved: one exchange per ticket, never retried (a captcha is answered once).
            Command::QrExchange { ticket, keys, remember, captcha } => {
                let auth = login_client(&mut auth_client, &props);
                let (sink, again, parked) = (sink.clone(), again.clone(), parked.clone());
                tokio::spawn(async move {
                    match auth.remote_auth_login(&ticket, captcha.as_ref()).await {
                        Ok(encrypted) => match keys.token(&encrypted) {
                            Ok(token) => relogin(&again, token, remember),
                            Err(msg) => sink.send(login_step(LoginStep::Failed(msg))),
                        },
                        Err(e) => {
                            let answered = captcha.is_some();
                            fail_or_park(&parked, &again, &sink, e, Command::QrExchange { ticket, keys, remember, captcha: None }, answered);
                        }
                    }
                });
            }
            Command::AppInfo { app, slot } => app_info::handle(app, slot, &mut session, &sink),
            Command::Directory { req, guild, slot } => directory::handle(req, guild, slot, &mut session, &sink),
            Command::AckSafety { channel_id, ids } => {
                if let Some(s) = &mut session {
                    let api = s.api.clone();
                    s.spawn(&sink, async move { api.ack_safety_warnings(channel_id, &ids).await }, |_| None);
                }
            }
            Command::CaptchaFor { id, reply } => {
                if let Some(s) = &session {
                    s.captchas.reply(id, reply);
                }
            }
            Command::Captcha(reply) => {
                let Some(p) = lock(&parked).take() else { continue }; // late or duplicate
                p.task.abort();
                match reply {
                    CaptchaReply::Solved(key) => {
                        let mut cmd = p.cmd;
                        set_answer(&mut cmd, p.challenge.answer(key));
                        if let Some(tx) = again.upgrade() {
                            let _ = tx.send(cmd);
                        }
                    }
                    CaptchaReply::Cancelled => sink.send(login_step(LoginStep::Failed(CAPTCHA_CANCELLED.into()))),
                    CaptchaReply::Unavailable => sink.send(login_step(LoginStep::Failed(p.fallback))),
                }
            }
            Command::CancelQrLogin => {
                if let Some(t) = qr.take() {
                    t.abort();
                }
            }
            Command::Switch { from, to } => {
                if switcher::switch(&mut session, from, to, &props, &sink, &voice).await {
                    refresh_detectable(&mut session, &sink, &activity, &mut detectable_fetched);
                }
            }
            Command::Remember { user } => {
                let _ = tokio::task::spawn_blocking(move || crate::auth::remember_active(user)).await;
            }
            Command::Forget { user, name } => switcher::forget(user, name, &sink).await,
            Command::Logout { user, revoke } => {
                if let Some(t) = qr.take() {
                    t.abort();
                }
                unpark(&parked);
                *lock(&mfa) = None;
                auth_client = None;
                // Like the image cache: the app icons of this account's friends' activities go.
                activity.save_apps(Vec::new());
                let mut session_token = None;
                // A stale logout (of an account that is not the open session's) never ends the open one.
                if let Some(old) = session.take_if(|s| !switcher::is_foreign(user, &s.token)) {
                    session_token = Some(old.token.clone());
                    // Gateway first (a 4004 after the token dies would show as AuthFailed on the new
                    // login screen), bounded so no event of the old connection arrives after Offline.
                    // Then end the token at Discord; errors ignored, a logout always completes locally.
                    let api = old.api.clone();
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), old.shutdown()).await;
                    if revoke {
                        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), api.logout()).await;
                    }
                }
                // Awaited so a following Login cannot race with the delete.
                if let Ok(Err(e)) = tokio::task::spawn_blocking(move || crate::auth::sign_out(user, session_token.as_ref())).await {
                    sink.send(BackendEvent::ActionFailed(format!("Logged out, but {e}.")));
                }
                sink.send(BackendEvent::Conn(ConnState::Offline));
            }
            Command::FetchMessages { channel_id, before, limit } => match &mut session {
                Some(s) => {
                    let api = s.api.clone();
                    s.spawn(&sink, async move { api.messages(channel_id, before, limit).await }, move |result| {
                        Some(BackendEvent::MessagesLoaded { channel_id, before, result })
                    });
                }
                None => sink.send(BackendEvent::MessagesLoaded { channel_id, before, result: Err("offline".into()) }),
            },
            Command::SendMessage { channel_id, content, nonce, reply } => match &mut session {
                Some(s) => {
                    chat.typing.reset(channel_id);
                    let api = s.api.clone();
                    let n = nonce.clone();
                    s.spawn(
                        &sink,
                        async move { api.send_message(channel_id, &content, &n, reply.as_ref()).await },
                        move |result| Some(BackendEvent::SendResult { channel_id, nonce, result }),
                    );
                }
                // SendResult (not ActionFailed) so the pending message is marked failed.
                None => sink.send(BackendEvent::SendResult { channel_id, nonce, result: Err("Not connected".into()) }),
            },
            Command::EditMessage { channel_id, message_id, content } => match &mut session {
                Some(s) => {
                    let api = s.api.clone();
                    s.spawn(
                        &sink,
                        async move { api.edit_message(channel_id, message_id, &content).await.map(drop) },
                        failed("Could not edit the message"),
                    );
                }
                None => sink.send(not_connected()),
            },
            Command::DeleteMessage { channel_id, message_id } => match &mut session {
                Some(s) => {
                    let api = s.api.clone();
                    s.spawn(
                        &sink,
                        async move { api.delete_message(channel_id, message_id).await },
                        failed("Could not delete the message"),
                    );
                }
                None => sink.send(not_connected()),
            },
            Command::AddReaction { channel_id, message_id, emoji } => match &mut session {
                Some(s) => {
                    let api = s.api.clone();
                    s.spawn(
                        &sink,
                        async move { api.add_reaction(channel_id, message_id, &emoji).await },
                        failed("Could not add the reaction"),
                    );
                }
                None => sink.send(not_connected()),
            },
            Command::RemoveReaction { channel_id, message_id, emoji } => match &mut session {
                Some(s) => {
                    let api = s.api.clone();
                    s.spawn(
                        &sink,
                        async move { api.remove_reaction(channel_id, message_id, &emoji).await },
                        failed("Could not remove the reaction"),
                    );
                }
                None => sink.send(not_connected()),
            },
            Command::Ack { channel_id, message_id } => ack(&mut session, &sink, channel_id, message_id, false),
            Command::AckThread { channel_id, message_id } => ack(&mut session, &sink, channel_id, message_id, true),
            // Automatic on channel switch; nothing to do while logged out.
            Command::SubscribeMemberList { guild_id, channel_id } => {
                if let Some(s) = &session {
                    s.gateway.send(GatewayCommand::SubscribeMemberList { guild_id, channel_id });
                }
            }
            Command::Reconnect => {
                if let Some(s) = &session {
                    s.gateway.send(GatewayCommand::Reconnect);
                }
            }
            Command::LoadImage { url, max_side } => images.request(url, max_side, sink.clone()),
            // Not logged in: the voice task answers JoinVoice with "Not connected".
            Command::JoinVoice { guild_id, channel_id } => voice.join(guild_id, channel_id),
            Command::LeaveVoice => voice.leave(),
            Command::RingCall { channel_id, recipients, check_ringable } => rest(
                &mut session,
                &sink,
                |api| async move {
                    if check_ringable && !api.call_ringable(channel_id).await? {
                        return Ok(());
                    }
                    api.ring_call(channel_id, recipients.as_deref()).await
                },
                failed("Could not ring"),
            ),
            Command::StopRinging { channel_id, recipients } => rest(
                &mut session,
                &sink,
                |api| async move { api.stop_ringing(channel_id, recipients.as_deref()).await },
                failed("Could not decline the call"),
            ),
            Command::SetSelfMute(on) => voice.set_self_mute(on),
            Command::SetSelfDeaf(on) => voice.set_self_deaf(on),
            Command::SetVoiceDevices { input, output } => voice.set_devices(input, output),
            Command::SetVoiceInputMode(mode) => voice.set_input_mode(mode),
            Command::ListVoiceDevices => voice.list_devices(),
            Command::MicTest(on) => voice.mic_test(on),
            Command::Video(cmd) => voice.video(cmd),
            Command::LoadSounds(src) => {
                let wake = sink.clone();
                rest(
                    &mut session,
                    &sink,
                    |api| async move {
                        match src {
                            crate::voice::soundboard::Source::Defaults => api.soundboard_defaults().await,
                            crate::voice::soundboard::Source::Guild(g) => api.guild_sounds(g).await,
                        }
                    },
                    move |r| {
                        crate::voice::soundboard::store(|s| s.answered(src, r));
                        wake.wake();
                        None
                    },
                );
            }
            Command::PlaySound { channel_id, sound_id, source_guild_id } => rest(
                &mut session,
                &sink,
                |api| async move { api.send_sound(channel_id, sound_id, source_guild_id).await },
                failed("Could not play the sound"),
            ),
            Command::SetVoiceStatus { channel_id, status } => rest(
                &mut session,
                &sink,
                |api| async move { api.set_voice_status(channel_id, status.as_deref()).await },
                failed("Could not set the channel status"),
            ),
            Command::LoadStreamPreview { stream_key } => rest(
                &mut session,
                &sink,
                {
                    let key = stream_key.clone();
                    |api| async move { api.stream_preview(&key).await }
                },
                move |result| {
                    let ev = crate::model::VoiceInfoEvent::StreamPreview { key: stream_key, result };
                    Some(BackendEvent::Gateway(GatewayEvent::VoiceInfo(ev)))
                },
            ),
            Command::Chat(c) => handle_chat(c, &mut session, &sink, &props, &mut chat),
            Command::Social(c) => handle_social(c, &mut session, &sink),
            Command::Account(c) => handle_account(c, &mut session, &sink, None),
            Command::Community(c) => handle_community(c, &mut session, &sink, None),
            Command::Activity(c) => handle_activity(c, &mut session, &sink, &activity),
            Command::Rpc(c) => rpc.send(c),
            Command::RpcRequest(r) => handle_rpc(r, &mut session, &sink, &rpc),
            Command::Quests(c) => handle_quests(c, &mut session, &sink),
            Command::Spotify(c) => handle_spotify(c, &mut session),
        }
    }

    if let Some(s) = session.take() {
        s.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::chat::TypingThrottle;

    #[test]
    fn a_captcha_answer_goes_into_the_parked_request() {
        let answer = || CaptchaChallenge { sitekey: "k".into(), rqdata: None, rqtoken: Some("rq".into()), session_id: None }.answer(Secret::new("tok".into()));
        let has = |c: &Option<CaptchaAnswer>| c.as_ref().is_some_and(|a| a.key.expose() == "tok" && a.rqtoken.as_deref() == Some("rq"));
        let keys = Arc::new(RaKeys::generate().unwrap());
        let mut cmds = vec![
            Command::LoginPassword { login: "a".into(), password: Secret::new("p".into()), remember: true, captcha: None },
            Command::ForgotPassword { login: "a@b.c".into(), captcha: None },
            Command::SubmitMfa { method: MfaMethod::Totp, code: Secret::new("1".into()), captcha: None },
            Command::SendMfaSms { captcha: None },
            Command::QrExchange { ticket: Secret::new("t".into()), keys, remember: false, captcha: None },
        ];
        for c in &mut cmds {
            set_answer(c, answer());
            assert!(
                match c {
                    Command::LoginPassword { captcha, .. }
                    | Command::ForgotPassword { captcha, .. }
                    | Command::SubmitMfa { captcha, .. }
                    | Command::SendMfaSms { captcha }
                    | Command::QrExchange { captcha, .. } => has(captcha),
                    _ => false,
                },
                "{c:?}"
            );
        }
        // Anything else is left alone.
        let mut logout = Command::Logout { user: None, revoke: true };
        set_answer(&mut logout, answer());
        assert!(matches!(logout, Command::Logout { .. }));
    }

    #[test]
    fn typing_throttle_per_channel_and_reset() {
        let mut t = TypingThrottle::default();
        let t0 = Instant::now();
        assert!(t.should_send(Id(1), t0));
        assert!(!t.should_send(Id(1), t0 + Duration::from_secs(7)));
        assert!(t.should_send(Id(2), t0), "other channels have their own window");
        assert!(t.should_send(Id(1), t0 + TYPING_RESEND));
        t.reset(Id(1));
        assert!(t.should_send(Id(1), t0 + TYPING_RESEND), "a sent message resets the throttle");
        assert!(!t.should_send(Id(1), t0 + TYPING_RESEND + Duration::from_secs(1)));
        // Old entries are dropped on the way.
        assert!(t.should_send(Id(3), t0 + Duration::from_secs(60)));
        assert_eq!(t.last.len(), 1);
    }

    #[test]
    fn an_event_wakes_one_pass() {
        let ctx = egui::Context::default();
        let pass = || ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        // The first passes settle egui itself (fonts …).
        for _ in 0..5 {
            pass();
        }
        assert!(!ctx.has_requested_repaint());
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx, ctx.clone());
        sink.send(BackendEvent::ActionFailed("a".into()));
        sink.send(BackendEvent::ActionFailed("b".into()));
        assert!(ctx.has_requested_repaint());
        pass();
        // egui's own settle pass (`request_repaint`) would still be pending here.
        assert!(!ctx.has_requested_repaint());
        assert_eq!(rx.try_iter().count(), 2);
    }

    #[test]
    fn upload_bytes_debug_is_short() {
        let s = UploadSource::Bytes(vec![7u8; 4096].into());
        assert_eq!(format!("{s:?}"), "Bytes(4096 bytes)");
    }

    #[tokio::test]
    async fn chat_commands_offline_answer_or_stay_silent() {
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx, egui::Context::default());
        let props = ClientProps::new(&crate::config::Settings::default());
        let (mut session, mut chat) = (None, ChatBackend::default());
        let mut run = |c| handle_chat(c, &mut session, &sink, &props, &mut chat);
        run(ChatCommand::Typing { channel_id: Id(1) });
        run(ChatCommand::SearchMembers { guild_id: Id(1), query: "ab".into(), limit: 10 });
        run(ChatCommand::FetchPins { channel_id: Id(1), before: None });
        run(ChatCommand::SendWithFiles { channel_id: Id(1), content: String::new(), nonce: "n".into(), reply: None, files: Vec::new() });
        run(ChatCommand::PinMessage { channel_id: Id(1), message_id: Id(2) });
        run(ChatCommand::Forward { channel_id: Id(1), guild_id: None, message_id: Id(2), dest: Id(3), nonce: "n".into() });
        run(ChatCommand::PollVote { channel_id: Id(1), message_id: Id(2), answer_ids: vec![1], restore: vec![2] });
        run(ChatCommand::FetchPollVoters { channel_id: Id(1), message_id: Id(2), answer_id: 3, after: None });
        let poll = PollDraft { question: "Q?".into(), answers: vec!["a".into(), "b".into()], hours: 24, multi: false };
        run(ChatCommand::SendPoll { channel_id: Id(1), nonce: "n".into(), poll });
        let evs: Vec<BackendEvent> = rx.try_iter().collect();
        assert!(matches!(&evs[0], BackendEvent::Chat(ChatEvent::PinsLoaded { result: Err(_), .. })), "{evs:?}");
        assert!(matches!(&evs[1], BackendEvent::SendResult { result: Err(_), .. }));
        assert!(matches!(&evs[2], BackendEvent::ActionFailed(m) if m.contains("pin")));
        assert!(matches!(&evs[3], BackendEvent::Chat(ChatEvent::Forwarded { dest: Id(3), result: Err(_) })));
        assert!(matches!(&evs[4], BackendEvent::Chat(ChatEvent::PollVoteFailed { restore, .. }) if restore == &[2]));
        assert!(matches!(&evs[5], BackendEvent::Chat(ChatEvent::PollVoters { answer_id: 3, result: Err(_), .. })));
        assert!(matches!(&evs[6], BackendEvent::Chat(ChatEvent::PollPosted { channel_id: Id(1), result: Err(_) })));
        assert_eq!(evs.len(), 7, "typing and member search stay silent offline");
    }

    #[tokio::test]
    async fn account_commands_offline_answer_with_their_op() {
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx, egui::Context::default());
        let mut session = None;
        let kick = AccountCommand::KickMember { guild_id: Id(1), user_id: Id(2), reason: None };
        let op = kick.op();
        assert_eq!(op, AccountOp { kind: OpKind::KickMember, target: Some(Id(2)) });
        handle_account(kick, &mut session, &sink, None);
        handle_account(AccountCommand::ResolveInvite { code: "abc".into() }, &mut session, &sink, None);
        handle_account(AccountCommand::SetPersistentStatus { status: UserStatus::Dnd }, &mut session, &sink, None);
        let pw = || Secret::new("pw".into());
        handle_account(AccountCommand::ChangePassword { password: pw(), new_password: pw() }, &mut session, &sink, None);
        handle_account(AccountCommand::FinishMfa { kind: crate::api::account::MfaKind::Totp, code: pw() }, &mut session, &sink, None);
        let evs: Vec<BackendEvent> = rx.try_iter().collect();
        assert!(
            matches!(&evs[0], BackendEvent::Account(AccountEvent::Done { op: o, result: Err(e) }) if *o == op && e.starts_with("Could not kick")),
            "{evs:?}"
        );
        assert!(matches!(&evs[1], BackendEvent::Account(AccountEvent::InviteResolved { code, result: Err(_) }) if code == "abc"));
        assert!(matches!(&evs[2], BackendEvent::Account(AccountEvent::Done { op: AccountOp { kind: OpKind::SetPersistentStatus, target: None }, .. })));
        assert!(matches!(&evs[3], BackendEvent::Account(AccountEvent::Done { op: AccountOp { kind: OpKind::ChangePassword, .. }, result: Err(e) }) if e.contains("password")));
        // No pending re-check offline: the prompt closes with a hint.
        assert!(matches!(&evs[4], BackendEvent::Account(AccountEvent::Mfa(None))));
        assert!(matches!(&evs[5], BackendEvent::ActionFailed(m) if m.contains("expired")));
        assert_eq!(evs.len(), 6);
    }

    #[test]
    fn gated_commands_keep_a_retry_copy() {
        let pw = Secret::new("pw".into());
        let gated = [
            AccountCommand::LogoutSessions { id_hashes: vec!["h".into()] },
            AccountCommand::RevokeAuthorizedApp { token_id: Id(3) },
            AccountCommand::ChangePassword { password: pw.clone(), new_password: pw.clone() },
            AccountCommand::DisableTotp,
            AccountCommand::SetSmsMfa { enable: true, password: pw.clone() },
            AccountCommand::DeleteSecurityKey { id: Id(4) },
            AccountCommand::UpdateUsername { username: "u".into(), password: pw },
        ];
        for c in gated {
            let copy = c.mfa_retry().expect("gated");
            assert_eq!(copy.op(), c.op());
        }
        assert!(AccountCommand::FetchSecurityKeys.mfa_retry().is_none());
        assert!(AccountCommand::KickMember { guild_id: Id(1), user_id: Id(2), reason: None }.mfa_retry().is_none());
    }

    #[test]
    fn token_swap_reaches_rest_and_gateway_and_the_keyring_only_when_remembered() {
        let props = Arc::new(ClientProps::new(&crate::config::Settings::default()));
        let old = Token::parse(&"o".repeat(30)).unwrap();
        let new = Token::parse(&"n".repeat(30)).unwrap();
        for remember in [false, true] {
            let api = ApiClient::new(old.clone(), props.clone());
            let (gw, mut gw_rx) = tmpsc::unbounded_channel();
            let mut saved = Vec::new();
            // The keyring is the only store `swap_token` can write to; nothing else is passed in.
            let r = swap_token(&api, &gw, remember, new.clone(), |t| {
                saved.push(t.clone());
                Ok(())
            });
            assert!(r.is_ok());
            assert_eq!(saved, if remember { vec![new.clone()] } else { vec![] }, "remember={remember}");
            assert!(matches!(gw_rx.try_recv(), Ok(GatewayCommand::SetToken(t)) if t == new));
            assert!(api.sends(&new), "REST uses the new token");
            assert!(!format!("{:?}", GatewayCommand::SetToken(new.clone())).contains("nnnn"), "Debug stays redacted");
        }
        let api = ApiClient::new(old, props);
        let (gw, _rx) = tmpsc::unbounded_channel();
        let err = swap_token(&api, &gw, true, new, |_| Err("store locked".into()));
        assert_eq!(err, Err("store locked".into()), "a keyring failure is reported, the swap still happens");
    }

    #[tokio::test]
    async fn quest_commands_offline_answer() {
        use crate::quests::{QuestCommand as C, QuestEvent as E};
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx, egui::Context::default());
        let mut session = None;
        for c in [
            C::Fetch,
            C::Enroll { quest_id: Id(1), sealed: None },
            C::VideoProgress { quest_id: Id(1), timestamp: 10 },
            C::Claim { quest_id: Id(1), platform: 0, sealed: None },
            C::RewardCode { quest_id: Id(1) },
        ] {
            handle_quests(c, &mut session, &sink);
        }
        let evs: Vec<BackendEvent> = rx.try_iter().collect();
        assert!(matches!(&evs[0], BackendEvent::Quests(E::Loaded(Err(e))) if e == "Not connected"), "{evs:?}");
        assert!(matches!(&evs[1], BackendEvent::Quests(E::Failed { stop_video: false, .. })));
        assert!(matches!(&evs[2], BackendEvent::Quests(E::Failed { stop_video: true, .. })));
        assert!(matches!(&evs[3], BackendEvent::Quests(E::Failed { stop_video: false, .. })));
        assert!(matches!(&evs[4], BackendEvent::Quests(E::Code { code: Err(_), .. })));
        assert_eq!(evs.len(), 5, "the Orbs balance stays silent");
    }
}
