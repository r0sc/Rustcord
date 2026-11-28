//! Scheduled events: what the UI waits on and who may do what.

use super::*;
use crate::model::ScheduledEvent;

/// The fetched events of a server, which the backend fills and the UI reads every pass.
pub type EventsSlot = Arc<Mutex<Fetch<Vec<ScheduledEvent>>>>;

const CREATE: &str = "You need the Create Events or Manage Events permission.";
const MANAGE: &str = "You need the Manage Events permission, or Create Events for your own events.";

/// What a click on an event's menu does to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventChange {
    /// Scheduled -> running.
    Start,
    /// Running -> finished.
    End,
    /// Remove it from the list for everyone.
    Cancel,
}
/// May I create events in this server?
pub fn can_create_events(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & (perm::CREATE_EVENTS | perm::MANAGE_EVENTS) != 0 { Ok(()) } else { Err(CREATE) }
}

/// May I edit, start, end or cancel this event? Manage Events covers all of them, Create Events
/// my own.
pub fn can_manage_event(s: &AppState, ev: &ScheduledEvent) -> Result<(), &'static str> {
    let have = s.guild_permissions(ev.guild_id);
    let mine = ev.creator_id.or_else(|| ev.creator.as_ref().map(|u| u.id)).is_some_and(|c| s.is_me(c));
    if have & perm::MANAGE_EVENTS != 0 || (have & perm::CREATE_EVENTS != 0 && mine) { Ok(()) } else { Err(MANAGE) }
}

/// The gate of a save: creating, or editing the event with that id.
pub(super) fn can_save(s: &AppState, guild_id: Id, event_id: Option<Id>) -> Result<(), &'static str> {
    match event_id {
        None => can_create_events(s, guild_id),
        Some(id) => s.events.list(guild_id).iter().find(|e| e.id == id).map_or(Err(MANAGE), |e| can_manage_event(s, e)),
    }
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

    fn event(creator: u64) -> ScheduledEvent {
        ScheduledEvent { id: Id(5), guild_id: G, creator_id: Some(Id(creator)), ..Default::default() }
    }

    #[test]
    fn managing_covers_all_events_with_manage_and_only_mine_with_create() {
        assert_eq!(can_manage_event(&state(perm::MANAGE_EVENTS), &event(2)), Ok(()));
        assert_eq!(can_manage_event(&state(perm::CREATE_EVENTS), &event(1)), Ok(()));
        assert!(can_manage_event(&state(perm::CREATE_EVENTS), &event(2)).is_err());
        assert!(can_manage_event(&state(0), &event(1)).is_err());
        let by_object = ScheduledEvent { creator_id: None, creator: Some(User { id: ME, ..Default::default() }), ..event(0) };
        assert_eq!(can_manage_event(&state(perm::CREATE_EVENTS), &by_object), Ok(()));
    }

    #[test]
    fn a_save_checks_the_event_it_edits() {
        let mut s = state(perm::CREATE_EVENTS);
        assert_eq!(can_save(&s, G, None), Ok(()));
        assert!(can_save(&s, G, Some(Id(5))).is_err(), "an event the list does not hold");
        s.events.set_fetched(G, vec![ScheduledEvent { status: 1, ..event(1) }, ScheduledEvent { id: Id(6), status: 1, ..event(2) }]);
        assert_eq!(can_save(&s, G, Some(Id(5))), Ok(()), "mine");
        assert!(can_save(&s, G, Some(Id(6))).is_err(), "somebody else's");
    }
}
