//! Spotify's two jobs on the backend (`now_playing::spotify` has the rules and the calls):
//! the manager that keeps my Spotify activity current while the Spotify connection shows it, and
//! Listen along, which runs only from a click. The Spotify token comes from Discord on demand, is
//! kept in memory for about 50 minutes, and goes to Spotify only. Nothing here reaches the UI as
//! an event: the activity goes to the gateway through `spotify::set_own`, a Listen along answer
//! through `spotify::set_along`. SpotifyControls adds a third: `player`, the poll of what plays
//! while that plugin is on, and its controls, one request per click (`spotify::player`).

use super::*;
use crate::model::ConnectedAccount;
use crate::now_playing::spotify as sp;
use crate::now_playing::spotify::player as pl;

/// What the UI asks of Spotify.
#[derive(Clone, Debug, PartialEq)]
pub enum SpotifyCommand {
    /// A click on Listen along: `user`'s song, when it began and when it ends (Unix ms).
    ListenAlong { user: Id, track_id: String, start_ms: u64, end_ms: u64 },
    /// A SpotifyControls button: one control on my own Spotify.
    Player(pl::Op),
}

/// A Discord-issued Spotify token lives an hour; use it for less.
const TOKEN_TTL: Duration = Duration::from_secs(50 * 60);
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
    let (user, track_id, start_ms, end_ms) = match cmd {
        SpotifyCommand::ListenAlong { user, track_id, start_ms, end_ms } => (user, track_id, start_ms, end_ms),
        SpotifyCommand::Player(op) => return control(op, session),
    };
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

// ----- SpotifyControls

/// The player's token, shared by its poll and its controls: (connection id, token, fetched at).
static PLAYER_TOKEN: std::sync::Mutex<Option<(String, Secret, Instant)>> = std::sync::Mutex::new(None);

/// The token of my Spotify connection as READY or the last read listed it (shown as status or not).
async fn player_token(api: &ApiClient, fresh: bool) -> Option<Secret> {
    // A stale list is read here too: the manager reads it only while I share my activity.
    let list = match sp::known()?.1 {
        Some(list) => list,
        None => {
            let list = api.connections().await.ok()?;
            sp::note_list(list.clone());
            list
        }
    };
    let id = spotify_of(list)?.id;
    let kept = PLAYER_TOKEN.lock().ok().and_then(|k| k.clone());
    if !fresh && let Some((c, t, at)) = kept && c == id && at.elapsed() < TOKEN_TTL {
        return Some(t);
    }
    let t = api.spotify_token(&id).await.ok()?;
    if let Ok(mut k) = PLAYER_TOKEN.lock() {
        *k = Some((id, t.clone(), Instant::now()));
    }
    Some(t)
}

/// A control from a click, then a poll a moment later (Spotify shows the change after a beat).
fn control(op: pl::Op, session: &mut Option<Session>) {
    let Some(s) = session else { return pl::fail("Not connected.".into()) };
    let api = s.api.clone();
    s.tasks.spawn(async move {
        if let Err(e) = send_control(&api, &op).await {
            if e == sp::Failure::Premium {
                pl::set_premium(Some(false));
            }
            pl::fail(pl::message(&e));
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
        pl::wake();
    });
}

/// One retry with a fresh token on a 401.
async fn send_control(api: &ApiClient, op: &pl::Op) -> Result<(), sp::Failure> {
    for fresh in [false, true] {
        let t = player_token(api, fresh).await.ok_or(sp::Failure::Token)?;
        match pl::send(&t, op).await {
            Err(sp::Failure::Token) if !fresh => {}
            r => return r,
        }
    }
    Err(sp::Failure::Token)
}

/// Empties the player when the session ends (the next account starts from nothing).
struct PlayerOff;

impl Drop for PlayerOff {
    fn drop(&mut self) {
        pl::set(None);
        pl::set_premium(None);
        if let Ok(mut k) = PLAYER_TOKEN.lock() {
            *k = None;
        }
    }
}

/// SpotifyControls' poll: asleep while the plugin is off or there is no Spotify connection (a
/// change of either wakes it); else what plays, as often as `pl::poll_after` says and at once after
/// a control. Premium is asked once per session.
pub(super) async fn player(api: Arc<ApiClient>) {
    let _off = PlayerOff;
    let (mut asked, mut fresh) = (false, false);
    loop {
        if !crate::plugins::enabled(crate::plugins::Plugin::SpotifyControls) {
            pl::set(None);
            pl::woken().await;
            continue;
        }
        let was_fresh = std::mem::take(&mut fresh);
        let wait = match player_token(&api, was_fresh).await {
            None => None,
            Some(t) => {
                if !std::mem::replace(&mut asked, true)
                    && let Ok(p) = pl::premium(&t).await
                {
                    pl::set_premium(Some(p));
                }
                match pl::fetch(&t).await {
                    Ok(p) => {
                        let wait = pl::poll_after(p.as_ref(), Instant::now());
                        pl::set(p);
                        Some(wait)
                    }
                    Err(sp::Failure::Token) if !was_fresh => {
                        fresh = true;
                        Some(Duration::ZERO)
                    }
                    // A new token refused too: the link is gone until the connections change.
                    Err(sp::Failure::Token) => None,
                    Err(sp::Failure::Limited(secs)) => Some(Duration::from_secs(secs)),
                    // Spotify down or a network error: keep what is shown, ask again later.
                    Err(_) => Some(pl::POLL_IDLE),
                }
            }
        };
        match wait {
            Some(d) => tokio::select! {
                () = tokio::time::sleep(d) => {}
                () = pl::woken() => {}
            },
            None => {
                pl::set(None);
                pl::woken().await;
            }
        }
    }
}

/// Clears my activity when the session ends (the task is dropped with it).
struct ClearOnDrop;

impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        sp::set_own(None);
        sp::forget();
    }
}

/// Keeps `spotify::own_activity` current: takes my id and my connections from the session (READY),
/// and while the Spotify connection shows it as my status (and I share activity) asks Spotify what
/// plays every `POLL`. It reads the connections itself only after a USER_CONNECTIONS_UPDATE or a
/// Connections toggle (`spotify::recheck`), once each; a failed read waits for the next change, there
/// is no timer. Nothing is requested from Discord before then, and the Spotify token is fetched only
/// while the connection shows activity.
pub(super) async fn manager(api: Arc<ApiClient>) {
    let _clear = ClearOnDrop;
    let mut kept = None;
    loop {
        if !sp::allowed() {
            sp::set_own(None);
            sp::rechecked().await;
            continue;
        }
        // Before the first READY there is nothing to go by.
        let Some((me, list)) = sp::known() else {
            sp::rechecked().await;
            continue;
        };
        let list = match list {
            Some(list) => list,
            None => match api.connections().await {
                Ok(list) => {
                    sp::note_list(list.clone());
                    list
                }
                Err(_) => {
                    sp::set_own(None);
                    sp::rechecked().await;
                    continue;
                }
            },
        };
        let Some(conn) = spotify_of(list).filter(|c| c.show_activity == Some(true)) else {
            sp::set_own(None);
            sp::rechecked().await;
            continue;
        };
        // A refused token waits for the next change of the connections: asking again changes nothing.
        if !follow(&api, &conn.id, me, &mut kept).await {
            sp::set_own(None);
            sp::rechecked().await;
        }
    }
}

/// Polls while the connection stays on and I share activity; returns on a wake-up (the
/// connections are read again, true) or when Discord or Spotify refuses the token (false).
async fn follow(api: &ApiClient, id: &str, me: u64, kept: &mut Option<(Secret, Instant)>) -> bool {
    let mut last: Option<(sp::Playback, u64)> = None;
    let mut fresh = false;
    loop {
        if !sp::allowed() {
            return true;
        }
        let was_fresh = fresh;
        let Ok(t) = token(api, id, kept, std::mem::take(&mut fresh)).await else { return false };
        let now = unix_ms();
        match sp::current(&t).await {
            Ok(now_playing) => {
                let new = now_playing.map(|p| (p, now));
                if sp::changed(last.as_ref().map(|(p, at)| (p, *at)), new.as_ref().map(|(p, at)| (p, *at))) {
                    sp::set_own(new.as_ref().map(|(p, at)| sp::activity(p, me, *at)));
                    last = new;
                }
            }
            // A new token refused too: Spotify has revoked the link.
            Err(sp::Failure::Token) if was_fresh => return false,
            Err(sp::Failure::Token) => fresh = true,
            Err(sp::Failure::Limited(secs)) => tokio::time::sleep(Duration::from_secs(secs)).await,
            // Spotify down or a network error: keep what is shown, try again at the next poll.
            Err(_) => {}
        }
        tokio::select! {
            () = tokio::time::sleep(sp::POLL) => {}
            () = sp::rechecked() => return true,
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
