//! `Command::AppInfo`: what a bot's profile asks about its app (`GET /applications/public`, one id).
//! The backend fills a slot the UI polls every pass; nothing is sent to anyone.

use super::{rest, EventSink, Session};
use crate::api::apps::PublicApp;
use crate::model::Id;
use std::sync::{Arc, Mutex, PoisonError};

/// The app behind a bot: `None` while the request runs, then the app (`Ok(None)`: Discord does not
/// list it) or the failure.
pub type AppInfoSlot = Arc<Mutex<Option<Result<Option<PublicApp>, String>>>>;

pub(super) fn handle(app: Id, slot: AppInfoSlot, session: &mut Option<Session>, sink: &EventSink) {
    let wake = sink.clone();
    rest(session, sink, move |api| async move { api.public_apps(&[app]).await }, move |r| {
        let found = r.map(|apps| apps.into_iter().find(|a| a.id == app));
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
        wake.wake();
        None
    });
}
