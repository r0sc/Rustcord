//! NOTIFICATION_CENTER_ITEM_CREATE: a new Inbox For you item. The event name and its shape are
//! unconfirmed (no payload could be captured): the item is read tolerantly by `Notice::parse`, and an
//! event that does not parse is ignored.

use super::data;
use crate::model::{GatewayEvent, Notice};

pub(super) const EVENT: &str = "NOTIFICATION_CENTER_ITEM_CREATE";

pub(super) fn dispatch(b: &[u8]) -> serde_json::Result<Option<GatewayEvent>> {
    let item = data::<serde_json::Value>(b)?;
    // The item may sit under `item` or be the payload itself.
    let item = item.get("item").unwrap_or(&item);
    Ok(Notice::parse(item).map(|n| GatewayEvent::NoticeCreate(Box::new(n))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(d: &str) -> Option<GatewayEvent> {
        dispatch(format!(r#"{{"op":0,"t":"{EVENT}","s":1,"d":{d}}}"#).as_bytes()).unwrap()
    }

    #[test]
    fn an_item_is_read_bare_or_wrapped_and_junk_is_ignored() {
        let bare = ev(r#"{"id":"5","type":"friend_request_accepted"}"#);
        assert!(matches!(bare, Some(GatewayEvent::NoticeCreate(n)) if n.id == "5"));
        let wrapped = ev(r#"{"item":{"id":"6","type":"reaction"}}"#);
        assert!(matches!(wrapped, Some(GatewayEvent::NoticeCreate(n)) if n.id == "6"));
        assert!(ev(r#"{"nothing":true}"#).is_none());
    }
}
