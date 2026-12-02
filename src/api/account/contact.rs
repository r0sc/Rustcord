//! My email, phone number and data request (Settings > My Account, Data & privacy). Each call is
//! one click; Discord's password and 2FA checks come back as `ApiError::MfaRequired` and are
//! answered in the settings prompt (`security::mfa_dialog`), so no password is read here.
//!
//! Live-only: the request sequences and field names follow the web client as far as known
//! (`POST /users/@me/email` sends the code to the current inbox, `.../email/verify-code` trades it
//! for `email_token`, `PATCH /users/@me {email, email_token}`; `POST /users/@me/phone` texts a code,
//! `POST /phone-verifications/verify` trades it for `token`, `POST /users/@me/phone {phone_token}`
//! saves it, `DELETE /users/@me/phone`; `POST /users/@me/harvest`). None is confirmed offline.

use super::{ApiClient, ApiError, local};
use crate::auth::Secret;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct TokenAnswer {
    #[serde(default, alias = "email_token", alias = "phone_token")]
    token: Option<String>,
}

/// The token a checked code gave, kept until the final request succeeds or a new code is asked
/// for, so a retry after Discord's password or 2FA check does not send a used code again.
/// (Process memory only, never logged; one slot per flow.)
static EMAIL_TOKEN: std::sync::Mutex<Option<Secret>> = std::sync::Mutex::new(None);
static PHONE_TOKEN: std::sync::Mutex<Option<Secret>> = std::sync::Mutex::new(None);

fn kept(slot: &std::sync::Mutex<Option<Secret>>) -> Option<Secret> {
    slot.lock().ok()?.clone()
}

fn keep(slot: &std::sync::Mutex<Option<Secret>>, token: Option<Secret>) {
    if let Ok(mut s) = slot.lock() {
        *s = token;
    }
}

/// An address with one `@` and a dot in the domain, at most 256 characters.
pub fn email_ok(email: &str) -> bool {
    let e = email.trim();
    e.chars().count() <= 256 && e.split_once('@').is_some_and(|(l, d)| !l.is_empty() && !d.contains('@') && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')) && !e.contains(char::is_whitespace)
}

/// `+` and 7 to 15 digits (E.164), spaces and dashes allowed in what is typed.
pub fn clean_phone(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    (phone.trim_start().starts_with('+') && (7..=15).contains(&digits.len())).then(|| format!("+{digits}"))
}

fn code_body(code: &Secret) -> Value {
    json!({ "code": code.expose().chars().filter(char::is_ascii_digit).collect::<String>() })
}

impl ApiClient {
    /// Sends the code to the inbox of my current email.
    pub async fn request_email_code(&self) -> Result<(), ApiError> {
        keep(&EMAIL_TOKEN, None);
        self.send(Method::POST, Self::url(&["users", "@me", "email"]), Some(json!({}))).await.map(drop)
    }

    /// The emailed code for the token (once: a retry after the password or 2FA check reuses it),
    /// then the new address with it. USER_UPDATE carries the result.
    pub async fn change_email(&self, email: &str, code: &Secret) -> Result<(), ApiError> {
        if !email_ok(email) {
            return Err(local("Enter a valid email address."));
        }
        let token = match kept(&EMAIL_TOKEN) {
            Some(t) => t,
            None => {
                let a: TokenAnswer = self.send_json(Method::POST, Self::url(&["users", "@me", "email", "verify-code"]), Some(code_body(code))).await?;
                let t = Secret::new(a.token.filter(|t| !t.is_empty()).ok_or_else(|| ApiError::Decode("no email token".into()))?);
                keep(&EMAIL_TOKEN, Some(t.clone()));
                t
            }
        };
        self.patch_me(false, json!({ "email": email.trim(), "email_token": token.expose() })).await.map_err(|(e, _)| e)?;
        keep(&EMAIL_TOKEN, None);
        Ok(())
    }

    /// Texts a code to the phone number.
    pub async fn request_phone_code(&self, phone: &str) -> Result<(), ApiError> {
        let phone = clean_phone(phone).ok_or_else(|| local("Enter the number with its country code, like +49 151 2345678."))?;
        keep(&PHONE_TOKEN, None);
        let body = json!({ "phone": phone, "change_phone_reason": "user_action_required" });
        self.send(Method::POST, Self::url(&["users", "@me", "phone"]), Some(body)).await.map(drop)
    }

    /// The texted code for the token (once, as for the email), then the number with it.
    /// USER_UPDATE carries the result.
    pub async fn set_phone(&self, phone: &str, code: &Secret) -> Result<(), ApiError> {
        let phone = clean_phone(phone).ok_or_else(|| local("Enter the number with its country code, like +49 151 2345678."))?;
        let token = match kept(&PHONE_TOKEN) {
            Some(t) => t,
            None => {
                let mut body = code_body(code);
                body["phone"] = phone.into();
                let a: TokenAnswer = self.send_json(Method::POST, Self::url(&["phone-verifications", "verify"]), Some(body)).await?;
                let t = Secret::new(a.token.filter(|t| !t.is_empty()).ok_or_else(|| ApiError::Decode("no phone token".into()))?);
                keep(&PHONE_TOKEN, Some(t.clone()));
                t
            }
        };
        self.send(Method::POST, Self::url(&["users", "@me", "phone"]), Some(json!({ "phone_token": token.expose() }))).await?;
        keep(&PHONE_TOKEN, None);
        Ok(())
    }

    pub async fn remove_phone(&self) -> Result<(), ApiError> {
        self.send(Method::DELETE, Self::url(&["users", "@me", "phone"]), None).await.map(drop)
    }

    /// Asks Discord to email a copy of my data (all categories, as the web client's default).
    pub async fn request_data_export(&self) -> Result<(), ApiError> {
        self.send(Method::POST, Self::url(&["users", "@me", "harvest"]), Some(json!({}))).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_and_phone_numbers_are_checked_before_anything_is_sent() {
        assert!(email_ok("ferris@rust-lang.org"));
        for bad in ["", "ferris", "a@b", "@x.org", "a b@x.org", "a@@x.org", "a@x."] {
            assert!(!email_ok(bad), "{bad}");
        }
        assert_eq!(clean_phone("+49 151 2345-678").as_deref(), Some("+491512345678"));
        assert_eq!(clean_phone("0151 2345678"), None, "a country code is needed");
        assert_eq!(clean_phone("+123"), None);
    }

    #[test]
    fn a_code_is_sent_as_its_digits() {
        assert_eq!(code_body(&Secret::new("123 456".into())), json!({"code": "123456"}));
    }

    #[test]
    fn a_checked_code_is_kept_for_the_retry_and_dropped_by_a_new_one() {
        let slot = std::sync::Mutex::new(None);
        assert!(kept(&slot).is_none());
        keep(&slot, Some(Secret::new("tok".into())));
        assert_eq!(kept(&slot).unwrap().expose(), "tok");
        keep(&slot, None);
        assert!(kept(&slot).is_none());
    }
}
