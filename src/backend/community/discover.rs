//! Discover: what the window waits on while a request runs (a fresh slot per request).

use super::*;
use crate::api::community::{DiscoverCategory, DiscoverPage, DiscoverPreview};

pub type CategoriesSlot = Arc<Mutex<Fetch<Vec<DiscoverCategory>>>>;
pub type ListSlot = Arc<Mutex<Fetch<DiscoverPage>>>;
pub type PreviewSlot = Arc<Mutex<Fetch<DiscoverPreview>>>;
