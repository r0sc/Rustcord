//! What a bot's profile says about its app: where to add it and what data it may read. Both come from
//! `GET /applications/public` (the fields below are the ones Discord's own client reads; a missing one
//! reads as "not known" and the profile shows less).

use super::PublicApp;
use reqwest::Url;

/// Application `flags` bits of the gateway intents (the privileged ones, and their "limited" form for
/// apps in fewer than 100 servers).
const GATEWAY_PRESENCE: u64 = 1 << 12;
const GATEWAY_PRESENCE_LIMITED: u64 = 1 << 13;
const GATEWAY_GUILD_MEMBERS: u64 = 1 << 14;
const GATEWAY_GUILD_MEMBERS_LIMITED: u64 = 1 << 15;
const GATEWAY_MESSAGE_CONTENT: u64 = 1 << 18;
const GATEWAY_MESSAGE_CONTENT_LIMITED: u64 = 1 << 19;

/// What the app asks when nothing says otherwise.
const DEFAULT_SCOPES: [&str; 2] = ["bot", "applications.commands"];

/// The page that adds the app: the app's own install link when it has one (https only), otherwise
/// Discord's authorize page with the scopes and permissions the app asks for. None for an app that
/// is not public. Opening it is the user's click; nothing is added from here.
pub fn install_url(app: &PublicApp) -> Option<Url> {
    if app.bot_public == Some(false) {
        return None;
    }
    if let Some(custom) = app.custom_install_url.as_deref().and_then(|u| Url::parse(u).ok()).filter(|u| u.scheme() == "https") {
        return Some(custom);
    }
    let mut url = Url::parse("https://discord.com/oauth2/authorize").ok()?;
    let params = app.install_params.as_ref();
    let scopes = params.and_then(|p| p.scopes.as_deref()).filter(|s| !s.is_empty()).map_or_else(|| DEFAULT_SCOPES.join(" "), |s| s.join(" "));
    let mut q = url.query_pairs_mut();
    q.append_pair("client_id", &app.id.to_string()).append_pair("scope", &scopes);
    // Permission bits are digits only.
    let bits = params.and_then(|p| p.permissions.as_ref()).and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())));
    if let Some(p) = bits.filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
        q.append_pair("permissions", &p);
    }
    drop(q);
    Some(url)
}

/// The app's store page on Discord's website, for the profile's Store button: only for a public app that
/// Discord says sells something. Opening it is the user's click.
pub fn store_url(app: &PublicApp) -> Option<Url> {
    if app.bot_public == Some(false) || app.is_monetized != Some(true) {
        return None;
    }
    let mut url = Url::parse("https://discord.com/application-directory/").ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(&app.id.to_string()).push("store");
    Some(url)
}

/// How much of a kind of data the app may read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Only what the data is for (an app without the intent).
    None,
    /// The intent, for an app that is still small.
    Limited,
    Full,
}

/// The three lines of "Data access": message content, presence, the member list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataAccess {
    pub messages: Access,
    pub presence: Access,
    pub members: Access,
}

fn access(flags: u64, full: u64, limited: u64) -> Access {
    if flags & full != 0 {
        Access::Full
    } else if flags & limited != 0 {
        Access::Limited
    } else {
        Access::None
    }
}

/// The app's data access, None when Discord did not say (no `flags`).
pub fn data_access(app: &PublicApp) -> Option<DataAccess> {
    let f = app.flags?;
    Some(DataAccess {
        messages: access(f, GATEWAY_MESSAGE_CONTENT, GATEWAY_MESSAGE_CONTENT_LIMITED),
        presence: access(f, GATEWAY_PRESENCE, GATEWAY_PRESENCE_LIMITED),
        members: access(f, GATEWAY_GUILD_MEMBERS, GATEWAY_GUILD_MEMBERS_LIMITED),
    })
}

impl DataAccess {
    /// The lines in plain words, in the order message content, presence, members.
    pub fn lines(self) -> [&'static str; 3] {
        let pick = |a: Access, none: &'static str, limited: &'static str, full: &'static str| match a {
            Access::None => none,
            Access::Limited => limited,
            Access::Full => full,
        };
        [
            pick(self.messages, "Reads only messages that mention it and its direct messages", "Can read the content of messages", "Can read the content of every message it can see"),
            pick(self.presence, "Does not see who is online", "Can see who is online and what they play", "Can see who is online and what they play"),
            pick(self.members, "Sees members only when they act", "Can see the member list", "Can see the member list"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(json: &str) -> PublicApp {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_install_page_asks_what_the_app_asks() {
        let u = install_url(&app(r#"{"id":"7","install_params":{"scopes":["bot","applications.commands"],"permissions":"2048"}}"#)).unwrap();
        assert_eq!(u.as_str(), "https://discord.com/oauth2/authorize?client_id=7&scope=bot+applications.commands&permissions=2048");
        let plain = install_url(&app(r#"{"id":"7"}"#)).unwrap();
        assert_eq!(plain.as_str(), "https://discord.com/oauth2/authorize?client_id=7&scope=bot+applications.commands");
        let odd = install_url(&app(r#"{"id":"7","install_params":{"scopes":[],"permissions":"8; drop"}}"#)).unwrap();
        assert!(!odd.as_str().contains("permissions"), "{odd}");
        let numeric = install_url(&app(r#"{"id":"7","install_params":{"scopes":null,"permissions":8}}"#)).unwrap();
        assert!(numeric.as_str().ends_with("scope=bot+applications.commands&permissions=8"), "{numeric}");
    }

    #[test]
    fn the_store_page_is_only_for_a_public_app_that_sells() {
        assert_eq!(store_url(&app(r#"{"id":"7","is_monetized":true}"#)).unwrap().as_str(), "https://discord.com/application-directory/7/store");
        assert!(store_url(&app(r#"{"id":"7"}"#)).is_none(), "nothing says it sells");
        assert!(store_url(&app(r#"{"id":"7","is_monetized":false}"#)).is_none());
        assert!(store_url(&app(r#"{"id":"7","bot_public":false,"is_monetized":true}"#)).is_none());
    }

    #[test]
    fn its_own_link_wins_when_https_and_a_private_app_has_none() {
        let own = install_url(&app(r#"{"id":"7","custom_install_url":"https://app.example/add"}"#)).unwrap();
        assert_eq!(own.as_str(), "https://app.example/add");
        let http = install_url(&app(r#"{"id":"7","custom_install_url":"http://app.example/add"}"#)).unwrap();
        assert!(http.as_str().starts_with("https://discord.com/oauth2/authorize"));
        assert!(install_url(&app(r#"{"id":"7","bot_public":false}"#)).is_none());
        assert!(install_url(&app(r#"{"id":"7","bot_public":true}"#)).is_some());
    }

    #[test]
    fn the_intents_say_what_data_it_reads() {
        assert_eq!(data_access(&app(r#"{"id":"7"}"#)), None, "no flags, nothing claimed");
        let none = data_access(&app(r#"{"id":"7","flags":0}"#)).unwrap();
        assert_eq!((none.messages, none.presence, none.members), (Access::None, Access::None, Access::None));
        let all = data_access(&app(&format!(r#"{{"id":"7","flags":{}}}"#, (1u64 << 18) | (1 << 13) | (1 << 14)))).unwrap();
        assert_eq!((all.messages, all.presence, all.members), (Access::Full, Access::Limited, Access::Full));
        assert!(all.lines().iter().all(|l| !l.is_empty()));
    }
}
