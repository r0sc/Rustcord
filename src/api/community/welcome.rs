//! The Welcome screen of a Community server: a short description and up to five channels, each
//! with an emoji and a line, shown to people who join. Read with `GET /guilds/{g}/welcome-screen`
//! (once when someone joins a server that has it on, once when the editor opens), saved with
//! `PATCH /guilds/{g}/welcome-screen` (Manage Server), one request per click on Save.
// UNCONFIRMED: `enabled` on the PATCH (the documented body is `enabled`, `welcome_channels`,
// `description`); an answer without `enabled` leaves the switch to the server's
// WELCOME_SCREEN_ENABLED feature. A 404 on the GET means no welcome screen is set up yet.

use super::*;
use super::audit::id_of;

/// Channels a welcome screen lists.
pub const MAX_CHANNELS: usize = 5;
/// Characters in the description and in a channel's line.
pub const MAX_DESCRIPTION: usize = 140;
pub const MAX_LINE: usize = 50;

/// One recommended channel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WelcomeChannel {
    pub channel_id: Id,
    pub description: String,
    /// A custom emoji's id, kept as received; None for a unicode emoji or none.
    pub emoji_id: Option<Id>,
    /// The unicode emoji (or a custom one's name).
    pub emoji_name: Option<String>,
}

/// The welcome screen as read and as saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WelcomeScreen {
    /// None = the answer did not say (the server's feature list does).
    pub enabled: Option<bool>,
    pub description: String,
    pub channels: Vec<WelcomeChannel>,
}

/// Reads `GET /guilds/{g}/welcome-screen`; a channel without an id is dropped.
pub fn parse_welcome(v: &Value) -> WelcomeScreen {
    let text = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
    let channels = v.get("welcome_channels").and_then(Value::as_array).map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|c| {
                Some(WelcomeChannel { channel_id: id_of(c.get("channel_id"))?, description: text(c, "description").unwrap_or_default(), emoji_id: id_of(c.get("emoji_id")), emoji_name: text(c, "emoji_name").filter(|n| !n.is_empty()) })
            })
            .collect()
    });
    WelcomeScreen { enabled: v.get("enabled").and_then(Value::as_bool), description: text(v, "description").unwrap_or_default(), channels }
}

/// Welcome screens that came with a join answer, until the UI opens that server (at most a few:
/// a screen nobody asked for is dropped by the next ones).
static JOINED: std::sync::Mutex<Vec<(Id, WelcomeScreen)>> = std::sync::Mutex::new(Vec::new());

/// Keeps the screen a join answer carried for `take_join_screen`.
pub fn keep_join_screen(guild_id: Id, screen: WelcomeScreen) {
    let mut list = JOINED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|(g, _)| *g != guild_id);
    list.push((guild_id, screen));
    if list.len() > 8 {
        list.remove(0);
    }
}

/// The screen kept for a server just joined (once).
pub fn take_join_screen(guild_id: Id) -> Option<WelcomeScreen> {
    let mut list = JOINED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    list.iter().position(|(g, _)| *g == guild_id).map(|i| list.remove(i).1)
}

impl WelcomeScreen {
    /// Is there anything to show a new member?
    pub fn is_useful(&self) -> bool {
        self.enabled != Some(false) && (!self.description.trim().is_empty() || !self.channels.is_empty())
    }

    /// Why this can't be saved, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if self.description.chars().count() > MAX_DESCRIPTION {
            return Some("The description can be at most 140 characters long.");
        }
        if self.channels.len() > MAX_CHANNELS {
            return Some("A welcome screen lists up to 5 channels.");
        }
        if self.channels.iter().any(|c| c.description.trim().is_empty()) {
            return Some("Write a line for every channel.");
        }
        if self.channels.iter().any(|c| c.description.chars().count() > MAX_LINE) {
            return Some("A channel's line can be at most 50 characters long.");
        }
        let mut ids: Vec<Id> = self.channels.iter().map(|c| c.channel_id).collect();
        ids.sort_unstable();
        ids.dedup();
        (ids.len() != self.channels.len()).then_some("Each channel can be listed once.")
    }

    /// The PATCH body.
    pub fn body(&self) -> Value {
        let channels: Vec<Value> = self
            .channels
            .iter()
            .map(|c| json!({ "channel_id": c.channel_id, "description": c.description.trim(), "emoji_id": c.emoji_id, "emoji_name": c.emoji_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) }))
            .collect();
        let d = self.description.trim();
        let mut body = json!({ "description": if d.is_empty() { Value::Null } else { json!(d) }, "welcome_channels": channels });
        if let Some(e) = self.enabled {
            body["enabled"] = json!(e);
        }
        body
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/welcome-screen`; 404 -> an empty one (none set up).
    pub async fn welcome_screen(&self, guild_id: Id) -> Result<WelcomeScreen, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "welcome-screen"]);
        match self.send_coded(Method::GET, url, None, &[]).await {
            Ok(resp) => {
                let bytes = resp.bytes().await.map_err(net_err)?;
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
                Ok(parse_welcome(&v))
            }
            Err((ApiError::NotFound, _)) => Ok(WelcomeScreen::default()),
            Err((e, _)) => Err(e),
        }
    }

    /// `PATCH /guilds/{g}/welcome-screen` (one request per click on Save).
    pub async fn save_welcome_screen(&self, guild_id: Id, screen: &WelcomeScreen) -> Result<(), ApiError> {
        if let Some(why) = screen.problem() {
            return Err(super::text(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "welcome-screen"]);
        self.admin(Method::PATCH, url, Some(screen.body()), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_join_screen_is_kept_once_and_the_oldest_makes_room() {
        let screen = |d: &str| WelcomeScreen { description: d.into(), ..Default::default() };
        keep_join_screen(Id(9_001), screen("a"));
        keep_join_screen(Id(9_001), screen("b"));
        assert_eq!(take_join_screen(Id(9_001)).map(|s| s.description), Some("b".into()), "the newer replaces the older");
        assert!(take_join_screen(Id(9_001)).is_none(), "taken once");
        for i in 0..10 {
            keep_join_screen(Id(9_100 + i), screen("x"));
        }
        assert!(take_join_screen(Id(9_100)).is_none(), "the oldest was dropped");
        assert!(take_join_screen(Id(9_109)).is_some());
    }

    fn sample() -> Value {
        json!({ "description": "Rust people, welcome.", "welcome_channels": [
            { "channel_id": "5", "description": "Read first", "emoji_id": null, "emoji_name": "📜" },
            { "channel_id": "6", "description": "Say hi", "emoji_id": "77", "emoji_name": "wave" },
            { "description": "no id" } ] })
    }

    #[test]
    fn the_screen_reads_its_channels_and_drops_one_without_an_id() {
        let w = parse_welcome(&sample());
        assert_eq!((w.description.as_str(), w.channels.len(), w.enabled), ("Rust people, welcome.", 2, None));
        assert_eq!((w.channels[0].emoji_name.as_deref(), w.channels[1].emoji_id), (Some("📜"), Some(Id(77))));
        assert_eq!(parse_welcome(&json!({ "description": null, "welcome_channels": null })), WelcomeScreen::default());
        assert_eq!(parse_welcome(&json!({ "enabled": true })).enabled, Some(true));
    }

    #[test]
    fn a_save_trims_and_sends_enabled_only_when_known() {
        let mut w = parse_welcome(&sample());
        w.description = "  Hi  ".into();
        let b = w.body();
        assert_eq!((b["description"].as_str(), b["welcome_channels"][0]["channel_id"].as_str()), (Some("Hi"), Some("5")));
        assert_eq!(b["welcome_channels"][1]["emoji_id"], "77");
        assert!(b.get("enabled").is_none());
        w.enabled = Some(false);
        w.description.clear();
        let b = w.body();
        assert_eq!((b["enabled"].clone(), b["description"].is_null()), (json!(false), true));
    }

    #[test]
    fn what_cannot_be_saved_is_named() {
        let ok = parse_welcome(&sample());
        assert_eq!(ok.problem(), None);
        let p = |f: fn(&mut WelcomeScreen)| {
            let mut x = ok.clone();
            f(&mut x);
            x.problem()
        };
        assert!(p(|w| w.description = "x".repeat(141)).is_some());
        assert!(p(|w| w.channels = vec![WelcomeChannel { channel_id: Id(1), description: "a".into(), ..Default::default() }; 6]).is_some());
        assert_eq!(p(|w| w.channels[0].description = " ".into()), Some("Write a line for every channel."));
        assert!(p(|w| w.channels[0].description = "x".repeat(51)).is_some());
        assert_eq!(p(|w| w.channels[1].channel_id = Id(5)), Some("Each channel can be listed once."));
    }

    #[test]
    fn only_a_screen_with_content_that_is_not_off_is_worth_showing() {
        let w = parse_welcome(&sample());
        assert!(w.is_useful());
        assert!(!WelcomeScreen { enabled: Some(false), ..w.clone() }.is_useful());
        assert!(!WelcomeScreen::default().is_useful());
        assert!(WelcomeScreen { description: "Hi".into(), ..Default::default() }.is_useful());
    }
}
