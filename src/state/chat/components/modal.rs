//! The popup form of an app (`ui/app_modal.rs`). It opens only from the app's answer to an
//! interaction the user started (a click on a button or menu, a command): the gateway's
//! INTERACTION_MODAL_CREATE is matched with the nonce of that interaction. Submit sends one
//! `POST /interactions` (type 5) per click and waits for Discord's answer; Cancel, Esc and the
//! x send nothing.

use super::super::AppState;
use crate::backend::{UploadFile, UploadSource};
use crate::model::{modal_kind as mk, AppModal, Id, ModalField, ModalItem};
use std::path::PathBuf;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// How long an interaction of mine may still be answered with a form.
const ASK_WINDOW: Duration = Duration::from_secs(15);
/// How long a submit that Discord took waits for the app's answer before the form closes anyway.
pub const ANSWER_WAIT: Duration = Duration::from_secs(15);
/// Interactions remembered at once.
const MAX_ASKED: usize = 8;

/// What the user entered in one field.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Text(String),
    /// Chosen option values or ids (selects, radio and checkbox groups).
    Picks(Vec<String>),
    Check(bool),
    /// Files the user picked for an upload field, in the order they will go.
    Files(Vec<PickedFile>),
}

/// A file the user chose in the file dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

#[derive(Debug)]
pub struct ModalDraft {
    pub modal: AppModal,
    pub guild_id: Option<Id>,
    pub channel_id: Id,
    /// One per `modal.items` entry (a text display holds an empty `Picks`).
    pub values: Vec<FieldValue>,
    /// The nonce of the submit that is out: the form waits for Discord's answer.
    pub sending: Option<String>,
    /// When Discord took the submit (HTTP 204): the form then waits for the app's INTERACTION_SUCCESS or FAILURE.
    pub taken: Option<Instant>,
    /// Discord's refusal, in its own words.
    pub error: Option<String>,
    /// A submit was tried: fields that are not right say so.
    pub tried: bool,
    /// Largest file I may upload here (`AppState::upload_limit`).
    pub limit: u64,
}

#[derive(Debug, Default)]
pub struct ModalState {
    pub draft: Option<ModalDraft>,
    /// Interactions of mine the gateway has taken (their nonce), newest last.
    asked: Vec<(String, Instant)>,
}

impl ModalDraft {
    pub fn new(modal: AppModal, guild_id: Option<Id>, channel_id: Id, limit: u64) -> Self {
        let values = modal.items.iter().map(start_value).collect();
        ModalDraft { modal, guild_id, channel_id, values, sending: None, taken: None, error: None, tried: false, limit }
    }

    /// What is wrong with field `i` (index into `modal.items`), in a few words.
    pub fn problem(&self, i: usize) -> Option<String> {
        let (ModalItem::Field(f), Some(v)) = (self.modal.items.get(i)?, self.values.get(i)) else { return None };
        field_problem(f, v, self.limit)
    }

    /// Time left of the wait for the app's answer, once Discord took the submit.
    pub fn answer_left(&self) -> Option<Duration> {
        self.taken.map(|t| ANSWER_WAIT.saturating_sub(t.elapsed()))
    }

    /// The first field that is not right: its position and what is wrong.
    pub fn first_problem(&self) -> Option<(usize, String)> {
        (0..self.modal.items.len()).find_map(|i| self.problem(i).map(|p| (i, p)))
    }

    /// The files of every upload field, in the order the body's attachment ids ("0", "1", ...) name them.
    pub fn files(&self) -> Vec<UploadFile> {
        self.values
            .iter()
            .filter_map(|v| if let FieldValue::Files(f) = v { Some(f) } else { None })
            .flatten()
            .map(|f| UploadFile { source: UploadSource::Path(f.path.clone()), filename: f.name.clone(), spoiler: false, description: None })
            .collect()
    }

    /// The request body of type 5, as the web client posts a modal submit. UNVERIFIED against a
    /// live capture: Discord's refusal reaches the user in its own words.
    pub fn body(&self, session_id: &str, nonce: &str) -> Value {
        let mut next = 0;
        let components: Vec<Value> = self
            .modal
            .items
            .iter()
            .zip(&self.values)
            .filter_map(|(item, v)| {
                let ModalItem::Field(f) = item else { return None };
                let mut c = json!({"type": f.kind, "custom_id": f.custom_id});
                match (f.kind, v) {
                    (mk::FILE_UPLOAD, FieldValue::Files(files)) => {
                        c["values"] = json!((next..next + files.len()).map(|i| i.to_string()).collect::<Vec<_>>());
                        next += files.len();
                    }
                    (mk::TEXT_INPUT, FieldValue::Text(t)) => c["value"] = json!(t),
                    (mk::RADIO_GROUP, FieldValue::Picks(p)) => c["value"] = json!(p.first()),
                    (mk::CHECKBOX, FieldValue::Check(on)) => c["value"] = json!(on),
                    (_, FieldValue::Picks(p)) => c["values"] = json!(p),
                    _ => return None,
                }
                Some(if f.legacy { json!({"type": mk::ACTION_ROW, "components": [c]}) } else { json!({"type": mk::LABEL, "component": c}) })
            })
            .collect();
        let mut body = json!({
            "type": 5,
            "application_id": self.modal.application_id,
            "channel_id": self.channel_id,
            "session_id": session_id,
            "nonce": nonce,
            "data": {"id": self.modal.id, "custom_id": self.modal.custom_id, "components": components},
        });
        if let Some(g) = self.guild_id {
            body["guild_id"] = json!(g);
        }
        body
    }
}

fn start_value(item: &ModalItem) -> FieldValue {
    match item {
        ModalItem::Text(_) => FieldValue::Picks(Vec::new()),
        ModalItem::Field(f) => match f.kind {
            mk::TEXT_INPUT => FieldValue::Text(f.value.clone()),
            mk::CHECKBOX => FieldValue::Check(!f.defaults.is_empty()),
            mk::FILE_UPLOAD => FieldValue::Files(Vec::new()),
            _ => FieldValue::Picks(f.defaults.clone()),
        },
    }
}

fn field_problem(f: &ModalField, v: &FieldValue, limit: u64) -> Option<String> {
    let name = if f.label.is_empty() { "This field" } else { f.label.as_str() };
    match v {
        FieldValue::Text(t) => {
            let n = t.chars().count();
            if n == 0 && f.required {
                Some(format!("{name} is required"))
            } else if n > 0 && n < f.min_len {
                Some(format!("Write at least {} characters ({n} so far)", f.min_len))
            } else if n > f.max_len {
                Some(format!("At most {} characters", f.max_len))
            } else {
                None
            }
        }
        FieldValue::Files(p) if p.len() < f.min => Some(if f.min == 1 { format!("Add a file for {name}") } else { format!("Add at least {} files", f.min) }),
        FieldValue::Files(p) => p.iter().find(|x| x.size > limit).map(|x| format!("{} is larger than {} MB", x.name, limit / (1024 * 1024))),
        FieldValue::Picks(p) if f.kind == mk::RADIO_GROUP => (p.is_empty() && f.required).then(|| format!("Choose one for {name}")),
        FieldValue::Picks(p) if p.len() < f.min => Some(if f.min == 1 { format!("Choose one for {name}") } else { format!("Choose at least {}", f.min) }),
        FieldValue::Picks(p) if p.len() > f.max => Some(format!("Choose at most {}", f.max)),
        _ => None,
    }
}

impl AppState {
    /// An interaction of mine was taken by Discord: a form may follow for it.
    pub(super) fn note_interaction(&mut self, nonce: &str) {
        let asked = &mut self.chat.components.modal.asked;
        asked.retain(|(_, t)| t.elapsed() < ASK_WINDOW);
        if asked.len() >= MAX_ASKED {
            asked.remove(0);
        }
        asked.push((nonce.to_owned(), Instant::now()));
    }

    /// INTERACTION_MODAL_CREATE: opens the form when it answers an interaction of mine (its nonce,
    /// or, when the payload has none, the latest one still waiting); anything else is dropped.
    /// A form that is being sent is not replaced.
    pub fn open_modal(&mut self, modal: AppModal) {
        let m = &mut self.chat.components.modal;
        m.asked.retain(|(_, t)| t.elapsed() < ASK_WINDOW);
        let at = match &modal.nonce {
            Some(n) => m.asked.iter().position(|(a, _)| a == n),
            None => m.asked.len().checked_sub(1),
        };
        let Some(at) = at else { return };
        if m.draft.as_ref().is_some_and(|d| d.sending.is_some()) {
            return;
        }
        m.asked.remove(at);
        let Some(channel_id) = modal.channel_id.or(self.selected_channel) else { return };
        let guild_id = self.channels.get(&channel_id).and_then(|c| c.guild_id);
        let limit = self.upload_limit(channel_id);
        self.chat.components.modal.draft = Some(ModalDraft::new(modal, guild_id, channel_id, limit));
    }

    /// The answer of `POST /interactions` for the form's submit: `Some` when `nonce` is the
    /// submit's. Taken by Discord, the form keeps waiting for the app (`modal_ended`); refused, it
    /// stays open with Discord's words.
    pub(super) fn modal_sent(&mut self, nonce: &str, result: &Result<(), String>) -> Option<Option<String>> {
        let draft = self.chat.components.modal.draft.as_mut().filter(|d| d.sending.as_deref() == Some(nonce))?;
        match result {
            Ok(()) => draft.taken = Some(Instant::now()),
            Err(e) => {
                draft.sending = None;
                draft.error = Some(e.clone());
            }
        }
        Some(None)
    }

    /// The gateway ended the submit's interaction: the app answered (the form closes) or did not
    /// (the form stays, saying so).
    pub(super) fn modal_ended(&mut self, nonce: &str, stage: crate::model::InteractionStage) {
        use crate::model::InteractionStage as S;
        let m = &mut self.chat.components.modal;
        if stage == S::Created || !m.draft.as_ref().is_some_and(|d| d.sending.as_deref() == Some(nonce)) {
            return;
        }
        if stage == S::Succeeded {
            m.draft = None;
        } else if let Some(d) = m.draft.as_mut() {
            (d.sending, d.taken) = (None, None);
            d.error = Some("The app did not answer your form. Try again.".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::InteractionStage;

    fn form(nonce: Option<&str>) -> AppModal {
        AppModal::parse(&json!({
            "id": "900", "nonce": nonce, "application_id": "5", "channel_id": "3", "title": "T", "custom_id": "bug",
            "components": [
                {"type": 18, "label": "Summary", "component": {"type": 4, "custom_id": "sum", "min_length": 3, "max_length": 10}},
                {"type": 18, "label": "Kind", "component": {"type": 21, "custom_id": "kind", "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}]}},
                {"type": 18, "label": "Tags", "component": {"type": 22, "custom_id": "tags", "required": false, "max_values": 2, "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}, {"label": "C", "value": "c"}]}},
                {"type": 18, "label": "Sure", "component": {"type": 23, "custom_id": "ok"}},
            ],
        }))
        .unwrap()
    }

    #[test]
    fn a_form_opens_only_for_an_interaction_i_started() {
        let mut s = AppState::default();
        s.open_modal(form(Some("n1")));
        assert!(s.chat.components.modal.draft.is_none(), "nobody asked");
        s.note_interaction("other");
        s.open_modal(form(Some("n1")));
        assert!(s.chat.components.modal.draft.is_none(), "another interaction's nonce");
        s.note_interaction("n1");
        s.open_modal(form(Some("n1")));
        let d = s.chat.components.modal.draft.as_ref().unwrap();
        assert_eq!((d.channel_id, d.modal.title.as_str()), (Id(3), "T"));
        s.chat.components.modal.draft = None;
        s.open_modal(form(Some("n1")));
        assert!(s.chat.components.modal.draft.is_none(), "an answer opens one form, once");
        s.note_interaction("n2");
        s.open_modal(form(None));
        assert!(s.chat.components.modal.draft.is_some(), "no nonce: the latest one waiting");
    }

    #[test]
    fn fields_are_checked_before_anything_is_sent() {
        let mut d = ModalDraft::new(form(None), None, Id(3), 20 << 20);
        assert_eq!(d.first_problem().map(|p| p.0), Some(0), "a required text is empty");
        d.values[0] = FieldValue::Text("ab".into());
        assert!(d.problem(0).unwrap().contains("at least 3"));
        d.values[0] = FieldValue::Text("abcdefghijk".into());
        assert!(d.problem(0).unwrap().contains("At most 10"));
        d.values[0] = FieldValue::Text("abc".into());
        assert_eq!(d.first_problem().map(|p| p.0), Some(1), "the radio group needs one");
        d.values[1] = FieldValue::Picks(vec!["b".into()]);
        assert!(d.first_problem().is_none(), "an optional group may stay empty");
        d.values[2] = FieldValue::Picks(vec!["a".into(), "b".into(), "c".into()]);
        assert!(d.problem(2).unwrap().contains("at most 2"));
    }

    #[test]
    fn the_submit_body_names_the_form_and_every_field() {
        let mut d = ModalDraft::new(form(None), Some(Id(2)), Id(3), 20 << 20);
        d.values = vec![FieldValue::Text("Crash".into()), FieldValue::Picks(vec!["b".into()]), FieldValue::Picks(vec!["a".into(), "c".into()]), FieldValue::Check(true)];
        let b = d.body("sess", "77");
        assert_eq!((b["type"].as_u64(), b["application_id"].as_str(), b["channel_id"].as_str(), b["guild_id"].as_str()), (Some(5), Some("5"), Some("3"), Some("2")));
        assert_eq!((b["session_id"].as_str(), b["nonce"].as_str(), b["data"]["id"].as_str(), b["data"]["custom_id"].as_str()), (Some("sess"), Some("77"), Some("900"), Some("bug")));
        assert_eq!(
            b["data"]["components"],
            json!([
                {"type": 18, "component": {"type": 4, "custom_id": "sum", "value": "Crash"}},
                {"type": 18, "component": {"type": 21, "custom_id": "kind", "value": "b"}},
                {"type": 18, "component": {"type": 22, "custom_id": "tags", "values": ["a", "c"]}},
                {"type": 18, "component": {"type": 23, "custom_id": "ok", "value": true}},
            ])
        );
        d.modal.items.truncate(1);
        if let ModalItem::Field(f) = &mut d.modal.items[0] {
            f.legacy = true;
        }
        assert_eq!(d.body("s", "n")["data"]["components"], json!([{"type": 1, "components": [{"type": 4, "custom_id": "sum", "value": "Crash"}]}]));
    }

    #[test]
    fn the_answer_closes_the_form_or_keeps_it_with_discords_words() {
        let mut s = AppState::default();
        s.note_interaction("n1");
        s.open_modal(form(Some("n1")));
        s.chat.components.modal.draft.as_mut().unwrap().sending = Some("sub".into());
        assert_eq!(s.modal_sent("zzz", &Ok(())), None, "not the submit");
        assert_eq!(s.modal_sent("sub", &Err("Invalid Form Body".into())), Some(None));
        let d = s.chat.components.modal.draft.as_ref().unwrap();
        assert!(d.sending.is_none() && d.error.as_deref() == Some("Invalid Form Body"));
        s.chat.components.modal.draft.as_mut().unwrap().sending = Some("sub2".into());
        assert_eq!(s.modal_sent("sub2", &Ok(())), Some(None));
        let d = s.chat.components.modal.draft.as_ref().unwrap();
        assert!(d.sending.is_some() && d.answer_left().is_some(), "taken by Discord: waits for the app");
        s.modal_ended("zzz", InteractionStage::Failed);
        assert!(s.chat.components.modal.draft.is_some(), "another interaction");
        s.modal_ended("sub2", InteractionStage::Created);
        assert!(s.chat.components.modal.draft.as_ref().unwrap().sending.is_some(), "created is not the end");
        s.modal_ended("sub2", InteractionStage::Failed);
        let d = s.chat.components.modal.draft.as_ref().unwrap();
        assert!(d.sending.is_none() && d.taken.is_none() && d.error.as_deref().is_some_and(|e| e.contains("did not answer")));
        s.chat.components.modal.draft.as_mut().unwrap().sending = Some("sub3".into());
        s.modal_ended("sub3", InteractionStage::Succeeded);
        assert!(s.chat.components.modal.draft.is_none(), "the app answered");
    }

    fn with_files() -> ModalDraft {
        let m = AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "up", "components": [
            {"type": 18, "label": "Logs", "component": {"type": 19, "custom_id": "logs", "max_values": 3}},
            {"type": 18, "label": "Name", "component": {"type": 4, "custom_id": "name", "required": false}},
            {"type": 18, "label": "More", "component": {"type": 19, "custom_id": "more", "required": false}},
        ]}))
        .unwrap();
        ModalDraft::new(m, None, Id(3), 20 << 20)
    }

    fn picked(name: &str, size: u64) -> PickedFile {
        PickedFile { path: name.into(), name: name.into(), size }
    }

    #[test]
    fn upload_fields_need_their_files_within_the_size_limit() {
        let mut d = with_files();
        assert!(d.problem(0).unwrap().contains("Add a file for Logs"));
        d.values[0] = FieldValue::Files(vec![picked("a.txt", 10), picked("big.bin", 30 << 20)]);
        assert!(d.problem(0).unwrap().contains("big.bin is larger than 20 MB"), "the account's limit for this chat");
        d.values[0] = FieldValue::Files(vec![picked("a.txt", 10)]);
        assert!(d.first_problem().is_none(), "an optional upload may stay empty");
    }

    #[test]
    fn uploaded_files_are_numbered_across_fields_and_go_with_the_submit() {
        let mut d = with_files();
        d.values[0] = FieldValue::Files(vec![picked("a.txt", 10), picked("b.txt", 20)]);
        d.values[2] = FieldValue::Files(vec![picked("c.txt", 5)]);
        let names: Vec<String> = d.files().into_iter().map(|f| f.filename).collect();
        assert_eq!(names, ["a.txt", "b.txt", "c.txt"]);
        let b = d.body("s", "n");
        let c = &b["data"]["components"];
        assert_eq!(c[0]["component"], json!({"type": 19, "custom_id": "logs", "values": ["0", "1"]}));
        assert_eq!(c[2]["component"], json!({"type": 19, "custom_id": "more", "values": ["2"]}));
        assert!(b["data"].get("attachments").is_none(), "the backend names the uploads once they are stored");
    }

    #[test]
    fn a_form_being_sent_is_not_replaced() {
        let mut s = AppState::default();
        s.note_interaction("a");
        s.open_modal(form(Some("a")));
        s.chat.components.modal.draft.as_mut().unwrap().sending = Some("sub".into());
        s.note_interaction("b");
        let mut other = form(Some("b"));
        other.id = Id(1);
        s.open_modal(other);
        assert_eq!(s.chat.components.modal.draft.as_ref().unwrap().modal.id, Id(900));
    }
}
