//! MEMBER_LIST_UPDATE: the sidebar's member list ops and the presences they carry.

use super::{MemberWire, PresenceWire, lenient_string, null_default};
use crate::model::*;
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct MemberListWire {
    guild_id: Id,
    #[serde(deserialize_with = "lenient_string")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    member_count: u32,
    #[serde(deserialize_with = "null_default")]
    online_count: u32,
    #[serde(deserialize_with = "null_default")]
    ops: Vec<OpWire>,
    #[serde(deserialize_with = "null_default")]
    groups: Vec<GroupWire>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "SCREAMING_SNAKE_CASE")]
enum OpWire {
    Sync {
        range: [u32; 2],
        #[serde(default, deserialize_with = "null_default")]
        items: Vec<ItemWire>,
    },
    Invalidate {
        range: [u32; 2],
    },
    Insert {
        index: u32,
        item: ItemWire,
    },
    Update {
        index: u32,
        item: ItemWire,
    },
    Delete {
        index: u32,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ItemWire {
    Group(GroupWire),
    Member(Box<MemberWire>),
}

#[derive(Deserialize)]
struct GroupWire {
    #[serde(deserialize_with = "lenient_string")]
    id: String,
    #[serde(default)]
    count: Option<u32>,
}

/// The list update, plus the presences of the members it carries.
pub(super) fn member_list(w: MemberListWire) -> (MemberListUpdate, Vec<(Id, UserPresence)>) {
    let mut presences = Vec::new();
    let mut item = |it: ItemWire| list_item(it, &mut presences);
    let ops = w
        .ops
        .into_iter()
        .filter_map(|op| {
            Some(match op {
                OpWire::Sync { range: [s, e], items } => {
                    MemberListOp::Sync { range: (s, e), items: items.into_iter().map(&mut item).collect() }
                }
                OpWire::Invalidate { range: [s, e] } => MemberListOp::Invalidate { range: (s, e) },
                OpWire::Insert { index, item: it } => MemberListOp::Insert { index, item: item(it) },
                OpWire::Update { index, item: it } => MemberListOp::Update { index, item: item(it) },
                OpWire::Delete { index } => MemberListOp::Delete { index },
                OpWire::Unknown => return None,
            })
        })
        .collect();
    let update = MemberListUpdate {
        guild_id: w.guild_id,
        list_id: w.id,
        member_count: w.member_count,
        online_count: w.online_count,
        ops,
        groups: w.groups.into_iter().map(|g| (g.id, g.count.unwrap_or(0))).collect(),
    };
    (update, presences)
}

fn list_item(w: ItemWire, presences: &mut Vec<(Id, UserPresence)>) -> MemberListItem {
    match w {
        ItemWire::Group(g) => MemberListItem::Group { id: g.id, count: g.count.unwrap_or(0) },
        ItemWire::Member(mut m) => {
            let wire = m.presence.take();
            crate::activity::hang::note(m.user_id(), wire.as_ref().and_then(PresenceWire::hang));
            let p = wire.map(PresenceWire::into_presence).unwrap_or_default();
            let status = p.status;
            let id = m.user_id();
            if !id.is_zero() {
                presences.push((id, p));
            }
            MemberListItem::Member { member: m.into_member(), status }
        }
    }
}
