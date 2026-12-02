//! Server profiles: my avatar, banner, About me and pronouns in one server
//! (`PATCH /guilds/{g}/members/@me`, Nitro). One request carries the fields that changed; the
//! nickname has its own call (`set_nick`). GUILD_MEMBER_UPDATE refreshes the member.
// UNCONFIRMED: the field names `avatar`, `banner`, `bio`, `pronouns` on this route follow what is
// known of the web client; no payload was captured. Discord answers a field it does not take
// with its own error text, which the page shows.

use super::{ApiClient, ApiError, local};
use crate::api::account::{ImageKind, image_data_uri, noted_premium_type, server_profile_problem};
use crate::backend::ServerProfilePatch;
use crate::model::Id;
use reqwest::Method;
use serde_json::{Map, Value, json};

/// Longest About me in a server.
pub const BIO_MAX: usize = 190;
/// Longest pronouns text.
pub const PRONOUNS_MAX: usize = 40;

/// Why the text fields cannot be sent, if they cannot.
pub fn text_problem(bio: Option<&str>, pronouns: Option<&str>) -> Option<&'static str> {
    if bio.is_some_and(|b| b.trim().chars().count() > BIO_MAX) {
        return Some("About me is at most 190 characters in a server.");
    }
    pronouns.is_some_and(|p| p.trim().chars().count() > PRONOUNS_MAX).then_some("Pronouns are at most 40 characters.")
}

/// The request body from the patch and the images already read as data URIs.
fn body(patch: &ServerProfilePatch, avatar: Option<Option<String>>, banner: Option<Option<String>>) -> Value {
    let mut m = Map::new();
    if let Some(a) = avatar {
        m.insert("avatar".into(), json!(a));
    }
    if let Some(b) = banner {
        m.insert("banner".into(), json!(b));
    }
    // A blank text clears the field: null, not an empty string.
    let text = |t: &str| Some(t.trim()).filter(|t| !t.is_empty()).map_or(Value::Null, |t| json!(t));
    if let Some(b) = &patch.bio {
        m.insert("bio".into(), text(b));
    }
    if let Some(p) = &patch.pronouns {
        m.insert("pronouns".into(), text(p));
    }
    Value::Object(m)
}

impl ApiClient {
    /// `PATCH /guilds/{g}/members/@me` with the fields set in `patch`.
    pub async fn set_server_profile(&self, guild_id: Id, patch: ServerProfilePatch) -> Result<(), ApiError> {
        if patch.is_empty() {
            return Ok(());
        }
        if let Some(why) = server_profile_problem(noted_premium_type()) {
            return Err(local(why));
        }
        if let Some(why) = text_problem(patch.bio.as_deref(), patch.pronouns.as_deref()) {
            return Err(local(why));
        }
        let image = |p: &Option<Option<std::path::PathBuf>>, kind| {
            let p = p.clone();
            async move {
                match p {
                    None => Ok(None),
                    Some(None) => Ok(Some(None)),
                    Some(Some(path)) => image_data_uri(path, kind).await.map(|u| Some(Some(u))),
                }
            }
        };
        let avatar = image(&patch.avatar, ImageKind::Avatar).await?;
        let banner = image(&patch.banner, ImageKind::Banner).await?;
        let url = Self::url(&["guilds", &guild_id.to_string(), "members", "@me"]);
        self.send_admin(Method::PATCH, url, Some(body(&patch, avatar, banner)), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_fields_that_changed_are_sent_and_blank_text_clears() {
        let patch = ServerProfilePatch { bio: Some("  hi  ".into()), pronouns: Some("  ".into()), ..Default::default() };
        let b = body(&patch, None, Some(None));
        assert_eq!(b, json!({ "bio": "hi", "pronouns": null, "banner": null }));
        let a = body(&ServerProfilePatch::default(), Some(Some("data:image/png;base64,AA".into())), None);
        assert_eq!(a, json!({ "avatar": "data:image/png;base64,AA" }));
    }

    #[test]
    fn text_has_limits() {
        assert!(text_problem(Some(&"x".repeat(190)), Some(&"y".repeat(40))).is_none());
        assert!(text_problem(Some(&"x".repeat(191)), None).is_some());
        assert!(text_problem(None, Some(&"y".repeat(41))).is_some());
    }
}
