//! Spotify's two jobs on the backend (`now_playing::spotify` has the rules and the calls):
//! the manager that keeps my Spotify activity current while the Spotify connection shows it, and
//! Listen along, which runs only from a click. The Spotify token comes from Discord on demand, is
//! kept in memory for about 50 minutes, and goes to Spotify only. Nothing here reaches the UI as
//! an event: the activity goes to the gateway through `spotify::set_own`, a Listen along answer
//! through `spotify::set_along`.

use super::*;
use crate::model::ConnectedAccount;
use crate::now_playing::spotify as sp;

/// What the UI asks of Spotify.
#[derive(Clone, Debug, PartialEq)]
pub enum SpotifyCommand {
    /// A click on Listen along: `user`'s song, when it began and when it ends (Unix ms).
    ListenAlong { user: Id, track_id: String, start_ms: u64, end_ms: u64 },
}

/// A Discord-issued Spotify token lives an hour; use it for less.
const TOKEN_TTL: Duration = Duration::from_secs(50 * 60);
/// The connections are read again this often while nothing wakes the manager.
const RECHECK: Duration = Duration::from_secs(300);
/// The first read waits for the session to settle.
const FIRST_READ: Duration = Duration::from_secs(20);

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// My Spotify connection of a list: the first account of type `spotify`.
fn spotify_of(list: Vec<ConnectedAccount>) -> Option<ConnectedAccount> {
    list.into_iter().find(|c| c.kind == "spotify")
}

/// The token of connection `id`: the kept one, else a new one from Discord.
async fn token(api: &ApiClient, id: &str, kept: &mut Option<(Secret, Instant)>, fresh: bool) -> Result<Secret, String> {
    if !fresh && let Some((t, at)) = kept.as_ref() && at.elapsed() < TOKEN_TTL {
        return Ok(t.clone());
    }
    let t = api.spotify_token(id).await.map_err(|e| format!("Discord would not hand out your Spotify link ({e})."))?;
    *kept = Some((t.clone(), Instant::now()));
    Ok(t)
}

/// `Command::Spotify`. Only a click gets here.
pub(super) fn handle_spotify(cmd: SpotifyCommand, session: &mut Option<Session>) {
    let SpotifyCommand::ListenAlong { user, track_id, start_ms, end_ms } = cmd;
    let fail = |why: &str| sp::set_along(user.0, &track_id, sp::Along::Failed(why.into()));
    let Some(s) = session else { return fail("Not connected.") };
    if !sp::valid_track_id(&track_id) {
        return fail("That is not a Spotify song.");
    }
    if sp::along_position(start_ms, end_ms, unix_ms()).is_none() {
        return fail("That song has already ended.");
    }
    sp::set_along(user.0, &track_id, sp::Along::Starting);
    let api = s.api.clone();
    s.tasks.spawn(async move {
        let done = listen(&api, &track_id, start_ms, end_ms).await;
        sp::set_along(user.0, &track_id, done.map_or_else(sp::Along::Failed, |()| sp::Along::Started));
    });
}

/// Starts the song on my Spotify where the friend is. One retry with a fresh token on a 401.
async fn listen(api: &ApiClient, track_id: &str, start_ms: u64, end_ms: u64) -> Result<(), String> {
    let list = api.connections().await.map_err(|e| format!("Could not read your connections ({e})."))?;
    let conn = spotify_of(list).ok_or("Connect your Spotify account in Settings, Connections first.")?;
    let mut kept = None;
    for fresh in [false, true] {
        let t = token(api, &conn.id, &mut kept, fresh).await?;
        // Where the friend is now, after the lookups above.
        let at = sp::along_position(start_ms, end_ms, unix_ms()).ok_or("That song has already ended.")?;
        match sp::play(&t, track_id, at).await {
            Ok(()) => return Ok(()),
            Err(sp::Failure::Token) if !fresh => {}
            Err(e) => return Err(e.message()),
        }
    }
    Err(sp::Failure::Token.message())
}

/// Clears my activity when the session ends (the task is dropped with it).
struct ClearOnDrop;

impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        sp::set_own(None);
    }
}

/// Keeps `spotify::own_activity` current: reads the connection, and while it shows Spotify as my
/// status asks Spotify what plays every `POLL`. Idle (no request to Spotify) otherwise.
pub(super) async fn manager(api: Arc<ApiClient>) {
    let _clear = ClearOnDrop;
    tokio::time::sleep(FIRST_READ).await;
    let mut me = None;
    loop {
        let conn = api.connections().await.ok().and_then(spotify_of).filter(|c| c.show_activity == Some(true));
        let Some(conn) = conn else {
            sp::set_own(None);
            tokio::select! { () = tokio::time::sleep(RECHECK) => {}, () = sp::rechecked() => {} }
            continue;
        };
        if me.is_none() {
            me = api.me().await.ok().map(|u| u.id.0);
        }
        follow(&api, &conn.id, me.unwrap_or_default()).await;
    }
}

/// Polls while the connection stays on; returns after `RECHECK` or a wake-up so the connection
/// is read again.
async fn follow(api: &ApiClient, id: &str, me: u64) {
    let mut kept: Option<(Secret, Instant)> = None;
    let mut last: Option<(sp::Playback, u64)> = None;
    let deadline = tokio::time::Instant::now() + RECHECK;
    let mut fresh = false;
    loop {
        let Ok(t) = token(api, id, &mut kept, std::mem::take(&mut fresh)).await else {
            sp::set_own(None);
            return;
        };
        let now = unix_ms();
        match sp::current(&t).await {
            Ok(now_playing) => {
                let new = now_playing.map(|p| (p, now));
                if sp::changed(last.as_ref().map(|(p, at)| (p, *at)), new.as_ref().map(|(p, at)| (p, *at))) {
                    sp::set_own(new.as_ref().map(|(p, at)| sp::activity(p, me, *at)));
                    last = new;
                }
            }
            Err(sp::Failure::Token) => fresh = true,
            Err(sp::Failure::Limited(secs)) => tokio::time::sleep(Duration::from_secs(secs)).await,
            // Spotify down or a network error: keep what is shown, try again at the next poll.
            Err(_) => {}
        }
        tokio::select! {
            () = tokio::time::sleep(sp::POLL) => {}
            () = sp::rechecked() => return,
            () = tokio::time::sleep_until(deadline) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_spotify_connection_is_the_one() {
        let c = |kind: &str, id: &str| ConnectedAccount { kind: kind.into(), id: id.into(), ..Default::default() };
        assert_eq!(spotify_of(vec![c("github", "1"), c("spotify", "2"), c("spotify", "3")]).map(|c| c.id), Some("2".into()));
        assert!(spotify_of(vec![c("steam", "1")]).is_none());
    }

    #[test]
    fn listen_along_without_a_session_says_so_and_a_finished_song_is_refused() {
        let ask = |user: u64, end_ms| handle_spotify(SpotifyCommand::ListenAlong { user: Id(user), track_id: "4uLU6hMCjMI75M1A2tKUQC".into(), start_ms: 0, end_ms }, &mut None);
        ask(9_001, u64::MAX);
        assert_eq!(sp::along(9_001, "4uLU6hMCjMI75M1A2tKUQC"), Some(sp::Along::Failed("Not connected.".into())));
        handle_spotify(SpotifyCommand::ListenAlong { user: Id(9_002), track_id: "../x".into(), start_ms: 0, end_ms: u64::MAX }, &mut None);
        assert_eq!(sp::along(9_002, "../x"), Some(sp::Along::Failed("Not connected.".into())), "no session is checked first");
    }
}
