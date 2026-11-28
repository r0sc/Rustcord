//! The requests `ApiClient::send_coded` cannot make: a `multipart/form-data` body (sticker upload;
//! reqwest has no `multipart` here) and a join that may carry a captcha answer and must keep
//! Discord's answer when it fails (a captcha challenge is in the body, which `error_from` shortens
//! to one sentence). The rest of the pipeline is `send_coded`'s: the token only to the API host,
//! the rate limiter, the 401 rule and the 2FA header of a retried action.

use super::super::auth::{CaptchaAnswer, captcha_headers};
use super::super::{API_BASE, ApiClient, ApiError, MFA_AUTH, error_from, extra_headers, ratelimit};
use reqwest::header;
use reqwest::{Method, Url};
use serde_json::Value;
use std::sync::atomic::Ordering;

/// What goes in the request body.
pub(super) enum Payload {
    Json(Value),
    /// The `Content-Type` (with its boundary) and the encoded body.
    Form(String, Vec<u8>),
}

/// A failed request with what Discord answered.
pub(super) struct Failed {
    pub err: ApiError,
    pub code: Option<u64>,
    pub body: Vec<u8>,
}

impl Failed {
    fn plain(err: ApiError) -> Self {
        Self { err, code: None, body: Vec::new() }
    }
}

/// One file field of a form.
pub(super) struct FormFile<'a> {
    pub field: &'a str,
    pub filename: &'a str,
    pub mime: &'a str,
    pub bytes: &'a [u8],
}

/// `multipart/form-data`: the text fields, then the file. Returns (content type, body). The
/// boundary is a fixed prefix plus `nonce` (any value; it only has to be absent from the parts).
pub(super) fn multipart(nonce: u128, fields: &[(&str, &str)], file: &FormFile<'_>) -> (String, Vec<u8>) {
    let boundary = format!("----rustcord{nonce:032x}");
    let mut body = Vec::with_capacity(file.bytes.len() + 512);
    for (name, value) in fields {
        let name = name.replace(['"', '\r', '\n'], "");
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    let (field, filename) = (file.field.replace(['"', '\r', '\n'], ""), file.filename.replace(['"', '\r', '\n'], ""));
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: {}\r\n\r\n", file.mime).as_bytes(),
    );
    body.extend_from_slice(file.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

impl ApiClient {
    /// `send_coded` for a form body: `form` is what `multipart` returned.
    pub(super) async fn send_form(&self, method: Method, url: Url, (content_type, bytes): (String, Vec<u8>)) -> Result<reqwest::Response, (ApiError, Option<u64>)> {
        self.send_raw(method, url, Payload::Form(content_type, bytes), &[], None).await.map_err(|f| (f.err, f.code))
    }

    /// `send_coded` with a captcha answer (`X-Captcha-*` headers) and the failure's body kept.
    pub(super) async fn send_raw(&self, method: Method, url: Url, payload: Payload, extra: &[(&'static str, String)], captcha: Option<&CaptchaAnswer>) -> Result<reqwest::Response, Failed> {
        if self.unauthorized.load(Ordering::Relaxed) {
            return Err(Failed::plain(ApiError::Unauthorized));
        }
        let extra = extra_headers(extra).map_err(Failed::plain)?;
        let auth = match self.current_auth() {
            Some(a) if url.as_str().starts_with(API_BASE) && url.as_str()[API_BASE.len()..].starts_with('/') => a,
            _ => return Err(Failed::plain(ApiError::Http { status: 0, message: "Internal error: refused a non-API URL.".into() })),
        };
        let mfa = MFA_AUTH.try_with(|m| m.borrow_mut().take()).ok().flatten();
        let answer = captcha.map(captcha_headers).unwrap_or_default();
        let key = ratelimit::route_key(method.as_str(), url.path());
        let resp = self
            .limiter
            .execute(&key, || {
                let mut req = self.http.request(method.clone(), url.clone()).header(header::AUTHORIZATION, auth.clone());
                if let Some(m) = &mfa {
                    req = req.header("x-discord-mfa-authorization", m.clone());
                }
                for (name, value) in &extra {
                    req = req.header(name, value);
                }
                for (name, value) in &answer {
                    req = req.header(*name, value.clone());
                }
                req = match &payload {
                    Payload::Json(b) => req.json(b),
                    Payload::Form(content_type, bytes) => req.header(header::CONTENT_TYPE, content_type.as_str()).body(bytes.clone()),
                };
                req.send()
            })
            .await
            .map_err(Failed::plain)?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body = resp.bytes().await.unwrap_or_default().to_vec();
        let mut err = error_from(status.as_u16(), &body);
        if matches!(err, ApiError::Unauthorized) {
            if self.rotating.load(Ordering::Relaxed) > 0 || self.current_auth().as_ref() != Some(&auth) {
                err = ApiError::Http { status: 401, message: "Your login changed while this was on its way. Try again.".into() };
            } else {
                self.unauthorized.store(true, Ordering::Relaxed);
            }
        }
        let code = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.get("code")?.as_u64());
        Err(Failed { err, code, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_has_its_fields_then_the_file() {
        let file = FormFile { field: "file", filename: "a\"b.png", mime: "image/png", bytes: &[1, 2, 3] };
        let (ty, body) = multipart(7, &[("name", "wave"), ("tags", "hi")], &file);
        let boundary = ty.strip_prefix("multipart/form-data; boundary=").unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nwave\r\n")));
        assert!(text.contains("name=\"tags\"\r\n\r\nhi\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"ab.png\"\r\nContent-Type: image/png\r\n\r\n"), "quotes in a file name are dropped");
        assert!(body.ends_with(format!("\r\n--{boundary}--\r\n").as_bytes()));
        assert!(body.windows(5).any(|w| w == [b'\n', 1, 2, 3, b'\r']));
    }
}
