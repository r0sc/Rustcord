//! DM / group DM call REST (VOICE_NOTES §1.4): ringability, ring, stop ringing. Each one is a
//! click (start a call, decline); normal per-route buckets, nothing retried on 4xx.
//!
//! OWNERSHIP: dm-calls engineer.

use super::{ApiClient, ApiError};
use crate::model::Id;
use crate::voice::soundboard::{Sound, parse_list};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

impl ApiClient {
    /// `GET /channels/{id}/call` -> `{ringable}`: may I ring this (non-friend) 1:1 DM.
    pub async fn call_ringable(&self, channel_id: Id) -> Result<bool, ApiError> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Ringable {
            ringable: bool,
        }
        let url = Self::url(&["channels", &channel_id.to_string(), "call"]);
        Ok(self.send_json::<Ringable>(Method::GET, url, None).await?.ringable)
    }

    /// `POST /channels/{id}/call/ring {"recipients": null | [ids]}` (null = everyone).
    pub async fn ring_call(&self, channel_id: Id, recipients: Option<&[Id]>) -> Result<(), ApiError> {
        let url = Self::url(&["channels", &channel_id.to_string(), "call", "ring"]);
        self.send(Method::POST, url, Some(json!({ "recipients": recipients }))).await.map(drop)
    }

    /// `POST /channels/{id}/call/stop-ringing`: `{"recipients": [ids]}`, or `{}` = stop ringing me
    /// (decline).
    pub async fn stop_ringing(&self, channel_id: Id, recipients: Option<&[Id]>) -> Result<(), ApiError> {
        let url = Self::url(&["channels", &channel_id.to_string(), "call", "stop-ringing"]);
        self.send(Method::POST, url, Some(stop_body(recipients))).await.map(drop)
    }
}

impl ApiClient {
    /// `PUT /channels/{c}/voice-status {"status": text | null}`: the status line under a voice
    /// channel's name (null clears it). Needs Set Voice Channel Status while connected there.
    pub async fn set_voice_status(&self, channel_id: Id, status: Option<&str>) -> Result<(), ApiError> {
        let url = Self::url(&["channels", &channel_id.to_string(), "voice-status"]);
        self.send(Method::PUT, url, Some(json!({ "status": status }))).await.map(drop)
    }

    /// `GET /streams/{key}/preview` -> `{url}`: the thumbnail of a live stream (the body is
    /// unconfirmed; a missing `url` is an error). Only keys of the stream forms are asked for.
    pub async fn stream_preview(&self, stream_key: &str) -> Result<String, ApiError> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Preview {
            url: Option<String>,
        }
        if crate::voice::video::stream::parse_stream_key(stream_key).is_none() {
            return Err(ApiError::Decode("not a stream key".into()));
        }
        let url = Self::url(&["streams", stream_key, "preview"]);
        let p = self.send_json::<Preview>(Method::GET, url, None).await?;
        p.url.filter(|u| u.starts_with("https://")).ok_or_else(|| ApiError::Decode("no preview".into()))
    }

    /// `GET /soundboard-default-sounds`: Discord's own sounds.
    pub async fn soundboard_defaults(&self) -> Result<Vec<Sound>, ApiError> {
        let url = Self::url(&["soundboard-default-sounds"]);
        sounds(self.send_json::<Value>(Method::GET, url, None).await?)
    }

    /// `GET /guilds/{g}/soundboard-sounds` -> `{"items": [...]}`.
    pub async fn guild_sounds(&self, guild_id: Id) -> Result<Vec<Sound>, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "soundboard-sounds"]);
        sounds(self.send_json::<Value>(Method::GET, url, None).await?)
    }

    /// `POST /channels/{c}/send-soundboard-sound`: plays a sound for everyone in the call, from one
    /// click. `source_guild_id` is the sound's server when it is not the call's.
    pub async fn send_sound(&self, channel_id: Id, sound_id: Id, source_guild_id: Option<Id>) -> Result<(), ApiError> {
        let url = Self::url(&["channels", &channel_id.to_string(), "send-soundboard-sound"]);
        self.send(Method::POST, url, Some(play_body(sound_id, source_guild_id))).await.map(drop)
    }
}

fn sounds(v: Value) -> Result<Vec<Sound>, ApiError> {
    parse_list(v.to_string().as_bytes()).map_err(ApiError::Decode)
}

fn play_body(sound_id: Id, source_guild_id: Option<Id>) -> Value {
    match source_guild_id {
        Some(g) => json!({ "sound_id": sound_id, "source_guild_id": g }),
        None => json!({ "sound_id": sound_id }),
    }
}

fn stop_body(recipients: Option<&[Id]>) -> Value {
    match recipients {
        Some(r) => json!({ "recipients": r }),
        None => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies() {
        assert_eq!(json!({ "recipients": None::<&[Id]> }), json!({"recipients": null}));
        assert_eq!(json!({ "recipients": Some(&[Id(5)][..]) }), json!({"recipients": ["5"]}));
        assert_eq!(stop_body(None), json!({}));
        assert_eq!(stop_body(Some(&[Id(5)])), json!({"recipients": ["5"]}));
        assert_eq!(play_body(Id(3), None), json!({"sound_id": "3"}));
        assert_eq!(play_body(Id(3), Some(Id(9))), json!({"sound_id": "3", "source_guild_id": "9"}));
        assert_eq!(sounds(json!({"items": [{"sound_id": "3", "name": "x"}]})).unwrap().len(), 1);
        assert!(matches!(sounds(json!({"message": "nope"})), Err(ApiError::Decode(_))));
    }
}
