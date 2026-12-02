//! Voice channel status and "active since": CHANNEL_INFO (the answer to op 43) and the two live
//! updates (docs/VOICE_NOTES.md §1.3). The time field's wire form is not confirmed, so an ISO
//! string and a number (ms, or s) are both read; one that is neither is ignored.

use super::data;
use crate::model::{GatewayEvent, Id, VoiceInfoEvent};
use serde::Deserialize;
use serde_json::Value;

/// Names handled by `dispatch`.
pub(super) const EVENTS: [&str; 5] =
    ["CHANNEL_INFO", "VOICE_CHANNEL_STATUS_UPDATE", "VOICE_CHANNEL_START_TIME_UPDATE", "EMBEDDED_ACTIVITY_UPDATE", "EMBEDDED_ACTIVITY_UPDATE_V2"];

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

/// An id as a string or a number; zero is none.
fn id_of(v: Option<&Value>) -> Option<Id> {
    let n = match v? {
        Value::String(s) => s.parse().ok()?,
        Value::Number(n) => n.as_u64()?,
        _ => return None,
    };
    Some(Id(n)).filter(|i| !i.is_zero())
}

/// A running Activity from an EMBEDDED_ACTIVITY_UPDATE(_V2) payload or one of a call's
/// `embedded_activities`. The wire form is unconfirmed, so the fields are read wherever they may
/// sit (on the payload or under `embedded_activity`; people as ids, `{user_id}` or `{user:{id}}`
/// under `participants`, `users` or `connections`); one without a channel (`call` is the
/// fallback) or an application is ignored. No people = it ended.
pub(crate) fn activity(v: &Value, call: Option<Id>) -> Option<VoiceInfoEvent> {
    let inner = v.get("embedded_activity").unwrap_or(v);
    let pick = |k: &str| id_of(v.get(k)).or_else(|| id_of(inner.get(k)));
    let loc = |k: &str| id_of(v.get("location").and_then(|l| l.get(k))).or_else(|| id_of(inner.get("location").and_then(|l| l.get(k))));
    let channel_id = pick("channel_id").or_else(|| loc("channel_id")).or(call)?;
    let app = pick("application_id").or_else(|| id_of(inner.get("location").and_then(|l| l.get("application_id"))))?;
    let instance = ["instance_id", "activity_id"].iter().find_map(|k| inner.get(k).or_else(|| v.get(k))?.as_str()).unwrap_or_default().to_owned();
    let list = ["participants", "users", "connections"].iter().find_map(|k| inner.get(k).or_else(|| v.get(k))?.as_array());
    let person = |p: &Value| id_of(Some(p)).or_else(|| id_of(p.get("user_id"))).or_else(|| id_of(p.get("user").and_then(|u| u.get("id")))).or_else(|| id_of(p.get("id")));
    let mut users: Vec<Id> = list.map(|l| l.iter().filter_map(person).collect()).unwrap_or_default();
    users.sort();
    users.dedup();
    Some(VoiceInfoEvent::Activity { channel_id, app, instance, users })
}

/// The Activities a guild payload (GUILD_CREATE, READY_SUPPLEMENTAL) says are already running.
pub(crate) fn instances(list: &[Value]) -> impl Iterator<Item = GatewayEvent> + '_ {
    list.iter().filter_map(|a| activity(a, None)).map(GatewayEvent::VoiceInfo)
}

/// One of `EVENTS` -> an event per channel named; none without a channel id.
pub(super) fn dispatch(t: &str, b: &[u8]) -> serde_json::Result<Vec<GatewayEvent>> {
    if t.starts_with("EMBEDDED_ACTIVITY") {
        let v: Value = data(b)?;
        return Ok(activity(&v, None).map(GatewayEvent::VoiceInfo).into_iter().collect());
    }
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
    fn activities_are_read_wherever_the_fields_sit() {
        let want = |users: &[u64]| VoiceInfoEvent::Activity { channel_id: Id(5), app: Id(77), instance: "i1".into(), users: users.iter().map(|u| Id(*u)).collect() };
        assert_eq!(ev("EMBEDDED_ACTIVITY_UPDATE_V2", r#"{"channel_id":"5","guild_id":"1","application_id":"77","instance_id":"i1","participants":[{"user_id":"3"},{"user_id":"2"}]}"#), [want(&[2, 3])]);
        assert_eq!(ev("EMBEDDED_ACTIVITY_UPDATE", r#"{"guild_id":"1","channel_id":"5","embedded_activity":{"application_id":"77","instance_id":"i1","participants":[{"user":{"id":"2"}},"3","3"]}}"#), [want(&[2, 3])]);
        assert_eq!(ev("EMBEDDED_ACTIVITY_UPDATE_V2", r#"{"channel_id":"5","application_id":"77","instance_id":"i1","participants":[]}"#), [want(&[])], "nobody left: it ended");
        assert!(ev("EMBEDDED_ACTIVITY_UPDATE_V2", r#"{"channel_id":"5","participants":[{"user_id":"2"}]}"#).is_empty(), "no application");
        assert!(ev("EMBEDDED_ACTIVITY_UPDATE_V2", r#"{"application_id":"77"}"#).is_empty(), "no channel");
        assert_eq!(ev("EMBEDDED_ACTIVITY_UPDATE_V2", r#"{"location":{"channel_id":"5"},"application_id":"77","instance_id":"i1","participants":[{"user_id":"3"},{"user_id":"2"}]}"#), [want(&[2, 3])], "the V2 channel sits under location");
        let list = [serde_json::json!({"application_id": "77", "instance_id": "i1", "location": {"channel_id": "5"}, "users": ["2"]}), serde_json::json!({"application_id": "78"})];
        assert_eq!(instances(&list).count(), 1, "the one with a channel counts");
        let call = serde_json::json!({"application_id": "77", "instance_id": "i1", "users": ["2"]});
        assert_eq!(activity(&call, Some(Id(5))), Some(VoiceInfoEvent::Activity { channel_id: Id(5), app: Id(77), instance: "i1".into(), users: vec![Id(2)] }));
    }

    #[test]
    fn live_updates_carry_one_channel() {
        assert_eq!(ev("VOICE_CHANNEL_STATUS_UPDATE", r#"{"id":"5","guild_id":"1","status":"  "}"#), [VoiceInfoEvent::Channel { id: Id(5), status: Some(None), start: None }]);
        assert_eq!(ev("VOICE_CHANNEL_START_TIME_UPDATE", r#"{"id":"5","guild_id":"1","voice_start_time":1796499000}"#), [VoiceInfoEvent::Channel { id: Id(5), status: None, start: Some(Some(1_796_499_000_000)) }]);
        assert_eq!(ev("VOICE_CHANNEL_START_TIME_UPDATE", r#"{"id":"5","voice_start_time":null}"#), [VoiceInfoEvent::Channel { id: Id(5), status: None, start: Some(None) }]);
        assert_eq!(ev("VOICE_CHANNEL_START_TIME_UPDATE", r#"{"id":"5","voice_start_time":true}"#), [VoiceInfoEvent::Channel { id: Id(5), status: None, start: Some(None) }]);
    }
}
