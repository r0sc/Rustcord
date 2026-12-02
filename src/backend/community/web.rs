//! The Web presence page's requests.

use super::*;
use crate::api::community::WebInfo;

/// The server's web presence as it loads, arrives or fails (a fresh slot per request).
pub type WebSlot = Arc<Mutex<Fetch<WebInfo>>>;
