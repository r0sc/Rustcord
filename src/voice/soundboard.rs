//! The soundboard (docs/VOICE_NOTES.md §1.4 line on `send-soundboard-sound`). Discord does not
//! mix sounds into the voice stream: whoever plays one sends `POST /channels/{c}/send-soundboard-sound`,
//! and every client in the call gets `VOICE_CHANNEL_EFFECT_SEND {sound_id, sound_volume}`, fetches
//! the file from the CDN and plays it itself. This file holds the pieces without a window:
//! the incoming effect event (parsed from the raw dispatch, `observe`), the soundboard volume,
//! and fetching, decoding and resampling a sound for the mixer (`load`). Hearing a sound is the
//! incoming effect; playing one is the user's click only (the picker).
//! The model of "every client plays it locally" is from the public docs and has not been
//! confirmed against a live call (VOICE_NOTES marks it UNCONFIRMED).

use crate::model::Id;
use serde::Deserialize;
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Soundboard sounds are at most 512 KB on Discord; twice that is read.
const MAX_BYTES: u64 = 1 << 20;
/// Decoded sounds kept for replays (each at most 10 s of 48 kHz stereo).
const CACHE: usize = 8;
const CDN_SOUNDS: &str = "https://cdn.discordapp.com/soundboard-sounds";

/// `VOICE_CHANNEL_EFFECT_SEND` with a sound (the emoji reactions of the same event are not played).
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub channel_id: Id,
    pub user_id: Id,
    pub sound_id: Id,
    /// `sound_volume`, 0.0..=1.0.
    pub volume: f32,
}

/// What a raw dispatch meant for the soundboard.
#[derive(Debug, PartialEq)]
pub enum Observed {
    Nothing,
    /// Somebody played a sound in a call.
    Effect(Effect),
}

/// Looks at a gateway dispatch `t` (raw bytes of its `d`) for a sound effect. Nothing is
/// consumed: the normal handling of the event goes on.
pub fn observe(t: &str, bytes: &[u8]) -> Observed {
    if t != "VOICE_CHANNEL_EFFECT_SEND" {
        return Observed::Nothing;
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Played {
        channel_id: Id,
        user_id: Id,
        sound_id: Option<Id>,
        sound_volume: Option<f64>,
    }
    match serde_json::from_slice::<Played>(bytes) {
        Ok(Played { channel_id, user_id, sound_id: Some(sound_id), sound_volume }) if !channel_id.is_zero() && !sound_id.is_zero() => {
            Observed::Effect(Effect { channel_id, user_id, sound_id, volume: sound_volume.map_or(1.0, |v| v.clamp(0.0, 1.0) as f32) })
        }
        _ => Observed::Nothing,
    }
}

// ----- the soundboard volume

/// Settings > Voice & video > Soundboard volume, percent (0 mutes sounds).
static VOLUME: AtomicU16 = AtomicU16::new(100);

pub fn set_volume(percent: u16) {
    VOLUME.store(percent.min(100), Relaxed);
}

/// The gain for an incoming sound: the user's soundboard volume times the sound's own volume.
pub fn gain(effect_volume: f32) -> f32 {
    f32::from(VOLUME.load(Relaxed)) / 100.0 * effect_volume.clamp(0.0, 1.0)
}

// ----- fetching and decoding

/// 48 kHz stereo, interleaved: what the mixer takes.
fn to_mix_format(p: &crate::sounds::file::Pcm) -> Arc<[f32]> {
    let frames = p.samples.len() / p.channels;
    if frames == 0 {
        return Arc::from([]);
    }
    let out_frames = (frames as u64 * 48_000 / u64::from(p.rate)) as usize;
    let step = f64::from(p.rate) / 48_000.0;
    let at = |frame: usize, ch: usize| p.samples[frame.min(frames - 1) * p.channels + ch.min(p.channels - 1)];
    let mut out = Vec::with_capacity(out_frames * 2);
    for i in 0..out_frames {
        let (pos, base) = (i as f64 * step, (i as f64 * step) as usize);
        let frac = (pos - base as f64) as f32;
        for ch in 0..2 {
            out.push(at(base, ch) * (1.0 - frac) + at(base + 1, ch) * frac);
        }
    }
    out.into()
}

/// The decoded sound of `bytes` for the mixer: 48 kHz stereo, at most 10 s.
pub fn prepare(bytes: &[u8]) -> Result<Arc<[f32]>, String> {
    let pcm = crate::sounds::file::decode(bytes).map_err(|_| "This sound can't be played.".to_owned())?;
    let out = to_mix_format(&pcm);
    if out.is_empty() { Err("This sound is empty.".into()) } else { Ok(out) }
}

static CACHED: Mutex<Vec<(Id, Arc<[f32]>)>> = Mutex::new(Vec::new());

/// Fetches (the CDN, no token) and decodes the sound `id`; a replay comes from the cache.
pub async fn load(id: Id) -> Result<Arc<[f32]>, String> {
    let hit = |id| CACHED.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(i, _)| *i == id).map(|(_, p)| p.clone());
    if let Some(p) = hit(id) {
        return Ok(p);
    }
    let bytes = crate::media::net::fetch_all(format!("{CDN_SOUNDS}/{id}"), MAX_BYTES).await?;
    let pcm = tokio::task::spawn_blocking(move || prepare(&bytes)).await.map_err(|e| e.to_string())??;
    let mut c = CACHED.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() >= CACHE {
        c.remove(0);
    }
    c.push((id, pcm.clone()));
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::file::Pcm;

    #[test]
    fn effects_with_a_sound_are_heard_and_emoji_effects_are_not() {
        let got = observe("VOICE_CHANNEL_EFFECT_SEND", br#"{"channel_id":"5","guild_id":"1","user_id":"9","sound_id":"3","sound_volume":0.5}"#);
        assert_eq!(got, Observed::Effect(Effect { channel_id: Id(5), user_id: Id(9), sound_id: Id(3), volume: 0.5 }));
        // A default sound's id may be a number, and the volume may be missing.
        let got = observe("VOICE_CHANNEL_EFFECT_SEND", br#"{"channel_id":"5","user_id":"9","sound_id":2}"#);
        assert_eq!(got, Observed::Effect(Effect { channel_id: Id(5), user_id: Id(9), sound_id: Id(2), volume: 1.0 }));
        assert_eq!(observe("VOICE_CHANNEL_EFFECT_SEND", br#"{"channel_id":"5","user_id":"9","emoji":{"name":"x"},"animation_type":0}"#), Observed::Nothing);
        assert_eq!(observe("VOICE_CHANNEL_EFFECT_SEND", b"not json"), Observed::Nothing);
    }

    #[test]
    fn volume_scales_and_zero_mutes() {
        set_volume(50);
        assert!((gain(1.0) - 0.5).abs() < 1e-6 && (gain(0.5) - 0.25).abs() < 1e-6);
        set_volume(0);
        assert_eq!(gain(1.0), 0.0);
        set_volume(500);
        assert_eq!(gain(2.0), 1.0, "capped at 100 % of the sound's own volume");
        set_volume(100);
    }

    #[test]
    fn sounds_are_resampled_to_48k_stereo() {
        // 24 kHz mono: twice as many frames, both channels equal, the new ones interpolated.
        let mono = Pcm { rate: 24_000, channels: 1, samples: vec![0.0, 1.0, 0.0, 1.0] };
        let out = to_mix_format(&mono);
        assert_eq!(out.len(), 4 * 2 * 2);
        assert!(out.chunks(2).all(|f| f[0] == f[1]));
        assert!((out[2] - 0.5).abs() < 1e-6, "halfway between the first two");
        // Stereo at 48 kHz is unchanged.
        let st = Pcm { rate: 48_000, channels: 2, samples: vec![0.25, -0.25, 0.5, -0.5] };
        assert_eq!(&*to_mix_format(&st), &[0.25, -0.25, 0.5, -0.5]);
    }

    #[test]
    fn a_wave_file_prepares_and_garbage_does_not() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(24_000u32.to_le_bytes());
        wav.extend(48_000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(8u32.to_le_bytes());
        wav.extend([0, 0x40, 0, 0x40, 0, 0x40, 0, 0x40]);
        let pcm = prepare(&wav).unwrap();
        assert_eq!(pcm.len(), 4 * 2 * 2);
        assert!(pcm.iter().all(|s| (s - 0.5).abs() < 1e-6));
        assert!(prepare(b"not a sound").is_err());
    }
}
