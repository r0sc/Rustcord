//! Scheduled events per server: the list the Events entry fetched (or a GUILD_CREATE carried),
//! kept current by GUILD_SCHEDULED_EVENT_* and by my own Interested clicks. Not cached.

use super::AppState;
use crate::model::{GatewayEvent, Id, ScheduledEvent, event_status, sort_events};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct EventsState {
    lists: HashMap<Id, Vec<ScheduledEvent>>,
    /// Servers whose whole list was fetched this session (a GUILD_CREATE's may be partial).
    fetched: HashSet<Id>,
    /// Events I am interested in.
    mine: HashSet<Id>,
}

impl EventsState {
    /// The open events of a server, running ones first, then by start.
    pub fn list(&self, guild_id: Id) -> &[ScheduledEvent] {
        self.lists.get(&guild_id).map_or(&[], Vec::as_slice)
    }

    pub fn is_fetched(&self, guild_id: Id) -> bool {
        self.fetched.contains(&guild_id)
    }

    pub fn interested(&self, event_id: Id) -> bool {
        self.mine.contains(&event_id)
    }

    /// The answer of `GET /guilds/{g}/scheduled-events`: the whole list.
    pub fn set_fetched(&mut self, guild_id: Id, mut list: Vec<ScheduledEvent>) {
        list.retain(ScheduledEvent::is_open);
        sort_events(&mut list);
        for old in self.lists.get(&guild_id).into_iter().flatten() {
            if !list.iter().any(|e| e.id == old.id) {
                self.mine.remove(&old.id);
            }
        }
        self.mine.extend(list.iter().filter(|e| e.user_rsvp.is_some()).map(|e| e.id));
        self.lists.insert(guild_id, list);
        self.fetched.insert(guild_id);
    }

    /// Events a READY or GUILD_CREATE carried: kept until the full list is fetched.
    pub fn seen(&mut self, guild_id: Id, list: Vec<ScheduledEvent>) {
        if !self.fetched.contains(&guild_id) {
            let mut list = list;
            list.retain(ScheduledEvent::is_open);
            sort_events(&mut list);
            self.mine.extend(list.iter().filter(|e| e.user_rsvp.is_some()).map(|e| e.id));
            self.lists.insert(guild_id, list);
        }
    }

    /// CREATE / UPDATE: a finished or cancelled event leaves the list.
    pub fn upsert(&mut self, mut ev: ScheduledEvent) {
        let (guild_id, id) = (ev.guild_id, ev.id);
        if !ev.is_open() {
            return self.remove(guild_id, id);
        }
        if ev.user_rsvp.is_some() {
            self.mine.insert(id);
        }
        let list = self.lists.entry(guild_id).or_default();
        match list.iter_mut().find(|e| e.id == id) {
            Some(old) => {
                // An update without the count (it is only sent when asked for) keeps what is known.
                if ev.user_count == 0 {
                    ev.user_count = old.user_count;
                }
                *old = ev;
            }
            None => list.push(ev),
        }
        sort_events(list);
    }

    pub fn remove(&mut self, guild_id: Id, id: Id) {
        if let Some(l) = self.lists.get_mut(&guild_id) {
            l.retain(|e| e.id != id);
        }
        self.mine.remove(&id);
    }

    /// Someone became (un)interested. My own answer changes `mine` and the count once, whether it
    /// arrives as the gateway event or as the answer of my click.
    pub fn rsvp(&mut self, guild_id: Id, event_id: Id, me: bool, add: bool) {
        if me && add != self.mine.contains(&event_id) {
            if add { self.mine.insert(event_id) } else { self.mine.remove(&event_id) };
        } else if me {
            return;
        }
        if let Some(e) = self.lists.get_mut(&guild_id).and_then(|l| l.iter_mut().find(|e| e.id == event_id)) {
            e.user_count = if add { e.user_count.saturating_add(1) } else { e.user_count.saturating_sub(1) };
        }
    }

    /// I left the server.
    pub fn forget_guild(&mut self, guild_id: Id) {
        for e in self.lists.remove(&guild_id).into_iter().flatten() {
            self.mine.remove(&e.id);
        }
        self.fetched.remove(&guild_id);
    }
}

impl AppState {
    /// A fresh READY: what the last session knew is gone; the events it carried come in.
    pub(super) fn events_ready(&mut self, events: Vec<ScheduledEvent>) {
        self.events = EventsState::default();
        let mut by_guild: HashMap<Id, Vec<ScheduledEvent>> = HashMap::new();
        for e in events {
            by_guild.entry(e.guild_id).or_default().push(e);
        }
        for (g, list) in by_guild {
            self.events.seen(g, list);
        }
    }

    /// The scheduled-event gateway events.
    /// Returns a notice when an event I am interested in has just started.
    pub(super) fn on_events_gateway(&mut self, ev: GatewayEvent) -> Option<super::Notification> {
        match ev {
            GatewayEvent::ScheduledEventUpsert(e) => {
                let was_scheduled = self.events.list(e.guild_id).iter().any(|o| o.id == e.id && o.status == event_status::SCHEDULED);
                let starts = was_scheduled && e.is_active() && self.events.interested(e.id);
                let notice = starts.then(|| {
                    let server = self.guild(e.guild_id).map_or_else(|| "Server".to_owned(), |g| g.name.clone());
                    super::Notification { channel_id: Id(0), message_id: None, title: server, body: format!("{} is starting", e.name), author_id: None, mentioned: false }
                });
                self.events.upsert(*e);
                return notice;
            }
            GatewayEvent::ScheduledEventDelete { guild_id, id } => self.events.remove(guild_id, id),
            GatewayEvent::ScheduledEventRsvp { guild_id, event_id, user_id, add } => {
                let me = self.is_me(user_id);
                self.events.rsvp(guild_id, event_id, me, add);
            }
            GatewayEvent::ScheduledEventsSeen { guild_id, events } => self.events.seen(guild_id, events),
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::User;

    const G: Id = Id(1);

    fn ev(id: u64, status: u8, start: &str) -> ScheduledEvent {
        ScheduledEvent { id: Id(id), guild_id: G, name: format!("e{id}"), status, scheduled_start_time: start.into(), user_count: 2, ..Default::default() }
    }

    fn state() -> AppState {
        AppState { me: Some(User { id: Id(7), ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn a_fetched_list_replaces_the_seen_one_and_keeps_open_events_in_order() {
        let mut s = state();
        s.on_events_gateway(GatewayEvent::ScheduledEventsSeen { guild_id: G, events: vec![ev(1, 1, "2026-12-09T10:00:00Z")] });
        assert!(!s.events.is_fetched(G) && s.events.list(G).len() == 1);
        s.events.set_fetched(G, vec![ev(2, 1, "2026-12-08T10:00:00Z"), ev(3, 3, "2026-12-01T10:00:00Z"), ev(4, 1, "2026-12-07T10:00:00Z")]);
        assert_eq!(s.events.list(G).iter().map(|e| e.id.0).collect::<Vec<_>>(), [4, 2], "finished event dropped, sorted by start");
        // Once fetched, a GUILD_CREATE's list no longer overwrites it.
        s.events.seen(G, vec![ev(9, 1, "2026-12-10T10:00:00Z")]);
        assert_eq!(s.events.list(G).len(), 2);
    }

    #[test]
    fn create_update_and_delete_follow_the_gateway() {
        let mut s = state();
        s.on_events_gateway(GatewayEvent::ScheduledEventUpsert(Box::new(ev(1, 1, "2026-12-09T10:00:00Z"))));
        s.on_events_gateway(GatewayEvent::ScheduledEventUpsert(Box::new(ScheduledEvent { user_count: 0, name: "renamed".into(), ..ev(1, 2, "2026-12-09T10:00:00Z") })));
        let e = &s.events.list(G)[0];
        assert_eq!((e.name.as_str(), e.status, e.user_count), ("renamed", 2, 2), "the count survives an update without one");
        s.on_events_gateway(GatewayEvent::ScheduledEventUpsert(Box::new(ev(1, 3, "2026-12-09T10:00:00Z"))));
        assert!(s.events.list(G).is_empty(), "a finished event leaves the list");
        s.on_events_gateway(GatewayEvent::ScheduledEventUpsert(Box::new(ev(2, 1, "2026-12-09T10:00:00Z"))));
        s.on_events_gateway(GatewayEvent::ScheduledEventDelete { guild_id: G, id: Id(2) });
        assert!(s.events.list(G).is_empty());
    }

    #[test]
    fn an_event_i_am_interested_in_that_starts_gives_a_notice() {
        let mut s = state();
        s.events.set_fetched(G, vec![ev(1, 1, "2026-12-09T10:00:00Z"), ev(2, 1, "2026-12-09T10:00:00Z")]);
        s.events.rsvp(G, Id(1), true, true);
        let up = |id, status| GatewayEvent::ScheduledEventUpsert(Box::new(ev(id, status, "2026-12-09T10:00:00Z")));
        assert!(s.on_events_gateway(up(2, 2)).is_none(), "not interested");
        let n = s.on_events_gateway(up(1, 2)).expect("started");
        assert_eq!((n.body.as_str(), n.message_id, n.author_id), ("e1 is starting", None, None));
        assert!(s.on_events_gateway(up(1, 2)).is_none(), "once");
    }

    #[test]
    fn my_interest_counts_once_whichever_way_it_arrives() {
        let mut s = state();
        s.events.set_fetched(G, vec![ev(1, 1, "2026-12-09T10:00:00Z")]);
        s.events.rsvp(G, Id(1), true, true); // the answer of my click
        s.on_events_gateway(GatewayEvent::ScheduledEventRsvp { guild_id: G, event_id: Id(1), user_id: Id(7), add: true }); // its echo
        assert!(s.events.interested(Id(1)));
        assert_eq!(s.events.list(G)[0].user_count, 3);
        s.on_events_gateway(GatewayEvent::ScheduledEventRsvp { guild_id: G, event_id: Id(1), user_id: Id(8), add: true });
        assert_eq!(s.events.list(G)[0].user_count, 4, "someone else counts each time");
        s.events.rsvp(G, Id(1), true, false);
        s.events.rsvp(G, Id(1), true, false);
        assert_eq!((s.events.interested(Id(1)), s.events.list(G)[0].user_count), (false, 3));
    }

    #[test]
    fn an_rsvp_in_the_payload_marks_the_event_mine_and_leaving_the_server_drops_the_list() {
        let mut s = state();
        let mut e = ev(1, 1, "2026-12-09T10:00:00Z");
        e.user_rsvp = Some(Default::default());
        s.events.set_fetched(G, vec![e, ev(2, 1, "2026-12-10T10:00:00Z")]);
        assert!(s.events.interested(Id(1)) && !s.events.interested(Id(2)));
        s.apply_gateway(GatewayEvent::GuildDelete { id: G, unavailable: true }, None);
        assert_eq!(s.events.list(G).len(), 2, "an outage keeps it");
        s.apply_gateway(GatewayEvent::GuildDelete { id: G, unavailable: false }, None);
        assert!(s.events.list(G).is_empty() && !s.events.is_fetched(G) && !s.events.interested(Id(1)));
    }

    #[test]
    fn a_new_ready_starts_over_with_the_events_it_carries() {
        let mut s = state();
        s.events.set_fetched(G, vec![ev(1, 1, "2026-12-09T10:00:00Z")]);
        s.events_ready(vec![ev(5, 1, "2026-12-09T10:00:00Z")]);
        assert_eq!((s.events.list(G).iter().map(|e| e.id.0).collect::<Vec<_>>(), s.events.is_fetched(G)), (vec![5], false));
    }
}
