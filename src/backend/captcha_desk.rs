//! The captchas that a friend request, a new DM, a send or adding a phone number runs into (`api::with_captcha`): the request
//! waits here while the user solves the widget (`captcha::Inline`), then goes out once more with the
//! answer. One click makes one request; nothing is solved or sent for the user.

use super::EventSink;
use crate::api::CaptchaAsk;
use crate::api::auth::{CaptchaAnswer, CaptchaChallenge};
use crate::captcha::{ActionOffer, CaptchaReply};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::oneshot;

type Waiting = (CaptchaChallenge, oneshot::Sender<Option<Option<CaptchaAnswer>>>);

/// The requests waiting for a captcha, by id.
#[derive(Default)]
pub(super) struct CaptchaDesk {
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Waiting>>,
}

impl CaptchaDesk {
    /// What the requests of a task ask when Discord wants a captcha: the widget goes up and the
    /// answer comes back through `reply`. Where the app cannot show one it answers `None` at once.
    pub(super) fn asker(self: &Arc<Self>, sink: &EventSink) -> CaptchaAsk {
        let (desk, sink) = (self.clone(), sink.clone());
        Arc::new(move |challenge| {
            let (desk, sink) = (desk.clone(), sink.clone());
            Box::pin(async move {
                if !crate::captcha::supported() {
                    return None;
                }
                let (tx, rx) = oneshot::channel();
                let id = desk.next.fetch_add(1, Ordering::Relaxed);
                {
                    // The widget has one slot: a newer offer replaces the older one, so the older asker gives up.
                    let mut waiting = desk.waiting.lock().unwrap_or_else(PoisonError::into_inner);
                    for (_, (_, old)) in waiting.drain() {
                        let _ = old.send(Some(None));
                    }
                    waiting.insert(id, (challenge.clone(), tx));
                }
                crate::captcha::offer_action(ActionOffer { id, challenge });
                sink.wake();
                // A widget nobody answers for ten minutes counts as given up.
                match tokio::time::timeout(std::time::Duration::from_secs(600), rx).await {
                    Ok(answer) => answer.ok().flatten(),
                    Err(_) => {
                        desk.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
                        Some(None)
                    }
                }
            })
        })
    }

    /// How the widget of request `id` ended; a late or repeated answer finds nothing.
    pub(super) fn reply(&self, id: u64, reply: CaptchaReply) {
        let Some((challenge, tx)) = self.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&id) else { return };
        let _ = tx.send(match reply {
            CaptchaReply::Solved(key) => Some(Some(challenge.answer(key))),
            CaptchaReply::Cancelled => Some(None),
            CaptchaReply::Unavailable => None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Secret;

    fn challenge() -> CaptchaChallenge {
        CaptchaChallenge { sitekey: "k".into(), rqdata: None, rqtoken: Some("rq".into()), session_id: Some("sid".into()) }
    }

    #[tokio::test]
    async fn a_reply_answers_the_waiting_request_once() {
        let desk = Arc::new(CaptchaDesk::default());
        let (tx, rx) = oneshot::channel();
        desk.waiting.lock().unwrap().insert(3, (challenge(), tx));
        desk.reply(3, CaptchaReply::Solved(Secret::new("tok".into())));
        let answer = rx.await.unwrap().flatten().expect("an answer");
        assert_eq!((answer.key.expose(), answer.rqtoken.as_deref(), answer.session_id.as_deref()), ("tok", Some("rq"), Some("sid")));
        desk.reply(3, CaptchaReply::Cancelled); // late: nothing
        assert!(desk.waiting.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancel_gives_up_and_a_missing_widget_is_unavailable() {
        for (reply, want) in [(CaptchaReply::Cancelled, Some(false)), (CaptchaReply::Unavailable, None)] {
            let desk = Arc::new(CaptchaDesk::default());
            let (tx, rx) = oneshot::channel();
            desk.waiting.lock().unwrap().insert(0, (challenge(), tx));
            desk.reply(0, reply);
            assert_eq!(rx.await.unwrap().map(|a| a.is_some()), want);
        }
    }
}
