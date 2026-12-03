//! Domain types shared by api/, gateway/, cache/, state and ui/.
//!
//! These are *canonical* types: REST responses and most gateway payloads deserialize
//! straight into them (lenient: every field has a default, ids accept string or number).
//! Shapes that differ on the wire (READY guilds, DM recipients, member lists) are
//! normalized by gateway/ before they reach the state.
//!
//! OWNERSHIP: shared contract. Implementers may add helper `impl` blocks in their own
//! modules, but must not change existing field names/types here without the integrator.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

mod channel;
mod event;
mod gate;
mod guild;
mod message;
mod modal;
mod notice;
pub mod perm;
mod sticker;
mod template;
mod user;

pub use channel::*;
pub use event::*;
pub use gate::{Need, exempt as verification_exempt, need as verification_need};
pub use guild::*;
pub use message::*;
pub use modal::*;
pub use notice::{Notice, NoticeKind};
pub use perm::Perms;
pub use sticker::*;
pub use template::*;
pub use user::*;

// ---------------------------------------------------------------------------
// Snowflake id
// ---------------------------------------------------------------------------

/// Discord snowflake. Serialized as a decimal string; deserializes from string or number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Id(pub u64);

impl Id {
    pub const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

    /// Creation time encoded in the snowflake (unix ms).
    pub fn timestamp_ms(self) -> u64 {
        (self.0 >> 22) + Self::DISCORD_EPOCH_MS
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Smallest snowflake at unix ms `ms` (search `before:`/`after:` dates -> `max_id`/`min_id`).
    #[allow(dead_code, reason = "for the search date filters, which are not built yet")]
    pub fn from_timestamp_ms(ms: u64) -> Id {
        Id(ms.saturating_sub(Self::DISCORD_EPOCH_MS) << 22)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::str::FromStr for Id {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(Id)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        u64_lenient(d).map(Id)
    }
}

/// Accepts `"123"`, `123`, or `null` (-> 0). Used for ids and permission bitfields.
pub fn u64_lenient<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    struct V;
    impl serde::de::Visitor<'_> for V {
        type Value = u64;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a u64 as number or string")
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<u64, E> {
            Ok(v)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<u64, E> {
            Ok(v as u64)
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<u64, E> {
            Ok(v as u64)
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<u64, E> {
            if v.is_empty() {
                return Ok(0);
            }
            v.parse().map_err(E::custom)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<u64, E> {
            Ok(0)
        }
    }
    d.deserialize_any(V)
}

/// `null` -> `T::default()` (serde's `default` only covers *missing* fields).
pub fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

// ---------------------------------------------------------------------------
// Normalized gateway events (gateway/ -> state)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ReadyData {
    pub user: User,
    pub guilds: Vec<Guild>,
    pub private_channels: Vec<Channel>,
    /// Users referenced by DMs etc.
    pub users: Vec<User>,
    /// My member object per guild (roles, nick, guild avatar).
    pub my_members: Vec<(Id, Member)>,
    pub read_states: Vec<ReadState>,
    pub guild_settings: Vec<GuildSettings>,
    pub relationships: Vec<Relationship>,
    /// `auth_session_id_hash`: this login's entry in `GET /auth/sessions` (Settings → Devices).
    pub auth_session_id_hash: String,
    /// The gateway `session_id` (Ask to Join names it, `crate::rpc`).
    pub session_id: String,
    /// `guild_scheduled_events` of the READY guilds (not every payload carries them).
    pub scheduled_events: Vec<ScheduledEvent>,
    /// `stage_instances` of the READY guilds: the live stages.
    pub stage_instances: Vec<StageInstance>,
}

/// How far a command I ran got: Discord took it, the app answered in time, or it did not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionStage {
    Created,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug)]
pub enum GatewayEvent {
    Ready(Box<ReadyData>),
    Resumed,
    MessageCreate(Box<Message>),
    MessageUpdate(Box<MessageUpdate>),
    MessageDelete { id: Id, channel_id: Id },
    MessageDeleteBulk { ids: Vec<Id>, channel_id: Id },
    /// `message_author_id`: who wrote the reacted message (guilds and DMs send it; None when absent).
    ReactionAdd { channel_id: Id, message_id: Id, user_id: Id, emoji: Emoji, burst: bool, message_author_id: Option<Id> },
    ReactionRemove { channel_id: Id, message_id: Id, user_id: Id, emoji: Emoji, burst: bool },
    ReactionRemoveAll { channel_id: Id, message_id: Id },
    ReactionRemoveEmoji { channel_id: Id, message_id: Id, emoji: Emoji },
    /// MESSAGE_POLL_VOTE_ADD / _REMOVE, one per answer.
    PollVote { channel_id: Id, message_id: Id, user_id: Id, answer_id: u32, add: bool },
    /// INTERACTION_CREATE / _SUCCESS / _FAILURE of a command I ran, matched by its nonce.
    Interaction { nonce: String, stage: InteractionStage },
    /// INTERACTION_MODAL_CREATE: the app answered one of my clicks or commands with a popup form.
    AppModal(Box<AppModal>),
    /// APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE: the app's suggestions (name, value) for the
    /// option I am typing in, matched by the nonce of my type 4 request.
    AutocompleteChoices { nonce: String, choices: Vec<(String, serde_json::Value)> },
    /// Read on another device (or echo of our own ack).
    MessageAck { channel_id: Id, message_id: Id, mention_count: Option<u32> },
    ChannelCreate(Box<Channel>),
    ChannelUpdate(Box<Channel>),
    ChannelDelete {
        id: Id,
        #[allow(dead_code)] // channel ids are global; kept for completeness
        guild_id: Option<Id>,
    },
    GuildCreate(Box<Guild>),
    /// Guild metadata changed (name/icon/roles/owner); `channels` is empty.
    GuildUpdate(Box<Guild>),
    GuildDelete { id: Id, unavailable: bool },
    GuildRoleUpsert { guild_id: Id, role: Role },
    GuildRoleDelete { guild_id: Id, role_id: Id },
    GuildEmojisUpdate { guild_id: Id, emojis: Vec<CustomEmoji> },
    GuildStickersUpdate { guild_id: Id, stickers: Vec<Sticker> },
    /// Only forwarded for the current user.
    MyMemberUpdate { guild_id: Id, member: Member },
    UserUpdate(User),
    GuildSettingsUpdate(GuildSettings),
    MemberListUpdate(Box<MemberListUpdate>),
    /// CHANNEL_UNREAD_UPDATE (unsubscribed large guilds): `(channel id, last_message_id)`.
    /// Only raises `Channel::last_message_id`; the rest of the channel is untouched.
    ChannelLastMessage { updates: Vec<(Id, Option<Id>)> },
    /// RELATIONSHIP_ADD / RELATIONSHIP_UPDATE.
    RelationshipUpsert(Relationship),
    /// RELATIONSHIP_REMOVE (`id` = the other user).
    RelationshipRemove { id: Id },
    /// VOICE_STATE_UPDATE of anyone (also one per READY_SUPPLEMENTAL guild voice state).
    VoiceStateUpdate(Box<VoiceState>),
    /// VOICE_SERVER_UPDATE. The gateway routes it to the voice module only, never to the UI.
    VoiceServerUpdate {
        guild_id: Option<Id>,
        /// Set for DM/group calls.
        channel_id: Option<Id>,
        /// `host:port` without a scheme; None = the server is being reallocated.
        endpoint: Option<String>,
        /// Voice token: secret, redacted in Debug.
        token: crate::auth::Secret,
    },
    // ----- Go Live (VOICE_NOTES §5.4). The gateway routes these to the voice module only.
    /// STREAM_CREATE: my stream or one I watch got its RTC server (Identify `server_id` /
    /// `channel_id` of the stream connection; DAVE group `rtc_server_id - 1`).
    #[allow(dead_code, reason = "viewer_ids and paused are for STREAM_UPDATE / viewer UI, not handled yet")]
    StreamCreate { stream_key: String, rtc_server_id: Id, rtc_channel_id: Option<Id>, viewer_ids: Vec<Id>, paused: bool },
    /// STREAM_SERVER_UPDATE: the stream connection's voice server.
    StreamServerUpdate {
        stream_key: String,
        /// `host:port` without a scheme; None = the server is being reallocated.
        endpoint: Option<String>,
        /// Stream token: secret, redacted in Debug.
        token: crate::auth::Secret,
    },
    /// STREAM_DELETE: the stream ended or watching was refused. `reason`: user_requested,
    /// stream_ended, stream_full, unauthorized, safety_guild_rate_limited, …
    #[allow(dead_code, reason = "`unavailable` is not shown yet")]
    StreamDelete { stream_key: String, reason: Option<String>, unavailable: bool },
    // ----- DM / group DM calls (VOICE_NOTES §1.4). CALL_CREATE's `voice_states` arrive as
    // `VoiceStateUpdate`s (guild_id None) right before its `CallUpdate`.
    /// CALL_CREATE / CALL_UPDATE: a call is going on in this DM; `ringing` = users being rung.
    CallUpdate { channel_id: Id, ringing: Vec<Id> },
    /// CALL_DELETE: the call ended.
    CallDelete { channel_id: Id },
    /// A voice channel's status or start time (`src/state/calls/info.rs`).
    VoiceInfo(VoiceInfoEvent),
    /// TYPING_START (never for me; in guilds only while subscribed with op 37 `typing:true`).
    TypingStart {
        channel_id: Id,
        #[allow(dead_code, reason = "channel ids are global; kept for completeness")]
        guild_id: Option<Id>,
        user_id: Id,
        /// Unix seconds (the indicator expires 10 s after *receipt*).
        #[allow(dead_code, reason = "the indicator uses the receipt time")]
        timestamp: u64,
        /// Guild member with `user` (display name).
        member: Option<Box<Member>>,
    },
    /// Presences by user: PRESENCE_UPDATE (one entry), READY_SUPPLEMENTAL `merged_presences`
    /// (friends + guild members) and member-list items. `Presence::Offline` = forget the user.
    PresenceUpdate(Vec<(Id, UserPresence)>),
    /// My chosen status and custom status, complete (READY `user_settings`/`sessions`,
    /// SESSIONS_REPLACE, USER_SETTINGS_UPDATE merged by the gateway).
    MyStatus { status: UserStatus, custom_status: Option<CustomStatus> },
    /// CHANNEL_PINS_UPDATE (not sent when a pinned message is deleted).
    ChannelPinsUpdate {
        channel_id: Id,
        #[allow(dead_code, reason = "channel ids are global; kept for completeness")]
        guild_id: Option<Id>,
        last_pin_timestamp: Option<String>,
    },
    // ----- social (docs/SOCIAL_DESIGN.md). READY / GUILD_CREATE `threads[]` (joined active
    // threads, each with `member`) are appended to `Guild::channels` by the gateway.
    /// THREAD_CREATE / THREAD_UPDATE (upsert; `guild_id` set). THREAD_CREATE also fires when I
    /// am added to a thread (`member` set); THREAD_UPDATE has no `member`.
    ThreadUpsert(Box<Channel>),
    /// THREAD_DELETE.
    ThreadDelete { id: Id },
    /// THREAD_LIST_SYNC: active threads I can see, `member` filled from `members[]` (mine).
    /// `channel_ids` None = the guild's whole set (known threads missing from it are gone),
    /// else only threads under those parents.
    ThreadListSync { guild_id: Id, channel_ids: Option<Vec<Id>>, threads: Vec<Channel> },
    /// THREAD_MEMBER_UPDATE: my membership of `thread_id` (joined / notification flags / mute).
    ThreadMemberUpdate { thread_id: Id, member: ThreadMember },
    /// THREAD_MEMBERS_UPDATE: new `member_count`; `joined` = I am in `added_members`, `left` =
    /// my id is in `removed_member_ids`.
    ThreadMembersUpdate { thread_id: Id, member_count: u32, joined: Option<ThreadMember>, left: bool },
    /// CHANNEL_RECIPIENT_ADD (group DM).
    ChannelRecipientAdd { channel_id: Id, user: User },
    /// CHANNEL_RECIPIENT_REMOVE; my own id = I left / was removed (drop the channel).
    ChannelRecipientRemove { channel_id: Id, user_id: Id },
    /// RECENT_MENTION_DELETE (removed from the inbox, here or on another device).
    RecentMentionDelete { message_id: Id },
    /// USER_NOTE_UPDATE (`id`, `note`; empty = cleared).
    UserNoteUpdate { user_id: Id, note: String },
    /// NOTIFICATION_CENTER_ITEM_CREATE: a new Inbox For you item (event name and shape unconfirmed).
    NoticeCreate(Box<Notice>),
    // ----- account & server (docs/ACCOUNT_SERVER_DESIGN.md)
    /// READY `user_settings_proto` (sent right after `Ready`, `partial: false`: absent fields
    /// reset) and USER_SETTINGS_PROTO_UPDATE type 1 (`partial: true`: only present top-level
    /// fields replace).
    UserSettingsProto { settings: UserSettingsProto, partial: bool },
    /// GUILD_BAN_ADD (delivered with BAN_MEMBERS).
    GuildBanAdd { guild_id: Id, user: User },
    /// GUILD_BAN_REMOVE.
    GuildBanRemove { guild_id: Id, user_id: Id },
    /// QUESTS_USER_STATUS_UPDATE, QUESTS_USER_COMPLETION_UPDATE, VIRTUAL_CURRENCY_BALANCE_UPDATE
    /// (docs/QUESTS_NOTES.md).
    Quests(crate::quests::QuestEvent),
    // ----- scheduled events (src/state/events.rs)
    /// GUILD_SCHEDULED_EVENT_CREATE / _UPDATE.
    ScheduledEventUpsert(Box<ScheduledEvent>),
    /// GUILD_SCHEDULED_EVENT_DELETE.
    ScheduledEventDelete { guild_id: Id, id: Id },
    /// GUILD_SCHEDULED_EVENT_USER_ADD / _REMOVE.
    ScheduledEventRsvp { guild_id: Id, event_id: Id, user_id: Id, add: bool },
    // ----- stages (src/state/voice.rs)
    /// STAGE_INSTANCE_CREATE / _UPDATE.
    StageInstanceUpsert(StageInstance),
    /// STAGE_INSTANCE_DELETE.
    StageInstanceDelete { channel_id: Id },
    /// The live stages a GUILD_CREATE carries: the guild's whole list.
    StageInstancesSeen { guild_id: Id, list: Vec<StageInstance> },
    /// The events a GUILD_CREATE carries (the full list is fetched when the Events entry opens).
    ScheduledEventsSeen { guild_id: Id, events: Vec<ScheduledEvent> },
}
