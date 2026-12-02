//! Server safety calls: pausing invites and direct messages (`PUT /guilds/{g}/incident-actions`).
//! One request per click, from the Safety setup page; the page asks for the server's settings
//! again afterwards. The route is documented: Manage Server, each field is the time the pause
//! ends, null lifts it, at most 24 hours ahead.

use super::*;
use chrono::{DateTime, SecondsFormat, Utc};

/// The longest pause Discord takes: 24 hours.
pub const MAX_PAUSE_SECS: u32 = 86_400;

/// What one of the two pauses should be after the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pause {
    /// Not paused.
    Off,
    /// Paused for this many seconds from now.
    For(u32),
    /// Paused already, until this time: sent back unchanged so the other pause's request keeps it.
    Until(String),
}

impl Pause {
    fn end(&self, now: DateTime<Utc>) -> Value {
        match self {
            Pause::Off => Value::Null,
            Pause::For(s) => json!((now + chrono::Duration::seconds(i64::from((*s).min(MAX_PAUSE_SECS)))).to_rfc3339_opts(SecondsFormat::Millis, true)),
            Pause::Until(t) => json!(t),
        }
    }
}

/// The body of `PUT /guilds/{g}/incident-actions`: both pauses, so changing one keeps the other.
fn incident_body(now: DateTime<Utc>, invites: &Pause, dms: &Pause) -> Value {
    json!({ "invites_disabled_until": invites.end(now), "dms_disabled_until": dms.end(now) })
}

impl ApiClient {
    /// Pauses or resumes invites and direct messages between members (Manage Server).
    pub async fn incident_actions(&self, guild_id: Id, invites: &Pause, dms: &Pause) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "incident-actions"]);
        self.admin(Method::PUT, url, Some(incident_body(Utc::now(), invites, dms)), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn a_pause_ends_that_long_after_now_and_never_after_a_day() {
        let now = at("2026-11-30T12:00:00Z");
        let b = incident_body(now, &Pause::For(3600), &Pause::Off);
        assert_eq!(b["invites_disabled_until"], "2026-11-30T13:00:00.000Z");
        assert!(b["dms_disabled_until"].is_null());
        let b = incident_body(now, &Pause::For(10 * 86_400), &Pause::Off);
        assert_eq!(b["invites_disabled_until"], "2026-12-01T12:00:00.000Z");
    }

    #[test]
    fn the_other_pause_keeps_its_time() {
        let now = at("2026-11-30T12:00:00Z");
        let b = incident_body(now, &Pause::Off, &Pause::Until("2026-11-30T15:00:00.000000+00:00".into()));
        assert!(b["invites_disabled_until"].is_null());
        assert_eq!(b["dms_disabled_until"], "2026-11-30T15:00:00.000000+00:00");
    }
}
