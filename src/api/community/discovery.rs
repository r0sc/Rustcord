//! Discovery listing: the requirements checklist, the listing's category, subcategories and
//! keywords, and turning Discovery on or off. The checklist and the listing are read once when
//! the page opens; each change follows one click (Enable, Disable, Save changes).
//!
//! Discord's old public API names these routes: `GET /guilds/{g}/discovery-requirements`,
//! `GET|PATCH /discovery/{g}` (`primary_category_id`, `keywords`), `POST /discovery/{g}/categories
//! {"category_id"}` and `DELETE /discovery/{g}/categories/{id}`; the switch itself is the
//! `DISCOVERABLE` entry of the guild's `features` (`PATCH /guilds/{g}`). UNCONFIRMED live: no
//! payload was captured for a user token. Every field is read leniently and a check the answer
//! does not carry is left out of the checklist.

use super::*;
use super::discover::Category;

/// The feature that lists the server.
pub const DISCOVERABLE: &str = "DISCOVERABLE";
pub const MAX_KEYWORDS: usize = 20;
pub const MAX_KEYWORD: usize = 32;
/// Subcategories besides the primary one.
pub const MAX_SUBCATEGORIES: usize = 5;

/// What Discord checks, by the key of its answer.
const CHECKS: [(&str, &str); 6] = [
    ("age", "The server is at least 8 weeks old"),
    ("size", "The server has enough members"),
    ("healthy", "Members are active and come back"),
    ("safe_environment", "The server follows the Discovery guidelines"),
    ("protected", "Moderators need two-factor authentication"),
    ("valid_rules_channel", "The server has a rules channel"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub label: String,
    pub ok: bool,
}

/// The checklist, as read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Requirements {
    pub checks: Vec<Check>,
    /// Discord is still measuring the server's activity.
    pub pending: bool,
    /// Discord's own verdict (`sufficient`), when the answer carries one.
    pub sufficient: Option<bool>,
}

impl Requirements {
    /// Something is not met (or not measured yet): Discord would refuse to list the server.
    pub fn blocked(&self) -> bool {
        self.pending || self.sufficient == Some(false) || self.checks.iter().any(|c| !c.ok)
    }
}

/// How the server is listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub primary: Option<u32>,
    pub subcategories: Vec<u32>,
    pub keywords: Vec<String>,
    /// The cover (discovery splash) picked in the page: `Some(None)` removes it. Never read from Discord.
    pub cover: Option<Option<std::path::PathBuf>>,
}

/// What the page needs. A part that could not be read is None (the page says so).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryInfo {
    pub requirements: Option<Requirements>,
    pub listing: Option<Listing>,
    pub categories: Vec<Category>,
}

/// The changed parts of the listing (None / empty = as saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryEdit {
    pub primary: Option<u32>,
    pub keywords: Option<Vec<String>>,
    pub add: Vec<u32>,
    pub remove: Vec<u32>,
    /// A new cover file, or `Some(None)` to remove it (`PATCH /guilds/{g} {"discovery_splash"}`).
    pub cover: Option<Option<std::path::PathBuf>>,
}

impl DiscoveryEdit {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The `PATCH /discovery/{g}` body, if the primary category or the keywords changed.
    pub fn body(&self) -> Option<Value> {
        let mut b = Map::new();
        if let Some(p) = self.primary {
            b.insert("primary_category_id".into(), json!(p));
        }
        if let Some(k) = &self.keywords {
            b.insert("keywords".into(), json!(k));
        }
        (!b.is_empty()).then_some(Value::Object(b))
    }
}

/// Why an edit cannot go out, or None.
pub fn edit_problem(edit: &DiscoveryEdit, now: &Listing) -> Option<&'static str> {
    if edit.keywords.as_ref().is_some_and(|k| k.len() > MAX_KEYWORDS) {
        return Some("A listing takes at most 20 keywords.");
    }
    if edit.keywords.as_ref().is_some_and(|k| k.iter().any(|w| w.trim().is_empty() || w.chars().count() > MAX_KEYWORD)) {
        return Some("A keyword is 1 to 32 characters.");
    }
    let subs = now.subcategories.iter().filter(|c| !edit.remove.contains(c)).count() + edit.add.len();
    (subs > MAX_SUBCATEGORIES).then_some("A listing takes at most 5 subcategories.")
}

pub fn parse_requirements(v: &Value) -> Requirements {
    let checks = CHECKS
        .iter()
        .filter_map(|(key, label)| {
            // Discord's key is `age`; `sufficient_guild_age` is the older spelling.
            let ok = v.get(*key).or_else(|| v.get("sufficient_guild_age").filter(|_| *key == "age"))?.as_bool()?;
            let label = match (*key, v.get("minimum_size").and_then(Value::as_u64), v.get("minimum_age").and_then(Value::as_u64)) {
                ("size", Some(n), _) => format!("The server has at least {} members", thousands(n)),
                ("age", _, Some(days)) => format!("The server is at least {} weeks old", days.div_ceil(7)),
                _ => (*label).to_owned(),
            };
            Some(Check { label, ok })
        })
        .collect();
    Requirements { checks, pending: v.get("health_score_pending").and_then(Value::as_bool).unwrap_or(false), sufficient: v.get("sufficient").and_then(Value::as_bool) }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn parse_listing(v: &Value) -> Listing {
    let primary = v.get("primary_category_id").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    let ids = |k: &str| -> Vec<u32> { v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok())).collect()).unwrap_or_default() };
    Listing {
        primary,
        subcategories: ids("category_ids").into_iter().filter(|c| Some(*c) != primary).collect(),
        keywords: v.get("keywords").and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
        cover: None,
    }
}

/// The server's features with `DISCOVERABLE` on or off, the rest as they are.
pub fn features_with(current: &[String], on: bool) -> Vec<String> {
    let mut f: Vec<String> = current.iter().filter(|x| *x != DISCOVERABLE).cloned().collect();
    if on {
        f.push(DISCOVERABLE.to_owned());
    }
    f
}

impl ApiClient {
    /// The checklist, the listing and the categories: three reads. A part that fails is left
    /// out; only when every one fails is that an error.
    pub async fn discovery_info(&self, guild_id: Id) -> Result<DiscoveryInfo, ApiError> {
        let g = guild_id.to_string();
        let requirements = self.admin_json::<Value>(Method::GET, Self::url(&["guilds", &g, "discovery-requirements"])).await;
        let listing = self.admin_json::<Value>(Method::GET, Self::url(&["discovery", &g])).await;
        let categories = self.discover_categories().await;
        if let (Err(e), Err(_), Err(_)) = (&requirements, &listing, &categories) {
            return Err(e.clone());
        }
        Ok(DiscoveryInfo { requirements: requirements.ok().map(|v| parse_requirements(&v)), listing: listing.ok().map(|v| parse_listing(&v)), categories: categories.unwrap_or_default() })
    }

    /// Save the changed parts: one PATCH for the primary category and keywords, then one POST or
    /// DELETE per subcategory added or removed. `now` is the listing as read.
    pub async fn save_discovery(&self, guild_id: Id, now: &Listing, edit: &DiscoveryEdit) -> Result<(), ApiError> {
        if let Some(why) = edit_problem(edit, now) {
            return Err(text(why));
        }
        let g = guild_id.to_string();
        // Deletes first: a subcategory that becomes the primary one must be gone before the PATCH names it.
        for id in &edit.remove {
            self.admin(Method::DELETE, Self::url(&["discovery", &g, "categories", &id.to_string()]), None, &[]).await?;
        }
        if let Some(body) = edit.body() {
            self.admin(Method::PATCH, Self::url(&["discovery", &g]), Some(body), &[]).await?;
        }
        if let Some(cover) = &edit.cover {
            let uri = match cover {
                Some(path) => Some(crate::api::account::image_data_uri(path.clone(), crate::api::account::ImageKind::InviteBackground).await?),
                None => None,
            };
            self.admin(Method::PATCH, Self::url(&["guilds", &g]), Some(json!({ "discovery_splash": uri })), &[]).await?;
        }
        for id in &edit.add {
            self.admin(Method::POST, Self::url(&["discovery", &g, "categories"]), Some(json!({ "category_id": id })), &[]).await?;
        }
        Ok(())
    }

    /// `PATCH /guilds/{g} {"features"}` with `DISCOVERABLE` on or off in `current` (the server's
    /// features as the app has them from the gateway): one request.
    pub async fn set_discoverable(&self, guild_id: Id, current: &[String], on: bool) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        self.admin(Method::PATCH, url, Some(json!({ "features": features_with(current, on) })), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checklist_keeps_the_checks_the_answer_carries() {
        let v = json!({"sufficient_guild_age":true,"size":false,"minimum_size":1000,"healthy":true,"safe_environment":true,"health_score_pending":false,"nsfw_properties":{}});
        let r = parse_requirements(&v);
        assert_eq!(r.checks.len(), 4);
        assert_eq!(r.checks[1], Check { label: "The server has at least 1,000 members".into(), ok: false });
        assert!(r.blocked() && !r.pending);
        let all = parse_requirements(&json!({"protected":true,"valid_rules_channel":true}));
        assert!(!all.blocked());
        assert!(parse_requirements(&json!({"healthy":true,"health_score_pending":true})).blocked(), "still measuring is not eligible");
        assert_eq!(parse_requirements(&json!({"size":"yes"})), Requirements::default());
        assert!(!parse_requirements(&json!([])).blocked(), "nothing known: Discord decides");
        let aged = parse_requirements(&json!({"age":true,"minimum_age":56,"sufficient":false}));
        assert_eq!(aged.checks, vec![Check { label: "The server is at least 8 weeks old".into(), ok: true }]);
        assert!(aged.blocked(), "Discord's verdict gates Enable");
        assert_eq!(parse_requirements(&json!({"sufficient_guild_age":false})).checks.len(), 1, "the older key still reads");
    }

    #[test]
    fn the_listing_leaves_the_primary_out_of_the_subcategories() {
        let l = parse_listing(&json!({"primary_category_id":1,"category_ids":[1,3,5,"x"],"keywords":["rust",4,"tools"]}));
        assert_eq!(l, Listing { primary: Some(1), subcategories: vec![3, 5], keywords: vec!["rust".into(), "tools".into()], cover: None });
        assert_eq!(parse_listing(&json!({})), Listing::default());
    }

    #[test]
    fn the_patch_carries_only_what_changed() {
        assert!(!DiscoveryEdit { cover: Some(None), ..Default::default() }.is_empty(), "a cover alone is a change");
        let e = DiscoveryEdit { primary: Some(2), ..Default::default() };
        assert_eq!(e.body(), Some(json!({"primary_category_id":2})));
        let e = DiscoveryEdit { keywords: Some(vec!["a".into()]), add: vec![3], ..Default::default() };
        assert_eq!(e.body(), Some(json!({"keywords":["a"]})));
        assert_eq!(DiscoveryEdit { add: vec![3], ..Default::default() }.body(), None, "subcategories go one by one");
        assert!(DiscoveryEdit::default().is_empty());
    }

    #[test]
    fn limits_on_keywords_and_subcategories() {
        let now = Listing { subcategories: vec![2, 3, 4, 5], ..Default::default() };
        let many = DiscoveryEdit { keywords: Some((0..21).map(|i| format!("k{i}")).collect()), ..Default::default() };
        assert!(edit_problem(&many, &now).unwrap().contains("20"));
        let long = DiscoveryEdit { keywords: Some(vec!["x".repeat(33)]), ..Default::default() };
        assert!(edit_problem(&long, &now).unwrap().contains("32"));
        assert!(edit_problem(&DiscoveryEdit { keywords: Some(vec![" ".into()]), ..Default::default() }, &now).is_some());
        let sixth = DiscoveryEdit { add: vec![6, 7], ..Default::default() };
        assert!(edit_problem(&sixth, &now).unwrap().contains('5'));
        let swap = DiscoveryEdit { add: vec![6, 7], remove: vec![2, 3], ..Default::default() };
        assert_eq!(edit_problem(&swap, &now), None);
    }

    #[test]
    fn the_switch_changes_one_entry_of_the_list() {
        let f = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(features_with(&f(&["COMMUNITY", "NEWS"]), true), f(&["COMMUNITY", "NEWS", "DISCOVERABLE"]));
        assert_eq!(features_with(&f(&["DISCOVERABLE", "COMMUNITY"]), false), f(&["COMMUNITY"]));
        assert_eq!(features_with(&f(&["DISCOVERABLE"]), true), f(&["DISCOVERABLE"]), "on twice is one entry");
    }
}
