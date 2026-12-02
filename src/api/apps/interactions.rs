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
    pub const STRING: u8 = 3;
    pub const INTEGER: u8 = 4;
    pub const BOOLEAN: u8 = 5;
    pub const USER: u8 = 6;
    pub const CHANNEL: u8 = 7;
    pub const ROLE: u8 = 8;
    pub const MENTIONABLE: u8 = 9;
    pub const NUMBER: u8 = 10;
    pub const ATTACHMENT: u8 = 11;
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
    /// Asking the app for suggestions for this option (type 4) instead of running (type 2).
    pub focused: Option<String>,
    /// A message command (type 3) run on this message, or a user command (type 2, `command.user`)
    /// run on this person; its name is its only text.
    pub target: Option<Id>,
}

impl RunCommand {
    /// The request body.
    pub fn body(&self) -> Value {
        let c = &self.command;
        // A target is a message (type 3) or, for a user command, a person (type 2).
        let kind = match (self.target.is_some(), c.user) {
            (false, _) => 1,
            (true, false) => 3,
            (true, true) => 2,
        };
        let mut body = json!({
            "type": if self.focused.is_some() { 4 } else { 2 },
            "application_id": c.app,
            "channel_id": self.channel_id,
            "session_id": self.session_id,
            "nonce": self.nonce,
            "data": {
                "version": c.version,
                "id": c.id,
                "name": c.path.first(),
                "type": kind,
                "options": nest(&c.path, self.options.iter().map(|o| self.wire(o)).collect()),
                "application_command": {
                    "id": c.id,
                    "application_id": c.app,
                    "version": c.version,
                    "type": kind,
                    "name": c.path.first(),
                },
                "attachments": [],
            },
        });
        if let Some(t) = self.target {
            body["data"]["target_id"] = json!(t);
            if let Some(d) = body["data"].as_object_mut() {
                d.remove("options");
            }
        }
        if let Some(g) = self.guild_id {
            body["guild_id"] = json!(g);
        }
        body
    }
}

impl RunCommand {
    fn wire(&self, o: &OptionValue) -> Value {
        let mut v = json!({"type": o.kind, "name": o.name, "value": o.value});
        if self.focused.as_deref() == Some(o.name.as_str()) {
            v["focused"] = json!(true);
        }
        v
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
            focused: None,
            target: None,
        }
    }

    #[test]
    fn a_message_command_names_its_message_and_has_no_options() {
        let mut r = run(&["Make it sepia"], vec![]);
        r.target = Some(Id(77));
        let b = r.body();
        assert_eq!(b["type"], 2);
        let d = &b["data"];
        assert_eq!((d["type"].as_u64(), d["target_id"].as_str(), d["name"].as_str()), (Some(3), Some("77"), Some("Make it sepia")));
        assert!(d.get("options").is_none());
        assert_eq!(d["application_command"]["type"], 3);
    }

    #[test]
    fn a_user_command_names_its_person_and_has_command_type_2() {
        let mut r = run(&["Report"], vec![]);
        r.command.user = true;
        r.target = Some(Id(42));
        let b = r.body();
        assert_eq!(b["type"], 2);
        let d = &b["data"];
        assert_eq!((d["type"].as_u64(), d["target_id"].as_str(), d["name"].as_str()), (Some(2), Some("42"), Some("Report")));
        assert!(d.get("options").is_none());
        assert_eq!(d["application_command"]["type"], 2);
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
    fn asking_for_suggestions_is_type_4_with_the_typed_option_focused() {
        let mut r = run(&["find"], vec![OptionValue { name: "q".into(), kind: kind::STRING, value: json!("ra") }, OptionValue { name: "n".into(), kind: kind::INTEGER, value: json!(3) }]);
        r.focused = Some("q".into());
        let b = r.body();
        assert_eq!(b["type"], 4);
        assert_eq!(b["data"]["options"], json!([{"type": 3, "name": "q", "value": "ra", "focused": true}, {"type": 4, "name": "n", "value": 3}]));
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
