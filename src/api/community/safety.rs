//! Server safety calls: pausing invites and direct messages (`PUT /guilds/{g}/incident-actions`)
//! and the two settings of the raid alerts (`PATCH /guilds/{g}`). One request per click, from the
//! Safety setup page; the page asks for the server's settings again afterwards.
//!
//! `incident-actions` is documented (Manage Server; each field is the time the pause ends, null
//! lifts it, at most 24 hours ahead). The raid alerts switch is the `RAID_ALERTS_DISABLED` server
//! feature and the alerts channel is `safety_alerts_channel_id`; both are documented guild
//! fields, but the web client's own request for them was not captured.
// UNCONFIRMED: that the web client PATCHes the whole `features` list for the raid alerts switch.

use super::*;
use chrono::{DateTime, SecondsFormat, Utc};

/// The longest pause Discord takes: 24 hours.
pub const MAX_PAUSE_SECS: u32 = 86_400;
/// The server feature that turns the raid alerts off.
pub const RAID_ALERTS_OFF: &str = "RAID_ALERTS_DISABLED";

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
            Pause::For(s) => json!((now + chrono::Duration::seconds(i64::from((*s).min(MAX_PAUSE_SECS - 60)))).to_rfc3339_opts(SecondsFormat::Millis, true)),
            Pause::Until(t) => json!(t),
        }
    }
}

/// The body of `PUT /guilds/{g}/incident-actions`: both pauses, so changing one keeps the other.
fn incident_body(now: DateTime<Utc>, invites: &Pause, dms: &Pause) -> Value {
    json!({ "invites_disabled_until": invites.end(now), "dms_disabled_until": dms.end(now) })
}

/// A server's feature list with the raid alerts switched `on` or off, in the order it came.
pub fn features_with_raid_alerts(features: &[String], on: bool) -> Vec<String> {
    let mut list: Vec<String> = features.iter().filter(|f| *f != RAID_ALERTS_OFF).cloned().collect();
    if !on {
        list.push(RAID_ALERTS_OFF.to_owned());
    }
    list
}

impl ApiClient {
    /// Pauses or resumes invites and direct messages between members (Manage Server).
    pub async fn incident_actions(&self, guild_id: Id, invites: &Pause, dms: &Pause) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "incident-actions"]);
        self.admin(Method::PUT, url, Some(incident_body(Utc::now(), invites, dms)), &[]).await.map(drop)
    }

    /// `PATCH /guilds/{g}` with the raid alerts feature switched, from the server's own list.
    pub async fn raid_alerts(&self, guild_id: Id, features: &[String], on: bool) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        self.admin(Method::PATCH, url, Some(json!({ "features": features_with_raid_alerts(features, on) })), &[]).await.map(drop)
    }

    /// `PATCH /guilds/{g}` with the channel the alerts go to (None = no channel).
    pub async fn alerts_channel(&self, guild_id: Id, channel_id: Option<Id>) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string()]);
        self.admin(Method::PATCH, url, Some(json!({ "safety_alerts_channel_id": channel_id })), &[]).await.map(drop)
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
        assert_eq!(b["invites_disabled_until"], "2026-12-01T11:59:00.000Z");
    }

    #[test]
    fn the_other_pause_keeps_its_time() {
        let now = at("2026-11-30T12:00:00Z");
        let b = incident_body(now, &Pause::Off, &Pause::Until("2026-11-30T15:00:00.000000+00:00".into()));
        assert!(b["invites_disabled_until"].is_null());
        assert_eq!(b["dms_disabled_until"], "2026-11-30T15:00:00.000000+00:00");
    }

    #[test]
    fn the_raid_alerts_feature_toggles_without_touching_the_rest() {
        let f = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let list = f(&["COMMUNITY", "NEWS"]);
        assert_eq!(features_with_raid_alerts(&list, false), f(&["COMMUNITY", "NEWS", RAID_ALERTS_OFF]));
        assert_eq!(features_with_raid_alerts(&f(&["COMMUNITY", RAID_ALERTS_OFF, "NEWS"]), true), list);
        assert_eq!(features_with_raid_alerts(&list, true), list);
        assert_eq!(features_with_raid_alerts(&f(&[RAID_ALERTS_OFF]), false), f(&[RAID_ALERTS_OFF]), "off twice is still one entry");
    }
}
