//! The applicant's side: what the card waits on while my application's status loads.

use super::*;
use crate::api::community::JoinRequest;

/// My application to a server (None: I have none), filled by the backend and read by the UI
/// every pass.
pub type JoinStatusSlot = Arc<Mutex<Fetch<Option<JoinRequest>>>>;
