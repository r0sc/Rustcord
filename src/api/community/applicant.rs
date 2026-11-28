//! The applicant's side of a server that takes applications: where my application stands
//! (`GET /guilds/{g}/requests/@me`) and withdrawing it (`DELETE /guilds/{g}/requests/@me`).
//! Sending the application is `guild_admin::submit_join_request`. Both calls here are one click
//! each, on the server's card; nothing is polled.
// UNCONFIRMED: both routes and the `rejection_reason` field come from the web client, no payload
// was captured. A status this file does not know is shown as Discord names it.

use super::{ApiClient, ApiError};
use crate::model::Id;
use reqwest::Method;
use serde::Deserialize;

/// Where an application stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinStatus {
    /// Filled in but not sent.
    Started,
    /// Waiting for the moderators.
    Submitted,
    Approved,
    Rejected,
    Withdrawn,
    Other,
}

/// My join request, as much as the card shows.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct JoinRequest {
    pub application_status: String,
    pub rejection_reason: Option<String>,
}

impl JoinRequest {
    pub fn status(&self) -> JoinStatus {
        match self.application_status.to_ascii_uppercase().as_str() {
            "STARTED" => JoinStatus::Started,
            "SUBMITTED" => JoinStatus::Submitted,
            "APPROVED" => JoinStatus::Approved,
            "REJECTED" => JoinStatus::Rejected,
            "WITHDRAWN" => JoinStatus::Withdrawn,
            _ => JoinStatus::Other,
        }
    }

    /// Can I still take it back?
    pub fn can_withdraw(&self) -> bool {
        matches!(self.status(), JoinStatus::Started | JoinStatus::Submitted)
    }

    /// The status in a sentence for the card.
    pub fn sentence(&self) -> String {
        match self.status() {
            JoinStatus::Started => "You started an application but have not sent it.".to_owned(),
            JoinStatus::Submitted => "Your application is waiting for the moderators.".to_owned(),
            JoinStatus::Approved => "Your application was approved. The server shows up in your list in a moment.".to_owned(),
            JoinStatus::Rejected => match self.rejection_reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                Some(why) => format!("Your application was declined: {why}"),
                None => "Your application was declined.".to_owned(),
            },
            JoinStatus::Withdrawn => "You withdrew your application.".to_owned(),
            JoinStatus::Other => format!("Your application is {}.", self.application_status.to_lowercase().replace('_', " ")),
        }
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/requests/@me`; 404 -> `Ok(None)` (no application).
    pub async fn join_request_status(&self, guild_id: Id) -> Result<Option<JoinRequest>, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "requests", "@me"]);
        match self.send_coded(Method::GET, url, None, &[]).await {
            Ok(resp) => {
                let bytes = resp.bytes().await.map_err(super::net_err)?;
                serde_json::from_slice(&bytes).map(Some).map_err(|e| ApiError::Decode(e.to_string()))
            }
            Err((ApiError::NotFound, _)) => Ok(None),
            Err((e, _)) => Err(e),
        }
    }

    /// `DELETE /guilds/{g}/requests/@me`: take my application back (a click on Withdraw).
    pub async fn withdraw_join_request(&self, guild_id: Id) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "requests", "@me"]);
        match self.send_coded(Method::DELETE, url, None, &[]).await {
            Ok(_) => Ok(()),
            Err((ApiError::NotFound, _)) => Err(super::text("There is no application to withdraw.")),
            Err((e, _)) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(status: &str, why: Option<&str>) -> JoinRequest {
        JoinRequest { application_status: status.into(), rejection_reason: why.map(str::to_owned) }
    }

    #[test]
    fn the_status_names_parse_in_any_case() {
        assert_eq!(req("SUBMITTED", None).status(), JoinStatus::Submitted);
        assert_eq!(req("approved", None).status(), JoinStatus::Approved);
        assert_eq!(req("REJECTED", None).status(), JoinStatus::Rejected);
        assert_eq!(req("STARTED", None).status(), JoinStatus::Started);
        assert_eq!(req("WITHDRAWN", None).status(), JoinStatus::Withdrawn);
        assert_eq!(req("", None).status(), JoinStatus::Other);
        let wire: JoinRequest = serde_json::from_str(r#"{"application_status":"SUBMITTED","rejection_reason":null,"id":"5"}"#).unwrap();
        assert_eq!(wire, req("SUBMITTED", None));
    }

    #[test]
    fn only_an_open_application_can_be_withdrawn() {
        assert!(req("SUBMITTED", None).can_withdraw() && req("STARTED", None).can_withdraw());
        assert!(!req("APPROVED", None).can_withdraw() && !req("REJECTED", None).can_withdraw() && !req("WITHDRAWN", None).can_withdraw());
    }

    #[test]
    fn the_sentence_carries_the_reason_of_a_decline() {
        assert_eq!(req("REJECTED", Some(" No bots ")).sentence(), "Your application was declined: No bots");
        assert_eq!(req("REJECTED", Some("  ")).sentence(), "Your application was declined.");
        assert_eq!(req("SOMETHING_NEW", None).sentence(), "Your application is something new.");
    }
}
