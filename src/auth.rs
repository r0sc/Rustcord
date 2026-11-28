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
    keyring::Entry::new(SERVICE, &format!("call-device-key-{user}")).map_err(|e| format!("credential store unavailable: {e}"))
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
