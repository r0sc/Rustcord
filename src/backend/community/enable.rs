//! The Community page: what the UI waits on while it loads, and the gate of each change.

use super::*;
use crate::api::community::{CommunityChange, CommunityInfo};
use crate::model::perm;

/// The server's Community settings as they load, arrive or fail (a fresh slot per request).
pub type CommunitySlot = Arc<Mutex<Fetch<CommunityInfo>>>;

const ADMINISTRATOR: &str = "Only the owner and administrators can turn Community on or off.";

/// May I send this change? Turning Community on or off takes Administrator, the rest Manage Server.
pub(super) fn check(s: &AppState, guild_id: Id, change: &CommunityChange) -> Result<(), &'static str> {
    let have = s.guild_permissions(guild_id);
    match change {
        CommunityChange::Edit(_) if have & perm::MANAGE_GUILD != 0 => Ok(()),
        CommunityChange::Edit(_) => Err("You need the Manage Server permission."),
        _ if have & perm::ADMINISTRATOR != 0 => Ok(()),
        _ => Err(ADMINISTRATOR),
    }
}
