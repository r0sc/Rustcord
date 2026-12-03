//! The verification mail: `POST /auth/verify/resend` mails the link again. One request per click
//! on "Resend email" (composer banner). Live-only: the route is the web client's, no body.

use super::{ApiClient, ApiError};
use reqwest::Method;

impl ApiClient {
    pub async fn resend_verification(&self) -> Result<(), ApiError> {
        self.send(Method::POST, Self::url(&["auth", "verify", "resend"]), None).await.map(drop)
    }
}
