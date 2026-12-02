//! The small server pages' REST calls and what they answer: stickers, the emoji list with the
//! roles that may use each, the vanity invite, the widget and the server template. The page
//! keeps the answers in `ServerExtras` (`AccountState::extras`); nothing here is cached on disk.
//! None of these has a gateway event this client reads, so the page asks again after each write.

use super::raw::{FormFile, multipart};
use super::integrations::{Integration, Webhook};
use super::automod::Rule;
use super::links::RoleLinks;
use super::members::{MemberQuery, MembersPage};
use super::requests::{Application, JoinFilter};
use super::{ApiClient, ApiError, json_of, local};
use crate::model::Id;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

/// Biggest sticker file Discord takes.
pub const MAX_STICKER_BYTES: usize = 512 * 1024;
/// Stickers are square, this many pixels a side.
pub const STICKER_PX: u32 = 320;

/// What a page asks for (`AccountCommand::FetchServerExtra`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraKind {
    Stickers,
    Emojis,
    Vanity,
    Widget,
    Template,
    Integrations,
    Webhooks,
    /// AutoMod rules.
    AutoMod,
    /// Join requests of this kind (Applications).
    JoinRequests(JoinFilter),
    /// A role's connection requirements (Roles > Links).
    RoleLinks(Id),
    /// The Members page's first unfiltered page (`AccountCommand::SearchMembers` asks for the rest).
    Members,
}

/// One emoji with the roles that may use it (empty = everyone).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct EmojiInfo {
    pub id: Id,
    pub name: String,
    #[serde(deserialize_with = "crate::model::null_default")]
    pub roles: Vec<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Vanity {
    /// None = the server has no custom link.
    pub code: Option<String>,
    pub uses: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Widget {
    pub enabled: bool,
    /// The channel its invite button leads to (None = no invite).
    pub channel_id: Option<Id>,
}

/// The server's template (a server has at most one).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Template {
    pub code: String,
    pub name: String,
    pub description: Option<String>,
    pub usage_count: u32,
    /// The server changed since the template was last synced (None = not told).
    pub is_dirty: Option<bool>,
}

/// A custom sticker of the server (`GET /guilds/{g}/stickers`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Sticker {
    pub id: Id,
    pub name: String,
    pub description: Option<String>,
    /// Comma-separated words the picker matches (the field is required when uploading).
    pub tags: Option<String>,
    /// 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    pub format_type: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Extra {
    Stickers(Vec<Sticker>),
    Emojis(Vec<EmojiInfo>),
    Vanity(Vanity),
    Widget(Widget),
    Template(Option<Template>),
    Integrations(Vec<Integration>),
    Webhooks(Vec<Webhook>),
    AutoMod(Vec<Rule>),
    JoinRequests(JoinFilter, Vec<Application>),
    RoleLinks(RoleLinks),
    Members(MembersPage),
}

/// The answers of the open server's small pages (None = not asked yet or loading).
#[derive(Debug, Default)]
pub struct ServerExtras {
    pub guild_id: Id,
    pub stickers: Option<Result<Vec<Sticker>, String>>,
    pub emojis: Option<Result<Vec<EmojiInfo>, String>>,
    pub vanity: Option<Result<Vanity, String>>,
    pub widget: Option<Result<Widget, String>>,
    pub template: Option<Result<Option<Template>, String>>,
    pub integrations: Option<Result<Vec<Integration>, String>>,
    pub webhooks: Option<Result<Vec<Webhook>, String>>,
    pub automod: Option<Result<Vec<Rule>, String>>,
    /// The applications of the kind last asked for.
    pub join_requests: Option<(JoinFilter, Result<Vec<Application>, String>)>,
    /// The role asked about and its link settings.
    pub role_links: Option<(Id, Result<RoleLinks, String>)>,
    /// The Members page's rows.
    pub members: Option<Result<MembersPage, String>>,
    /// The search last sent (first page): an answer for an older one is dropped.
    pub members_want: Option<MemberQuery>,
}

impl ServerExtras {
    /// Forgets everything when another server is asked about, then keeps `result` under `kind`.
    pub fn apply(&mut self, guild_id: Id, kind: ExtraKind, result: Result<Extra, String>) {
        self.switch(guild_id);
        match (kind, result) {
            (_, Ok(Extra::Stickers(v))) => self.stickers = Some(Ok(v)),
            (_, Ok(Extra::Emojis(v))) => self.emojis = Some(Ok(v)),
            (_, Ok(Extra::Vanity(v))) => self.vanity = Some(Ok(v)),
            (_, Ok(Extra::Widget(v))) => self.widget = Some(Ok(v)),
            (_, Ok(Extra::Template(v))) => self.template = Some(Ok(v)),
            (_, Ok(Extra::Integrations(v))) => self.integrations = Some(Ok(v)),
            (_, Ok(Extra::Webhooks(v))) => self.webhooks = Some(Ok(v)),
            (_, Ok(Extra::AutoMod(v))) => self.automod = Some(Ok(v)),
            (_, Ok(Extra::JoinRequests(f, v))) => self.join_requests = Some((f, Ok(v))),
            (ExtraKind::RoleLinks(r), Ok(Extra::RoleLinks(v))) => self.role_links = Some((r, Ok(v))),
            (ExtraKind::RoleLinks(r), Err(e)) => self.role_links = Some((r, Err(e))),
            (_, Ok(Extra::RoleLinks(_))) => {}
            (_, Ok(Extra::Members(v))) if self.members_want.as_ref().is_some_and(|w| *w != v.query.first_page()) => {}
            (_, Ok(Extra::Members(v))) => self.members = Some(Ok(MembersPage::merge(self.members.as_ref().and_then(|m| m.as_ref().ok()), v))),
            (ExtraKind::Members, Err(e)) => self.members = Some(Err(e)),
            (ExtraKind::Stickers, Err(e)) => self.stickers = Some(Err(e)),
            (ExtraKind::Emojis, Err(e)) => self.emojis = Some(Err(e)),
            (ExtraKind::Vanity, Err(e)) => self.vanity = Some(Err(e)),
            (ExtraKind::Widget, Err(e)) => self.widget = Some(Err(e)),
            (ExtraKind::Template, Err(e)) => self.template = Some(Err(e)),
            (ExtraKind::Integrations, Err(e)) => self.integrations = Some(Err(e)),
            (ExtraKind::Webhooks, Err(e)) => self.webhooks = Some(Err(e)),
            (ExtraKind::AutoMod, Err(e)) => self.automod = Some(Err(e)),
            (ExtraKind::JoinRequests(f), Err(e)) => self.join_requests = Some((f, Err(e))),
        }
    }

    /// Marks `kind` as loading (a page opens or asks again; the old answer stays until then).
    pub fn start(&mut self, guild_id: Id, kind: ExtraKind) {
        self.switch(guild_id);
        match kind {
            ExtraKind::Stickers => self.stickers = None,
            ExtraKind::Emojis => self.emojis = None,
            ExtraKind::Vanity => self.vanity = None,
            ExtraKind::Widget => self.widget = None,
            ExtraKind::Template => self.template = None,
            ExtraKind::Integrations => self.integrations = None,
            ExtraKind::Webhooks => self.webhooks = None,
            ExtraKind::AutoMod => self.automod = None,
            ExtraKind::JoinRequests(_) => self.join_requests = None,
            ExtraKind::RoleLinks(_) => self.role_links = None,
            ExtraKind::Members => self.members = None,
        }
    }

    fn switch(&mut self, guild_id: Id) {
        if self.guild_id != guild_id {
            *self = Self { guild_id, ..Self::default() };
        }
    }
}

/// Emoji slots of each kind (static, animated) by boost level.
pub fn emoji_slots(premium_tier: u8) -> usize {
    [50, 100, 150, 250][usize::from(premium_tier.min(3))]
}

/// Sticker slots by boost level (`MORE_STICKERS` gives the top amount).
pub fn sticker_slots(premium_tier: u8, features: &[String]) -> usize {
    if features.iter().any(|f| f == "MORE_STICKERS") { 60 } else { [5, 15, 30, 60][usize::from(premium_tier.min(3))] }
}

/// Why `name`, `description` or `tags` of a sticker are not acceptable, if they are not.
pub fn sticker_problem(name: &str, description: &str, tags: &str) -> Option<&'static str> {
    let n = |s: &str| s.trim().chars().count();
    if !(2..=30).contains(&n(name)) {
        return Some("The name has 2-30 characters.");
    }
    if n(description) != 0 && !(2..=100).contains(&n(description)) {
        return Some("The description has 2-100 characters.");
    }
    (!(2..=200).contains(&n(tags))).then_some("Tags have 2-200 characters: words that find the sticker, like happy or wave.")
}

/// A custom invite link: lowercase letters, digits and dashes. Discord decides the rest (taken,
/// reserved, too short).
pub fn vanity_problem(code: &str) -> Option<&'static str> {
    (!(1..=25).contains(&code.len()) || !code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        .then_some("Use up to 25 lowercase letters, numbers or dashes.")
}

/// A server may have a custom invite link from boost level 3, or with the VANITY_URL feature
/// (partnered and verified servers); `features` are the server's own, as the REST read lists them.
pub fn vanity_allowed(features: &[String], premium_tier: u8) -> bool {
    premium_tier >= 3 || features.iter().any(|f| f == "VANITY_URL")
}

/// The sticker file as it is sent: a PNG that is not square 320 px is fitted to it; an animated
/// one (GIF, APNG) must already be that size. Errors are user-facing text.
pub fn prepare_sticker(path: &std::path::Path) -> Result<(Vec<u8>, &'static str), String> {
    let not_image = || "That isn't an image.".to_owned();
    let bytes = std::fs::read(path).map_err(|_| "Rustcord couldn't read that file.".to_owned())?;
    let gif = bytes.starts_with(b"GIF8");
    let png = bytes.starts_with(b"\x89PNG");
    if !gif && !png {
        return Err("Stickers are PNG, APNG or GIF files.".into());
    }
    let animated_png = png && bytes.windows(4).take(4096).any(|w| w == b"acTL");
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().map_err(|_| not_image())?;
    let (w, h) = reader.into_dimensions().map_err(|_| not_image())?;
    let mime = if gif { "image/gif" } else { "image/png" };
    if (w, h) == (STICKER_PX, STICKER_PX) {
        return if bytes.len() > MAX_STICKER_BYTES { Err("Stickers are at most 512 KB.".into()) } else { Ok((bytes, mime)) };
    }
    if gif || animated_png {
        return Err(format!("Animated stickers are {STICKER_PX}×{STICKER_PX} pixels; this one is {w}×{h}."));
    }
    let img = image::load_from_memory(&bytes).map_err(|_| not_image())?;
    let fitted = img.resize_to_fill(STICKER_PX, STICKER_PX, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    fitted.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|_| "Rustcord couldn't prepare that image.".to_owned())?;
    if out.len() > MAX_STICKER_BYTES {
        return Err("Stickers are at most 512 KB, even after Rustcord resized this one.".into());
    }
    Ok((out, "image/png"))
}

impl ApiClient {
    /// The answer of a `GET` for one page.
    pub async fn server_extra(&self, guild_id: Id, kind: ExtraKind) -> Result<Extra, ApiError> {
        Ok(match kind {
            ExtraKind::Stickers => Extra::Stickers(self.guild_json(guild_id, "stickers").await?),
            ExtraKind::Emojis => Extra::Emojis(self.guild_json(guild_id, "emojis").await?),
            ExtraKind::Vanity => Extra::Vanity(self.guild_json(guild_id, "vanity-url").await?),
            ExtraKind::Widget => Extra::Widget(self.guild_json(guild_id, "widget").await?),
            ExtraKind::Template => Extra::Template(self.guild_json::<Vec<Template>>(guild_id, "templates").await?.into_iter().next()),
            ExtraKind::Integrations => Extra::Integrations(self.guild_json(guild_id, "integrations").await?),
            ExtraKind::Webhooks => Extra::Webhooks(self.guild_json(guild_id, "webhooks").await?),
            ExtraKind::AutoMod => Extra::AutoMod(self.automod_rules(guild_id).await?),
            ExtraKind::JoinRequests(filter) => Extra::JoinRequests(filter, self.join_applications(guild_id, filter).await?),
            ExtraKind::RoleLinks(role_id) => Extra::RoleLinks(self.role_links(guild_id, role_id).await?),
            ExtraKind::Members => Extra::Members(self.search_members(guild_id, super::members::MemberQuery::default()).await?),
        })
    }

    /// `GET /guilds/{g}/{path}`, decoded.
    pub(super) async fn guild_json<T: serde::de::DeserializeOwned>(&self, guild_id: Id, path: &str) -> Result<T, ApiError> {
        let resp = self.send_admin(Method::GET, Self::url(&["guilds", &guild_id.to_string(), path]), None, &[]).await?;
        json_of(resp).await
    }

    /// `POST /guilds/{g}/stickers` (multipart: `name`, `description`, `tags`, `file`).
    /// MANAGE_GUILD_EXPRESSIONS or CREATE_GUILD_EXPRESSIONS.
    pub async fn upload_sticker(&self, guild_id: Id, name: &str, description: &str, tags: &str, path: PathBuf) -> Result<(), ApiError> {
        if let Some(why) = sticker_problem(name, description, tags) {
            return Err(local(why));
        }
        let read = tokio::task::spawn_blocking(move || prepare_sticker(&path)).await.map_err(|_| local("Reading the image failed."))?;
        let (bytes, mime) = read.map_err(|e| local(&e))?;
        let filename = if mime == "image/gif" { "sticker.gif" } else { "sticker.png" };
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let file = FormFile { field: "file", filename, mime, bytes: &bytes };
        let form = multipart(nonce, &[("name", name.trim()), ("description", description.trim()), ("tags", tags.trim())], &file);
        let url = Self::url(&["guilds", &guild_id.to_string(), "stickers"]);
        self.send_form(Method::POST, url, form).await.map(drop).map_err(super::readable)
    }

    /// `PATCH /guilds/{g}/stickers/{s} {"name","description","tags"}`.
    pub async fn update_sticker(&self, guild_id: Id, sticker_id: Id, name: &str, description: &str, tags: &str) -> Result<(), ApiError> {
        if let Some(why) = sticker_problem(name, description, tags) {
            return Err(local(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "stickers", &sticker_id.to_string()]);
        let body = json!({ "name": name.trim(), "description": description.trim(), "tags": tags.trim() });
        self.send_admin(Method::PATCH, url, Some(body), &[]).await.map(drop)
    }

    /// `DELETE /guilds/{g}/stickers/{s}`.
    pub async fn delete_sticker(&self, guild_id: Id, sticker_id: Id) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "stickers", &sticker_id.to_string()]);
        self.send_admin(Method::DELETE, url, None, &[]).await.map(drop)
    }

    /// `PATCH /guilds/{g}/vanity-url {"code"}` (None removes the link). Needs boost level 3 or the
    /// VANITY_URL feature; Discord answers when the code is taken.
    pub async fn set_vanity(&self, guild_id: Id, code: Option<&str>) -> Result<(), ApiError> {
        if let Some(why) = code.and_then(vanity_problem) {
            return Err(local(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "vanity-url"]);
        self.send_admin(Method::PATCH, url, Some(json!({ "code": code })), &[]).await.map(drop)
    }

    /// `PATCH /guilds/{g}/widget {"enabled","channel_id"}` (MANAGE_GUILD).
    pub async fn set_widget(&self, guild_id: Id, enabled: bool, channel_id: Option<Id>) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "widget"]);
        let body = json!({ "enabled": enabled, "channel_id": channel_id.map(|c| c.to_string()) });
        self.send_admin(Method::PATCH, url, Some(body), &[]).await.map(drop)
    }

    /// `POST /guilds/{g}/templates {"name","description"}` (name 1-100, description ≤ 120).
    pub async fn create_template(&self, guild_id: Id, name: &str, description: &str) -> Result<(), ApiError> {
        let (name, description) = (name.trim(), description.trim());
        if !(1..=100).contains(&name.chars().count()) || description.chars().count() > 120 {
            return Err(local("The template's name has 1-100 characters and its description at most 120."));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "templates"]);
        let body = json!({ "name": name, "description": (!description.is_empty()).then_some(description) });
        let resp = self.send_admin(Method::POST, url, Some(body), &[]).await?;
        // The answer is the template; its code proves it was made.
        let t: Template = json_of(resp).await?;
        if t.code.is_empty() { Err(ApiError::Decode("no template in the answer".into())) } else { Ok(()) }
    }

    /// `PUT /guilds/{g}/templates/{code}`: the template takes the server as it is now.
    pub async fn sync_template(&self, guild_id: Id, code: &str) -> Result<(), ApiError> {
        self.send_admin(Method::PUT, template_url(guild_id, code)?, Some(json!({})), &[]).await.map(drop)
    }

    /// `DELETE /guilds/{g}/templates/{code}`.
    pub async fn delete_template(&self, guild_id: Id, code: &str) -> Result<(), ApiError> {
        self.send_admin(Method::DELETE, template_url(guild_id, code)?, None, &[]).await.map(drop)
    }

    /// `PATCH /guilds/{g}/emojis/{e} {"name","roles"}` (`roles` empty = everyone).
    pub async fn update_emoji(&self, guild_id: Id, emoji_id: Id, name: &str, roles: &[Id]) -> Result<(), ApiError> {
        if !super::valid_emoji_name(name) {
            return Err(local("Emoji names are 2-32 letters, digits or underscores."));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "emojis", &emoji_id.to_string()]);
        let body = json!({ "name": name, "roles": roles.iter().map(Id::to_string).collect::<Vec<_>>() });
        self.send_admin(Method::PATCH, url, Some(body), &[]).await.map(drop)
    }

}

fn template_url(guild_id: Id, code: &str) -> Result<reqwest::Url, ApiError> {
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(local("That template link isn't valid."));
    }
    Ok(ApiClient::url(&["guilds", &guild_id.to_string(), "templates", code]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_the_boost_level() {
        assert_eq!([0, 1, 2, 3, 9].map(|t| sticker_slots(t, &[])), [5, 15, 30, 60, 60]);
        assert_eq!(sticker_slots(0, &["MORE_STICKERS".to_owned()]), 60);
    }

    #[test]
    fn sticker_text_is_checked_before_it_is_sent() {
        assert_eq!(sticker_problem("wave", "", "hello, hi"), None);
        assert!(sticker_problem("w", "", "hello").is_some());
        assert!(sticker_problem("wave", "x", "hello").is_some());
        assert!(sticker_problem("wave", "", "h").is_some());
        assert!(sticker_problem("wave", &"x".repeat(101), "hello").is_some());
        assert!(sticker_problem("  ", "", "hello").is_some());
    }

    #[test]
    fn the_answers_parse() {
        let s: Vec<Sticker> = serde_json::from_str(r#"[{"id":"5","name":"wave","description":null,"tags":"hi","format_type":4,"available":true,"guild_id":"1"}]"#).unwrap();
        assert_eq!((s[0].id, s[0].name.as_str(), s[0].description.clone(), s[0].format_type), (Id(5), "wave", None, 4));
    }

    #[test]
    fn an_emoji_lists_the_roles_that_may_use_it() {
        let e: Vec<EmojiInfo> = serde_json::from_str(r#"[{"id":"9","name":"pog","roles":["3","4"],"animated":false},{"id":"10","name":"x","roles":null}]"#).unwrap();
        assert_eq!((e[0].roles.clone(), e[1].roles.len()), (vec![Id(3), Id(4)], 0));
    }

    #[test]
    fn vanity_codes_are_lowercase_words() {
        assert_eq!(vanity_problem("rust-workshop"), None);
        for bad in ["", "Rust", "has space", "a/b", "ü", &"a".repeat(26)] {
            assert!(vanity_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_link_needs_boost_level_three_or_the_feature() {
        let feature = vec!["VANITY_URL".to_owned()];
        assert!(!vanity_allowed(&[], 2) && vanity_allowed(&[], 3) && vanity_allowed(&feature, 0));
        assert!(!vanity_allowed(&["COMMUNITY".to_owned()], 1));
        assert_eq!(serde_json::from_str::<Vanity>(r#"{"code":null,"uses":0}"#).unwrap(), Vanity::default());
        assert_eq!(serde_json::from_str::<Vanity>(r#"{"code":"rw","uses":4}"#).unwrap().code.as_deref(), Some("rw"));
    }

    #[test]
    fn the_widget_settings_parse() {
        let w: Widget = serde_json::from_str(r#"{"enabled":true,"channel_id":"42"}"#).unwrap();
        assert_eq!((w.enabled, w.channel_id), (true, Some(Id(42))));
        assert_eq!(serde_json::from_str::<Widget>(r#"{"enabled":false,"channel_id":null}"#).unwrap(), Widget::default());
    }

    #[test]
    fn a_server_has_at_most_one_template() {
        let t: Vec<Template> = serde_json::from_str(r#"[{"code":"abc","name":"x","description":null,"usage_count":3,"is_dirty":null}]"#).unwrap();
        assert_eq!((t[0].code.as_str(), t[0].usage_count, t[0].is_dirty), ("abc", 3, None));
        assert!(serde_json::from_str::<Vec<Template>>("[]").unwrap().is_empty());
    }

    #[test]
    fn template_codes_are_path_safe() {
        assert!(template_url(Id(1), "aB-9_").is_ok());
        assert!(template_url(Id(1), "../x").is_err() && template_url(Id(1), "").is_err() && template_url(Id(1), "a/b").is_err());
    }

    #[test]
    fn extras_are_per_server() {
        let mut x = ServerExtras::default();
        x.apply(Id(1), ExtraKind::Stickers, Ok(Extra::Stickers(vec![Sticker::default()])));
        assert!(matches!(&x.stickers, Some(Ok(v)) if v.len() == 1));
        x.apply(Id(2), ExtraKind::Stickers, Err("nope".into()));
        assert!(matches!(&x.stickers, Some(Err(e)) if e == "nope"), "another server starts over");
        x.start(Id(2), ExtraKind::Stickers);
        assert!(x.stickers.is_none());
    }

    #[test]
    fn a_wrong_file_is_refused_with_a_reason() {
        let dir = std::env::temp_dir();
        let p = dir.join("rc-not-a-sticker.txt");
        std::fs::write(&p, b"hello").unwrap();
        assert!(prepare_sticker(&p).unwrap_err().contains("PNG"));
        let _ = std::fs::remove_file(&p);
        assert!(prepare_sticker(&dir.join("rc-missing.png")).is_err());
    }
}
