//! Moderation and server-community REST calls (wave 2 of the parity plan): timeouts, voice
//! moderation, cloning a channel, creating Media channels, the Mod View member and the friend
//! invite. Called from `backend::community::handle_community`. Every call goes through
//! `ApiClient::send_coded` (rate limiter, 401 handling); none is retried on 4xx. Results show
//! through the gateway (GUILD_MEMBER_UPDATE, VOICE_STATE_UPDATE, CHANNEL_CREATE), so a write
//! only reports its error. `reason` -> the `x-audit-log-reason` header (`audit_reason`).

use super::guild_admin::audit_reason;
use super::{ApiClient, ApiError};
use super::net_err;
use crate::backend::VoiceChange;
use crate::model::Id;
use reqwest::Method;
use serde::Deserialize;
use serde_json::Map;
use serde_json::{Value, json};

mod enable;
pub use enable::{CommunityChange, CommunityEdit, CommunityInfo, FILTER_ALL, MAX_DESCRIPTION as MAX_COMMUNITY_DESCRIPTION, VERIFICATION_LOW, problem as community_problem};
mod web;
pub use web::{WebInfo, WebPresence};
mod access;
pub use access::{Form as VerificationForm, Kind as QuestionKind, MAX_CHOICES, MAX_QUESTIONS, MAX_RULES, MAX_TEXT, Question, parse_form as parse_verification_form};
mod discover;
pub use discover::{Category as DiscoverCategory, Listing as DiscoverListing, PAGE as DISCOVER_PAGE, Page as DiscoverPage, Preview as DiscoverPreview, PreviewEmoji};
mod discovery;
pub use discovery::{Check as DiscoveryCheck, DISCOVERABLE, DiscoveryEdit, DiscoveryInfo, Listing as DiscoveryListing, MAX_KEYWORD, MAX_KEYWORDS, MAX_SUBCATEGORIES, Requirements as DiscoveryRequirements, edit_problem as discovery_problem};
mod audit;
pub use audit::{ACTIONS, AuditEntry, Change as AuditChange, AuditFilter, AuditPage, AuditUser, action_label, sentence as audit_sentence};
mod events;
pub use events::{Cover, EventDraft, check_draft};
mod applicant;
pub use applicant::{JoinRequest, JoinStatus};
mod guide;
pub use guide::{Guide, GuideItem, WelcomeMessage};
mod group_invite;
mod linked;
pub use linked::LinkedRole;
mod onboarding;
pub use onboarding::{Choice, Onboarding, Prompt, answer_problem, answers_body};
mod profile;
pub use profile::{MAX_DESCRIPTION, MAX_GAMES, MAX_LABEL, MAX_TAG, MAX_TRAITS, ProfilePatch};
mod safety;
pub use safety::{Pause, RAID_ALERTS_OFF};
mod stage;
pub use stage::StageVoice;
mod welcome;
pub use welcome::{MAX_CHANNELS as MAX_WELCOME_CHANNELS, MAX_DESCRIPTION as MAX_WELCOME_DESCRIPTION, MAX_LINE as MAX_WELCOME_LINE, WelcomeChannel, WelcomeScreen, keep_join_screen, parse_welcome, take_join_screen};

/// The longest timeout Discord takes: 28 days.
pub const MAX_TIMEOUT_SECS: u32 = 28 * 86_400;
/// Channel kinds a create or a clone takes: the ones the plain create takes plus Media.
const KINDS: [u8; 7] = [0, 2, 4, 5, 13, 15, 16];
/// View Channel: what "Private" denies @everyone.
const VIEW_CHANNEL: u64 = 1 << 10;

/// What the Mod View shows about a member (`GET /users/{u}/profile?guild_id=`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModMember {
    pub user_id: Id,
    pub username: String,
    pub global_name: Option<String>,
    pub avatar: Option<String>,
    pub bot: bool,
    pub nick: Option<String>,
    pub roles: Vec<Id>,
    /// ISO-8601; not every payload carries it (the row is left out then).
    pub joined_at: Option<String>,
    pub timeout_until: Option<String>,
    pub booster_since: Option<String>,
    /// The member left or is not in the server: only the account is shown.
    pub in_server: bool,
}

impl ApiClient {
    /// `PATCH /guilds/{g}/members/{u} {"communication_disabled_until": <ISO time> | null}` +
    /// `audit_reason`. `secs` from now (at most 28 days); None lifts the timeout. 403 -> the
    /// server's own words.
    pub async fn timeout_member(&self, guild_id: Id, user_id: Id, secs: Option<u32>, reason: Option<&str>) -> Result<(), ApiError> {
        let body = json!({ "communication_disabled_until": secs.map(|s| timeout_end(chrono::Utc::now(), s)) });
        self.admin(Method::PATCH, member_url(guild_id, user_id), Some(body), &audit_reason(reason)).await.map(drop)
    }

    /// `PATCH /guilds/{g}/members/{u}` with `{"mute"}`, `{"deaf"}` or `{"channel_id": id | null}`
    /// (null = disconnect). Move Members / Mute Members / Deafen Members.
    pub async fn voice_member(&self, guild_id: Id, user_id: Id, change: VoiceChange) -> Result<(), ApiError> {
        self.admin(Method::PATCH, member_url(guild_id, user_id), Some(voice_body(change)), &[]).await.map(drop)
    }

    /// Clones a channel: `GET /channels/{c}` for everything the cache does not hold (bitrate,
    /// user limit, region, forum tags …), then `POST /guilds/{g}/channels` with the same settings
    /// and permission overwrites under `name`. Returns the new channel's id.
    pub async fn clone_channel(&self, guild_id: Id, channel_id: Id, name: &str) -> Result<Id, ApiError> {
        let source: Value = self.admin_json(Method::GET, channel_url(channel_id)).await?;
        let body = clone_body(&source, name)?;
        self.create_raw(guild_id, body).await
    }

    /// `POST /guilds/{g}/channels` for kinds the plain create refuses (Media). Private denies
    /// @everyone View Channel in the same request.
    pub async fn create_channel_with(&self, guild_id: Id, name: &str, kind: u8, parent_id: Option<Id>, private: bool) -> Result<Id, ApiError> {
        let body = create_body(guild_id, name, kind, parent_id, private)?;
        self.create_raw(guild_id, body).await
    }

    /// The Mod View's member: `GET /users/{u}/profile?guild_id={g}` (no mutual lists). A user who
    /// is not in the server still answers with the account.
    pub async fn mod_member(&self, guild_id: Id, user_id: Id) -> Result<ModMember, ApiError> {
        let mut url = Self::url(&["users", &user_id.to_string(), "profile"]);
        url.query_pairs_mut()
            .append_pair("with_mutual_guilds", "false")
            .append_pair("with_mutual_friends", "false")
            .append_pair("with_mutual_friends_count", "false")
            .append_pair("guild_id", &guild_id.to_string());
        let v: Value = self.admin_json(Method::GET, url).await?;
        Ok(parse_mod_member(&v, user_id))
    }

    /// Sends the invite link as a message in a DM (one request per click). `dm` None opens the
    /// DM first (`POST /users/@me/channels`).
    pub async fn dm_invite(&self, user_id: Id, dm: Option<Id>, link: &str) -> Result<(), ApiError> {
        let dm = match dm {
            Some(dm) => dm,
            None => self.open_dm(user_id).await?.id,
        };
        let nonce = Id::from_timestamp_ms(chrono::Utc::now().timestamp_millis().max(0) as u64).0.to_string();
        self.send_message(dm, link, &nonce, None).await.map(drop)
    }

    async fn create_raw(&self, guild_id: Id, body: Value) -> Result<Id, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "channels"]);
        let resp = self.admin(Method::POST, url, Some(body), &[]).await?;
        let bytes = resp.bytes().await.map_err(net_err)?;
        let made: Value = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
        made.get("id").and_then(Value::as_str).and_then(|s| s.parse().ok()).map(Id).ok_or_else(|| ApiError::Decode("no id in the answer".into()))
    }

    /// `send_coded` with a few codes in plain words.
    async fn admin(&self, method: Method, url: reqwest::Url, body: Option<Value>, extra: &[(&'static str, String)]) -> Result<reqwest::Response, ApiError> {
        self.send_coded(method, url, body, extra).await.map_err(|(e, code)| match code {
            Some(30013) => text("This server has reached its channel limit (500, or 50 per category)."),
            Some(50024) => text("That can't be done with this type of channel."),
            Some(40032) => text("That member is not in a voice channel."),
            _ => e,
        })
    }

    async fn admin_json<T: serde::de::DeserializeOwned>(&self, method: Method, url: reqwest::Url) -> Result<T, ApiError> {
        let bytes = self.admin(method, url, None, &[]).await?.bytes().await.map_err(net_err)?;
        serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))
    }
}

fn text(message: &str) -> ApiError {
    ApiError::Http { status: 0, message: message.into() }
}

fn member_url(guild_id: Id, user_id: Id) -> reqwest::Url {
    ApiClient::url(&["guilds", &guild_id.to_string(), "members", &user_id.to_string()])
}

fn channel_url(channel_id: Id) -> reqwest::Url {
    ApiClient::url(&["channels", &channel_id.to_string()])
}

/// The end of a timeout `secs` after `now`, as Discord reads it.
fn timeout_end(now: chrono::DateTime<chrono::Utc>, secs: u32) -> String {
    (now + chrono::Duration::seconds(i64::from(secs.min(MAX_TIMEOUT_SECS)))).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn voice_body(change: VoiceChange) -> Value {
    match change {
        VoiceChange::Mute(on) => json!({ "mute": on }),
        VoiceChange::Deafen(on) => json!({ "deaf": on }),
        VoiceChange::Move(to) => json!({ "channel_id": to }),
    }
}

fn channel_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    match name.chars().count() {
        0 => Err(text("Give the channel a name.")),
        1..=100 => Ok(name.to_owned()),
        _ => Err(text("Channel names can be at most 100 characters long.")),
    }
}

/// Body of a create with the optional `permission_overwrites`.
fn create_body(guild_id: Id, name: &str, kind: u8, parent_id: Option<Id>, private: bool) -> Result<Value, ApiError> {
    if !KINDS.contains(&kind) {
        return Err(text("That type of channel can't be created here."));
    }
    let mut body = json!({ "name": channel_name(name)?, "type": kind });
    if let Some(p) = parent_id {
        body["parent_id"] = json!(p);
    }
    if private {
        body["permission_overwrites"] = json!([{ "id": guild_id, "type": 0, "allow": "0", "deny": VIEW_CHANNEL.to_string() }]);
    }
    Ok(body)
}

/// The create body of a copy of `source` (a `GET /channels/{c}` answer): the settings a channel
/// of its kind carries, its permission overwrites, and the new name. Tags lose their ids.
fn clone_body(source: &Value, name: &str) -> Result<Value, ApiError> {
    let kind = source.get("type").and_then(Value::as_u64).and_then(|k| u8::try_from(k).ok()).unwrap_or(u8::MAX);
    if !KINDS.contains(&kind) {
        return Err(text("That type of channel can't be cloned."));
    }
    let mut body = Map::new();
    body.insert("name".into(), channel_name(name)?.into());
    body.insert("type".into(), kind.into());
    for key in [
        "topic",
        "nsfw",
        "bitrate",
        "user_limit",
        "rate_limit_per_user",
        "parent_id",
        "rtc_region",
        "video_quality_mode",
        "default_auto_archive_duration",
        "default_thread_rate_limit_per_user",
        "default_reaction_emoji",
        "default_sort_order",
        "default_forum_layout",
    ] {
        if let Some(v) = source.get(key).filter(|v| !v.is_null()) {
            body.insert(key.into(), v.clone());
        }
    }
    // Forum: "Require tag" is the only channel flag a create takes.
    if let Some(f) = source.get("flags").and_then(Value::as_u64).map(|f| f & (1 << 4)).filter(|f| *f != 0) {
        body.insert("flags".into(), f.into());
    }
    if let Some(tags) = source.get("available_tags").and_then(Value::as_array) {
        let tags: Vec<Value> = (tags.iter())
            .map(|t| {
                let mut m = Map::new();
                for key in ["name", "moderated", "emoji_id", "emoji_name"] {
                    if let Some(v) = t.get(key).filter(|v| !v.is_null()) {
                        m.insert(key.into(), v.clone());
                    }
                }
                Value::Object(m)
            })
            .collect();
        if !tags.is_empty() {
            body.insert("available_tags".into(), tags.into());
        }
    }
    if let Some(over) = source.get("permission_overwrites").and_then(Value::as_array) {
        let over: Vec<Value> = (over.iter())
            .filter_map(|o| Some(json!({ "id": o.get("id")?, "type": o.get("type")?, "allow": o.get("allow")?, "deny": o.get("deny")? })))
            .collect();
        if !over.is_empty() {
            body.insert("permission_overwrites".into(), over.into());
        }
    }
    Ok(Value::Object(body))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wire {
    user: WireUser,
    guild_member: Option<WireMember>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct WireUser {
    id: Id,
    username: String,
    global_name: Option<String>,
    avatar: Option<String>,
    bot: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct WireMember {
    nick: Option<String>,
    #[serde(deserialize_with = "crate::model::null_default")]
    roles: Vec<Id>,
    joined_at: Option<String>,
    communication_disabled_until: Option<String>,
    premium_since: Option<String>,
}

fn parse_mod_member(v: &Value, asked: Id) -> ModMember {
    let w: Wire = serde_json::from_value(v.clone()).unwrap_or_default();
    let in_server = w.guild_member.is_some();
    let m = w.guild_member.unwrap_or_default();
    ModMember {
        user_id: if w.user.id.is_zero() { asked } else { w.user.id },
        username: w.user.username,
        global_name: w.user.global_name,
        avatar: w.user.avatar,
        bot: w.user.bot,
        in_server,
        nick: m.nick,
        roles: m.roles,
        joined_at: m.joined_at,
        timeout_until: m.communication_disabled_until,
        booster_since: m.premium_since,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeout_ends_in_utc_and_stops_at_28_days() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
        assert_eq!(timeout_end(now, 3600), "2026-01-01T01:00:00.000Z");
        assert_eq!(timeout_end(now, u32::MAX), "2026-01-29T00:00:00.000Z");
    }

    #[test]
    fn voice_changes_have_one_field() {
        assert_eq!(voice_body(VoiceChange::Mute(true)), json!({ "mute": true }));
        assert_eq!(voice_body(VoiceChange::Deafen(false)), json!({ "deaf": false }));
        assert_eq!(voice_body(VoiceChange::Move(Some(Id(5)))), json!({ "channel_id": "5" }));
        assert_eq!(voice_body(VoiceChange::Move(None)), json!({ "channel_id": null }), "disconnect");
    }

    #[test]
    fn create_takes_media_and_private() {
        let b = create_body(Id(1), " gallery ", 16, Some(Id(7)), true).unwrap();
        assert_eq!(b["name"], "gallery");
        assert_eq!(b["type"], 16);
        assert_eq!(b["parent_id"], "7");
        assert_eq!(b["permission_overwrites"][0]["deny"], "1024");
        assert_eq!(b["permission_overwrites"][0]["id"], "1");
        assert!(create_body(Id(1), "x", 3, None, false).is_err(), "a group DM is no guild channel");
        assert!(create_body(Id(1), "  ", 0, None, false).is_err());
        assert!(create_body(Id(1), &"a".repeat(101), 0, None, false).is_err());
        assert!(create_body(Id(1), "x", 0, None, false).unwrap().get("permission_overwrites").is_none());
    }

    #[test]
    fn a_clone_keeps_settings_and_overwrites() {
        let source = json!({
            "id": "9", "type": 2, "name": "lounge", "guild_id": "1", "position": 3, "parent_id": "4",
            "bitrate": 64000, "user_limit": 5, "rtc_region": null, "topic": null, "nsfw": false,
            "permission_overwrites": [{ "id": "1", "type": 0, "allow": "0", "deny": "1024" }],
            "last_message_id": "55",
        });
        let b = clone_body(&source, "lounge 2").unwrap();
        assert_eq!(b["name"], "lounge 2");
        assert_eq!((b["type"].clone(), b["bitrate"].clone(), b["user_limit"].clone(), b["parent_id"].clone()), (json!(2), json!(64000), json!(5), json!("4")));
        assert_eq!(b["permission_overwrites"][0]["deny"], "1024");
        assert!(b.get("rtc_region").is_none() && b.get("topic").is_none() && b.get("last_message_id").is_none() && b.get("id").is_none());
        assert!(clone_body(&json!({ "type": 11 }), "t").is_err(), "a thread is not cloned");
    }

    #[test]
    fn forum_tags_lose_their_ids() {
        let source = json!({
            "type": 15, "flags": 16 | 2,
            "available_tags": [{ "id": "70", "name": "bug", "moderated": true, "emoji_id": null, "emoji_name": "x" }],
        });
        let b = clone_body(&source, "help").unwrap();
        assert_eq!(b["flags"], 16, "only Require tag survives");
        assert_eq!(b["available_tags"], json!([{ "name": "bug", "moderated": true, "emoji_name": "x" }]));
    }

    #[test]
    fn the_mod_member_reads_the_profile() {
        let v = json!({
            "user": { "id": "5", "username": "ann", "global_name": "Ann", "avatar": "abc" },
            "guild_member": { "nick": "A", "roles": ["7", "8"], "joined_at": "2024-01-02T03:04:05+00:00", "communication_disabled_until": null },
            "premium_guild_since": "2025-05-05T00:00:00+00:00",
        });
        let m = parse_mod_member(&v, Id(5));
        assert_eq!((m.username.as_str(), m.nick.as_deref(), m.roles.len()), ("ann", Some("A"), 2));
        assert_eq!(m.joined_at.as_deref(), Some("2024-01-02T03:04:05+00:00"));
        assert!(m.in_server && m.timeout_until.is_none());
        assert!(m.booster_since.is_none(), "the account-wide boost date is not this server's");
        let plain = parse_mod_member(&json!({ "user": { "id": "5", "username": "ann" }, "guild_member": {} }), Id(5));
        assert!(plain.in_server, "a member without roles, nick or join date is still a member");
        // Not in the server: no member object, only the account.
        let gone = parse_mod_member(&json!({ "user": { "id": "6", "username": "bob" } }), Id(6));
        assert!(!gone.in_server && gone.roles.is_empty() && gone.joined_at.is_none());
        assert_eq!(parse_mod_member(&json!({}), Id(9)).user_id, Id(9));
    }
}
