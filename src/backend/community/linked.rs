//! Linked roles: what the dialog waits on while a role's requirements load.

use super::*;
use crate::api::community::LinkedRole;

/// One linked role as it loads, arrives or fails (a fresh slot per request).
pub type LinkedSlot = Arc<Mutex<Fetch<LinkedRole>>>;
