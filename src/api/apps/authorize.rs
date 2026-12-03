//! Add app: an `oauth2/authorize` link read in-app, what Discord says about it (`GET /oauth2/authorize`,
//! the app, the scopes and the permissions it asks) and the one grant (`POST /oauth2/authorize`) that
//! the user's Authorize click sends. Both calls are live-only: the field names are the ones Discord's
//! own client reads, and a field that is missing reads as "not known".

use super::{net_err, ApiClient, ApiError};
use crate::model::Id;
use reqwest::{Method, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub type PreviewSlot = Arc<Mutex<Option<Result<Preview, String>>>>;
pub type GrantSlot = Arc<Mutex<Option<Result<(), String>>>>;

/// Integration types of an install: to a server, or to the user's own apps.
pub const GUILD_INSTALL: u8 = 0;
pub const USER_INSTALL: u8 = 1;

/// What an add-app link asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthLink {
    pub client_id: Id,
    pub scopes: Vec<String>,
    /// The permission bits of the bot (0 when the link asks none).
    pub permissions: u64,
    /// `GUILD_INSTALL` unless the link says `integration_type=1`.
    pub integration_type: u8,
    /// A server the link names; it is picked in the list only when I may manage it.
    pub guild_id: Option<Id>,
}

impl AuthLink {
    pub fn has_bot(&self) -> bool {
        self.scopes.iter().any(|s| s == "bot")
    }

    /// The scopes of one way to add the app: "My apps" has no bot in a server, so `bot` is left out and
    /// `applications.commands` stays (it is all a user install needs).
    pub fn scopes_for(&self, kind: u8) -> Vec<String> {
        let v: Vec<String> = self.scopes.iter().filter(|s| kind == GUILD_INSTALL || *s != "bot").cloned().collect();
        if v.is_empty() { vec!["applications.commands".to_owned()] } else { v }
    }
}

/// An add-app link as `discord.com/oauth2/authorize?client_id=…&scope=bot…`. Anything that signs a person
/// in to a website (a `redirect_uri` or a `response_type`), has no install scope or is not on Discord's
/// own host stays a plain link: the grant would have nowhere to go.
pub fn parse_link(url: &str) -> Option<AuthLink> {
    let url = Url::parse(url).ok()?;
    let discord = matches!(url.host_str()?, "discord.com" | "www.discord.com" | "canary.discord.com" | "ptb.discord.com" | "discordapp.com" | "www.discordapp.com");
    let path = url.path().trim_end_matches('/');
    let path = path.strip_prefix("/api").unwrap_or(path);
    let path = match path.strip_prefix("/v").and_then(|p| p.split_once('/')) {
        Some((v, rest)) if v.bytes().all(|b| b.is_ascii_digit()) => &path[path.len() - rest.len() - 1..],
        _ => path,
    };
    if url.scheme() != "https" || !discord || path != "/oauth2/authorize" {
        return None;
    }
    let (mut client, mut scopes, mut perms, mut kind, mut guild) = (None, Vec::new(), 0u64, GUILD_INSTALL, None);
    for (k, v) in url.query_pairs() {
        match &*k {
            "client_id" if !v.is_empty() && v.len() <= 20 && v.bytes().all(|b| b.is_ascii_digit()) => client = v.parse().ok().map(Id),
            "scope" => scopes = v.split_whitespace().take(16).map(str::to_owned).collect(),
            "permissions" => perms = v.parse().unwrap_or(0),
            "integration_type" => kind = if v == "1" { USER_INSTALL } else { GUILD_INSTALL },
            "guild_id" => guild = v.parse().ok().map(Id).filter(|g| g.0 != 0),
            "redirect_uri" | "response_type" => return None,
            _ => {}
        }
    }
    let installs = scopes.iter().any(|s| s == "bot" || s == "applications.commands");
    let plain = scopes.iter().all(|s| s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':')));
    (installs && plain).then_some(AuthLink { client_id: client?, scopes, permissions: perms, integration_type: kind, guild_id: guild })
}

/// The app Discord describes for the link.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub name: String,
    pub icon: Option<String>,
    pub description: Option<String>,
    /// Integration types the app can be installed as (empty when Discord does not say).
    pub kinds: Vec<u8>,
    /// Discord says the person already added it.
    pub authorized: bool,
}

pub fn parse_preview(body: &[u8]) -> Result<Preview, String> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Wire {
        application: App,
        bot: Bot,
        authorized: bool,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct App {
        name: Option<String>,
        icon: Option<String>,
        description: Option<String>,
        integration_types_config: serde_json::Map<String, Value>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Bot {
        username: Option<String>,
    }
    let w: Wire = serde_json::from_slice(body).map_err(|_| "Discord's answer was not understood".to_owned())?;
    let name = w.application.name.or(w.bot.username).filter(|n| !n.trim().is_empty()).ok_or_else(|| "Discord did not say which app this is".to_owned())?;
    let mut kinds: Vec<u8> = w.application.integration_types_config.keys().filter_map(|k| k.parse().ok()).filter(|k| *k <= USER_INSTALL).collect();
    kinds.sort_unstable();
    Ok(Preview { name, icon: w.application.icon.filter(|i| !i.is_empty()), description: w.application.description.filter(|d| !d.trim().is_empty()), kinds, authorized: w.authorized })
}

/// What the Authorize click sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub integration_type: u8,
    pub guild_id: Option<Id>,
    /// The permissions left ticked.
    pub permissions: u64,
}

fn url_of(link: &AuthLink, kind: u8, permissions: u64) -> Url {
    let mut url = ApiClient::url(&["oauth2", "authorize"]);
    let mut q = url.query_pairs_mut();
    q.append_pair("client_id", &link.client_id.0.to_string()).append_pair("scope", &link.scopes_for(kind).join(" "));
    if link.has_bot() && kind == GUILD_INSTALL {
        q.append_pair("permissions", &permissions.to_string());
    }
    q.append_pair("integration_type", &kind.to_string());
    drop(q);
    url
}

fn grant_body(link: &AuthLink, g: &Grant) -> Value {
    let mut body = json!({ "authorize": true, "integration_type": g.integration_type });
    if g.integration_type == GUILD_INSTALL {
        body["permissions"] = json!(if link.has_bot() { g.permissions } else { 0 }.to_string());
        if let Some(guild) = g.guild_id {
            body["guild_id"] = json!(guild.0.to_string());
        }
    }
    body
}

impl ApiClient {
    /// `GET /oauth2/authorize?client_id&scope&permissions&integration_type`: who is asking and for what.
    pub async fn authorize_preview(&self, link: &AuthLink) -> Result<Preview, ApiError> {
        let resp = self.send(Method::GET, url_of(link, link.integration_type, link.permissions), None).await?;
        parse_preview(&resp.bytes().await.map_err(net_err)?).map_err(ApiError::Decode)
    }

    /// `POST /oauth2/authorize` with the same query: adds the app. The `location` Discord answers is
    /// never opened from here.
    pub async fn authorize_grant(&self, link: &AuthLink, g: &Grant) -> Result<(), ApiError> {
        self.send(Method::POST, url_of(link, g.integration_type, g.permissions), Some(grant_body(link, g))).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_add_app_link_is_read() {
        let l = parse_link("https://discord.com/oauth2/authorize?client_id=123&scope=bot%20applications.commands&permissions=2048&guild_id=9").unwrap();
        assert_eq!((l.client_id, l.permissions, l.integration_type, l.guild_id), (Id(123), 2048, GUILD_INSTALL, Some(Id(9))));
        assert_eq!(l.scopes, ["bot", "applications.commands"]);
        assert!(l.has_bot());
        let u = parse_link("https://canary.discord.com/api/v10/oauth2/authorize/?client_id=5&scope=applications.commands&integration_type=1").unwrap();
        assert_eq!((u.integration_type, u.has_bot()), (USER_INSTALL, false));
    }

    #[test]
    fn my_apps_leaves_the_bot_scope_out() {
        let l = parse_link("https://discord.com/oauth2/authorize?client_id=5&scope=bot%20applications.commands%20identify").unwrap();
        assert_eq!(l.scopes_for(GUILD_INSTALL), ["bot", "applications.commands", "identify"]);
        assert_eq!(l.scopes_for(USER_INSTALL), ["applications.commands", "identify"]);
        let only_bot = parse_link("https://discord.com/oauth2/authorize?client_id=5&scope=bot").unwrap();
        assert_eq!(only_bot.scopes_for(USER_INSTALL), ["applications.commands"]);
        let u = url_of(&l, USER_INSTALL, 0);
        assert!(u.query().unwrap().contains("scope=applications.commands+identify&integration_type=1"), "{u}");
        assert!(!u.query().unwrap().contains("permissions"));
    }

    #[test]
    fn other_links_stay_links() {
        for bad in [
            "https://evil.example/oauth2/authorize?client_id=1&scope=bot",
            "http://discord.com/oauth2/authorize?client_id=1&scope=bot",
            "https://discord.com/oauth2/authorize?scope=bot",
            "https://discord.com/oauth2/authorize?client_id=1x&scope=bot",
            "https://discord.com/oauth2/authorize?client_id=1&scope=identify",
            "https://discord.com/oauth2/authorize?client_id=1&scope=bot&redirect_uri=https%3A%2F%2Fa.example&response_type=code",
            "https://discord.com/oauth2/authorized?client_id=1&scope=bot",
            "https://discord.com.evil.example/oauth2/authorize?client_id=1&scope=bot",
            "https://discord.com/oauth2/authorize?client_id=1&scope=bot%20a%2Fb",
        ] {
            assert!(parse_link(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_preview_reads_what_discord_says() {
        let p = parse_preview(br#"{"application":{"name":"Tidy","icon":"abc","description":"Cleans up","integration_types_config":{"1":{},"0":{"oauth2_install_params":{}}}},"bot":{"username":"tidy"},"authorized":false}"#).unwrap();
        assert_eq!((p.name.as_str(), p.icon.as_deref(), p.kinds.clone(), p.authorized), ("Tidy", Some("abc"), vec![0, 1], false));
        assert_eq!(parse_preview(br#"{"bot":{"username":"tidy"}}"#).unwrap().name, "tidy");
        assert!(parse_preview(br#"{"application":{}}"#).is_err() && parse_preview(b"x").is_err());
    }

    #[test]
    fn the_grant_names_only_what_is_ticked() {
        let l = parse_link("https://discord.com/oauth2/authorize?client_id=123&scope=bot&permissions=2048").unwrap();
        let g = Grant { integration_type: GUILD_INSTALL, guild_id: Some(Id(9)), permissions: 2048 & !1 };
        assert_eq!(grant_body(&l, &g), json!({"authorize": true, "integration_type": 0, "permissions": "2048", "guild_id": "9"}));
        let user = Grant { integration_type: USER_INSTALL, guild_id: Some(Id(9)), permissions: 8 };
        assert_eq!(grant_body(&l, &user), json!({"authorize": true, "integration_type": 1}));
        assert!(url_of(&l, GUILD_INSTALL, 2048).as_str().ends_with("/oauth2/authorize?client_id=123&scope=bot&permissions=2048&integration_type=0"));
    }
}
