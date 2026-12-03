//! Discover: browsing the servers that list themselves (categories, one page of cards, a
//! search, a read-only preview). Each call follows one user action: opening Discover, a
//! category click, Enter in the search field, Load more, a card click. Nothing is prefetched.
//!
//! UNCONFIRMED live: Discord documents none of these for user tokens and no payload was
//! captured. The routes are the web client's: `GET /discovery/categories` (`id`, `name` as a
//! string or `{"default"}`), `GET /discoverable-guilds?limit&offset[&categories]` and
//! `GET /discovery/search?query&limit&offset[&categories]` (`{"guilds":[…],"total"}` or a bare
//! array), `GET /guilds/{g}/preview`. Every field is read leniently; a card shows what the
//! answer carries. Preview is a plain read: it does not subscribe to the server (no lurking).

use super::*;
use super::audit::id_of;

/// Cards per page.
pub const PAGE: u32 = 24;
/// The longest search text sent.
const MAX_QUERY: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: u32,
    pub name: String,
    /// Discord's `is_primary`: only these are offered as a main category or a Discover chip.
    pub primary: bool,
}

/// One discoverable server as a card shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    /// The discovery splash (the card's picture).
    pub splash: Option<String>,
    pub description: String,
    pub members: u32,
    pub online: u32,
    pub features: Vec<String>,
    pub category: Option<u32>,
    pub keywords: Vec<String>,
}

/// One page of the list; `total` is what Discord says matches (0 = not said).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub guilds: Vec<Listing>,
    pub total: u32,
}

/// A server's custom emoji, as the preview lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewEmoji {
    pub id: Id,
    pub name: String,
    pub animated: bool,
}

/// `GET /guilds/{g}/preview`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub listing: Listing,
    pub emojis: Vec<PreviewEmoji>,
}

fn count(v: &Value, keys: &[&str]) -> u32 {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_u64)).map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// A category list; a row without a usable id or name is left out.
pub fn parse_categories(v: &Value) -> Vec<Category> {
    let Some(rows) = v.as_array() else { return Vec::new() };
    rows.iter()
        .filter_map(|c| {
            let id = u32::try_from(c.get("id")?.as_u64()?).ok()?;
            let name = match c.get("name")? {
                Value::String(s) => s.clone(),
                o => o.get("default")?.as_str()?.to_owned(),
            };
            (!name.trim().is_empty()).then_some(Category { id, name, primary: c.get("is_primary").and_then(Value::as_bool).unwrap_or(true) })
        })
        .collect()
}

/// A guild object of the list or the preview; None without an id and a name.
pub fn parse_listing(v: &Value) -> Option<Listing> {
    let id = id_of(v.get("id"))?;
    let name = v.get("name")?.as_str()?.trim().to_owned();
    if name.is_empty() {
        return None;
    }
    let hash = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    Some(Listing {
        id,
        name,
        icon: hash("icon"),
        splash: hash("discovery_splash").or_else(|| hash("splash")),
        description: v.get("description").and_then(Value::as_str).unwrap_or_default().trim().to_owned(),
        members: count(v, &["approximate_member_count", "member_count"]),
        online: count(v, &["approximate_presence_count", "presence_count"]),
        features: strings(v.get("features")),
        category: v.get("primary_category_id").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()),
        keywords: strings(v.get("keywords")),
    })
}

/// `{"guilds":[…],"total":n}` or a bare array.
pub fn parse_page(v: &Value) -> Page {
    let rows = v.get("guilds").unwrap_or(v).as_array().map(Vec::as_slice).unwrap_or_default();
    let guilds: Vec<Listing> = rows.iter().filter_map(parse_listing).collect();
    Page { total: count(v, &["total"]).max(u32::try_from(guilds.len()).unwrap_or(0)), guilds }
}

pub fn parse_preview(v: &Value) -> Option<Preview> {
    let emojis = v
        .get("emojis")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|e| Some(PreviewEmoji { id: id_of(e.get("id"))?, name: e.get("name")?.as_str()?.to_owned(), animated: e.get("animated").and_then(Value::as_bool).unwrap_or(false) }))
                .collect()
        })
        .unwrap_or_default();
    Some(Preview { listing: parse_listing(v)?, emojis })
}

/// The list's or the search's URL (the search text is trimmed and cut; an empty one is a list).
pub fn list_url(query: &str, category: Option<u32>, offset: u32) -> reqwest::Url {
    let query: String = query.trim().chars().take(MAX_QUERY).collect();
    let mut url = if query.is_empty() { ApiClient::url(&["discoverable-guilds"]) } else { ApiClient::url(&["discovery", "search"]) };
    {
        let mut q = url.query_pairs_mut();
        if !query.is_empty() {
            q.append_pair("query", &query);
        }
        q.append_pair("limit", &PAGE.to_string()).append_pair("offset", &offset.to_string());
        if let Some(c) = category {
            q.append_pair("categories", &c.to_string());
        }
    }
    url
}

impl ApiClient {
    /// `GET /discovery/categories`.
    pub async fn discover_categories(&self) -> Result<Vec<Category>, ApiError> {
        let v: Value = self.admin_json(Method::GET, Self::url(&["discovery", "categories"])).await?;
        Ok(parse_categories(&v))
    }

    /// One page of the list or of a search (`offset` = cards already shown).
    pub async fn discover_guilds(&self, query: &str, category: Option<u32>, offset: u32) -> Result<Page, ApiError> {
        let v: Value = self.admin_json(Method::GET, list_url(query, category, offset)).await?;
        Ok(parse_page(&v))
    }

    /// `GET /guilds/{g}/preview`: read only.
    pub async fn discover_preview(&self, guild_id: Id) -> Result<Preview, ApiError> {
        let v: Value = self.admin_json(Method::GET, Self::url(&["guilds", &guild_id.to_string(), "preview"])).await?;
        parse_preview(&v).ok_or_else(|| text("Discord sent no preview for this server."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_take_a_plain_or_a_localised_name() {
        let v = json!([{"id":1,"name":{"default":"Gaming","localizations":{}}}, {"id":3,"name":"Music","is_primary":false}, {"id":5,"name":" "}, {"name":"x"}, {"id":7,"name":null}]);
        let c = parse_categories(&v);
        assert_eq!(c, vec![Category { id: 1, name: "Gaming".into(), primary: true }, Category { id: 3, name: "Music".into(), primary: false }]);
        assert!(parse_categories(&json!({"a":1})).is_empty());
    }

    #[test]
    fn a_listing_reads_counts_and_the_splash() {
        let v = json!({"id":"42","name":" Crab Club ","icon":"abc","discovery_splash":"def","splash":"zzz","description":" Rust ","approximate_member_count":1284,
            "approximate_presence_count":312,"features":["COMMUNITY","VERIFIED",7],"primary_category_id":1,"keywords":["rust","tools"]});
        let l = parse_listing(&v).unwrap();
        assert_eq!((l.id, l.name.as_str(), l.icon.as_deref(), l.splash.as_deref(), l.description.as_str()), (Id(42), "Crab Club", Some("abc"), Some("def"), "Rust"));
        assert_eq!((l.members, l.online, l.features.len(), l.category, l.keywords.len()), (1284, 312, 2, Some(1), 2));
        let bare = parse_listing(&json!({"id":"9","name":"B","icon":"","splash":"s","member_count":5})).unwrap();
        assert_eq!((bare.icon, bare.splash.as_deref(), bare.members, bare.online), (None, Some("s"), 5, 0));
        assert!(parse_listing(&json!({"id":"9","name":"  "})).is_none());
        assert!(parse_listing(&json!({"id":"0","name":"x"})).is_none());
    }

    #[test]
    fn a_page_is_an_object_or_an_array_and_total_is_never_below_what_came() {
        let one = json!({"id":"1","name":"A"});
        let p = parse_page(&json!({"guilds":[one.clone(), {"id":"x"}, {"id":"2","name":"B"}],"total":90}));
        assert_eq!((p.guilds.len(), p.total), (2, 90));
        let q = parse_page(&json!([one.clone(), one]));
        assert_eq!((q.guilds.len(), q.total), (2, 2));
        assert_eq!(parse_page(&json!({})), Page::default());
        assert_eq!(parse_page(&json!({"guilds":[{"id":"1","name":"A"}],"total":0})).total, 1);
    }

    #[test]
    fn a_preview_lists_the_emojis_it_can_read() {
        let v = json!({"id":"5","name":"S","emojis":[{"id":"10","name":"a","animated":true},{"id":"11","name":"b"},{"name":"c"}]});
        let p = parse_preview(&v).unwrap();
        assert_eq!(p.emojis, vec![PreviewEmoji { id: Id(10), name: "a".into(), animated: true }, PreviewEmoji { id: Id(11), name: "b".into(), animated: false }]);
        assert!(parse_preview(&json!({"name":"S"})).is_none());
    }

    #[test]
    fn the_url_is_the_list_or_the_search() {
        let u = list_url("  ", None, 0);
        assert_eq!((u.path(), u.query()), ("/api/v9/discoverable-guilds", Some("limit=24&offset=0")));
        let u = list_url(" rust & go ", Some(3), 48);
        assert!(u.path().ends_with("/discovery/search"));
        assert_eq!(u.query(), Some("query=rust+%26+go&limit=24&offset=48&categories=3"));
        let long = list_url(&"x".repeat(300), None, 0);
        assert_eq!(long.query().unwrap().matches('x').count(), MAX_QUERY);
    }
}
