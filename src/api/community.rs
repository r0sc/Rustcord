//! Moderation and server-community REST calls (wave 2 of the parity plan): timeouts, voice
//! moderation, cloning a channel, creating Media channels, the Mod View member and the friend
//! invite. Called from `backend::community::handle_community`. Every call goes through
//! `ApiClient::send_coded` (rate limiter, 401 handling); none is retried on 4xx. Results show
//! through the gateway (GUILD_MEMBER_UPDATE, VOICE_STATE_UPDATE, CHANNEL_CREATE), so a write
//! only reports its error. `reason` -> the `x-audit-log-reason` header (`audit_reason`).

use super::guild_admin::audit_reason;
use super::{ApiClient, ApiError};
use crate::backend::VoiceChange;
use crate::model::Id;
use reqwest::Method;
use serde_json::{Value, json};

/// The longest timeout Discord takes: 28 days.
pub const MAX_TIMEOUT_SECS: u32 = 28 * 86_400;

impl ApiClient {
    /// `PATCH /guilds/{g}/members/{u} {"communication_disabled_until": <ISO time> | null}` +
    /// `audit_reason`. `secs` from now (at most 28 days); None lifts the timeout. 403 -> the
    /// server's own words.
    pub async fn timeout_member(&self, guild_id: Id, user_id: Id, secs: Option<u32>, reason: Option<&str>) -> Result<(), ApiError> {
        let body = json!({ "communication_disabled_until": secs.map(|s| timeout_end(chrono::Utc::now(), s)) });
        self.admin(Method::PATCH, member_url(guild_id, user_id), Some(body), &audit_reason(reason)).await.map(drop)
    }

    /// `PATCH /guilds/{g}/members/{u}` with `{"mute"}`, `{"deaf"}` or `{"channel_id": id | null}`
    /// (null = disconnect). Move Members / Mute Members / Deafen Members.
    pub async fn voice_member(&self, guild_id: Id, user_id: Id, change: VoiceChange) -> Result<(), ApiError> {
        self.admin(Method::PATCH, member_url(guild_id, user_id), Some(voice_body(change)), &[]).await.map(drop)
    }

    /// `send_coded` with a few codes in plain words.
    async fn admin(&self, method: Method, url: reqwest::Url, body: Option<Value>, extra: &[(&'static str, String)]) -> Result<reqwest::Response, ApiError> {
        self.send_coded(method, url, body, extra).await.map_err(|(e, code)| match code {
            Some(30013) => text("This server has reached its channel limit (500, or 50 per category)."),
            Some(50024) => text("That can't be done with this type of channel."),
            Some(40032) => text("That member is not in a voice channel."),
            _ => e,
        })
    }

}

fn text(message: &str) -> ApiError {
    ApiError::Http { status: 0, message: message.into() }
}

fn member_url(guild_id: Id, user_id: Id) -> reqwest::Url {
    ApiClient::url(&["guilds", &guild_id.to_string(), "members", &user_id.to_string()])
}

/// The end of a timeout `secs` after `now`, as Discord reads it.
fn timeout_end(now: chrono::DateTime<chrono::Utc>, secs: u32) -> String {
    (now + chrono::Duration::seconds(i64::from(secs.min(MAX_TIMEOUT_SECS)))).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn voice_body(change: VoiceChange) -> Value {
    match change {
        VoiceChange::Mute(on) => json!({ "mute": on }),
        VoiceChange::Deafen(on) => json!({ "deaf": on }),
        VoiceChange::Move(to) => json!({ "channel_id": to }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeout_ends_in_utc_and_stops_at_28_days() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
        assert_eq!(timeout_end(now, 3600), "2026-01-01T01:00:00.000Z");
        assert_eq!(timeout_end(now, u32::MAX), "2026-01-29T00:00:00.000Z");
    }

    #[test]
    fn voice_changes_have_one_field() {
        assert_eq!(voice_body(VoiceChange::Mute(true)), json!({ "mute": true }));
        assert_eq!(voice_body(VoiceChange::Deafen(false)), json!({ "deaf": false }));
        assert_eq!(voice_body(VoiceChange::Move(Some(Id(5)))), json!({ "channel_id": "5" }));
        assert_eq!(voice_body(VoiceChange::Move(None)), json!({ "channel_id": null }), "disconnect");
    }

}
