//! The Access page's requests: the rules and applicant questions form.

use super::*;
use crate::api::community::VerificationForm;

/// The server's form as it loads, arrives or fails (a fresh slot per request).
pub type VerificationSlot = Arc<Mutex<Fetch<VerificationForm>>>;
