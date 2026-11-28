//! The Server guide: what the UI waits on while it loads.

use super::*;
use crate::api::community::Guide;

/// The fetched guide of a server (None: the server has none), filled by the backend and read by
/// the UI every pass.
pub type GuideSlot = Arc<Mutex<Fetch<Option<Guide>>>>;
