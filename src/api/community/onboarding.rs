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
    fn answers_are_read_from_ids_in_text_or_numbers() {
        assert_eq!(parse_answers(&json!({ "onboarding_responses": ["5", 6, null] })), vec![Id(5), Id(6)]);
        assert!(parse_answers(&json!({})).is_empty());
    }
}
