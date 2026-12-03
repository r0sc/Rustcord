//! Guilds, roles, emoji, read states and notification settings, server profile and invites.

use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Role {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// 0 = no color.
    #[serde(deserialize_with = "null_default")]
    pub color: u32,
    #[serde(deserialize_with = "null_default")]
    pub position: i32,
    pub permissions: Perms,
    #[serde(deserialize_with = "null_default")]
    pub hoist: bool,
    /// Anyone may @mention it (otherwise only with MENTION_EVERYONE).
    #[serde(deserialize_with = "null_default")]
    pub mentionable: bool,
    /// Role icon image hash (`role-icons/{id}/{hash}`); servers with the `ROLE_ICONS` feature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Role icon as a unicode emoji, instead of an image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unicode_emoji: Option<String>,
    /// The enhanced style (`colors`): the primary colour is `color`; gradient and holographic
    /// roles add a second and third.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<RoleColors>,
    /// Managed roles and linked roles carry `tags`.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient_tags")]
    pub tags: Option<RoleTags>,
    /// Managed by an app, an integration or Server Boosts: it can't be given by hand, taken
    /// away or deleted (its permissions can still be edited).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub managed: bool,
}

/// `tags` of a role: the part the UI reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleTags {
    /// A linked role (server connections): the key exists with a null value, so only its presence counts.
    #[serde(deserialize_with = "is_present", skip_serializing_if = "std::ops::Not::not")]
    pub guild_connections: bool,
}

/// Whether the field is there at all, null or not.
fn is_present<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(d).map(|_| true)
}

/// A `tags` of the wrong shape is none rather than a failed guild.
fn lenient_tags<'de, D: Deserializer<'de>>(d: D) -> Result<Option<RoleTags>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).ok())
}

/// A role's `colors` object after the primary colour; null or absent colours are `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleColors {
    pub secondary_color: Option<u32>,
    pub tertiary_color: Option<u32>,
}

impl RoleColors {
    /// The holographic style: three fixed colours, the primary one included.
    pub const HOLOGRAPHIC: [u32; 3] = [11_127_295, 16_759_788, 16_761_760];
}

impl Role {
    /// A linked role: members get it by connecting accounts that pass the server's checks.
    pub fn linked(&self) -> bool {
        self.tags.is_some_and(|t| t.guild_connections)
    }

    /// The colours after the primary one; both `None` for a solid role.
    pub fn extra_colors(&self) -> [Option<u32>; 2] {
        self.colors.map_or([None; 2], |c| [c.secondary_color, c.tertiary_color])
    }
}

/// Custom (id = Some) or unicode (id = None, name = the emoji) emoji.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Emoji {
    pub id: Option<Id>,
    pub name: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub animated: bool,
}

/// Normalized guild (gateway/ converts both READY guild shapes into this).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Guild {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub icon: Option<String>,
    pub owner_id: Id,
    #[serde(deserialize_with = "null_default")]
    pub roles: Vec<Role>,
    #[serde(deserialize_with = "null_default")]
    pub emojis: Vec<CustomEmoji>,
    /// The server's custom stickers (GUILD_CREATE, GUILD_STICKERS_UPDATE).
    #[serde(deserialize_with = "null_default")]
    pub stickers: Vec<Sticker>,
    /// Present in READY/GUILD_CREATE and in the disk cache. The state keeps channels in
    /// `AppState::channels` and leaves this empty at runtime.
    #[serde(deserialize_with = "null_default")]
    pub channels: Vec<Channel>,
    /// 0 = all messages, 1 = only mentions.
    #[serde(deserialize_with = "null_default")]
    pub default_message_notifications: u8,
    #[serde(deserialize_with = "null_default")]
    pub unavailable: bool,
    /// Boost tier 0-3 (upload limit: 50 MiB at 2, 100 MiB at 3).
    #[serde(deserialize_with = "null_default")]
    pub premium_tier: u8,
    /// Only the features the UI reads (gateway/normalize.rs keeps VERIFIED / PARTNERED).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// Boosts (tooltip "Boost level 2, 9 boosts").
    #[serde(deserialize_with = "null_default")]
    pub premium_subscription_count: u32,
    /// The server shows its boost progress bar above the channel list (Overview switch).
    #[serde(deserialize_with = "null_default")]
    pub premium_progress_bar_enabled: bool,
    /// 1 = moderation needs 2FA (`AppState::guild_permissions` drops the elevated bits).
    #[serde(deserialize_with = "null_default")]
    pub mfa_level: u8,
    /// 0 none, 1 low (verified email) to 4 highest (verified phone): `model::gate`.
    #[serde(deserialize_with = "null_default")]
    pub verification_level: u8,
    /// The community's rules channel (its icon is `Icon::Rules`).
    pub rules_channel_id: Option<Id>,
    /// 0 default, 1 explicit, 2 safe, 3 age-restricted (`Guild::age_restricted`).
    #[serde(deserialize_with = "null_default")]
    pub nsfw_level: u8,
    /// Who is in voice (GUILD_CREATE; READY_SUPPLEMENTAL arrives as `VoiceStateUpdate`s).
    /// Runtime-only like `channels`: the state moves them into `AppState::voice_states`, and
    /// they are never written to the disk cache.
    #[serde(deserialize_with = "null_default", skip_serializing)]
    pub voice_states: Vec<VoiceState>,
    /// Server banner hash (`banners/{g}/{hash}`) from READY, GUILD_CREATE and GUILD_UPDATE; None
    /// = none. The channel list draws it for every member (the wire field is live-only).
    pub banner: Option<String>,
}

impl Guild {
    /// An 18+ server: its channels are behind the age gate like an age-restricted channel
    /// (Discord's explicit and age-restricted levels).
    pub fn age_restricted(&self) -> bool {
        matches!(self.nsfw_level, 1 | 3)
    }
}

/// What `GET /guilds/{g}` adds to the cached guild: the server settings pages read it when they
/// open (the gateway guild is cut down to what the rest of the UI reads).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct GuildConfig {
    /// Inactive (AFK) voice channel and its timeout in seconds (60, 300, 900, 1800, 3600).
    pub afk_channel_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    pub afk_timeout: u32,
    /// The channel for join and boost messages.
    pub system_channel_id: Option<Id>,
    /// `SystemChannelFlags`: each bit SUPPRESSES one kind of system message.
    #[serde(deserialize_with = "null_default")]
    pub system_channel_flags: u64,
    /// The boost progress bar above the channel list.
    #[serde(deserialize_with = "null_default")]
    pub premium_progress_bar_enabled: bool,
    /// 0 none, 1 low, 2 medium, 3 high, 4 highest.
    #[serde(deserialize_with = "null_default")]
    pub verification_level: u8,
    /// 0 off, 1 members without roles, 2 all members.
    #[serde(deserialize_with = "null_default")]
    pub explicit_content_filter: u8,
    /// Every feature of the server (the cached guild keeps only the few the UI draws).
    #[serde(deserialize_with = "null_default")]
    pub features: Vec<String>,
    /// Paused invites and DMs and the alerts of a raid or DM spam (moderators only get it).
    pub incidents_data: Option<Incidents>,
    /// The channel Discord's raid alerts go to.
    pub safety_alerts_channel_id: Option<Id>,
    /// Server banner hash (`banners/{g}/{hash}`), None = no banner.
    pub banner: Option<String>,
    /// Invite background hash (`splashes/{g}/{hash}`), None = none.
    pub splash: Option<String>,
}

/// Server banners by server (hash, None = no banner). The gateway guild does not carry the
/// banner, so the server settings page, which reads `GET /guilds/{g}`, leaves it here for the
/// channel list (kept for this run only).
static BANNERS: std::sync::Mutex<Vec<(Id, Option<String>)>> = std::sync::Mutex::new(Vec::new());

pub fn remember_banner(guild_id: Id, hash: Option<String>) {
    let Ok(mut all) = BANNERS.lock() else { return };
    match all.iter_mut().find(|b| b.0 == guild_id) {
        Some(b) if b.1 != hash => b.1 = hash,
        Some(_) => {}
        None => all.push((guild_id, hash)),
    }
}

/// What the server settings last read for this server, if they did: `Some(None)` = removed.
pub fn banner_read(guild_id: Id) -> Option<Option<String>> {
    Some(BANNERS.lock().ok()?.iter().find(|b| b.0 == guild_id)?.1.clone())
}

/// A GUILD_UPDATE carries the banner itself: what the settings page read is outdated.
pub fn forget_banner(guild_id: Id) {
    if let Ok(mut all) = BANNERS.lock() {
        all.retain(|b| b.0 != guild_id);
    }
}

/// `incidents_data` of a guild: when each pause ends and when Discord last saw a raid or DM
/// spam. All ISO-8601, None = never.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Incidents {
    pub invites_disabled_until: Option<String>,
    pub dms_disabled_until: Option<String>,
    pub dm_spam_detected_at: Option<String>,
    pub raid_detected_at: Option<String>,
}

impl Incidents {
    /// The end of a pause that is still running at `now`.
    pub fn running(until: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Option<&str> {
        until.filter(|t| super::event::parse_time(t).is_some_and(|t| t > now))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomEmoji {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub animated: bool,
    #[serde(deserialize_with = "null_default")]
    pub available: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadState {
    /// Channel id.
    pub id: Id,
    pub last_message_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    pub mention_count: u32,
    /// 0 = channel read state; others (guild events, notification center) are ignored.
    #[serde(deserialize_with = "null_default")]
    pub read_state_type: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MuteConfig {
    pub end_time: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelOverride {
    pub channel_id: Id,
    #[serde(deserialize_with = "null_default")]
    pub muted: bool,
    pub mute_config: Option<MuteConfig>,
    /// 0 all, 1 only mentions, 2 nothing, 3 inherit.
    #[serde(deserialize_with = "message_notifications_default")]
    pub message_notifications: u8,
}

/// One entry of `user_guild_settings`; `guild_id == None` is the DM/"@me" entry.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "GuildSettingsWire")]
pub struct GuildSettings {
    pub guild_id: Option<Id>,
    pub muted: bool,
    pub mute_config: Option<MuteConfig>,
    /// 0 all, 1 only mentions, 2 nothing, 3 inherit guild default.
    pub message_notifications: u8,
    pub suppress_everyone: bool,
    pub suppress_roles: bool,
    /// "Suppress highlights": `notify_highlights` 1 (disabled); 0 and 2 leave them on (live-only
    /// values: the wire numbers are unconfirmed offline).
    pub suppress_highlights: bool,
    /// "Mute new events" (`mute_scheduled_events`).
    pub mute_new_events: bool,
    /// Mobile push notifications; on unless the saved settings say off (`flags` of the other
    /// clients are not read).
    pub mobile_push: bool,
    pub channel_overrides: Vec<ChannelOverride>,
    /// "Hide muted channels", kept with the account.
    pub hide_muted_channels: bool,
    /// Categories folded shut: the `collapsed` flag of the channel overrides, kept with the
    /// account (the cache keeps this list, not the flags).
    pub collapsed_channels: Vec<Id>,
}

/// The wire shape of `GuildSettings`: `collapsed` sits on each channel override there.
#[derive(Deserialize, Default)]
#[serde(default)]
struct GuildSettingsWire {
    guild_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    muted: bool,
    mute_config: Option<MuteConfig>,
    #[serde(deserialize_with = "message_notifications_default")]
    message_notifications: u8,
    #[serde(deserialize_with = "null_default")]
    suppress_everyone: bool,
    #[serde(deserialize_with = "null_default")]
    suppress_roles: bool,
    notify_highlights: Option<u8>,
    #[serde(deserialize_with = "null_default")]
    mute_scheduled_events: bool,
    mobile_push: Option<bool>,
    suppress_highlights: Option<bool>,
    mute_new_events: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    channel_overrides: Vec<OverrideWire>,
    #[serde(deserialize_with = "null_default")]
    hide_muted_channels: bool,
    #[serde(deserialize_with = "null_default")]
    collapsed_channels: Vec<Id>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OverrideWire {
    #[serde(flatten)]
    base: ChannelOverride,
    #[serde(deserialize_with = "null_default")]
    collapsed: bool,
}

impl From<GuildSettingsWire> for GuildSettings {
    fn from(w: GuildSettingsWire) -> Self {
        let mut collapsed_channels = w.collapsed_channels;
        collapsed_channels.extend(w.channel_overrides.iter().filter(|o| o.collapsed).map(|o| o.base.channel_id));
        Self {
            guild_id: w.guild_id,
            muted: w.muted,
            mute_config: w.mute_config,
            message_notifications: w.message_notifications,
            suppress_everyone: w.suppress_everyone,
            suppress_roles: w.suppress_roles,
            // The cache writes the field names above; Discord's own names read from the gateway.
            suppress_highlights: w.suppress_highlights.unwrap_or(w.notify_highlights == Some(1)),
            mute_new_events: w.mute_new_events.unwrap_or(w.mute_scheduled_events),
            mobile_push: w.mobile_push.unwrap_or(true),
            channel_overrides: w.channel_overrides.into_iter().map(|o| o.base).collect(),
            hide_muted_channels: w.hide_muted_channels,
            collapsed_channels,
        }
    }
}

fn message_notifications_default<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(Option::<u8>::deserialize(d)?.unwrap_or(3))
}

/// `GET /guilds/{g}/profile`: what the server tag card shows (docs/GUILD_CARD_NOTES.md) and what
/// the Server profile, Server tag and Access pages edit (one read per page open).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct GuildProfile {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub icon_hash: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub member_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub online_count: u32,
    pub description: Option<String>,
    /// "#rrggbb".
    pub brand_color_primary: Option<String>,
    pub tag: Option<String>,
    /// The tag badge's colours ("#rrggbb"); `badge_hash` is the badge Discord drew from them
    /// (`clan-badges/{g}/{hash}.png`).
    pub badge_color_primary: Option<String>,
    pub badge_color_secondary: Option<String>,
    pub badge_hash: Option<String>,
    /// The games the profile lists (application ids).
    #[serde(deserialize_with = "null_default")]
    pub game_application_ids: Vec<Id>,
    #[serde(deserialize_with = "null_default")]
    pub traits: Vec<GuildTrait>,
    /// Community features only: COMMUNITY, DISCOVERABLE, PARTNERED, VERIFIED,
    /// MEMBER_VERIFICATION_GATE_ENABLED, MEMBER_VERIFICATION_MANUAL_APPROVAL.
    #[serde(deserialize_with = "null_default")]
    pub features: Vec<String>,
    /// 1 public, 2 invite only, 3 public, anyone may apply.
    #[serde(deserialize_with = "null_default")]
    pub visibility: u8,
    /// `discovery-splashes/{g}/{hash}.png`.
    pub custom_banner_hash: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub premium_subscription_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub premium_tier: u8,
}

/// A guild profile's trait chip ("Rust" with its emoji): a unicode emoji (`emoji_name` is the
/// emoji, or its shortcode name like "speaking_head") or a custom one (`emoji_id`, `emoji_name`
/// its name).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct GuildTrait {
    pub emoji_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    pub emoji_animated: bool,
    pub emoji_name: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub label: String,
    #[serde(deserialize_with = "null_default")]
    pub position: u32,
}

/// `GET /guilds/{g}/member-verification`: the rules / application form.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MemberVerification {
    pub version: Option<String>,
    pub description: Option<String>,
    /// Kept raw: `PUT /guilds/{g}/requests/@me` sends every field object back unchanged, plus
    /// its `response`.
    #[serde(deserialize_with = "null_default")]
    pub form_fields: Vec<serde_json::Value>,
}

/// `GET /invites/{code}`, `GET /guilds/{g}/invites` entries, `POST /channels/{c}/invites`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Invite {
    #[serde(deserialize_with = "null_default")]
    pub code: String,
    /// 0 guild, 1 group DM, 2 friend.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    /// Partial guild (id, name, icon, …).
    pub guild: Option<Guild>,
    /// Partial channel (id, name, type).
    pub channel: Option<Channel>,
    pub inviter: Option<User>,
    /// `with_counts=true` only.
    pub approximate_member_count: Option<u32>,
    pub approximate_presence_count: Option<u32>,
    /// ISO-8601; None = never.
    pub expires_at: Option<String>,
    // Invite metadata (create answer, guild invite list).
    pub uses: Option<u32>,
    /// 0 = unlimited.
    pub max_uses: Option<u32>,
    /// Seconds; 0 = never expires.
    pub max_age: Option<u32>,
    pub temporary: Option<bool>,
    pub created_at: Option<String>,
}

/// `GET /guilds/{g}/bans` entry.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ban {
    pub reason: Option<String>,
    pub user: User,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remembered_banner_follows_the_latest_answer() {
        let g = Id(900_001);
        assert_eq!(banner_read(g), None);
        remember_banner(g, Some("a".into()));
        assert_eq!(banner_read(g), Some(Some("a".into())));
        remember_banner(g, None);
        assert_eq!(banner_read(g), Some(None), "removed on the server");
        forget_banner(g);
        assert_eq!(banner_read(g), None, "the gateway's own value counts again");
    }

    #[test]
    fn view_settings_come_from_the_wire_and_survive_the_cache() {
        let wire = r#"{"guild_id":"7","hide_muted_channels":true,"channel_overrides":[{"channel_id":"5","collapsed":true},{"channel_id":"6","muted":true,"collapsed":null},{"channel_id":"8"}]}"#;
        let g: GuildSettings = serde_json::from_str(wire).unwrap();
        assert!(g.hide_muted_channels);
        assert_eq!(g.collapsed_channels, [Id(5)]);
        assert_eq!(g.channel_overrides.len(), 3);
        assert!(g.channel_overrides[1].muted);
        let cached: GuildSettings = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
        assert_eq!((cached.hide_muted_channels, cached.collapsed_channels), (true, vec![Id(5)]));
        let old: GuildSettings = serde_json::from_str(r#"{"guild_id":"7","muted":true}"#).unwrap();
        let new: GuildSettings = serde_json::from_str(r#"{"guild_id":"7","notify_highlights":1,"mute_scheduled_events":true,"mobile_push":false}"#).unwrap();
        assert!(new.suppress_highlights && new.mute_new_events && !new.mobile_push);
        let cached: GuildSettings = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert!(cached.suppress_highlights && cached.mute_new_events && !cached.mobile_push, "the cache keeps them");
        assert!(old.mobile_push && !old.suppress_highlights, "push is on until the settings say off");
        assert!(old.muted && !old.hide_muted_channels && old.collapsed_channels.is_empty());
    }

    #[test]
    fn role_icons_parse_and_stay_out_of_the_cache_when_unset() {
        let r: Role = serde_json::from_str(r#"{"id":"1","name":"a","icon":"h","unicode_emoji":null}"#).unwrap();
        assert_eq!((r.icon.as_deref(), r.unicode_emoji), (Some("h"), None));
        let plain = serde_json::to_value(Role::default()).unwrap();
        assert!(plain.get("icon").is_none() && plain.get("unicode_emoji").is_none());
    }

    #[test]
    fn role_colors_parse_gradient_and_holographic() {
        let r: Role = serde_json::from_str(r#"{"id":"1","color":255,"colors":{"primary_color":255,"secondary_color":65280,"tertiary_color":null}}"#).unwrap();
        assert_eq!(r.extra_colors(), [Some(65280), None]);
        let solid: Role = serde_json::from_str(r#"{"id":"1","color":5,"colors":null}"#).unwrap();
        assert_eq!(solid.extra_colors(), [None, None]);
        assert!(serde_json::to_value(&solid).unwrap().get("colors").is_none());
        let again: Role = serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
        assert_eq!(again.extra_colors(), [Some(65280), None], "survives the disk cache");
    }

    #[test]
    fn invites_parse_leniently() {
        let m = |extra: &str| serde_json::from_str::<Message>(&format!(r#"{{"id":"5","content":"x",{extra}}}"#)).unwrap();
        let a = m(r#""activity":{"type":1,"party_id":"p-1"},"application_id":"77""#);
        assert_eq!((a.activity.as_ref().map(|x| (x.kind, x.party_id.as_deref())), a.app_id(), a.app_name()), (Some((1, Some("p-1"))), Some(Id(77)), None));
        let b = m(r#""activity":{"type":1},"application":{"id":"78","name":"Halo"}"#);
        assert_eq!((b.app_id(), b.app_name()), (Some(Id(78)), Some("Halo")));
        let c = m(r#""activity":{"type":5,"party_id":"p"},"application_id":"77","application":{"id":"1"}"#);
        assert_eq!((c.activity.as_ref().map(|x| x.kind), c.app_id()), (Some(5), Some(Id(77))), "the message's own id wins");
        for bad in [r#""activity":"x""#, r#""activity":7"#, r#""activity":null"#, r#""application":"x","application_id":{}"#] {
            let g = m(bad);
            assert!(g.activity.is_none() && g.app_id().is_none() && g.content == "x", "{bad}");
        }
        assert!(!serde_json::to_string(&Message::default()).unwrap().contains("activity"));
    }
}
