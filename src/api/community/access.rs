//! How people get into a server: the rules new members agree to and the questions applicants
//! answer, one form (`GET` / `PATCH /guilds/{g}/member-verification`, Manage Server). The form
//! is the web client's: `form_fields[]` of `field_type` `TERMS` (`values` = the rules),
//! `TEXT_INPUT`, `PARAGRAPH` or `MULTIPLE_CHOICE` (`choices`), each with `label` and `required`;
//! every key Rustcord does not edit is sent back as received. A field of a type unknown here is
//! kept as it came.
//!
//! Applicants see it on the server card (`MemberVerification`, `submit_join_request`); this
//! module is the admin's side.
// UNCONFIRMED: the PATCH body (`enabled`, `description`, `form_fields`), that Apply to join is
// the form holding at least one question, and the limits below (from Discord's help pages; the
// server stays the authority and its refusal is shown). No payload was captured.

use super::*;

/// Rules a server can list.
pub const MAX_RULES: usize = 16;
/// Characters in a rule, a question or a choice.
pub const MAX_TEXT: usize = 300;
/// Questions applicants answer.
pub const MAX_QUESTIONS: usize = 5;
/// Choices of a multiple-choice question.
pub const MAX_CHOICES: usize = 8;
const TERMS_LABEL: &str = "Read and agree to the server rules";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Short,
    Paragraph,
    Choice,
}

impl Kind {
    pub fn wire(self) -> &'static str {
        match self {
            Kind::Short => "TEXT_INPUT",
            Kind::Paragraph => "PARAGRAPH",
            Kind::Choice => "MULTIPLE_CHOICE",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Short => "Short answer",
            Kind::Paragraph => "Paragraph",
            Kind::Choice => "Multiple choice",
        }
    }

    fn of(wire: &str) -> Option<Kind> {
        [Kind::Short, Kind::Paragraph, Kind::Choice].into_iter().find(|k| k.wire() == wire)
    }
}

/// One question applicants answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub kind: Kind,
    pub label: String,
    pub choices: Vec<String>,
    pub required: bool,
    /// The field as received (placeholder, description, automations …), sent back with the edits.
    raw: Option<Map<String, Value>>,
}

impl Question {
    pub fn new(kind: Kind) -> Question {
        Question { kind, label: String::new(), choices: if kind == Kind::Choice { vec![String::new(), String::new()] } else { Vec::new() }, required: true, raw: None }
    }
}

/// The form as an admin edits it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Form {
    pub version: Option<String>,
    pub description: Option<String>,
    pub rules: Vec<String>,
    pub questions: Vec<Question>,
    /// Fields of a type this module does not edit, as received.
    other: Vec<Value>,
    /// The rules field as received.
    terms: Option<Map<String, Value>>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
}

/// Reads `GET /guilds/{g}/member-verification`.
pub fn parse_form(v: &Value) -> Form {
    let mut form = Form { version: v.get("version").and_then(Value::as_str).map(str::to_owned), description: v.get("description").and_then(Value::as_str).map(str::to_owned), ..Form::default() };
    for f in v.get("form_fields").and_then(Value::as_array).into_iter().flatten() {
        let Some(obj) = f.as_object() else { continue };
        let ty = obj.get("field_type").and_then(Value::as_str).unwrap_or_default();
        if ty == "TERMS" {
            form.rules.extend(strings(obj.get("values")));
            form.terms = Some(obj.clone());
        } else if let Some(kind) = Kind::of(ty) {
            form.questions.push(Question {
                kind,
                label: obj.get("label").and_then(Value::as_str).unwrap_or_default().to_owned(),
                choices: strings(obj.get("choices")),
                required: obj.get("required").and_then(Value::as_bool).unwrap_or(false),
                raw: Some(obj.clone()),
            });
        } else {
            form.other.push(f.clone());
        }
    }
    form
}

/// The editor's form from the member-verification answer the applicant's side reads too.
pub fn from_verification(m: &crate::model::MemberVerification) -> Form {
    parse_form(&json!({ "version": m.version, "description": m.description, "form_fields": m.form_fields }))
}

impl Form {
    /// This form with other rules and questions (everything else as received).
    pub fn with(&self, rules: Vec<String>, questions: Vec<Question>) -> Form {
        Form { rules, questions, ..self.clone() }
    }

    /// Does the form ask applicants anything?
    pub fn has_questions(&self) -> bool {
        !self.questions.is_empty()
    }

    /// Why this form can't be saved, if it can't. `apply`: the server reviews applications.
    pub fn problem(&self, apply: bool) -> Option<&'static str> {
        let long = |s: &str| s.chars().count() > MAX_TEXT;
        if self.rules.len() > MAX_RULES {
            return Some("A server can list up to 16 rules.");
        }
        if self.rules.iter().any(|r| r.trim().is_empty()) {
            return Some("Fill in every rule or remove the empty one.");
        }
        if self.rules.iter().any(|r| long(r)) {
            return Some("A rule can be at most 300 characters long.");
        }
        // Questions only matter while the server reviews applications (they are not sent otherwise).
        if !apply {
            return None;
        }
        if self.questions.is_empty() {
            return Some("Add at least one question for applicants to answer.");
        }
        if self.questions.len() > MAX_QUESTIONS {
            return Some("Applicants can be asked up to 5 questions.");
        }
        for q in &self.questions {
            if q.label.trim().is_empty() {
                return Some("Give every question some text.");
            }
            if long(&q.label) {
                return Some("A question can be at most 300 characters long.");
            }
            if q.kind == Kind::Choice {
                if q.choices.len() < 2 || q.choices.iter().any(|c| c.trim().is_empty()) {
                    return Some("A multiple-choice question needs at least two filled-in choices.");
                }
                if q.choices.len() > MAX_CHOICES {
                    return Some("A multiple-choice question can have up to 8 choices.");
                }
                if q.choices.iter().any(|c| long(c)) {
                    return Some("A choice can be at most 300 characters long.");
                }
            }
        }
        None
    }

    /// The PATCH body. `enabled` is on when the server reviews applications (`apply`) or there
    /// are rules to show a new member.
    pub fn body(&self, apply: bool) -> Value {
        let mut fields: Vec<Value> = Vec::new();
        if !self.rules.is_empty() {
            let mut t = self.terms.clone().unwrap_or_default();
            t.insert("field_type".into(), "TERMS".into());
            t.entry("label").or_insert_with(|| TERMS_LABEL.into());
            t.insert("values".into(), json!(self.rules.iter().map(|r| r.trim()).collect::<Vec<_>>()));
            t.insert("required".into(), true.into());
            fields.push(Value::Object(t));
        }
        // The questions always go back as they are: saving Invite only keeps them for later.
        for q in &self.questions {
            let mut m = q.raw.clone().unwrap_or_default();
            m.insert("field_type".into(), q.kind.wire().into());
            m.insert("label".into(), q.label.trim().into());
            m.insert("required".into(), q.required.into());
            if q.kind == Kind::Choice {
                m.insert("choices".into(), json!(q.choices.iter().map(|c| c.trim()).collect::<Vec<_>>()));
            } else {
                m.remove("choices");
            }
            fields.push(Value::Object(m));
        }
        fields.extend(self.other.iter().cloned());
        let mut body = json!({ "enabled": apply || !self.rules.is_empty(), "form_fields": fields });
        if let Some(d) = &self.description {
            body["description"] = json!(d);
        }
        body
    }
}

impl ApiClient {
    /// `GET /guilds/{g}/member-verification` for the editor; 404 -> an empty form (none set up).
    pub async fn verification_form(&self, guild_id: Id) -> Result<Form, ApiError> {
        match self.member_verification_coded(guild_id).await {
            Ok(m) => Ok(from_verification(&m)),
            Err((ApiError::NotFound, _)) => Ok(Form::default()),
            Err((e, _)) => Err(e),
        }
    }

    /// `PATCH /guilds/{g}/member-verification` with the form (one request per click on Save).
    pub async fn save_verification_form(&self, guild_id: Id, form: &Form, apply: bool) -> Result<(), ApiError> {
        if let Some(why) = form.problem(apply) {
            return Err(text(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "member-verification"]);
        self.admin(Method::PATCH, url, Some(form.body(apply)), &[]).await.map(drop)
    }

    /// One click on Save: the form only when the rules or questions were edited (a mode change
    /// alone must not rewrite them), then who may join as its own field of the server profile.
    /// When the second request fails after the first went through, the saved form is put back
    /// (`undo`: the form as it was read and whether the server reviewed applications) so nothing
    /// stays half saved; the error says exactly what is saved when that is not possible.
    // UNCONFIRMED: `visibility` on `PATCH /guilds/{g}/profile` (live-only).
    pub async fn save_access(&self, guild_id: Id, form: Option<&Form>, apply: bool, visibility: Option<u8>, undo: Option<(&Form, bool)>) -> Result<(), ApiError> {
        if let Some(f) = form {
            self.save_verification_form(guild_id, f, apply).await?;
        }
        let Some(v) = visibility else { return Ok(()) };
        match self.save_profile(guild_id, &ProfilePatch { visibility: Some(v), ..ProfilePatch::default() }).await {
            Err(e) if form.is_some() => {
                let restored = match undo {
                    Some((old, reviewed)) => Some(self.save_verification_form(guild_id, old, reviewed).await.map_err(|e| e.to_string())),
                    None => None,
                };
                Err(text(&half_save(&e.to_string(), restored)))
            }
            other => other,
        }
    }
}

/// What the page says when the mode failed after the rules and questions were saved:
/// `restored` is None when they could not be put back for lack of the old ones.
pub fn half_save(mode_error: &str, restored: Option<Result<(), String>>) -> String {
    match restored {
        Some(Ok(())) => format!("Nothing was saved. The way people join could not be changed: {mode_error}"),
        Some(Err(back)) => format!("The rules and questions were saved, but the way people join was not ({mode_error}), and putting the old rules and questions back failed too ({back}). Check the page before saving again."),
        None => format!("The rules and questions were saved, but the way people join was not: {mode_error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_mode_says_what_is_saved() {
        assert!(half_save("no", Some(Ok(()))).starts_with("Nothing was saved"));
        let both = half_save("no", Some(Err("offline".into())));
        assert!(both.contains("were saved, but") && both.contains("(no)") && both.contains("(offline)"), "{both}");
        let alone = half_save("no", None);
        assert!(alone.contains("were saved") && alone.ends_with("no"), "{alone}");
    }

    fn sample() -> Value {
        json!({
            "version": "2026-11-01T12:00:00+00:00", "description": "Tell us about you.",
            "form_fields": [
                { "field_type": "TERMS", "label": "Read and agree to the server rules", "values": ["Be kind.", "No spam."], "required": true, "description": null },
                { "field_type": "TEXT_INPUT", "label": "What do you build?", "placeholder": "A game", "required": true, "automations": null },
                { "field_type": "MULTIPLE_CHOICE", "label": "How did you find us?", "choices": ["A friend", "Discovery"], "required": false },
                { "field_type": "SOMETHING_NEW", "label": "x" }
            ]
        })
    }

    #[test]
    fn the_applicants_answer_gives_the_same_form_as_the_raw_one() {
        let m: crate::model::MemberVerification = serde_json::from_value(sample()).unwrap();
        assert_eq!(from_verification(&m), parse_form(&sample()));
        let none: crate::model::MemberVerification = serde_json::from_value(json!({ "form_fields": null })).unwrap();
        assert_eq!(from_verification(&none), Form::default());
    }

    #[test]
    fn the_form_reads_rules_questions_and_keeps_unknown_fields() {
        let f = parse_form(&sample());
        assert_eq!(f.rules, ["Be kind.", "No spam."]);
        assert_eq!(f.questions.len(), 2);
        assert_eq!((f.questions[0].kind, f.questions[0].required, f.questions[1].kind), (Kind::Short, true, Kind::Choice));
        assert_eq!(f.questions[1].choices, ["A friend", "Discovery"]);
        assert_eq!((f.description.as_deref(), f.has_questions()), (Some("Tell us about you."), true));
        assert_eq!(f.other.len(), 1);
        assert_eq!(parse_form(&json!({ "form_fields": null })), Form::default());
    }

    #[test]
    fn a_save_sends_back_what_it_did_not_edit() {
        let mut f = parse_form(&sample());
        f.questions[0].label = "  What do you make? ".into();
        f.rules.push(" Be nice ".into());
        let b = f.body(true);
        let fields = b["form_fields"].as_array().unwrap();
        assert_eq!(fields.len(), 4, "rules, two questions, the unknown field");
        assert_eq!(fields[0]["values"], json!(["Be kind.", "No spam.", "Be nice"]));
        assert_eq!((fields[1]["label"].as_str(), fields[1]["placeholder"].as_str()), (Some("What do you make?"), Some("A game")), "the placeholder survives");
        assert_eq!(fields[2]["choices"], json!(["A friend", "Discovery"]));
        assert_eq!(fields[3]["field_type"], "SOMETHING_NEW");
        assert_eq!((b["enabled"].clone(), b["description"].as_str()), (json!(true), Some("Tell us about you.")));
    }

    #[test]
    fn invite_only_keeps_the_questions_and_the_rules() {
        let b = parse_form(&sample()).body(false);
        let kinds: Vec<&str> = b["form_fields"].as_array().unwrap().iter().filter_map(|f| f["field_type"].as_str()).collect();
        assert_eq!(kinds, ["TERMS", "TEXT_INPUT", "MULTIPLE_CHOICE", "SOMETHING_NEW"]);
        assert_eq!(b["enabled"], true, "the rules still need agreeing to");
        let none = Form::default().body(false);
        assert_eq!((none["enabled"].clone(), none["form_fields"].clone()), (json!(false), json!([])));
        assert!(none.get("description").is_none());
    }

    #[test]
    fn a_new_question_has_the_shape_of_its_kind() {
        let mut f = Form::default();
        f.questions.push(Question { label: "Why?".into(), ..Question::new(Kind::Paragraph) });
        f.questions.push(Question { label: "Pick".into(), choices: vec!["a".into(), "b".into()], ..Question::new(Kind::Choice) });
        let b = f.body(true);
        assert_eq!(b["form_fields"][0], json!({ "field_type": "PARAGRAPH", "label": "Why?", "required": true }));
        assert_eq!(b["form_fields"][1]["choices"], json!(["a", "b"]));
        // Changing a question's kind away from choices drops its choices.
        let mut q = parse_form(&sample()).questions.remove(1);
        q.kind = Kind::Short;
        f.questions = vec![q];
        assert!(f.body(true)["form_fields"][0].get("choices").is_none());
    }

    #[test]
    fn what_cannot_be_saved_is_named() {
        let ok = parse_form(&sample());
        assert_eq!(ok.problem(true), None);
        let p = |f: fn(&mut Form), apply| {
            let mut x = ok.clone();
            f(&mut x);
            x.problem(apply)
        };
        assert_eq!(p(|f| f.questions.clear(), true), Some("Add at least one question for applicants to answer."));
        assert_eq!(p(|f| f.questions.clear(), false), None, "rules alone are fine");
        assert!(p(|f| f.rules = vec![String::new()], false).is_some());
        assert!(p(|f| f.rules = vec!["r".into(); 17], false).is_some());
        assert!(p(|f| f.rules = vec!["r".repeat(301)], false).is_some());
        assert!(p(|f| f.questions = vec![Question::new(Kind::Short); 6], true).is_some());
        assert_eq!(p(|f| f.questions[0].label = "  ".into(), true), Some("Give every question some text."));
        assert!(p(|f| f.questions[1].choices = vec!["only".into()], true).is_some());
        assert!(p(|f| f.questions[1].choices = vec!["a".into(); 9], true).is_some());
        // The invite-only save does not care about the questions it leaves out.
        assert_eq!(p(|f| f.questions[0].label = String::new(), false), None);
    }
}
