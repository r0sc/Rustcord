//! Unsent composer drafts kept across a restart, one file per account (`drafts-<user id>.json`
//! next to the snapshot; `drafts.json` is the file from before several accounts), only for
//! channels something was typed in (a sent or cleared draft is dropped from the file). It holds
//! message text only, never the token, and nothing here is logged. Written at most once a
//! second after a change and when the app exits; an account's file goes with its logout or when
//! it is removed from this device. A switch saves the old account's drafts under its id and loads
//! the other's (`switch`): no account's drafts are written over by another's.

use crate::model::Id;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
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

/// Whose drafts `ViewState::drafts` holds (None: not known yet, the file from before several accounts).
static OWNER: Mutex<Option<u64>> = Mutex::new(None);

fn owner() -> Option<u64> {
    *OWNER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn set_owner(user: Option<u64>) {
    *OWNER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = user;
}

fn file_name(user: Option<u64>) -> String {
    user.map_or_else(|| FILE.to_owned(), |id| format!("drafts-{id}.json"))
}

fn path_of(user: Option<u64>) -> std::path::PathBuf {
    crate::config::paths().cache_dir.join(file_name(user))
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

fn load_of(user: Option<u64>) -> HashMap<Id, String> {
    std::fs::read(path_of(user)).map(|b| decode(&b)).unwrap_or_default()
}

/// The file from before several accounts is the first account's: it becomes that account's own.
fn migrate(user: u64) {
    let own = path_of(Some(user));
    if !own.exists() {
        let _ = std::fs::rename(path_of(None), own);
    }
}

/// The drafts of the account the stored token is of (`user`; None: no token or one that names nobody):
/// empty when there is no file or it is unreadable. Called once, at the start.
pub fn load(user: Option<u64>) -> HashMap<Id, String> {
    if let Some(user) = user {
        migrate(user);
    }
    set_owner(user);
    load_of(user)
}

/// What a READY of `user` does to the drafts on screen: the account's own file is read in and nothing
/// is ever written over it. The drafts of an account that was kept signed out (or not loaded yet)
/// come back; typing that is on screen wins for the same channel.
fn merge(mut on_screen: HashMap<Id, String>, stored: HashMap<Id, String>) -> HashMap<Id, String> {
    for (channel, text) in stored {
        on_screen.entry(channel).or_insert(text);
    }
    on_screen
}

/// A READY of `user`: these are the drafts of the session now open. With no owner yet (a first login, or a
/// restart after a login that was not remembered) the typing so far is `user`'s and joins its file; with
/// another owner the drafts on screen go to that account's file and `user`'s come back instead.
pub fn adopt(user: u64, on_screen: HashMap<Id, String>) -> HashMap<Id, String> {
    match owner() {
        Some(o) if o == user => on_screen,
        Some(o) => {
            if let Err(e) = write_to(Some(o), &on_screen) {
                eprintln!("rustcord: could not save drafts: {e}");
            }
            set_owner(Some(user));
            load_of(Some(user))
        }
        None => {
            migrate(user);
            set_owner(Some(user));
            merge(on_screen, load_of(Some(user)))
        }
    }
}

/// Writes (or, when none are left, removes) one account's file.
fn write_to(user: Option<u64>, drafts: &HashMap<Id, String>) -> Result<(), String> {
    let now = clean(drafts);
    if now.is_empty() {
        return std::fs::remove_file(path_of(user)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string());
    }
    crate::config::write_private(&path_of(user), &encode(&now))
}

/// A switch of account: the drafts on screen are saved under the account they belong to, and the
/// other account's are loaded. Blocking (one small file each way), on the user's click.
pub fn switch(old: &HashMap<Id, String>, to: Option<u64>) -> HashMap<Id, String> {
    if let Err(e) = write_to(owner(), old) {
        eprintln!("rustcord: could not save drafts: {e}");
    }
    set_owner(to);
    load_of(to)
}

/// Keeps the file in step with `ViewState::drafts`.
pub struct Saver {
    /// What the file holds, and whose file that is.
    saved: HashMap<Id, String>,
    owner: Option<u64>,
    last_write: Instant,
}

impl Saver {
    pub fn new(loaded: &HashMap<Id, String>) -> Self {
        Self { saved: clean(loaded), owner: owner(), last_write: Instant::now() - EVERY }
    }

    /// Call each pass on the main screen. Writes after a change (a later pass is asked for when
    /// the write has to wait, so a pause after the last keystroke still saves).
    pub fn tick(&mut self, ctx: &egui::Context, drafts: &HashMap<Id, String>) {
        self.follow_owner();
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
        self.follow_owner();
        if self.is_current(drafts) {
            return;
        }
        let now = clean(drafts);
        if let Err(e) = write_to(self.owner, &now) {
            eprintln!("rustcord: could not save drafts: {e}");
        }
        // A failed write waits for the next change: no write and wake every second on a full or read-only disk.
        self.saved = now;
        self.last_write = Instant::now();
    }

    /// After a switch (or the first READY of a login) the file is another one: what it holds is `saved`.
    fn follow_owner(&mut self) {
        let now = owner();
        if now != self.owner {
            self.owner = now;
            self.saved = load_of(now);
        }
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

/// Removing an account from this device: its file goes.
pub fn delete_of(user: u64) {
    let _ = std::fs::remove_file(path_of(Some(user)));
}

/// Logout, or removing an account from this device: its file goes (and the one from before several
/// accounts, which is no one's any more once someone logs out).
pub fn delete(user: Option<u64>) {
    let _ = std::fs::remove_file(path_of(user));
    let _ = std::fs::remove_file(path_of(None));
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
    fn a_ready_keeps_the_accounts_own_drafts_and_the_typing_on_screen() {
        let merged = merge(map(&[(1, "typed now")]), map(&[(1, "old"), (2, "kept")]));
        assert_eq!(merged, map(&[(1, "typed now"), (2, "kept")]), "on-screen text wins, the file's other channels come back");
        assert_eq!(merge(HashMap::new(), map(&[(2, "kept")])), map(&[(2, "kept")]), "a signed-out account's drafts are shown, not erased");
        let s = Saver::new(&map(&[(2, "kept")]));
        assert!(!s.is_current(&merged) && s.is_current(&map(&[(2, "kept")])));
    }

    #[test]
    fn every_account_has_its_own_file() {
        assert_eq!(file_name(Some(42)), "drafts-42.json");
        assert_eq!(file_name(None), FILE);
        assert_ne!(file_name(Some(1)), file_name(Some(2)));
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
