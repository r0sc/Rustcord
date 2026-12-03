//! Linked roles, the member's side: what a role asks for and whether I pass it
//! (`GET /guilds/{g}/roles/{r}/connections/configuration`, the admin page's read, and `GET
//! .../connections/eligibility`), then getting or giving up the role (`POST .../connections/assign`
//! and `.../unassign`). Each call is one click on the Linked roles dialog; nothing is polled and
//! no connection is changed here (connecting opens the service's page in the browser).
// UNCONFIRMED: the three routes after `configuration` and the shape of the eligibility answer come
// from the unofficial docs, no payload was captured. An answer without a readable verdict leaves
// the verdict unknown: the dialog then lets the click through and the server decides.

use super::{ApiClient, ApiError};
use crate::api::guild_admin::RoleLinks;
use crate::model::Id;
use reqwest::Method;
use serde_json::Value;

/// One linked role as the dialog shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LinkedRole {
    pub links: RoleLinks,
    /// Whether the server says I pass every check of one group; None = no readable verdict.
    pub eligible: Option<bool>,
}

/// The verdict of an eligibility answer: `eligible` (or `is_eligible`) as a bool.
fn parse_eligible(v: &Value) -> Option<bool> {
    ["eligible", "is_eligible"].iter().find_map(|k| v.get(k).and_then(Value::as_bool))
}

/// The link, only when it is a plain https URL.
fn https_link(url: Option<String>) -> Option<String> {
    url.filter(|u| reqwest::Url::parse(u).is_ok_and(|p| p.scheme() == "https"))
}

fn url(guild_id: Id, role_id: Id, last: &str) -> reqwest::Url {
    ApiClient::url(&["guilds", &guild_id.to_string(), "roles", &role_id.to_string(), "connections", last])
}

impl ApiClient {
    /// The role's requirements and my standing. A failed eligibility read only leaves the
    /// verdict unknown; a failed configuration read is the error.
    pub async fn linked_role(&self, guild_id: Id, role_id: Id) -> Result<LinkedRole, ApiError> {
        let links = self.role_links(guild_id, role_id).await?;
        let eligible = match self.send_coded(Method::GET, url(guild_id, role_id, "eligibility"), None, &[]).await {
            Ok(resp) => resp.bytes().await.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| parse_eligible(&v)),
            Err(_) => None,
        };
        Ok(LinkedRole { links, eligible })
    }

    /// One read of the app's public info (`GET /applications/public`): its page for proving what a
    /// linked role asks of it, only when that is an https link. Live-only: the field name is unconfirmed.
    pub async fn app_verification_url(&self, app: Id) -> Result<String, ApiError> {
        let found = self.public_apps(&[app]).await?.into_iter().find(|a| a.id == app).and_then(|a| a.role_connections_verification_url);
        https_link(found).ok_or_else(|| ApiError::Decode("this app has no verification page".into()))
    }

    /// `POST .../connections/assign` (`give`) or `.../unassign`: get the role, or give it up.
    pub async fn claim_linked_role(&self, guild_id: Id, role_id: Id, give: bool) -> Result<(), ApiError> {
        match self.send_coded(Method::POST, url(guild_id, role_id, if give { "assign" } else { "unassign" }), None, &[]).await {
            Ok(_) => Ok(()),
            Err((e, _)) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_an_https_verification_page_is_opened() {
        assert_eq!(https_link(Some("https://app.test/verify".into())).as_deref(), Some("https://app.test/verify"));
        assert_eq!((https_link(Some("http://a.test".into())), https_link(Some("javascript:1".into())), https_link(None)), (None, None, None));
    }

    #[test]
    fn the_verdict_is_read_from_either_name_and_unknown_otherwise() {
        assert_eq!(parse_eligible(&json!({"eligible": true})), Some(true));
        assert_eq!(parse_eligible(&json!({"is_eligible": false})), Some(false));
        assert_eq!(parse_eligible(&json!({"eligible": "yes"})), None);
        assert_eq!(parse_eligible(&json!([])), None);
    }
}
