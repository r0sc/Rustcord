//! An app's command permissions in one server (Server settings > Integrations > an app): who may
//! use the app's commands and where. `GET /applications/{app}/guilds/{g}/commands/permissions`
//! answers every entry of the server at once (the app-wide one under the app's id, each command
//! with overrides under its own id); one command is saved by one
//! `PUT /applications/{app}/guilds/{g}/commands/{cmd}/permissions {"permissions":[…]}`, and the
//! app-wide entry by the same PUT with the app's id as `{cmd}`.
//!
//! UNCONFIRMED live: Discord documents these routes for bearer tokens; whether a user token may
//! read or write them, and the exact bodies, are not captured. The page is built behind the
//! parsed answer and shows Discord's own refusal when it comes.
//!
//! Two ids are special inside an entry: the @everyone role has the server's id, and "All
//! channels" has the server's id minus one.
//!
//! OWNERSHIP: server engineer.

use super::super::{ApiClient, ApiError, net_err};
use crate::model::Id;
use reqwest::Method;
use serde_json::{Value, json};

/// Overrides one command may hold (Discord's limit).
pub const MAX_OVERRIDES: usize = 100;
/// `type` of an override: a role, a member, a channel.
pub const ROLE: u8 = 1;
pub const USER: u8 = 2;
pub const CHANNEL: u8 = 3;

/// One allow or deny for a role, a member or a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Override {
    pub id: Id,
    pub kind: u8,
    pub allow: bool,
}

/// The overrides of one entry: a command's id, or the app's id for the app-wide entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandPerms {
    pub id: Id,
    pub overrides: Vec<Override>,
}

/// The @everyone role of a server.
pub fn everyone(guild_id: Id) -> Id {
    guild_id
}

/// "All channels": the server's id minus one.
pub fn all_channels(guild_id: Id) -> Id {
    Id(guild_id.0.saturating_sub(1))
}

fn id_of(v: Option<&Value>) -> Option<Id> {
    match v? {
        Value::String(s) => s.parse().ok().map(Id),
        Value::Number(n) => n.as_u64().map(Id),
        _ => None,
    }
    .filter(|id| id.0 != 0)
}

/// Reads the answer leniently: an odd entry or override is dropped, never the rest; an entry for
/// another app is ignored. `Err` only for a body that is not a list.
pub fn parse(body: &[u8], app: Id) -> Result<Vec<CommandPerms>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("not a list of permissions: {e}"))?;
    let Some(list) = v.as_array() else { return Err("not a list of permissions".into()) };
    let mut out: Vec<CommandPerms> = Vec::new();
    for e in list {
        let Some(id) = id_of(e.get("id")) else { continue };
        if id_of(e.get("application_id")).is_some_and(|a| a != app) {
            continue;
        }
        let overrides = e.get("permissions").and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter().filter_map(|o| {
            let kind = o.get("type").and_then(Value::as_u64).and_then(|t| u8::try_from(t).ok()).filter(|t| (ROLE..=CHANNEL).contains(t))?;
            Some(Override { id: id_of(o.get("id"))?, kind, allow: o.get("permission").and_then(Value::as_bool)? })
        });
        let mut kept: Vec<Override> = Vec::new();
        for o in overrides.take(MAX_OVERRIDES) {
            // A repeated target keeps its first answer.
            if !kept.iter().any(|k| (k.id, k.kind) == (o.id, o.kind)) {
                kept.push(o);
            }
        }
        let overrides = kept;
        if let Some(old) = out.iter_mut().find(|p| p.id == id) {
            old.overrides = overrides;
        } else {
            out.push(CommandPerms { id, overrides });
        }
    }
    Ok(out)
}

/// The PUT body.
pub fn put_body(overrides: &[Override]) -> Value {
    let list: Vec<Value> = overrides.iter().take(MAX_OVERRIDES).map(|o| json!({ "id": o.id.to_string(), "type": o.kind, "permission": o.allow })).collect();
    json!({ "permissions": list })
}

impl ApiClient {
    /// Every entry of `app` in the server, one request.
    pub async fn command_permissions(&self, app: Id, guild_id: Id) -> Result<Vec<CommandPerms>, ApiError> {
        let url = Self::url(&["applications", &app.to_string(), "guilds", &guild_id.to_string(), "commands", "permissions"]);
        let bytes = self.send(Method::GET, url, None).await?.bytes().await.map_err(net_err)?;
        parse(&bytes, app).map_err(ApiError::Decode)
    }

    /// Replaces one entry (`entry`: a command's id, or the app's id for the app-wide one). An
    /// empty list gives the command back the app's own rules.
    pub async fn set_command_permissions(&self, app: Id, guild_id: Id, entry: Id, overrides: &[Override]) -> Result<(), ApiError> {
        let url = Self::url(&["applications", &app.to_string(), "guilds", &guild_id.to_string(), "commands", &entry.to_string(), "permissions"]);
        self.send(Method::PUT, url, Some(put_body(overrides))).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_read_leniently() {
        let body = br#"[
          {"id":"5","application_id":"9","guild_id":"1","permissions":[
             {"id":"1","type":1,"permission":false},{"id":"77","type":2,"permission":true},
             {"id":"0","type":3,"permission":true},{"id":"8","type":9,"permission":true},{"id":"8","type":3},
             {"id":"1","type":1,"permission":true}]},
          {"id":"9","application_id":"9","permissions":[]},
          {"id":"6","application_id":"8","permissions":[{"id":"1","type":1,"permission":true}]},
          {"id":"x"}, 7]"#;
        let p = parse(body, Id(9)).unwrap();
        assert_eq!(p.len(), 2, "another app's entry and odd ones are left out");
        assert_eq!(p[0].overrides, [Override { id: Id(1), kind: ROLE, allow: false }, Override { id: Id(77), kind: USER, allow: true }]);
        assert_eq!(p[1], CommandPerms { id: Id(9), overrides: vec![] });
        assert!(parse(b"{}", Id(9)).is_err() && parse(b"", Id(9)).is_err());
    }

    #[test]
    fn the_body_and_the_special_ids() {
        let b = put_body(&[Override { id: Id(1), kind: ROLE, allow: false }, Override { id: Id(2), kind: CHANNEL, allow: true }]);
        assert_eq!(b, json!({"permissions":[{"id":"1","type":1,"permission":false},{"id":"2","type":3,"permission":true}]}));
        assert_eq!(put_body(&[]), json!({"permissions":[]}));
        assert_eq!((everyone(Id(50)), all_channels(Id(50))), (Id(50), Id(49)));
        let many = vec![Override { id: Id(1), kind: ROLE, allow: true }; MAX_OVERRIDES + 5];
        assert_eq!(put_body(&many)["permissions"].as_array().unwrap().len(), MAX_OVERRIDES);
    }
}
