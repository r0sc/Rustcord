//! Inbox "For you": the items of Discord's notification center (`model::Notice`). Loaded when the
//! tab opens and on Refresh (never on a timer); new ones arrive over the gateway. "Read" is kept
//! here only: nothing is sent to Discord for it (the write is unconfirmed).

use crate::model::Notice;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Items kept.
const MAX_NOTICES: usize = 200;
/// Opening the tab again within this long shows what is there; Refresh always asks.
const REOPEN_AFTER: Duration = Duration::from_secs(30);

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

    /// The answer of the list request; a failure keeps what was shown.
    pub fn loaded(&mut self, result: Result<Vec<Notice>, String>) {
        self.loading = false;
        match result {
            Ok(mut items) => {
                // One that came over the gateway while the request was out stays.
                let newer: Vec<Notice> = self.items.iter().filter(|n| !items.iter().any(|i| i.id == n.id)).cloned().collect();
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
        if let Some(known) = self.items.iter_mut().find(|n| n.id == notice.id) {
            *known = notice;
            return;
        }
        let at = self.items.iter().position(|n| n.at_ms < notice.at_ms).unwrap_or(self.items.len());
        self.items.insert(at, notice);
        self.items.truncate(MAX_NOTICES);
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
    fn a_list_replaces_the_items_keeps_a_gateway_one_and_a_failure_keeps_the_list() {
        let mut v = NoticeView::default();
        v.add(n("late", 50));
        v.loaded(Ok(vec![n("a", 10), n("b", 30)]));
        assert_eq!(ids(&v), ["late", "b", "a"]);
        v.loaded(Err("no".into()));
        assert_eq!((ids(&v).len(), v.error.as_deref(), v.loading), (3, Some("no"), false));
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
