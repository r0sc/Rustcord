//! Scheduled events: `GET /guilds/{g}/scheduled-events` and my interest in one. Every request is
//! one user click (the Events entry opening, the Interested button).

use super::{ApiClient, ApiError, text};
use crate::model::{Id, ScheduledEvent};
use reqwest::Method;

/// Error codes of these routes in plain words.
fn event_error(e: ApiError, code: Option<u64>) -> ApiError {
    match code {
        Some(10070) => text("That event no longer exists."),
        Some(30038) => text("This server has reached its limit of 100 scheduled events."),
        _ => e,
    }
}

fn events_url(guild_id: Id, tail: &[&str]) -> reqwest::Url {
    let g = guild_id.to_string();
    let mut parts = vec!["guilds", g.as_str(), "scheduled-events"];
    parts.extend_from_slice(tail);
    ApiClient::url(&parts)
}

impl ApiClient {
    /// The server's scheduled events with their interested counts, as the Events entry lists them.
    pub async fn scheduled_events(&self, guild_id: Id) -> Result<Vec<ScheduledEvent>, ApiError> {
        let mut url = events_url(guild_id, &[]);
        url.query_pairs_mut().append_pair("with_user_count", "true");
        let bytes = self.event_send(Method::GET, url, None).await?.bytes().await.map_err(super::net_err)?;
        let mut list: Vec<ScheduledEvent> = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
        for e in &mut list {
            e.guild_id = guild_id;
        }
        Ok(list)
    }

    /// `PUT` or `DELETE /guilds/{g}/scheduled-events/{e}/users/@me`: Interested on or off.
    pub async fn event_interest(&self, guild_id: Id, event_id: Id, on: bool) -> Result<(), ApiError> {
        let url = events_url(guild_id, &[&event_id.to_string(), "users", "@me"]);
        let (method, body) = if on { (Method::PUT, Some(serde_json::json!({}))) } else { (Method::DELETE, None) };
        self.event_send(method, url, body).await.map(drop)
    }

    async fn event_send(&self, method: Method, url: reqwest::Url, body: Option<serde_json::Value>) -> Result<reqwest::Response, ApiError> {
        self.send_coded(method, url, body, &[]).await.map_err(|(e, code)| event_error(e, code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_routes_name_the_server_and_the_event() {
        assert_eq!(events_url(Id(1), &[]).path(), "/api/v9/guilds/1/scheduled-events");
        assert_eq!(events_url(Id(1), &["5", "users", "@me"]).path(), "/api/v9/guilds/1/scheduled-events/5/users/@me");
    }

    #[test]
    fn two_codes_get_their_own_words() {
        let e = || ApiError::Http { status: 400, message: "x".into() };
        assert!(matches!(event_error(e(), Some(30038)), ApiError::Http { message, .. } if message.contains("limit of 100")));
        assert!(matches!(event_error(e(), Some(10070)), ApiError::Http { message, .. } if message.contains("no longer exists")));
        assert!(matches!(event_error(e(), None), ApiError::Http { message, .. } if message == "x"));
    }
}
