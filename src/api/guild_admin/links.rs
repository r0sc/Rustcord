//! Roles > Links: the connection requirements of a role (members get a linked role by connecting
//! accounts that pass them). UNCONFIRMED wire format: the routes are the ones the web client is
//! known to use (`GET` and `PUT /guilds/{g}/roles/{r}/connections/configuration`, and the
//! documented `GET /applications/{app}/role-connections/metadata` for the checks an app offers),
//! but no real payload has been captured. So the tab shows only what parses: a `requirements`
//! array of `{key, type, name, value}` and an `application_id`; saving sends the answer back
//! with the requirements edited and every other field as it came. A role whose answer does not
//! parse shows "Rustcord can't read this role's link settings" and nothing is written.

use super::{ApiClient, ApiError, json_of};
use crate::model::Id;
use reqwest::Method;
use serde_json::{Value, json};

/// How an app's check compares (`ApplicationRoleConnectionMetadataType`, 1-8).
pub fn comparison(kind: u8) -> &'static str {
    match kind {
        1 => "is at most",
        2 => "is at least",
        3 => "is exactly",
        4 => "is not",
        5 => "is on or before",
        6 => "is on or after",
        7 => "is true",
        8 => "is not true",
        _ => "meets",
    }
}

/// Yes or no checks (types 7 and 8) have no value to type.
pub fn is_flag(kind: u8) -> bool {
    matches!(kind, 7 | 8)
}

/// One requirement of a role, or one check an app offers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Requirement {
    pub key: String,
    pub name: String,
    pub kind: u8,
    /// The value as the user edits it ("" for yes or no checks).
    pub value: String,
    /// The object as received (None = added here): fields Rustcord does not read go back unchanged.
    pub original: Option<Value>,
}

impl Requirement {
    fn parse(v: &Value) -> Option<Requirement> {
        let key = v.get("key")?.as_str()?.to_owned();
        let kind = u8::try_from(v.get("type").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
        let name = v.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or(&key).to_owned();
        let value = match v.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        Some(Requirement { key, name, kind, value, original: Some(v.clone()) })
    }

    /// A requirement added from an app's check, with a value to start from.
    pub fn added(check: &Requirement, today: &str) -> Requirement {
        let value = match check.kind {
            5 | 6 => today.to_owned(),
            k if is_flag(k) => String::new(),
            _ => "0".to_owned(),
        };
        Requirement { value, original: None, ..check.clone() }
    }

    /// The JSON to send: the object as received with `value` replaced (a number stays a number).
    fn to_json(&self) -> Value {
        let mut o = self.original.clone().unwrap_or_else(|| json!({ "key": self.key, "type": self.kind, "name": self.name }));
        let t = self.value.trim();
        // Whole-number checks send a number, dates a string, yes or no checks true.
        o["value"] = match t.parse::<i64>() {
            _ if is_flag(self.kind) => json!(true),
            Ok(n) if !matches!(self.kind, 5 | 6) => json!(n),
            _ => json!(t),
        };
        o
    }

    /// Whether the value can be sent.
    pub fn problem(&self) -> Option<&'static str> {
        let t = self.value.trim();
        match self.kind {
            k if is_flag(k) => None,
            5 | 6 => (!valid_date(t)).then_some("Dates look like 2026-11-28."),
            _ => t.parse::<i64>().is_err().then_some("Use a whole number."),
        }
    }
}

/// `YYYY-MM-DD`.
fn valid_date(t: &str) -> bool {
    chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").is_ok()
}

/// The link settings of one role, as far as they parse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RoleLinks {
    /// The answer as received.
    pub raw: Value,
    pub application_id: Option<Id>,
    pub requirements: Vec<Requirement>,
    /// The checks the connected app offers (empty when none could be read).
    pub offered: Vec<Requirement>,
}

impl RoleLinks {
    /// None when the answer is not an object with a `requirements` array.
    pub fn parse(raw: Value) -> Option<RoleLinks> {
        let list = raw.get("requirements")?.as_array()?;
        let requirements = list.iter().filter_map(Requirement::parse).collect();
        let application_id = raw.get("application_id").and_then(|a| a.as_str().and_then(|s| s.parse().ok()).or_else(|| a.as_u64())).map(Id);
        Some(RoleLinks { raw, application_id, requirements, offered: Vec::new() })
    }

    /// The `PUT` body: the answer with its requirements replaced by `edited`.
    pub fn body(&self, edited: &[Requirement]) -> Value {
        let mut body = self.raw.clone();
        body["requirements"] = Value::Array(edited.iter().map(Requirement::to_json).collect());
        body
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/roles/{r}/connections/configuration`, then the app's checks
    /// (`GET /applications/{app}/role-connections/metadata`) when it names one; a failed second
    /// read only leaves the list of checks empty.
    pub async fn role_links(&self, guild_id: Id, role_id: Id) -> Result<RoleLinks, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "roles", &role_id.to_string(), "connections", "configuration"]);
        let raw: Value = json_of(self.send_admin(Method::GET, url, None, &[]).await?).await?;
        let mut links = RoleLinks::parse(raw).ok_or_else(|| ApiError::Decode("the link settings have an unknown shape".into()))?;
        if let Some(app) = links.application_id {
            let url = Self::url(&["applications", &app.to_string(), "role-connections", "metadata"]);
            if let Ok(resp) = self.send_admin(Method::GET, url, None, &[]).await
                && let Ok(Value::Array(list)) = json_of::<Value>(resp).await
            {
                links.offered = list.iter().filter_map(Requirement::parse).collect();
            }
        }
        Ok(links)
    }

    /// `PUT /guilds/{g}/roles/{r}/connections/configuration` with `body` (`RoleLinks::body`).
    pub async fn set_role_links(&self, guild_id: Id, role_id: Id, body: Value) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "roles", &role_id.to_string(), "connections", "configuration"]);
        self.send_admin(Method::PUT, url, Some(body), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RoleLinks {
        RoleLinks::parse(json!({
            "role_id": "5", "application_id": "77", "extra": {"keep": true},
            "requirements": [
                {"key": "level", "type": 2, "name": "Level", "value": 10},
                {"key": "since", "type": 6, "name": "Member since", "value": "2024-01-01"},
                {"key": "pro", "type": 7, "name": "Pro", "value": true},
                {"type": 1}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn requirements_parse_and_unreadable_ones_are_skipped() {
        let l = sample();
        assert_eq!(l.application_id, Some(Id(77)));
        assert_eq!(l.requirements.len(), 3, "the one without a key is dropped");
        assert_eq!((l.requirements[0].name.as_str(), l.requirements[0].value.as_str(), l.requirements[0].kind), ("Level", "10", 2));
        assert!(RoleLinks::parse(json!({"foo": 1})).is_none() && RoleLinks::parse(json!([])).is_none());
        assert!(RoleLinks::parse(json!({"requirements": []})).unwrap().requirements.is_empty());
    }

    #[test]
    fn saving_keeps_unknown_fields_and_value_types() {
        let l = sample();
        let mut edited = l.requirements.clone();
        edited[0].value = "12".into();
        edited.remove(2);
        let body = l.body(&edited);
        assert_eq!(body["extra"], json!({"keep": true}), "unknown fields go back unchanged");
        assert_eq!(body["requirements"][0]["value"], json!(12), "a number stays a number");
        assert_eq!(body["requirements"][1]["value"], json!("2024-01-01"));
        assert_eq!(body["requirements"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn an_added_check_starts_with_a_value_that_passes() {
        let check = |kind| Requirement { key: "k".into(), name: "K".into(), kind, ..Default::default() };
        for kind in 1..=8 {
            let r = Requirement::added(&check(kind), "2026-11-28");
            assert_eq!(r.problem(), None, "type {kind}");
            assert!(r.original.is_none());
        }
        assert_eq!(Requirement::added(&check(7), "x").to_json()["value"], json!(true));
        assert_eq!(Requirement::added(&check(2), "x").to_json()["value"], json!(0));
    }

    #[test]
    fn values_are_checked_before_sending() {
        let r = |kind, value: &str| Requirement { kind, value: value.into(), ..Default::default() };
        assert!(r(2, "abc").problem().is_some() && r(2, "").problem().is_some());
        assert!(r(6, "28.11.2026").problem().is_some() && r(5, "2026-02-30").problem().is_some());
        assert_eq!((r(3, " 7 ").problem(), r(6, "2026-11-28").problem(), r(8, "").problem()), (None, None, None));
    }
}
