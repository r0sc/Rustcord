//! Voice channel status and "active since": CHANNEL_INFO (the answer to op 43) and the two live
//! updates (docs/VOICE_NOTES.md §1.3). The time field's wire form is not confirmed, so an ISO
//! string and a number (ms, or s) are both read; one that is neither is ignored.

use super::data;
use crate::model::{GatewayEvent, Id, VoiceInfoEvent};
use serde::Deserialize;
use serde_json::Value;

/// Names handled by `dispatch`.
pub(super) const EVENTS: [&str; 3] = ["CHANNEL_INFO", "VOICE_CHANNEL_STATUS_UPDATE", "VOICE_CHANNEL_START_TIME_UPDATE"];

#[derive(Deserialize, Default)]
#[serde(default)]
struct Row {
    id: Id,
    #[serde(deserialize_with = "present")]
    status: Option<Value>,
    #[serde(deserialize_with = "present")]
    voice_start_time: Option<Value>,
}

/// A field that is there, null included (a plain `Option` would read null as absent).
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wire {
    channels: Vec<Row>,
    #[serde(flatten)]
    one: Row,
}

/// The field a payload carries: absent -> None, null -> cleared, else the read value.
fn field<T>(v: Option<Value>, read: impl Fn(&Value) -> Option<T>) -> Option<Option<T>> {
    v.map(|v| read(&v))
}

/// A status: text up to 500 characters; empty is a cleared status.
fn status(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(500).collect())
}

/// Unix milliseconds from an ISO-8601 string, or a number of ms (or s below 10^11).
pub(crate) fn unix_ms(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp_millis()),
        Value::Number(n) => n.as_i64().map(|n| if n < 100_000_000_000 { n * 1000 } else { n }),
        _ => None,
    }
}

/// One of `EVENTS` -> an event per channel named; none without a channel id.
pub(super) fn dispatch(t: &str, b: &[u8]) -> serde_json::Result<Vec<GatewayEvent>> {
    let w: Wire = data(b)?;
    let rows = if t == "CHANNEL_INFO" { w.channels } else { vec![w.one] };
    Ok(rows
        .into_iter()
        .filter(|r| !r.id.is_zero())
        .map(|r| GatewayEvent::VoiceInfo(VoiceInfoEvent::Channel { id: r.id, status: field(r.status, status), start: field(r.voice_start_time, unix_ms) }))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: &str, d: &str) -> Vec<VoiceInfoEvent> {
        let raw = format!(r#"{{"op":0,"t":"{t}","s":1,"d":{d}}}"#);
        super::super::dispatch(t, raw.as_bytes(), Id(1))
            .unwrap()
            .into_iter()
            .map(|e| match e {
                GatewayEvent::VoiceInfo(v) => v,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn channel_info_lists_status_and_start() {
        let r = ev("CHANNEL_INFO", r#"{"guild_id":"1","channels":[{"id":"5","status":"Movie night","voice_start_time":"2026-12-05T19:30:00+00:00"},{"id":"6","status":null},{"id":"0"}]}"#);
        assert_eq!(r.len(), 2, "no id, no event");
        assert_eq!(r[0], VoiceInfoEvent::Channel { id: Id(5), status: Some(Some("Movie night".into())), start: Some(Some(1_796_499_000_000)) });
        assert_eq!(r[1], VoiceInfoEvent::Channel { id: Id(6), status: Some(None), start: None });
    }

    #[test]
    fn live_updates_carry_one_channel() {
        assert_eq!(ev("VOICE_CHANNEL_STATUS_UPDATE", r#"{"id":"5","guild_id":"1","status":"  "}"#), [VoiceInfoEvent::Channel { id: Id(5), status: Some(None), start: None }]);
        assert_eq!(ev("VOICE_CHANNEL_START_TIME_UPDATE", r#"{"id":"5","guild_id":"1","voice_start_time":1796499000}"#), [VoiceInfoEvent::Channel { id: Id(5), status: None, start: Some(Some(1_796_499_000_000)) }]);
        assert_eq!(ev("VOICE_CHANNEL_START_TIME_UPDATE", r#"{"id":"5","voice_start_time":null}"#), [VoiceInfoEvent::Channel { id: Id(5), status: None, start: Some(None) }]);
        assert_eq!(ev("VOICE_CHANNEL_START_TIME_UPDATE", r#"{"id":"5","voice_start_time":true}"#), [VoiceInfoEvent::Channel { id: Id(5), status: None, start: Some(None) }]);
    }
}
