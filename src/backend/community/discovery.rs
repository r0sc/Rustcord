//! The Discovery page: what the UI waits on while the checklist loads, and the gates.

use super::*;
use crate::api::community::DiscoveryInfo;
use crate::model::perm;

/// The checklist and the listing as they load, arrive or fail (a fresh slot per request).
pub type DiscoverySlot = Arc<Mutex<Fetch<DiscoveryInfo>>>;

const MANAGE: &str = "You need the Manage Server permission to see the Discovery settings.";
const ADMINISTRATOR: &str = "Only the owner and administrators can turn Discovery on or off.";

/// May I look at the page (Manage Server)?
pub(super) fn check_read(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & perm::MANAGE_GUILD != 0 { Ok(()) } else { Err(MANAGE) }
}

/// May I turn Discovery on or off (Administrator)? The listing itself needs Manage Server only.
pub(super) fn check_write(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & perm::ADMINISTRATOR != 0 { Ok(()) } else { Err(ADMINISTRATOR) }
}
