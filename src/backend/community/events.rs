//! Scheduled events: what the UI waits on and who may do what.

use super::*;
use crate::model::ScheduledEvent;

/// The fetched events of a server, which the backend fills and the UI reads every pass.
pub type EventsSlot = Arc<Mutex<Fetch<Vec<ScheduledEvent>>>>;

const CREATE: &str = "You need the Create Events or Manage Events permission.";
/// May I create events in this server?
pub fn can_create_events(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & (perm::CREATE_EVENTS | perm::MANAGE_EVENTS) != 0 { Ok(()) } else { Err(CREATE) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    const G: Id = Id(10);
    const ME: Id = Id(1);

    fn state(bits: u64) -> AppState {
        let (mut s, me) = (AppState::default(), User { id: ME, ..Default::default() });
        s.me = Some(me);
        s.guilds = vec![Guild {
            id: G,
            owner_id: Id(99),
            roles: vec![Role { id: G, permissions: Perms(perm::VIEW_CHANNEL), ..Default::default() }, Role { id: Id(100), position: 5, permissions: Perms(bits), ..Default::default() }],
            ..Default::default()
        }];
        s.my_members.insert(G, Member { roles: vec![Id(100)], ..Default::default() });
        s
    }

    #[test]
    fn creating_needs_create_or_manage_events() {
        assert_eq!(can_create_events(&state(perm::CREATE_EVENTS), G), Ok(()));
        assert_eq!(can_create_events(&state(perm::MANAGE_EVENTS), G), Ok(()));
        assert_eq!(can_create_events(&state(perm::ADMINISTRATOR), G), Ok(()));
        assert!(can_create_events(&state(perm::MANAGE_MESSAGES), G).is_err());
    }
}
