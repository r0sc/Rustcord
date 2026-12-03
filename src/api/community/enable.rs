//! The Community page: turning Community on or off and the settings of a Community server.
//! One `GET /guilds/{g}` reads them; every change is one `PATCH /guilds/{g}`. Enabling sends the
//! `COMMUNITY` feature (added to the list the page read) with
//! the verification level (at least Low), the explicit media filter for all members, the rules
//! channel and the Community updates channel; disabling sends the list without it. Only an
//! Administrator may do either; the settings need Manage Server.
//!
//! UNCONFIRMED live: the bodies follow Discord's documented guild object (`features`,
//! `rules_channel_id`, `public_updates_channel_id`, `safety_alerts_channel_id`,
//! `preferred_locale`, `description`, `default_message_notifications`) and were not captured from
//! a real server; what Discord answers to a user token is left to the owner's live test.

use super::*;

/// The feature that makes a server a Community server.
pub const COMMUNITY: &str = "COMMUNITY";
/// The longest description Discord takes.
pub const MAX_DESCRIPTION: usize = 120;
/// Explicit media filter "all members"; Community needs it.
pub const FILTER_ALL: u8 = 2;
/// Verification level Low: the least Community accepts.
pub const VERIFICATION_LOW: u8 = 1;

/// What the page shows of the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommunityInfo {
    pub features: Vec<String>,
    pub verification_level: u8,
    pub explicit_content_filter: u8,
    pub rules_channel_id: Option<Id>,
    pub updates_channel_id: Option<Id>,
    pub alerts_channel_id: Option<Id>,
    /// 0 all messages, 1 only @mentions.
    pub default_notifications: u8,
    pub description: String,
    pub locale: String,
}

impl CommunityInfo {
    pub fn is_community(&self) -> bool {
        self.features.iter().any(|f| f == COMMUNITY)
    }
}

/// One change, one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommunityChange {
    /// The Finish click of the walk-through; `mentions_only` also sets the default
    /// notifications to Only @mentions.
    Enable { rules: Id, updates: Id, mentions_only: bool },
    Disable,
    /// Save on the overview: the changed fields only (None = as saved).
    Edit(CommunityEdit),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommunityEdit {
    pub rules: Option<Id>,
    pub updates: Option<Id>,
    /// Some(None) = no channel.
    pub alerts: Option<Option<Id>>,
    pub notifications: Option<u8>,
    pub description: Option<String>,
    pub locale: Option<String>,
}

impl CommunityEdit {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn id_of(v: &Value, key: &str) -> Option<Id> {
    v.get(key).and_then(Value::as_str).and_then(|s| s.parse().ok()).map(Id).filter(|i| i.0 != 0)
}

/// Reads `GET /guilds/{g}`; every field is optional.
pub fn parse_info(v: &Value) -> CommunityInfo {
    CommunityInfo {
        features: v.get("features").and_then(Value::as_array).map(|a| a.iter().filter_map(|f| f.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
        verification_level: v.get("verification_level").and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok()).unwrap_or(0),
        explicit_content_filter: v.get("explicit_content_filter").and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok()).unwrap_or(0),
        rules_channel_id: id_of(v, "rules_channel_id"),
        updates_channel_id: id_of(v, "public_updates_channel_id"),
        alerts_channel_id: id_of(v, "safety_alerts_channel_id"),
        default_notifications: v.get("default_message_notifications").and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok()).unwrap_or(0),
        description: v.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
        locale: v.get("preferred_locale").and_then(Value::as_str).unwrap_or_default().to_owned(),
    }
}

/// The PATCH body for `change` on a server that currently looks like `now`.
pub fn body(now: &CommunityInfo, change: &CommunityChange) -> Value {
    match change {
        CommunityChange::Enable { rules, updates, mentions_only } => {
            let mut features = now.features.clone();
            if !now.is_community() {
                features.push(COMMUNITY.to_owned());
            }
            let mut b = json!({
                "features": features,
                "verification_level": now.verification_level.max(VERIFICATION_LOW),
                "explicit_content_filter": FILTER_ALL,
                "rules_channel_id": rules.to_string(),
                "public_updates_channel_id": updates.to_string(),
            });
            if *mentions_only {
                b["default_message_notifications"] = json!(1);
            }
            b
        }
        CommunityChange::Disable => json!({ "features": now.features.iter().filter(|f| *f != COMMUNITY).collect::<Vec<_>>() }),
        CommunityChange::Edit(e) => {
            let mut b = Map::new();
            if let Some(id) = e.rules {
                b.insert("rules_channel_id".into(), json!(id.to_string()));
            }
            if let Some(id) = e.updates {
                b.insert("public_updates_channel_id".into(), json!(id.to_string()));
            }
            if let Some(a) = e.alerts {
                b.insert("safety_alerts_channel_id".into(), json!(a.map(|i| i.to_string())));
            }
            if let Some(n) = e.notifications {
                b.insert("default_message_notifications".into(), json!(n));
            }
            if let Some(d) = &e.description {
                // An empty description is cleared with null.
                b.insert("description".into(), if d.is_empty() { Value::Null } else { json!(d) });
            }
            if let Some(l) = &e.locale {
                b.insert("preferred_locale".into(), json!(l));
            }
            Value::Object(b)
        }
    }
}

/// Why a change cannot go out as it is, or None. Enabling needs two different, existing picks.
pub fn problem(change: &CommunityChange) -> Option<&'static str> {
    match change {
        CommunityChange::Enable { rules, updates, .. } if rules == updates => Some("The rules and the Community updates need two different channels."),
        CommunityChange::Edit(e) if e.rules.is_some() && e.rules == e.updates => Some("The rules and the Community updates need two different channels."),
        CommunityChange::Edit(e) if e.description.as_ref().is_some_and(|d| d.chars().count() > MAX_DESCRIPTION) => Some("The description is too long."),
        _ => None,
    }
}

impl ApiClient {
    /// `GET /guilds/{g}`.
    pub async fn community_info(&self, guild_id: Id) -> Result<CommunityInfo, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        let v: Value = self.admin_json(Method::GET, url).await?;
        Ok(parse_info(&v))
    }

    /// One change, one PATCH. `now` is what the page read; no read goes first, because a 2FA code
    /// covers only the first request of an action and the PATCH must be that one.
    pub async fn save_community(&self, guild_id: Id, now: &CommunityInfo, change: &CommunityChange) -> Result<(), ApiError> {
        if let Some(why) = problem(change) {
            return Err(text(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        self.admin(Method::PATCH, url, Some(body(now, change)), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(features: &[&str], level: u8) -> CommunityInfo {
        CommunityInfo { features: features.iter().map(|f| (*f).to_owned()).collect(), verification_level: level, ..Default::default() }
    }

    #[test]
    fn the_server_is_read_leniently() {
        let v = json!({"features":["COMMUNITY","NEWS",5],"verification_level":2,"explicit_content_filter":1,"rules_channel_id":"7","public_updates_channel_id":null,
            "safety_alerts_channel_id":"9","default_message_notifications":1,"description":"Hi","preferred_locale":"de"});
        let i = parse_info(&v);
        assert!(i.is_community());
        assert_eq!((i.features.len(), i.verification_level, i.explicit_content_filter), (2, 2, 1));
        assert_eq!((i.rules_channel_id, i.updates_channel_id, i.alerts_channel_id), (Some(Id(7)), None, Some(Id(9))));
        assert_eq!((i.default_notifications, i.description.as_str(), i.locale.as_str()), (1, "Hi", "de"));
        assert_eq!(parse_info(&json!({})), CommunityInfo::default());
        assert!(!parse_info(&json!({"features":null})).is_community());
    }

    #[test]
    fn enabling_adds_the_feature_to_the_current_list_and_raises_the_safety_levels() {
        let c = CommunityChange::Enable { rules: Id(1), updates: Id(2), mentions_only: false };
        let b = body(&info(&["NEWS"], 0), &c);
        assert_eq!(b["features"], json!(["NEWS", "COMMUNITY"]));
        assert_eq!((b["verification_level"].clone(), b["explicit_content_filter"].clone()), (json!(1), json!(2)));
        assert_eq!((b["rules_channel_id"].clone(), b["public_updates_channel_id"].clone()), (json!("1"), json!("2")));
        assert!(b.get("default_message_notifications").is_none());
        let high = body(&info(&["COMMUNITY"], 3), &CommunityChange::Enable { rules: Id(1), updates: Id(2), mentions_only: true });
        assert_eq!((high["features"].clone(), high["verification_level"].clone(), high["default_message_notifications"].clone()), (json!(["COMMUNITY"]), json!(3), json!(1)), "a higher level stays, no repeat");
    }

    #[test]
    fn disabling_keeps_every_other_feature() {
        assert_eq!(body(&info(&["NEWS", "COMMUNITY", "BANNER"], 1), &CommunityChange::Disable), json!({"features":["NEWS","BANNER"]}));
    }

    #[test]
    fn an_edit_sends_only_what_changed() {
        let e = CommunityEdit { rules: Some(Id(4)), alerts: Some(None), description: Some(String::new()), ..Default::default() };
        assert_eq!(body(&info(&[], 0), &CommunityChange::Edit(e)), json!({"rules_channel_id":"4","safety_alerts_channel_id":null,"description":null}));
        assert!(CommunityEdit::default().is_empty());
        assert_eq!(body(&info(&[], 0), &CommunityChange::Edit(CommunityEdit { notifications: Some(1), locale: Some("fr".into()), ..Default::default() })), json!({"default_message_notifications":1,"preferred_locale":"fr"}));
    }

    #[test]
    fn two_channels_and_a_short_description() {
        assert!(problem(&CommunityChange::Enable { rules: Id(1), updates: Id(1), mentions_only: false }).is_some());
        assert!(problem(&CommunityChange::Enable { rules: Id(1), updates: Id(2), mentions_only: false }).is_none());
        let long = CommunityEdit { description: Some("x".repeat(MAX_DESCRIPTION + 1)), ..Default::default() };
        assert!(problem(&CommunityChange::Edit(long)).is_some());
        assert!(problem(&CommunityChange::Disable).is_none());
    }
}
