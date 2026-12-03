//! Inbox "For you" items (Discord's notification center): a friend accepted a request, someone reacted,
//! a notice from a server or Discord. Neither the REST list nor the gateway event is documented and no
//! payload could be captured: `Notice::parse` reads what it finds and drops an item that has no id.

use super::{Id, User};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeKind {
    /// A friend request I sent was accepted.
    FriendAccepted,
    /// Someone sent me a friend request (the Accept button uses the usual one-request path).
    FriendRequest,
    /// Someone reacted to my message.
    Reaction,
    /// Anything else Discord or a server tells me.
    #[default]
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct Notice {
    /// Discord's id of the item (any text), what the read marks and de-duplication go by.
    pub id: String,
    pub kind: NoticeKind,
    /// The person it is about (who accepted, who reacted), when the item carries them.
    pub user: Option<User>,
    /// Discord's own words for it, as sent; empty when the item has none.
    pub text: String,
    /// When it happened (unix ms).
    pub at_ms: Option<i64>,
    /// Discord says it was seen (acked) already.
    pub read: bool,
    pub channel_id: Option<Id>,
    pub message_id: Option<Id>,
}

/// A string or number as text (ids come as either).
fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn first<'a>(o: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| o.get(*k).filter(|v| !v.is_null()))
}

fn id_of(o: &Value, keys: &[&str]) -> Option<Id> {
    let n: u64 = text_of(first(o, keys)?)?.parse().ok()?;
    (n != 0).then_some(Id(n))
}

/// ISO 8601 text, or a number of seconds or milliseconds.
fn time_of(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp_millis()),
        Value::Number(n) => n.as_i64().map(|n| if n.abs() < 100_000_000_000 { n * 1000 } else { n }),
        _ => None,
    }
}

fn kind_of(o: &Value) -> NoticeKind {
    let name = first(o, &["type", "item_type", "kind"]).and_then(text_of).unwrap_or_default().to_ascii_lowercase();
    if name.contains("friend") && (name.contains("accept") || name.contains("added")) {
        NoticeKind::FriendAccepted
    } else if name.contains("friend") && (name.contains("request") || name.contains("incoming") || name.contains("pending")) {
        NoticeKind::FriendRequest
    } else if name.contains("reaction") {
        NoticeKind::Reaction
    } else {
        NoticeKind::Other
    }
}

impl Notice {
    /// One item of the list or of the gateway event. None without an id.
    pub fn parse(o: &Value) -> Option<Notice> {
        let id = text_of(first(o, &["id", "item_id", "local_id"])?)?;
        let user: Option<User> = first(o, &["other_user", "user", "sender", "actor"]).and_then(|u| serde_json::from_value(u.clone()).ok()).filter(|u: &User| !u.id.is_zero());
        let text = first(o, &["body", "message", "description", "title", "content"]).and_then(|v| v.as_str()).unwrap_or_default().trim().to_owned();
        let at_ms = first(o, &["created_at", "timestamp", "created", "sent_at"]).and_then(time_of).or_else(|| id.parse::<u64>().ok().filter(|n| *n > 1 << 22).map(|n| ((n >> 22) + 1_420_070_400_000) as i64));
        Some(Notice {
            id,
            kind: kind_of(o),
            user,
            text,
            at_ms,
            read: first(o, &["acked", "read", "seen"]).and_then(Value::as_bool).unwrap_or(false),
            channel_id: id_of(o, &["channel_id", "message_channel_id"]),
            message_id: id_of(o, &["message_id"]),
        })
    }

    /// The list of `GET /users/@me/notification-center/items`: an array, or an object holding one
    /// under `items`, `notification_center_items` or `notifications`. Newest first.
    pub fn parse_list(v: &Value) -> Vec<Notice> {
        let list = match v {
            Value::Array(a) => Some(a),
            o => first(o, &["items", "notification_center_items", "notifications"]).and_then(Value::as_array),
        };
        let mut out: Vec<Notice> = list.into_iter().flatten().filter_map(Notice::parse).collect();
        out.sort_by_key(|n| std::cmp::Reverse(n.at_ms));
        out
    }

    /// The line shown for it: Discord's own text, else one built from the kind and the person.
    pub fn line(&self, name: Option<&str>) -> String {
        if !self.text.is_empty() {
            return self.text.clone();
        }
        let who = name.unwrap_or("Someone");
        match self.kind {
            NoticeKind::FriendAccepted => format!("{who} accepted your friend request"),
            NoticeKind::FriendRequest => format!("{who} sent you a friend request"),
            NoticeKind::Reaction => format!("{who} reacted to your message"),
            NoticeKind::Other => "New notification".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_friend_accept_is_read_with_its_person_and_time() {
        let n = Notice::parse(&json!({"id": "9", "type": "friend_request_accepted", "acked": false, "other_user": {"id": "5", "username": "zed"}, "created_at": "2026-11-01T10:00:00+00:00"})).unwrap();
        assert_eq!((n.kind, n.read, n.id.as_str()), (NoticeKind::FriendAccepted, false, "9"));
        assert_eq!(n.user.as_ref().map(|u| u.id.0), Some(5));
        assert_eq!(n.at_ms, Some(1_793_527_200_000));
        assert_eq!(n.line(Some("zed")), "zed accepted your friend request");
    }

    #[test]
    fn a_reaction_and_a_notice_take_their_own_words_and_ids() {
        let r = Notice::parse(&json!({"id": 4, "type": "message_reaction", "channel_id": "7", "message_id": 8, "body": "zed reacted with a heart"})).unwrap();
        assert_eq!((r.kind, r.channel_id, r.message_id), (NoticeKind::Reaction, Some(Id(7)), Some(Id(8))));
        assert_eq!(r.line(None), "zed reacted with a heart");
        let m = Notice::parse(&json!({"id": 5, "message_channel_id": "7", "message_id": "8"})).unwrap();
        assert_eq!((m.channel_id, m.message_id), (Some(Id(7)), Some(Id(8))), "the name Discord's client uses for the channel");
        let f = Notice::parse(&json!({"id": "3", "type": "incoming_friend_request"})).unwrap();
        assert_eq!((f.kind, f.line(Some("zed")).as_str()), (NoticeKind::FriendRequest, "zed sent you a friend request"));
        let o = Notice::parse(&json!({"id": "x", "type": 3, "acked": true})).unwrap();
        assert_eq!((o.kind, o.read, o.line(None).as_str()), (NoticeKind::Other, true, "New notification"));
    }

    #[test]
    fn an_item_without_an_id_is_dropped_and_a_snowflake_id_dates_it() {
        assert!(Notice::parse(&json!({"type": "reaction"})).is_none());
        assert!(Notice::parse(&json!("text")).is_none());
        let n = Notice::parse(&json!({"id": "1565443437363200001"})).unwrap();
        assert!(n.at_ms.is_some_and(|t| t > 1_700_000_000_000));
    }

    #[test]
    fn the_list_comes_as_an_array_or_under_a_key_newest_first() {
        let items = json!([{"id": "1", "created_at": 1000}, {"id": "2", "created_at": 3_000_000_000_000i64}, {"junk": 1}]);
        let ids = |v: &Value| Notice::parse_list(v).into_iter().map(|n| n.id).collect::<Vec<_>>();
        assert_eq!(ids(&items), ["2", "1"]);
        for key in ["items", "notification_center_items", "notifications"] {
            assert_eq!(ids(&json!({ key: items.clone() })), ["2", "1"]);
        }
        assert!(ids(&json!({"other": []})).is_empty());
        assert!(ids(&json!(null)).is_empty());
    }
}
