//! The Server guide as a member sees it: `GET /guilds/{g}/new-member-welcome` (the welcome
//! message, the new member to-dos and the resource channels). One request, on the click that
//! opens the guide. A server without one answers 404, which is no error here.
// UNCONFIRMED: the route and its field names come from the web client, no payload was captured;
// every field is optional, a guide that parses to nothing reads as no guide. Which to-dos I
// finished is not shown: that state comes from a route that is not known.

use super::onboarding::Emoji;
use super::{ApiClient, ApiError};
use crate::model::{Id, null_default};
use reqwest::Method;
use serde::Deserialize;

/// One to-do or resource: a channel with a title, a line and an emoji.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct GuideItem {
    pub channel_id: Id,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    pub description: Option<String>,
    /// `{id, name, animated}`: the nested shape.
    pub emoji: Option<Emoji>,
    pub emoji_id: Option<Id>,
    pub emoji_name: Option<String>,
    /// To-dos only: 0 look at the channel, 1 write in it.
    pub action_type: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct WelcomeMessage {
    #[serde(deserialize_with = "null_default")]
    pub author_ids: Vec<Id>,
    pub message: Option<String>,
}

/// A server's guide.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Guide {
    pub guild_id: Id,
    /// `false`: the server turned its guide off.
    pub enabled: Option<bool>,
    pub welcome_message: Option<WelcomeMessage>,
    #[serde(deserialize_with = "null_default")]
    pub new_member_actions: Vec<GuideItem>,
    #[serde(deserialize_with = "null_default")]
    pub resource_channels: Vec<GuideItem>,
}

impl GuideItem {
    /// The emoji whichever shape the payload used: (custom id, unicode or custom name).
    pub fn emoji(&self) -> (Option<Id>, Option<&str>) {
        let nested = self.emoji.as_ref();
        let id = nested.and_then(|e| e.id).or(self.emoji_id).filter(|i| !i.is_zero());
        let name = nested.and_then(|e| e.name.as_deref()).or(self.emoji_name.as_deref()).filter(|n| !n.is_empty());
        (id, name)
    }
}

impl Guide {
    /// The welcome sign's text, if it has any.
    pub fn welcome(&self) -> Option<&str> {
        self.welcome_message.as_ref()?.message.as_deref().map(str::trim).filter(|m| !m.is_empty())
    }

    /// Does the guide say anything at all?
    pub fn is_empty(&self) -> bool {
        self.enabled == Some(false) || self.welcome().is_none() && self.new_member_actions.iter().chain(&self.resource_channels).all(|i| i.channel_id.is_zero())
    }

    /// Items that point at a channel (the others cannot be opened and are left out).
    pub fn actions(&self) -> impl Iterator<Item = &GuideItem> {
        self.new_member_actions.iter().filter(|i| !i.channel_id.is_zero())
    }

    pub fn resources(&self) -> impl Iterator<Item = &GuideItem> {
        self.resource_channels.iter().filter(|i| !i.channel_id.is_zero())
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/new-member-welcome`; 404 -> `Ok(None)` (no guide).
    pub async fn server_guide(&self, guild_id: Id) -> Result<Option<Guide>, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "new-member-welcome"]);
        match self.send_coded(Method::GET, url, None, &[]).await {
            Ok(resp) => {
                let bytes = resp.bytes().await.map_err(super::net_err)?;
                let mut g: Guide = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
                g.guild_id = guild_id;
                Ok(Some(g).filter(|g| !g.is_empty()))
            }
            Err((ApiError::NotFound, _)) | Err((_, Some(10004 | 10069))) => Ok(None),
            Err((e, _)) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_guide_parses_with_nulls_and_missing_fields() {
        let g: Guide = serde_json::from_value(json!({
            "guild_id": "1",
            "welcome_message": { "author_ids": ["5"], "message": "  Hello there  " },
            "new_member_actions": [
                { "channel_id": "7", "action_type": 1, "title": "Say hi", "description": "Introduce yourself", "emoji_id": null, "emoji_name": "👋" },
                { "channel_id": "8", "action_type": 0, "title": "Read the rules" } ],
            "resource_channels": null,
        }))
        .unwrap();
        assert_eq!(g.welcome(), Some("Hello there"));
        assert_eq!(g.actions().map(|a| (a.channel_id.0, a.action_type)).collect::<Vec<_>>(), [(7, Some(1)), (8, Some(0))]);
        assert_eq!(g.new_member_actions[0].emoji_name.as_deref(), Some("👋"));
        assert_eq!(g.resources().count(), 0);
        assert!(!g.is_empty());
    }

    #[test]
    fn the_nested_emoji_and_a_disabled_guide() {
        let g: Guide = serde_json::from_value(json!({ "new_member_actions": [{ "channel_id": "7", "emoji": { "id": "9", "name": "party", "animated": false } }] })).unwrap();
        assert_eq!(g.new_member_actions[0].emoji(), (Some(Id(9)), Some("party")));
        let off: Guide = serde_json::from_value(json!({ "enabled": false, "new_member_actions": [{ "channel_id": "7" }] })).unwrap();
        assert!(off.is_empty(), "a disabled guide is no guide");
    }

    #[test]
    fn a_guide_with_nothing_in_it_is_no_guide() {
        assert!(Guide::default().is_empty());
        let blank: Guide = serde_json::from_value(json!({ "welcome_message": { "message": "   " }, "new_member_actions": [{ "title": "x" }] })).unwrap();
        assert!(blank.is_empty(), "no message and no channel to open");
        let one: Guide = serde_json::from_value(json!({ "resource_channels": [{ "channel_id": "3", "title": "FAQ" }] })).unwrap();
        assert!(!one.is_empty());
    }
}
