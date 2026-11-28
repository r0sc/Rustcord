//! Server settings > Integrations: the server's apps and its Twitch or YouTube links
//! (`GET /guilds/{g}/integrations`, `DELETE /guilds/{g}/integrations/{id}`; Manage Server).
//! The list is kept in `ServerExtras`; the page asks again after a removal. Webhooks
//! (`GET /guilds/{g}/webhooks`, `POST /channels/{c}/webhooks`, `PATCH` and `DELETE
//! /webhooks/{id}`; Manage Webhooks) live here too: a webhook's token is a secret and stays in a
//! `Secret` (redacted in `Debug`), never in a log, the cache or a file.

use crate::api::account::{ImageKind, image_data_uri};
use super::{ApiClient, ApiError, local};
use crate::auth::Secret;
use crate::model::Id;
use reqwest::Method;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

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

/// The source of a followed announcement channel.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct WebhookSource {
    pub id: Id,
    pub name: String,
}

/// A webhook of the server. Type 1 posts from outside, type 2 is a followed announcement channel
/// and type 3 belongs to an app.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Webhook {
    pub id: Id,
    #[serde(rename = "type", deserialize_with = "crate::model::null_default")]
    pub kind: u8,
    pub channel_id: Option<Id>,
    pub user: Option<AddedBy>,
    pub name: Option<String>,
    pub avatar: Option<String>,
    /// The URL's secret part (absent for followed channels and apps).
    #[serde(deserialize_with = "secret")]
    pub token: Option<Secret>,
    pub source_guild: Option<WebhookSource>,
    pub source_channel: Option<WebhookSource>,
}

fn secret<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Secret>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.filter(|t| !t.is_empty()).map(Secret::new))
}

impl Webhook {
    pub const INCOMING: u8 = 1;
    pub const FOLLOWER: u8 = 2;

    /// The URL others post to; only for a webhook that has a token. Copy puts it on the
    /// clipboard and nothing else ever shows it in full.
    pub fn url(&self) -> Option<Secret> {
        self.token.as_ref().map(|t| Secret::new(format!("https://discord.com/api/webhooks/{}/{}", self.id, t.expose())))
    }

    /// The URL with its secret part hidden.
    pub fn masked_url(&self) -> String {
        format!("https://discord.com/api/webhooks/{}/{}", self.id, if self.token.is_some() { "••••••••••••••••" } else { "(none)" })
    }

    pub fn title(&self) -> &str {
        self.name.as_deref().filter(|n| !n.is_empty()).unwrap_or("Webhook")
    }
}

/// Why a webhook name is not acceptable, if it is not: 1-80 characters.
pub fn webhook_problem(name: &str) -> Option<&'static str> {
    (!(1..=80).contains(&name.trim().chars().count())).then_some("Give the webhook a name of 1-80 characters.")
}

impl ApiClient {
    /// `POST /channels/{c}/webhooks {"name","avatar"}`.
    pub async fn create_webhook(&self, channel_id: Id, name: &str, avatar: Option<PathBuf>) -> Result<(), ApiError> {
        if let Some(why) = webhook_problem(name) {
            return Err(local(why));
        }
        let mut body = Map::from_iter([("name".to_owned(), json!(name.trim()))]);
        if let Some(path) = avatar {
            body.insert("avatar".into(), json!(image_data_uri(path, ImageKind::Avatar).await?));
        }
        let url = Self::url(&["channels", &channel_id.to_string(), "webhooks"]);
        self.send_admin(Method::POST, url, Some(Value::Object(body)), &[]).await.map(drop)
    }

    /// `PATCH /webhooks/{id} {"name","channel_id","avatar"}`; `avatar` None leaves it, `Some(None)`
    /// removes it.
    pub async fn update_webhook(&self, webhook_id: Id, name: &str, channel_id: Id, avatar: Option<Option<PathBuf>>) -> Result<(), ApiError> {
        if let Some(why) = webhook_problem(name) {
            return Err(local(why));
        }
        let mut body = Map::from_iter([("name".to_owned(), json!(name.trim())), ("channel_id".to_owned(), json!(channel_id.to_string()))]);
        match avatar {
            Some(Some(path)) => drop(body.insert("avatar".into(), json!(image_data_uri(path, ImageKind::Avatar).await?))),
            Some(None) => drop(body.insert("avatar".into(), Value::Null)),
            None => {}
        }
        let url = Self::url(&["webhooks", &webhook_id.to_string()]);
        self.send_admin(Method::PATCH, url, Some(Value::Object(body)), &[]).await.map(drop)
    }

    /// `DELETE /webhooks/{id}`.
    pub async fn delete_webhook(&self, webhook_id: Id) -> Result<(), ApiError> {
        self.send_admin(Method::DELETE, Self::url(&["webhooks", &webhook_id.to_string()]), None, &[]).await.map(drop)
    }

    /// `DELETE /guilds/{g}/integrations/{id}`: removes the integration and its webhooks, and kicks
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
    fn webhooks_parse_and_keep_their_token_secret() {
        let list: Vec<Webhook> = serde_json::from_str(
            r#"[{"id":"5","type":1,"channel_id":"8","name":"CI","avatar":null,"token":"s3cret","user":{"id":"7","username":"ana"},"url":"https://discord.com/api/webhooks/5/s3cret"},
                {"id":"6","type":2,"channel_id":"8","name":"Blog","token":null,"source_guild":{"id":"1","name":"Rust"},"source_channel":{"id":"2","name":"news"}}]"#,
        )
        .unwrap();
        assert_eq!(list[0].url().unwrap().expose(), "https://discord.com/api/webhooks/5/s3cret");
        assert!(!format!("{:?}", list[0]).contains("s3cret") && !list[0].masked_url().contains("s3cret"));
        assert!(list[1].url().is_none() && list[1].kind == Webhook::FOLLOWER);
        assert_eq!(list[1].source_channel.as_ref().unwrap().name, "news");
        assert_eq!(Webhook::default().title(), "Webhook");
    }

    #[test]
    fn webhook_names_have_1_to_80_characters() {
        assert_eq!(webhook_problem("CI"), None);
        assert!(webhook_problem("  ").is_some() && webhook_problem(&"x".repeat(81)).is_some());
        assert_eq!(webhook_problem(&"x".repeat(80)), None);
    }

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
