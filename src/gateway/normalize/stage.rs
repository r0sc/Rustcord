//! STAGE_INSTANCE_* dispatches and the `stage_instances` a guild payload carries.

use super::data;
use crate::model::{GatewayEvent, Id, StageInstance};

/// Names handled by `dispatch`.
pub(super) const EVENTS: [&str; 3] = ["STAGE_INSTANCE_CREATE", "STAGE_INSTANCE_UPDATE", "STAGE_INSTANCE_DELETE"];

/// One of `EVENTS` -> its event; nothing when the channel is missing.
pub(super) fn dispatch(t: &str, b: &[u8]) -> serde_json::Result<Option<GatewayEvent>> {
    let stage = data::<StageInstance>(b)?;
    Ok(Some(stage).filter(|s| !s.channel_id.is_zero()).map(|s| match t {
        "STAGE_INSTANCE_DELETE" => GatewayEvent::StageInstanceDelete { channel_id: s.channel_id },
        _ => GatewayEvent::StageInstanceUpsert(s),
    }))
}

/// A guild payload's live stages, each stamped with the guild's id.
pub(super) fn of_guild(mut list: Vec<StageInstance>, guild_id: Id) -> Vec<StageInstance> {
    list.retain(|s| !s.channel_id.is_zero());
    for s in &mut list {
        s.guild_id = guild_id;
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_events_read_the_channel_and_topic() {
        let b = br#"{"d":{"id":"1","guild_id":"10","channel_id":"5","topic":"Q&A","privacy_level":2}}"#;
        let Some(GatewayEvent::StageInstanceUpsert(s)) = dispatch("STAGE_INSTANCE_CREATE", b).unwrap() else { panic!() };
        assert_eq!((s.channel_id, s.topic.as_str(), s.guild_id), (Id(5), "Q&A", Id(10)));
        assert!(matches!(dispatch("STAGE_INSTANCE_DELETE", b).unwrap(), Some(GatewayEvent::StageInstanceDelete { channel_id }) if channel_id == Id(5)));
        assert!(dispatch("STAGE_INSTANCE_UPDATE", br#"{"d":{"topic":"x"}}"#).unwrap().is_none());
        let list = of_guild(vec![StageInstance { channel_id: Id(5), ..Default::default() }, StageInstance::default()], Id(10));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].guild_id, Id(10));
    }
}
