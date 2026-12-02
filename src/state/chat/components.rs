//! Clicks on an app's buttons and menus, and the local dismissal of an app reply only I see.
//!
//! A click is one `POST /interactions` on the user's click (`ChatCommand::ComponentClick`); it
//! is never repeated. The control stays dimmed for `CLICK_WAIT` (Discord's window for an app
//! to answer) and a refusal comes back as a toast. The app's own answer is a message edit or a
//! new message.

mod modal;
pub use modal::{FieldValue, ModalDraft, PickedFile};

use super::AppState;
use crate::model::Id;
use std::time::{Duration, Instant};

/// How long a clicked control waits for the app (Discord gives apps three seconds).
pub const CLICK_WAIT: Duration = Duration::from_secs(3);
/// How long a failure waits for its message to be drawn.
const FAILED_KEPT: Duration = Duration::from_secs(30);
/// Clicks kept at once.
const MAX_CLICKS: usize = 8;

/// One click that went out.
#[derive(Debug, Clone)]
pub struct Click {
    pub nonce: String,
    pub message_id: Id,
    pub custom_id: String,
    pub since: Instant,
}

/// The follow dialog of an announcement channel: where its posts should go.
#[derive(Debug, Clone, Default)]
pub struct FollowDraft {
    /// The announcement channel being followed.
    pub source: Id,
    pub guild: Option<Id>,
    pub target: Option<Id>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ComponentState {
    pub clicks: Vec<Click>,
    /// Messages whose click the gateway reported as failed, until the UI has said so.
    pub failed: Vec<(Id, Instant)>,
    pub follow: Option<FollowDraft>,
    /// The popup form an app opened (`chat/components/modal.rs`).
    pub modal: modal::ModalState,
}

impl AppState {
    /// A click went out: its control waits.
    pub fn start_click(&mut self, click: Click) {
        let clicks = &mut self.chat.components.clicks;
        clicks.retain(|c| c.since.elapsed() < CLICK_WAIT);
        if clicks.len() >= MAX_CLICKS {
            clicks.remove(0);
        }
        clicks.push(click);
    }

    /// Time left of the wait of this control, if it was clicked just now.
    pub fn click_wait_left(&self, message_id: Id, custom_id: &str) -> Option<Duration> {
        self.chat.components.clicks.iter().find(|c| c.message_id == message_id && c.custom_id == custom_id).and_then(|c| CLICK_WAIT.checked_sub(c.since.elapsed()))
    }

    /// The answer of `POST /interactions` for `nonce`: a refusal ends the wait and is returned
    /// for a toast. None when the nonce was no click of a component.
    pub(super) fn click_sent(&mut self, nonce: &str, result: &Result<(), String>) -> Option<String> {
        if let Some(toast) = self.modal_sent(nonce, result) {
            return toast;
        }
        let clicks = &mut self.chat.components.clicks;
        let at = clicks.iter().position(|c| c.nonce == nonce)?;
        let error = result.as_ref().err()?;
        clicks.remove(at);
        Some(format!("The app did not take that: {error}"))
    }

    /// The gateway ended a click: an answer ends the dim early, a failure (the app never
    /// answered) is kept for `take_click_failure`.
    pub fn click_ended(&mut self, nonce: &str, stage: crate::model::InteractionStage) {
        use crate::model::InteractionStage as S;
        self.modal_ended(nonce, stage);
        // A form may answer a click or a command of mine: remember the interaction once Discord took it.
        if stage == S::Created && (self.chat.components.clicks.iter().any(|k| k.nonce == nonce) || self.chat.commands.runs.iter().any(|r| r.nonce == nonce)) {
            self.note_interaction(nonce);
        }
        let c = &mut self.chat.components;
        let Some(at) = c.clicks.iter().position(|k| k.nonce == nonce).filter(|_| stage != S::Created) else { return };
        let click = c.clicks.remove(at);
        if stage == S::Failed {
            c.failed.retain(|(_, t)| t.elapsed() < FAILED_KEPT);
            c.failed.push((click.message_id, Instant::now()));
        }
    }

    /// Whether a click on this message failed, once: the UI says so with a toast.
    pub fn take_click_failure(&mut self, message_id: Id) -> bool {
        let failed = &mut self.chat.components.failed;
        let before = failed.len();
        failed.retain(|(m, t)| *m != message_id && t.elapsed() < FAILED_KEPT);
        failed.len() < before
    }

    /// "Dismiss message" on an app reply only I see: gone from my view, nothing is sent.
    pub fn dismiss_message(&mut self, channel_id: Id, message_id: Id) {
        if let Some(e) = self.messages.get_mut(&channel_id) {
            e.msgs.retain(|m| m.id != message_id || !m.is_ephemeral());
        }
    }

    /// The answer of a follow: the dialog closes with a toast naming the channels, or stays
    /// open with Discord's own words.
    pub(super) fn followed(&mut self, source: Id, target: Id, result: Result<(), String>) -> Option<String> {
        // The dialog is gone when I went to another channel meanwhile: the toast still says how it ended.
        let open = self.chat.components.follow.as_ref().is_some_and(|f| f.source == source && f.target == Some(target));
        let names = format!("#{} in #{}", self.channel_name(source), self.channel_name(target));
        match result {
            Ok(()) => {
                if open {
                    self.chat.components.follow = None;
                }
                Some(format!("Following {names}"))
            }
            Err(e) if open => {
                if let Some(f) = self.chat.components.follow.as_mut() {
                    f.busy = false;
                    f.error = Some(e);
                }
                None
            }
            Err(e) => Some(format!("Could not follow {names}: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(nonce: &str, msg: u64, custom: &str) -> Click {
        Click { nonce: nonce.into(), message_id: Id(msg), custom_id: custom.into(), since: Instant::now() }
    }

    #[test]
    fn a_clicked_control_waits_and_a_refusal_ends_it() {
        let mut s = AppState::default();
        s.start_click(click("a", 5, "ok"));
        assert!(s.click_wait_left(Id(5), "ok").is_some());
        assert!(s.click_wait_left(Id(5), "no").is_none());
        assert!(s.click_wait_left(Id(6), "ok").is_none());
        assert_eq!(s.click_sent("a", &Ok(())), None, "a taken click waits for the app");
        assert!(s.click_wait_left(Id(5), "ok").is_some());
        assert_eq!(s.click_sent("zzz", &Err("x".into())), None, "no click of a component");
        assert!(s.click_sent("a", &Err("Unknown interaction".into())).is_some_and(|t| t.contains("Unknown interaction")));
        assert!(s.click_wait_left(Id(5), "ok").is_none());
    }

    #[test]
    fn the_gateway_ends_a_click_and_a_failure_is_said_once() {
        use crate::model::InteractionStage as S;
        let mut s = AppState::default();
        s.start_click(click("a", 5, "ok"));
        s.click_ended("a", S::Created);
        assert!(s.click_wait_left(Id(5), "ok").is_some(), "created is not the end");
        s.click_ended("a", S::Succeeded);
        assert!(s.click_wait_left(Id(5), "ok").is_none() && !s.take_click_failure(Id(5)));
        s.start_click(click("b", 5, "ok"));
        s.click_ended("zzz", S::Failed);
        assert!(!s.take_click_failure(Id(5)), "no click of a component");
        s.click_ended("b", S::Failed);
        assert!(s.click_wait_left(Id(5), "ok").is_none());
        assert!(!s.take_click_failure(Id(6)) && s.take_click_failure(Id(5)) && !s.take_click_failure(Id(5)));
    }

    #[test]
    fn dismissing_drops_only_an_ephemeral_message() {
        let mut s = AppState::default();
        let m = |id, flags| crate::model::Message { id: Id(id), channel_id: Id(1), flags, ..Default::default() };
        s.messages.entry(Id(1)).or_default().msgs = vec![m(10, 64), m(11, 0)];
        s.dismiss_message(Id(1), Id(11));
        assert_eq!(s.messages[&Id(1)].msgs.len(), 2, "a public message stays");
        s.dismiss_message(Id(1), Id(10));
        assert_eq!(s.messages[&Id(1)].msgs.iter().map(|m| m.id).collect::<Vec<_>>(), vec![Id(11)]);
    }

    #[test]
    fn a_follow_closes_on_success_and_keeps_the_dialog_on_error() {
        let mut s = AppState::default();
        s.chat.components.follow = Some(FollowDraft { source: Id(1), target: Some(Id(2)), busy: true, ..Default::default() });
        assert!(s.followed(Id(9), Id(2), Ok(())).is_some(), "another follow still says how it ended");
        assert!(s.chat.components.follow.is_some(), "and leaves this dialog open");
        assert_eq!(s.followed(Id(1), Id(2), Err("Missing Permissions".into())), None);
        let f = s.chat.components.follow.as_ref().unwrap();
        assert!(!f.busy && f.error.as_deref() == Some("Missing Permissions"));
        assert!(s.followed(Id(1), Id(2), Ok(())).is_some_and(|t| t.starts_with("Following")));
        assert!(s.chat.components.follow.is_none());
        assert!(s.followed(Id(1), Id(2), Err("Nope".into())).is_some_and(|t| t.contains("Nope")), "no dialog: a toast");
    }

    #[test]
    fn clicks_are_bounded() {
        let mut s = AppState::default();
        for i in 0..20 {
            s.start_click(click(&i.to_string(), i, "x"));
        }
        assert_eq!(s.chat.components.clicks.len(), MAX_CLICKS);
    }
}
