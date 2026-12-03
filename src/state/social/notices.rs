//! Inbox "For you": the items of Discord's notification center (`model::Notice`). Loaded when the
//! tab opens and on Refresh (never on a timer); new ones arrive over the gateway. "Read" is kept
//! here only: nothing is sent to Discord for it (the write is unconfirmed).

use crate::model::Notice;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Items kept.
const MAX_NOTICES: usize = 200;
/// Opening the tab again within this long shows what is there; Refresh always asks.
const REOPEN_AFTER: Duration = Duration::from_secs(30);
/// An Accept answers within this long, or its button comes back (the click was one request; nothing resends it).
const ACCEPT_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub struct NoticeView {
    /// Newest first.
    pub items: Vec<Notice>,
    pub loading: bool,
    pub error: Option<String>,
    /// When the last request went out.
    asked: Option<Instant>,
    /// The tab is showing (it asks when it starts to, not on every frame).
    shown: bool,
    /// Ids marked read on this device (Discord's own flag is `Notice::read`).
    read_here: HashSet<String>,
    /// When each item that came over the gateway arrived: an answer to the list request that was out
    /// before keeps only the ones that came after it went out.
    arrived: HashMap<String, Instant>,
    /// Accepts clicked and not answered yet (the button shows a pending state meanwhile).
    accepting: Vec<(crate::model::Id, Instant)>,
}

impl NoticeView {
    /// The tab is drawn: whether to ask now. Only when it starts to show (after another tab or a closed
    /// popout), not while one is on its way, not again within 30 s.
    pub fn open(&mut self, now: Instant) -> bool {
        if std::mem::replace(&mut self.shown, true) {
            return false;
        }
        let due = self.asked.is_none_or(|t| now.duration_since(t) >= REOPEN_AFTER);
        self.start(!self.loading && due, now)
    }

    /// The tab is not showing.
    pub fn closed(&mut self) {
        self.shown = false;
    }

    /// Refresh: the user asked; one request at a time.
    pub fn refresh(&mut self, now: Instant) -> bool {
        self.start(!self.loading, now)
    }

    fn start(&mut self, go: bool, now: Instant) -> bool {
        if go {
            (self.loading, self.error, self.asked) = (true, None, Some(now));
        }
        go
    }

    /// The answer of the list request; a failure keeps what was shown. Discord's answer replaces the list (an
    /// item it no longer has is gone); only a gateway arrival newer than the request stays.
    pub fn loaded(&mut self, result: Result<Vec<Notice>, String>) {
        self.loading = false;
        match result {
            Ok(mut items) => {
                let since = self.asked;
                let arrived = std::mem::take(&mut self.arrived);
                let newer: Vec<Notice> = self.items.iter().filter(|n| since.is_some_and(|s| arrived.get(&n.id).is_some_and(|t| *t >= s)) && !items.iter().any(|i| i.id == n.id)).cloned().collect();
                items.extend(newer);
                items.sort_by_key(|n| std::cmp::Reverse(n.at_ms));
                items.truncate(MAX_NOTICES);
                self.items = items;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// A NOTIFICATION_CENTER_ITEM_CREATE.
    pub fn add(&mut self, notice: Notice) {
        self.add_at(notice, Instant::now());
    }

    fn add_at(&mut self, notice: Notice, now: Instant) {
        if self.arrived.len() < MAX_NOTICES * 4 {
            self.arrived.insert(notice.id.clone(), now);
        }
        if let Some(known) = self.items.iter_mut().find(|n| n.id == notice.id) {
            *known = notice;
            return;
        }
        let at = self.items.iter().position(|n| n.at_ms < notice.at_ms).unwrap_or(self.items.len());
        self.items.insert(at, notice);
        self.items.truncate(MAX_NOTICES);
    }

    /// An Accept of `user` was clicked.
    pub fn accept_started(&mut self, user: crate::model::Id, now: Instant) {
        self.accepting.retain(|(u, t)| *u != user && now.duration_since(*t) < ACCEPT_WAIT);
        self.accepting.push((user, now));
    }

    /// The Accept of `user` was answered (a failure too): no wait is left.
    pub fn accept_done(&mut self, user: crate::model::Id) {
        self.accepting.retain(|(u, _)| *u != user);
    }

    /// The time left to wait for the answer to the Accept of `user` (None: none is out).
    pub fn accepting(&self, user: crate::model::Id, now: Instant) -> Option<Duration> {
        self.accepting.iter().find(|(u, _)| *u == user).and_then(|(_, t)| ACCEPT_WAIT.checked_sub(now.duration_since(*t))).filter(|d| !d.is_zero())
    }

    pub fn is_read(&self, n: &Notice) -> bool {
        n.read || self.read_here.contains(&n.id)
    }

    pub fn mark_read(&mut self, id: &str) {
        if self.read_here.len() < MAX_NOTICES * 4 {
            self.read_here.insert(id.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: &str, at: i64) -> Notice {
        Notice { id: id.into(), at_ms: Some(at), ..Notice::default() }
    }

    fn ids(v: &NoticeView) -> Vec<&str> {
        v.items.iter().map(|n| n.id.as_str()).collect()
    }

    #[test]
    fn opening_asks_once_then_after_thirty_seconds_never_while_loading() {
        let mut v = NoticeView::default();
        let t0 = Instant::now();
        assert!(v.open(t0) && v.loading);
        assert!(!v.open(t0 + Duration::from_secs(60)), "not again on every frame it shows");
        v.closed();
        assert!(!v.open(t0 + Duration::from_secs(60)), "one at a time");
        v.loaded(Ok(vec![]));
        v.closed();
        assert!(!v.open(t0 + Duration::from_secs(10)));
        v.closed();
        assert!(v.open(t0 + Duration::from_secs(31)));
        v.loaded(Ok(vec![]));
        assert!(v.refresh(t0 + Duration::from_secs(32)), "Refresh always asks");
        assert!(!v.refresh(t0 + Duration::from_secs(33)), "but not twice at once");
    }

    #[test]
    fn a_list_replaces_the_items_keeps_a_newer_gateway_one_and_a_failure_keeps_the_list() {
        let mut v = NoticeView::default();
        let t0 = Instant::now();
        v.add_at(n("early", 60), t0);
        assert!(v.open(t0 + Duration::from_secs(1)));
        v.add_at(n("late", 50), t0 + Duration::from_secs(2));
        v.loaded(Ok(vec![n("a", 10), n("b", 30)]));
        assert_eq!(ids(&v), ["late", "b", "a"], "the one from before the request is Discord's to confirm");
        v.loaded(Err("no".into()));
        assert_eq!((ids(&v).len(), v.error.as_deref(), v.loading), (3, Some("no"), false));
    }

    #[test]
    fn refresh_drops_an_item_discord_no_longer_lists() {
        let mut v = NoticeView::default();
        let t0 = Instant::now();
        assert!(v.open(t0));
        v.loaded(Ok(vec![n("x", 20), n("y", 10)]));
        assert!(v.refresh(t0 + Duration::from_secs(5)));
        v.loaded(Ok(vec![n("y", 10)]));
        assert_eq!(ids(&v), ["y"]);
        assert!(v.refresh(t0 + Duration::from_secs(6)));
        v.loaded(Ok(vec![]));
        assert!(v.items.is_empty());
    }

    #[test]
    fn an_accept_waits_for_its_answer_then_the_button_returns() {
        let mut v = NoticeView::default();
        let (t0, user) = (Instant::now(), crate::model::Id(7));
        assert!(v.accepting(user, t0).is_none());
        v.accept_started(user, t0);
        assert!(v.accepting(user, t0 + Duration::from_secs(9)).is_some());
        assert!(v.accepting(crate::model::Id(8), t0).is_none());
        assert!(v.accepting(user, t0 + Duration::from_secs(11)).is_none(), "no answer: the button comes back");
        v.accept_started(user, t0);
        v.accept_done(user);
        assert!(v.accepting(user, t0).is_none(), "an answer, a failure too, ends the wait at once");
    }

    #[test]
    fn a_new_item_goes_in_by_time_and_the_same_id_updates_in_place() {
        let mut v = NoticeView::default();
        v.add(n("a", 10));
        v.add(n("c", 30));
        v.add(n("b", 20));
        assert_eq!(ids(&v), ["c", "b", "a"]);
        v.add(Notice { text: "new words".into(), ..n("b", 20) });
        assert_eq!((ids(&v).len(), v.items[1].text.as_str()), (3, "new words"));
    }

    #[test]
    fn read_is_discords_flag_or_a_click_here() {
        let mut v = NoticeView::default();
        let (a, b) = (n("a", 1), Notice { read: true, ..n("b", 2) });
        assert!(!v.is_read(&a) && v.is_read(&b));
        v.mark_read("a");
        assert!(v.is_read(&a));
    }
}
