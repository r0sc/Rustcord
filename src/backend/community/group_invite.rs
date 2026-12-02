//! Group DM invite links: what the dialog waits on while they load or one is made.

use super::*;
use crate::model::Invite;

/// The group's links as they load, arrive or fail (a fresh slot per request).
pub type GroupInvitesSlot = Arc<Mutex<Fetch<Vec<Invite>>>>;
/// The link a click made.
pub type GroupInviteMade = Arc<Mutex<Fetch<Invite>>>;

/// Room for one more member (a link is dead while the group is full).
const GROUP_MAX: usize = 10;

/// Making a link: a group DM I am in with room left (listing needs the group only).
pub(super) fn check(s: &AppState, channel_id: Id, create: bool) -> Result<(), &'static str> {
    let Some(c) = s.channels.get(&channel_id).filter(|c| c.kind == crate::model::channel_type::GROUP_DM) else { return Err("Invite links are only for group DMs.") };
    if create && c.recipient_ids.len() >= GROUP_MAX - 1 {
        return Err("This group is full, so a link would not work.");
    }
    Ok(())
}

/// Revoking: the owner only.
pub(super) fn check_revoke(s: &AppState, channel_id: Id) -> Result<(), &'static str> {
    let owner = s.channels.get(&channel_id).and_then(|c| c.owner_id);
    if owner.is_some() && owner == s.me.as_ref().map(|u| u.id) { Ok(()) } else { Err("Only the group's owner can revoke a link.") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, User, channel_type};

    fn state(kind: u8, others: usize, owner: u64) -> AppState {
        let mut s = AppState::default();
        s.me = Some(User { id: Id(1), ..Default::default() });
        s.channels.insert(Id(5), Channel { id: Id(5), kind, recipient_ids: (10..10 + others as u64).map(Id).collect(), owner_id: Some(Id(owner)), ..Default::default() });
        s
    }

    #[test]
    fn links_are_for_group_dms_with_room_and_the_owner_revokes() {
        assert_eq!(check(&state(channel_type::GROUP_DM, 3, 2), Id(5), true), Ok(()));
        assert!(check(&state(channel_type::DM, 1, 2), Id(5), true).is_err());
        assert!(check(&state(channel_type::GROUP_DM, 9, 2), Id(5), true).is_err(), "full");
        assert_eq!(check(&state(channel_type::GROUP_DM, 9, 2), Id(5), false), Ok(()), "a full group's links can still be listed");
        assert_eq!(check_revoke(&state(channel_type::GROUP_DM, 3, 1), Id(5)), Ok(()));
        assert!(check_revoke(&state(channel_type::GROUP_DM, 3, 2), Id(5)).is_err());
        assert!(check(&AppState::default(), Id(5), false).is_err());
    }
}
