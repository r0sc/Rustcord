//! The audit log page's request: one page of entries into a slot the UI reads every pass.

use super::*;
use crate::api::community::AuditPage;

/// One page of the log as it loads, arrives or fails (a fresh slot per request).
pub type AuditSlot = Arc<Mutex<Fetch<AuditPage>>>;
