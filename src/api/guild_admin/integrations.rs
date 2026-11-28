//! Server settings > Integrations: the server's apps and its Twitch or YouTube links
//! (`GET /guilds/{g}/integrations`, `DELETE /guilds/{g}/integrations/{id}`; Manage Server).
//! The list is kept in `ServerExtras`; the page asks again after a removal.

use super::{ApiClient, ApiError};
use crate::model::Id;
use reqwest::Method;
use serde::Deserialize;

/// A server can hold this many integrations.
pub const MAX_INTEGRATIONS: usize = 50;

/// The member who added an integration.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AddedBy {
    pub id: Id,
    pub username: String,
    pub global_name: Option<String>,
}

/// The app behind an integration of type `discord`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct IntegrationApp {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    pub description: Option<String>,
}

/// One integration of the server.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Integration {
    pub id: Id,
    pub name: String,
    /// `discord` (an app), `twitch`, `youtube` or `guild_subscription`.
    #[serde(rename = "type", deserialize_with = "crate::model::null_default")]
    pub kind: String,
    /// The member who added it.
    pub user: Option<AddedBy>,
    /// When it was last synced (Twitch, YouTube) or added.
    pub synced_at: Option<String>,
    pub subscriber_count: Option<u32>,
    #[serde(deserialize_with = "crate::model::null_default")]
    pub revoked: bool,
    pub application: Option<IntegrationApp>,
}

impl Integration {
    /// An app (a bot or a slash-command app) rather than a streaming link.
    pub fn is_app(&self) -> bool {
        self.kind == "discord" || self.application.is_some()
    }

    /// The name the list shows: the app's own, else the integration's.
    pub fn title(&self) -> &str {
        self.application.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(&self.name)
    }

    /// The kind as the list words it.
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "twitch" => "Twitch",
            "youtube" => "YouTube",
            "guild_subscription" => "Subscriptions",
            _ => "App",
        }
    }
}

impl ApiClient {
    /// `DELETE /guilds/{g}/integrations/{id}`: removes the integration, its webhooks, and kicks
    /// its bot.
    pub async fn delete_integration(&self, guild_id: Id, integration_id: Id) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "integrations", &integration_id.to_string()]);
        self.send_admin(Method::DELETE, url, None, &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_and_streaming_links_parse() {
        let list: Vec<Integration> = serde_json::from_str(
            r#"[{"id":"1","name":"Mee6","type":"discord","enabled":true,"user":{"id":"7","username":"ana"},
                 "application":{"id":"9","name":"MEE6","icon":"abc","bot":{"id":"9"}},"scopes":["bot"]},
                {"id":"2","name":"streamer","type":"twitch","revoked":null,"subscriber_count":12,"synced_at":"2026-11-01T10:00:00+00:00"},
                {"id":"3","name":"x","type":null}]"#,
        )
        .unwrap();
        assert!(list[0].is_app() && list[0].title() == "MEE6" && list[0].user.as_ref().unwrap().username == "ana");
        assert!(!list[1].is_app() && list[1].kind_label() == "Twitch" && list[1].subscriber_count == Some(12));
        assert_eq!((list[2].kind.as_str(), list[2].kind_label()), ("", "App"), "a null type does not fail the list");
    }
}
