//! Disk cache: a JSON snapshot of guilds/channels/DMs/read states for instant startup,
//! plus downloaded images (see `images`).
//!
//! The snapshot never contains the token or anything secret.
//!
//! OWNERSHIP: `Snapshot` fields + pub fn signatures are a shared contract; bodies belong to
//! the cache implementer.

pub mod accounts;
pub mod drafts;
pub mod images;

use crate::model::*;
use serde::{Deserialize, Serialize};

pub const SNAPSHOT_VERSION: u32 = 1;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub version: u32,
    pub me: Option<User>,
    /// Users referenced by DMs (and authors of cached messages).
    pub users: Vec<User>,
    /// Guilds in sidebar order, *with* their channels.
    pub guilds: Vec<Guild>,
    pub private_channels: Vec<Channel>,
    pub my_members: Vec<(Id, Member)>,
    pub read_states: Vec<ReadState>,
    pub guild_settings: Vec<GuildSettings>,
    pub selected_guild: Option<Id>,
    pub selected_channel: Option<Id>,
    pub last_channel_per_guild: Vec<(Id, Id)>,
    /// Last messages of a few recently viewed channels.
    pub recent_messages: Vec<(Id, Vec<Message>)>,
}

/// One snapshot per account: `snapshot-<user id>.json`. The file before several accounts, `snapshot.json`,
/// is read for the account it belongs to, until that account writes its own.
fn snapshot_path(user: u64) -> std::path::PathBuf {
    crate::config::paths().cache_dir.join(format!("snapshot-{user}.json"))
}

fn read_snapshot(path: &std::path::Path) -> Option<Snapshot> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice::<Snapshot>(&bytes) {
        Ok(snap) if snap.version == SNAPSHOT_VERSION => Some(snap),
        Ok(_) => None,
        Err(e) => {
            eprintln!("rustcord: ignoring corrupt cache {}: {e}", path.display());
            None
        }
    }
}

/// Load the signed-in account's snapshot (None if missing, unreadable, or a different version).
pub fn load_snapshot() -> Option<Snapshot> {
    load_snapshot_of(accounts::get().active)
}

/// The snapshot of one account (None: the one from before several accounts).
pub fn load_snapshot_of(user: Option<u64>) -> Option<Snapshot> {
    let legacy = || read_snapshot(&crate::config::paths().snapshot_file()).filter(|s| user.is_none_or(|u| s.me.as_ref().is_none_or(|m| m.id.0 == u)));
    match user {
        Some(u) => read_snapshot(&snapshot_path(u)).or_else(legacy),
        None => legacy(),
    }
}

/// Serialize + atomically write, to the file of the account it is of. Call from a background thread; it does blocking I/O.
pub fn save_snapshot(snap: &Snapshot) -> Result<(), String> {
    // The version stamp is what load_snapshot checks, so never write a file without it.
    let fixed;
    let snap = if snap.version == SNAPSHOT_VERSION {
        snap
    } else {
        fixed = Snapshot { version: SNAPSHOT_VERSION, ..snap.clone() };
        &fixed
    };
    let bytes = serde_json::to_vec(snap).map_err(|e| e.to_string())?;
    let legacy = crate::config::paths().snapshot_file();
    match snap.me.as_ref().filter(|m| m.id.0 != 0) {
        Some(me) => {
            crate::config::write_atomic(&snapshot_path(me.id.0), &bytes)?;
            // Its own file now: the old one is no one's any more.
            let _ = std::fs::remove_file(legacy);
            Ok(())
        }
        None => crate::config::write_atomic(&legacy, &bytes),
    }
}

/// Takes an account off this device: its snapshot, its saved token and its place in the list. The token goes
/// first: when the credential store refuses, the Err is returned and the account stays listed, with all it had,
/// so the user can try again (the call device key stays for a later sign-in of the same account).
pub fn forget(user: u64) -> Result<(), String> {
    crate::auth::clear_account_token(user)?;
    let _ = std::fs::remove_file(snapshot_path(user));
    drafts::delete_of(user);
    accounts::update(|a| a.remove(user));
    Ok(())
}

/// A rejected token of `user`: its snapshot and token entries go, but it stays in the list, marked signed
/// out (a click on it opens the login screen for it). Its drafts stay for the next sign-in.
pub fn signed_out(user: u64) {
    let _ = std::fs::remove_file(snapshot_path(user));
    let _ = crate::auth::clear_account_token(user);
    accounts::update(|a| a.sign_out(user));
}

/// Logout (`listed` false: the account leaves this device's list) or a rejected token (`listed` true: it
/// stays, signed out) of `me`, the signed-in account (read from the state before it was reset, never from
/// the saved active mark: that can be another account's). Its snapshot and saved token go; the image cache
/// goes too, and the drafts of a logout. The other accounts stay.
pub fn clear_all(me: Option<u64>, listed: bool) {
    let paths = crate::config::paths();
    // A rejected token of an account that is not in the list (an unremembered login) leaves nothing named behind.
    match me {
        Some(user) if listed && accounts::get().list.iter().any(|a| a.id == user) => signed_out(user),
        // A failed delete is reported by the backend's logout; the entry stays for another try.
        Some(user) => drop(forget(user)),
        None => {}
    }
    let _ = std::fs::remove_file(paths.snapshot_file());
    let _ = std::fs::remove_dir_all(paths.images_dir());
    let _ = std::fs::remove_file(paths.cache_dir.join(crate::quests::NOTIFIED_FILE));
    if !listed {
        drafts::delete(me);
    }
}
