//! Social requests, answers and the handler behind `Command::Social`.

use super::*;

/// Social requests (FEATURES_NOTES Part 2). Each is the direct result of one user action; none
/// is retried on 4xx, captcha answers become a "do it in the official app" error. Actions
/// whose success shows up through the gateway (RELATIONSHIP_*, THREAD_*, CHANNEL_RECIPIENT_*,
/// CHANNEL_DELETE, USER_NOTE_UPDATE, RECENT_MENTION_DELETE) only report failures, as
/// `ActionFailed`.
/// How a request the UI waits on ended: None while it runs, then the link or the error text.
pub type LinkReply = Arc<std::sync::Mutex<Option<Result<String, String>>>>;

/// A thread's member list on its way to the UI: None while it loads.
pub type ThreadPeopleReply = Arc<std::sync::Mutex<Option<Result<Vec<ThreadPerson>, String>>>>;

/// One person of a thread's member list; `user` comes with `with_member`, else it is looked up in
/// the cached users.
#[derive(Debug, Clone, Default)]
pub struct ThreadPerson {
    pub user_id: Id,
    pub user: Option<User>,
}

/// Most message requests one batch ignore takes (`batch-reject`).
pub const MAX_REJECT_BATCH: usize = 50;

#[derive(Debug)]
#[allow(dead_code, reason = "sent by the social UI, which is not built yet")]
pub enum SocialCommand {
    // ----- threads and forums (§2.1, §2.2)
    /// A thread list for the thread browser / forum view -> `ThreadsLoaded` echoing `list`.
    /// Covers "FetchActiveThreads" (`ThreadList::Active`; guild-wide active threads come from
    /// THREAD_LIST_SYNC instead, the per-guild REST list is not usable by users),
    /// "FetchArchivedThreads" (`Archived`) and "FetchForumPosts" (`Forum`).
    FetchThreads { channel_id: Id, list: ThreadList },
    /// `PUT /channels/{t}/thread-members/@me` (unarchived threads only). THREAD_MEMBERS_UPDATE
    /// / THREAD_MEMBER_UPDATE carry the result.
    JoinThread { thread_id: Id },
    /// `DELETE /channels/{t}/thread-members/@me`.
    LeaveThread { thread_id: Id },
    /// From a message: `POST /channels/{c}/messages/{m}/threads` (thread id = message id);
    /// else `POST /channels/{c}/threads` with `type` 11 (public), 12 (`private`, text channels
    /// only) or 10 (`parent_kind` = the parent's `Channel::kind` is an announcement channel);
    /// always sent, the server defaults to private. `name` 1-100 chars;
    /// `auto_archive_minutes` 60/1440/4320/10080 (preselect the parent's
    /// `default_auto_archive_duration`). -> `ChannelOpened` (the new thread is opened).
    CreateThread { channel_id: Id, name: String, from_message: Option<Id>, private: bool, parent_kind: u8, auto_archive_minutes: u32 },
    /// `PATCH /channels/{t} {"archived"}` (unarchive: any member unless locked; archive:
    /// creator or MANAGE_THREADS). THREAD_UPDATE carries the result.
    SetThreadArchived { thread_id: Id, archived: bool },
    /// `PATCH /channels/{t}/thread-members/@me/settings`: my notification level and mute of a
    /// joined thread. THREAD_MEMBER_UPDATE carries the result.
    SetThreadSettings { thread_id: Id, patch: ThreadSettings },
    /// `GET /channels/{t}/thread-members?with_member=true`: who is in the thread, written into
    /// `reply` for the member list (which wakes on it). Unverified for user tokens.
    FetchThreadMembers { thread_id: Id, reply: ThreadPeopleReply },
    /// `DELETE /channels/{t}/thread-members/{u}` (MANAGE_THREADS or the creator). Failures only;
    /// the list drops the row at once.
    RemoveThreadMember { thread_id: Id, user_id: Id },
    /// A Super Reaction (type 1): `add` puts mine on, else takes it back. Nitro only; the UI
    /// checks `api::super_reactions_allowed`. MESSAGE_REACTION_ADD / _REMOVE (`burst`) carry the result.
    SetSuperReaction { channel_id: Id, message_id: Id, emoji: Emoji, add: bool },
    /// New forum/media post: cloud uploads against the forum (the `SendWithFiles` pipeline),
    /// then `POST /channels/{forum}/threads` with the first message. Needs SEND_MESSAGES on the
    /// forum; REQUIRE_TAG forums need ≥ 1 tag. -> `ChannelOpened` (the post is opened).
    CreateForumPost { channel_id: Id, post: ForumPost },
    // ----- relationships (§2.3). Only on an explicit click; never in bulk.
    /// Add Friend tab: `POST /users/@me/relationships {"username","discriminator":null}`
    /// (`name#1234` sends the legacy discriminator; a `note` of up to 120 characters rides along)
    /// -> `FriendResult { Username }`.
    SendFriendRequest { username: String, note: Option<String> },
    /// Accept an incoming request or add by id (profile / menu): `PUT
    /// /users/@me/relationships/{id} {}`; `confirm_stranger` re-sends after the user confirmed
    /// a stranger request (80013) -> `FriendResult { User }`.
    AcceptFriend { user_id: Id, confirm_stranger: bool, location: ContextLocation },
    /// Decline / cancel / unfriend / unblock: `DELETE /users/@me/relationships/{id}`.
    RemoveRelationship { user_id: Id, location: ContextLocation },
    /// `PUT /users/@me/relationships/{id} {"type":2}` (also ends a friendship).
    BlockUser { user_id: Id, location: ContextLocation },
    /// Ignore / unignore: `PUT` / `DELETE /users/@me/relationships/{id}/ignore`. RELATIONSHIP_UPDATE
    /// carries `user_ignored` back.
    SetIgnored { user_id: Id, ignored: bool, location: ContextLocation },
    // ----- DMs (§2.4). Open a cached DM first (`AppState::dm_with`).
    /// `POST /users/@me/channels {"recipients":[id]}` -> `ChannelOpened`.
    OpenDm { user_id: Id },
    /// `POST /users/@me/channels {"recipients":[…]}` (≤ 9 others, friends) -> `ChannelOpened`.
    CreateGroupDm { recipients: Vec<Id> },
    /// `PUT /channels/{c}/recipients/{u}`. On a group: CHANNEL_RECIPIENT_ADD. On a 1:1 DM this
    /// creates a new group -> `ChannelOpened`.
    AddRecipient { channel_id: Id, user_id: Id },
    /// The Wave button of a new friend's DM: one `POST /channels/{c}/messages` with the Wave
    /// sticker. MESSAGE_CREATE carries it back; only a failure is reported.
    SendWave { channel_id: Id },
    /// User menu > Invite to server, one click: a seven-day invite to `channel_id`, then one
    /// message with its link in the DM with `user_id` (`dm` when it is cached, else it is opened
    /// first). The message comes back through MESSAGE_CREATE; only a failure is reported.
    InviteUser { user_id: Id, channel_id: Id, dm: Option<Id> },
    /// `DELETE /channels/{c}/recipients/{u}` (group owner).
    RemoveRecipient { channel_id: Id, user_id: Id },
    /// `PATCH /channels/{c} {"icon"}`: the picked image (None removes the icon).
    SetGroupIcon { channel_id: Id, path: Option<std::path::PathBuf> },
    /// `PATCH /channels/{c} {"owner"}` (group owner only; wire format unconfirmed).
    TransferGroup { channel_id: Id, user_id: Id },
    /// `PATCH /channels/{c} {"name"}`; empty = no name.
    RenameGroup { channel_id: Id, name: String },
    /// Close a 1:1 DM (hidden, history kept) or leave a group: `DELETE /channels/{c}`
    /// (`?silent=true` for a group skips the "left" message). CHANNEL_DELETE follows.
    CloseDm { channel_id: Id, silent: bool },
    // ----- inbox (§2.5)
    /// `GET /users/@me/mentions?limit&roles&everyone[&guild_id][&before]` (last 7 days, newest
    /// first) -> `MentionsLoaded`.
    FetchMentions { filter: MentionFilter, before: Option<Id>, limit: u8 },
    /// Inbox For you: `GET /users/@me/notification-center/items` -> `NoticesLoaded` (path unconfirmed).
    FetchNotices,
    /// Inbox ×: `DELETE /users/@me/mentions/{m}` -> RECENT_MENTION_DELETE.
    DeleteMention { message_id: Id },
    /// "Mark all read": `POST /read-states/ack-bulk` with `(channel, message)` pairs from
    /// `AppState::mark_all_read` (chunked by 100 in the API). Only when `send_read_acks` is on.
    MarkAllRead { acks: Vec<(Id, Id)> },
    // ----- profiles (§2.6)
    /// `GET /users/{u}/profile?with_mutual_guilds=true&with_mutual_friends=true[&guild_id]&type=popout`
    /// plus my note (`GET /users/@me/notes/{u}`, 404 = none) -> `ProfileLoaded`. Only on click,
    /// gated by `AppState::request_profile`.
    FetchProfile { user_id: Id, guild_id: Option<Id> },
    /// `PUT /users/@me/notes/{u} {"note"}` (≤ 256 chars, `""` clears) -> USER_NOTE_UPDATE.
    SetNote { user_id: Id, note: String },
    /// `PATCH /users/@me/relationships/{id} {"nickname": name | null}`: my friend nickname for them (Edit name).
    /// RELATIONSHIP_UPDATE carries the change back. One request per Save, only when it changed.
    SetFriendNickname { user_id: Id, nickname: Option<String> },
    /// Cosmetics editor (COSMETICS_NOTES §12): `GET /collectibles-categories/v2` (saved for
    /// 24 h) -> `CollectiblesLoaded`. Only when the editor opens without a fresh saved copy.
    FetchCollectibles,
    /// `GET /users/@me/collectibles-purchases` -> `OwnedCollectiblesLoaded`. When the editor opens.
    FetchOwnedCollectibles,
    // ----- profile cosmetics display (COSMETICS_NOTES §5, §6, §10, §11; api/cosmetics.rs)
    /// `GET /collectibles-products/{sku}` (profile effect / frame config) -> `ProductLoaded`.
    /// Once per SKU per session, when a shown profile needs it (`AppState::request_product`).
    FetchProduct { sku_id: Id },
    /// `GET /games?game_ids=…` (≤ 25) for an open profile's widgets -> `GamesLoaded`
    /// (`AppState::request_games`).
    FetchGames { ids: Vec<Id> },
    /// Profile widgets editor: `PUT /users/@me/widgets` with the whole list -> `WidgetsSaved`.
    /// One request per click on Save.
    SaveWidgets { widgets: Vec<crate::model::WidgetData> },
    /// `GET /users/@me/widgets/suggested-games` -> `SuggestedGamesLoaded` (the game picker opened).
    FetchSuggestedGames,
    // ----- message requests (§2.4; api/social/people.rs). Only on a click on the requests page.
    /// `GET /users/@me/message-requests/supplemental-data?channel_ids=…` (1-25) ->
    /// `RequestPreviewsLoaded`.
    FetchRequestPreviews { channel_ids: Vec<Id> },
    /// `PUT /channels/{c}/recipients/@me {"consent_status":2}` -> `MessageRequestsDone { accepted: true }`.
    AcceptMessageRequest { channel_id: Id },
    /// Ignore: one id `DELETE /channels/{c}/recipients/@me`, 2..=50 `PUT
    /// /channels/recipients/@me/batch-reject` (confirm batches first) ->
    /// `MessageRequestsDone { accepted: false }`.
    RejectMessageRequests { channel_ids: Vec<Id> },
    /// `GET /users/@me/connections` -> `ConnectionsLoaded` (Settings → Connections opened).
    FetchConnections,
    /// `PATCH /users/@me/connections/{type}/{id}` with the set toggles, then the list again ->
    /// `ConnectionsLoaded`.
    UpdateConnection { kind: String, id: String, change: ConnectionChange },
    /// Connections > Refresh: `POST /users/@me/connections/{type}/{id}/refresh`, then the list again.
    RefreshConnection { kind: String, id: String },
    /// `DELETE /users/@me/connections/{type}/{id}` (confirm first), then the list again.
    RemoveConnection { kind: String, id: String },
    /// Connections > Add: `GET /connections/{type}/authorize` -> the service's authorize page,
    /// written into `reply` for the UI to open in the browser (discord.com finishes the link there).
    AuthorizeConnection { kind: String, reply: LinkReply },
}

/// The switches of one connection that were just flipped (`None` = untouched).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConnectionChange {
    /// Display on profile.
    pub visibility: Option<bool>,
    /// Display as status.
    pub show_activity: Option<bool>,
    /// Display details on profile (the verified mark stays when off).
    pub metadata_visibility: Option<bool>,
}

/// Which thread list `SocialCommand::FetchThreads` loads; echoed in `ThreadsLoaded`.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadList {
    /// Active threads of a text/news channel (thread search `archived=false`, latest activity
    /// first); next page `offset += 25`.
    Active { offset: u32 },
    /// Archived threads, newest first. `before`: public/private = the last thread's
    /// `archive_timestamp`, joined = the last thread's id (`ThreadsView::next_page`).
    Archived { kind: ArchivedThreads, before: Option<String> },
    /// Forum / media posts (thread search).
    Forum(ThreadQuery),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchivedThreads {
    /// `GET /channels/{c}/threads/archived/public` (READ_MESSAGE_HISTORY).
    Public,
    /// `GET /channels/{c}/threads/archived/private` (+ MANAGE_THREADS).
    Private,
    /// `GET /channels/{c}/users/@me/threads/archived/private`: private threads I joined.
    Joined,
}

/// What one click in a thread's notification menu changes (None = leave as is).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadSettings {
    /// 2 all messages, 4 only mentions, 8 nothing (`ThreadMember::flags`).
    pub flags: Option<u32>,
    pub muted: Option<bool>,
    /// With `muted`: how long (None = until I unmute).
    pub mute_secs: Option<u32>,
}

/// `GET /channels/{forum}/threads/search` parameters (§2.2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThreadQuery {
    /// Title search (≤ 100 chars).
    pub name: Option<String>,
    /// Tag filter (repeated `tag=`, ≤ 20).
    pub tags: Vec<Id>,
    /// `tag_setting=match_all` instead of `match_some`.
    pub match_all_tags: bool,
    /// None = active and archived.
    pub archived: Option<bool>,
    pub sort: ThreadSort,
    /// 0, 25, 50, … ≤ 9975.
    pub offset: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(dead_code, reason = "chosen in the forum UI, which is not built yet")]
pub enum ThreadSort {
    /// "Recent activity": `sort_by=last_message_time`.
    #[default]
    LastActivity,
    /// "Date posted": `sort_by=creation_time`.
    Created,
    /// With a `name` search: `sort_by=relevance`.
    Relevance,
}

/// A new forum/media post.
#[derive(Debug, Clone, Default)]
pub struct ForumPost {
    /// Title, 1-100 chars.
    pub name: String,
    /// First message (text, files or both).
    pub content: String,
    /// ≤ 5 ids from the forum's `available_tags` (moderated ones need MANAGE_THREADS).
    pub applied_tags: Vec<Id>,
    /// ≤ `api::upload::MAX_FILES`, pre-checked against `AppState::upload_limit(forum)`.
    pub files: Vec<UploadFile>,
    /// 60/1440/4320/10080; the dialog preselects the forum's
    /// `default_auto_archive_duration.unwrap_or(4320)` (the server does not copy it).
    pub auto_archive_minutes: u32,
}

/// Inbox mention filters; echoed in `MentionsLoaded`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MentionFilter {
    /// "This server only".
    pub guild_id: Option<Id>,
    /// Include @role mentions.
    pub roles: bool,
    /// Include @everyone / @here.
    pub everyone: bool,
}

impl Default for MentionFilter {
    fn default() -> Self {
        Self { guild_id: None, roles: true, everyone: true }
    }
}

/// UI location sent as `X-Context-Properties` with relationship calls (FEATURES_NOTES §0.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "chosen by the social UI, which is not built yet")]
pub enum ContextLocation {
    /// Friends list (Pending / All / Blocked rows).
    Friends,
    /// A user profile popout or modal.
    UserProfile,
    /// A right-click menu.
    ContextMenu,
    /// Inside a DM (header / message request bar).
    DmChannel,
}

/// Whose friend request `FriendResult` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendTarget {
    /// `SendFriendRequest` (as typed).
    Username(String),
    /// `AcceptFriend`.
    User(Id),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendReply {
    Done,
    /// 80013: a request from someone without shared context; ask the user, then send
    /// `AcceptFriend { confirm_stranger: true }`.
    ConfirmStranger,
}

/// Answers to `SocialCommand`s (inside `BackendEvent::Social`). Errors are user-facing text.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // a few per user action
pub enum SocialEvent {
    ThreadsLoaded { channel_id: Id, list: ThreadList, result: Result<ThreadPage, String> },
    /// A DM / group / thread / forum post the user asked to create or open; Err is the full
    /// toast text. The state adds the channel and opens it.
    ChannelOpened(Result<Channel, String>),
    FriendResult { target: FriendTarget, result: Result<FriendReply, String> },
    MentionsLoaded { filter: MentionFilter, before: Option<Id>, limit: u8, result: Result<Vec<Message>, String> },
    NoticesLoaded(Result<Vec<crate::model::Notice>, String>),
    ProfileLoaded { user_id: Id, guild_id: Option<Id>, result: Result<Box<UserProfile>, String> },
    CollectiblesLoaded(Result<Vec<crate::api::collectibles::CatalogItem>, String>),
    OwnedCollectiblesLoaded(Result<Vec<crate::api::collectibles::CatalogItem>, String>),
    ProductLoaded { sku_id: Id, result: Result<crate::model::CollectibleProduct, String> },
    GamesLoaded { ids: Vec<Id>, result: Result<Vec<crate::model::Game>, String> },
    /// The answer to `SaveWidgets` (Err is the full line the editor shows).
    WidgetsSaved(Result<(), String>),
    SuggestedGamesLoaded(Result<Vec<Id>, String>),
    /// My connections (also after an update / removal).
    ConnectionsLoaded(Result<Vec<crate::model::ConnectedAccount>, String>),
    /// The trigger messages of the asked requests (those that have one).
    RequestPreviewsLoaded { channel_ids: Vec<Id>, result: Result<Vec<Message>, String> },
    /// Accept / ignore answered; Err is the bare error (the state adds the toast prefix).
    MessageRequestsDone { channel_ids: Vec<Id>, accepted: bool, result: Result<(), String> },
}


/// Answer of a create/open call: the channel to open, or the full error text.
fn opened(what: &'static str) -> impl FnOnce(Result<Channel, String>) -> Option<BackendEvent> {
    move |r| Some(BackendEvent::Social(SocialEvent::ChannelOpened(r.map_err(|e| format!("{what}: {e}")))))
}

/// Friend requests being accepted: a second `AcceptFriend` for the same person while the first is out is dropped, so
/// one click is one PUT (a click that slides under the pointer cannot send two). An entry the answer never
/// clears (the session ended) expires.
struct InFlight(std::sync::Mutex<Vec<(Id, Instant)>>);

const IN_FLIGHT_FOR: std::time::Duration = std::time::Duration::from_secs(60);

impl InFlight {
    /// False when one is out for `user` already.
    fn begin(&self, user: Id, now: Instant) -> bool {
        let mut out = lock(&self.0);
        out.retain(|(_, t)| now.duration_since(*t) < IN_FLIGHT_FOR);
        if out.iter().any(|(u, _)| *u == user) {
            return false;
        }
        out.push((user, now));
        true
    }

    fn end(&self, user: Id) {
        lock(&self.0).retain(|(u, _)| *u != user);
    }
}

static ACCEPTING: InFlight = InFlight(std::sync::Mutex::new(Vec::new()));

/// A session starts: an Accept of the session before (its task ended with it) is no one's in flight any more.
pub(super) fn new_session() {
    lock(&ACCEPTING.0).clear();
}

/// `Command::Social`: every request goes through `rest` (answers + 401 handling); the calls
/// live in `api/social.rs`.
pub(super) fn handle_social(cmd: SocialCommand, session: &mut Option<Session>, sink: &EventSink) {
    use SocialCommand as C;
    let ev = BackendEvent::Social;
    match cmd {
        C::FetchThreads { channel_id, list } => {
            let l = list.clone();
            rest(session, sink, move |api| async move { api.threads(channel_id, &l).await }, move |result| {
                Some(ev(SocialEvent::ThreadsLoaded { channel_id, list, result }))
            });
        }
        C::JoinThread { thread_id } => {
            rest(session, sink, move |api| async move { api.join_thread(thread_id).await }, failed("Could not join the thread"));
        }
        C::LeaveThread { thread_id } => {
            rest(session, sink, move |api| async move { api.leave_thread(thread_id).await }, failed("Could not leave the thread"));
        }
        C::CreateThread { channel_id, name, from_message, private, parent_kind, auto_archive_minutes } => rest(
            session,
            sink,
            move |api| async move { api.create_thread(channel_id, &name, from_message, private, parent_kind, auto_archive_minutes).await },
            opened("Could not create the thread"),
        ),
        C::SetThreadArchived { thread_id, archived } => rest(
            session,
            sink,
            move |api| async move { api.set_thread_archived(thread_id, archived).await },
            failed(if archived { "Could not archive the thread" } else { "Could not unarchive the thread" }),
        ),
        C::SetThreadSettings { thread_id, patch } => rest(
            session,
            sink,
            move |api| async move { api.set_thread_settings(thread_id, &patch).await },
            failed("Could not change the thread's notifications"),
        ),
        C::FetchThreadMembers { thread_id, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.thread_members(thread_id).await }, move |r| {
                *reply.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(r);
                wake.wake();
                None
            });
        }
        C::RemoveThreadMember { thread_id, user_id } => rest(
            session,
            sink,
            move |api| async move { api.remove_thread_member(thread_id, user_id).await },
            failed("Could not remove the person from the thread"),
        ),
        C::SetSuperReaction { channel_id, message_id, emoji, add } => rest(
            session,
            sink,
            move |api| async move {
                if add { api.add_super_reaction(channel_id, message_id, &emoji).await } else { api.remove_super_reaction(channel_id, message_id, &emoji).await }
            },
            failed(if add { "Could not add the Super Reaction" } else { "Could not remove the Super Reaction" }),
        ),
        C::CreateForumPost { channel_id, post } => rest(
            session,
            sink,
            move |api| async move { crate::api::threads::create_forum_post(&api, channel_id, post).await },
            opened("Could not create the post"),
        ),
        C::SendFriendRequest { username, note } => {
            let u = username.clone();
            rest(session, sink, move |api| async move { api.send_friend_request(&u, note.as_deref()).await }, move |result| {
                Some(ev(SocialEvent::FriendResult { target: FriendTarget::Username(username), result }))
            });
        }
        C::AcceptFriend { user_id, confirm_stranger, location } => {
            if session.is_some() && !ACCEPTING.begin(user_id, Instant::now()) {
                return;
            }
            rest(
                session,
                sink,
                move |api| async move {
                    let result = api.accept_friend(user_id, confirm_stranger, location).await;
                    ACCEPTING.end(user_id);
                    result
                },
                move |result| Some(ev(SocialEvent::FriendResult { target: FriendTarget::User(user_id), result })),
            );
        }
        C::RemoveRelationship { user_id, location } => rest(
            session,
            sink,
            move |api| async move { api.remove_relationship(user_id, location).await },
            failed("Could not update the relationship"),
        ),
        C::BlockUser { user_id, location } => {
            rest(session, sink, move |api| async move { api.block_user(user_id, location).await }, failed("Could not block the user"));
        }
        C::SetIgnored { user_id, ignored, location } => rest(
            session,
            sink,
            move |api| async move { api.set_ignored(user_id, ignored, location).await },
            failed(if ignored { "Could not ignore the user" } else { "Could not unignore the user" }),
        ),
        C::OpenDm { user_id } => {
            rest(session, sink, move |api| async move { api.open_dm(user_id).await }, opened("Could not open the conversation"));
        }
        C::CreateGroupDm { recipients } => {
            rest(session, sink, move |api| async move { api.create_group_dm(&recipients).await }, opened("Could not create the group"));
        }
        C::AddRecipient { channel_id, user_id } => {
            rest(session, sink, move |api| async move { api.add_recipient(channel_id, user_id).await }, move |r| match r {
                // A 1:1 DM became a new group.
                Ok(Some(ch)) => Some(ev(SocialEvent::ChannelOpened(Ok(ch)))),
                Ok(None) => None,
                Err(e) => Some(BackendEvent::ActionFailed(format!("Could not add the member: {e}"))),
            });
        }
        C::SendWave { channel_id } => rest(session, sink, move |api| async move { api.send_wave(channel_id).await }, failed("Could not send the wave")),
        C::InviteUser { user_id, channel_id, dm } => rest(
            session,
            sink,
            move |api| async move { api.invite_user(user_id, channel_id, dm).await },
            failed("Could not send the invite"),
        ),
        C::RemoveRecipient { channel_id, user_id } => rest(
            session,
            sink,
            move |api| async move { api.remove_recipient(channel_id, user_id).await },
            failed("Could not remove the member"),
        ),
        C::SetGroupIcon { channel_id, path } => {
            rest(session, sink, move |api| async move { api.set_group_icon(channel_id, path).await }, failed("Could not change the group icon"));
        }
        C::TransferGroup { channel_id, user_id } => {
            rest(session, sink, move |api| async move { api.set_group_owner(channel_id, user_id).await }, failed("Could not hand over the group"));
        }
        C::RenameGroup { channel_id, name } => {
            rest(session, sink, move |api| async move { api.rename_group(channel_id, &name).await }, failed("Could not rename the group"));
        }
        C::CloseDm { channel_id, silent } => rest(
            session,
            sink,
            move |api| async move { api.close_dm(channel_id, silent).await },
            failed("Could not close the conversation"),
        ),
        C::FetchMentions { filter, before, limit } => {
            rest(session, sink, move |api| async move { api.mentions(filter, before, limit).await }, move |result| {
                Some(ev(SocialEvent::MentionsLoaded { filter, before, limit, result }))
            });
        }
        C::FetchNotices => rest(session, sink, |api| async move { api.notification_items().await }, move |result| Some(ev(SocialEvent::NoticesLoaded(result)))),
        C::DeleteMention { message_id } => {
            rest(session, sink, move |api| async move { api.delete_mention(message_id).await }, failed("Could not remove the mention"));
        }
        C::MarkAllRead { acks } => {
            rest(session, sink, move |api| async move { api.ack_bulk(&acks).await }, failed("Could not mark everything read"));
        }
        C::FetchProfile { user_id, guild_id } => rest(
            session,
            sink,
            move |api| async move {
                let mut p = api.profile(user_id, guild_id).await?;
                // The note is extra: its failure must not hide the profile.
                p.note = api.note(user_id).await.ok().flatten();
                Ok(Box::new(p))
            },
            move |result| Some(ev(SocialEvent::ProfileLoaded { user_id, guild_id, result })),
        ),
        C::SetFriendNickname { user_id, nickname } => rest(
            session,
            sink,
            move |api| async move { api.set_friend_nickname(user_id, nickname.as_deref()).await },
            failed("Could not save the friend nickname"),
        ),
        C::SetNote { user_id, note } => {
            rest(session, sink, move |api| async move { api.set_note(user_id, &note).await }, failed("Could not save the note"));
        }
        C::FetchCollectibles => rest(
            session,
            sink,
            |api| async move { api.collectibles_catalog().await },
            move |result| Some(ev(SocialEvent::CollectiblesLoaded(result))),
        ),
        C::FetchOwnedCollectibles => rest(
            session,
            sink,
            |api| async move { api.owned_collectibles().await },
            move |result| Some(ev(SocialEvent::OwnedCollectiblesLoaded(result))),
        ),
        C::FetchProduct { sku_id } => rest(
            session,
            sink,
            move |api| async move { api.collectible_product(sku_id).await },
            move |result| Some(BackendEvent::Social(SocialEvent::ProductLoaded { sku_id, result })),
        ),
        C::FetchGames { ids } => {
            let asked = ids.clone();
            rest(session, sink, move |api| async move { api.games(&asked).await }, move |result| Some(BackendEvent::Social(SocialEvent::GamesLoaded { ids, result })));
        }
        C::SaveWidgets { widgets } => rest(
            session,
            sink,
            move |api| async move { api.set_widgets(&widgets).await },
            move |r| Some(ev(SocialEvent::WidgetsSaved(r.map_err(|e| format!("Could not save your game widgets: {e}"))))),
        ),
        C::FetchSuggestedGames => rest(
            session,
            sink,
            |api| async move { api.suggested_games().await },
            move |r| Some(ev(SocialEvent::SuggestedGamesLoaded(r.map_err(|e| format!("Could not load suggested games: {e}"))))),
        ),
        C::FetchRequestPreviews { channel_ids } => {
            let asked = channel_ids.clone();
            rest(session, sink, move |api| async move { api.message_request_previews(&asked).await }, move |result| {
                Some(ev(SocialEvent::RequestPreviewsLoaded { channel_ids, result }))
            });
        }
        C::AcceptMessageRequest { channel_id } => rest(
            session,
            sink,
            move |api| async move { api.accept_message_request(channel_id).await },
            move |result| Some(ev(SocialEvent::MessageRequestsDone { channel_ids: vec![channel_id], accepted: true, result })),
        ),
        C::RejectMessageRequests { channel_ids } => {
            let asked = channel_ids.clone();
            rest(session, sink, move |api| async move { api.reject_message_requests(&asked).await }, move |result| {
                Some(ev(SocialEvent::MessageRequestsDone { channel_ids, accepted: false, result }))
            });
        }
        C::FetchConnections => rest(
            session,
            sink,
            |api| async move { api.connections().await },
            |result| Some(BackendEvent::Social(SocialEvent::ConnectionsLoaded(result))),
        ),
        C::UpdateConnection { kind, id, change } => rest(
            session,
            sink,
            move |api| async move {
                api.update_connection(&kind, &id, &change).await?;
                api.connections().await
            },
            |result| Some(match result {
                Ok(list) => {
                    // The Spotify manager reads the connections only when told (no timer).
                    crate::now_playing::spotify::recheck();
                    BackendEvent::Social(SocialEvent::ConnectionsLoaded(Ok(list)))
                }
                Err(e) => BackendEvent::ActionFailed(format!("Could not change the connection: {e}")),
            }),
        ),
        C::AuthorizeConnection { kind, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.connection_authorize_url(&kind).await }, move |r| {
                *reply.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(r);
                wake.wake();
                None
            });
        }
        C::RefreshConnection { kind, id } => rest(
            session,
            sink,
            move |api| async move {
                api.refresh_connection(&kind, &id).await?;
                api.connections().await
            },
            |result| Some(match result {
                Ok(list) => BackendEvent::Social(SocialEvent::ConnectionsLoaded(Ok(list))),
                Err(e) => BackendEvent::ActionFailed(format!("Could not refresh the connection: {e}")),
            }),
        ),
        C::RemoveConnection { kind, id } => rest(
            session,
            sink,
            move |api| async move {
                api.remove_connection(&kind, &id).await?;
                api.connections().await
            },
            |result| Some(match result {
                Ok(list) => BackendEvent::Social(SocialEvent::ConnectionsLoaded(Ok(list))),
                Err(e) => BackendEvent::ActionFailed(format!("Could not remove the connection: {e}")),
            }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_accept_waits_for_the_first_answer() {
        let (flight, t0) = (InFlight(Default::default()), Instant::now());
        assert!(flight.begin(Id(1), t0));
        assert!(!flight.begin(Id(1), t0), "one click, one request");
        assert!(flight.begin(Id(2), t0), "another person");
        flight.end(Id(1));
        assert!(flight.begin(Id(1), t0), "after the answer");
        assert!(flight.begin(Id(2), t0 + IN_FLIGHT_FOR), "an answer that never came expires");
    }
}
