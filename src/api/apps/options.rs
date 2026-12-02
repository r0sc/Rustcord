//! The options of a slash command: what the index says about each one (kind, choices, limits)
//! and the checks that run before a command is sent: required values, type, min and max value,
//! min and max length, the allowed channel kinds. Discord rejects a bad value anyway; checking
//! first lets the box point at the field instead of a refusal.
//!
//! OWNERSHIP: apps engineer.

use super::interactions::{kind, OptionValue};
use crate::model::Id;
use serde_json::Value;

/// Choices kept per option (Discord allows 25).
const MAX_CHOICES: usize = 25;
/// Integers beyond this are not exact in the API's doubles.
const MAX_INT: i64 = 1 << 53;

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub name: String,
    /// A string or a number, as the option's kind says.
    pub value: Value,
}

/// One option of a command (not a subcommand).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandOption {
    /// What is sent.
    pub name: String,
    /// The name in my language when the app translates it.
    pub shown: String,
    pub description: String,
    pub kind: u8,
    pub required: bool,
    /// Fixed choices (the value must be one of them).
    pub choices: Vec<Choice>,
    pub min_value: Option<f64>,
    pub max_value: Option<f64>,
    pub min_length: Option<u32>,
    pub max_length: Option<u32>,
    /// Channel kinds a channel option accepts; empty = any.
    pub channel_types: Vec<u8>,
    /// The app suggests values while I type (`POST /interactions` type 4).
    pub autocomplete: bool,
    /// What an attachment option takes: `image`, `video`, `audio` or dot-prefixed extensions; empty = any.
    pub file_types: Vec<String>,
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "apng"];
const VIDEO_EXT: &[&str] = &["mp4", "mov", "webm", "mkv", "avi", "m4v"];
const AUDIO_EXT: &[&str] = &["mp3", "ogg", "wav", "flac", "m4a", "opus", "aac"];

impl CommandOption {
    /// The extensions (lowercase, no dot) an attachment option takes; empty = any file.
    pub fn file_exts(&self) -> Vec<String> {
        self.file_types
            .iter()
            .flat_map(|t| match t.as_str() {
                "image" => IMAGE_EXT.iter().map(|s| (*s).to_owned()).collect(),
                "video" => VIDEO_EXT.iter().map(|s| (*s).to_owned()).collect(),
                "audio" => AUDIO_EXT.iter().map(|s| (*s).to_owned()).collect(),
                other => vec![other.trim_start_matches('.').to_lowercase()],
            })
            .collect()
    }

    /// Words for a path whose extension the option does not take.
    fn file_type_error(&self, path: &str) -> Option<String> {
        let exts = self.file_exts();
        let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if exts.is_empty() || exts.contains(&ext) {
            return None;
        }
        let kinds: Vec<String> = self
            .file_types
            .iter()
            .map(|t| match t.as_str() {
                "image" => "images".to_owned(),
                "video" => "videos".to_owned(),
                "audio" => "audio files".to_owned(),
                other => other.to_owned(),
            })
            .collect();
        Some(format!("This command takes {}", kinds.join(", ")))
    }

    /// Members, roles, channels: the value is an id the user picks by name.
    pub fn picks_object(&self) -> bool {
        matches!(self.kind, kind::USER | kind::CHANNEL | kind::ROLE | kind::MENTIONABLE)
    }
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn number(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn count(v: &Value, key: &str) -> Option<u32> {
    v.get(key).and_then(Value::as_u64).map(|n| n.min(u64::from(u32::MAX)) as u32)
}

/// One option, leniently; None for an entry without a name or with a kind that carries no value
/// (subcommands). An attachment option's value is the picked file's path until the UI turns it
/// into the file's number in the request.
pub fn option_of(v: &Value) -> Option<CommandOption> {
    let kind = v.get("type").and_then(Value::as_u64)? as u8;
    if !matches!(kind, kind::STRING | kind::INTEGER | kind::BOOLEAN | kind::USER | kind::CHANNEL | kind::ROLE | kind::MENTIONABLE | kind::NUMBER | kind::ATTACHMENT) {
        return None;
    }
    let name = text(v, "name").filter(|n| !n.is_empty())?;
    let choices = v
        .get("choices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| Some(Choice { name: text(c, "name_localized").or_else(|| text(c, "name"))?, value: c.get("value").filter(|x| x.is_string() || x.is_number())?.clone() }))
        .take(MAX_CHOICES)
        .collect();
    Some(CommandOption {
        shown: text(v, "name_localized").filter(|n| !n.is_empty()).unwrap_or_else(|| name.clone()),
        name,
        description: text(v, "description_localized").or_else(|| text(v, "description")).unwrap_or_default(),
        kind,
        required: v.get("required").and_then(Value::as_bool) == Some(true),
        choices,
        min_value: number(v, "min_value"),
        max_value: number(v, "max_value"),
        min_length: count(v, "min_length"),
        max_length: count(v, "max_length"),
        channel_types: v.get("channel_types").and_then(Value::as_array).into_iter().flatten().filter_map(|t| t.as_u64().map(|t| t as u8)).collect(),
        autocomplete: v.get("autocomplete").and_then(Value::as_bool) == Some(true),
        file_types: v.get("file_types").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|t| !t.is_empty()).map(str::to_owned).take(10).collect(),
    })
}

/// What the user entered into one field: the text in the box, and the thing picked from a list
/// (a choice's value, `true` / `false`, an id) when the text is its name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub text: String,
    pub picked: Option<Value>,
}

/// An id typed or pasted: bare digits or a mention (`<@1>`, `<@!1>`, `<@&1>`, `<#1>`).
fn id_in(text: &str) -> Option<Id> {
    let t = text.trim();
    let digits = t.strip_prefix("<").and_then(|r| r.strip_suffix(">")).map_or(t, |inner| inner.trim_start_matches(['@', '#', '!', '&']));
    (digits.len() >= 15 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok().map(Id)).flatten()
}

fn within(n: f64, o: &CommandOption) -> Result<(), String> {
    let show = |x: f64| if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { x.to_string() };
    match (o.min_value, o.max_value) {
        (Some(lo), _) if n < lo => Err(format!("At least {}", show(lo))),
        (_, Some(hi)) if n > hi => Err(format!("At most {}", show(hi))),
        _ => Ok(()),
    }
}

/// The value of one field: `Ok(None)` for an optional one left empty, `Err` with the words for
/// the field otherwise. `channel_kind` tells the kind of a channel id (None = unknown here).
pub fn check(o: &CommandOption, e: &Entry, channel_kind: &dyn Fn(Id) -> Option<u8>) -> Result<Option<Value>, String> {
    let empty = e.text.trim().is_empty() && e.picked.is_none();
    if empty {
        return if o.required { Err("Required".into()) } else { Ok(None) };
    }
    if !o.choices.is_empty() {
        let picked = e.picked.as_ref().filter(|v| o.choices.iter().any(|c| &c.value == *v));
        return picked.cloned().map(Some).ok_or_else(|| "Pick one of the choices".into());
    }
    let t = e.text.trim();
    match o.kind {
        kind::STRING => {
            let value = match &e.picked {
                Some(v @ Value::String(_)) if o.autocomplete => v.clone(),
                _ => Value::String(e.text.clone()),
            };
            let len = value.as_str().map_or(0, |s| s.chars().count()) as u32;
            match (o.min_length, o.max_length) {
                (Some(lo), _) if len < lo => Err(format!("At least {lo} characters")),
                (_, Some(hi)) if len > hi => Err(format!("At most {hi} characters")),
                _ => Ok(Some(value)),
            }
        }
        kind::INTEGER => {
            let n = match &e.picked {
                Some(v) if o.autocomplete => v.as_i64().ok_or("Not a whole number")?,
                _ => t.parse::<i64>().map_err(|_| "Enter a whole number".to_owned())?,
            };
            if n.abs() > MAX_INT {
                return Err("Too large".into());
            }
            within(n as f64, o)?;
            Ok(Some(Value::from(n)))
        }
        kind::NUMBER => {
            let n = match &e.picked {
                Some(v) if o.autocomplete => v.as_f64().ok_or("Not a number")?,
                _ => t.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite()).ok_or("Enter a number")?,
            };
            within(n, o)?;
            Ok(Some(Value::from(n)))
        }
        kind::BOOLEAN => match &e.picked {
            Some(Value::Bool(b)) => Ok(Some(Value::Bool(*b))),
            _ => Err("Pick true or false".into()),
        },
        kind::USER | kind::ROLE | kind::MENTIONABLE | kind::CHANNEL => {
            let id = e.picked.as_ref().and_then(Value::as_str).and_then(|s| s.parse().ok().map(Id)).or_else(|| id_in(&e.text));
            let Some(id) = id else {
                return Err(match o.kind {
                    kind::USER => "Pick a member from the list",
                    kind::ROLE => "Pick a role from the list",
                    kind::CHANNEL => "Pick a channel from the list",
                    _ => "Pick a member or role from the list",
                }
                .into());
            };
            if o.kind == kind::CHANNEL && !o.channel_types.is_empty() && !channel_kind(id).is_some_and(|k| o.channel_types.contains(&k)) {
                return Err("Not a channel this option takes".into());
            }
            Ok(Some(Value::String(id.0.to_string())))
        }
        kind::ATTACHMENT => match e.picked.as_ref().and_then(Value::as_str) {
            Some(path) if !path.is_empty() => o.file_type_error(path).map_or_else(|| Ok(Some(Value::String(path.to_owned()))), Err),
            _ => Err("Choose a file".into()),
        },
        _ => Err("Not supported".into()),
    }
}

/// Every field checked, in the command's order.
pub fn check_all(options: &[CommandOption], entries: &[Entry], channel_kind: &dyn Fn(Id) -> Option<u8>) -> Vec<Result<Option<Value>, String>> {
    options.iter().enumerate().map(|(i, o)| check(o, entries.get(i).unwrap_or(&Entry::default()), channel_kind)).collect()
}

/// The values to send, or the first field that fails (its index and words).
pub fn values(options: &[CommandOption], entries: &[Entry], channel_kind: &dyn Fn(Id) -> Option<u8>) -> Result<Vec<OptionValue>, (usize, String)> {
    let mut out = Vec::new();
    for (i, r) in check_all(options, entries, channel_kind).into_iter().enumerate() {
        if let Some(value) = r.map_err(|e| (i, e))? {
            out.push(OptionValue { name: options[i].name.clone(), kind: options[i].kind, value });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opt(kind: u8) -> CommandOption {
        CommandOption { name: "x".into(), shown: "x".into(), kind, ..Default::default() }
    }

    #[test]
    fn file_types_filter_attachments() {
        let o = option_of(&json!({"type": 11, "name": "pic", "file_types": ["image", ".TXT"]})).unwrap();
        assert_eq!(o.file_types, ["image", ".TXT"]);
        let pick = |p: &str| check(&o, &Entry { text: "f".into(), picked: Some(json!(p)) }, &none);
        assert!(pick("/a/b.PNG").is_ok());
        assert!(pick("/a/b.txt").is_ok());
        assert_eq!(pick("/a/b.mp4").unwrap_err(), "This command takes images, .TXT");
        assert_eq!(pick("/a/noext").unwrap_err(), "This command takes images, .TXT");
        let any = option_of(&json!({"type": 11, "name": "f"})).unwrap();
        assert!(check(&any, &Entry { text: "f".into(), picked: Some(json!("/a/b.mp4")) }, &none).is_ok());
    }

    fn typed(s: &str) -> Entry {
        Entry { text: s.into(), picked: None }
    }

    fn none(_: Id) -> Option<u8> {
        None
    }

    #[test]
    fn index_options_keep_kinds_choices_and_limits() {
        let v = json!({"type":3,"name":"mode","name_localized":"modus","description":"d","required":true,"autocomplete":false,
            "choices":[{"name":"Fast","value":"f"},{"name":"bad"},{"name":"Slow","value":"s"}],"min_length":2,"max_length":9});
        let o = option_of(&v).unwrap();
        assert_eq!((o.name.as_str(), o.shown.as_str(), o.kind, o.required, o.min_length, o.max_length), ("mode", "modus", 3, true, Some(2), Some(9)));
        assert_eq!(o.choices.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Fast", "Slow"], "a choice without a value is left out");
        let n = option_of(&json!({"type":4,"name":"n","min_value":1,"max_value":10.5,"channel_types":[0,5]})).unwrap();
        assert_eq!((n.min_value, n.max_value, n.channel_types.clone()), (Some(1.0), Some(10.5), vec![0, 5]));
        assert!(option_of(&json!({"type":1,"name":"sub"})).is_none(), "subcommands carry no value");
        assert_eq!(option_of(&json!({"type":11,"name":"file","required":true})).map(|o| (o.kind, o.required)), Some((kind::ATTACHMENT, true)));
        assert!(option_of(&json!({"type":3})).is_none() && option_of(&json!(5)).is_none());
    }

    #[test]
    fn required_and_optional_fields() {
        let mut o = opt(kind::STRING);
        assert_eq!(check(&o, &typed("  "), &none), Ok(None), "optional and empty");
        o.required = true;
        assert_eq!(check(&o, &typed(""), &none), Err("Required".into()));
        assert_eq!(check(&o, &typed(" hi "), &none), Ok(Some(json!(" hi "))), "a string is sent as typed");
    }

    #[test]
    fn string_length_counts_characters() {
        let o = CommandOption { min_length: Some(2), max_length: Some(3), ..opt(kind::STRING) };
        assert!(check(&o, &typed("a"), &none).is_err() && check(&o, &typed("äöü"), &none).is_ok() && check(&o, &typed("abcd"), &none).is_err());
    }

    #[test]
    fn numbers_are_parsed_and_bounded() {
        let int = CommandOption { min_value: Some(1.0), max_value: Some(10.0), ..opt(kind::INTEGER) };
        assert_eq!(check(&int, &typed("5"), &none), Ok(Some(json!(5))));
        assert_eq!(check(&int, &typed("0"), &none), Err("At least 1".into()));
        assert_eq!(check(&int, &typed("11"), &none), Err("At most 10".into()));
        assert!(check(&int, &typed("2.5"), &none).is_err() && check(&int, &typed("x"), &none).is_err());
        assert_eq!(check(&opt(kind::INTEGER), &typed("9007199254740993"), &none), Err("Too large".into()));
        let num = CommandOption { max_value: Some(1.5), ..opt(kind::NUMBER) };
        assert_eq!(check(&num, &typed("1,25"), &none), Ok(Some(json!(1.25))), "a decimal comma works");
        assert_eq!(check(&num, &typed("2"), &none), Err("At most 1.5".into()));
        assert!(check(&num, &typed("NaN"), &none).is_err() && check(&num, &typed("inf"), &none).is_err());
    }

    #[test]
    fn choices_must_be_picked_and_a_boolean_is_true_or_false() {
        let o = CommandOption { choices: vec![Choice { name: "Fast".into(), value: json!("f") }], ..opt(kind::STRING) };
        assert!(check(&o, &typed("f"), &none).is_err(), "typing a value is not picking a choice");
        assert_eq!(check(&o, &Entry { text: "Fast".into(), picked: Some(json!("f")) }, &none), Ok(Some(json!("f"))));
        assert!(check(&o, &Entry { text: "x".into(), picked: Some(json!("z")) }, &none).is_err(), "a value that is no choice");
        let b = opt(kind::BOOLEAN);
        assert_eq!(check(&b, &Entry { text: "True".into(), picked: Some(json!(true)) }, &none), Ok(Some(json!(true))));
        assert!(check(&b, &typed("true"), &none).is_err());
    }

    #[test]
    fn objects_are_picked_or_pasted_as_ids_and_channels_keep_their_kinds() {
        let user = opt(kind::USER);
        assert_eq!(check(&user, &Entry { text: "@Ann".into(), picked: Some(json!("123456789012345678")) }, &none), Ok(Some(json!("123456789012345678"))));
        assert_eq!(check(&user, &typed("<@!123456789012345678>"), &none), Ok(Some(json!("123456789012345678"))));
        assert_eq!(check(&opt(kind::ROLE), &typed("<@&123456789012345678>"), &none), Ok(Some(json!("123456789012345678"))));
        assert!(check(&user, &typed("Ann"), &none).is_err() && check(&user, &typed("12"), &none).is_err());
        let ch = CommandOption { channel_types: vec![0], ..opt(kind::CHANNEL) };
        let kinds = |id: Id| (id.0 == 123456789012345678).then_some(0u8);
        assert!(check(&ch, &typed("<#123456789012345678>"), &kinds).is_ok());
        assert!(check(&ch, &typed("<#123456789012345679>"), &kinds).is_err(), "an unknown channel");
        assert!(check(&CommandOption { channel_types: vec![2], ..ch }, &typed("<#123456789012345678>"), &kinds).is_err(), "a text channel where voice is asked");
    }

    #[test]
    fn autocomplete_values_may_be_typed_or_suggested() {
        let o = CommandOption { autocomplete: true, ..opt(kind::STRING) };
        assert_eq!(check(&o, &typed("free"), &none), Ok(Some(json!("free"))));
        assert_eq!(check(&o, &Entry { text: "Nice".into(), picked: Some(json!("id-9")) }, &none), Ok(Some(json!("id-9"))));
        let n = CommandOption { autocomplete: true, ..opt(kind::INTEGER) };
        assert_eq!(check(&n, &Entry { text: "Seven".into(), picked: Some(json!(7)) }, &none), Ok(Some(json!(7))));
    }

    #[test]
    fn a_file_option_needs_a_picked_file_and_carries_its_path() {
        let o = CommandOption { required: true, ..opt(kind::ATTACHMENT) };
        assert_eq!(check(&o, &typed(""), &none), Err("Required".into()));
        assert_eq!(check(&o, &Entry { text: "cat.png".into(), picked: Some(json!("C:/pics/cat.png")) }, &none), Ok(Some(json!("C:/pics/cat.png"))));
        assert_eq!(check(&o, &typed("cat.png"), &none), Err("Choose a file".into()), "typing a name picks nothing");
        assert_eq!(check(&opt(kind::ATTACHMENT), &typed(""), &none), Ok(None), "an optional file may stay empty");
    }

    #[test]
    fn values_stop_at_the_first_bad_field_and_skip_empty_optional_ones() {
        let opts = [CommandOption { required: true, ..opt(kind::STRING) }, opt(kind::STRING), CommandOption { required: true, name: "n".into(), ..opt(kind::INTEGER) }];
        assert_eq!(values(&opts, &[typed("a"), typed(""), typed("x")], &none), Err((2, "Enter a whole number".into())));
        let ok = values(&opts, &[typed("a"), typed(""), typed("3")], &none).unwrap();
        assert_eq!(ok.iter().map(|v| (v.name.as_str(), v.kind, v.value.clone())).collect::<Vec<_>>(), [("x", 3, json!("a")), ("n", 4, json!(3))]);
        assert_eq!(values(&opts, &[], &none), Err((0, "Required".into())), "missing entries count as empty");
    }
}
