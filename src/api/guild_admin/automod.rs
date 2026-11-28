//! Server settings > AutoMod: the server's rules (`GET /guilds/{g}/auto-moderation/rules`,
//! `POST` to make one, `PATCH` and `DELETE .../rules/{id}`; Manage Server) and the form that
//! turns into one request body. The list is kept in `ServerExtras`; the page asks again after
//! each write (the gateway's AUTO_MODERATION_RULE_* events are not read). The timeout action
//! also needs Moderate Members.
//!
//! A rule is one of five kinds (`RuleKind`), each with its own settings and the responses
//! Discord allows for it. Limits are Discord's: 6 keyword rules and one of every other kind, 1000
//! keywords of 60 characters, 10 regular expressions of 260, 100 allowed words (1000 for the
//! commonly flagged words), at most 50 mentions, 20 exempt roles and 50 exempt channels, a
//! custom message of 150 characters, a timeout of up to four weeks.
// UNCONFIRMED: the field names follow the public API reference and userdoccers; no payload of the
// web client was captured. A trigger type this file does not know is listed, not editable.

use super::{ApiClient, ApiError, json_of};
use crate::model::{Id, null_default};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const KEYWORD: u8 = 1;
const SPAM: u8 = 3;
const PRESET: u8 = 4;
const MENTION: u8 = 5;
const PROFILE: u8 = 6;

const BLOCK_MESSAGE: u8 = 1;
const SEND_ALERT: u8 = 2;
const TIMEOUT: u8 = 3;
const BLOCK_MEMBER: u8 = 4;

pub const MAX_KEYWORDS: usize = 1000;
pub const MAX_KEYWORD_CHARS: usize = 60;
pub const MAX_REGEX: usize = 10;
pub const MAX_REGEX_CHARS: usize = 260;
pub const MAX_MENTIONS: u32 = 50;
pub const MAX_EXEMPT_ROLES: usize = 20;
pub const MAX_EXEMPT_CHANNELS: usize = 50;
pub const MAX_MESSAGE_CHARS: usize = 150;
pub const MAX_NAME_CHARS: usize = 100;
/// Four weeks, the longest timeout Discord takes.
pub const MAX_TIMEOUT_SECS: u32 = 2_419_200;

/// The commonly flagged word lists: (id Discord knows them by, name, what it holds).
pub const PRESETS: [(u8, &str, &str); 3] = [
    (1, "Profanity", "Words that may be forms of swearing or cursing."),
    (2, "Sexual content", "Words that refer to sexually explicit behaviour."),
    (3, "Slurs", "Personal insults and words that may be hate speech."),
];

/// Timeout lengths of the Timeout response, as the web client offers them.
pub const TIMEOUTS: [(u32, &str); 7] = [(60, "60 seconds"), (300, "5 minutes"), (600, "10 minutes"), (3600, "1 hour"), (86_400, "1 day"), (604_800, "1 week"), (MAX_TIMEOUT_SECS, "4 weeks")];

/// What a rule looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleKind {
    /// Words, phrases and patterns the server lists.
    Keyword,
    /// Discord's own word lists (profanity, sexual content, slurs).
    Preset,
    /// Content widely reported as spam.
    Spam,
    /// More mentions in one message than allowed.
    Mention,
    /// Words in a member's name, nickname or bio.
    Profile,
}

impl RuleKind {
    pub const ALL: [RuleKind; 5] = [RuleKind::Preset, RuleKind::Keyword, RuleKind::Spam, RuleKind::Mention, RuleKind::Profile];

    pub fn from_trigger(trigger_type: u8) -> Option<RuleKind> {
        Some(match trigger_type {
            KEYWORD => RuleKind::Keyword,
            PRESET => RuleKind::Preset,
            SPAM => RuleKind::Spam,
            MENTION => RuleKind::Mention,
            PROFILE => RuleKind::Profile,
            _ => return None,
        })
    }

    fn trigger(self) -> u8 {
        match self {
            RuleKind::Keyword => KEYWORD,
            RuleKind::Preset => PRESET,
            RuleKind::Spam => SPAM,
            RuleKind::Mention => MENTION,
            RuleKind::Profile => PROFILE,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            RuleKind::Keyword => "Block custom words",
            RuleKind::Preset => "Block commonly flagged words",
            RuleKind::Spam => "Block spam content",
            RuleKind::Mention => "Block mention spam",
            RuleKind::Profile => "Block words in member profiles",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            RuleKind::Keyword => "Catch messages with words or phrases you list.",
            RuleKind::Preset => "Catch messages with profanity, sexual content or slurs.",
            RuleKind::Spam => "Catch messages Discord's filter recognises as spam.",
            RuleKind::Mention => "Catch messages that mention too many people or roles at once.",
            RuleKind::Profile => "Catch members whose name, nickname or bio has words you list.",
        }
    }

    /// How many rules of this kind a server may have.
    pub fn limit(self) -> usize {
        if self == RuleKind::Keyword { 6 } else { 1 }
    }

    /// Does it check a list of words of the server's own?
    pub fn has_words(self) -> bool {
        matches!(self, RuleKind::Keyword | RuleKind::Profile)
    }

    /// Does it have an allow list?
    pub fn has_allow_list(self) -> bool {
        matches!(self, RuleKind::Keyword | RuleKind::Preset | RuleKind::Profile)
    }

    /// Does it act on messages (so it can block one and exempt channels)?
    pub fn on_messages(self) -> bool {
        self != RuleKind::Profile
    }

    /// May it time the member out? (Discord: keyword and mention rules only.)
    pub fn can_timeout(self) -> bool {
        matches!(self, RuleKind::Keyword | RuleKind::Mention)
    }

    fn allow_list_max(self) -> usize {
        if self == RuleKind::Preset { MAX_KEYWORDS } else { 100 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Trigger {
    #[serde(deserialize_with = "null_default")]
    pub keyword_filter: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub regex_patterns: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub presets: Vec<u8>,
    #[serde(deserialize_with = "null_default")]
    pub allow_list: Vec<String>,
    pub mention_total_limit: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub mention_raid_protection_enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ActionMeta {
    pub channel_id: Option<Id>,
    pub duration_seconds: Option<u32>,
    pub custom_message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Action {
    #[serde(rename = "type")]
    pub kind: u8,
    pub metadata: Option<ActionMeta>,
}

/// One rule of the server.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub creator_id: Option<Id>,
    pub event_type: u8,
    pub trigger_type: u8,
    #[serde(deserialize_with = "null_default")]
    pub trigger_metadata: Trigger,
    #[serde(deserialize_with = "null_default")]
    pub actions: Vec<Action>,
    #[serde(deserialize_with = "null_default")]
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub exempt_roles: Vec<Id>,
    #[serde(deserialize_with = "null_default")]
    pub exempt_channels: Vec<Id>,
}

impl Rule {
    pub fn kind(&self) -> Option<RuleKind> {
        RuleKind::from_trigger(self.trigger_type)
    }

    /// The responses in a line: "Block message, alert in a channel, time out for 10 minutes".
    pub fn responses(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for a in &self.actions {
            let secs = a.metadata.as_ref().and_then(|m| m.duration_seconds);
            parts.push(match a.kind {
                BLOCK_MESSAGE => "Block message".into(),
                SEND_ALERT => "Send alert".into(),
                TIMEOUT => format!("Time out for {}", secs.map_or_else(|| "a while".to_owned(), duration_text)),
                BLOCK_MEMBER => "Block member".into(),
                _ => continue,
            });
        }
        parts.join(", ")
    }
}

/// "10 minutes", "1 day": seconds in the words of `TIMEOUTS`, else the nearest unit.
pub fn duration_text(secs: u32) -> String {
    if let Some((_, label)) = TIMEOUTS.iter().find(|t| t.0 == secs) {
        return (*label).to_owned();
    }
    let (n, unit) = match secs {
        s if s >= 86_400 => (s / 86_400, "day"),
        s if s >= 3600 => (s / 3600, "hour"),
        s if s >= 60 => (s / 60, "minute"),
        s => (s, "second"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// Words typed in a box: one per line or separated by commas, trimmed, no empty ones, no
/// repeats (words are not case sensitive).
pub fn parse_words(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    text.split(['\n', ',']).map(str::trim).filter(|w| !w.is_empty() && seen.insert(w.to_lowercase())).map(str::to_owned).collect()
}

/// Patterns typed in a box: one per line (a comma belongs to the pattern).
pub fn parse_patterns(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    text.lines().map(str::trim).filter(|w| !w.is_empty() && seen.insert(w.to_owned())).map(str::to_owned).collect()
}

/// What the editor holds while a rule is made or changed; `body` turns it into the request.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleForm {
    /// The rule being changed (None = a new one).
    pub id: Option<Id>,
    pub kind: RuleKind,
    pub name: String,
    pub enabled: bool,
    /// Words, patterns and allowed words, as typed.
    pub words: String,
    pub patterns: String,
    pub allowed: String,
    pub presets: Vec<u8>,
    pub mentions: u32,
    pub raid_protection: bool,
    /// Block the message (Some = on, with its explanation) / the member (profile rules).
    pub block: Option<String>,
    /// Send an alert to this channel.
    pub alert: Option<Id>,
    pub alert_on: bool,
    /// Time the member out for this long.
    pub timeout: Option<u32>,
    pub exempt_roles: Vec<Id>,
    pub exempt_channels: Vec<Id>,
}

impl RuleForm {
    /// A new rule of `kind`, with the responses most servers start from.
    pub fn new(kind: RuleKind) -> Self {
        Self {
            id: None,
            kind,
            name: kind.title().to_owned(),
            enabled: true,
            words: String::new(),
            patterns: String::new(),
            allowed: String::new(),
            presets: if kind == RuleKind::Preset { vec![1, 2, 3] } else { Vec::new() },
            mentions: 10,
            raid_protection: false,
            block: Some(String::new()),
            alert: None,
            alert_on: false,
            timeout: None,
            exempt_roles: Vec::new(),
            exempt_channels: Vec::new(),
        }
    }

    /// The form of a saved rule (None = a kind this client cannot edit).
    pub fn from_rule(r: &Rule) -> Option<Self> {
        let kind = r.kind()?;
        let t = &r.trigger_metadata;
        let meta = |kind: u8| r.actions.iter().find(|a| a.kind == kind).map(|a| a.metadata.clone().unwrap_or_default());
        let alert = meta(SEND_ALERT);
        Some(Self {
            id: Some(r.id),
            kind,
            name: r.name.clone(),
            enabled: r.enabled,
            words: t.keyword_filter.join("\n"),
            patterns: t.regex_patterns.join("\n"),
            allowed: t.allow_list.join("\n"),
            presets: t.presets.clone(),
            mentions: t.mention_total_limit.unwrap_or(10).clamp(1, MAX_MENTIONS),
            raid_protection: t.mention_raid_protection_enabled,
            block: meta(if kind == RuleKind::Profile { BLOCK_MEMBER } else { BLOCK_MESSAGE }).map(|m| m.custom_message.unwrap_or_default()),
            alert_on: alert.is_some(),
            alert: alert.and_then(|m| m.channel_id),
            timeout: meta(TIMEOUT).map(|m| m.duration_seconds.unwrap_or(60)),
            exempt_roles: r.exempt_roles.clone(),
            exempt_channels: r.exempt_channels.clone(),
        })
    }

    pub fn word_list(&self) -> Vec<String> {
        parse_words(&self.words)
    }

    pub fn pattern_list(&self) -> Vec<String> {
        parse_patterns(&self.patterns)
    }

    pub fn allow_list(&self) -> Vec<String> {
        parse_words(&self.allowed)
    }

    /// Why this cannot be saved yet, if it cannot.
    pub fn problem(&self) -> Option<String> {
        let k = self.kind;
        if self.name.trim().is_empty() {
            return Some("Give the rule a name.".into());
        }
        if self.name.chars().count() > MAX_NAME_CHARS {
            return Some(format!("The name is at most {MAX_NAME_CHARS} characters."));
        }
        if k.has_words() {
            let (words, patterns) = (self.word_list(), self.pattern_list());
            if words.is_empty() && patterns.is_empty() {
                return Some("List at least one word or pattern.".into());
            }
            if words.len() > MAX_KEYWORDS {
                return Some(format!("A rule takes at most {MAX_KEYWORDS} words."));
            }
            if words.iter().any(|w| w.chars().count() > MAX_KEYWORD_CHARS) {
                return Some(format!("A word is at most {MAX_KEYWORD_CHARS} characters."));
            }
            if patterns.len() > MAX_REGEX {
                return Some(format!("A rule takes at most {MAX_REGEX} patterns."));
            }
            if patterns.iter().any(|p| p.chars().count() > MAX_REGEX_CHARS) {
                return Some(format!("A pattern is at most {MAX_REGEX_CHARS} characters."));
            }
        }
        if k == RuleKind::Preset && self.presets.is_empty() {
            return Some("Pick at least one list of words.".into());
        }
        if k.has_allow_list() {
            let allow = self.allow_list();
            if allow.len() > k.allow_list_max() {
                return Some(format!("The allow list takes at most {} words.", k.allow_list_max()));
            }
            if allow.iter().any(|w| w.chars().count() > MAX_KEYWORD_CHARS) {
                return Some(format!("An allowed word is at most {MAX_KEYWORD_CHARS} characters."));
            }
        }
        if k == RuleKind::Mention && !(1..=MAX_MENTIONS).contains(&self.mentions) {
            return Some(format!("Allow 1 to {MAX_MENTIONS} mentions."));
        }
        if self.block.as_ref().is_some_and(|m| m.chars().count() > MAX_MESSAGE_CHARS) {
            return Some(format!("The explanation is at most {MAX_MESSAGE_CHARS} characters."));
        }
        if self.alert_on && self.alert.is_none() {
            return Some("Choose the channel for the alert.".into());
        }
        if self.timeout.is_some_and(|t| !(1..=MAX_TIMEOUT_SECS).contains(&t)) {
            return Some("The timeout is up to 4 weeks.".into());
        }
        if self.block.is_none() && !self.alert_on && self.timeout.is_none() {
            return Some("Pick at least one response.".into());
        }
        if self.exempt_roles.len() > MAX_EXEMPT_ROLES {
            return Some(format!("A rule exempts at most {MAX_EXEMPT_ROLES} roles."));
        }
        (self.exempt_channels.len() > MAX_EXEMPT_CHANNELS).then(|| format!("A rule exempts at most {MAX_EXEMPT_CHANNELS} channels."))
    }

    fn trigger_metadata(&self) -> Option<Value> {
        let allow = self.allow_list();
        Some(match self.kind {
            RuleKind::Keyword | RuleKind::Profile => json!({ "keyword_filter": self.word_list(), "regex_patterns": self.pattern_list(), "allow_list": allow }),
            RuleKind::Preset => json!({ "presets": self.presets, "allow_list": allow }),
            RuleKind::Mention => json!({ "mention_total_limit": self.mentions, "mention_raid_protection_enabled": self.raid_protection }),
            RuleKind::Spam => return None,
        })
    }

    fn actions(&self) -> Vec<Value> {
        let mut v = Vec::new();
        if let Some(message) = &self.block {
            if self.kind == RuleKind::Profile {
                v.push(json!({ "type": BLOCK_MEMBER }));
            } else if message.trim().is_empty() {
                v.push(json!({ "type": BLOCK_MESSAGE }));
            } else {
                v.push(json!({ "type": BLOCK_MESSAGE, "metadata": { "custom_message": message.trim() } }));
            }
        }
        if let (true, Some(channel)) = (self.alert_on, self.alert) {
            v.push(json!({ "type": SEND_ALERT, "metadata": { "channel_id": channel.to_string() } }));
        }
        if let (true, Some(secs)) = (self.kind.can_timeout(), self.timeout) {
            v.push(json!({ "type": TIMEOUT, "metadata": { "duration_seconds": secs } }));
        }
        v
    }

    /// The request body: everything a create needs (`trigger_type` too), everything a change
    /// may change.
    pub fn body(&self) -> Value {
        let mut b = Map::new();
        b.insert("name".into(), json!(self.name.trim()));
        b.insert("event_type".into(), json!(if self.kind == RuleKind::Profile { 2 } else { 1 }));
        if self.id.is_none() {
            b.insert("trigger_type".into(), json!(self.kind.trigger()));
        }
        if let Some(t) = self.trigger_metadata() {
            b.insert("trigger_metadata".into(), t);
        }
        b.insert("actions".into(), Value::Array(self.actions()));
        b.insert("enabled".into(), json!(self.enabled));
        b.insert("exempt_roles".into(), json!(self.exempt_roles.iter().map(Id::to_string).collect::<Vec<_>>()));
        if self.kind.on_messages() {
            b.insert("exempt_channels".into(), json!(self.exempt_channels.iter().map(Id::to_string).collect::<Vec<_>>()));
        }
        Value::Object(b)
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/auto-moderation/rules`.
    pub async fn automod_rules(&self, guild_id: Id) -> Result<Vec<Rule>, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "auto-moderation", "rules"]);
        json_of(self.send_admin(Method::GET, url, None, &[]).await?).await
    }

    /// `POST /guilds/{g}/auto-moderation/rules` (no `rule_id`) or `PATCH .../rules/{id}` with
    /// `body` (`RuleForm::body`, or `{"enabled": bool}` for the switch of the list): one request.
    pub async fn save_automod_rule(&self, guild_id: Id, rule_id: Option<Id>, body: Value) -> Result<(), ApiError> {
        let g = guild_id.to_string();
        match rule_id {
            Some(id) => self.send_admin(Method::PATCH, Self::url(&["guilds", &g, "auto-moderation", "rules", &id.to_string()]), Some(body), &[]).await.map(drop),
            None => self.send_admin(Method::POST, Self::url(&["guilds", &g, "auto-moderation", "rules"]), Some(body), &[]).await.map(drop),
        }
    }

    /// `DELETE /guilds/{g}/auto-moderation/rules/{id}`.
    pub async fn delete_automod_rule(&self, guild_id: Id, rule_id: Id) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "auto-moderation", "rules", &rule_id.to_string()]);
        self.send_admin(Method::DELETE, url, None, &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyword_form(words: &str) -> RuleForm {
        RuleForm { words: words.into(), ..RuleForm::new(RuleKind::Keyword) }
    }

    #[test]
    fn words_split_on_lines_and_commas_without_repeats() {
        assert_eq!(parse_words(" cat*, *dog\n\nCAT* ,\ni like c++ "), ["cat*", "*dog", "i like c++"]);
        assert!(parse_words(" , \n").is_empty());
        assert_eq!(parse_patterns("a{1,3}\n\n a{1,3} \n^x$"), ["a{1,3}", "^x$"], "a comma stays in a pattern");
    }

    #[test]
    fn a_rule_of_the_wire_parses_into_its_form_and_back() {
        let wire = r#"{"id":"9","guild_id":"1","name":"No aliens","creator_id":"2","trigger_type":1,"event_type":1,
            "actions":[{"type":1,"metadata":{"custom_message":"Not here"}},{"type":2,"metadata":{"channel_id":"55"}},{"type":3,"metadata":{"duration_seconds":600}}],
            "trigger_metadata":{"keyword_filter":["cat*","*dog"],"regex_patterns":["^x$"],"allow_list":null},"enabled":true,"exempt_roles":["7"],"exempt_channels":[]}"#;
        let rule: Rule = serde_json::from_str(wire).unwrap();
        assert_eq!(rule.responses(), "Block message, Send alert, Time out for 10 minutes");
        let form = RuleForm::from_rule(&rule).unwrap();
        assert_eq!((form.words.as_str(), form.patterns.as_str(), form.block.as_deref(), form.alert, form.timeout), ("cat*\n*dog", "^x$", Some("Not here"), Some(Id(55)), Some(600)));
        assert!(form.problem().is_none());
        let body = form.body();
        assert!(body.get("trigger_type").is_none(), "a change leaves the kind alone");
        assert_eq!(body["actions"][0]["metadata"]["custom_message"], "Not here");
        assert_eq!(body["actions"][1]["metadata"]["channel_id"], "55");
        assert_eq!(body["actions"][2]["metadata"]["duration_seconds"], 600);
        assert_eq!(body["exempt_roles"][0], "7");
    }

    #[test]
    fn a_new_rule_sends_its_kind() {
        let b = keyword_form("cat").body();
        assert_eq!((b["trigger_type"].as_u64(), b["event_type"].as_u64(), b["enabled"].as_bool()), (Some(1), Some(1), Some(true)));
        assert_eq!(b["actions"][0], json!({ "type": 1 }), "no explanation, no metadata");
        let p = RuleForm::new(RuleKind::Profile).body();
        assert_eq!((p["trigger_type"].as_u64(), p["event_type"].as_u64(), p["actions"][0]["type"].as_u64()), (Some(6), Some(2), Some(4)));
        assert!(p.get("exempt_channels").is_none(), "profile rules have no channels to exempt");
        assert!(RuleForm::new(RuleKind::Spam).body().get("trigger_metadata").is_none());
    }

    #[test]
    fn the_form_checks_discords_limits() {
        assert!(keyword_form("").problem().is_some(), "no words");
        assert!(keyword_form("ok").problem().is_none());
        assert!(keyword_form(&"x".repeat(61)).problem().is_some());
        assert!(keyword_form(&(0..1001).map(|i| format!("w{i}")).collect::<Vec<_>>().join(",")).problem().is_some());
        let mut f = keyword_form("ok");
        f.patterns = (0..11).map(|i| format!("p{i}")).collect::<Vec<_>>().join("\n");
        assert!(f.problem().is_some(), "11 patterns");
        f.patterns = String::new();
        f.allowed = (0..101).map(|i| format!("a{i}")).collect::<Vec<_>>().join(",");
        assert!(f.problem().is_some(), "101 allowed words");
        f.allowed = String::new();
        f.alert_on = true;
        assert!(f.problem().is_some(), "an alert needs its channel");
        f.alert = Some(Id(3));
        f.block = None;
        assert!(f.problem().is_none());
        f.alert_on = false;
        assert!(f.problem().is_some(), "at least one response");
        f.timeout = Some(60);
        assert!(f.problem().is_none());
        f.timeout = Some(MAX_TIMEOUT_SECS + 1);
        assert!(f.problem().is_some());
        let mut m = RuleForm::new(RuleKind::Mention);
        m.mentions = 51;
        assert!(m.problem().is_some());
        m.mentions = 50;
        assert!(m.problem().is_none());
        let mut p = RuleForm::new(RuleKind::Preset);
        p.presets.clear();
        assert!(p.problem().is_some());
    }

    #[test]
    fn only_keyword_and_mention_rules_time_out() {
        let mut s = RuleForm::new(RuleKind::Spam);
        s.timeout = Some(60);
        assert!(s.body()["actions"].as_array().unwrap().iter().all(|a| a["type"] != 3), "a spam rule never sends a timeout");
        let mut m = RuleForm::new(RuleKind::Mention);
        m.timeout = Some(60);
        assert_eq!(m.body()["actions"][1]["metadata"]["duration_seconds"], 60);
    }

    #[test]
    fn the_limits_per_kind() {
        assert_eq!(RuleKind::Keyword.limit(), 6);
        assert!(RuleKind::ALL.iter().filter(|k| **k != RuleKind::Keyword).all(|k| k.limit() == 1));
        assert_eq!(RuleKind::from_trigger(2), None, "harmful links are not edited here");
        assert_eq!(duration_text(600), "10 minutes");
        assert_eq!(duration_text(7200), "2 hours");
    }
}
