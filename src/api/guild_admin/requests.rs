//! Server settings > Applications: the join requests of a server that reviews new members
//! (`GET /guilds/{g}/requests?status=...`, Kick Members) and the answer to one of them
//! (`PATCH /guilds/{g}/requests/id/{request}` with `APPROVED` or `REJECTED`). The list is kept in
//! `ServerExtras`; the page asks again after each answer. One request answers one application
//! (the bulk route of the API is not used).
// UNCONFIRMED: both routes and fields follow userdoccers; no payload of the web client was
// captured. A status or a field type this file does not know is shown as Discord names it.

use super::{ApiClient, ApiError, json_of, local};
use crate::model::{Id, User, null_default};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

/// Longest reason a decline takes.
pub const MAX_REASON_CHARS: usize = 160;

/// Which applications the list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JoinFilter {
    /// Waiting for a moderator.
    #[default]
    Pending,
    Approved,
    Declined,
}

impl JoinFilter {
    fn status(self) -> &'static str {
        match self {
            JoinFilter::Pending => "SUBMITTED",
            JoinFilter::Approved => "APPROVED",
            JoinFilter::Declined => "REJECTED",
        }
    }
}

/// An answer in an application: a question of the server's form and what the applicant wrote.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FormAnswer {
    /// `TERMS`, `TEXT_INPUT`, `PARAGRAPH`, `MULTIPLE_CHOICE`.
    pub field_type: String,
    #[serde(deserialize_with = "null_default")]
    pub label: String,
    pub values: Option<Vec<String>>,
    pub response: Value,
}

impl FormAnswer {
    /// The answer as text ("" = none given). Rules read "Agreed"; a choice shows its option.
    pub fn text(&self) -> String {
        match &self.response {
            Value::String(s) => s.trim().to_owned(),
            Value::Bool(true) => "Agreed".to_owned(),
            Value::Bool(false) => "Did not agree".to_owned(),
            Value::Number(n) => {
                let i = n.as_u64().and_then(|i| usize::try_from(i).ok());
                i.and_then(|i| self.values.as_ref()?.get(i).cloned()).unwrap_or_else(|| n.to_string())
            }
            _ => String::new(),
        }
    }
}

/// The applicant or the moderator: the parts of a user the page shows.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Person {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub username: String,
    pub global_name: Option<String>,
    pub avatar: Option<String>,
}

impl Person {
    /// The display name, else the username, else the id.
    pub fn name(&self) -> String {
        self.global_name.clone().filter(|n| !n.is_empty()).or_else(|| Some(self.username.clone()).filter(|n| !n.is_empty())).unwrap_or_else(|| self.id.to_string())
    }

    /// As a user, for the avatar.
    pub fn user(&self) -> User {
        User { id: self.id, username: self.username.clone(), global_name: self.global_name.clone(), avatar: self.avatar.clone(), ..User::default() }
    }
}

/// One join request as a moderator sees it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Application {
    pub id: Id,
    /// ISO 8601.
    pub created_at: Option<String>,
    /// `SUBMITTED`, `APPROVED`, `REJECTED`.
    #[serde(deserialize_with = "null_default")]
    pub application_status: String,
    pub rejection_reason: Option<String>,
    pub user_id: Id,
    pub user: Option<Person>,
    /// Who answered it (approved or declined requests).
    pub actioned_by_user: Option<Person>,
    /// ISO 8601: when it was answered.
    pub reviewed_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub form_responses: Vec<FormAnswer>,
}

impl Application {
    /// The applicant's name: display name, else username, else the id.
    pub fn name(&self) -> String {
        self.user.as_ref().map_or_else(|| self.user_id.to_string(), Person::name)
    }

    /// The day it was sent, as "14.09.2026" (the id carries it when the field is missing).
    pub fn sent_on(&self) -> String {
        day_of(self.created_at.as_deref(), self.id)
    }

    /// The day it was answered, if it was.
    pub fn answered_on(&self) -> Option<String> {
        self.reviewed_at.as_deref().map(|t| day_of(Some(t), self.id))
    }
}

/// The local day of an ISO 8601 time, else of a snowflake.
fn day_of(iso: Option<&str>, id: Id) -> String {
    let t = iso.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&chrono::Utc)).or_else(|| chrono::DateTime::from_timestamp_millis(i64::try_from(id.timestamp_ms()).unwrap_or(0)));
    t.map_or_else(String::new, |t| t.with_timezone(&chrono::Local).format("%d.%m.%Y").to_string())
}

/// `GET /guilds/{g}/requests` answer.
#[derive(Deserialize, Default)]
#[serde(default)]
struct ListWire {
    #[serde(deserialize_with = "null_default")]
    guild_join_requests: Vec<Application>,
}

/// Why a decline reason cannot be sent, if it cannot.
pub fn reason_problem(reason: &str) -> Option<String> {
    (reason.trim().chars().count() > MAX_REASON_CHARS).then(|| format!("The reason is at most {MAX_REASON_CHARS} characters."))
}

impl ApiClient {
    /// `GET /guilds/{g}/requests?status=...&limit=100`: the first 100 of that kind.
    pub async fn join_applications(&self, guild_id: Id, filter: JoinFilter) -> Result<Vec<Application>, ApiError> {
        let mut url = Self::url(&["guilds", &guild_id.to_string(), "requests"]);
        url.query_pairs_mut().append_pair("status", filter.status()).append_pair("limit", "100");
        let wire: ListWire = json_of(self.send_admin(Method::GET, url, None, &[]).await?).await?;
        Ok(wire.guild_join_requests)
    }

    /// `PATCH /guilds/{g}/requests/id/{request}`: approve it, or decline it with an optional
    /// reason the applicant sees.
    pub async fn action_join_application(&self, guild_id: Id, request_id: Id, approve: bool, reason: Option<&str>) -> Result<(), ApiError> {
        if let Some(why) = reason.and_then(reason_problem) {
            return Err(local(&why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "requests", "id", &request_id.to_string()]);
        let mut body = json!({ "action": if approve { "APPROVED" } else { "REJECTED" } });
        if let (false, Some(r)) = (approve, reason.map(str::trim).filter(|r| !r.is_empty())) {
            body["rejection_reason"] = json!(r);
        }
        self.send_admin(Method::PATCH, url, Some(body), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_application_of_the_wire_parses() {
        let wire = r#"{"guild_join_requests":[{"id":"1241959960003477524","join_request_id":"1241959960003477524","created_at":"2024-05-20T03:45:28.965000+00:00",
            "application_status":"SUBMITTED","guild_id":"1","user_id":"7","rejection_reason":null,"last_seen":null,
            "user":{"id":"7","username":"ana","global_name":"Ana","avatar":null},
            "form_responses":[{"field_type":"TERMS","label":"Rules","values":["No spam"],"response":true},
              {"field_type":"TEXT_INPUT","label":"Why?","values":null,"response":"  I like Rust "},
              {"field_type":"MULTIPLE_CHOICE","label":"Where from?","values":["A friend","A search"],"response":1}]}],"total":1}"#;
        let list: ListWire = serde_json::from_str(wire).unwrap();
        let a = &list.guild_join_requests[0];
        assert_eq!((a.name().as_str(), a.application_status.as_str(), a.user_id), ("Ana", "SUBMITTED", Id(7)));
        assert_eq!(a.form_responses.iter().map(FormAnswer::text).collect::<Vec<_>>(), ["Agreed", "I like Rust", "A search"]);
        assert_eq!(a.sent_on().len(), 10);
        assert_eq!(a.answered_on(), None);
    }

    #[test]
    fn a_missing_user_falls_back_to_the_id() {
        let a = Application { user_id: Id(9), ..Application::default() };
        assert_eq!(a.name(), "9");
        let b = Application { user: Some(Person { username: "ben".into(), ..Person::default() }), ..Application::default() };
        assert_eq!(b.name(), "ben");
    }

    #[test]
    fn answers_without_a_value_read_empty() {
        assert_eq!(FormAnswer::default().text(), "");
        assert_eq!(FormAnswer { response: json!(false), ..FormAnswer::default() }.text(), "Did not agree");
        assert_eq!(FormAnswer { response: json!(5), ..FormAnswer::default() }.text(), "5");
    }

    #[test]
    fn a_reason_is_at_most_160_characters() {
        assert!(reason_problem(&"x".repeat(160)).is_none());
        assert!(reason_problem(&"x".repeat(161)).is_some());
    }

    #[test]
    fn the_filters_name_discords_statuses() {
        assert_eq!([JoinFilter::Pending, JoinFilter::Approved, JoinFilter::Declined].map(JoinFilter::status), ["SUBMITTED", "APPROVED", "REJECTED"]);
    }
}
