//! Login token handling. The token lives only in memory and in the OS credential store
//! (Windows Credential Manager / macOS Keychain / Secret Service). It is never written to
//! files, never logged (`Debug` is redacted, no `Display`), and only sent to discord.com.

use std::fmt;

const SERVICE: &str = "Rustcord";
const ACCOUNT: &str = "user-token";

/// Password / 2FA code / voice token: redacted in `Debug`, no `Display`, memory wiped on drop.
#[derive(Clone)]
pub struct Secret(zeroize::Zeroizing<String>);

impl Secret {
    pub fn new(s: String) -> Self {
        Self(zeroize::Zeroizing::new(s))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// For comparing an activity that carries one (a game's join secret); not constant-time.
impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        self.expose() == other.expose()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

impl Token {
    /// Cleans up a pasted token (whitespace, surrounding quotes). Returns None if it
    /// cannot be a token.
    pub fn parse(input: &str) -> Option<Token> {
        let t = input.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        let ok = t.len() >= 20
            && t.len() <= 512
            && !t.to_ascii_lowercase().starts_with("bot ")
            && t.chars().all(|c| c.is_ascii_graphic());
        ok.then(|| Token(t.to_owned()))
    }

    /// The raw secret. Only for the Authorization header / gateway identify.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| format!("credential store unavailable: {e}"))
}

/// Blocking (fast on Windows). Returns None if no token is stored or the store is unavailable.
pub fn load_token() -> Option<Token> {
    let pw = entry().ok()?.get_password().ok()?;
    Token::parse(&pw)
}

pub fn save_token(token: &Token) -> Result<(), String> {
    entry()?.set_password(token.expose()).map_err(|e| format!("could not store token: {e}"))
}

pub fn clear_token() -> Result<(), String> {
    // Offline demo and test runs must never touch the real credential.
    if crate::config::offline_mode() {
        return Ok(());
    }
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("could not remove token: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Several accounts (up to five): one entry each
// ---------------------------------------------------------------------------

/// The keyring account of a saved account's token: `account-token-<user id>`. The active account's
/// token is also under `user-token`, which is what an older Rustcord signs in from.
const ACCOUNT_PREFIX: &str = "account-token-";

fn account_name(user: u64) -> String {
    format!("{ACCOUNT_PREFIX}{user}")
}

/// Whether `account` names a saved account's token (a user id after the prefix).
#[cfg_attr(windows, allow(dead_code, reason = "the Windows uninstaller lists its credentials itself"))]
fn is_account_token(account: &str) -> bool {
    account.strip_prefix(ACCOUNT_PREFIX).is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// Where tokens are kept: the OS credential store, or a map in the tests.
trait Store {
    fn get(&self, account: &str) -> Option<String>;
    fn set(&self, account: &str, value: &str) -> Result<(), String>;
    fn delete(&self, account: &str) -> Result<(), String>;
}

struct Keyring;

impl Keyring {
    fn entry(account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, account).map_err(|e| format!("credential store unavailable: {e}"))
    }
}

impl Store for Keyring {
    fn get(&self, account: &str) -> Option<String> {
        Self::entry(account).ok()?.get_password().ok()
    }
    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        Self::entry(account)?.set_password(value).map_err(|e| format!("could not store token: {e}"))
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("could not remove token: {e}")),
        }
    }
}

impl Token {
    /// The user id a token belongs to (its first part is the id in base64), None when it does not say.
    pub fn user_id(&self) -> Option<u64> {
        use base64::Engine as _;
        let engine = base64::engine::GeneralPurpose::new(
            &base64::alphabet::STANDARD,
            base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
        );
        let bytes = engine.decode(self.0.split('.').next()?).ok()?;
        std::str::from_utf8(&bytes).ok()?.parse().ok()
    }
}

/// Copies the signed-in token (`user-token`) to `user`'s own entry, when it is that user's: a login
/// that was not remembered leaves another account's token there. Returns whether it was copied.
fn remember_in(store: &dyn Store, user: u64) -> bool {
    let Some(token) = store.get(ACCOUNT).and_then(|t| Token::parse(&t)).filter(|t| t.user_id() == Some(user)) else { return false };
    store.set(&account_name(user), token.expose()).is_ok()
}

/// Makes `to` the signed-in account: the current one (`from`) keeps its token under its own entry
/// (a rotated token included), `to`'s goes under `user-token`. Entries are only swapped here, on the
/// user's click. Err: no token of `to` is saved, or the store refused.
/// The flag says whether `from`'s token was filed under its own entry (false for an unremembered login).
fn activate_in(store: &dyn Store, from: Option<u64>, to: u64) -> Result<(Token, bool), String> {
    let filed = from.filter(|f| *f != to).is_some_and(|from| remember_in(store, from));
    let token = store.get(&account_name(to)).and_then(|t| Token::parse(&t)).filter(|t| t.user_id().is_none_or(|id| id == to));
    let token = token.ok_or("This account is not signed in on this device any more.")?;
    store.set(ACCOUNT, token.expose())?;
    Ok((token, filed))
}

/// See `remember_in`. Blocking.
pub fn remember_active(user: u64) -> bool {
    !crate::config::offline_mode() && remember_in(&Keyring, user)
}

/// See `activate_in`. Blocking.
pub fn activate(from: Option<u64>, to: u64) -> Result<(Token, bool), String> {
    if crate::config::offline_mode() {
        return Err("Offline mode never signs in.".into());
    }
    activate_in(&Keyring, from, to)
}

/// A logout, a rejected token or removing an account from this device: deletes only that account's
/// entries. `user-token` goes only when the token in it is the account's own (a login that was not
/// remembered leaves another account's there); `account-token-<user>` is the account's own. The
/// account is `user`, else the one `session` (the signed-in session's token) names.
fn sign_out_in(store: &dyn Store, user: Option<u64>, session: Option<&Token>) -> Result<(), String> {
    let user = user.or_else(|| session.and_then(Token::user_id));
    let stored = store.get(ACCOUNT).and_then(|t| Token::parse(&t));
    if stored.is_some_and(|t| user.is_some_and(|u| t.user_id() == Some(u)) || session == Some(&t)) {
        store.delete(ACCOUNT)?;
    }
    user.map_or(Ok(()), |u| store.delete(&account_name(u)))
}

/// See `sign_out_in`. Blocking. Offline runs never touch the credential store.
pub fn sign_out(user: Option<u64>, session: Option<&Token>) -> Result<(), String> {
    if crate::config::offline_mode() {
        return Ok(());
    }
    sign_out_in(&Keyring, user, session)
}

/// Removes an account from this device (see `sign_out_in`).
pub fn clear_account_token(user: u64) -> Result<(), String> {
    sign_out(Some(user), None)
}

/// The keyring account of a call device key: `call-device-key-<user id>` (`device_entry`).
const DEVICE_PREFIX: &str = "call-device-key-";

/// Whether `account` names a call device key (a user id after the prefix).
#[cfg_attr(windows, allow(dead_code, reason = "the Windows uninstaller lists its credentials itself"))]
fn is_device_account(account: &str) -> bool {
    account.strip_prefix(DEVICE_PREFIX).is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// Linux, macOS (`--clear-login`): removes every call device key of this device's credential store,
/// one per account that used call encryption here. The keyring crate cannot list entries, so this
/// asks keyring-core for everything of this app's service (the Secret Service may ask to unlock).
#[cfg(unix)]
pub fn clear_device_keys() -> Result<(), String> {
    use std::collections::HashMap;
    if crate::config::offline_mode() {
        return Ok(());
    }
    // The first Entry::new (or this) sets up keyring's default store.
    if let Err(e) = keyring::Entry::store_status() {
        return Err(format!("credential store unavailable: {e}"));
    }
    let found = keyring_core::Entry::search(&HashMap::from([("service", SERVICE)])).map_err(|e| format!("could not look for call device keys: {e}"))?;
    for entry in found {
        if entry.get_specifiers().is_some_and(|(service, account)| service == SERVICE && (is_device_account(&account) || is_account_token(&account))) {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) => return Err(format!("could not remove a call device key: {e}")),
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The call device key (Settings > My Account > Call encryption)
// ---------------------------------------------------------------------------

/// The signing key pair of a call's end-to-end encryption that stays across calls (the opt-in
/// device key). Only ever in the credential store: never in files, logs, the cache or snapshots.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceKey {
    pub private: zeroize::Zeroizing<Vec<u8>>,
    pub public: Vec<u8>,
}

impl fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceKey(<redacted>)")
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (s.len().is_multiple_of(2) && s.is_ascii()).then(|| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect::<Option<Vec<u8>>>())?
}

impl DeviceKey {
    /// `<private hex>:<public hex>`, the credential's value.
    fn encode(&self) -> zeroize::Zeroizing<String> {
        zeroize::Zeroizing::new(format!("{}:{}", hex(&self.private), hex(&self.public)))
    }

    fn decode(s: &str) -> Option<DeviceKey> {
        let (private, public) = s.split_once(':')?;
        let (private, public) = (unhex(private)?, unhex(public)?);
        (!private.is_empty() && !public.is_empty()).then(|| DeviceKey { private: zeroize::Zeroizing::new(private), public })
    }
}

fn device_entry(user: u64) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &format!("{DEVICE_PREFIX}{user}")).map_err(|e| format!("credential store unavailable: {e}"))
}

/// The stored key of this account on this device; None when there is none or the store is
/// unavailable. Offline demo and test runs never read the real store.
pub fn load_device_key(user: u64) -> Option<DeviceKey> {
    if crate::config::offline_mode() {
        return None;
    }
    DeviceKey::decode(&device_entry(user).ok()?.get_password().ok()?)
}

pub fn save_device_key(user: u64, key: &DeviceKey) -> Result<(), String> {
    if crate::config::offline_mode() {
        return Err("offline".into());
    }
    device_entry(user)?.set_password(&key.encode()).map_err(|e| format!("could not store the device key: {e}"))
}

/// Forgets the stored key (the next call with the option on makes a new one).
pub fn clear_device_key(user: u64) -> Result<(), String> {
    if crate::config::offline_mode() {
        return Ok(());
    }
    match device_entry(user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("could not remove the device key: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cleans_and_rejects() {
        let t = Token::parse("  \"abcdefghijklmnopqrstuvwxyz.123\"  ").unwrap();
        assert_eq!(t.expose(), "abcdefghijklmnopqrstuvwxyz.123");
        assert!(Token::parse("short").is_none());
        assert!(Token::parse("Bot abcdefghijklmnopqrstuvwxyz").is_none());
        assert!(Token::parse("abc def ghijklmnopqrstuvwxyz").is_none());
        assert_eq!(format!("{t:?}"), "Token(<redacted>)");
    }

    /// A map standing in for the credential store: the tests never touch the real one.
    #[derive(Default)]
    struct Map(std::cell::RefCell<std::collections::HashMap<String, String>>);

    impl Store for Map {
        fn get(&self, account: &str) -> Option<String> {
            self.0.borrow().get(account).cloned()
        }
        fn set(&self, account: &str, value: &str) -> Result<(), String> {
            self.0.borrow_mut().insert(account.to_owned(), value.to_owned());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<(), String> {
            self.0.borrow_mut().remove(account);
            Ok(())
        }
    }

    /// A token shaped like Discord's: the user id in base64, then two parts.
    fn token_of(user: u64) -> String {
        use base64::Engine as _;
        format!("{}.GabcDE.abcdefghijklmnopqrstuvwxyz0123", base64::engine::general_purpose::STANDARD_NO_PAD.encode(user.to_string()))
    }

    #[test]
    fn a_token_names_its_user() {
        assert_eq!(Token::parse(&token_of(123456789012345678)).unwrap().user_id(), Some(123456789012345678));
        assert_eq!(Token::parse("abcdefghijklmnopqrstuvwxyz.123").unwrap().user_id(), None);
    }

    #[test]
    fn account_entries_are_told_from_the_others() {
        assert!(is_account_token("account-token-123456789012345678"));
        for other in ["user-token", "account-token-", "account-token-1x", "call-device-key-1", "xaccount-token-1", ""] {
            assert!(!is_account_token(other), "{other:?}");
        }
        assert!(!is_device_account("account-token-1"));
    }

    #[test]
    fn switching_swaps_the_entries_and_keeps_a_rotated_token() {
        let store = Map::default();
        let (a, b) = (token_of(11), token_of(22));
        store.set(ACCOUNT, &a).unwrap();
        assert!(remember_in(&store, 11));
        store.set(&account_name(22), &b).unwrap();
        // Account 11's token rotated while it was signed in.
        let rotated = format!("{}x", token_of(11));
        store.set(ACCOUNT, &rotated).unwrap();
        let (got, filed) = activate_in(&store, Some(11), 22).unwrap();
        assert!(filed);
        assert_eq!(got.expose(), b);
        assert_eq!(store.get(ACCOUNT).unwrap(), b);
        assert_eq!(store.get(&account_name(11)).unwrap(), rotated);
        // And back.
        assert_eq!(activate_in(&store, Some(22), 11).unwrap().0.expose(), rotated);
        assert_eq!(store.get(ACCOUNT).unwrap(), rotated);
    }

    #[test]
    fn a_login_that_was_not_remembered_is_never_filed_under_another_account() {
        let store = Map::default();
        store.set(ACCOUNT, &token_of(11)).unwrap();
        // Signed in as 22 without staying signed in: `user-token` is still 11's.
        assert!(!remember_in(&store, 22));
        assert!(store.get(&account_name(22)).is_none());
        assert!(activate_in(&store, Some(22), 22).is_err());
        assert_eq!(store.get(ACCOUNT).unwrap(), token_of(11), "a failed switch leaves the sign-in alone");
    }

    /// `user-token` holds 11's token (a remembered, active account) and 11 and 22 are saved.
    fn two_saved(store: &Map) {
        store.set(ACCOUNT, &token_of(11)).unwrap();
        store.set(&account_name(11), &token_of(11)).unwrap();
        store.set(&account_name(22), &token_of(22)).unwrap();
    }

    fn keys(store: &Map) -> Vec<String> {
        let mut k: Vec<String> = store.0.borrow().keys().cloned().collect();
        k.sort();
        k
    }

    #[test]
    fn logging_out_of_an_unremembered_login_keeps_the_other_accounts_tokens() {
        let store = Map::default();
        two_saved(&store);
        // Signed in as 33 without staying signed in: `user-token` is still 11's.
        sign_out_in(&store, Some(33), Some(&Token::parse(&token_of(33)).unwrap())).unwrap();
        assert_eq!(keys(&store), ["account-token-11", "account-token-22", "user-token"]);
        assert_eq!(store.get(ACCOUNT).unwrap(), token_of(11));
    }

    #[test]
    fn logging_out_removes_exactly_the_accounts_two_entries() {
        let store = Map::default();
        two_saved(&store);
        sign_out_in(&store, Some(11), None).unwrap();
        assert_eq!(keys(&store), ["account-token-22"]);
        // A rotated token of the session is still its own.
        two_saved(&store);
        store.set(ACCOUNT, &format!("{}x", token_of(11))).unwrap();
        sign_out_in(&store, None, Some(&Token::parse(&token_of(11)).unwrap())).unwrap();
        assert_eq!(keys(&store), ["account-token-22"]);
    }

    #[test]
    fn a_rejected_token_leaves_every_other_entry_alone() {
        let store = Map::default();
        two_saved(&store);
        // 22 is signed in (its token is in its own entry only) and its token is rejected.
        sign_out_in(&store, Some(22), Some(&Token::parse(&token_of(22)).unwrap())).unwrap();
        assert_eq!(keys(&store), ["account-token-11", "user-token"]);
        assert_eq!(store.get(ACCOUNT).unwrap(), token_of(11));
    }

    #[test]
    fn switching_away_from_an_unsaved_account_writes_no_entry_for_it() {
        let store = Map::default();
        store.set(ACCOUNT, &token_of(33)).unwrap();
        store.set(&account_name(22), &token_of(22)).unwrap();
        // `from` is None when the open account is not in the list (`filed_from`).
        assert_eq!(activate_in(&store, None, 22).unwrap().0.expose(), token_of(22));
        assert_eq!(keys(&store), ["account-token-22", "user-token"]);
    }

    #[test]
    fn a_token_that_names_no_user_goes_when_it_is_the_sessions() {
        let store = Map::default();
        let plain = "abcdefghijklmnopqrstuvwxyz.123";
        store.set(ACCOUNT, plain).unwrap();
        sign_out_in(&store, None, Some(&Token::parse("zzzzzzzzzzzzzzzzzzzzzzzzzz.123").unwrap())).unwrap();
        assert!(store.get(ACCOUNT).is_some());
        sign_out_in(&store, None, Some(&Token::parse(plain).unwrap())).unwrap();
        assert!(keys(&store).is_empty());
    }

    #[test]
    fn a_missing_or_foreign_entry_is_an_error() {
        let store = Map::default();
        assert!(activate_in(&store, None, 5).is_err());
        store.set(&account_name(5), &token_of(6)).unwrap();
        assert!(activate_in(&store, None, 5).is_err());
    }

    #[test]
    fn only_call_device_keys_are_device_accounts() {
        assert!(is_device_account("call-device-key-123456789012345678"));
        for other in ["user-token", "app-lock-pin", "call-device-key-", "call-device-key-12a", "call-device-key-x1", "xcall-device-key-1", ""] {
            assert!(!is_device_account(other), "{other:?}");
        }
    }

    #[test]
    fn the_device_key_round_trips_and_stays_redacted() {
        let key = DeviceKey { private: zeroize::Zeroizing::new(vec![0, 1, 254, 255]), public: vec![4, 16, 32] };
        assert_eq!(&**key.encode(), "0001feff:041020");
        assert_eq!(DeviceKey::decode(&key.encode()), Some(key.clone()));
        assert_eq!(format!("{key:?}"), "DeviceKey(<redacted>)");
        for bad in ["", "nocolon", ":", "00:", ":00", "0:00", "zz:00", "00:0g", "é0:00"] {
            assert!(DeviceKey::decode(bad).is_none(), "{bad:?}");
        }
    }
}
