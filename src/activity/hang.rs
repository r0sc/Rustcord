//! Hang status (extra-023): the short "what I'm up to" that goes with being in a voice channel
//! (Chilling, Gaming, Focusing, Brb, Eating, Doing chores, Down to chat, Watching stuff, or your own
//! words). It travels in the presence as an activity of type 6.
//!
//! LIVE-ONLY: the field shape is UNVERIFIED (no captured payload). What is sent is
//! `{"type": 6, "name": "Hang Status", "state": <text>, "emoji": {"name": <unicode>}}` (emoji
//! for the presets only); what is read from others is any type 6 activity, its text taken from
//! `state`, else `details`, else `name` (`gateway/normalize.rs`). If the real shape differs only
//! this file's `activity_json` and `text_of` change.
//!
//! Rules: it goes out only on the user's own pick (an op 3 with the whole activity list, queued by
//! the pick), and it is dropped with the user's own Leave / Disconnect (`clear`, called where the
//! gateway notes the leave) and when the call ends any other way (kicked, connection lost: nothing is
//! sent for that, the next presence update simply no longer carries it).

use crate::model::{Id, UserStatus};
use std::collections::HashMap;
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};

/// The activity type of a hang status.
pub const KIND: u8 = 6;
/// The activity's `name`.
pub const NAME: &str = "Hang Status";
/// The longest custom text (the official limit is not known: a short line is what a voice row can show).
pub const MAX_CHARS: usize = 30;

/// The ready-made statuses, in the order of the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Chilling,
    Gaming,
    Focusing,
    Brb,
    Eating,
    DoingChores,
    DownToChat,
    WatchingStuff,
}

impl Preset {
    pub const ALL: [Preset; 8] = [Preset::Chilling, Preset::Gaming, Preset::Focusing, Preset::Brb, Preset::Eating, Preset::DoingChores, Preset::DownToChat, Preset::WatchingStuff];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Chilling => "Chilling",
            Preset::Gaming => "Gaming",
            Preset::Focusing => "Focusing",
            Preset::Brb => "Brb",
            Preset::Eating => "Eating",
            Preset::DoingChores => "Doing chores",
            Preset::DownToChat => "Down to chat",
            Preset::WatchingStuff => "Watching stuff",
        }
    }

    /// The unicode emoji that goes with the preset on the wire.
    pub fn emoji(self) -> &'static str {
        match self {
            Preset::Chilling => "🛋️",
            Preset::Gaming => "🎮",
            Preset::Focusing => "🎯",
            Preset::Brb => "⏳",
            Preset::Eating => "🍽️",
            Preset::DoingChores => "🧹",
            Preset::DownToChat => "💬",
            Preset::WatchingStuff => "📺",
        }
    }

    /// The preset whose label is `text` (any case): what others' statuses are matched against.
    pub fn of(text: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.label().eq_ignore_ascii_case(text.trim()))
    }
}

/// My hang status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hang {
    pub preset: Option<Preset>,
    pub text: String,
}

impl Hang {
    pub fn preset(p: Preset) -> Hang {
        Hang { preset: Some(p), text: p.label().to_owned() }
    }

    /// My own words, trimmed and cut to `MAX_CHARS`; None when blank. Words that are a preset's
    /// label count as that preset.
    pub fn custom(text: &str) -> Option<Hang> {
        let text: String = text.trim().chars().take(MAX_CHARS).collect();
        (!text.is_empty()).then(|| Hang { preset: Preset::of(&text), text })
    }

    /// The activity op 3 carries.
    pub fn activity_json(&self) -> Value {
        let mut a = json!({"type": KIND, "name": NAME, "state": self.text});
        if let Some(p) = self.preset {
            a["emoji"] = json!({"name": p.emoji()});
        }
        a
    }
}

/// My own status and what the connection needs to know about it.
#[derive(Default)]
struct Mine {
    hang: Option<Hang>,
    /// A status was dropped without telling Discord (the call ended some other way than my Leave):
    /// my next Leave still sends the op 3 that no longer carries it.
    dropped: bool,
    in_call: bool,
}

impl Mine {
    fn clear(&mut self) -> bool {
        let had = self.hang.take().is_some() || self.dropped;
        self.dropped = false;
        had
    }

    fn in_call(&mut self, now: bool) {
        if std::mem::replace(&mut self.in_call, now) && !now {
            self.dropped |= self.hang.take().is_some();
        }
    }

    fn on_leave(&mut self, want_presence: &mut Option<UserStatus>, my_status: UserStatus) {
        if self.clear() {
            want_presence.get_or_insert(my_status);
        }
    }
}

static MINE: Mutex<Mine> = Mutex::new(Mine { hang: None, dropped: false, in_call: false });

fn mine() -> std::sync::MutexGuard<'static, Mine> {
    MINE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What op 3 carries now.
pub fn current() -> Option<Hang> {
    mine().hang.clone()
}

/// The user picked (or typed) a status.
pub fn set(h: Hang) {
    mine().hang = Some(h);
}

/// The user's own Leave or Disconnect: drop the status. True when Discord may still show one (the
/// caller then queues the presence update that withdraws it).
pub fn clear() -> bool {
    mine().clear()
}

/// Every pass of the UI: whether I am connected to a voice channel. Ending without my Leave (kicked,
/// the connection lost) drops the status here; nothing is sent for that.
pub fn in_call(now: bool) {
    mine().in_call(now);
}

/// The user left voice (op 4 without a channel): the status goes with it, and an op 3 withdrawing it
/// is queued in `want_presence` (the connection's own pacing sends it).
pub fn on_leave(want_presence: &mut Option<UserStatus>, my_status: UserStatus) {
    mine().on_leave(want_presence, my_status);
}

/// The text of a type 6 activity. UNVERIFIED shape, read both ways: the official client most likely
/// sends a preset's id ("doing-chores") or "custom" in `state` with the words in `details`; this
/// client sends the words themselves in `state`. So an id becomes its label, "custom" takes
/// `details`, anything else is the text: `state`, else `details`, else a `name` other than the generic one.
pub fn text_of(state: Option<&str>, details: Option<&str>, name: &str) -> Option<String> {
    let state = state.map(str::trim).filter(|t| !t.is_empty());
    let (state, details) = match state {
        Some(s) if s.eq_ignore_ascii_case("custom") => (None, details),
        Some(s) => (Preset::of(&s.replace('-', " ")).map(Preset::label).or(Some(s)), details),
        None => (None, details),
    };
    let name = Some(name).filter(|n| *n != NAME);
    [state, details, name].into_iter().flatten().map(str::trim).find(|t| !t.is_empty()).map(|t| t.chars().take(MAX_SEEN_CHARS).collect())
}

/// Others' statuses are cut here whatever they send (a row only shows a few words).
const MAX_SEEN_CHARS: usize = 64;
/// At most this many people are remembered (a status per person who has one).
const MAX_SEEN: usize = 5000;

/// Others' hang statuses by user, written when a presence is read (`gateway/normalize.rs`) and read by
/// the voice rows and the call. A side table, not a field of `UserPresence`: the other places that
/// show a presence's activity ("Playing …") would show it as a game.
// shortcut: process-wide, emptied at READY; a field of UserPresence (model/user.rs) would make it per-account state.
fn with_seen<R>(f: impl FnOnce(&mut Option<HashMap<Id, String>>) -> R) -> R {
    // Tests get one table per thread: another test's READY (which empties it) must not race theirs.
    #[cfg(test)]
    {
        thread_local!(static SEEN: std::cell::RefCell<Option<HashMap<Id, String>>> = const { std::cell::RefCell::new(None) });
        SEEN.with(|s| f(&mut s.borrow_mut()))
    }
    #[cfg(not(test))]
    {
        static SEEN: Mutex<Option<HashMap<Id, String>>> = Mutex::new(None);
        f(&mut SEEN.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// A presence of `user` was read: its hang status text, or None for none.
pub fn note(user: Id, text: Option<String>) {
    if user.is_zero() {
        return;
    }
    with_seen(|seen| {
        let map = seen.get_or_insert_with(HashMap::new);
        match text {
            Some(t) if map.len() < MAX_SEEN || map.contains_key(&user) => {
                map.insert(user, t);
            }
            Some(_) => {}
            None => {
                map.remove(&user);
            }
        }
    });
}

/// A new session: nobody's status is known.
pub fn forget_all() {
    with_seen(|seen| *seen = None);
}

/// Someone's hang status text, if they have one.
pub fn of_user(user: Id) -> Option<String> {
    with_seen(|seen| seen.as_ref()?.get(&user).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_goes_out_with_its_emoji_and_custom_words_without() {
        let p = Hang::preset(Preset::Gaming).activity_json();
        assert_eq!(p, json!({"type": 6, "name": "Hang Status", "state": "Gaming", "emoji": {"name": "🎮"}}));
        let c = Hang::custom("  touching grass ").unwrap().activity_json();
        assert_eq!(c, json!({"type": 6, "name": "Hang Status", "state": "touching grass"}));
        assert_eq!(Hang::custom("doing CHORES").unwrap().preset, Some(Preset::DoingChores), "a preset's words are that preset");
    }

    #[test]
    fn custom_text_is_trimmed_cut_and_never_blank() {
        assert_eq!(Hang::custom(" \n "), None);
        assert_eq!(Hang::custom(&"é".repeat(80)).unwrap().text.chars().count(), MAX_CHARS);
        assert_eq!(Preset::ALL.map(Preset::label).len(), 8);
        assert!(Preset::ALL.iter().all(|p| Preset::of(p.label()) == Some(*p)));
    }

    #[test]
    fn it_is_withdrawn_by_the_users_leave_and_dropped_quietly_otherwise() {
        let mut m = Mine::default();
        assert!(!m.clear());
        m.hang = Some(Hang::preset(Preset::Brb));
        assert!(m.clear(), "a Leave withdraws it");
        assert!(m.hang.is_none() && !m.clear(), "nothing to withdraw twice");

        // A Leave queues the withdrawing op 3 once, with my status, and keeps one already queued.
        m.hang = Some(Hang::preset(Preset::Eating));
        let mut want = None;
        m.on_leave(&mut want, UserStatus::Dnd);
        assert_eq!(want, Some(UserStatus::Dnd));
        m.on_leave(&mut want, UserStatus::Online);
        assert_eq!(want, Some(UserStatus::Dnd), "nothing left to withdraw");
        m.hang = Some(Hang::preset(Preset::Eating));
        let mut queued = Some(UserStatus::Idle);
        m.on_leave(&mut queued, UserStatus::Dnd);
        assert_eq!(queued, Some(UserStatus::Idle), "the queued op 3 keeps its status");

        // A call that ends without my Leave drops the status and sends nothing; my next Leave still withdraws.
        m.in_call(true);
        m.hang = Some(Hang::preset(Preset::Gaming));
        m.in_call(true);
        assert!(m.hang.is_some(), "still in the call");
        m.in_call(false);
        assert!(m.hang.is_none(), "kicked or disconnected: gone");
        let mut none = None;
        m.on_leave(&mut none, UserStatus::Online);
        assert_eq!(none, Some(UserStatus::Online), "the Leave after it withdraws what Discord may still show");
    }

    #[test]
    fn others_text_comes_from_state_then_details_then_name() {
        assert_eq!(text_of(Some("Focusing"), Some("x"), NAME).as_deref(), Some("Focusing"));
        assert_eq!(text_of(Some(" "), Some("Eating"), NAME).as_deref(), Some("Eating"));
        assert_eq!(text_of(None, None, "Napping").as_deref(), Some("Napping"));
        assert_eq!(text_of(None, None, NAME), None, "the generic name says nothing");
        assert_eq!(text_of(Some(&"é".repeat(300)), None, NAME).unwrap().chars().count(), MAX_SEEN_CHARS);
        // The other shape: a preset id, or "custom" with the words in details.
        assert_eq!(text_of(Some("doing-chores"), None, NAME).as_deref(), Some("Doing chores"));
        assert_eq!(text_of(Some("watching-stuff"), Some("x"), NAME).as_deref(), Some("Watching stuff"));
        assert_eq!(text_of(Some("custom"), Some(" touching grass "), NAME).as_deref(), Some("touching grass"));
        assert_eq!(text_of(Some("custom"), None, NAME), None, "no words, nothing to show");
    }

    #[test]
    fn others_statuses_are_kept_per_user_until_their_next_presence() {
        // Ids no other test uses: the table is process-wide.
        let (a, b) = (Id(9_100_001), Id(9_100_002));
        note(a, Some("Gaming".into()));
        note(b, Some("Brb".into()));
        assert_eq!((of_user(a).as_deref(), of_user(b).as_deref()), (Some("Gaming"), Some("Brb")));
        note(a, None);
        assert_eq!((of_user(a), of_user(b).as_deref()), (None, Some("Brb")), "a presence without one withdraws it");
        note(b, Some("Eating".into()));
        assert_eq!(of_user(b).as_deref(), Some("Eating"));
    }
}
