//! An app's command permissions in a server: what the UI waits on while they load, and the gate.

use super::*;
use crate::api::apps::permissions::CommandPerms;
use crate::model::perm;

/// Every entry of one app in one server as it loads, arrives or fails (a fresh slot per request).
pub type CommandPermsSlot = Arc<Mutex<Fetch<Vec<CommandPerms>>>>;

const MANAGE_SERVER: &str = "You need the Manage Server permission to see command permissions.";
const MANAGE_ROLES: &str = "You need the Manage Server and Manage Roles permissions to change command permissions.";

/// May I read them: Manage Server.
pub(super) fn check_read(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & perm::MANAGE_GUILD != 0 { Ok(()) } else { Err(MANAGE_SERVER) }
}

/// May I change them: Manage Server and Manage Roles (Administrator holds both).
pub(super) fn check_write(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    let have = s.guild_permissions(guild_id);
    if have & perm::MANAGE_GUILD != 0 && have & perm::MANAGE_ROLES != 0 { Ok(()) } else { Err(MANAGE_ROLES) }
}
