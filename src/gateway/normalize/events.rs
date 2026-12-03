//! GUILD_SCHEDULED_EVENT_* dispatches (docs/PROTOCOL_NOTES.md; the guild must be subscribed).

use super::data;
use crate::model::{GatewayEvent, Id, ScheduledEvent};
use serde::Deserialize;

/// Names handled by `dispatch`.
pub(super) const EVENTS: [&str; 5] = [
    "GUILD_SCHEDULED_EVENT_CREATE",
    "GUILD_SCHEDULED_EVENT_UPDATE",
    "GUILD_SCHEDULED_EVENT_DELETE",
    "GUILD_SCHEDULED_EVENT_USER_ADD",
    "GUILD_SCHEDULED_EVENT_USER_REMOVE",
];

#[derive(Deserialize, Default)]
#[serde(default)]
struct Rsvp {
    guild_id: Id,
    guild_scheduled_event_id: Id,
    user_id: Id,
}

/// One of `EVENTS` -> its event; nothing when an id is missing.
pub(super) fn dispatch(t: &str, b: &[u8]) -> serde_json::Result<Option<GatewayEvent>> {
    use GatewayEvent as E;
    Ok(match t {
        "GUILD_SCHEDULED_EVENT_CREATE" | "GUILD_SCHEDULED_EVENT_UPDATE" => {
            Some(data::<ScheduledEvent>(b)?).filter(|e| !e.id.is_zero() && !e.guild_id.is_zero()).map(|e| E::ScheduledEventUpsert(Box::new(e)))
        }
        "GUILD_SCHEDULED_EVENT_DELETE" => {
            Some(data::<ScheduledEvent>(b)?).filter(|e| !e.id.is_zero() && !e.guild_id.is_zero()).map(|e| E::ScheduledEventDelete { guild_id: e.guild_id, id: e.id })
        }
        _ => {
            let r: Rsvp = data(b)?;
            let ids = [r.guild_id, r.guild_scheduled_event_id, r.user_id];
            (!ids.iter().any(|i| i.is_zero())).then_some(E::ScheduledEventRsvp {
                guild_id: r.guild_id,
                event_id: r.guild_scheduled_event_id,
                user_id: r.user_id,
                add: t.ends_with("USER_ADD"),
            })
        }
    })
}

/// The `guild_scheduled_events` of a guild payload, each stamped with the guild.
pub(super) fn of_guild(list: Vec<ScheduledEvent>, guild_id: Id) -> Vec<ScheduledEvent> {
    list.into_iter().filter(|e| !e.id.is_zero()).map(|e| ScheduledEvent { guild_id, ..e }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: &str, d: &str) -> Option<GatewayEvent> {
        dispatch(t, format!(r#"{{"op":0,"t":"{t}","s":1,"d":{d}}}"#).as_bytes()).unwrap()
    }

    #[test]
    fn create_update_and_delete_carry_the_event() {
        let d = r#"{"id":"5","guild_id":"1","name":"Game night","status":1,"scheduled_start_time":"2026-12-05T19:30:00+00:00"}"#;
        assert!(matches!(ev("GUILD_SCHEDULED_EVENT_CREATE", d), Some(GatewayEvent::ScheduledEventUpsert(e)) if e.name == "Game night"));
        assert!(matches!(ev("GUILD_SCHEDULED_EVENT_UPDATE", d), Some(GatewayEvent::ScheduledEventUpsert(e)) if e.status == 1));
        assert!(matches!(ev("GUILD_SCHEDULED_EVENT_DELETE", d), Some(GatewayEvent::ScheduledEventDelete { guild_id: Id(1), id: Id(5) })));
        assert!(ev("GUILD_SCHEDULED_EVENT_CREATE", r#"{"name":"no ids"}"#).is_none());
    }

    #[test]
    fn interest_follows_the_user_add_and_remove() {
        let d = r#"{"guild_scheduled_event_id":"5","guild_id":"1","user_id":"7"}"#;
        assert!(matches!(ev("GUILD_SCHEDULED_EVENT_USER_ADD", d), Some(GatewayEvent::ScheduledEventRsvp { event_id: Id(5), user_id: Id(7), add: true, .. })));
        assert!(matches!(ev("GUILD_SCHEDULED_EVENT_USER_REMOVE", d), Some(GatewayEvent::ScheduledEventRsvp { add: false, .. })));
        assert!(ev("GUILD_SCHEDULED_EVENT_USER_ADD", r#"{"guild_id":"1"}"#).is_none());
    }

    #[test]
    fn a_stickers_update_carries_the_servers_whole_list() {
        let d = r#"{"guild_id":"1","stickers":[{"id":"5","name":"Wave","tags":"hi","format_type":1,"available":true},{"id":"6","name":"Cat"}]}"#;
        let frame = format!(r#"{{"op":0,"t":"GUILD_STICKERS_UPDATE","s":1,"d":{d}}}"#);
        let out = super::super::dispatch("GUILD_STICKERS_UPDATE", frame.as_bytes(), Id(0)).unwrap();
        assert!(matches!(&out[..], [GatewayEvent::GuildStickersUpdate { guild_id: Id(1), stickers }] if stickers.len() == 2 && stickers[0].name == "Wave" && stickers[0].id == Id(5)), "{out:?}");
        let none = super::super::dispatch("GUILD_STICKERS_UPDATE", br#"{"op":0,"t":"GUILD_STICKERS_UPDATE","s":1,"d":{"guild_id":"1","stickers":[]}}"#, Id(0)).unwrap();
        assert!(matches!(&none[..], [GatewayEvent::GuildStickersUpdate { stickers, .. }] if stickers.is_empty()), "the last sticker deleted sends an empty list");
    }

    #[test]
    fn a_guild_payloads_events_take_its_id() {
        let list: Vec<ScheduledEvent> = serde_json::from_str(r#"[{"id":"5"},{"name":"no id"}]"#).unwrap();
        let out = of_guild(list, Id(9));
        assert_eq!((out.len(), out[0].guild_id), (1, Id(9)));
    }
}
