//! The accounts signed in on this device (up to five): who they are, for the switcher. Never a
//! token (those are in the OS credential store, `auth.rs`). A small file next to the settings.

use crate::model::{Id, User};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

pub const MAX_ACCOUNTS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAccount {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub avatar: Option<String>,
    /// Its token was rejected (or is gone): still listed, with a sign-in prompt instead of a switch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signed_out: bool,
}

impl SavedAccount {
    /// What the switcher draws the picture from.
    pub fn user(&self) -> User {
        User { id: Id(self.id), username: self.name.clone(), avatar: self.avatar.clone(), ..User::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    /// The one whose token is `user-token` (the one Rustcord signs in as at the next start).
    pub active: Option<u64>,
    pub list: Vec<SavedAccount>,
}

impl Accounts {
    /// Adds the account, or updates its name and picture, and makes it the active one. False when
    /// it is new and five are saved already (nothing changes then).
    pub fn note(&mut self, account: SavedAccount) -> bool {
        match self.list.iter().position(|a| a.id == account.id) {
            Some(i) => self.list[i] = account.clone(),
            None if self.full() => return false,
            None => self.list.push(account.clone()),
        }
        self.active = Some(account.id);
        true
    }

    /// Its token is gone (rejected, or deleted): the entry stays, marked signed out; the active one is then none.
    pub fn sign_out(&mut self, id: u64) {
        if let Some(a) = self.list.iter_mut().find(|a| a.id == id) {
            a.signed_out = true;
        }
        if self.active == Some(id) {
            self.active = None;
        }
    }

    /// Takes the account out; the active one is then none.
    pub fn remove(&mut self, id: u64) {
        self.list.retain(|a| a.id != id);
        if self.active == Some(id) {
            self.active = None;
        }
    }

    pub fn full(&self) -> bool {
        self.list.len() >= MAX_ACCOUNTS
    }
}

/// How an account shows: the display name, else the username.
pub fn saved_of(user: &User) -> SavedAccount {
    let name = user.global_name.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(&user.username);
    SavedAccount { id: user.id.0, name: name.to_owned(), avatar: user.avatar.clone(), signed_out: false }
}

fn file() -> std::path::PathBuf {
    crate::config::paths().config_dir.join("accounts.json")
}

/// Unit tests never read or write the real file.
fn read() -> Accounts {
    if cfg!(test) {
        return Accounts::default();
    }
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn store() -> &'static Mutex<Option<Accounts>> {
    static S: Mutex<Option<Accounts>> = Mutex::new(None);
    &S
}

/// The saved accounts (read from the file once, then kept).
pub fn get() -> Accounts {
    store().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_with(read).clone()
}

/// Changes the saved accounts and writes the file (only when the change altered something).
pub fn update<R>(f: impl FnOnce(&mut Accounts) -> R) -> R {
    let mut guard = store().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let accounts = guard.get_or_insert_with(read);
    let before = accounts.clone();
    let r = f(accounts);
    // The file is written only when something changed.
    if *accounts != before && !cfg!(test) {
        match serde_json::to_vec(&*accounts) {
            Ok(bytes) => {
                if let Err(e) = crate::config::write_atomic(&file(), &bytes) {
                    eprintln!("rustcord: could not save the account list: {e}");
                }
            }
            Err(e) => eprintln!("rustcord: could not save the account list: {e}"),
        }
    }
    r
}

/// Removes the file (`--clear-login`).
pub fn delete_file() {
    let _ = std::fs::remove_file(file());
}

impl Accounts {
    /// A login that was not remembered: the saved active mark belongs to someone else's token, so
    /// the logout or rejected token of this session must not forget that account.
    fn not_remembered(&mut self, id: u64) {
        if self.active != Some(id) {
            self.active = None;
        }
    }
}

/// A READY arrived: this account is the signed-in one. A new one is saved only when its own token
/// is in the credential store (a login that was not remembered stays out of the list); the copy
/// is made off the UI thread.
pub fn on_ready(user: &User, drafts: std::collections::HashMap<Id, String>) -> std::collections::HashMap<Id, String> {
    // The drafts on screen are this account's, merged with its own file (`drafts::adopt`).
    let drafts = super::drafts::adopt(user.id.0, drafts);
    remember(user);
    drafts
}

fn remember(user: &User) {
    let account = saved_of(user);
    if crate::config::offline_mode() {
        update(|a| a.note(account));
        return;
    }
    if get().list.contains(&account) {
        // Nothing changed; only the active mark may.
        update(|a| a.active = Some(account.id));
        return;
    }
    // A sixth account stays out of the list, so no entry of its own is made for it either.
    if get().full() && !get().list.iter().any(|a| a.id == account.id) {
        return;
    }
    std::thread::spawn(move || {
        if crate::auth::remember_active(account.id) {
            update(|a| a.note(account));
        } else if !get().list.iter().any(|a| a.id == account.id && !a.signed_out) {
            // Not when a switch filed this token meanwhile: the active mark is then the other account's rightly.
            update(|a| a.not_remembered(account.id));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(id: u64, name: &str) -> SavedAccount {
        SavedAccount { id, name: name.into(), avatar: None, signed_out: false }
    }

    #[test]
    fn an_unremembered_login_clears_the_other_accounts_active_mark() {
        let mut a = Accounts::default();
        a.note(acct(1, "one"));
        a.not_remembered(2);
        assert_eq!((a.active, a.list.len()), (None, 1));
        a.note(acct(2, "two"));
        a.not_remembered(2);
        assert_eq!(a.active, Some(2));
    }

    #[test]
    fn a_rejected_account_stays_listed_as_signed_out_until_it_signs_in_again() {
        let mut a = Accounts::default();
        a.note(acct(1, "one"));
        a.note(acct(2, "two"));
        a.sign_out(2);
        assert_eq!((a.list.len(), a.active), (2, None));
        assert!(a.list[1].signed_out && !a.list[0].signed_out);
        assert!(!a.full() && serde_json::to_string(&a).unwrap().contains(r#""signed_out":true"#));
        a.sign_out(9); // not listed: nothing is added
        assert_eq!(a.list.len(), 2);
        a.note(acct(2, "two"));
        assert!(!a.list[1].signed_out && a.active == Some(2));
    }

    #[test]
    fn noting_adds_updates_and_marks_active() {
        let mut a = Accounts::default();
        assert!(a.note(acct(1, "one")));
        assert!(a.note(acct(2, "two")));
        assert_eq!(a.active, Some(2));
        assert!(a.note(SavedAccount { avatar: Some("h".into()), ..acct(1, "uno") }));
        assert_eq!((a.list.len(), a.active), (2, Some(1)));
        assert_eq!(a.list[0].name, "uno");
        assert_eq!(a.list[0].avatar.as_deref(), Some("h"));
    }

    #[test]
    fn a_sixth_account_is_not_saved() {
        let mut a = Accounts::default();
        for i in 1..=5 {
            assert!(a.note(acct(i, "x")));
        }
        assert!(a.full());
        assert!(!a.note(acct(6, "six")));
        assert_eq!((a.list.len(), a.active), (5, Some(5)));
        // A saved one still updates when five are saved.
        assert!(a.note(acct(2, "renamed")));
    }

    #[test]
    fn removing_the_active_one_leaves_none_active() {
        let mut a = Accounts::default();
        a.note(acct(1, "one"));
        a.note(acct(2, "two"));
        a.remove(1);
        assert_eq!(a.active, Some(2));
        a.remove(2);
        assert_eq!((a.active, a.list.len()), (None, 0));
    }

    #[test]
    fn the_file_holds_no_token_and_reads_back() {
        let mut a = Accounts::default();
        a.note(acct(7, "seven"));
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(json, r#"{"active":7,"list":[{"id":7,"name":"seven","avatar":null}]}"#);
        assert_eq!(serde_json::from_str::<Accounts>(&json).unwrap(), a);
        assert_eq!(serde_json::from_str::<Accounts>("{}").unwrap(), Accounts::default());
    }

    #[test]
    fn the_display_name_wins_over_the_username() {
        let user = User { id: Id(3), username: "login".into(), global_name: Some(" ".into()), ..User::default() };
        assert_eq!(saved_of(&user).name, "login");
        let user = User { global_name: Some("Shown".into()), ..user };
        assert_eq!(saved_of(&user).name, "Shown");
    }
}
