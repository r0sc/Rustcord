//! Running a slash command: one `POST /interactions` (type 2) on the user's Enter, with the
//! nonce the gateway answers with (`INTERACTION_CREATE`, `_SUCCESS`, `_FAILURE`) and the gateway
//! session id. Nothing retries; the answer is the app's reply message.
//!
//! The body follows what the web client posts. It has not been compared with a live capture, so
//! a reduced `application_command` (id, application, version, name) is sent and a rejection is
//! shown to the user as the server's own words.
//!
//! OWNERSHIP: apps engineer.

use super::super::{ApiClient, ApiError};
use super::Slash;
use crate::model::Id;
use reqwest::Method;
use serde_json::{json, Value};

/// Option kinds (Discord's numbers).
pub mod kind {
    pub const SUB_COMMAND: u8 = 1;
    pub const SUB_COMMAND_GROUP: u8 = 2;
    #[cfg(test)]
    pub const USER: u8 = 6;
}

/// One filled option: the canonical name, its kind and the value as the API wants it (ids as
/// strings, numbers as numbers).
#[derive(Debug, Clone, PartialEq)]
pub struct OptionValue {
    pub name: String,
    pub kind: u8,
    pub value: Value,
}

/// A command the user ran from the composer.
#[derive(Debug, Clone)]
pub struct RunCommand {
    pub guild_id: Option<Id>,
    pub channel_id: Id,
    /// The gateway `session_id` of this login.
    pub session_id: String,
    pub nonce: String,
    pub command: Slash,
    pub options: Vec<OptionValue>,
}

impl RunCommand {
    /// The request body.
    pub fn body(&self) -> Value {
        let c = &self.command;
        let mut body = json!({
            "type": 2,
            "application_id": c.app,
            "channel_id": self.channel_id,
            "session_id": self.session_id,
            "nonce": self.nonce,
            "data": {
                "version": c.version,
                "id": c.id,
                "name": c.path.first(),
                "type": 1,
                "options": nest(&c.path, self.options.iter().map(OptionValue::wire).collect()),
                "application_command": {
                    "id": c.id,
                    "application_id": c.app,
                    "version": c.version,
                    "type": 1,
                    "name": c.path.first(),
                },
                "attachments": [],
            },
        });
        if let Some(g) = self.guild_id {
            body["guild_id"] = json!(g);
        }
        body
    }
}

impl OptionValue {
    fn wire(&self) -> Value {
        json!({"type": self.kind, "name": self.name, "value": self.value})
    }
}

/// `leaf` wrapped in the command's subcommand group and subcommand (`["role","add"]` gives
/// `[{"type":1,"name":"add","options":leaf}]`).
fn nest(path: &[String], leaf: Vec<Value>) -> Vec<Value> {
    let mut options = leaf;
    for (i, name) in path.iter().enumerate().skip(1).rev() {
        let kind = if i + 1 == path.len() { kind::SUB_COMMAND } else { kind::SUB_COMMAND_GROUP };
        options = vec![json!({"type": kind, "name": name, "options": options})];
    }
    options
}

impl ApiClient {
    /// `POST /interactions`: 204 when Discord took it; the app's answer follows on the gateway.
    pub async fn interaction(&self, run: &RunCommand) -> Result<(), ApiError> {
        self.send(Method::POST, Self::url(&["interactions"]), Some(run.body())).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(path: &[&str], options: Vec<OptionValue>) -> RunCommand {
        let p: Vec<String> = path.iter().map(|s| (*s).to_owned()).collect();
        RunCommand {
            guild_id: Some(Id(1)),
            channel_id: Id(2),
            session_id: "sess".into(),
            nonce: "99".into(),
            command: Slash { id: Id(5), app: Id(7), version: "6".into(), shown: p.clone(), path: p, ..Default::default() },
            options,
        }
    }

    #[test]
    fn a_plain_command_body() {
        let b = run(&["help"], vec![]).body();
        assert_eq!((b["type"].as_u64(), b["application_id"].as_str(), b["channel_id"].as_str(), b["guild_id"].as_str()), (Some(2), Some("7"), Some("2"), Some("1")));
        assert_eq!((b["session_id"].as_str(), b["nonce"].as_str()), (Some("sess"), Some("99")));
        let d = &b["data"];
        assert_eq!((d["id"].as_str(), d["version"].as_str(), d["name"].as_str(), d["type"].as_u64()), (Some("5"), Some("6"), Some("help"), Some(1)));
        assert_eq!(d["options"], json!([]));
        assert_eq!(d["application_command"]["id"].as_str(), Some("5"));
    }

    #[test]
    fn subcommands_wrap_the_options_and_a_dm_has_no_guild() {
        let opt = OptionValue { name: "member".into(), kind: kind::USER, value: json!("42") };
        let mut r = run(&["role", "add"], vec![opt.clone()]);
        r.guild_id = None;
        let b = r.body();
        assert!(b.get("guild_id").is_none());
        assert_eq!(b["data"]["name"], "role");
        assert_eq!(b["data"]["options"], json!([{"type": 1, "name": "add", "options": [{"type": 6, "name": "member", "value": "42"}]}]));
        let b = run(&["admin", "role", "add"], vec![opt]).body();
        assert_eq!(b["data"]["options"][0]["type"], 2);
        assert_eq!(b["data"]["options"][0]["options"][0]["type"], 1);
        assert_eq!(b["data"]["options"][0]["options"][0]["options"][0]["name"], "member");
    }
}
