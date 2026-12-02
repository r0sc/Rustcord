//! Channels, threads, forum tags and voice state.

use super::*;

pub mod channel_type {
    pub const GUILD_TEXT: u8 = 0;
    pub const DM: u8 = 1;
    pub const GUILD_VOICE: u8 = 2;
    pub const GROUP_DM: u8 = 3;
    pub const GUILD_CATEGORY: u8 = 4;
    pub const GUILD_ANNOUNCEMENT: u8 = 5;
    pub const ANNOUNCEMENT_THREAD: u8 = 10;
    pub const PUBLIC_THREAD: u8 = 11;
    pub const PRIVATE_THREAD: u8 = 12;
    pub const GUILD_STAGE_VOICE: u8 = 13;
    pub const GUILD_DIRECTORY: u8 = 14;
    pub const GUILD_FORUM: u8 = 15;
    pub const GUILD_MEDIA: u8 = 16;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Overwrite {
    pub id: Id,
    /// 0 = role, 1 = member.
    #[serde(rename = "type", deserialize_with = "overwrite_kind")]
    pub kind: u8,
    pub allow: Perms,
    pub deny: Perms,
}

fn overwrite_kind<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Number(n) => n.as_u64().unwrap_or(0) as u8,
        serde_json::Value::String(s) if s == "member" => 1,
        _ => 0,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub id: Id,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    pub guild_id: Option<Id>,
    /// None for DMs (UI derives a name from recipients).
    pub name: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub position: i32,
    pub parent_id: Option<Id>,
    pub topic: Option<String>,
    pub last_message_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    pub permission_overwrites: Vec<Overwrite>,
    #[serde(deserialize_with = "null_default")]
    pub nsfw: bool,
    /// Normalized DM recipients (ids into `AppState::users`).
    #[serde(deserialize_with = "null_default")]
    pub recipient_ids: Vec<Id>,
    /// Wire-only: full recipient objects (non-deduped payloads). State moves them into
    /// `AppState::users` and fills `recipient_ids`.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub recipients: Vec<User>,
    /// Group DM icon hash.
    pub icon: Option<String>,
    pub owner_id: Option<Id>,
    /// Slowmode seconds (0 = off).
    #[serde(deserialize_with = "null_default")]
    pub rate_limit_per_user: u32,
    /// Voice channels: the most people allowed in (None / 0 = no limit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_limit: Option<u32>,
    /// Voice channels: the audio quality in bits per second (None = 64000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    /// Voice channels: 1 auto, 2 full 720p.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_quality_mode: Option<u8>,
    /// Voice and stage channels: the server region id, None = automatic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtc_region: Option<String>,
    /// ISO-8601 time of the newest pin (CHANNEL_PINS_UPDATE keeps it current).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_pin_timestamp: Option<String>,
    // ----- threads (types 10-12; FEATURES_NOTES §2.1). `owner_id` = creator, `parent_id` =
    // the text/news/forum/media channel.
    /// Archive state; threads only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_metadata: Option<ThreadMetadata>,
    /// My thread membership: `Some` = joined (READY / THREAD_CREATE / thread lists; THREAD_UPDATE
    /// lacks it and the state keeps the old value).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<ThreadMember>,
    /// Approximate (stops counting at 50).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_count: Option<u32>,
    /// Messages without the starter and deleted ones (forum card reply count).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_count: Option<u32>,
    /// Forum posts: ids from the parent's `available_tags` (≤ 5).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub applied_tags: Vec<Id>,
    // ----- forum (15) / media (16) channels (§2.2)
    /// ≤ 20 tags posts can carry.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub available_tags: Vec<ForumTag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_reaction_emoji: Option<DefaultReaction>,
    /// None/0 latest activity, 1 creation time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_sort_order: Option<u8>,
    /// 0 not set, 1 list, 2 gallery (media channels are always a gallery).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_forum_layout: Option<u8>,
    /// Minutes the UI preselects for new threads/posts (60, 1440, 4320, 10080).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_auto_archive_duration: Option<u32>,
    /// Slowmode seconds new threads under this channel start with (0 / None = off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_thread_rate_limit_per_user: Option<u32>,
    /// Channel flags: forum REQUIRE_TAG 1<<4, post PINNED 1<<1.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "is_zero")]
    pub flags: u64,
    // ----- DM safety (§2.4)
    /// A DM waiting under Message Requests (not accepted yet).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub is_message_request: bool,
    /// A DM filed under Spam.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub is_spam: bool,
    /// Discord's safety warnings on this DM (CHANNEL_CREATE / UPDATE `safety_warnings`; shape
    /// UNVERIFIED, read leniently, kinds Rustcord has no text for are dropped). Never cached.
    #[serde(deserialize_with = "safety_warnings", skip_serializing)]
    pub safety_warnings: Vec<SafetyWarning>,
}

/// One entry of a DM's `safety_warnings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyWarning {
    pub id: String,
    pub kind: SafetyKind,
}

/// What a safety warning is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafetyKind {
    /// A first conversation with someone I may not know.
    Stranger,
    /// A conversation that may be inappropriate (the two tiers read the same here).
    Inappropriate,
}

impl SafetyKind {
    /// The numeric (1, 2, 3) or named kind of the wire; None for any other.
    fn from_wire(v: &serde_json::Value) -> Option<Self> {
        match v {
            serde_json::Value::Number(n) => match n.as_u64()? {
                1 => Some(Self::Stranger),
                2 | 3 => Some(Self::Inappropriate),
                _ => None,
            },
            serde_json::Value::String(s) => match s.to_ascii_lowercase().as_str() {
                "stranger_danger" => Some(Self::Stranger),
                "inappropriate_conversation_tier_1" | "inappropriate_conversation_tier_2" => Some(Self::Inappropriate),
                _ => None,
            },
            _ => None,
        }
    }
}

/// `safety_warnings`: a list of objects with a `type` (number or name) and an `id`; entries that
/// do not read like that are skipped, anything else than a list is none.
fn safety_warnings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SafetyWarning>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let Some(list) = v.as_array() else { return Ok(Vec::new()) };
    Ok(list
        .iter()
        .filter_map(|w| {
            // Already dismissed (here or on another device): shape unverified, a set timestamp counts.
            if w.get("dismiss_timestamp").is_some_and(|t| !t.is_null()) {
                return None;
            }
            let kind = SafetyKind::from_wire(w.get("type")?)?;
            let id = match w.get("id") {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(serde_json::Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            Some(SafetyWarning { id, kind })
        })
        .collect())
}

/// `thread_metadata` of a thread channel.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadMetadata {
    /// Archived threads are read-only; sending unarchives (unless locked).
    #[serde(deserialize_with = "null_default")]
    pub archived: bool,
    /// Minutes: 60, 1440, 4320, 10080.
    #[serde(deserialize_with = "null_default")]
    pub auto_archive_duration: u32,
    /// ISO-8601; the archived lists page by it.
    pub archive_timestamp: Option<String>,
    /// Only MANAGE_THREADS may unarchive.
    #[serde(deserialize_with = "null_default")]
    pub locked: bool,
    /// Private threads: whether non-moderators may add people.
    pub invitable: Option<bool>,
    pub create_timestamp: Option<String>,
}

/// A thread member; on `Channel::member` always mine.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadMember {
    /// Thread id (omitted inside READY/GUILD_CREATE `threads[]`).
    pub id: Option<Id>,
    pub user_id: Option<Id>,
    pub join_timestamp: Option<String>,
    /// 1 HAS_INTERACTED, 2 ALL_MESSAGES, 4 ONLY_MENTIONS, 8 NO_MESSAGES.
    #[serde(deserialize_with = "null_default")]
    pub flags: u32,
    #[serde(deserialize_with = "null_default")]
    pub muted: bool,
    pub mute_config: Option<MuteConfig>,
}

/// One of a forum channel's `available_tags`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForumTag {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// Only MANAGE_THREADS may apply it.
    #[serde(deserialize_with = "null_default")]
    pub moderated: bool,
    pub emoji_id: Option<Id>,
    pub emoji_name: Option<String>,
}

impl ForumTag {
    /// Tag ids from this up are drafts of the tag editor (real ids are snowflakes below 2^63).
    pub const DRAFT_BASE: u64 = 1 << 63;

    /// A tag not saved yet.
    pub fn is_draft(&self) -> bool {
        self.id.0 >= Self::DRAFT_BASE
    }
}

/// Forum `default_reaction_emoji`: custom (`emoji_id`) or unicode (`emoji_name`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultReaction {
    pub emoji_id: Option<Id>,
    pub emoji_name: Option<String>,
}

/// `Channel::flags` bit of a spoiler channel (UNVERIFIED, see `Channel::is_spoiler`).
pub const SPOILER_FLAG: u64 = 1 << 18;

impl Channel {
    /// A spoiler channel: members get a notice with its name and topic before they enter. UNVERIFIED:
    /// the flag is not in the public docs and no payload was captured, so `SPOILER_FLAG` is a
    /// placeholder bit. The notice is dormant outside the offline demo until one real channel's `flags`
    /// confirm the bit (then correct it in this one place and drop the `offline_mode` guard).
    pub fn is_spoiler(&self) -> bool {
        self.flags & SPOILER_FLAG != 0 && (cfg!(test) || crate::config::offline_mode())
    }

    pub fn is_dm_like(&self) -> bool {
        matches!(self.kind, channel_type::DM | channel_type::GROUP_DM)
    }

    /// Types 10, 11, 12.
    pub fn is_thread(&self) -> bool {
        matches!(self.kind, channel_type::ANNOUNCEMENT_THREAD | channel_type::PUBLIC_THREAD | channel_type::PRIVATE_THREAD)
    }

    /// An archived thread (read-only).
    pub fn is_archived(&self) -> bool {
        self.thread_metadata.as_ref().is_some_and(|m| m.archived)
    }

    /// Channels whose messages this client can open and read as a chat.
    pub fn is_text_chat(&self) -> bool {
        matches!(
            self.kind,
            channel_type::GUILD_TEXT
                | channel_type::DM
                | channel_type::GROUP_DM
                | channel_type::GUILD_ANNOUNCEMENT
                | channel_type::GUILD_VOICE
                | channel_type::GUILD_STAGE_VOICE
                | channel_type::ANNOUNCEMENT_THREAD
                | channel_type::PUBLIC_THREAD
                | channel_type::PRIVATE_THREAD
        )
    }
}

/// VOICE_STATE_UPDATE payload and guild `voice_states[]` entry (guild entries lack
/// `guild_id`/`member`; gateway/ fills `guild_id`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VoiceState {
    pub guild_id: Option<Id>,
    /// None = left voice.
    pub channel_id: Option<Id>,
    pub user_id: Id,
    pub member: Option<Member>,
    /// Main-gateway session of the voice connection.
    #[serde(deserialize_with = "null_default")]
    pub session_id: String,
    #[serde(deserialize_with = "null_default")]
    pub self_mute: bool,
    #[serde(deserialize_with = "null_default")]
    pub self_deaf: bool,
    /// Server mute / deafen by a moderator.
    #[serde(deserialize_with = "null_default")]
    pub mute: bool,
    #[serde(deserialize_with = "null_default")]
    pub deaf: bool,
    /// Camera on.
    #[serde(deserialize_with = "null_default")]
    pub self_video: bool,
    /// Go Live.
    #[serde(deserialize_with = "null_default")]
    pub self_stream: bool,
    /// Stage audience (may not speak).
    #[serde(deserialize_with = "null_default")]
    pub suppress: bool,
    /// ISO-8601 time an audience member raised their hand (stage channels); None = not raised.
    pub request_to_speak_timestamp: Option<String>,
}

/// A live stage (`stage_instances[]` of a guild, STAGE_INSTANCE_*): the stage channel has a topic
/// and speakers. Without one the channel is only a room the audience waits in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StageInstance {
    pub id: Id,
    pub guild_id: Id,
    pub channel_id: Id,
    #[serde(deserialize_with = "null_default")]
    pub topic: String,
    /// 2 = guild only (the only level left).
    #[serde(deserialize_with = "null_default")]
    pub privacy_level: u8,
}

/// Longest stage topic Discord takes.
pub const STAGE_TOPIC_MAX: usize = 120;

/// The most a voice channel's bitrate may be (bits per second) at a boost tier: 96, 128, 256
/// and 384 kbit/s. What the server accepts is the same; the client only stops asking for more.
pub fn max_voice_bitrate(premium_tier: u8) -> u32 {
    match premium_tier {
        0 => 96_000,
        1 => 128_000,
        2 => 256_000,
        _ => 384_000,
    }
}

/// The least a voice channel's bitrate may be.
pub const MIN_VOICE_BITRATE: u32 = 8_000;

/// Most people a voice channel can limit itself to (0 = no limit).
pub const MAX_VOICE_LIMIT: u32 = 99;

/// One page of a thread list (thread search or an archived list).
#[derive(Clone, Debug, Default)]
pub struct ThreadPage {
    /// In the order the API sorted them; `member` is filled (from the answer's `members[]`)
    /// for threads I joined.
    pub threads: Vec<Channel>,
    pub has_more: bool,
    /// Thread search only (approximate).
    pub total_results: Option<u32>,
    /// Forum search: first message of posts (`message.id == thread.id`); some may be missing.
    pub first_messages: Vec<Message>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boost_tiers_lift_the_bitrate_cap() {
        let caps: Vec<_> = (0..=4).map(max_voice_bitrate).collect();
        assert_eq!(caps, [96_000, 128_000, 256_000, 384_000, 384_000]);
    }

    #[test]
    fn voice_settings_parse_and_a_plain_channel_caches_none() {
        let ch: Channel = serde_json::from_str(r#"{"id":"5","type":2,"bitrate":96000,"user_limit":0,"video_quality_mode":2,"rtc_region":"japan"}"#).unwrap();
        assert_eq!((ch.bitrate, ch.user_limit, ch.video_quality_mode, ch.rtc_region.as_deref()), (Some(96_000), Some(0), Some(2), Some("japan")));
        let none: Channel = serde_json::from_str(r#"{"id":"5","type":0,"rtc_region":null}"#).unwrap();
        let out = serde_json::to_string(&none).unwrap();
        assert!(!out.contains("bitrate") && !out.contains("rtc_region") && !out.contains("video_quality"));
    }

    #[test]
    fn safety_warnings_read_leniently_and_are_not_cached() {
        let parse = |s: &str| serde_json::from_str::<Channel>(s).unwrap();
        let ch = parse(r#"{"id":"5","type":1,"safety_warnings":[{"id":"9","type":1},{"type":"inappropriate_conversation_tier_2","id":7},{"type":99},{"id":"x"},"junk",{"id":"8","type":1,"dismiss_timestamp":"2026-01-01T00:00:00Z"},{"id":"6","type":1,"dismiss_timestamp":null}]}"#);
        let kinds: Vec<_> = ch.safety_warnings.iter().map(|w| (w.id.as_str(), w.kind)).collect();
        assert_eq!(kinds, [("9", SafetyKind::Stranger), ("7", SafetyKind::Inappropriate), ("6", SafetyKind::Stranger)]);
        assert!(parse(r#"{"id":"5","safety_warnings":null}"#).safety_warnings.is_empty());
        assert!(parse(r#"{"id":"5","safety_warnings":{"a":1}}"#).safety_warnings.is_empty());
        assert!(parse(r#"{"id":"5"}"#).safety_warnings.is_empty());
        assert!(!serde_json::to_string(&ch).unwrap().contains("safety_warnings"));
    }

    #[test]
    fn voice_state_lenient_and_guild_cache_skips_it() {
        let v: VoiceState = serde_json::from_str(
            r#"{"guild_id":"1","channel_id":null,"user_id":"2","session_id":"s","self_mute":true,
            "self_deaf":null,"mute":false,"deaf":false,"self_video":false,"suppress":false,
            "request_to_speak_timestamp":null,"member":{"user":{"id":"2"},"roles":[]}}"#,
        )
        .unwrap();
        assert_eq!((v.guild_id, v.channel_id, v.user_id), (Some(Id(1)), None, Id(2)));
        assert!(v.self_mute && !v.self_deaf && !v.self_stream);
        let g = Guild { voice_states: vec![v], ..Default::default() };
        assert!(!serde_json::to_string(&g).unwrap().contains("voice_states"));
    }
}

/// What the gateway tells about voice channels and streams beyond who is in them (kept in
/// `AppState::calls.info`, never cached).
#[derive(Clone, Debug, PartialEq)]
pub enum VoiceInfoEvent {
    /// CHANNEL_INFO (the answer to op 43) or one VOICE_CHANNEL_STATUS_UPDATE /
    /// VOICE_CHANNEL_START_TIME_UPDATE: `None` in a field = not sent, `Some(None)` = cleared.
    Channel { id: Id, status: Option<Option<String>>, start: Option<Option<i64>> },
    /// STREAM_CREATE / STREAM_UPDATE: who watches a stream and whether it is paused.
    Stream { key: String, viewers: Vec<Id>, paused: bool },
    /// STREAM_DELETE.
    StreamEnded { key: String },
    /// EMBEDDED_ACTIVITY_UPDATE(_V2) or one of CALL_CREATE's `embedded_activities`: the people in a
    /// running Activity of a voice channel or call; nobody = it ended. `instance` may be empty.
    Activity { channel_id: Id, app: Id, instance: String, users: Vec<Id> },
    /// The answer to `GET /streams/{key}/preview`: the thumbnail's address (made by the backend,
    /// not the gateway).
    StreamPreview { key: String, result: Result<String, String> },
}
