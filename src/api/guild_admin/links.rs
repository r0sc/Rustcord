//! Roles > Links: the connection requirements of a role (members get a linked role by connecting
//! accounts that pass them). The wire format follows the unofficial user-API docs: `GET` and `PUT
//! /guilds/{g}/roles/{r}/connections/configuration` (Manage Roles) carry `array[array[rule]]`, the
//! outer array OR, the inner arrays AND, a rule being `{connection_type, connection_metadata_field,
//! operator (1-8), value (a string), application_id}`; `connection_type` is `application` for an
//! app's check, else a platform. The checks an app offers are `GET
//! /applications/{app}/role-connections/metadata`. UNCONFIRMED against a live server. An answer
//! that is not an array of arrays of objects shows "can't read" and nothing is written.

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
    /// The app's metadata key (`connection_metadata_field`).
    pub key: String,
    pub name: String,
    /// The comparison (`operator`, 1-8).
    pub kind: u8,
    /// The value as the user edits it ("" for yes or no checks).
    pub value: String,
    /// `application`, or the platform the rule checks.
    pub connection_type: String,
    pub application_id: Option<Id>,
    /// The OR group: rules with the same number are AND-ed.
    pub group: usize,
    /// The object as received (None = added here): fields Rustcord does not read go back unchanged.
    pub original: Option<Value>,
}

fn id_of(v: Option<&Value>) -> Option<Id> {
    v.and_then(|a| a.as_str().and_then(|s| s.parse().ok()).or_else(|| a.as_u64())).map(Id)
}

impl Requirement {
    /// A rule of the role's configuration.
    fn parse(v: &Value, group: usize) -> Option<Requirement> {
        let key = v.get("connection_metadata_field")?.as_str()?.to_owned();
        let kind = u8::try_from(v.get("operator").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
        let connection_type = v.get("connection_type").and_then(Value::as_str).unwrap_or("application").to_owned();
        let value = match v.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        Some(Requirement { name: key.clone(), key, kind, value, connection_type, application_id: id_of(v.get("application_id")), group, original: Some(v.clone()) })
    }

    /// A check an app offers (`{key, type, name}`).
    fn parse_check(v: &Value, app: Id) -> Option<Requirement> {
        let key = v.get("key")?.as_str()?.to_owned();
        let kind = u8::try_from(v.get("type").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
        let name = v.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or(&key).to_owned();
        Some(Requirement { key, name, kind, connection_type: "application".into(), application_id: Some(app), ..Default::default() })
    }

    /// A requirement added from an app's check, with a value to start from, in OR group `group`.
    pub fn added(check: &Requirement, today: &str, group: usize) -> Requirement {
        let value = match check.kind {
            5 | 6 => today.to_owned(),
            k if is_flag(k) => String::new(),
            _ => "0".to_owned(),
        };
        Requirement { value, group, original: None, ..check.clone() }
    }

    /// The JSON to send: the object as received with `value` replaced.
    fn to_json(&self) -> Value {
        let mut o = self.original.clone().unwrap_or_else(|| {
            json!({ "connection_type": self.connection_type, "connection_metadata_field": self.key, "operator": self.kind, "application_id": self.application_id.map(|a| a.to_string()) })
        });
        // The docs give the value as a string; yes or no checks send "1".
        o["value"] = json!(if is_flag(self.kind) { "1" } else { self.value.trim() });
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
    /// The rules in order, each with its OR group.
    pub requirements: Vec<Requirement>,
    /// The checks the apps named by the rules offer (empty when none could be read).
    pub offered: Vec<Requirement>,
}

impl RoleLinks {
    /// None when the answer is not an array of arrays of objects.
    pub fn parse(raw: Value) -> Option<RoleLinks> {
        let mut requirements = Vec::new();
        for (g, group) in raw.as_array()?.iter().enumerate() {
            for rule in group.as_array()? {
                rule.as_object()?;
                requirements.extend(Requirement::parse(rule, g));
            }
        }
        Some(RoleLinks { requirements, offered: Vec::new() })
    }

    /// The apps the rules name, each once.
    pub fn apps(&self) -> Vec<Id> {
        let mut apps: Vec<Id> = Vec::new();
        for a in self.requirements.iter().filter_map(|r| r.application_id) {
            if !apps.contains(&a) {
                apps.push(a);
            }
        }
        apps
    }

    /// The `PUT` body: `edited` as OR groups of AND-ed rules (empty groups are dropped).
    pub fn body(edited: &[Requirement]) -> Value {
        let mut groups: Vec<(usize, Vec<Value>)> = Vec::new();
        for r in edited {
            match groups.iter_mut().find(|(g, _)| *g == r.group) {
                Some((_, v)) => v.push(r.to_json()),
                None => groups.push((r.group, vec![r.to_json()])),
            }
        }
        Value::Array(groups.into_iter().map(|(_, v)| Value::Array(v)).collect())
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/roles/{r}/connections/configuration`, then the checks of each app the
    /// rules name (`GET /applications/{app}/role-connections/metadata`); a failed second read only
    /// leaves that app's checks out.
    pub async fn role_links(&self, guild_id: Id, role_id: Id) -> Result<RoleLinks, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "roles", &role_id.to_string(), "connections", "configuration"]);
        let raw: Value = json_of(self.send_admin(Method::GET, url, None, &[]).await?).await?;
        let mut links = RoleLinks::parse(raw).ok_or_else(|| ApiError::Decode("the link settings have an unknown shape".into()))?;
        for app in links.apps() {
            let url = Self::url(&["applications", &app.to_string(), "role-connections", "metadata"]);
            if let Ok(resp) = self.send_admin(Method::GET, url, None, &[]).await
                && let Ok(Value::Array(list)) = json_of::<Value>(resp).await
            {
                links.offered.extend(list.iter().filter_map(|c| Requirement::parse_check(c, app)));
            }
        }
        links.name_rules();
        Ok(links)
    }

    /// `PUT /guilds/{g}/roles/{r}/connections/configuration` with `body` (`RoleLinks::body`).
    pub async fn set_role_links(&self, guild_id: Id, role_id: Id, body: Value) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "roles", &role_id.to_string(), "connections", "configuration"]);
        self.send_admin(Method::PUT, url, Some(body), &[]).await.map(drop)
    }
}

impl RoleLinks {
    /// Rules show the app's name for a check when the app offers it.
    pub fn name_rules(&mut self) {
        for r in &mut self.requirements {
            if let Some(c) = self.offered.iter().find(|c| c.key == r.key && c.application_id == r.application_id) {
                r.name = c.name.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RoleLinks {
        RoleLinks::parse(json!([
            [
                {"connection_type": "application", "connection_metadata_field": "level", "operator": 2, "value": "10", "application_id": "77", "extra": 1},
                {"connection_type": "application", "connection_metadata_field": "pro", "operator": 7, "value": "1", "application_id": "77"}
            ],
            [{"connection_type": "twitch", "connection_metadata_field": "subscribed", "operator": 7, "value": "1"}]
        ]))
        .unwrap()
    }

    #[test]
    fn groups_parse_as_or_of_and() {
        let l = sample();
        assert_eq!(l.requirements.iter().map(|r| r.group).collect::<Vec<_>>(), [0, 0, 1]);
        assert_eq!((l.requirements[0].key.as_str(), l.requirements[0].value.as_str(), l.requirements[0].kind), ("level", "10", 2));
        assert_eq!(l.requirements[2].connection_type, "twitch");
        assert_eq!(l.apps(), [Id(77)]);
        assert!(RoleLinks::parse(json!([])).unwrap().requirements.is_empty(), "a role without links answers []");
        for odd in [json!({"requirements": []}), json!([{"a": 1}]), json!([[1]]), json!("x")] {
            assert!(RoleLinks::parse(odd).is_none());
        }
    }

    #[test]
    fn saving_regroups_and_keeps_unknown_fields() {
        let l = sample();
        let mut edited = l.requirements.clone();
        edited[0].value = "12".into();
        edited.remove(1);
        let body = RoleLinks::body(&edited);
        assert_eq!(body[0][0]["value"], json!("12"));
        assert_eq!(body[0][0]["extra"], json!(1), "unknown fields go back unchanged");
        assert_eq!((body.as_array().unwrap().len(), body[1][0]["connection_type"].clone()), (2, json!("twitch")));
        edited.remove(0);
        assert_eq!(RoleLinks::body(&edited).as_array().unwrap().len(), 1, "an emptied group goes");
        assert_eq!(RoleLinks::body(&[]), json!([]));
    }

    #[test]
    fn an_added_check_starts_with_a_value_that_passes() {
        let check = |kind| Requirement { key: "k".into(), name: "K".into(), kind, application_id: Some(Id(3)), connection_type: "application".into(), ..Default::default() };
        for kind in 1..=8 {
            let r = Requirement::added(&check(kind), "2026-11-28", 1);
            assert_eq!(r.problem(), None, "type {kind}");
            assert!(r.original.is_none() && r.group == 1);
        }
        let j = Requirement::added(&check(2), "x", 0).to_json();
        assert_eq!((&j["value"], &j["operator"], &j["connection_metadata_field"], &j["application_id"], &j["connection_type"]), (&json!("0"), &json!(2), &json!("k"), &json!("3"), &json!("application")));
        assert_eq!(Requirement::added(&check(7), "x", 0).to_json()["value"], json!("1"));
    }

    #[test]
    fn values_are_checked_before_sending() {
        let r = |kind, value: &str| Requirement { kind, value: value.into(), ..Default::default() };
        assert!(r(2, "abc").problem().is_some() && r(2, "").problem().is_some());
        assert!(r(6, "28.11.2026").problem().is_some() && r(5, "2026-02-30").problem().is_some());
        assert_eq!((r(3, " 7 ").problem(), r(6, "2026-11-28").problem(), r(8, "").problem()), (None, None, None));
    }
}
