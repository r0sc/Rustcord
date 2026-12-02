//! Web presence: the public web page of a discoverable server (landing page, channel summaries,
//! public channel messages in web search). Owner or Administrator only.
//!
//! UNCONFIRMED: Discord documents no field for it and no payload was captured. The page is
//! built behind the parsed field: the settings are read from `GET /guilds/{g}` as a
//! `web_presence` object (`enabled`, `channel_summaries`, `messages_in_search`) and shown only
//! when the answer carries it; a save is `PATCH /guilds/{g} {"web_presence": {…}}` with all
//! three. Until one real payload is seen the page says the settings are not available.

use super::*;

/// The three switches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebPresence {
    pub enabled: bool,
    pub channel_summaries: bool,
    pub messages_in_search: bool,
}

/// What the page needs of the server: whether it is discoverable and its web presence, if sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebInfo {
    pub discoverable: bool,
    pub presence: Option<WebPresence>,
}

/// Reads `GET /guilds/{g}`.
pub fn parse_web(v: &Value) -> WebInfo {
    let discoverable = v.get("features").and_then(Value::as_array).is_some_and(|f| f.iter().any(|f| f.as_str() == Some("DISCOVERABLE")));
    let presence = v.get("web_presence").and_then(Value::as_object).map(|o| {
        let on = |k: &str| o.get(k).and_then(Value::as_bool).unwrap_or(false);
        WebPresence { enabled: on("enabled"), channel_summaries: on("channel_summaries"), messages_in_search: on("messages_in_search") }
    });
    WebInfo { discoverable, presence }
}

impl WebPresence {
    /// The PATCH body. Summaries and search need the page itself, so they go out off with it off.
    pub fn body(&self) -> Value {
        let on = self.enabled;
        json!({ "web_presence": { "enabled": on, "channel_summaries": on && self.channel_summaries, "messages_in_search": on && self.messages_in_search } })
    }
}

impl ApiClient {
    /// `GET /guilds/{g}`: the web presence and whether the server is discoverable.
    pub async fn web_info(&self, guild_id: Id) -> Result<WebInfo, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        let v: Value = self.admin_json(Method::GET, url).await?;
        Ok(parse_web(&v))
    }

    /// `PATCH /guilds/{g}` with the three switches.
    pub async fn save_web_presence(&self, guild_id: Id, presence: WebPresence) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        self.admin(Method::PATCH, url, Some(presence.body()), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_show_only_when_the_server_sends_them() {
        let none = parse_web(&json!({ "features": ["COMMUNITY"] }));
        assert_eq!(none, WebInfo::default());
        let v = json!({ "features": ["COMMUNITY", "DISCOVERABLE"], "web_presence": { "enabled": true, "channel_summaries": true } });
        let info = parse_web(&v);
        assert!(info.discoverable);
        assert_eq!(info.presence, Some(WebPresence { enabled: true, channel_summaries: true, messages_in_search: false }));
        assert_eq!(parse_web(&json!({ "features": null, "web_presence": null })), WebInfo::default());
    }

    #[test]
    fn the_extras_go_out_off_while_the_page_is_off() {
        let p = WebPresence { enabled: false, channel_summaries: true, messages_in_search: true };
        assert_eq!(p.body()["web_presence"], json!({ "enabled": false, "channel_summaries": false, "messages_in_search": false }));
        let q = WebPresence { enabled: true, ..p };
        assert_eq!(q.body()["web_presence"]["messages_in_search"], true);
    }
}
