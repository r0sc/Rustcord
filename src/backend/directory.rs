//! `Command::Directory`: one request of the App Directory, sent by a click in it (opening it, a
//! search, a category, an app, Load more). The backend fills a slot the screen polls; nothing is
//! sent to anyone.

use super::{rest, EventSink, Session};
use crate::api::apps::directory::{DirAnswer, DirReq, DirSlot};
use crate::model::Id;
use std::sync::PoisonError;

pub(super) fn handle(req: DirReq, guild: Option<Id>, slot: DirSlot, session: &mut Option<Session>, sink: &EventSink) {
    let wake = sink.clone();
    rest(session, sink, move |api| async move { api.directory(&req, guild).await }, move |r: Result<DirAnswer, String>| {
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
        wake.wake();
        None
    });
}
