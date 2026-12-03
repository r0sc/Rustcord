//! The account switcher's side of the backend: moving the one session to another saved account,
//! taking one off this device, and telling a logout of another account from the open session's own.
//! The keyring and the snapshot are read off the UI thread, in the order the user's clicks came.

use super::{ApiClient, BackendEvent, ClientProps, EventSink, Session, VoiceManager};
use crate::auth::Token;
use std::sync::Arc;
use std::time::Duration;

/// What the UI needs to show the other account (`BackendEvent::Switched`).
#[derive(Debug)]
pub struct Switched {
    /// The account's cache, read here so the UI thread never parses it.
    pub snapshot: Option<crate::cache::Snapshot>,
    /// The account that was open had its token filed under its own entry (false: an unremembered login).
    pub filed: bool,
}

/// A logout of `user` that the open session (`token`) is not: a stale one (the session changed since). It only
/// deletes `user`'s own entries and leaves the open session, and the token it holds, alone.
pub(super) fn is_foreign(user: Option<u64>, token: &Token) -> bool {
    user.is_some() && token.user_id().is_some_and(|id| Some(id) != user)
}

/// Signs in as `to` (its saved token goes under `user-token`, `from`'s is filed first), ends the old session
/// (its gateway is closed before `Switched` is sent, so no event of it follows) and starts the other one.
/// Never retried: an error leaves the old session running. True when the new session started.
pub(super) async fn switch(session: &mut Option<Session>, from: Option<u64>, to: u64, props: &Arc<ClientProps>, sink: &EventSink, voice: &VoiceManager) -> bool {
    let step = tokio::task::spawn_blocking(move || {
        let (token, filed) = crate::auth::activate(from, to)?;
        Ok((token, filed, crate::cache::load_snapshot_of(Some(to))))
    })
    .await
    .unwrap_or_else(|_| Err("credential store task failed".to_owned()));
    let (token, filed, snapshot) = match step {
        Ok(step) => step,
        Err(e) => {
            sink.send(BackendEvent::Switched(Err(e)));
            return false;
        }
    };
    if let Some(old) = session.take() {
        let _ = tokio::time::timeout(Duration::from_secs(3), old.shutdown()).await;
    }
    sink.send(BackendEvent::Switched(Ok(Switched { snapshot, filed })));
    let api = Arc::new(ApiClient::new(token.clone(), props.clone()));
    *session = Some(Session::start(api, token, true, props, sink, voice));
    true
}

/// Takes an account off this device (`cache::forget`); the answer carries the name for the toast.
pub(super) async fn forget(user: u64, name: String, sink: &EventSink) {
    let result = tokio::task::spawn_blocking(move || crate::cache::forget(user)).await.unwrap_or_else(|_| Err("credential store task failed".to_owned()));
    sink.send(BackendEvent::Forgot { name, result });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token_of(user: u64) -> Token {
        use base64::Engine as _;
        let id = base64::engine::general_purpose::STANDARD_NO_PAD.encode(user.to_string());
        Token::parse(&format!("{id}.GabcDE.abcdefghijklmnopqrstuvwxyz0123")).unwrap()
    }

    #[test]
    fn a_logout_of_another_account_leaves_the_open_session_alone() {
        let open = token_of(22);
        assert!(is_foreign(Some(11), &open), "a stale logout of 11 must not end 22's session");
        assert!(!is_foreign(Some(22), &open));
        assert!(!is_foreign(None, &open), "no account named: it is the open session's");
        let nameless = Token::parse(&"t".repeat(30)).unwrap();
        assert!(!is_foreign(Some(11), &nameless), "a token that names nobody is the session's own");
    }
}
