//! The application command index (`GET …/application-command-index`): every slash command a
//! person can see in a server, a DM or through the apps they installed themselves, with the
//! apps that own them. Parsed leniently (one odd entry never costs the rest) and flattened:
//! a subcommand is its own entry, as in the picker.
//!
//! The wire shape (`application_commands` + `applications`) follows Discord's documented command
//! object; the index answers themselves are unconfirmed against a live account, so every field
//! the picker needs is optional here and a missing one only hides that detail.
//!
//! OWNERSHIP: apps engineer.

use super::super::{ApiClient, ApiError, net_err};
use super::options::{option_of, CommandOption};
use crate::model::Id;
use reqwest::Method;
use serde_json::Value;

/// Commands kept per index: a very large server could answer with many thousands.
const MAX_COMMANDS: usize = 6000;
/// Command and option kinds (Discord's numbers).
const CHAT_INPUT: u8 = 1;
const USER: u8 = 2;
const MESSAGE: u8 = 3;
const SUB_COMMAND: u8 = 1;
const SUB_COMMAND_GROUP: u8 = 2;

/// Which index to ask for: a server's, one DM's or group DM's, or the apps I installed on my
/// own account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndexScope {
    Guild(Id),
    Channel(Id),
    User,
}

/// An app that owns commands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IndexApp {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    /// The app's bot user: a command limited to "the DM with the bot" works only there.
    pub bot_id: Option<Id>,
}

/// One slash command as the picker lists it: a top-level command, or a subcommand with its
/// whole path (`["role", "add"]`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slash {
    pub id: Id,
    pub app: Id,
    /// The command's version (an id), echoed back when it runs.
    pub version: String,
    /// Canonical names, what is typed and sent.
    pub path: Vec<String>,
    /// The same path in my language when the app translates it (else the canonical names).
    pub shown: Vec<String>,
    pub description: String,
    /// Names of the options that must be filled, in order (the picker's hint).
    pub required: Vec<String>,
    /// The options with a value (not subcommands, not files), as the index lists them.
    pub options: Vec<CommandOption>,
    /// Permissions a member needs (`default_member_permissions`); None = everyone. Zero = admins.
    pub needs: Option<u64>,
    /// Where it may run: 0 server, 1 the DM with the app's bot, 2 other DMs and group DMs.
    /// None = the older `dm_permission` flag decides.
    pub contexts: Option<Vec<u8>>,
    pub dm_permission: bool,
    pub nsfw: bool,
    /// A user command (type 2: "Apps" in a person's menu); `path` holds its one name.
    pub user: bool,
}

impl Slash {
    /// `/role add`, as shown.
    pub fn display(&self) -> String {
        format!("/{}", self.shown.join(" "))
    }
}

#[derive(Debug, Clone, Default)]
pub struct CommandIndex {
    pub commands: Vec<Slash>,
    pub apps: Vec<IndexApp>,
    /// The message commands (type 3: "Apps" in a message's menu, and on an image): one entry
    /// each, the name as the app wrote it (it may hold spaces), no options.
    pub messages: Vec<Slash>,
    /// The user commands (type 2: "Apps" in a person's menu): like `messages`, one entry each.
    pub users: Vec<Slash>,
}

impl CommandIndex {
    pub fn app(&self, id: Id) -> Option<&IndexApp> {
        self.apps.iter().find(|a| a.id == id)
    }

    /// `Err` only for a body that is not the index's object at all.
    pub fn parse(body: &[u8]) -> Result<Self, String> {
        let v: Value = serde_json::from_slice(body).map_err(|e| format!("not an index: {e}"))?;
        let Some(obj) = v.as_object() else { return Err("not an index".into()) };
        let list = |key: &str| obj.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let apps = list("applications").iter().filter_map(app_of).collect();
        let mut commands = Vec::new();
        let mut messages = Vec::new();
        let mut users = Vec::new();
        for c in list("application_commands") {
            let kind = c.get("type").and_then(Value::as_u64);
            if kind == Some(u64::from(MESSAGE)) {
                messages.extend(target_command(c, false));
                messages.truncate(MAX_COMMANDS);
                continue;
            }
            if kind == Some(u64::from(USER)) {
                users.extend(target_command(c, true));
                users.truncate(MAX_COMMANDS);
                continue;
            }
            flatten(c, &mut commands);
            if commands.len() >= MAX_COMMANDS {
                commands.truncate(MAX_COMMANDS);
                break;
            }
        }
        Ok(Self { commands, apps, messages, users })
    }
}

pub(super) fn id_of(v: Option<&Value>) -> Option<Id> {
    match v? {
        Value::String(s) => s.parse().ok().map(Id),
        Value::Number(n) => n.as_u64().map(Id),
        _ => None,
    }
    .filter(|id| id.0 != 0)
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn app_of(v: &Value) -> Option<IndexApp> {
    Some(IndexApp {
        id: id_of(v.get("id"))?,
        name: text(v, "name").unwrap_or_default(),
        icon: text(v, "icon").filter(|i| !i.is_empty()),
        bot_id: id_of(v.get("bot_id")),
    })
}

/// A message or user command: its own name (a space is fine, there is nothing to type), who may
/// use it and where, like a slash command's.
fn target_command(c: &Value, user: bool) -> Option<Slash> {
    let name = text(c, "name").filter(|n| !n.trim().is_empty() && n.chars().count() <= 32)?;
    let shown = text(c, "name_localized").filter(|n| !n.trim().is_empty()).unwrap_or_else(|| name.clone());
    let (version, needs, contexts, dm_permission, nsfw) = rules(c);
    Some(Slash { id: id_of(c.get("id"))?, app: id_of(c.get("application_id"))?, version, path: vec![name], shown: vec![shown], needs, contexts, dm_permission, nsfw, user, ..Slash::default() })
}

/// The version, the permissions needed, the contexts, the DM flag and the age restriction of a
/// command object (shared by slash and message commands).
fn rules(c: &Value) -> (String, Option<u64>, Option<Vec<u8>>, bool, bool) {
    let needs = match c.get("default_member_permissions") {
        Some(Value::String(s)) => s.parse().ok(),
        Some(Value::Number(n)) => n.as_u64(),
        _ => None,
    };
    let contexts = c.get("contexts").and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.as_u64().map(|n| n as u8)).collect());
    (
        id_of(c.get("version")).map(|v| v.0.to_string()).unwrap_or_default(),
        needs,
        contexts,
        c.get("dm_permission").and_then(Value::as_bool).unwrap_or(true),
        c.get("nsfw").and_then(Value::as_bool).unwrap_or(false),
    )
}

/// A name the picker may show: Discord's own rule is 1-32 lowercase letters, digits, `-`, `_`
/// (and other scripts), no spaces; anything with a space or a slash would break the typed form.
fn plain_name(n: &str) -> bool {
    !n.is_empty() && n.chars().count() <= 32 && !n.chars().any(|c| c.is_whitespace() || c == '/')
}

/// The command `c` (a chat input one) as one entry, or one per subcommand.
fn flatten(c: &Value, out: &mut Vec<Slash>) {
    let kind = c.get("type").and_then(Value::as_u64).map_or(CHAT_INPUT, |t| t as u8);
    let (Some(id), Some(app), Some(name)) = (id_of(c.get("id")), id_of(c.get("application_id")), text(c, "name")) else { return };
    if kind != CHAT_INPUT || !plain_name(&name) {
        return;
    }
    let shown = text(c, "name_localized").filter(|n| plain_name(n)).unwrap_or_else(|| name.clone());
    let (version, needs, contexts, dm_permission, nsfw) = rules(c);
    let base = Slash {
        id,
        app,
        version,
        path: vec![name],
        shown: vec![shown],
        description: text(c, "description_localized").or_else(|| text(c, "description")).unwrap_or_default(),
        needs,
        contexts,
        dm_permission,
        nsfw,
        ..Slash::default()
    };
    let options = c.get("options").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    expand(base, options, out);
}

/// `base` itself when `options` hold no subcommands (with its required options), else one entry
/// per subcommand below it, groups included.
fn expand(base: Slash, options: &[Value], out: &mut Vec<Slash>) {
    let kind = |o: &Value| o.get("type").and_then(Value::as_u64).map_or(0, |t| t as u8);
    let subs: Vec<&Value> = options.iter().filter(|o| matches!(kind(o), SUB_COMMAND | SUB_COMMAND_GROUP)).collect();
    if subs.is_empty() {
        let mut one = base;
        // The API lists required options first, which is the order they are asked in.
        one.required = options.iter().filter(|o| o.get("required").and_then(Value::as_bool) == Some(true)).filter_map(|o| text(o, "name")).collect();
        one.options = options.iter().filter_map(option_of).collect();
        out.push(one);
        return;
    }
    for s in subs {
        let Some(name) = text(s, "name").filter(|n| plain_name(n)) else { continue };
        let mut next = base.clone();
        next.path.push(name.clone());
        next.shown.push(text(s, "name_localized").filter(|n| plain_name(n)).unwrap_or(name));
        if let Some(d) = text(s, "description_localized").or_else(|| text(s, "description")).filter(|d| !d.is_empty()) {
            next.description = d;
        }
        let nested = s.get("options").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        // Groups hold subcommands; subcommands hold plain options. Depth is at most 3 on Discord's
        // side; the guard keeps a hostile answer from recursing.
        if next.path.len() <= 3 {
            expand(next, nested, out);
        }
    }
}

impl ApiClient {
    /// The command index of `scope`. One request per call; the caller decides when (the user typed
    /// `/`) and keeps the answer.
    pub async fn command_index(&self, scope: IndexScope) -> Result<CommandIndex, ApiError> {
        let url = match scope {
            IndexScope::Guild(g) => Self::url(&["guilds", &g.to_string(), "application-command-index"]),
            IndexScope::Channel(c) => Self::url(&["channels", &c.to_string(), "application-command-index"]),
            IndexScope::User => Self::url(&["users", "@me", "application-command-index"]),
        };
        let resp = self.send(Method::GET, url, None).await?;
        let bytes = resp.bytes().await.map_err(net_err)?;
        CommandIndex::parse(&bytes).map_err(ApiError::Decode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"{
      "applications":[{"id":"10","name":"Mod Bot","icon":"abc","bot_id":"11"},{"id":"20","name":"Fun","icon":null}],
      "application_commands":[
        {"id":"1","application_id":"10","type":1,"name":"ban","description":"Ban someone","default_member_permissions":"4",
         "options":[{"type":6,"name":"user","description":"who","required":true},{"type":3,"name":"why","description":"","required":false},
                    {"type":5,"name":"purge","description":"","required":true}]},
        {"id":"2","application_id":"10","type":1,"name":"role","description":"Roles","nsfw":true,
         "options":[{"type":1,"name":"add","description":"Give a role","options":[{"type":8,"name":"role","required":true}]},
                    {"type":2,"name":"bulk","description":"","options":[{"type":1,"name":"clear","description":"Clear","options":[]}]}]},
        {"id":"3","application_id":"20","type":2,"name":"Report","description":""},
        {"id":"4","application_id":"20","type":1,"name":"joke","name_localized":"witz","description":"en","description_localized":"Ein Witz","dm_permission":false,"contexts":[0]},
        {"id":"x","application_id":"20","type":1,"name":"broken id"},
        {"id":"5","application_id":"20","type":1,"name":"has space"}
      ]}"#;

    #[test]
    fn subcommands_are_their_own_entries_and_the_rest_is_kept() {
        let i = CommandIndex::parse(BODY.as_bytes()).unwrap();
        let names: Vec<String> = i.commands.iter().map(Slash::display).collect();
        assert_eq!(names, ["/ban", "/role add", "/role bulk clear", "/witz"], "user commands and bad names are left out");
        assert!(i.messages.is_empty(), "type 2 is a user command, not a message one");
        assert_eq!(i.users.iter().map(|c| (c.shown[0].as_str(), c.user)).collect::<Vec<_>>(), [("Report", true)], "kept apart, with the flag");
        let ban = &i.commands[0];
        assert_eq!((ban.id, ban.app, ban.needs), (Id(1), Id(10), Some(4)));
        assert_eq!(ban.required, ["user", "purge"]);
        assert_eq!(ban.options.iter().map(|o| (o.name.as_str(), o.kind, o.required)).collect::<Vec<_>>(), [("user", 6, true), ("why", 3, false), ("purge", 5, true)]);
        assert!(i.commands[2].options.is_empty() && i.commands[1].options[0].kind == 8, "a subcommand lists its own options"); 
        assert_eq!(i.commands[1].description, "Give a role");
        assert_eq!(i.commands[1].required, ["role"]);
        assert!(i.commands[1].nsfw, "the flag of the parent applies to its subcommands");
        assert_eq!(i.commands[3].path, ["joke"], "the typed name stays the canonical one");
        assert_eq!(i.commands[3].description, "Ein Witz");
        assert!(!i.commands[3].dm_permission && i.commands[3].contexts == Some(vec![0]));
        assert_eq!(i.app(Id(10)).map(|a| (a.name.as_str(), a.icon.as_deref(), a.bot_id)), Some(("Mod Bot", Some("abc"), Some(Id(11)))));
        assert_eq!(i.app(Id(20)).and_then(|a| a.icon.clone()), None);
    }

    #[test]
    fn message_commands_keep_their_own_names_and_rules() {
        let body = r#"{"applications":[{"id":"10","name":"Pix"}],"application_commands":[
            {"id":"1","application_id":"10","type":3,"name":"Make it sepia","default_member_permissions":"2048","contexts":[0,2],"version":"9"},
            {"id":"2","application_id":"10","type":3,"name":"Rück","name_localized":"Back","nsfw":true},
            {"id":"3","application_id":"10","type":3,"name":"  "},
            {"id":"4","application_id":"10","type":1,"name":"slash"}]}"#;
        let i = CommandIndex::parse(body.as_bytes()).unwrap();
        assert_eq!(i.commands.len(), 1, "the slash command is still listed apart");
        let m = &i.messages;
        assert_eq!(m.iter().map(|c| c.shown[0].as_str()).collect::<Vec<_>>(), ["Make it sepia", "Back"]);
        assert_eq!((m[0].id, m[0].app, m[0].needs, m[0].contexts.clone(), m[0].version.as_str()), (Id(1), Id(10), Some(2048), Some(vec![0, 2]), "9"));
        assert_eq!((m[1].path[0].as_str(), m[1].nsfw), ("Rück", true), "the canonical name is what is sent");
    }

    #[test]
    fn odd_bodies_do_not_panic() {
        assert!(CommandIndex::parse(b"[]").is_err() && CommandIndex::parse(b"").is_err());
        let empty = CommandIndex::parse(b"{}").unwrap();
        assert!(empty.commands.is_empty() && empty.apps.is_empty());
        let odd = CommandIndex::parse(br#"{"application_commands":[5,null,{"id":1}],"applications":["x"]}"#).unwrap();
        assert!(odd.commands.is_empty() && odd.apps.is_empty());
        // Numeric ids and permissions work too.
        let n = CommandIndex::parse(br#"{"application_commands":[{"id":7,"application_id":8,"name":"a","default_member_permissions":8}]}"#).unwrap();
        assert_eq!((n.commands[0].id, n.commands[0].app, n.commands[0].needs), (Id(7), Id(8), Some(8)));
    }

    #[test]
    fn a_huge_answer_is_capped() {
        let one = r#"{"id":"1","application_id":"2","name":"a"}"#;
        let body = format!(r#"{{"application_commands":[{}]}}"#, vec![one; MAX_COMMANDS + 50].join(","));
        assert_eq!(CommandIndex::parse(body.as_bytes()).unwrap().commands.len(), MAX_COMMANDS);
    }
}
