//! The Welcome screen: what the UI waits on while it loads.

use super::*;
use crate::api::community::WelcomeScreen;

/// A server's welcome screen as it loads, arrives or fails (a fresh slot per request).
pub type WelcomeSlot = Arc<Mutex<Fetch<WelcomeScreen>>>;
