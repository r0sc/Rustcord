//! An app's popup form: the gateway's `INTERACTION_MODAL_CREATE` (the app answered one of the
//! user's own clicks or commands with callback type 9). Parsed leniently from the raw payload:
//! a field of a kind this client does not know is left out, a wrong shape is no form.
//!
//! UNVERIFIED against a live capture: the payload's own field names (`application.id` or
//! `application_id`, `nonce`, `channel_id`) and the component shapes follow Discord's developer
//! documentation for modals. The form is only shown for an interaction the user started.

use super::{Id, SelectOption};
use serde_json::Value;

/// Component types that appear in a form (Discord's numbers).
pub mod modal_kind {
    pub const ACTION_ROW: u8 = 1;
    pub const STRING_SELECT: u8 = 3;
    pub const TEXT_INPUT: u8 = 4;
    pub const USER_SELECT: u8 = 5;
    pub const ROLE_SELECT: u8 = 6;
    pub const MENTIONABLE_SELECT: u8 = 7;
    pub const CHANNEL_SELECT: u8 = 8;
    pub const TEXT_DISPLAY: u8 = 10;
    pub const LABEL: u8 = 18;
    pub const FILE_UPLOAD: u8 = 19;
    pub const RADIO_GROUP: u8 = 21;
    pub const CHECKBOX_GROUP: u8 = 22;
    pub const CHECKBOX: u8 = 23;
}
use modal_kind as mk;

/// Top-level pieces of a form (Discord allows five).
pub const MAX_ITEMS: usize = 5;
/// Files one upload field takes.
pub const MAX_FILES: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppModal {
    /// The interaction's id: the submit names it.
    pub id: Id,
    pub application_id: Id,
    /// The app's name (`application.name`), empty when the payload has none.
    pub app_name: String,
    /// The nonce of the interaction it answers.
    pub nonce: Option<String>,
    pub channel_id: Option<Id>,
    pub title: String,
    pub custom_id: String,
    pub items: Vec<ModalItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModalItem {
    /// A Text Display: markdown the user only reads.
    Text(String),
    Field(Box<ModalField>),
}

/// One input with its label.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModalField {
    /// A `modal_kind`.
    pub kind: u8,
    pub custom_id: String,
    pub label: String,
    pub description: Option<String>,
    pub required: bool,
    /// Sent back inside an action row (the older form layout) instead of a label.
    pub legacy: bool,
    /// Text input: a paragraph (style 2) instead of one line.
    pub paragraph: bool,
    pub min_len: usize,
    pub max_len: usize,
    pub placeholder: Option<String>,
    /// Text input: what the field starts with.
    pub value: String,
    /// Selects, radio and checkbox groups.
    pub options: Vec<SelectOption>,
    /// Fewest and most values (selects, checkbox groups, file uploads).
    pub min: usize,
    pub max: usize,
    /// Channel selects: the channel types they list (empty: all).
    pub channel_types: Vec<u8>,
    /// What is chosen from the start (option values, or entity ids), or a checkbox's `["true"]`.
    pub defaults: Vec<String>,
    /// File uploads: what the field takes (`image`, `video`, `audio` or dotted extensions, as a
    /// command's file option); empty = any file. Live-only: the field is not in Discord's docs.
    pub file_types: Vec<String>,
}

impl ModalField {
    pub fn is_select(&self) -> bool {
        matches!(self.kind, mk::STRING_SELECT | mk::USER_SELECT | mk::ROLE_SELECT | mk::MENTIONABLE_SELECT | mk::CHANNEL_SELECT)
    }
}

fn id_of(v: &Value) -> Option<Id> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()).filter(|n| *n != 0).map(Id)
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn count(v: &Value, key: &str) -> Option<usize> {
    v.get(key).and_then(Value::as_u64).map(|n| n as usize)
}

fn clipped(s: String, chars: usize) -> String {
    if s.chars().count() <= chars { s } else { s.chars().take(chars).collect() }
}

impl AppModal {
    /// None when it has no custom id, no id to answer, or nothing to fill in.
    pub fn parse(v: &Value) -> Option<AppModal> {
        let id = id_of(v.get("id")?)?;
        let application_id = v.get("application_id").and_then(id_of).or_else(|| v.get("application").and_then(|a| a.get("id")).and_then(id_of))?;
        let nonce = match v.get("nonce") {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        };
        let items: Vec<ModalItem> = v.get("components")?.as_array()?.iter().take(MAX_ITEMS).flat_map(item).collect();
        let custom_id = text(v, "custom_id")?;
        let m = AppModal { id, application_id, app_name: clipped(v.get("application").and_then(|a| text(a, "name")).unwrap_or_default(), 80), nonce, channel_id: v.get("channel_id").and_then(id_of), title: clipped(text(v, "title").unwrap_or_default(), 45), custom_id, items };
        let fillable = m.fields().next().is_some();
        fillable.then_some(m)
    }

    pub fn fields(&self) -> impl Iterator<Item = &ModalField> {
        self.items.iter().filter_map(|i| if let ModalItem::Field(f) = i { Some(&**f) } else { None })
    }
}

/// One top-level component: a label around a field, a text display, or an action row of the
/// older layout (one text input).
fn item(c: &Value) -> Vec<ModalItem> {
    match c.get("type").and_then(Value::as_u64).unwrap_or(0) as u8 {
        mk::LABEL => {
            let Some(inner) = c.get("component") else { return Vec::new() };
            let label = clipped(text(c, "label").unwrap_or_default(), 45);
            let description = text(c, "description").map(|d| clipped(d, 100));
            field(inner, label, description, false).map(|f| ModalItem::Field(Box::new(f))).into_iter().collect()
        }
        mk::TEXT_DISPLAY => text(c, "content").map(ModalItem::Text).into_iter().collect(),
        mk::ACTION_ROW => c
            .get("components")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|i| i.get("type").and_then(Value::as_u64) == Some(u64::from(mk::TEXT_INPUT)))
            .filter_map(|i| field(i, clipped(text(i, "label").unwrap_or_default(), 45), None, true))
            .map(|f| ModalItem::Field(Box::new(f)))
            .collect(),
        _ => Vec::new(),
    }
}

fn field(c: &Value, label: String, description: Option<String>, legacy: bool) -> Option<ModalField> {
    let kind = c.get("type")?.as_u64()? as u8;
    let custom_id = text(c, "custom_id")?;
    let options = |cap: usize| -> Vec<SelectOption> { serde_json::from_value::<Vec<SelectOption>>(c.get("options").cloned().unwrap_or_default()).unwrap_or_default().into_iter().take(cap).collect() };
    let required = c.get("required").and_then(Value::as_bool);
    let mut f = ModalField { kind, custom_id, label, description, legacy, required: required.unwrap_or(true), ..Default::default() };
    f.placeholder = text(c, "placeholder").map(|p| clipped(p, 150));
    match kind {
        mk::TEXT_INPUT => {
            f.paragraph = c.get("style").and_then(Value::as_u64) == Some(2);
            f.min_len = count(c, "min_length").unwrap_or(0).min(4000);
            f.max_len = count(c, "max_length").filter(|n| *n > 0).unwrap_or(4000).min(4000);
            f.value = clipped(c.get("value").and_then(Value::as_str).unwrap_or_default().to_owned(), f.max_len);
        }
        mk::STRING_SELECT => {
            f.options = options(25);
            f.defaults = f.options.iter().filter(|o| o.default).map(|o| o.value.clone()).collect();
            bounds(&mut f, c, 25);
        }
        mk::USER_SELECT | mk::ROLE_SELECT | mk::MENTIONABLE_SELECT | mk::CHANNEL_SELECT => {
            f.channel_types = c.get("channel_types").and_then(Value::as_array).into_iter().flatten().filter_map(|t| t.as_u64()).map(|t| t as u8).collect();
            f.defaults = c.get("default_values").and_then(Value::as_array).into_iter().flatten().filter_map(|d| d.get("id").and_then(id_of)).map(|i| i.0.to_string()).collect();
            bounds(&mut f, c, 25);
        }
        mk::RADIO_GROUP => {
            f.options = options(10);
            f.defaults = f.options.iter().filter(|o| o.default).take(1).map(|o| o.value.clone()).collect();
            (f.min, f.max) = (usize::from(f.required), 1);
            // Two to ten options make a group.
            if f.options.len() < 2 {
                return None;
            }
        }
        mk::CHECKBOX_GROUP => {
            f.options = options(10);
            f.defaults = f.options.iter().filter(|o| o.default).map(|o| o.value.clone()).collect();
            let cap = f.options.len().clamp(1, 10);
            bounds(&mut f, c, cap);
            if f.options.is_empty() {
                return None;
            }
        }
        mk::CHECKBOX => {
            f.required = false;
            if c.get("default").and_then(Value::as_bool) == Some(true) {
                f.defaults = vec!["true".into()];
            }
        }
        mk::FILE_UPLOAD => {
            f.file_types = c.get("file_types").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|t| !t.is_empty()).map(str::to_owned).take(10).collect();
            f.max = count(c, "max_values").unwrap_or(1).clamp(1, MAX_FILES);
            f.min = count(c, "min_values").unwrap_or(1).min(f.max);
            if required == Some(false) {
                f.min = 0;
            }
        }
        _ => return None,
    }
    Some(f)
}

/// (fewest, most) of a select or checkbox group: Discord's default is one and one, a field
/// that need not be filled can take none.
fn bounds(f: &mut ModalField, c: &Value, cap: usize) {
    f.max = count(c, "max_values").unwrap_or(if f.kind == mk::CHECKBOX_GROUP { cap } else { 1 }).clamp(1, cap);
    f.min = count(c, "min_values").unwrap_or(1).min(f.max);
    if !f.required {
        f.min = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn modal() -> Value {
        json!({
            "id": "900", "nonce": "77", "application": {"id": "5", "name": "Bugbot"}, "channel_id": "3",
            "title": "Report a bug", "custom_id": "bug",
            "components": [
                {"type": 10, "content": "Tell us **what** broke"},
                {"type": 18, "label": "Summary", "description": "One line", "component": {"type": 4, "custom_id": "sum", "style": 1, "max_length": 80, "value": "Crash", "placeholder": "What happened"}},
                {"type": 18, "label": "Steps", "component": {"type": 4, "custom_id": "steps", "style": 2, "required": false, "min_length": 5}},
                {"type": 18, "label": "Area", "component": {"type": 3, "custom_id": "area", "options": [{"label": "UI", "value": "ui", "default": true}, {"label": "Voice", "value": "voice"}]}},
                {"type": 18, "label": "Kind", "component": {"type": 21, "custom_id": "kind", "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b", "default": true}]}},
            ],
        })
    }

    #[test]
    fn a_form_parses_with_its_labels_and_defaults() {
        let m = AppModal::parse(&modal()).unwrap();
        assert_eq!((m.id, m.application_id, m.channel_id, m.nonce.as_deref()), (Id(900), Id(5), Some(Id(3)), Some("77")));
        assert_eq!((m.title.as_str(), m.custom_id.as_str(), m.app_name.as_str()), ("Report a bug", "bug", "Bugbot"));
        assert_eq!(m.items.len(), 5);
        assert_eq!(m.items[0], ModalItem::Text("Tell us **what** broke".into()));
        let f: Vec<_> = m.fields().collect();
        assert_eq!((f[0].label.as_str(), f[0].description.as_deref(), f[0].required, f[0].max_len, f[0].value.as_str()), ("Summary", Some("One line"), true, 80, "Crash"));
        assert!(!f[1].required && f[1].paragraph && f[1].min_len == 5 && f[1].max_len == 4000);
        assert_eq!((f[2].defaults.clone(), f[2].min, f[2].max), (vec!["ui".to_string()], 1, 1));
        assert_eq!((f[3].defaults.clone(), f[3].min, f[3].max), (vec!["b".to_string()], 1, 1));
    }

    #[test]
    fn what_cannot_be_filled_in_is_no_form() {
        assert!(AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "x", "components": [{"type": 10, "content": "hi"}]})).is_none(), "nothing to fill in");
        assert!(AppModal::parse(&json!({"id": "1", "application_id": "5", "components": [{"type": 18, "component": {"type": 4, "custom_id": "a"}}]})).is_none(), "no custom id");
        assert!(AppModal::parse(&json!({"title": "x", "application_id": "5", "custom_id": "x", "components": []})).is_none());
        assert!(AppModal::parse(&json!("nope")).is_none());
        // A field of a kind not known is skipped, the rest stays.
        let m = AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "x", "components": [{"type": 18, "component": {"type": 99, "custom_id": "q"}}, {"type": 18, "component": {"type": 4, "custom_id": "a"}}]})).unwrap();
        assert_eq!(m.fields().count(), 1);
        assert!(AppModal::parse(&json!({"id": "1", "custom_id": "x", "components": [{"type": 18, "component": {"type": 4, "custom_id": "a"}}]})).is_none(), "no app to answer");
        // A radio group needs two options.
        assert!(AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "x", "components": [{"type": 18, "component": {"type": 21, "custom_id": "r", "options": [{"label": "A", "value": "a"}]}}]})).is_none());
    }

    #[test]
    fn every_select_keeps_its_placeholder() {
        let m = AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "x", "components": [
            {"type": 18, "label": "a", "component": {"type": 3, "custom_id": "s", "placeholder": "Pick an area", "options": [{"label": "A", "value": "a"}]}},
            {"type": 18, "label": "b", "component": {"type": 6, "custom_id": "r", "placeholder": "Pick a role"}},
            {"type": 18, "label": "c", "component": {"type": 8, "custom_id": "c", "placeholder": "p".repeat(200)}},
        ]})).unwrap();
        let p: Vec<_> = m.fields().map(|f| f.placeholder.clone().unwrap_or_default()).collect();
        assert_eq!((p[0].as_str(), p[1].as_str(), p[2].chars().count()), ("Pick an area", "Pick a role", 150));
    }

    #[test]
    fn at_most_five_pieces_and_the_old_action_row_layout() {
        let rows: Vec<Value> = (0..7).map(|i| json!({"type": 1, "components": [{"type": 4, "custom_id": format!("t{i}"), "label": "L", "style": 1}]})).collect();
        let m = AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "x", "title": "y".repeat(80), "components": rows})).unwrap();
        assert_eq!(m.fields().count(), MAX_ITEMS);
        assert!(m.fields().all(|f| f.legacy && f.required));
        assert_eq!(m.title.chars().count(), 45);
    }

    #[test]
    fn selects_checkboxes_and_files_take_their_bounds() {
        let m = AppModal::parse(&json!({"id": "1", "application_id": "5", "custom_id": "x", "components": [
            {"type": 18, "label": "a", "component": {"type": 5, "custom_id": "u", "min_values": 0, "max_values": 3, "required": false, "default_values": [{"id": "42", "type": "user"}]}},
            {"type": 18, "label": "b", "component": {"type": 22, "custom_id": "g", "min_values": 2, "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}, {"label": "C", "value": "c"}]}},
            {"type": 18, "label": "c", "component": {"type": 23, "custom_id": "c", "default": true}},
            {"type": 18, "label": "d", "component": {"type": 19, "custom_id": "f", "max_values": 99, "file_types": ["image", ".TXT", ""]}},
        ]})).unwrap();
        let f: Vec<_> = m.fields().collect();
        assert_eq!((f[0].min, f[0].max, f[0].defaults.clone()), (0, 3, vec!["42".to_string()]));
        assert_eq!((f[1].min, f[1].max), (2, 3));
        assert!(!f[2].required && f[2].defaults == ["true"]);
        assert_eq!((f[3].min, f[3].max), (1, MAX_FILES));
        assert_eq!(f[3].file_types, ["image", ".TXT"], "empty entries are dropped");
        assert!(f[0].file_types.is_empty());
    }
}
