//! Chat requests, answers and the handler behind `Command::Chat`.

use super::*;
use crate::model::StickerPack;
pub use crate::api::apps::{CommandIndex, IndexApp, IndexScope, OptionValue, RunCommand, Slash, check_all, option_kind, values, Entry, CommandOption};

#[derive(Debug, Clone)]
pub struct ReplyTo {
    pub message_id: Id,
    pub guild_id: Option<Id>,
    /// Whether the replied-to author gets pinged.
    pub mention_author: bool,
}

/// Chat-essentials requests (FEATURES_NOTES Part 1). Each one is the direct result of a user
/// action (typing: a keystroke that changes non-empty composer text).
#[derive(Debug)]
pub enum ChatCommand {
    /// Cloud upload (§1.1) then the message: `UploadProgress`* then `SendResult` with this
    /// nonce, like `SendMessage` (keep a `PendingMessage` + `AppState::chat.uploads` entry).
    /// `content` may be empty. 1..=10 files; the UI pre-checks sizes (`AppState::upload_limit`).
    SendWithFiles { channel_id: Id, content: String, nonce: String, reply: Option<ReplyTo>, files: Vec<UploadFile> },
    /// The user removed a sending upload: stop it and delete what was uploaded. No answer.
    CancelUpload { nonce: String },
    /// "I'm typing" (§1.2). Send on every keystroke that changes non-empty text (not `/…`,
    /// not while editing, only with send permission); the backend sends at most one
    /// `POST /typing` per channel per 8 s and resets that on send. A slowmode answer comes back
    /// as `ChatEvent::SendCooldown`.
    Typing { channel_id: Id },
    /// Op 3 for this session (§1.3), keeping the current custom status. Not persisted: the
    /// settings write (`PATCH /users/@me/settings` / proto) belongs to the settings block.
    /// `afk`: an automatic idle (CustomIdle), like the official auto-idle.
    SetStatus { status: UserStatus, afk: bool },
    /// `GET /channels/{c}/messages/pins?before=<pinned_at>&limit=50` -> `PinsLoaded`.
    FetchPins { channel_id: Id, before: Option<String> },
    /// `PUT /channels/{c}/messages/pins/{m}` (PIN_MESSAGES in guilds). Failures: `ActionFailed`.
    PinMessage { channel_id: Id, message_id: Id },
    /// `DELETE /channels/{c}/messages/pins/{m}`. Failures: `ActionFailed`.
    UnpinMessage { channel_id: Id, message_id: Id },
    /// Message search (§1.5) on Enter / page change -> `SearchResults`.
    Search { scope: SearchScope, query: SearchQuery },
    /// `@` autocomplete beyond the local cache (§1.7): op 8 with `query` (never `""`), `limit`
    /// 1..=100. Send when `AppState::need_member_search` says so; the gateway debounces per
    /// guild (newest query wins) -> `MembersFound`.
    SearchMembers { guild_id: Id, query: String, limit: u8 },
    /// `GET /sticker-packs` -> `StickerPacks`. The picker sends it once, when the Stickers tab first
    /// opens (a retry after a failure is the user's click).
    StickerPacks,
    /// One sticker as a message: `POST /channels/{c}/messages {"sticker_ids":[id]}`; the
    /// MESSAGE_CREATE brings it. The UI has checked Nitro, Use External Stickers and slowmode.
    /// Failures: `ActionFailed`.
    SendSticker { channel_id: Id, sticker_id: Id, nonce: String, reply: Option<ReplyTo> },
    /// GIF picker (§1.8): `None` = trending, `Some(q)` = search (debounce ≥ 500 ms in the UI)
    /// -> `GifResults`.
    Gifs { query: Option<String> },
    /// "Mark unread" (§1.9): `POST …/messages/{message_id}/ack {"manual":true,"mention_count"}`.
    /// Get both values from `AppState::mark_unread`. Failures: `ActionFailed`.
    MarkUnread { channel_id: Id, message_id: Id, mention_count: u32 },
    /// Jump to a message (§1.10): `GET …/messages?around={m}&limit={limit}` -> `AroundLoaded`
    /// (the jump window asks 50; MessageLinkEmbeds 1, the message itself).
    FetchAround { channel_id: Id, message_id: Id, limit: u8 },
    /// Remove embeds (§1.9): `PATCH …/messages/{m} {"flags": flags | 4}`; `flags` = the
    /// message's current flags. Failures: `ActionFailed`.
    SuppressEmbeds { channel_id: Id, message_id: Id, flags: u64 },
    /// Who reacted (§1.9): `GET …/reactions/{emoji}?type=0|1&limit=100&after=` -> `ReactionUsers`.
    FetchReactionUsers { channel_id: Id, message_id: Id, emoji: Emoji, burst: bool, after: Option<Id> },
    /// Publish a post of an announcement channel: `POST …/messages/{m}/crosspost`. The
    /// MESSAGE_UPDATE sets the CROSSPOSTED flag. Failures: `ActionFailed`.
    Publish { channel_id: Id, message_id: Id },
    /// Manage Messages: remove one person's reaction (`burst` = a Super Reaction):
    /// `DELETE …/reactions/{emoji}/{type}/{user}`. Failures: `ActionFailed`.
    RemoveUserReaction { channel_id: Id, message_id: Id, emoji: Emoji, burst: bool, user_id: Option<Id> },
    /// Manage Messages: `DELETE …/reactions/{emoji}`, everyone's. Failures: `ActionFailed`.
    RemoveEmojiReactions { channel_id: Id, message_id: Id, emoji: Emoji },
    /// Manage Messages: `DELETE …/reactions`. Failures: `ActionFailed`.
    RemoveAllReactions { channel_id: Id, message_id: Id },
    /// Forward one message to one channel: `POST /channels/{dest}/messages` with a type 1
    /// `message_reference` to `message_id` in `channel_id`, no content -> `Forwarded`.
    Forward { channel_id: Id, guild_id: Option<Id>, message_id: Id, dest: Id, nonce: String },
    /// Vote: `PUT /channels/{c}/polls/{m}/answers/@me {"answer_ids"}` (`[]` removes my votes).
    /// The UI has already counted it; a failure answers `PollVoteFailed` with `restore`.
    PollVote { channel_id: Id, message_id: Id, answer_ids: Vec<u32>, restore: Vec<u32> },
    /// Who voted for an answer: `GET /channels/{c}/polls/{m}/answers/{a}?limit=100[&after=]`
    /// -> `PollVoters`.
    FetchPollVoters { channel_id: Id, message_id: Id, answer_id: u32, after: Option<Id> },
    /// Create a poll: `POST /channels/{c}/messages` with `poll` and no content -> `PollPosted`
    /// (MESSAGE_CREATE brings the poll).
    SendPoll { channel_id: Id, nonce: String, poll: PollDraft },
    /// The slash command index of a server, a DM or my own apps: `GET …/application-command-index`
    /// -> `CommandIndex`. Sent when the user types `/` and nothing is cached or loading for it.
    FetchCommandIndex { scope: IndexScope },
    /// The user pressed Enter on a picked slash command: `POST /interactions` (type 2), once, no
    /// retry -> `InteractionSent`; the app's answer follows as INTERACTION_* events and a message.
    RunCommand(RunCommand),
    /// The popout of a custom emoji from a server I am not in opened: `GET /emojis/{id}/source`
    /// -> `EmojiSource`. Sent once per emoji per session (`AppState::want_emoji_source`).
    EmojiSource { id: Id },
    /// The user clicked an app's button or chose in its menu: `POST /interactions` (type 3), once,
    /// no retry -> `InteractionSent` with the click's nonce.
    ComponentClick(ComponentClick),
    /// Submit an app's popup form: `POST /interactions` (type 5), once, no retry -> `InteractionSent`
    /// with this nonce. `files` (the form's upload fields) are uploaded first and named in the body.
    /// Also how a slash command with file options goes out (its body is type 2).
    ModalSubmit { nonce: String, channel_id: Id, body: serde_json::Value, files: Vec<UploadFile> },
    /// Follow an announcement channel: `POST /channels/{source}/followers` -> `Followed`.
    FollowChannel { source: Id, target: Id },
    /// Add app: `GET /oauth2/authorize` for the authorize screen; the answer goes into the slot the screen polls. Nothing is added.
    AuthorizePreview { link: crate::api::apps::AuthLink, slot: crate::api::apps::PreviewSlot },
    /// Add app: the user clicked Authorize: the one `POST /oauth2/authorize`; the answer goes into the slot.
    Authorize { link: crate::api::apps::AuthLink, grant: crate::api::apps::Grant, slot: crate::api::apps::GrantSlot },
}

/// One click on a component of an app's message.
#[derive(Debug, Clone)]
pub struct ComponentClick {
    pub guild_id: Option<Id>,
    pub channel_id: Id,
    pub message_id: Id,
    /// The message's flags, as the web client echoes them.
    pub message_flags: u64,
    pub application_id: Id,
    /// The gateway `session_id` of this login.
    pub session_id: String,
    pub nonce: String,
    pub custom_id: String,
    /// 2 button, 3 string select, 5 user, 6 role, 7 mentionable, 8 channel select.
    pub component_type: u8,
    /// A menu's chosen values (option values or ids); none for a button.
    pub values: Option<Vec<String>>,
}

/// A poll as the create dialog sends it: trimmed, empty answers dropped.
#[derive(Debug, Clone)]
pub struct PollDraft {
    pub question: String,
    pub answers: Vec<String>,
    /// How long it runs, in hours (always sent: the documented default differs).
    pub hours: u32,
    pub multi: bool,
}

/// One attachment of `ChatCommand::SendWithFiles`.
#[derive(Debug, Clone)]
pub struct UploadFile {
    pub source: UploadSource,
    /// Name as shown in chat, without the `SPOILER_` prefix (the backend adds it).
    pub filename: String,
    pub spoiler: bool,
    /// Alt text (≤ 1024 chars).
    pub description: Option<String>,
}

#[derive(Clone)]
pub enum UploadSource {
    /// A file on disk (picker, drag and drop); read by the backend when sending.
    Path(std::path::PathBuf),
    /// In-memory bytes, e.g. a pasted image encoded as PNG (`image.png`).
    Bytes(std::sync::Arc<[u8]>),
}

/// Never prints file contents.
impl std::fmt::Debug for UploadSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UploadSource::Path(p) => f.debug_tuple("Path").field(p).finish(),
            UploadSource::Bytes(b) => write!(f, "Bytes({} bytes)", b.len()),
        }
    }
}

/// Where a search runs. "This channel" in a guild = `Guild` + `SearchQuery::channel_ids`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    /// `GET /guilds/{g}/messages/search` (READ_MESSAGE_HISTORY).
    Guild(Id),
    /// `GET /channels/{c}/messages/search`: a DM or group DM.
    Dm(Id),
}

/// Search filters (§1.5); list fields become repeated query keys. The UI parses `from:`,
/// `mentions:`, `has:`, `in:`, `pinned:`, `author_type:`, `before:`/`during:`/`after:` (dates via
/// `Id::from_timestamp_ms`) in `ui/search/filters.rs`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchQuery {
    /// Free text (≤ 1024 chars).
    pub content: Option<String>,
    pub author_ids: Vec<Id>,
    pub mentions: Vec<Id>,
    /// `image|sound|video|file|sticker|embed|link|poll|snapshot`; `-x` negates.
    pub has: Vec<String>,
    /// Guild scope only (≤ 500).
    pub channel_ids: Vec<Id>,
    pub pinned: Option<bool>,
    /// `user|bot|webhook`; `-x` negates (wire as the web client sends it, unverified).
    pub author_type: Vec<String>,
    /// `after:` (exclusive lower bound).
    pub min_id: Option<Id>,
    /// `before:` (exclusive upper bound); also the cursor past offset 9975.
    pub max_id: Option<Id>,
    /// Page offset in hits: 0, 25, 50, … ≤ 9975.
    pub offset: u32,
    pub sort: SearchSort,
    /// Only honoured when the account may see NSFW content.
    pub include_nsfw: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchSort {
    /// `sort_by=timestamp&sort_order=desc`.
    #[default]
    Newest,
    /// `sort_by=timestamp&sort_order=asc`.
    Oldest,
    /// `sort_by=relevance`.
    Relevance,
}

#[derive(Debug, Clone)]
pub enum SearchOutcome {
    Page(SearchPage),
    /// HTTP 202 / code 110000 (index not ready) even after the one delayed retry the backend
    /// makes for the user's search. The UI shows "Indexing…" and may offer a manual retry.
    Indexing {
        #[allow(dead_code, reason = "the search panel offers a manual retry instead")]
        retry_after_secs: f32,
    },
    Failed(String),
}

/// Answers to `ChatCommand`s (inside `BackendEvent::Chat`). Errors are user-facing text.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // a few per user action
pub enum ChatEvent {
    /// Bytes of `SendWithFiles` uploaded so far (advances per finished file).
    UploadProgress { nonce: String, sent: u64, total: u64 },
    /// `POST /typing` answered with a slowmode cooldown: sending is blocked for `ms`.
    SendCooldown { channel_id: Id, ms: u64 },
    PinsLoaded { channel_id: Id, before: Option<String>, result: Result<PinsPage, String> },
    /// Echoes the request so stale answers can be told apart.
    SearchResults { scope: SearchScope, query: SearchQuery, result: SearchOutcome },
    /// Op 8 answer (GUILD_MEMBERS_CHUNK matched by nonce); members carry `user`.
    MembersFound { guild_id: Id, query: String, members: Vec<Member> },
    GifResults { query: Option<String>, result: Result<Vec<GifItem>, String> },
    /// Answer of `StickerPacks`.
    StickerPacks { result: Result<Vec<StickerPack>, String> },
    /// `?around=` page, as received (state sorts).
    AroundLoaded { channel_id: Id, message_id: Id, result: Result<Vec<Message>, String> },
    ReactionUsers { channel_id: Id, message_id: Id, emoji: Emoji, after: Option<Id>, result: Result<Vec<User>, String> },
    /// Answer of `Forward`; the forwarded message arrives as MESSAGE_CREATE.
    Forwarded { dest: Id, result: Result<(), String> },
    /// `PollVote` failed: put my votes back to `restore`.
    PollVoteFailed { channel_id: Id, message_id: Id, restore: Vec<u32>, error: String },
    PollVoters { channel_id: Id, message_id: Id, answer_id: u32, after: Option<Id>, result: Result<Vec<User>, String> },
    /// Answer of `SendPoll`.
    PollPosted { channel_id: Id, result: Result<(), String> },
    /// Answer of `FetchCommandIndex`.
    CommandIndex { scope: IndexScope, result: Result<std::sync::Arc<CommandIndex>, String> },
    /// Answer of `RunCommand` (204 or Discord's refusal), echoing its nonce.
    InteractionSent { nonce: String, result: Result<(), String> },
    /// Answer of `FollowChannel`.
    Followed { source: Id, target: Id, result: Result<(), String> },
    /// Answer of `EmojiSource`, raw.
    EmojiSource { id: Id, result: Result<serde_json::Value, String> },
}


/// At most one `POST /typing` per channel per `TYPING_RESEND`; a sent message resets it.
#[derive(Default)]
pub(super) struct TypingThrottle {
    pub(super) last: HashMap<Id, Instant>,
}

impl TypingThrottle {
    /// Records and returns true if a typing request may go out now.
    pub(super) fn should_send(&mut self, channel_id: Id, now: Instant) -> bool {
        // Only entries inside the window matter, which keeps the map tiny.
        self.last.retain(|_, t| now.duration_since(*t) < TYPING_RESEND);
        if self.last.contains_key(&channel_id) {
            return false;
        }
        self.last.insert(channel_id, now);
        true
    }

    pub(super) fn reset(&mut self, channel_id: Id) {
        self.last.remove(&channel_id);
    }
}

/// Backend-side chat state that outlives single requests.
#[derive(Default)]
pub(super) struct ChatBackend {
    pub(super) typing: TypingThrottle,
    /// Cancel switch per running upload (by nonce); closed ones are pruned on the next upload.
    uploads: HashMap<String, oneshot::Sender<()>>,
}

/// `Command::Chat`. REST calls go through `rest` (answers + 401 handling), gateway ops
/// through `GatewayCommand`. The bodies live in `api/chat.rs`, `api/upload.rs`, `gateway/`.
pub(super) fn handle_chat(cmd: ChatCommand, session: &mut Option<Session>, sink: &EventSink, props: &ClientProps, chat: &mut ChatBackend) {
    use ChatCommand as C;
    let chat_ev = BackendEvent::Chat;
    match cmd {
        C::SendWithFiles { channel_id, content, nonce, reply, files } => {
            chat.typing.reset(channel_id);
            let (cancel_tx, cancel) = oneshot::channel();
            chat.uploads.retain(|_, tx| !tx.is_closed());
            chat.uploads.insert(nonce.clone(), cancel_tx);
            let progress = {
                let (sink, nonce) = (sink.clone(), nonce.clone());
                move |sent, total| sink.send(chat_ev(ChatEvent::UploadProgress { nonce: nonce.clone(), sent, total }))
            };
            let n = nonce.clone();
            rest(
                session,
                sink,
                move |api| async move {
                    crate::api::upload::send_with_files(&api, channel_id, &content, &n, reply.as_ref(), files, progress, cancel).await
                },
                // Ok(None) = cancelled: the UI already dropped the pending message.
                move |r| match r {
                    Ok(None) => None,
                    Ok(Some(m)) => Some(BackendEvent::SendResult { channel_id, nonce, result: Ok(m) }),
                    Err(e) => Some(BackendEvent::SendResult { channel_id, nonce, result: Err(e) }),
                },
            );
        }
        C::CancelUpload { nonce } => {
            if let Some(tx) = chat.uploads.remove(&nonce) {
                let _ = tx.send(());
            }
        }
        C::Typing { channel_id } => {
            if session.is_some() && chat.typing.should_send(channel_id, Instant::now()) {
                // Typing failures stay silent.
                rest(session, sink, move |api| async move { api.typing(channel_id).await }, move |r| {
                    r.ok().flatten().map(|ms| chat_ev(ChatEvent::SendCooldown { channel_id, ms }))
                });
            }
        }
        C::SetStatus { status, afk } => match session {
            Some(s) => s.gateway.send(GatewayCommand::UpdatePresence { status, afk }),
            None => sink.send(BackendEvent::ActionFailed("Not connected".into())),
        },
        C::FetchPins { channel_id, before } => {
            let b = before.clone();
            rest(session, sink, move |api| async move { api.pins(channel_id, b.as_deref()).await }, move |result| {
                Some(chat_ev(ChatEvent::PinsLoaded { channel_id, before, result }))
            });
        }
        C::PinMessage { channel_id, message_id } => {
            rest(session, sink, move |api| async move { api.pin(channel_id, message_id).await }, failed("Could not pin the message"));
        }
        C::UnpinMessage { channel_id, message_id } => rest(
            session,
            sink,
            move |api| async move { api.unpin(channel_id, message_id).await },
            failed("Could not unpin the message"),
        ),
        C::Search { scope, query } => {
            let q = query.clone();
            rest(session, sink, move |api| async move { api.search(scope, &q).await }, move |r| {
                let result = r.unwrap_or_else(SearchOutcome::Failed);
                Some(chat_ev(ChatEvent::SearchResults { scope, query, result }))
            });
        }
        // Autocomplete: nothing to answer while logged out.
        C::SearchMembers { guild_id, query, limit } => {
            if let Some(s) = session {
                s.gateway.send(GatewayCommand::RequestMembers { guild_id, query, limit });
            }
        }
        C::StickerPacks => rest(session, sink, move |api| async move { api.sticker_packs().await }, move |result| {
            Some(chat_ev(ChatEvent::StickerPacks { result }))
        }),
        C::SendSticker { channel_id, sticker_id, nonce, reply } => {
            chat.typing.reset(channel_id);
            rest(
                session,
                sink,
                move |api| async move { api.send_sticker(channel_id, sticker_id, &nonce, reply.as_ref()).await },
                failed("Could not send the sticker"),
            );
        }
        C::Gifs { query } => {
            let (q, locale) = (query.clone(), props.system_locale.clone());
            rest(session, sink, move |api| async move { api.gifs(q.as_deref(), &locale).await }, move |result| {
                Some(chat_ev(ChatEvent::GifResults { query, result }))
            });
        }
        C::MarkUnread { channel_id, message_id, mention_count } => rest(
            session,
            sink,
            move |api| async move { api.mark_unread(channel_id, message_id, mention_count).await },
            failed("Could not mark the message unread"),
        ),
        C::FetchAround { channel_id, message_id, limit } => {
            rest(session, sink, move |api| async move { api.messages_around(channel_id, message_id, limit).await }, move |result| {
                Some(chat_ev(ChatEvent::AroundLoaded { channel_id, message_id, result }))
            });
        }
        C::SuppressEmbeds { channel_id, message_id, flags } => rest(
            session,
            sink,
            move |api| async move { api.suppress_embeds(channel_id, message_id, flags).await },
            failed("Could not remove the embeds"),
        ),
        C::FetchReactionUsers { channel_id, message_id, emoji, burst, after } => {
            let e = emoji.clone();
            rest(
                session,
                sink,
                move |api| async move { api.reaction_users(channel_id, message_id, &e, burst, after).await },
                move |result| Some(chat_ev(ChatEvent::ReactionUsers { channel_id, message_id, emoji, after, result })),
            );
        }
        C::Publish { channel_id, message_id } => rest(
            session,
            sink,
            move |api| async move { api.crosspost(channel_id, message_id).await },
            failed("Could not publish the message"),
        ),
        C::RemoveUserReaction { channel_id, message_id, emoji, burst, user_id } => rest(
            session,
            sink,
            move |api| async move { api.remove_user_reaction(channel_id, message_id, &emoji, burst, user_id).await },
            failed("Could not remove the reaction"),
        ),
        C::RemoveEmojiReactions { channel_id, message_id, emoji } => rest(
            session,
            sink,
            move |api| async move { api.remove_emoji_reactions(channel_id, message_id, &emoji).await },
            failed("Could not remove the reactions"),
        ),
        C::RemoveAllReactions { channel_id, message_id } => rest(
            session,
            sink,
            move |api| async move { api.remove_all_reactions(channel_id, message_id).await },
            failed("Could not remove the reactions"),
        ),
        C::Forward { channel_id, guild_id, message_id, dest, nonce } => rest(
            session,
            sink,
            move |api| async move { api.forward(channel_id, guild_id, message_id, dest, &nonce).await },
            move |result| Some(chat_ev(ChatEvent::Forwarded { dest, result })),
        ),
        C::PollVote { channel_id, message_id, answer_ids, restore } => rest(
            session,
            sink,
            move |api| async move { api.poll_vote(channel_id, message_id, &answer_ids).await },
            move |r| r.err().map(|error| chat_ev(ChatEvent::PollVoteFailed { channel_id, message_id, restore, error })),
        ),
        C::FetchPollVoters { channel_id, message_id, answer_id, after } => rest(
            session,
            sink,
            move |api| async move { api.poll_voters(channel_id, message_id, answer_id, after).await },
            move |result| Some(chat_ev(ChatEvent::PollVoters { channel_id, message_id, answer_id, after, result })),
        ),
        C::SendPoll { channel_id, nonce, poll } => {
            chat.typing.reset(channel_id);
            rest(
                session,
                sink,
                move |api| async move { api.send_poll(channel_id, &nonce, &poll).await },
                move |result| Some(chat_ev(ChatEvent::PollPosted { channel_id, result })),
            );
        }
        C::FetchCommandIndex { scope } => rest(session, sink, move |api| async move { api.command_index(scope).await }, move |result| {
            Some(chat_ev(ChatEvent::CommandIndex { scope, result: result.map(std::sync::Arc::new) }))
        }),
        C::EmojiSource { id } => rest(session, sink, move |api| async move { api.emoji_source(id).await }, move |result| Some(chat_ev(ChatEvent::EmojiSource { id, result }))),
        C::ComponentClick(click) => {
            let nonce = click.nonce.clone();
            rest(session, sink, move |api| async move { api.component_interaction(&click).await }, move |result| Some(chat_ev(ChatEvent::InteractionSent { nonce, result })));
        }
        C::ModalSubmit { nonce, channel_id, body, files } => {
            rest(session, sink, move |api| async move { crate::api::upload::submit_modal(&api, channel_id, body, files).await }, move |result| Some(chat_ev(ChatEvent::InteractionSent { nonce, result })));
        }
        C::FollowChannel { source, target } => rest(session, sink, move |api| async move { api.follow_channel(source, target).await }, move |result| Some(chat_ev(ChatEvent::Followed { source, target, result }))),
        C::AuthorizePreview { link, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.authorize_preview(&link).await }, move |r| {
                *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(r);
                wake.wake();
                None
            });
        }
        C::Authorize { link, grant, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.authorize_grant(&link, &grant).await }, move |r| {
                *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(r);
                wake.wake();
                None
            });
        }
        C::RunCommand(run) => {
            let nonce = run.nonce.clone();
            rest(session, sink, move |api| async move { api.interaction(&run).await }, move |result| Some(chat_ev(ChatEvent::InteractionSent { nonce, result })));
        }
    }
}
