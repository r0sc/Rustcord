//! Server settings > Soundboard: the writes (`POST /guilds/{g}/soundboard-sounds`, `PATCH` and
//! `DELETE .../{id}`; Create or Manage Expressions) and the rules a sound file must pass before it
//! is sent: MP3 or Ogg, at most 512 KB and about 5 seconds. Reading the list and following the
//! gateway's `GUILD_SOUNDBOARD_SOUND_*` events is `voice::soundboard` (the picker's store); the
//! page reads that store, so nothing here keeps a list. UNCONFIRMED against a live server: the
//! request bodies follow the public docs (`sound` as a data URI, `volume` 0.0-1.0, `emoji_name`).

use super::{ApiClient, ApiError, local};
use crate::model::Id;
use base64::Engine as _;
use reqwest::Method;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// Biggest sound file Discord takes.
pub const MAX_SOUND_BYTES: u64 = 512 * 1024;
/// Longest sound, in seconds (Discord says 5.2).
pub const MAX_SOUND_SECS: f32 = 5.2;

/// Sound slots by boost level; `MORE_SOUNDBOARD` gives 96 instead of the level's amount.
pub fn soundboard_slots(premium_tier: u8, features: &[String]) -> usize {
    if features.iter().any(|f| f == "MORE_SOUNDBOARD") { 96 } else { [8, 24, 36, 48][usize::from(premium_tier.min(3))] }
}

/// Why a sound's name is not acceptable, if it is not: 2-32 characters.
pub fn sound_name_problem(name: &str) -> Option<&'static str> {
    (!(2..=32).contains(&name.trim().chars().count())).then_some("The name has 2-32 characters.")
}

/// The file as it would be sent: its MIME type and its length in seconds, or why it can't be.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundFile {
    pub mime: &'static str,
    pub secs: f32,
    pub bytes: u64,
}

/// Checks `bytes` (a whole file): MP3 or Ogg by content, readable, within the limits.
pub fn check_sound(bytes: &[u8]) -> Result<SoundFile, String> {
    let len = bytes.len() as u64;
    if len > MAX_SOUND_BYTES {
        return Err("Sounds are at most 512 KB.".into());
    }
    let mime = if bytes.starts_with(b"OggS") {
        "audio/ogg"
    } else if bytes.starts_with(b"ID3") || bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0 {
        "audio/mpeg"
    } else {
        return Err("Sounds are MP3 or Ogg files.".into());
    };
    let pcm = crate::sounds::file::decode(bytes).map_err(|_| "Rustcord can't read that sound.".to_owned())?;
    let secs = pcm.samples.len() as f32 / (pcm.channels.max(1) as f32 * pcm.rate.max(1) as f32);
    match length_problem(secs) {
        Some(why) => Err(why),
        None => Ok(SoundFile { mime, secs, bytes: len }),
    }
}

/// Why a sound of `secs` seconds can't be used, if it can't.
fn length_problem(secs: f32) -> Option<String> {
    if secs <= 0.0 {
        return Some("That sound is empty.".into());
    }
    (secs > MAX_SOUND_SECS).then(|| format!("Sounds are at most {MAX_SOUND_SECS} seconds; this one is longer."))
}

/// Reads the picked file (nothing else) and checks it.
pub fn read_sound(path: &Path) -> Result<(Vec<u8>, SoundFile), String> {
    // Refuse a huge file before reading it.
    if std::fs::metadata(path).map_err(|_| "Rustcord couldn't read that file.".to_owned())?.len() > MAX_SOUND_BYTES {
        return Err("Sounds are at most 512 KB.".into());
    }
    let bytes = std::fs::read(path).map_err(|_| "Rustcord couldn't read that file.".to_owned())?;
    let info = check_sound(&bytes)?;
    Ok((bytes, info))
}

/// Sets both emoji fields: a unicode emoji, or nulls to clear it.
fn emoji_field(body: &mut Map<String, Value>, emoji: Option<&str>) {
    body.insert("emoji_id".into(), Value::Null);
    body.insert("emoji_name".into(), emoji.map(str::trim).filter(|e| !e.is_empty()).map_or(Value::Null, |e| json!(e)));
}

impl ApiClient {
    /// `POST /guilds/{g}/soundboard-sounds {"name","sound","volume","emoji_name"}`.
    pub async fn upload_sound(&self, guild_id: Id, name: &str, path: PathBuf, volume: f32, emoji: Option<&str>) -> Result<(), ApiError> {
        if let Some(why) = sound_name_problem(name) {
            return Err(local(why));
        }
        let read = tokio::task::spawn_blocking(move || read_sound(&path)).await.map_err(|_| local("Reading the sound failed."))?;
        let (bytes, info) = read.map_err(|e| local(&e))?;
        let uri = format!("data:{};base64,{}", info.mime, base64::engine::general_purpose::STANDARD.encode(bytes));
        let mut body = Map::from_iter([("name".to_owned(), json!(name.trim())), ("sound".to_owned(), json!(uri)), ("volume".to_owned(), json!(volume.clamp(0.0, 1.0)))]);
        if let Some(e) = emoji.map(str::trim).filter(|e| !e.is_empty()) {
            body.insert("emoji_name".into(), json!(e));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "soundboard-sounds"]);
        self.send_admin(Method::POST, url, Some(Value::Object(body)), &[]).await.map(drop)
    }

    /// `PATCH /guilds/{g}/soundboard-sounds/{id} {"name","volume"}`; the emoji fields go only when
    /// `emoji` is `Some` (`Some(None)` clears it), so a custom emoji survives a rename.
    pub async fn update_sound(&self, guild_id: Id, sound_id: Id, name: &str, volume: f32, emoji: Option<Option<&str>>) -> Result<(), ApiError> {
        if let Some(why) = sound_name_problem(name) {
            return Err(local(why));
        }
        let mut body = Map::from_iter([("name".to_owned(), json!(name.trim())), ("volume".to_owned(), json!(volume.clamp(0.0, 1.0)))]);
        if let Some(e) = emoji {
            emoji_field(&mut body, e);
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "soundboard-sounds", &sound_id.to_string()]);
        self.send_admin(Method::PATCH, url, Some(Value::Object(body)), &[]).await.map(drop)
    }

    /// `DELETE /guilds/{g}/soundboard-sounds/{id}`.
    pub async fn delete_sound(&self, guild_id: Id, sound_id: Id) -> Result<(), ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "soundboard-sounds", &sound_id.to_string()]);
        self.send_admin(Method::DELETE, url, None, &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_the_boost_level() {
        assert_eq!([0, 1, 2, 3, 9].map(|t| soundboard_slots(t, &[])), [8, 24, 36, 48, 48]);
        assert_eq!(soundboard_slots(0, &["MORE_SOUNDBOARD".to_owned()]), 96);
        assert_eq!(soundboard_slots(1, &["COMMUNITY".to_owned()]), 24);
    }

    #[test]
    fn names_have_2_to_32_characters() {
        assert_eq!(sound_name_problem("quack"), None);
        assert!(sound_name_problem("x").is_some() && sound_name_problem("  ").is_some() && sound_name_problem(&"x".repeat(33)).is_some());
        assert_eq!(sound_name_problem(&"x".repeat(32)), None);
    }

    /// A minimal PCM WAV is not an accepted type, so these test the gate in front of the decoder.
    #[test]
    fn only_mp3_and_ogg_files_pass_and_only_small_ones() {
        assert_eq!(check_sound(b"RIFF....WAVE").unwrap_err(), "Sounds are MP3 or Ogg files.");
        assert_eq!(check_sound(b"plain text").unwrap_err(), "Sounds are MP3 or Ogg files.");
        assert_eq!(check_sound(&vec![0u8; 512 * 1024 + 1]).unwrap_err(), "Sounds are at most 512 KB.");
        assert_eq!(check_sound(b"OggS-not-really-ogg").unwrap_err(), "Rustcord can't read that sound.");
        assert_eq!(check_sound(b"ID3\x04").unwrap_err(), "Rustcord can't read that sound.");
    }

    #[test]
    fn the_length_limit_is_five_point_two_seconds() {
        assert_eq!((length_problem(5.2), length_problem(0.3)), (None, None));
        assert!(length_problem(5.21).is_some() && length_problem(0.0).is_some());
    }

    #[test]
    fn a_missing_file_is_refused_with_a_reason() {
        assert!(read_sound(&std::env::temp_dir().join("rc-missing-sound.mp3")).is_err());
        let p = std::env::temp_dir().join("rc-not-a-sound.txt");
        std::fs::write(&p, b"hello").unwrap();
        assert!(read_sound(&p).unwrap_err().contains("MP3 or Ogg"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn the_emoji_is_cleared_with_nulls() {
        let mut b = Map::new();
        emoji_field(&mut b, None);
        assert_eq!((&b["emoji_id"], &b["emoji_name"]), (&Value::Null, &Value::Null));
        emoji_field(&mut b, Some(" 🔊 "));
        assert_eq!(b["emoji_name"], json!("🔊"));
    }
}
