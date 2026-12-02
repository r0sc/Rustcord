//! Group DM invite links: any member makes one, the owner revokes. `GET /channels/{c}/invites`
//! lists the group's links, `POST /channels/{c}/invites` makes one that lasts 48 hours, `DELETE
//! /invites/{code}` revokes it (`guild_admin::delete_invite`). Each is one click in the Add friends
//! to DM dialog; nothing is polled and no link is made but by the click.
// UNCONFIRMED: the create body is the guild one without the guild-only `temporary` and context
// header; no group DM payload was captured. A list answer that is not an array of invites shows
// as an error and nothing is created.

use super::{ApiClient, ApiError};
use crate::model::{Id, Invite};
use reqwest::Method;
use serde_json::json;

/// Group DM links last 48 hours.
const GROUP_INVITE_AGE: u32 = 172_800;

fn url(channel_id: Id) -> reqwest::Url {
    ApiClient::url(&["channels", &channel_id.to_string(), "invites"])
}

impl ApiClient {
    /// `GET /channels/{c}/invites`: the group's links, newest first.
    pub async fn group_invites(&self, channel_id: Id) -> Result<Vec<Invite>, ApiError> {
        let resp = self.send_coded(Method::GET, url(channel_id), None, &[]).await.map_err(|(e, _)| e)?;
        let bytes = resp.bytes().await.map_err(super::net_err)?;
        let mut list: Vec<Invite> = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(list)
    }

    /// `POST /channels/{c}/invites {"max_age": 172800, "max_uses": 0}`.
    pub async fn create_group_invite(&self, channel_id: Id) -> Result<Invite, ApiError> {
        let body = json!({ "max_age": GROUP_INVITE_AGE, "max_uses": 0 });
        let resp = self.send_coded(Method::POST, url(channel_id), Some(body), &[]).await.map_err(|(e, _)| e)?;
        let bytes = resp.bytes().await.map_err(super::net_err)?;
        serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))
    }
}
