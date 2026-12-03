//! Users, members, profiles, relationships, presence and account settings.

use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub username: String,
    pub global_name: Option<String>,
    pub discriminator: Option<String>,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    pub accent_color: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub bot: bool,
    /// 0 none, 1 Nitro Classic, 2 Nitro, 3 Nitro Basic. Only sent for me (upload limit).
    #[serde(deserialize_with = "null_default")]
    pub premium_type: u8,
    /// 2FA on (only sent for me): needed for moderation in guilds with `mfa_level` 1.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub mfa_enabled: bool,
    /// Email verified (only sent for me; None when the payload has no such field, then nothing
    /// is gated on it). Personal data: never written to the cache.
    #[serde(skip_serializing)]
    pub verified: Option<bool>,
    /// Only sent for me (READY, USER_UPDATE): My Account's masked Email / Phone rows. Personal
    /// data: never written to the cache. Boxed: every cached user carries the slots.
    #[serde(skip_serializing)]
    #[allow(clippy::box_collection, reason = "8 bytes per cached user, not 24")]
    pub email: Option<Box<String>>,
    #[serde(skip_serializing)]
    #[allow(clippy::box_collection, reason = "8 bytes per cached user, not 24")]
    pub phone: Option<Box<String>>,
    /// Age group of my account: 0 unknown, 1 adult, 2 teen, 3 unconfirmed. UNCONFIRMED wire
    /// field: `age_verification_status` (1 unverified, 2 teen, 3 adult) or a string `age_group`;
    /// until Discord sends one of them nothing shows. Personal data: never written to the cache.
    #[serde(alias = "age_verification_status", deserialize_with = "age_from_wire", skip_serializing)]
    pub age_group: u8,
    /// Whether my account may open age-restricted channels and servers (READY `user.nsfw_allowed`;
    /// false for teens, null when unknown). Personal data: never written to the cache.
    #[serde(skip_serializing)]
    pub nsfw_allowed: Option<bool>,
    /// Private flags (only sent for me): 1 << 4 = SMS 2FA on (My Account > SMS Backup).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "is_zero")]
    pub flags: u64,
    // ----- cosmetics (docs/COSMETICS_NOTES.md §0.3). Boxed: most users have none, and every
    // cached user carries these slots.
    /// Badge fallback without a loaded profile (`ui::cosmetics::flag_badges`).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "is_zero")]
    pub public_flags: u64,
    /// Guild ("clan") tag; `clan` is the old name of the same object, read when this is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_guild: Option<Box<PrimaryGuild>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clan: Option<Box<PrimaryGuild>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_decoration_data: Option<Box<DecorationData>>,
    /// Nameplate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collectibles: Option<Box<Collectibles>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name_styles: Option<Box<NameStyle>>,
}

/// `primary_guild` / `clan` of a user (COSMETICS_NOTES §2).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrimaryGuild {
    pub identity_guild_id: Option<Id>,
    pub identity_enabled: Option<bool>,
    /// ≤ 4 chars; null until the user re-affirms a changed tag.
    pub tag: Option<String>,
    /// Badge hash (`clan-badges/{guild}/{badge}.png`).
    pub badge: Option<String>,
}

/// `avatar_decoration_data` (§3).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DecorationData {
    /// Preset hash; `a_` = animated.
    #[serde(deserialize_with = "null_default")]
    pub asset: String,
    pub sku_id: Option<Id>,
    /// Unix seconds; past = hidden.
    #[serde(deserialize_with = "expiry")]
    pub expires_at: Option<i64>,
}

/// `collectibles` of a user or member (§4).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collectibles {
    pub nameplate: Option<Nameplate>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Nameplate {
    /// `nameplates/<collection>/<name>/` (ends with `/`).
    #[serde(deserialize_with = "null_default")]
    pub asset: String,
    pub sku_id: Option<Id>,
    /// Gradient key (`crimson` … `white`, `none`).
    pub palette: Option<String>,
    pub label: Option<String>,
    /// Unix seconds.
    #[serde(deserialize_with = "expiry")]
    pub expires_at: Option<i64>,
}

/// `display_name_styles` (§7): colours 0xRRGGBB.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NameStyle {
    pub font_id: Option<u32>,
    pub effect_id: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub colors: Vec<u32>,
}

/// An expiry as unix seconds from seconds, milliseconds or an ISO-8601 string (the profile
/// collectibles send it through `new Date()`); anything else is "never".
pub fn expiry<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Number(n) => n.as_f64().map(|v| if v >= 1e11 { (v / 1000.0) as i64 } else { v as i64 }),
        serde_json::Value::String(s) => chrono::DateTime::parse_from_rfc3339(&s).ok().map(|t| t.timestamp()),
        _ => None,
    })
}

/// `age_group` ("adult", "teen", "unconfirmed") or the numeric `age_verification_status`.
pub fn age_from_name(name: &str) -> u8 {
    match name.trim().to_ascii_lowercase().as_str() {
        "adult" => 1,
        "teen" => 2,
        "unconfirmed" | "unknown" => 3,
        _ => 0,
    }
}

fn age_from_wire<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => age_from_name(&s),
        serde_json::Value::Number(n) => match n.as_u64() {
            Some(1) => 3,
            Some(2) => 2,
            Some(3) => 1,
            _ => 0,
        },
        _ => 0,
    })
}

impl User {
    /// Discord does not let this account see adult content: a teen, or `nsfw_allowed` false. It cannot
    /// open age-restricted channels or unblur flagged media.
    pub fn age_blocked(&self) -> bool {
        matches!(self.age_group, 2 | 3) || self.nsfw_allowed == Some(false)
    }

    /// "Adult", "Teen" or "Unconfirmed"; None while the account does not tell.
    pub fn age_group_label(&self) -> Option<&'static str> {
        [None, Some("Adult"), Some("Teen"), Some("Unconfirmed")].get(usize::from(self.age_group)).copied().flatten()
    }

    /// Name shown in the UI when no guild nickname applies.
    pub fn display_name(&self) -> &str {
        match &self.global_name {
            Some(n) if !n.is_empty() => n,
            _ => &self.username,
        }
    }
}

/// Partial guild member as attached to messages / READY merged_members / member lists.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub user: Option<User>,
    pub nick: Option<String>,
    pub avatar: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub roles: Vec<Id>,
    /// ISO-8601 time the member joined the server (the verification gate's 10 minutes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<String>,
    /// ISO-8601 end of a timeout; a past time means the timeout has expired.
    pub communication_disabled_until: Option<String>,
    /// ISO-8601 start of this member's boost of the server (the booster gem), when they boost it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premium_since: Option<String>,
    /// Member flags; the automod-quarantine bits hide the guild tag (COSMETICS_NOTES §2).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "is_zero")]
    pub flags: u64,
    /// Per-guild cosmetics: win over the user's (§0.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_decoration_data: Option<Box<DecorationData>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collectibles: Option<Box<Collectibles>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name_styles: Option<Box<NameStyle>>,
}

impl Member {
    /// Timed out right now (only VIEW_CHANNEL and READ_MESSAGE_HISTORY remain).
    pub fn timed_out(&self) -> bool {
        // An unparsable time is ignored: the server still enforces the timeout.
        self.communication_disabled_until.as_deref().is_some_and(|t| {
            chrono::DateTime::parse_from_rfc3339(t).is_ok_and(|end| end > chrono::Utc::now())
        })
    }
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // nearly all items are members; boxing would add an allocation each
pub enum MemberListItem {
    /// Role id or "online"/"offline".
    Group { id: String, count: u32 },
    Member { member: Member, status: Presence },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    Online,
    Idle,
    Dnd,
    #[default]
    Offline,
}

#[derive(Clone, Debug)]
pub enum MemberListOp {
    Sync { range: (u32, u32), items: Vec<MemberListItem> },
    Insert { index: u32, item: MemberListItem },
    Update { index: u32, item: MemberListItem },
    Delete { index: u32 },
    Invalidate { range: (u32, u32) },
}

#[derive(Clone, Debug)]
pub struct MemberListUpdate {
    pub guild_id: Id,
    /// "everyone" or a hash identifying the list (shared by channels with equal visibility).
    pub list_id: String,
    pub member_count: u32,
    pub online_count: u32,
    pub ops: Vec<MemberListOp>,
    /// Complete current `(group id, count)` list; replaces the counts of `Group` items.
    pub groups: Vec<(String, u32)>,
}

/// READY `relationships[]` entry, RELATIONSHIP_ADD/UPDATE/REMOVE payload.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Relationship {
    /// The other user's id.
    pub id: Id,
    /// 1 friend, 2 blocked, 3 incoming request, 4 outgoing request, 5 implicit.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    #[serde(deserialize_with = "null_default")]
    pub user_ignored: bool,
    /// Full user (RELATIONSHIP_ADD; READY sends `user_id` and the user in `users[]`). The state
    /// moves it into `AppState::users`, so stored relationships have None here.
    pub user: Option<User>,
    /// My nickname for this friend.
    pub nickname: Option<String>,
    /// ISO-8601 start of the relationship.
    pub since: Option<String>,
    /// The short note that came with a friend request (at most 120 characters). The wire field
    /// is UNCONFIRMED (FEATURES_NOTES §2.3 names `note`); without it no note shows.
    pub note: Option<String>,
    /// Incoming request filed as spam (Pending tab: separate Spam section).
    #[serde(deserialize_with = "null_default")]
    pub is_spam_request: bool,
}

pub mod relationship_type {
    pub const FRIEND: u8 = 1;
    pub const BLOCKED: u8 = 2;
    pub const INCOMING: u8 = 3;
    pub const OUTGOING: u8 = 4;
}

/// One active violation of Account Standing (`GET /safety-hub/@me` `classifications`). The wire
/// fields are UNCONFIRMED: only a text and an optional end date are read, leniently.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Violation {
    pub description: String,
    /// ISO-8601 time the restriction ends.
    pub expires: Option<String>,
}

/// `GET /users/{id}/profile` (+ my note). Display rules: `bio()` / `pronouns()` /
/// `theme_colors()` / `banner()` prefer the guild profile's non-empty fields.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UserProfile {
    /// With `banner` / `accent_color`.
    pub user: User,
    #[serde(deserialize_with = "null_default")]
    pub user_profile: ProfileFields,
    /// Asked with `guild_id`: this guild's profile.
    pub guild_member_profile: Option<ProfileFields>,
    /// Their member object in that guild (nick, roles).
    pub guild_member: Option<Member>,
    #[serde(deserialize_with = "null_default")]
    pub badges: Vec<ProfileBadge>,
    #[serde(deserialize_with = "null_default")]
    pub guild_badges: Vec<ProfileBadge>,
    #[serde(deserialize_with = "null_default")]
    pub mutual_guilds: Vec<MutualGuild>,
    #[serde(deserialize_with = "null_default")]
    pub mutual_friends: Vec<User>,
    pub mutual_friends_count: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub connected_accounts: Vec<ConnectedAccount>,
    /// ISO-8601.
    pub premium_since: Option<String>,
    pub premium_guild_since: Option<String>,
    /// My note about them (`GET /users/@me/notes/{id}`, filled by the backend; None = no note).
    #[serde(skip)]
    pub note: Option<String>,
    /// Profile widgets: the game collection (COSMETICS_NOTES §11); their games come from
    /// `SocialCommand::FetchGames`.
    #[serde(deserialize_with = "null_default")]
    pub widgets: Vec<ProfileWidget>,
    /// Recently played games (the experiment's "Recently played games on profiles"). UNCONFIRMED:
    /// the endpoint and the field name are not captured from a live account; this reads
    /// `recent_games` / `recently_played_games` as a list of `{game_id | application_id}` and shows
    /// nothing while the profile carries neither.
    #[serde(deserialize_with = "null_default", alias = "recently_played_games")]
    pub recent_games: Vec<WidgetGame>,
}

impl UserProfile {
    /// The widgets, then the recent games as one more section (`recent_games`).
    pub fn game_widgets(&self) -> Vec<ProfileWidget> {
        let mut all = self.widgets.clone();
        let recent: Vec<WidgetGame> = self.recent_games.iter().filter(|g| !g.game_id.is_zero()).take(MAX_RECENT_GAMES).cloned().collect();
        if !recent.is_empty() {
            all.push(ProfileWidget { data: WidgetData { kind: "recent_games".into(), games: recent } });
        }
        all
    }
}

/// How many recent games a profile shows.
const MAX_RECENT_GAMES: usize = 10;

/// One `widgets[]` entry (§11).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProfileWidget {
    pub data: WidgetData,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct WidgetData {
    /// `favorite_games`, `current_games`, `played_games`, `want_to_play_games`, …
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub games: Vec<WidgetGame>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct WidgetGame {
    #[serde(alias = "application_id")]
    pub game_id: Id,
    pub comment: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub tags: Vec<String>,
}

/// `GET /games` entry.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Game {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub icon_hash: Option<String>,
    pub supplemental_game_data: Option<GameExtra>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GameExtra {
    /// Portrait 3:4 cover (shown only from a Discord media host).
    pub cover_image_url: Option<String>,
}

/// `user_profile.collectibles[]` (§5): `kind` 1 effect, 3 frame.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProfileCollectible {
    pub sku_id: Id,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u16,
    #[serde(deserialize_with = "expiry")]
    pub expires_at: Option<i64>,
}

/// Legacy `user_profile.profile_effect`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProfileEffectRef {
    pub id: Id,
    #[serde(deserialize_with = "expiry")]
    pub expires_at: Option<i64>,
}

/// `GET /collectibles-products/{sku}` (§12): what the client keeps of a product.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectibleProduct {
    pub sku_id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// 0 decoration, 1 effect, 2 nameplate, 3 frame, 1000 bundle, 2000 variants, 3000 external.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u16,
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<CollectibleItem>,
}

/// One product item; the fields of every kind side by side (§3-§6).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectibleItem {
    /// 0 decoration, 1 effect, 2 nameplate, 3 frame.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u16,
    pub sku_id: Id,
    /// Decoration / nameplate asset.
    pub asset: Option<String>,
    pub label: Option<String>,
    pub palette: Option<String>,
    // ----- effect (1)
    pub title: Option<String>,
    #[serde(rename = "reducedMotionSrc")]
    pub reduced_motion_src: Option<String>,
    #[serde(rename = "staticFrameSrc")]
    pub static_frame_src: Option<String>,
    #[serde(rename = "thumbnailPreviewSrc")]
    pub thumbnail_preview_src: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub effects: Vec<EffectLayer>,
    // ----- frame (3)
    pub inner_width: Option<f32>,
    pub overflow_top: Option<f32>,
    pub overflow_bottom: Option<f32>,
    pub overflow_horizontal: Option<f32>,
    #[serde(deserialize_with = "null_default")]
    pub layers: Vec<FrameLayer>,
}

/// A profile-effect layer (APNG; times in ms, geometry for a 450 px wide card).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectLayer {
    #[serde(deserialize_with = "null_default")]
    pub src: String,
    #[serde(rename = "loop", deserialize_with = "null_default")]
    pub looping: bool,
    pub width: Option<f32>,
    pub height: Option<f32>,
    #[serde(deserialize_with = "null_default")]
    pub duration: f32,
    #[serde(deserialize_with = "null_default")]
    pub start: f32,
    #[serde(rename = "loopDelay", deserialize_with = "null_default")]
    pub loop_delay: f32,
    #[serde(deserialize_with = "null_default")]
    pub position: EffectPos,
    #[serde(rename = "zIndex", deserialize_with = "null_default")]
    pub z_index: i32,
    #[serde(rename = "randomizedSources", deserialize_with = "null_default")]
    pub randomized_sources: Vec<EffectSrc>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectPos {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectSrc {
    #[serde(deserialize_with = "null_default")]
    pub src: String,
}

/// A profile-frame layer (§6). `kind` / `order` / `anchor` arrive as strings or ints; stored as
/// the int (declaration order: staple 0 / rail 1 / border 2, front 0 / back 1, top 0 / bottom 1 /
/// center 2).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameLayer {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(rename = "type", deserialize_with = "frame_enum")]
    pub kind: u8,
    #[serde(deserialize_with = "frame_enum")]
    pub order: u8,
    #[serde(deserialize_with = "frame_enum")]
    pub anchor: u8,
    #[serde(deserialize_with = "null_default")]
    pub responsive: bool,
}

fn frame_enum<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Number(n) => n.as_u64().unwrap_or(0) as u8,
        serde_json::Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "rail" | "back" | "bottom" => 1,
            "border" | "center" => 2,
            _ => 0,
        },
        _ => 0,
    })
}

/// `user_profile` / `guild_member_profile`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProfileFields {
    /// ≤ 300 chars, markdown.
    pub bio: Option<String>,
    /// ≤ 40 chars.
    pub pronouns: Option<String>,
    /// Banner hash (user: `banners/{user}/{hash}`, guild: `guilds/{g}/users/{user}/banners/{hash}`).
    pub banner: Option<String>,
    pub accent_color: Option<u32>,
    /// `[primary, accent]` as 0xRRGGBB.
    pub theme_colors: Option<Vec<u32>>,
    /// Legacy profile effect; `collectibles` is the newer shape (COSMETICS_NOTES §5).
    pub profile_effect: Option<ProfileEffectRef>,
    #[serde(deserialize_with = "null_default")]
    pub collectibles: Vec<ProfileCollectible>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProfileBadge {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    /// `https://cdn.discordapp.com/badge-icons/{icon}.png`.
    #[serde(deserialize_with = "null_default")]
    pub icon: String,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MutualGuild {
    pub id: Id,
    pub nick: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ConnectedAccount {
    /// `github`, `steam`, `spotify`, …
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub verified: bool,
    // ----- my own list (`GET /users/@me/connections`); absent on profiles.
    /// 1 = shown on my profile.
    pub visibility: Option<u8>,
    pub show_activity: Option<bool>,
    /// 1 = the account's details show on my profile, 0 = only the verified mark (own list only).
    pub metadata_visibility: Option<u8>,
    /// What the service reports about the account (follower count, repositories, ...); an empty
    /// or missing object means there are no details to show or hide.
    pub metadata: Option<serde_json::Map<String, serde_json::Value>>,
}

impl ConnectedAccount {
    /// Whether "Display details on profile" has something to switch: the wire says details are
    /// shown or hidden, and the service sent some.
    pub fn has_details(&self) -> bool {
        self.metadata_visibility.is_some() && self.metadata.as_ref().is_some_and(|m| !m.is_empty())
    }
}

impl UserProfile {
    /// SKU of the shown profile effect (`kind` 1) or frame (3): the guild profile's first, unexpired.
    pub fn collectible_sku(&self, kind: u16, now_s: i64) -> Option<Id> {
        let live = |e: Option<i64>| e.is_none_or(|t| t > now_s);
        let pick = |p: &ProfileFields| {
            let new = p.collectibles.iter().find(|c| c.kind == kind && live(c.expires_at) && !c.sku_id.is_zero()).map(|c| c.sku_id);
            new.or_else(|| p.profile_effect.as_ref().filter(|e| kind == 1 && live(e.expires_at) && !e.id.is_zero()).map(|e| e.id))
        };
        self.guild_member_profile.as_ref().and_then(pick).or_else(|| pick(&self.user_profile))
    }
    fn field<'a, T: ?Sized>(&'a self, get: impl Fn(&'a ProfileFields) -> Option<&'a T>, empty: impl Fn(&T) -> bool) -> Option<&'a T> {
        let guild = self.guild_member_profile.as_ref().and_then(&get).filter(|v| !empty(v));
        guild.or_else(|| get(&self.user_profile).filter(|v| !empty(v)))
    }

    pub fn bio(&self) -> Option<&str> {
        self.field(|p| p.bio.as_deref(), str::is_empty)
    }

    pub fn pronouns(&self) -> Option<&str> {
        self.field(|p| p.pronouns.as_deref(), str::is_empty)
    }

    /// `(primary, accent)`.
    pub fn theme_colors(&self) -> Option<(u32, u32)> {
        match self.field(|p| p.theme_colors.as_deref(), |c: &[u32]| c.len() < 2)? {
            [a, b, ..] => Some((*a, *b)),
            _ => None,
        }
    }

    /// Banner hash and whether it is the guild one: guild banner, else user banner. None = use
    /// `user.accent_color` (then the avatar's colour).
    pub fn banner(&self) -> Option<(&str, bool)> {
        let guild = self.guild_member_profile.as_ref().and_then(|p| p.banner.as_deref()).filter(|b| !b.is_empty());
        if let Some(b) = guild {
            return Some((b, true));
        }
        let user = self.user_profile.banner.as_deref().or(self.user.banner.as_deref());
        user.filter(|b| !b.is_empty()).map(|b| (b, false))
    }
}

impl Relationship {
    /// "Blocked or ignored": the user's messages neither notify nor count as unread.
    pub fn hides_author(&self) -> bool {
        self.kind == 2 || self.user_ignored
    }
}

/// A status I can choose (op 3). Others see `Invisible` as offline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserStatus {
    #[default]
    Online,
    Idle,
    Dnd,
    Invisible,
}

impl UserStatus {
    /// Wire value for op 3 and the user settings.
    pub fn as_str(self) -> &'static str {
        match self {
            UserStatus::Online => "online",
            UserStatus::Idle => "idle",
            UserStatus::Dnd => "dnd",
            UserStatus::Invisible => "invisible",
        }
    }

    /// Wire value -> status; `offline`/`unknown`/anything else -> None.
    pub fn parse(s: &str) -> Option<Self> {
        [UserStatus::Online, UserStatus::Idle, UserStatus::Dnd, UserStatus::Invisible].into_iter().find(|v| v.as_str() == s)
    }

    /// Status-dot class for my own status (others see invisible as offline).
    pub fn presence(self) -> Presence {
        match self {
            UserStatus::Online => Presence::Online,
            UserStatus::Idle => Presence::Idle,
            UserStatus::Dnd => Presence::Dnd,
            UserStatus::Invisible => Presence::Offline,
        }
    }
}

/// Someone's presence as the UI shows it. Users without an entry in
/// `AppState::chat.presences` are offline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserPresence {
    pub status: Presence,
    /// Online only on a phone (`client_status` has `mobile` and nothing else): phone glyph.
    pub mobile: bool,
    /// `client_status` platforms as bits (`plugins::people::platform`: desktop, mobile, web,
    /// embedded, vr); 0 = unknown. Read by the PlatformIndicators plugin.
    pub platforms: u8,
    /// Activity type 4 ("Custom Status").
    pub custom_status: Option<CustomStatus>,
    /// First activity that is not a custom status (types 0-3, 5).
    pub activity: Option<Activity>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomStatus {
    /// At most 128 chars.
    pub text: Option<String>,
    pub emoji: Option<Emoji>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    /// 0 playing, 1 streaming, 2 listening, 3 watching, 5 competing.
    pub kind: u8,
    pub name: String,
    /// Boxed: every presence carries an `Option<Activity>`, most without rich presence.
    pub rich: Option<Box<RichPresence>>,
}

/// The optional parts of an activity (rich presence).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichPresence {
    pub details: Option<String>,
    pub state: Option<String>,
    /// `timestamps.start`, Unix ms.
    pub start: Option<u64>,
    pub application_id: Option<Id>,
    /// `assets.large_image` / `small_image`: an app-asset id or `mp:<media proxy path>`.
    pub large_image: Option<String>,
    /// Hover text of the large image (Spotify: the album).
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    /// `timestamps.end`, Unix ms (Spotify: when the song ends).
    pub end: Option<u64>,
    /// Spotify track id (`sync_id`).
    pub sync_id: Option<String>,
    /// Stream URL (type 1).
    pub url: Option<String>,
    /// `party.size`: [current, max].
    pub party: Option<[u32; 2]>,
    /// Custom button labels (≤ 2). Others' URLs are fetched on a click (`activity::button_url`).
    pub buttons: Vec<String>,
    /// The URLs of `buttons` when known here (my own presence).
    pub button_urls: Vec<String>,
    /// The presence session the activity belongs to (the metadata endpoint's path).
    pub session_id: Option<String>,
    /// `party.id` (≤ 128 chars): what Ask to Join names.
    pub party_id: Option<String>,
    /// `flags`: `JOIN`, `PARTY_PRIVACY_FRIENDS`, `PARTY_PRIVACY_VOICE_CHANNEL`, …
    pub flags: u32,
}

impl RichPresence {
    pub const JOIN: u32 = 1 << 1;
    pub const PARTY_PRIVACY_FRIENDS: u32 = 1 << 6;
    pub const PARTY_PRIVACY_VOICE_CHANNEL: u32 = 1 << 7;
}

impl Activity {
    /// "Playing", "Listening to", … for activity type `kind`.
    pub fn verb(kind: u8) -> &'static str {
        match kind {
            1 => "Live on",
            2 => "Listening to",
            3 => "Watching",
            5 => "Competing in",
            _ => "Playing",
        }
    }

    /// The member-list line: "Playing X", "Listening to X", …
    pub fn label(&self) -> String {
        format!("{} {}", Self::verb(self.kind), self.name)
    }

    /// "for 12 min" / "for 2 h 5 min" / "for 3 d" since `timestamps.start`; None without one
    /// (or one in the future).
    pub fn elapsed(&self, now_ms: u64) -> Option<String> {
        let mins = now_ms.checked_sub(self.rich.as_ref()?.start?)? / 60_000;
        Some(match (mins / 1440, mins / 60 % 24, mins % 60) {
            (0, 0, m) => format!("for {m} min"),
            (0, h, 0) => format!("for {h} h"),
            (0, h, m) => format!("for {h} h {m} min"),
            (d, _, _) => format!("for {d} d"),
        })
    }

    /// Card heading: "Playing", "Listening to Spotify", "Live on Twitch", "Watching", …
    pub fn heading(&self) -> String {
        match self.kind {
            1 | 2 => self.label(),
            k => Self::verb(k).to_owned(),
        }
    }

    /// A Spotify song (album art, progress, "Play on Spotify").
    pub fn is_spotify(&self) -> bool {
        self.kind == 2 && (self.name == "Spotify" || self.rich.as_ref().and_then(|r| r.large_image.as_deref()).is_some_and(|i| i.starts_with("spotify:")))
    }

    /// `open.spotify.com` link of the song; its id comes from other users, so it must be a plain
    /// base62 track id.
    pub fn spotify_track_url(&self) -> Option<String> {
        let id = self.rich.as_ref()?.sync_id.as_deref().filter(|_| self.is_spotify())?;
        (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| format!("https://open.spotify.com/track/{id}"))
    }

    /// The stream's page (type 1) when it is an https Twitch or YouTube link: it comes from other
    /// users and opens in the browser on a click.
    pub fn stream_url(&self) -> Option<&str> {
        let url = self.rich.as_ref()?.url.as_deref().filter(|_| self.kind == 1)?;
        let u = reqwest::Url::parse(url).ok()?;
        let host = u.host_str()?;
        let known = ["twitch.tv", "www.twitch.tv", "m.twitch.tv", "youtube.com", "www.youtube.com", "m.youtube.com"].contains(&host);
        (u.scheme() == "https" && u.port().is_none() && u.username().is_empty() && known).then_some(url)
    }

    /// "Join" when the party lets me in (a friend, or in the same voice channel), else "Ask to
    /// Join"; None when the game cannot be joined.
    pub fn join_label(&self, friend: bool, same_voice: bool) -> Option<&'static str> {
        let f = self.rich.as_ref()?.flags;
        let open = (f & RichPresence::PARTY_PRIVACY_FRIENDS != 0 && friend) || (f & RichPresence::PARTY_PRIVACY_VOICE_CHANNEL != 0 && same_voice);
        (f & RichPresence::JOIN != 0).then_some(if open { "Join" } else { "Ask to Join" })
    }

    /// (played, length) in ms of a song with start and end times.
    pub fn progress(&self, now_ms: u64) -> Option<(u64, u64)> {
        let r = self.rich.as_ref()?;
        let total = r.end?.checked_sub(r.start?).filter(|&t| t > 0)?;
        Some((now_ms.saturating_sub(r.start?).min(total), total))
    }
}

/// "4:07" / "1:02:33": a song position or a running timer.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// One server-bar entry of the settings proto (`guild_folders`, field 14.1): a folder (`id`
/// Some) or a single positioned guild (`id` None, one guild id).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildFolder {
    /// Proto `Int64Value` (14.1.2); new folders get a random unused u32.
    pub id: Option<i64>,
    /// 14.1.3; None = the UI joins the guild names with ", ".
    pub name: Option<String>,
    /// 0xRRGGBB (14.1.4, `UInt64Value`).
    pub color: Option<u32>,
    /// 14.1.1 (`repeated fixed64`). May name guilds I left: skip unknown ids.
    pub guild_ids: Vec<Id>,
}

/// Settings-proto field 11 (`status`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusSettings {
    /// 11.1; None = not set.
    pub status: Option<UserStatus>,
    /// 11.2: text (11.2.1) and emoji (id 11.2.2 / name 11.2.3).
    pub custom_status: Option<CustomStatus>,
    /// 11.2.4 `expires_at_ms` (unix ms); None = never.
    pub custom_status_expires_at_ms: Option<u64>,
}

/// The part of `PreloadedUserSettings` the client reads (READY `user_settings_proto`,
/// USER_SETTINGS_PROTO_UPDATE type 1). `None` = that top-level field was absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserSettingsProto {
    pub status: Option<StatusSettings>,
    pub guild_folders: Option<Vec<GuildFolder>>,
    /// Every top-level field's bytes (merged), for the Settings pages' other options
    /// (`api::settings_proto::read_varint`, docs/SETTINGS_NOTES.md).
    pub raw: std::collections::BTreeMap<u32, Vec<u8>>,
}

/// `GET /auth/sessions` entry (Settings → Devices).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AuthSession {
    #[serde(deserialize_with = "null_default")]
    pub id_hash: String,
    /// ISO 8601.
    pub approx_last_used_time: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub client_info: SessionClientInfo,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SessionClientInfo {
    pub os: Option<String>,
    pub platform: Option<String>,
    pub location: Option<String>,
}

/// `GET /oauth2/tokens` entry (Settings → Authorized Apps).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AuthorizedApp {
    /// The token id (`DELETE /oauth2/tokens/{id}`).
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub scopes: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub application: OAuthApplication,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct OAuthApplication {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub icon: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
}

/// `GET /users/@me/consent` (Settings → Data & Privacy).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Consents {
    #[serde(deserialize_with = "null_default")]
    pub usage_statistics: Consent,
    #[serde(deserialize_with = "null_default")]
    pub personalization: Consent,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Consent {
    pub consented: bool,
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_age_group_reads_from_the_wire_and_names_itself() {
        let user = |json: &str| serde_json::from_str::<super::User>(json).unwrap();
        assert_eq!(user(r#"{"id":"1","age_group":"teen"}"#).age_group_label(), Some("Teen"));
        assert_eq!(user(r#"{"id":"1","age_group":" Adult "}"#).age_group_label(), Some("Adult"));
        assert_eq!(user(r#"{"id":"1","age_group":"unknown"}"#).age_group_label(), Some("Unconfirmed"));
        assert_eq!(user(r#"{"id":"1","age_group":"x"}"#).age_group_label(), None);
        assert_eq!(user(r#"{"id":"1"}"#).age_group_label(), None, "no field, no row");
        assert_eq!(user(r#"{"id":"1","age_verification_status":3}"#).age_group_label(), Some("Adult"));
        assert_eq!(user(r#"{"id":"1","age_verification_status":2}"#).age_group_label(), Some("Teen"));
        assert_eq!(user(r#"{"id":"1","age_verification_status":1}"#).age_group_label(), Some("Unconfirmed"));
        assert_eq!(user(r#"{"id":"1","age_verification_status":null}"#).age_group_label(), None);
        let json = serde_json::to_string(&user(r#"{"id":"1","age_group":"teen"}"#)).unwrap();
        assert!(!json.contains("age"), "personal data never reaches the cache");
    }

    use super::*;

    #[test]
    fn member_timeout_only_in_future() {
        let m = |t: Option<&str>| Member { communication_disabled_until: t.map(Into::into), ..Default::default() };
        assert!(m(Some("2999-01-01T00:00:00.000000+00:00")).timed_out());
        assert!(!m(Some("2020-01-01T00:00:00+00:00")).timed_out());
        assert!(!m(Some("garbage")).timed_out());
        assert!(!m(None).timed_out());
        let wire: Member = serde_json::from_str(r#"{"roles":[],"communication_disabled_until":null}"#).unwrap();
        assert!(!wire.timed_out());
    }

    #[test]
    fn relationship_blocked_or_ignored() {
        let r = |json: &str| serde_json::from_str::<Relationship>(json).unwrap();
        assert!(r(r#"{"id":"2","type":2,"user_id":"2","nickname":null}"#).hides_author());
        assert!(r(r#"{"id":"3","type":1,"user_ignored":true}"#).hides_author());
        let friend = r(r#"{"id":"4","type":1,"user_ignored":false,"user":{"id":"4"}}"#);
        assert!(!friend.hides_author());
        assert_eq!(friend.id, Id(4));
    }

    #[test]
    fn cosmetics_parse_and_round_trip() {
        let u: User = serde_json::from_str(
            r#"{"id":"1","public_flags":64,"clan":null,
            "primary_guild":{"identity_guild_id":"80351110224678913","identity_enabled":true,"tag":"MEOW","badge":"7d17"},
            "avatar_decoration_data":{"sku_id":"1144058844004233369","asset":"a_fed4","expires_at":null},
            "collectibles":{"nameplate":{"asset":"nameplates/nameplatetest/angel/","palette":"bubble_gum","label":"x","sku_id":"1344802364934062152","expires_at":1700000000}},
            "display_name_styles":{"font_id":12,"effect_id":2,"colors":[2797222,16762000]}}"#,
        )
        .unwrap();
        assert_eq!(u.public_flags, 64);
        assert_eq!(u.primary_guild.as_ref().unwrap().tag.as_deref(), Some("MEOW"));
        assert_eq!(u.avatar_decoration_data.as_ref().unwrap().asset, "a_fed4");
        let np = u.collectibles.as_ref().unwrap().nameplate.as_ref().unwrap();
        assert_eq!((np.palette.as_deref(), np.expires_at), (Some("bubble_gum"), Some(1_700_000_000)));
        assert_eq!(u.display_name_styles.as_ref().unwrap().colors, [2797222, 16762000]);
        // Snapshot round trip keeps them; users without any stay small.
        let back: User = serde_json::from_str(&serde_json::to_string(&u).unwrap()).unwrap();
        assert_eq!((back.primary_guild, back.collectibles), (u.primary_guild, u.collectibles));
        assert!(!serde_json::to_string(&User::default()).unwrap().contains("primary_guild"));
        let m: Member = serde_json::from_str(r#"{"roles":[],"flags":1024,"avatar_decoration_data":null,"display_name_styles":{"font_id":3,"effect_id":1,"colors":null}}"#).unwrap();
        assert_eq!((m.flags, m.display_name_styles.unwrap().colors.len()), (1024, 0));
    }

    #[test]
    fn recent_games_join_the_widgets_when_the_profile_has_them() {
        let none: UserProfile = serde_json::from_str(r#"{"user":{"id":"1"},"recent_games":null}"#).unwrap();
        assert!(none.game_widgets().is_empty(), "nothing is shown without the field");
        let p: UserProfile = serde_json::from_str(
            r#"{"user":{"id":"1"},"widgets":[{"data":{"type":"favorite_games","games":[{"game_id":"42"}]}}],
               "recently_played_games":[{"application_id":"7"},{"game_id":"8"},{"game_id":"0"}]}"#,
        )
        .unwrap();
        let w = p.game_widgets();
        assert_eq!(w.iter().map(|w| w.data.kind.as_str()).collect::<Vec<_>>(), ["favorite_games", "recent_games"]);
        assert_eq!(w[1].data.games.iter().map(|g| g.game_id).collect::<Vec<_>>(), [Id(7), Id(8)], "the empty id is dropped");
        let many: UserProfile = serde_json::from_value(serde_json::json!({"recent_games": (1..=20).map(|i| serde_json::json!({"game_id": i.to_string()})).collect::<Vec<_>>()})).unwrap();
        assert_eq!(many.game_widgets()[0].data.games.len(), MAX_RECENT_GAMES);
    }

    #[test]
    fn profile_collectibles_widgets_and_products() {
        let p: UserProfile = serde_json::from_str(
            r#"{"user":{"id":"1"},"user_profile":{"profile_effect":{"id":"5","expires_at":null},
              "collectibles":[{"sku_id":"7","type":3,"expires_at":"2001-01-01T00:00:00Z"},{"sku_id":"8","type":1,"expires_at":4102444800000}]},
            "guild_member_profile":null,
            "widgets":[{"id":"9","data":{"type":"favorite_games","games":[{"game_id":"42","comment":"Best","tags":["expert"]}]}}],
            "connected_accounts":[{"type":"github","id":"1","name":"ferris","verified":true}]}"#,
        )
        .unwrap();
        let now = 1_800_000_000;
        assert_eq!(p.collectible_sku(1, now), Some(Id(8)), "new shape first; ms expiry in 2100");
        assert_eq!(p.collectible_sku(3, now), None, "expired frame");
        assert_eq!(p.widgets[0].data.games[0].game_id, Id(42));
        let legacy: UserProfile = serde_json::from_str(r#"{"user_profile":{"profile_effect":{"id":"5"}}}"#).unwrap();
        assert_eq!(legacy.collectible_sku(1, now), Some(Id(5)));
        let prod: CollectibleProduct = serde_json::from_str(
            r#"{"sku_id":"3","name":"Frame","type":3,"items":[{"type":3,"sku_id":"3","inner_width":1200,"overflow_top":304,
              "layers":[{"id":"a","type":"staple","order":"back","anchor":2,"responsive":false}]},
              {"type":1,"sku_id":"4","reducedMotionSrc":"x/r.png","effects":[{"src":"x/i.png","loop":true,"width":450,"height":880,
               "duration":2880,"start":0,"loopDelay":0,"position":{"x":1,"y":2},"zIndex":100,"randomizedSources":[]}]}]}"#,
        )
        .unwrap();
        let l = &prod.items[0].layers[0];
        assert_eq!((l.kind, l.order, l.anchor), (0, 1, 2));
        let e = &prod.items[1].effects[0];
        assert!(e.looping && e.z_index == 100 && e.position.y == 2.0 && prod.items[1].reduced_motion_src.is_some());
    }
}
