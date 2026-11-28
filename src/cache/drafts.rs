//! Unsent composer drafts kept across a restart: `drafts.json` next to the snapshot, only for
//! channels something was typed in (a sent or cleared draft is dropped from the file). It holds
//! message text only, never the token, and nothing here is logged. Written at most once a
//! second after a change and when the app exits; deleted with the rest of the cache on logout.

use crate::model::Id;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const FILE: &str = "drafts.json";
/// Drafts kept (the highest channel ids first: newest channels), and the longest one, in characters.
const MAX_DRAFTS: usize = 100;
const MAX_CHARS: usize = 8000;
/// Writes are at least this far apart.
const EVERY: Duration = Duration::from_secs(1);

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct File {
    drafts: HashMap<String, String>,
}

fn path() -> std::path::PathBuf {
    crate::config::paths().cache_dir.join(FILE)
}

/// The kept drafts as they are written: non-blank, cut to `MAX_CHARS`, at most `MAX_DRAFTS`.
fn clean(drafts: &HashMap<Id, String>) -> HashMap<Id, String> {
    let mut ids: Vec<Id> = drafts.iter().filter(|(_, t)| !t.trim().is_empty()).map(|(i, _)| *i).collect();
    ids.sort_unstable_by_key(|i| std::cmp::Reverse(i.0));
    ids.truncate(MAX_DRAFTS);
    ids.into_iter().map(|i| (i, drafts[&i].chars().take(MAX_CHARS).collect())).collect()
}

fn decode(bytes: &[u8]) -> HashMap<Id, String> {
    let file: File = serde_json::from_slice(bytes).unwrap_or_default();
    let raw: HashMap<Id, String> = file.drafts.into_iter().filter_map(|(k, v)| Some((Id(k.parse().ok()?), v))).collect();
    clean(&raw)
}

fn encode(drafts: &HashMap<Id, String>) -> Vec<u8> {
    let file = File { drafts: drafts.iter().map(|(i, t)| (i.0.to_string(), t.clone())).collect() };
    serde_json::to_vec(&file).unwrap_or_default()
}

/// The drafts of the last run (empty when there is no file or it is unreadable).
pub fn load() -> HashMap<Id, String> {
    std::fs::read(path()).map(|b| decode(&b)).unwrap_or_default()
}

/// Keeps the file in step with `ViewState::drafts`.
pub struct Saver {
    /// What the file holds.
    saved: HashMap<Id, String>,
    last_write: Instant,
}

impl Saver {
    pub fn new(loaded: &HashMap<Id, String>) -> Self {
        Self { saved: clean(loaded), last_write: Instant::now() - EVERY }
    }

    /// Call each pass on the main screen. Writes after a change (a later pass is asked for when
    /// the write has to wait, so a pause after the last keystroke still saves).
    pub fn tick(&mut self, ctx: &egui::Context, drafts: &HashMap<Id, String>) {
        if self.is_current(drafts) {
            return;
        }
        let wait = EVERY.saturating_sub(self.last_write.elapsed());
        if wait.is_zero() {
            self.flush(drafts);
        } else {
            ctx.request_repaint_after(wait);
        }
    }

    /// Writes now if something changed (the app exits).
    pub fn flush(&mut self, drafts: &HashMap<Id, String>) {
        if self.is_current(drafts) {
            return;
        }
        let now = clean(drafts);
        let result = if now.is_empty() { std::fs::remove_file(path()).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string()) } else { crate::config::write_private(&path(), &encode(&now)) };
        if let Err(e) = result {
            eprintln!("rustcord: could not save drafts: {e}");
        }
        // A failed write waits for the next change: no write and wake every second on a full or read-only disk.
        self.saved = now;
        self.last_write = Instant::now();
    }

    /// The file already holds these drafts (no allocation in the usual case: it runs every pass).
    fn is_current(&self, drafts: &HashMap<Id, String>) -> bool {
        if drafts.len() > MAX_DRAFTS {
            return clean(drafts) == self.saved;
        }
        let mut kept = 0;
        for (i, t) in drafts.iter().filter(|(_, t)| !t.trim().is_empty()) {
            if t.chars().count() > MAX_CHARS || self.saved.get(i).is_none_or(|s| s != t) {
                return false;
            }
            kept += 1;
        }
        kept == self.saved.len()
    }
}

/// Logout: the file goes with the rest of the cache.
pub fn delete() {
    let _ = std::fs::remove_file(path());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(items: &[(u64, &str)]) -> HashMap<Id, String> {
        items.iter().map(|(i, t)| (Id(*i), (*t).to_owned())).collect()
    }

    #[test]
    fn only_typed_channels_are_kept_and_the_file_round_trips() {
        let drafts = map(&[(1, "hello"), (2, ""), (3, "  \n"), (4, "multi\nline \u{1F980}")]);
        let kept = clean(&drafts);
        assert_eq!(kept, map(&[(1, "hello"), (4, "multi\nline \u{1F980}")]));
        assert_eq!(decode(&encode(&kept)), kept);
        assert!(decode(b"not json").is_empty() && decode(b"{\"drafts\":{\"x\":\"a\",\"5\":\"b\"}}") == map(&[(5, "b")]));
    }

    #[test]
    fn long_and_many_drafts_are_bounded() {
        let long = "a".repeat(MAX_CHARS + 50);
        assert_eq!(clean(&map(&[(1, &long)]))[&Id(1)].chars().count(), MAX_CHARS);
        let many: HashMap<Id, String> = (1..=150).map(|i| (Id(i), "x".to_owned())).collect();
        let kept = clean(&many);
        assert_eq!(kept.len(), MAX_DRAFTS);
        assert!(kept.contains_key(&Id(150)) && !kept.contains_key(&Id(50)));
    }

    #[test]
    fn a_sent_or_cleared_draft_makes_the_saver_write_again() {
        let mut s = Saver::new(&map(&[(1, "hello")]));
        assert!(s.is_current(&map(&[(1, "hello"), (2, "")])), "an empty entry is not a draft");
        assert!(!s.is_current(&map(&[(1, "hello!")])));
        assert!(!s.is_current(&map(&[(1, "")])), "cleared");
        assert!(!s.is_current(&map(&[(1, "hello"), (2, "new")])));
        s.saved = HashMap::new();
        assert!(s.is_current(&map(&[(1, " ")])));
    }
}
