//! Onboarding as a member sees it: the questions a community asks (`GET /guilds/{g}/onboarding`),
//! the options I picked (`GET .../onboarding-responses`) and sending my picks
//! (`PUT .../onboarding-responses`). Every request is one click: opening the dialog, Save or
//! Finish. Picks reach roles and channels through GUILD_MEMBER_UPDATE.
// UNCONFIRMED: the answers route and its body (no real payload captured); the dialog reads the
// question list alone when the answers fail to load, and saving is then off.

use super::{ApiClient, ApiError, text};
use crate::model::{Id, null_default};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

/// A server's onboarding as members get it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Onboarding {
    pub guild_id: Id,
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub default_channel_ids: Vec<Id>,
    #[serde(deserialize_with = "null_default")]
    pub prompts: Vec<Prompt>,
    /// 0 default, 1 advanced: sent back as received.
    pub mode: u8,
}

/// One question.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Prompt {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    /// One option at most.
    pub single_select: bool,
    pub required: bool,
    /// Asked while joining (else it only shows in Channels & roles).
    pub in_onboarding: bool,
    #[serde(deserialize_with = "null_default")]
    pub options: Vec<Choice>,
    /// 0 multiple choice, 1 dropdown: sent back as received.
    #[serde(rename = "type")]
    pub kind: u8,
}

/// One option of a question: the roles and channels it gives.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    pub description: Option<String>,
    /// `{id, name, animated}`: the nested shape.
    pub emoji: Option<Emoji>,
    pub emoji_id: Option<Id>,
    pub emoji_name: Option<String>,
    pub emoji_animated: bool,
    #[serde(deserialize_with = "null_default")]
    pub role_ids: Vec<Id>,
    #[serde(deserialize_with = "null_default")]
    pub channel_ids: Vec<Id>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Emoji {
    pub id: Option<Id>,
    pub name: Option<String>,
    pub animated: bool,
}

impl Choice {
    /// The option's emoji whichever shape the payload used: (custom id, unicode or custom name).
    pub fn emoji(&self) -> (Option<Id>, Option<&str>) {
        let nested = self.emoji.as_ref();
        let id = nested.and_then(|e| e.id).or(self.emoji_id).filter(|i| !i.is_zero());
        let name = nested.and_then(|e| e.name.as_deref()).or(self.emoji_name.as_deref()).filter(|n| !n.is_empty());
        (id, name)
    }
}

impl Onboarding {
    /// The questions asked while joining.
    pub fn joining(&self) -> Vec<&Prompt> {
        self.prompts.iter().filter(|p| p.in_onboarding && !p.options.is_empty()).collect()
    }

    /// Every question with options, for Channels & roles.
    pub fn questions(&self) -> Vec<&Prompt> {
        self.prompts.iter().filter(|p| !p.options.is_empty()).collect()
    }

    /// Is there anything for a member to see: the server asks something or names default channels.
    pub fn is_useful(&self) -> bool {
        self.enabled && (!self.questions().is_empty() || !self.default_channel_ids.is_empty())
    }

    /// Channels that some option adds, with the titles of those options, in the order of the
    /// questions.
    pub fn option_channels(&self) -> Vec<(Id, Vec<&str>)> {
        let mut out: Vec<(Id, Vec<&str>)> = Vec::new();
        for c in self.prompts.iter().flat_map(|p| &p.options) {
            for ch in &c.channel_ids {
                match out.iter_mut().find(|(id, _)| id == ch) {
                    Some((_, titles)) => titles.push(&c.title),
                    None => out.push((*ch, vec![&c.title])),
                }
            }
        }
        out
    }
}

/// A fresh id for something the editor adds: Discord's own clients stamp new questions and
/// answers with a snowflake of the moment, `seq` apart so two made in one millisecond differ.
fn fresh_id(now_ms: u64, seq: u64) -> Id {
    Id(Id::from_timestamp_ms(now_ms).0 | (seq & 0x3f_ffff))
}

impl Onboarding {
    /// Why this can't be saved, if it can't: a question and an answer each need a title and a
    /// question needs an answer. (Discord's own checks on the default channels and the number
    /// of questions come back from the server and are shown as they are.)
    pub fn problem(&self) -> Option<&'static str> {
        for p in &self.prompts {
            if p.title.trim().is_empty() {
                return Some("Give every question a title.");
            }
            if p.options.is_empty() {
                return Some("Give every question at least one answer.");
            }
            if p.options.iter().any(|c| c.title.trim().is_empty()) {
                return Some("Give every answer a title.");
            }
        }
        None
    }

    /// The `PUT /guilds/{g}/onboarding` body: everything the page edits, the rest as received.
    /// Questions and answers made on the page (id 0) get a fresh id stamped `now_ms`.
    pub fn edit_body(&self, now_ms: u64) -> Value {
        let mut seq = 0;
        let mut next = |id: Id| {
            seq += 1;
            if id.is_zero() { fresh_id(now_ms, seq) } else { id }
        };
        let prompts: Vec<Value> = self
            .prompts
            .iter()
            .map(|p| {
                let options: Vec<Value> = p
                    .options
                    .iter()
                    .map(|c| {
                        let (emoji_id, emoji_name) = c.emoji();
                        json!({
                            "id": next(c.id), "title": c.title.trim(),
                            "description": c.description.as_deref().map(str::trim).filter(|d| !d.is_empty()),
                            "emoji_id": emoji_id, "emoji_name": emoji_name, "emoji_animated": c.emoji_animated || c.emoji.as_ref().is_some_and(|e| e.animated),
                            "role_ids": c.role_ids, "channel_ids": c.channel_ids,
                        })
                    })
                    .collect();
                json!({ "id": next(p.id), "title": p.title.trim(), "single_select": p.single_select, "required": p.required, "in_onboarding": p.in_onboarding, "type": p.kind, "options": options })
            })
            .collect();
        json!({ "enabled": self.enabled, "mode": self.mode, "default_channel_ids": self.default_channel_ids, "prompts": prompts })
    }
}

/// Why `picks` is not a complete answer to `questions`, if it is not: a required question has no
/// option, or a single-select one has several.
pub fn answer_problem(questions: &[&Prompt], picks: &HashSet<Id>) -> Option<String> {
    for p in questions {
        let n = p.options.iter().filter(|c| picks.contains(&c.id)).count();
        if p.required && n == 0 {
            return Some(format!("Answer \"{}\" to go on.", p.title));
        }
        if p.single_select && n > 1 {
            return Some(format!("\"{}\" takes one answer.", p.title));
        }
    }
    None
}

/// The `PUT` body: my picked options and the questions and options I saw, stamped `now_ms`.
pub fn answers_body(questions: &[&Prompt], picks: &HashSet<Id>, now_ms: u64) -> Value {
    let chosen: Vec<Id> = questions.iter().flat_map(|p| &p.options).map(|c| c.id).filter(|id| picks.contains(id)).collect();
    let seen = |ids: Vec<Id>| -> Value { ids.into_iter().map(|id| (id.to_string(), json!(now_ms))).collect::<serde_json::Map<_, _>>().into() };
    json!({
        "onboarding_responses": chosen,
        "onboarding_prompts_seen": seen(questions.iter().map(|p| p.id).collect()),
        "onboarding_responses_seen": seen(questions.iter().flat_map(|p| &p.options).map(|c| c.id).collect()),
    })
}

/// The option ids of a `GET .../onboarding-responses` answer.
fn parse_answers(v: &Value) -> Vec<Id> {
    (v.get("onboarding_responses").and_then(Value::as_array).into_iter().flatten())
        .filter_map(|x| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64()).map(Id))
        .collect()
}

fn onboarding_error(e: ApiError, code: Option<u64>) -> ApiError {
    match code {
        Some(10004) => text("This server isn't available."),
        _ => e,
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/onboarding`.
    pub async fn onboarding(&self, guild_id: Id) -> Result<Onboarding, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "onboarding"]);
        let resp = self.send_coded(Method::GET, url, None, &[]).await.map_err(|(e, c)| onboarding_error(e, c))?;
        let bytes = resp.bytes().await.map_err(super::net_err)?;
        let mut o: Onboarding = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
        if o.guild_id.is_zero() {
            o.guild_id = guild_id;
        }
        Ok(o)
    }

    /// `PUT /guilds/{g}/onboarding` with the edited questions and default channels (a click on
    /// Save changes in Server settings, Manage Server and Manage Roles).
    // UNCONFIRMED: the PUT body (`enabled`, `mode`, `default_channel_ids`, `prompts[]` with
    // `options[]`) follows Discord's documented structures; no request was captured.
    pub async fn save_onboarding(&self, guild_id: Id, onboarding: &Onboarding) -> Result<(), ApiError> {
        if let Some(why) = onboarding.problem() {
            return Err(text(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "onboarding"]);
        let now = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or_default();
        self.admin(Method::PUT, url, Some(onboarding.edit_body(now)), &[]).await.map(drop)
    }

    /// `GET /guilds/{g}/onboarding-responses`: the options I picked.
    pub async fn onboarding_answers(&self, guild_id: Id) -> Result<Vec<Id>, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "onboarding-responses"]);
        let v: Value = self.admin_json(Method::GET, url).await?;
        Ok(parse_answers(&v))
    }

    /// `PUT /guilds/{g}/onboarding-responses`: sends my picks (a click on Save or Finish).
    pub async fn save_onboarding_answers(&self, guild_id: Id, body: Value) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "onboarding-responses"]);
        self.admin(Method::PUT, url, Some(body), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Onboarding {
        serde_json::from_value(json!({
            "guild_id": "10", "enabled": true, "default_channel_ids": ["1", "2"],
            "prompts": [
                { "id": "100", "title": "What do you play?", "single_select": false, "required": true, "in_onboarding": true, "type": 0,
                  "options": [
                    { "id": "101", "title": "Rust", "description": null, "emoji": { "id": null, "name": "🦀", "animated": false }, "role_ids": ["7"], "channel_ids": ["3", "4"] },
                    { "id": "102", "title": "Go", "emoji_id": "55", "emoji_name": "gopher", "role_ids": null, "channel_ids": ["4"] } ] },
                { "id": "200", "title": "Pings?", "single_select": true, "required": false, "in_onboarding": false,
                  "options": [ { "id": "201", "title": "Yes" }, { "id": "202", "title": "No" } ] },
                { "id": "300", "title": "Empty", "in_onboarding": true, "options": [] },
            ],
        }))
        .unwrap()
    }

    fn pick(ids: &[u64]) -> HashSet<Id> {
        ids.iter().map(|i| Id(*i)).collect()
    }

    #[test]
    fn the_questions_parse_in_both_emoji_shapes() {
        let o = sample();
        assert_eq!((o.prompts.len(), o.default_channel_ids.len(), o.enabled), (3, 2, true));
        assert_eq!(o.prompts[0].options[0].emoji(), (None, Some("🦀")));
        assert_eq!(o.prompts[0].options[1].emoji(), (Some(Id(55)), Some("gopher")));
        assert_eq!(o.prompts[1].options[0].emoji(), (None, None));
        assert!(o.prompts[0].options[1].role_ids.is_empty(), "null lists are empty");
    }

    #[test]
    fn joining_asks_only_what_is_asked_while_joining() {
        let o = sample();
        assert_eq!(o.joining().iter().map(|p| p.id.0).collect::<Vec<_>>(), [100]);
        assert_eq!(o.questions().len(), 2, "a question without options is not shown");
        assert!(o.is_useful());
        assert!(!Onboarding { enabled: false, ..sample() }.is_useful());
        assert!(!Onboarding { prompts: vec![], default_channel_ids: vec![], ..sample() }.is_useful());
        assert!(Onboarding { prompts: vec![], ..sample() }.is_useful(), "default channels alone are worth showing");
    }

    #[test]
    fn option_channels_name_who_adds_them() {
        assert_eq!(sample().option_channels(), vec![(Id(3), vec!["Rust"]), (Id(4), vec!["Rust", "Go"])]);
    }

    #[test]
    fn a_required_question_needs_an_answer_and_a_single_one_takes_one() {
        let o = sample();
        let q = o.questions();
        assert!(answer_problem(&q, &pick(&[])).unwrap().contains("What do you play?"));
        assert_eq!(answer_problem(&q, &pick(&[101])), None);
        assert_eq!(answer_problem(&q, &pick(&[101, 102])), None, "several for a multiple-choice one");
        assert!(answer_problem(&q, &pick(&[101, 201, 202])).unwrap().contains("Pings?"));
    }

    #[test]
    fn the_body_holds_picks_and_what_was_seen() {
        let o = sample();
        let b = answers_body(&o.questions(), &pick(&[102, 101, 999]), 1_700_000_000_000);
        assert_eq!(b["onboarding_responses"], json!(["101", "102"]), "in question order, nothing foreign");
        assert_eq!(b["onboarding_prompts_seen"]["100"], 1_700_000_000_000u64);
        assert_eq!(b["onboarding_responses_seen"].as_object().unwrap().len(), 4);
    }

    #[test]
    fn a_save_sends_the_whole_page_and_stamps_what_is_new() {
        let mut o = sample();
        o.mode = 1;
        o.prompts[0].kind = 1;
        o.prompts[0].options.push(Choice { title: " New ".into(), ..Choice::default() });
        o.prompts.push(Prompt { title: "Fresh".into(), options: vec![Choice { title: "A".into(), ..Choice::default() }], ..Prompt::default() });
        let b = o.edit_body(1_800_000_000_000);
        assert_eq!((b["enabled"].clone(), b["mode"].clone(), b["default_channel_ids"].clone()), (json!(true), json!(1), json!(["1", "2"])));
        let p0 = &b["prompts"][0];
        assert_eq!((p0["id"].as_str(), p0["type"].clone(), p0["required"].clone()), (Some("100"), json!(1), json!(true)));
        assert_eq!(p0["options"][0]["emoji_name"], "🦀");
        assert_eq!(p0["options"][0]["role_ids"], json!(["7"]));
        assert_eq!((p0["options"][1]["emoji_id"].as_str(), p0["options"][1]["description"].is_null()), (Some("55"), true));
        let new = p0["options"][2]["id"].as_str().unwrap();
        assert!(new.parse::<u64>().unwrap() > 1 << 40, "an id of the moment, not zero");
        assert_eq!(p0["options"][2]["title"], "New");
        let ids: Vec<&str> = [new, b["prompts"][3]["id"].as_str().unwrap(), b["prompts"][3]["options"][0]["id"].as_str().unwrap()].to_vec();
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2], "two made in one millisecond differ");
    }

    #[test]
    fn a_question_needs_a_title_and_an_answer_with_a_title() {
        assert_eq!(sample().problem(), Some("Give every question at least one answer."), "the sample's last question is empty");
        let mut o = sample();
        o.prompts.truncate(2);
        assert_eq!(o.problem(), None);
        o.prompts[1].title = "  ".into();
        assert_eq!(o.problem(), Some("Give every question a title."));
        o.prompts[1].title = "Pings?".into();
        o.prompts[1].options[0].title.clear();
        assert_eq!(o.problem(), Some("Give every answer a title."));
        assert_eq!(Onboarding::default().problem(), None, "no questions is fine");
    }

    #[test]
    fn answers_are_read_from_ids_in_text_or_numbers() {
        assert_eq!(parse_answers(&json!({ "onboarding_responses": ["5", 6, null] })), vec![Id(5), Id(6)]);
        assert!(parse_answers(&json!({})).is_empty());
    }
}
