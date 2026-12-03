//! The App Directory (apps-019): collections and categories for the home page, search and a
//! category's apps, and one app's page with the apps like it. Every request is one `GET` under
//! `/application-directory-static/` the user's click asked for (opening the directory, Enter in
//! the search box, a category, an app, Load more); nothing is fetched on a timer or ahead.
//! LIVE-ONLY: the routes and field names are not confirmed offline, so every reader takes what it
//! finds (a list or an object holding it, an app flat or inside `application`) and a field Discord
//! leaves out reads as "not known" and shows nothing.

use super::commands::id_of;
use super::{net_err, ApiClient, ApiError, PublicApp};
use crate::model::Id;
use reqwest::{Method, Url};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Where one request's answer lands; the screen takes it on a later pass.
pub type DirSlot = Arc<Mutex<Option<Result<DirAnswer, String>>>>;

/// Apps a search page lists at most: a page of this size means there may be more.
pub const PAGE: usize = 20;
const APP_PATH: &str = "application-directory-static";

/// What one click asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirReq {
    /// The home page: collections and categories.
    Home,
    /// Apps by words and/or category; `page` counts from 1.
    Search { query: String, category: Option<String>, page: u32 },
    /// One app's page.
    App(Id),
}

#[derive(Debug, Clone)]
pub enum DirAnswer {
    Home(Home),
    Results { apps: Vec<DirApp>, page: u32 },
    App(Box<AppPage>),
}

/// A mark Discord puts on a listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Partner,
    Promoted,
    Purchases,
    Ads,
}

impl Tag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Partner => "Partner",
            Self::Promoted => "Promoted",
            Self::Purchases => "In-app purchases",
            Self::Ads => "Ad-supported",
        }
    }
}

/// An app in a list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirApp {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    pub summary: Option<String>,
    pub categories: Vec<String>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    pub name: String,
    pub description: Option<String>,
    pub apps: Vec<DirApp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Home {
    pub collections: Vec<Collection>,
    pub categories: Vec<Category>,
}

/// An app's own page.
#[derive(Debug, Clone, Default)]
pub struct AppPage {
    pub app: DirApp,
    /// What `/applications/public` would say (install link, permissions it asks, store).
    pub public: PublicApp,
    pub description: Option<String>,
    /// Pictures on Discord's own media hosts only.
    pub screenshots: Vec<String>,
    /// Its popular commands: name and what it does.
    pub commands: Vec<(String, Option<String>)>,
    /// Labelled https links: terms, privacy policy, website, support server.
    pub links: Vec<(&'static str, String)>,
    pub similar: Vec<DirApp>,
}

fn text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str)).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn flag(v: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|k| v.get(*k).and_then(Value::as_bool) == Some(true))
}

/// The items of a list Discord may send bare or inside an object under one of `keys`.
fn items<'a>(v: &'a Value, keys: &[&str]) -> &'a [Value] {
    match v {
        Value::Array(a) => a,
        _ => keys.iter().find_map(|k| v.get(*k).and_then(Value::as_array)).map_or(&[], Vec::as_slice),
    }
}

/// One app, flat or inside `application` (a list item that carries more beside it).
pub fn app_of(v: &Value) -> Option<DirApp> {
    let inner = v.get("application").filter(|a| a.is_object()).unwrap_or(v);
    let id = id_of(inner.get("id")).or_else(|| id_of(v.get("application_id")))?;
    let name = text(inner, &["name"])?;
    let mut tags = Vec::new();
    for (tag, keys) in [
        (Tag::Partner, &["is_partner", "partner"][..]),
        (Tag::Promoted, &["is_promoted", "promoted"]),
        (Tag::Purchases, &["is_monetized", "has_purchases"]),
        (Tag::Ads, &["has_ads", "ad_supported"]),
    ] {
        if flag(inner, keys) || flag(v, keys) {
            tags.push(tag);
        }
    }
    let categories = items(inner, &["categories"]).iter().filter_map(|c| c.as_str().map(str::to_owned).or_else(|| text(c, &["name"]))).collect();
    Some(DirApp {
        id,
        name,
        icon: text(inner, &["icon"]),
        summary: text(inner, &["tagline", "short_description", "description"]).or_else(|| text(v, &["tagline", "short_description"])),
        categories,
        tags,
    })
}

fn apps_of(v: &Value, keys: &[&str]) -> Vec<DirApp> {
    items(v, keys).iter().filter_map(app_of).collect()
}

/// `GET …/collections`: a list of collections, each with its apps.
pub fn parse_collections(body: &Value) -> Vec<Collection> {
    items(body, &["collections", "items"])
        .iter()
        .filter_map(|c| {
            let apps = apps_of(c, &["applications", "items", "application_directory_collection_items"]);
            Some(Collection { name: text(c, &["name", "title"])?, description: text(c, &["description"]), apps }).filter(|c| !c.apps.is_empty())
        })
        .collect()
}

/// `GET …/categories`: a category's id may be a number or a word.
pub fn parse_categories(body: &Value) -> Vec<Category> {
    items(body, &["categories", "items"])
        .iter()
        .filter_map(|c| {
            let id = match c.get("id")? {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some(Category { id, name: text(c, &["name"])? })
        })
        .collect()
}

fn https(url: Option<String>) -> Option<String> {
    url.filter(|u| u.starts_with("https://"))
}

/// `GET …/applications/{id}`; `similar` is filled by the caller from its own request.
pub fn parse_app_page(body: &Value) -> Option<AppPage> {
    let app = app_of(body)?;
    let inner = body.get("application").filter(|a| a.is_object()).unwrap_or(body);
    let mut public: PublicApp = serde_json::from_value(inner.clone()).unwrap_or_default();
    (public.id, public.name) = (app.id, Some(app.name.clone()));
    let screenshots = items(body, &["screenshots", "media", "images"])
        .iter()
        .filter_map(|m| m.as_str().map(str::to_owned).or_else(|| text(m, &["proxy_url", "url", "src"])))
        .filter(|u| crate::api::cdn::is_discord_media_host(u))
        .collect();
    let commands = items(body, &["popular_commands", "commands"]).iter().filter_map(|c| Some((text(c, &["name"])?, text(c, &["description"])))).collect();
    let links = [
        ("Website", ["website", "website_url"]),
        ("Support server", ["support_server_invite_url", "support_server_url"]),
        ("Terms of service", ["terms_of_service_url", "terms_of_service"]),
        ("Privacy policy", ["privacy_policy_url", "privacy_policy"]),
    ]
    .into_iter()
    .filter_map(|(label, keys)| Some((label, https(text(inner, &keys).or_else(|| text(body, &keys)))?)))
    .collect();
    Some(AppPage { description: text(inner, &["long_description", "description"]).or_else(|| app.summary.clone()), app, public, screenshots, commands, links, similar: Vec::new() })
}

fn path(segments: &[&str]) -> Url {
    let mut all = vec![APP_PATH];
    all.extend(segments);
    ApiClient::url(&all)
}

/// The URL a request goes to (public for the test).
pub fn url_of(req: &DirReq, guild: Option<Id>) -> Url {
    match req {
        DirReq::Home => path(&["collections"]),
        DirReq::App(id) => path(&["applications", &id.to_string()]),
        DirReq::Search { query, category, page } => {
            let mut url = path(&["search"]);
            let mut q = url.query_pairs_mut();
            if !query.trim().is_empty() {
                q.append_pair("q", query.trim());
            }
            if let Some(c) = category {
                q.append_pair("category_id", c);
            }
            if let Some(g) = guild {
                q.append_pair("guild_id", &g.to_string());
            }
            q.append_pair("page", &page.max(&1).to_string());
            drop(q);
            url
        }
    }
}

impl ApiClient {
    async fn directory_get(&self, url: Url) -> Result<Value, ApiError> {
        let resp = self.send(Method::GET, url, None).await?;
        serde_json::from_slice(&resp.bytes().await.map_err(net_err)?).map_err(|_| ApiError::Decode("Discord's answer was not understood".into()))
    }

    /// One click's request. The home page and an app's page ask a second list (categories, similar
    /// apps) that may fail without failing the page.
    pub async fn directory(&self, req: &DirReq, guild: Option<Id>) -> Result<DirAnswer, ApiError> {
        let body = self.directory_get(url_of(req, guild)).await?;
        Ok(match req {
            DirReq::Home => {
                let categories = self.directory_get(path(&["categories"])).await.map(|b| parse_categories(&b)).unwrap_or_default();
                DirAnswer::Home(Home { collections: parse_collections(&body), categories })
            }
            DirReq::Search { page, .. } => DirAnswer::Results { apps: apps_of(&body, &["applications", "results", "items"]), page: *page },
            DirReq::App(id) => {
                let mut page = parse_app_page(&body).ok_or(ApiError::NotFound)?;
                if let Ok(b) = self.directory_get(path(&["applications", &id.to_string(), "similar"])).await {
                    page.similar = apps_of(&b, &["applications", "results", "items"]).into_iter().filter(|a| a.id != *id).collect();
                }
                DirAnswer::App(Box::new(page))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_app_is_read_flat_or_nested() {
        let flat = app_of(&json!({"id": "5", "name": " Tidy ", "icon": "abc", "description": "Cleans up", "categories": [{"name": "Moderation"}, "Fun"], "is_partner": true})).unwrap();
        assert_eq!((flat.id, flat.name.as_str(), flat.icon.as_deref(), flat.summary.as_deref()), (Id(5), "Tidy", Some("abc"), Some("Cleans up")));
        assert_eq!((flat.categories, flat.tags), (vec!["Moderation".to_owned(), "Fun".to_owned()], vec![Tag::Partner]));
        let nested = app_of(&json!({"application": {"id": 6, "name": "Tune"}, "tagline": "Music"})).unwrap();
        assert_eq!((nested.id, nested.summary.as_deref()), (Id(6), Some("Music")));
        assert!(app_of(&json!({"id": "0", "name": "x"})).is_none());
        assert!(app_of(&json!({"id": "7", "name": "  "})).is_none());
    }

    #[test]
    fn collections_and_categories_are_read_from_a_list_or_an_object() {
        let c = parse_collections(&json!({"collections": [
            {"name": "Trending", "applications": [{"id": "1", "name": "A"}, {"name": "no id"}]},
            {"name": "Empty", "applications": []},
            {"title": "Fresh", "items": [{"application": {"id": "2", "name": "B"}}]}]}));
        assert_eq!(c.iter().map(|c| (c.name.as_str(), c.apps.len())).collect::<Vec<_>>(), [("Trending", 1), ("Fresh", 1)]);
        let k = parse_categories(&json!([{"id": 3, "name": "Music"}, {"id": "games", "name": "Games"}, {"id": 4}]));
        assert_eq!(k, [Category { id: "3".into(), name: "Music".into() }, Category { id: "games".into(), name: "Games".into() }]);
        assert!(parse_categories(&json!("oops")).is_empty());
    }

    #[test]
    fn an_app_page_keeps_only_safe_pictures_and_links() {
        let p = parse_app_page(&json!({
            "id": "5", "name": "Tidy", "long_description": "Long text", "bot_public": true,
            "install_params": {"scopes": ["bot"], "permissions": "2048"},
            "screenshots": ["https://cdn.discordapp.com/a.png", "https://evil.example/b.png", {"url": "https://media.discordapp.net/c.png"}],
            "popular_commands": [{"name": "tidy", "description": "Clean"}, {"description": "nameless"}],
            "terms_of_service_url": "https://example.com/tos", "privacy_policy_url": "http://example.com/p"
        }))
        .unwrap();
        assert_eq!(p.description.as_deref(), Some("Long text"));
        assert_eq!(p.screenshots, ["https://cdn.discordapp.com/a.png", "https://media.discordapp.net/c.png"]);
        assert_eq!(p.commands, [("tidy".to_owned(), Some("Clean".to_owned()))]);
        assert_eq!(p.links, [("Terms of service", "https://example.com/tos".to_owned())]);
        assert_eq!(p.public.install_params.unwrap().scopes.unwrap(), ["bot"]);
        assert!(parse_app_page(&json!({"name": "x"})).is_none());
    }

    #[test]
    fn requests_name_their_route_and_page() {
        let s = |query: &str, category: Option<&str>, page| url_of(&DirReq::Search { query: query.into(), category: category.map(str::to_owned), page }, Some(Id(9))).to_string();
        assert!(url_of(&DirReq::Home, None).path().ends_with("/application-directory-static/collections"));
        assert!(url_of(&DirReq::App(Id(5)), None).path().ends_with("/application-directory-static/applications/5"));
        assert!(s(" music bots ", None, 2).ends_with("/search?q=music+bots&guild_id=9&page=2"));
        assert!(s("", Some("3"), 0).ends_with("/search?category_id=3&guild_id=9&page=1"));
    }
}
