//! The audit log (`GET /guilds/{g}/audit-logs`, View Audit Log): the newest administrative
//! actions of a server, 50 per request, older ones through `before` (the id of the last entry
//! shown). The log is read only: one request when the page opens, one per filter change or
//! Load more, never on a timer. Discord keeps 45 days.
//!
//! Documented fields only: `audit_log_entries[]` (`id`, `user_id`, `target_id`, `action_type`,
//! `changes[]` of `key` / `old_value` / `new_value`, `options`, `reason`) and `users[]`. An
//! action type this table lacks is shown as "made a change" with its number.

use super::*;

/// Entries per request (Discord takes 1 to 100).
pub const PAGE: usize = 50;

/// What the log is filtered by: the person who acted and the kind of action (both optional).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuditFilter {
    pub user_id: Option<Id>,
    pub action_type: Option<u32>,
}

/// One value that changed: `old` / `new` as short text (None = not set).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub key: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditEntry {
    pub id: Id,
    pub user_id: Option<Id>,
    pub target_id: Option<Id>,
    pub action: u32,
    pub changes: Vec<Change>,
    /// `options.channel_id`: where a message was deleted or a member moved to.
    pub channel_id: Option<Id>,
    /// `options.count`: messages deleted in bulk, members pruned.
    pub count: Option<String>,
    pub reason: Option<String>,
}

/// A person named in the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditUser {
    pub id: Id,
    pub name: String,
    pub avatar: Option<String>,
}

/// One answer: the entries (newest first) and the people they name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    pub users: Vec<AuditUser>,
    /// What the other things an entry targets are called: webhooks, integrations, threads,
    /// scheduled events and AutoMod rules (the answer's own arrays), by id.
    pub names: Vec<(Id, String)>,
}

impl AuditPage {
    /// A full page means older entries may follow.
    pub fn may_have_more(&self) -> bool {
        self.entries.len() >= PAGE
    }
}

/// (type, group in the filter, filter label, sentence after the person's name; `{t}` = the target).
pub const ACTIONS: [(u32, &str, &str, &str); 68] = [
    (1, "Server", "Update server", "updated the server"),
    (10, "Channels", "Create channel", "created channel {t}"),
    (11, "Channels", "Update channel", "updated channel {t}"),
    (12, "Channels", "Delete channel", "deleted channel {t}"),
    (13, "Channels", "Add permission overwrite", "added a permission overwrite to {t}"),
    (14, "Channels", "Update permission overwrite", "changed a permission overwrite of {t}"),
    (15, "Channels", "Delete permission overwrite", "removed a permission overwrite from {t}"),
    (20, "Members", "Kick member", "kicked {t}"),
    (21, "Members", "Prune members", "pruned inactive members"),
    (22, "Members", "Ban member", "banned {t}"),
    (23, "Members", "Unban member", "unbanned {t}"),
    (24, "Members", "Update member", "updated member {t}"),
    (25, "Members", "Update member roles", "changed the roles of {t}"),
    (26, "Members", "Move member", "moved members to {c}"),
    (27, "Members", "Disconnect member", "disconnected members from voice"),
    (28, "Members", "Add bot", "added the bot {t}"),
    (30, "Roles", "Create role", "created role {t}"),
    (31, "Roles", "Update role", "updated role {t}"),
    (32, "Roles", "Delete role", "deleted role {t}"),
    (40, "Invites", "Create invite", "created invite {t}"),
    (41, "Invites", "Update invite", "updated invite {t}"),
    (42, "Invites", "Delete invite", "deleted invite {t}"),
    (50, "Webhooks", "Create webhook", "created webhook {t}"),
    (51, "Webhooks", "Update webhook", "updated webhook {t}"),
    (52, "Webhooks", "Delete webhook", "deleted webhook {t}"),
    (60, "Emoji", "Create emoji", "added emoji {t}"),
    (61, "Emoji", "Update emoji", "renamed emoji {t}"),
    (62, "Emoji", "Delete emoji", "deleted emoji {t}"),
    (72, "Messages", "Delete message", "deleted a message by {t} in {c}"),
    (73, "Messages", "Delete messages in bulk", "deleted messages in bulk in {c}"),
    (74, "Messages", "Pin message", "pinned a message by {t} in {c}"),
    (75, "Messages", "Unpin message", "unpinned a message by {t} in {c}"),
    (80, "Integrations", "Add integration", "added integration {t}"),
    (81, "Integrations", "Update integration", "updated integration {t}"),
    (82, "Integrations", "Remove integration", "removed integration {t}"),
    (83, "Stages", "Start stage", "started a stage in {c}"),
    (84, "Stages", "Update stage", "updated the stage in {c}"),
    (85, "Stages", "End stage", "ended the stage in {c}"),
    (90, "Stickers", "Create sticker", "added sticker {t}"),
    (91, "Stickers", "Update sticker", "updated sticker {t}"),
    (92, "Stickers", "Delete sticker", "deleted sticker {t}"),
    (100, "Events", "Create event", "created event {t}"),
    (101, "Events", "Update event", "updated event {t}"),
    (102, "Events", "Delete event", "deleted event {t}"),
    (110, "Threads", "Create thread", "created thread {t}"),
    (111, "Threads", "Update thread", "updated thread {t}"),
    (112, "Threads", "Delete thread", "deleted thread {t}"),
    (121, "Apps", "Update app command permissions", "changed app command permissions"),
    (130, "Soundboard", "Add sound", "added sound {t}"),
    (131, "Soundboard", "Update sound", "updated sound {t}"),
    (132, "Soundboard", "Delete sound", "deleted sound {t}"),
    (140, "AutoMod", "Create rule", "created AutoMod rule {t}"),
    (141, "AutoMod", "Update rule", "updated AutoMod rule {t}"),
    (142, "AutoMod", "Delete rule", "deleted AutoMod rule {t}"),
    (143, "AutoMod", "Block message", "blocked a message by {t}"),
    (144, "AutoMod", "Flag message", "flagged a message by {t}"),
    (145, "AutoMod", "Time out member", "timed out {t} by AutoMod"),
    (150, "Creator", "Update monetization", "updated the server's monetization settings"),
    (151, "Creator", "Monetization terms", "accepted the monetization terms"),
    (163, "Onboarding", "Create question", "added an onboarding question"),
    (164, "Onboarding", "Update question", "updated an onboarding question"),
    (165, "Onboarding", "Delete question", "deleted an onboarding question"),
    (166, "Onboarding", "Set up onboarding", "set up onboarding"),
    (167, "Onboarding", "Update onboarding", "updated onboarding"),
    (190, "Server guide", "Create server guide", "set up the server guide"),
    (191, "Server guide", "Update server guide", "updated the server guide"),
    (192, "Voice", "Set voice channel status", "set the status of {c}"),
    (193, "Voice", "Clear voice channel status", "cleared the status of {c}"),
];

/// The table row of an action type.
fn row(action: u32) -> Option<&'static (u32, &'static str, &'static str, &'static str)> {
    ACTIONS.iter().find(|r| r.0 == action)
}

/// The filter's label of an action type.
pub fn action_label(action: u32) -> String {
    row(action).map_or_else(|| format!("Action {action}"), |r| r.2.to_owned())
}

/// The sentence after the person's name, with `target` and `channel` put in.
pub fn sentence(action: u32, target: &str, channel: &str) -> String {
    let Some(r) = row(action) else { return format!("made a change (action {action})") };
    let (t, c) = (if target.is_empty() { "an item" } else { target }, if channel.is_empty() { "a channel" } else { channel });
    r.3.replace("{t}", t).replace("{c}", c)
}

/// Short text of one changed value; role lists show the role names.
fn value_text(v: &Value) -> Option<String> {
    let s = match v {
        Value::Null => return None,
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a.iter().filter_map(value_text).collect::<Vec<_>>().join(", "),
        Value::Object(o) => o.get("name").and_then(value_text).unwrap_or_else(|| "(object)".to_owned()),
    };
    let s = s.trim().to_owned();
    if s.is_empty() {
        None
    } else if s.chars().count() > 120 {
        Some(format!("{}…", s.chars().take(120).collect::<String>()))
    } else {
        Some(s)
    }
}

/// A snowflake sent as a string; "0" counts as none.
pub(super) fn id_of(v: Option<&Value>) -> Option<Id> {
    v.and_then(Value::as_str).and_then(|s| s.parse().ok()).map(Id).filter(|i| !i.is_zero())
}

fn parse_entry(v: &Value) -> Option<AuditEntry> {
    let id = id_of(v.get("id"))?;
    let changes = v.get("changes").and_then(Value::as_array).map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|c| {
                let key = c.get("key")?.as_str()?.to_owned();
                Some(Change { key, old: c.get("old_value").and_then(value_text), new: c.get("new_value").and_then(value_text) })
            })
            .collect()
    });
    let opt = |k: &str| v.get("options").and_then(|o| o.get(k));
    Some(AuditEntry {
        id,
        user_id: id_of(v.get("user_id")),
        target_id: id_of(v.get("target_id")),
        action: v.get("action_type").and_then(Value::as_u64).and_then(|a| u32::try_from(a).ok()).unwrap_or(0),
        changes,
        channel_id: id_of(opt("channel_id")),
        count: opt("count").and_then(Value::as_str).map(str::to_owned),
        reason: v.get("reason").and_then(Value::as_str).map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned),
    })
}

/// Reads an answer; entries and users without an id are dropped.
pub fn parse_page(v: &Value) -> AuditPage {
    let entries = v.get("audit_log_entries").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(parse_entry).collect());
    let users = v.get("users").and_then(Value::as_array).map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|u| {
                let name = ["global_name", "username"].iter().find_map(|k| u.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))?;
                Some(AuditUser { id: id_of(u.get("id"))?, name: name.to_owned(), avatar: u.get("avatar").and_then(Value::as_str).map(str::to_owned) })
            })
            .collect()
    });
    let names = ["webhooks", "integrations", "threads", "guild_scheduled_events", "auto_moderation_rules"]
        .iter()
        .flat_map(|k| v.get(*k).and_then(Value::as_array).into_iter().flatten())
        .filter_map(|o| Some((id_of(o.get("id"))?, o.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty())?.to_owned())))
        .collect();
    AuditPage { entries, users, names }
}

/// The request's query: `limit`, then only the filters set and `before`.
pub fn query(filter: AuditFilter, before: Option<Id>) -> Vec<(&'static str, String)> {
    let mut q = vec![("limit", PAGE.to_string())];
    if let Some(u) = filter.user_id {
        q.push(("user_id", u.to_string()));
    }
    if let Some(a) = filter.action_type {
        q.push(("action_type", a.to_string()));
    }
    if let Some(b) = before {
        q.push(("before", b.to_string()));
    }
    q
}

impl ApiClient {
    /// `GET /guilds/{g}/audit-logs` (View Audit Log): one page, newest first.
    pub async fn audit_log(&self, guild_id: Id, filter: AuditFilter, before: Option<Id>) -> Result<AuditPage, ApiError> {
        let mut url = Self::url(&["guilds", &guild_id.to_string(), "audit-logs"]);
        url.query_pairs_mut().extend_pairs(query(filter, before));
        let v: Value = self.admin_json(Method::GET, url).await?;
        Ok(parse_page(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_read_the_documented_fields() {
        let v = json!({
            "audit_log_entries": [
                { "id": "100", "user_id": "5", "target_id": "6", "action_type": 22, "reason": " spam ", "changes": [] },
                { "id": "99", "user_id": "5", "target_id": "7", "action_type": 25, "changes": [
                    { "key": "$add", "new_value": [{ "id": "1", "name": "Mods" }, { "id": "2", "name": "Helpers" }] },
                    { "key": "nick", "old_value": "a", "new_value": null } ] },
                { "id": "98", "action_type": 72, "options": { "channel_id": "30", "count": "3" } },
                { "user_id": "5", "action_type": 1 }
            ],
            "users": [ { "id": "5", "username": "ann", "global_name": "Ann" }, { "id": "6", "username": "bob", "avatar": "abc" }, { "username": "no id" } ]
        });
        let p = parse_page(&v);
        assert_eq!(p.entries.len(), 3, "an entry without an id is dropped");
        assert_eq!((p.entries[0].action, p.entries[0].reason.as_deref(), p.entries[0].target_id), (22, Some("spam"), Some(Id(6))));
        let c = &p.entries[1].changes;
        assert_eq!((c[0].key.as_str(), c[0].new.as_deref(), c[1].old.as_deref(), c[1].new.clone()), ("$add", Some("Mods, Helpers"), Some("a"), None));
        assert_eq!((p.entries[2].channel_id, p.entries[2].count.as_deref()), (Some(Id(30)), Some("3")));
        assert_eq!(p.users.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Ann", "bob"], "global name first, then user name");
        assert_eq!(p.users[1].avatar.as_deref(), Some("abc"));
    }

    #[test]
    fn the_answers_other_arrays_name_what_entries_target() {
        let v = json!({
            "audit_log_entries": [],
            "webhooks": [{ "id": "11", "name": "Deploys" }, { "id": "12", "name": " " }],
            "integrations": [{ "id": "13", "name": "Twitch" }],
            "threads": [{ "id": "14", "name": "Ideas" }],
            "guild_scheduled_events": [{ "id": "15", "name": "Game night" }],
            "auto_moderation_rules": [{ "id": "16", "name": "No links" }, { "name": "no id" }]
        });
        let names = parse_page(&v).names;
        assert_eq!(names.iter().map(|(i, n)| (i.0, n.as_str())).collect::<Vec<_>>(), [(11, "Deploys"), (13, "Twitch"), (14, "Ideas"), (15, "Game night"), (16, "No links")]);
        assert!(parse_page(&json!({ "webhooks": null })).names.is_empty());
    }

    #[test]
    fn sentences_name_the_target_and_know_unknown_actions() {
        assert_eq!(sentence(22, "@bob", ""), "banned @bob");
        assert_eq!(sentence(83, "", "#stage"), "started a stage in #stage");
        assert_eq!(sentence(72, "@bob", "#general"), "deleted a message by @bob in #general");
        assert_eq!(sentence(72, "", ""), "deleted a message by an item in a channel");
        assert_eq!(sentence(999, "x", ""), "made a change (action 999)");
        assert_eq!(action_label(22), "Ban member");
        assert_eq!((sentence(165, "", ""), sentence(191, "", "")), ("deleted an onboarding question".to_owned(), "updated the server guide".to_owned()));
        assert_eq!(action_label(999), "Action 999");
    }

    #[test]
    fn the_action_table_has_no_duplicates() {
        let mut ids: Vec<u32> = ACTIONS.iter().map(|r| r.0).collect();
        ids.dedup();
        assert_eq!(ids.len(), ACTIONS.len());
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "sorted, so the filter lists them in Discord's order");
    }

    #[test]
    fn the_query_carries_only_the_filters_set() {
        let q = |f, b| query(f, b).into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        assert_eq!(q(AuditFilter::default(), None), "limit=50");
        assert_eq!(q(AuditFilter { user_id: Some(Id(5)), action_type: Some(22) }, Some(Id(9))), "limit=50&user_id=5&action_type=22&before=9");
    }

    #[test]
    fn long_values_are_cut_and_empty_ones_are_none() {
        assert_eq!(value_text(&json!("  ")), None);
        assert_eq!(value_text(&json!(true)).as_deref(), Some("yes"));
        assert_eq!(value_text(&json!("x".repeat(200))).unwrap().chars().count(), 121);
        assert_eq!(value_text(&json!({ "name": "Mods" })).as_deref(), Some("Mods"));
    }

    #[test]
    fn a_full_page_may_have_more() {
        let entry = AuditEntry { id: Id(1), ..AuditEntry::default() };
        assert!(!AuditPage { entries: vec![entry.clone(); PAGE - 1], users: vec![], names: vec![] }.may_have_more());
        assert!(AuditPage { entries: vec![entry; PAGE], users: vec![], names: vec![] }.may_have_more());
    }
}
