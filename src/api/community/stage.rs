//! Stage channels: starting, retitling and ending a stage (`/stage-instances`) and the voice-state
//! changes that move people between the audience and the speakers
//! (`PATCH /guilds/{g}/voice-states/@me` and `/{user}`). Every request is one user click; the
//! results show through STAGE_INSTANCE_* and VOICE_STATE_UPDATE.

use super::{ApiClient, ApiError, text};
use crate::model::Id;
use reqwest::Method;
use serde_json::{Value, json};

/// A change of someone's stage voice state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageVoice {
    /// My hand up or down (`request_to_speak_timestamp`).
    Hand(bool),
    /// `suppress: false` for me (a moderator joining the speakers) or for another user (the invite).
    Speaker(Option<Id>),
    /// `suppress: true` for me (step down) or another user (move to the audience).
    Audience(Option<Id>),
}

/// The request body of a voice-state change; `now` is the ISO time a raised hand carries.
pub(super) fn voice_body(channel_id: Id, change: &StageVoice, now: &str) -> Value {
    let mut body = match change {
        StageVoice::Hand(true) => json!({ "request_to_speak_timestamp": now }),
        StageVoice::Hand(false) => json!({ "request_to_speak_timestamp": null }),
        StageVoice::Speaker(_) => json!({ "suppress": false }),
        StageVoice::Audience(_) => json!({ "suppress": true }),
    };
    body["channel_id"] = json!(channel_id.to_string());
    body
}

fn stage_error(e: ApiError, code: Option<u64>) -> ApiError {
    match code {
        Some(150006) => text("This stage is already live."),
        Some(150005) => text("This stage is not live."),
        _ => e,
    }
}

impl ApiClient {
    /// `POST /stage-instances {channel_id, topic, privacy_level: 2}`, then I join the speakers
    /// (`suppress: false`), as Discord's Start Stage does for the moderator who clicked it.
    pub async fn stage_start(&self, guild_id: Id, channel_id: Id, topic: &str) -> Result<(), ApiError> {
        let body = json!({ "channel_id": channel_id.to_string(), "topic": topic, "privacy_level": 2 });
        self.send_coded(Method::POST, Self::url(&["stage-instances"]), Some(body), &[]).await.map_err(|(e, code)| stage_error(e, code))?;
        self.stage_voice(guild_id, channel_id, &StageVoice::Speaker(None)).await
    }

    /// `PATCH /stage-instances/{c} {topic}`.
    pub async fn stage_topic(&self, channel_id: Id, topic: &str) -> Result<(), ApiError> {
        let url = Self::url(&["stage-instances", &channel_id.to_string()]);
        self.send_coded(Method::PATCH, url, Some(json!({ "topic": topic })), &[]).await.map(drop).map_err(|(e, code)| stage_error(e, code))
    }

    /// `DELETE /stage-instances/{c}`: the stage ends, the channel stays.
    pub async fn stage_end(&self, channel_id: Id) -> Result<(), ApiError> {
        let url = Self::url(&["stage-instances", &channel_id.to_string()]);
        self.send_coded(Method::DELETE, url, None, &[]).await.map(drop).map_err(|(e, code)| stage_error(e, code))
    }

    /// `PATCH /guilds/{g}/voice-states/@me` or `/{user}` with the change.
    pub async fn stage_voice(&self, guild_id: Id, channel_id: Id, change: &StageVoice) -> Result<(), ApiError> {
        let who = match change {
            StageVoice::Hand(_) | StageVoice::Speaker(None) | StageVoice::Audience(None) => "@me".to_owned(),
            StageVoice::Speaker(Some(u)) | StageVoice::Audience(Some(u)) => u.to_string(),
        };
        let url = Self::url(&["guilds", &guild_id.to_string(), "voice-states", &who]);
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        self.send_coded(Method::PATCH, url, Some(voice_body(channel_id, change, &now)), &[]).await.map(drop).map_err(|(e, code)| stage_error(e, code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_changes_carry_the_channel_and_one_field() {
        let ch = Id(5);
        assert_eq!(voice_body(ch, &StageVoice::Hand(true), "T"), json!({ "channel_id": "5", "request_to_speak_timestamp": "T" }));
        assert_eq!(voice_body(ch, &StageVoice::Hand(false), "T"), json!({ "channel_id": "5", "request_to_speak_timestamp": null }));
        assert_eq!(voice_body(ch, &StageVoice::Speaker(Some(Id(2))), "T"), json!({ "channel_id": "5", "suppress": false }));
        assert_eq!(voice_body(ch, &StageVoice::Audience(None), "T"), json!({ "channel_id": "5", "suppress": true }));
    }
}
