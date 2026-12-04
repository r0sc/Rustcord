//! The soundboard (docs/VOICE_NOTES.md §1.4 line on `send-soundboard-sound`). Discord does not
//! mix sounds into the voice stream: whoever plays one sends `POST /channels/{c}/send-soundboard-sound`,
//! and every client in the call gets `VOICE_CHANNEL_EFFECT_SEND {sound_id, sound_volume}`, fetches
//! the file from the CDN and plays it itself. This file holds the pieces without a window:
//! the sound objects and the events (parsed from the raw dispatch, `observe`), the store of the
//! sounds the picker lists (default sounds, each server's), the rules for who may play which
//! sound (`blocked`, and `route` with FakeNitro), the per-sound cooldown, and fetching, decoding and
//! resampling a sound for the mixer (`load`). Playing a sound is the user's click only; hearing one is the incoming effect.
//! The model of "every client plays it locally" is from the public docs and has not been
//! confirmed against a live call (VOICE_NOTES marks it UNCONFIRMED).

use crate::model::Id;
use crate::model::perm;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A sound can be played again this long after it was (the picker greys it out meanwhile). This
/// is Rustcord's own guard: Discord's per-sound cooldown is not documented, and a 429 from the
/// server is reported like any other failure.
pub const COOLDOWN: Duration = Duration::from_secs(5);
/// Soundboard sounds are at most 512 KB on Discord; twice that is read.
const MAX_BYTES: u64 = 1 << 20;
/// Decoded sounds kept for replays (each at most 10 s of 48 kHz stereo).
const CACHE: usize = 8;
const CDN_SOUNDS: &str = "https://cdn.discordapp.com/soundboard-sounds";

#[derive(Clone, Debug, PartialEq)]
pub struct SoundEmoji {
    /// A custom emoji; else `name` is a unicode emoji.
    pub id: Option<Id>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub id: Id,
    pub name: String,
    /// The sound's own volume, 0.0..=1.0.
    pub volume: f32,
    pub emoji: Option<SoundEmoji>,
    /// The server it belongs to; None = one of Discord's default sounds.
    pub guild_id: Option<Id>,
    /// False when the server lost the boost level that unlocked its slot.
    pub available: bool,
}

#[derive(Deserialize)]
#[serde(default)]
struct Wire {
    sound_id: Id,
    name: String,
    volume: f64,
    emoji_id: Option<Id>,
    emoji_name: Option<String>,
    guild_id: Option<Id>,
    available: bool,
}

impl Default for Wire {
    fn default() -> Self {
        Self { sound_id: Id(0), name: String::new(), volume: 1.0, emoji_id: None, emoji_name: None, guild_id: None, available: true }
    }
}

impl From<Wire> for Sound {
    fn from(w: Wire) -> Self {
        let emoji = (w.emoji_id.is_some_and(|i| !i.is_zero()) || w.emoji_name.as_deref().is_some_and(|n| !n.is_empty()))
            .then(|| SoundEmoji { id: w.emoji_id.filter(|i| !i.is_zero()), name: w.emoji_name.filter(|n| !n.is_empty()) });
        Sound { id: w.sound_id, name: w.name, volume: w.volume.clamp(0.0, 1.0) as f32, emoji, guild_id: w.guild_id.filter(|g| !g.is_zero()), available: w.available }
    }
}

fn sounds_of(list: Vec<Wire>) -> Vec<Sound> {
    list.into_iter().map(Sound::from).filter(|s| !s.id.is_zero()).collect()
}

/// A list of sound objects (an array, or `{"items": [...]}` as the guild endpoint answers); a
/// sound without an id is left out.
pub fn parse_list(bytes: &[u8]) -> Result<Vec<Sound>, String> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum List {
        Plain(Vec<Wire>),
        Items { items: Vec<Wire> },
    }
    match serde_json::from_slice::<List>(bytes).map_err(|e| e.to_string())? {
        List::Plain(l) | List::Items { items: l } => Ok(sounds_of(l)),
    }
}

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
    /// The store of sounds changed (the UI redraws).
    Changed,
}

/// Looks at a gateway dispatch `t` (raw bytes of its `d`): sound effects, and the events that
/// keep the store current: `SOUNDBOARD_SOUNDS` (op 31's answer), `GUILD_SOUNDBOARD_SOUNDS_UPDATE`,
/// `GUILD_SOUNDBOARD_SOUND_CREATE` / `_UPDATE` / `_DELETE`, and a `GUILD_CREATE`'s
/// `soundboard_sounds`. Nothing is consumed: the normal handling of the event goes on.
pub fn observe(t: &str, bytes: &[u8]) -> Observed {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Played {
        channel_id: Id,
        user_id: Id,
        sound_id: Option<Id>,
        sound_volume: Option<f64>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Bulk {
        guild_id: Id,
        id: Id,
        soundboard_sounds: Option<Vec<Wire>>,
        sound_id: Id,
    }
    let changed = |c| if c { Observed::Changed } else { Observed::Nothing };
    match t {
        "VOICE_CHANNEL_EFFECT_SEND" => match serde_json::from_slice::<Played>(bytes) {
            Ok(Played { channel_id, user_id, sound_id: Some(sound_id), sound_volume }) if !channel_id.is_zero() && !sound_id.is_zero() => {
                Observed::Effect(Effect { channel_id, user_id, sound_id, volume: sound_volume.map_or(1.0, |v| v.clamp(0.0, 1.0) as f32) })
            }
            _ => Observed::Nothing,
        },
        "SOUNDBOARD_SOUNDS" | "GUILD_SOUNDBOARD_SOUNDS_UPDATE" => match serde_json::from_slice::<Bulk>(bytes) {
            Ok(Bulk { guild_id, soundboard_sounds: Some(list), .. }) if !guild_id.is_zero() => changed(store(|s| s.set_guild(guild_id, sounds_of(list)))),
            _ => Observed::Nothing,
        },
        // A big payload: only one that names the field is parsed for it.
        "GUILD_CREATE" if memmem(bytes, b"\"soundboard_sounds\"") => match serde_json::from_slice::<Bulk>(bytes) {
            Ok(Bulk { id, soundboard_sounds: Some(list), .. }) if !id.is_zero() => changed(store(|s| s.set_guild(id, sounds_of(list)))),
            _ => Observed::Nothing,
        },
        "GUILD_SOUNDBOARD_SOUND_CREATE" | "GUILD_SOUNDBOARD_SOUND_UPDATE" => match serde_json::from_slice::<Wire>(bytes) {
            Ok(w) if w.guild_id.is_some_and(|g| !g.is_zero()) && !w.sound_id.is_zero() => changed(store(|s| s.upsert(w.into()))),
            _ => Observed::Nothing,
        },
        "GUILD_SOUNDBOARD_SOUND_DELETE" => match serde_json::from_slice::<Bulk>(bytes) {
            Ok(b) if !b.guild_id.is_zero() => changed(store(|s| s.remove(b.guild_id, b.sound_id))),
            _ => Observed::Nothing,
        },
        _ => Observed::Nothing,
    }
}

fn memmem(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

// ----- the store the picker reads

/// A request for sounds: Discord's defaults, or one server's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Defaults,
    Guild(Id),
}

#[derive(Default)]
pub struct Store {
    pub defaults: Vec<Sound>,
    pub guilds: HashMap<Id, Vec<Sound>>,
    /// Asked for (or answered); a failed one stays in until Try again clears the set.
    pub requested: HashSet<Source>,
    /// The last failure of each source, for its group's empty state.
    pub errors: HashMap<Source, String>,
}

impl Store {
    /// Whether the UI should send the request for `src`; marks it as asked.
    pub fn want(&mut self, src: Source) -> bool {
        let known = match src {
            Source::Defaults => !self.defaults.is_empty(),
            Source::Guild(g) => self.guilds.contains_key(&g),
        };
        !known && self.requested.insert(src)
    }

    fn set_guild(&mut self, guild: Id, mut list: Vec<Sound>) -> bool {
        for s in &mut list {
            s.guild_id = Some(guild);
        }
        self.requested.insert(Source::Guild(guild));
        self.guilds.insert(guild, list.clone()) != Some(list)
    }

    fn upsert(&mut self, sound: Sound) -> bool {
        let Some(g) = sound.guild_id else { return false };
        let list = self.guilds.entry(g).or_default();
        match list.iter_mut().find(|s| s.id == sound.id) {
            Some(s) if *s == sound => false,
            Some(s) => {
                *s = sound;
                true
            }
            None => {
                list.push(sound);
                true
            }
        }
    }

    fn remove(&mut self, guild: Id, sound: Id) -> bool {
        self.guilds.get_mut(&guild).is_some_and(|l| {
            let n = l.len();
            l.retain(|s| s.id != sound);
            l.len() != n
        })
    }

    /// The answer to a request for `src`.
    pub fn answered(&mut self, src: Source, result: Result<Vec<Sound>, String>) {
        match (src, result) {
            (Source::Defaults, Ok(list)) => {
                self.defaults = list;
                self.errors.remove(&src);
            }
            (Source::Guild(g), Ok(list)) => {
                self.set_guild(g, list);
                self.errors.remove(&src);
            }
            // Stays "asked": only the user's Try again (`requested.clear()`) sends it once more.
            (_, Err(e)) => _ = self.errors.insert(src, e),
        }
    }
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// Runs `f` on the store (a short lock; never call out of it).
pub fn store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    f(STORE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Store::default))
}

/// A logout forgets the sounds of the account.
pub fn forget() {
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ----- who may play what

/// Why a sound can't be played now, in the words for its tooltip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    Muted,
    NoPermission,
    NeedsNitro,
    NoExternal,
    Unavailable,
    /// FakeNitro plays a sound through my microphone, which a self-mute keeps closed.
    SelfMuted,
}

impl Blocked {
    pub fn text(self) -> &'static str {
        match self {
            Blocked::Muted => "You can't play sounds while deafened or muted by a moderator.",
            Blocked::NoPermission => "You need the Speak and Use Soundboard permissions here.",
            Blocked::NeedsNitro => "Sounds from other servers need Nitro.",
            Blocked::NoExternal => "You don't have permission to use sounds from other servers here.",
            Blocked::Unavailable => "This server no longer has the boost level for this sound.",
            Blocked::SelfMuted => "Unmute to play sounds from other servers.",
        }
    }
}

/// Where I am playing: the call's server (None = a DM or group call), my permissions in the
/// channel (ignored in a DM call), my account's `premium_type`, and whether I am deafened or
/// muted or suppressed by a moderator (a self-mute does not stop a sound: Discord allows it), and
/// whether I muted myself (it does stop one FakeNitro plays through the microphone).
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub guild_id: Option<Id>,
    pub permissions: u64,
    pub premium_type: u8,
    pub silenced: bool,
    pub self_muted: bool,
}

/// Discord's `premium_type` of full Nitro (1 is Classic, 3 is Basic: neither unlocks other servers' sounds).
pub const NITRO: u8 = 2;

/// May I play `sound` here? Deafened or muted by a moderator: no. In a server the Speak and Use
/// Soundboard permissions are needed for every sound. A sound of another server (or any server's in a DM call) needs Nitro
/// (the real `premium_type`), and in a server also Use External Sounds. Discord's own default
/// sounds are for everyone.
pub fn blocked(sound: &Sound, at: Place) -> Option<Blocked> {
    if at.silenced {
        return Some(Blocked::Muted);
    }
    if at.guild_id.is_some() && at.permissions & (perm::USE_SOUNDBOARD | perm::SPEAK) != (perm::USE_SOUNDBOARD | perm::SPEAK) {
        return Some(Blocked::NoPermission);
    }
    if !sound.available {
        return Some(Blocked::Unavailable);
    }
    if sound.guild_id.is_some() && sound.guild_id != at.guild_id {
        if at.premium_type != NITRO {
            return Some(Blocked::NeedsNitro);
        }
        if at.guild_id.is_some() && at.permissions & perm::USE_EXTERNAL_SOUNDS == 0 {
            return Some(Blocked::NoExternal);
        }
    }
    None
}

/// How a sound I may play reaches the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// `send-soundboard-sound`: every client plays it.
    Api,
    /// FakeNitro: mixed into my microphone, so the others hear it as my voice.
    Mic,
}

/// `blocked`, with FakeNitro (`fake`) turning the Nitro wall into the microphone: only that
/// one. The server's permissions still hold, and the microphone must be open (not self-muted).
pub fn route(sound: &Sound, at: Place, fake: bool) -> Result<Route, Blocked> {
    match blocked(sound, at) {
        None => Ok(Route::Api),
        Some(Blocked::NeedsNitro) if fake => {
            if at.guild_id.is_some() && at.permissions & perm::USE_EXTERNAL_SOUNDS == 0 {
                Err(Blocked::NoExternal)
            } else if at.self_muted {
                Err(Blocked::SelfMuted)
            } else {
                Ok(Route::Mic)
            }
        }
        Some(b) => Err(b),
    }
}

/// Time left before `last` may be played again.
pub fn cooldown_left(last: Instant, now: Instant) -> Option<Duration> {
    COOLDOWN.checked_sub(now.saturating_duration_since(last)).filter(|d| !d.is_zero())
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

    /// The store is one global: tests that touch it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn sound_lists_parse_from_both_shapes_and_default_sounds_have_no_server() {
        let a = parse_list(br#"[{"sound_id":"1","name":"quack","volume":1.0,"emoji_name":"x","emoji_id":null,"available":true},{"name":"no id"}]"#).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].id, a[0].name.as_str(), a[0].guild_id, a[0].volume), (Id(1), "quack", None, 1.0));
        assert_eq!(a[0].emoji, Some(SoundEmoji { id: None, name: Some("x".into()) }));
        let b = parse_list(br#"{"items":[{"sound_id":5,"name":"x","volume":2.5,"emoji_id":"9","guild_id":"7","available":false}]}"#).unwrap();
        assert_eq!((b[0].id, b[0].guild_id, b[0].volume, b[0].available), (Id(5), Some(Id(7)), 1.0, false));
        assert_eq!(b[0].emoji.as_ref().and_then(|e| e.id), Some(Id(9)));
        assert!(parse_list(b"{}").is_err() && parse_list(b"[]").unwrap().is_empty());
    }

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
    fn the_store_follows_the_gateway_events() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        forget();
        let g = br#"{"guild_id":"77","soundboard_sounds":[{"sound_id":"1","name":"a","guild_id":"77","volume":1}]}"#;
        assert_eq!(observe("SOUNDBOARD_SOUNDS", g), Observed::Changed);
        assert_eq!(observe("SOUNDBOARD_SOUNDS", g), Observed::Nothing, "the same list changes nothing");
        assert_eq!(observe("GUILD_SOUNDBOARD_SOUND_CREATE", br#"{"sound_id":"2","name":"b","guild_id":"77"}"#), Observed::Changed);
        assert_eq!(observe("GUILD_SOUNDBOARD_SOUND_UPDATE", br#"{"sound_id":"2","name":"bee","guild_id":"77"}"#), Observed::Changed);
        let names = || store(|s| s.guilds[&Id(77)].iter().map(|x| x.name.clone()).collect::<Vec<_>>());
        assert_eq!(names(), ["a", "bee"]);
        assert_eq!(observe("GUILD_SOUNDBOARD_SOUND_DELETE", br#"{"sound_id":"1","guild_id":"77"}"#), Observed::Changed);
        assert_eq!(names(), ["bee"]);
        // A guild's own payload; another without the field is not parsed.
        assert_eq!(observe("GUILD_CREATE", br#"{"id":"88","name":"n","soundboard_sounds":[{"sound_id":"4","name":"c"}]}"#), Observed::Changed);
        assert_eq!(store(|s| s.guilds[&Id(88)][0].guild_id), Some(Id(88)));
        assert_eq!(observe("GUILD_CREATE", br#"{"id":"89","name":"n"}"#), Observed::Nothing);
        assert!(!store(|s| s.want(Source::Guild(Id(88)))), "known: no request");
        assert!(store(|s| s.want(Source::Guild(Id(90)))) && !store(|s| s.want(Source::Guild(Id(90)))), "asked once");
        store(|s| s.answered(Source::Guild(Id(90)), Err("x".into())));
        assert!(!store(|s| s.want(Source::Guild(Id(90)))), "a failed request is not sent on its own");
        store(|s| s.requested.clear());
        assert!(store(|s| s.want(Source::Guild(Id(90)))), "Try again sends it once more");
        // One source's failure survives another's success.
        store(|s| s.answered(Source::Guild(Id(90)), Err("x".into())));
        store(|s| s.answered(Source::Defaults, Ok(Vec::new())));
        assert!(store(|s| s.errors.contains_key(&Source::Guild(Id(90))) && !s.errors.contains_key(&Source::Defaults)));
        forget();
    }

    fn sound(guild: Option<u64>) -> Sound {
        Sound { id: Id(1), name: "s".into(), volume: 1.0, emoji: None, guild_id: guild.map(Id), available: true }
    }

    #[test]
    fn who_may_play_which_sound() {
        let all = perm::USE_SOUNDBOARD | perm::USE_EXTERNAL_SOUNDS | perm::SPEAK;
        let own = perm::USE_SOUNDBOARD | perm::SPEAK;
        let at = |g: Option<u64>, permissions, premium_type| Place { guild_id: g.map(Id), permissions, premium_type, silenced: false, self_muted: false };
        // Own server and default sounds: the permission.
        assert_eq!(blocked(&sound(Some(1)), at(Some(1), own, 0)), None);
        assert_eq!(blocked(&sound(None), at(Some(1), own, 0)), None);
        assert_eq!(blocked(&sound(None), at(Some(1), 0, 2)), Some(Blocked::NoPermission));
        // Another server: Nitro, and Use External Sounds in a server.
        assert_eq!(blocked(&sound(Some(2)), at(Some(1), all, 0)), Some(Blocked::NeedsNitro));
        assert_eq!(blocked(&sound(Some(2)), at(Some(1), own, 2)), Some(Blocked::NoExternal));
        assert_eq!(blocked(&sound(Some(2)), at(Some(1), all, 1)), Some(Blocked::NeedsNitro), "Nitro Classic does not count");
        assert_eq!(blocked(&sound(Some(2)), at(Some(1), all, 3)), Some(Blocked::NeedsNitro), "nor does Nitro Basic");
        assert_eq!(blocked(&sound(Some(2)), at(Some(1), all, 2)), None);
        assert_eq!(blocked(&sound(None), at(Some(1), perm::USE_SOUNDBOARD, 2)), Some(Blocked::NoPermission), "Speak is needed too");
        // A DM call has no permissions; defaults are free, other servers' sounds need Nitro.
        assert_eq!(blocked(&sound(None), at(None, 0, 0)), None);
        assert_eq!(blocked(&sound(Some(2)), at(None, 0, 0)), Some(Blocked::NeedsNitro));
        assert_eq!(blocked(&sound(Some(2)), at(None, 0, 2)), None);
        // Muted, and a sound whose server lost its slot.
        assert_eq!(blocked(&sound(None), Place { silenced: true, ..at(None, 0, 2) }), Some(Blocked::Muted));
        assert_eq!(blocked(&Sound { available: false, ..sound(Some(1)) }, at(Some(1), all, 2)), Some(Blocked::Unavailable));
    }

    #[test]
    fn fake_nitro_moves_only_the_nitro_wall_to_the_microphone() {
        let all = perm::USE_SOUNDBOARD | perm::USE_EXTERNAL_SOUNDS | perm::SPEAK;
        let own = perm::USE_SOUNDBOARD | perm::SPEAK;
        let at = |g: Option<u64>, permissions, premium_type| Place { guild_id: g.map(Id), permissions, premium_type, silenced: false, self_muted: false };
        // Another server's sound without Nitro: the microphone; with Nitro or the plugin off, as before.
        assert_eq!(route(&sound(Some(2)), at(Some(1), all, 0), true), Ok(Route::Mic));
        assert_eq!(route(&sound(Some(2)), at(None, 0, 0), true), Ok(Route::Mic), "a DM call has no permissions");
        assert_eq!(route(&sound(Some(2)), at(Some(1), all, 0), false), Err(Blocked::NeedsNitro));
        assert_eq!(route(&sound(Some(2)), at(Some(1), all, 2), true), Ok(Route::Api));
        // Own server and default sounds keep the real request.
        assert_eq!(route(&sound(Some(1)), at(Some(1), own, 0), true), Ok(Route::Api));
        assert_eq!(route(&sound(None), at(Some(1), own, 0), true), Ok(Route::Api));
        // The server's rules still hold.
        assert_eq!(route(&sound(Some(2)), at(Some(1), own, 0), true), Err(Blocked::NoExternal));
        assert_eq!(route(&sound(Some(2)), at(Some(1), perm::USE_EXTERNAL_SOUNDS | perm::SPEAK, 0), true), Err(Blocked::NoPermission));
        assert_eq!(route(&sound(Some(2)), at(Some(1), 0, 0), true), Err(Blocked::NoPermission));
        assert_eq!(route(&Sound { available: false, ..sound(Some(2)) }, at(Some(1), all, 0), true), Err(Blocked::Unavailable));
        // Deafened or held by a moderator: no sound; muted by myself: none through the microphone.
        assert_eq!(route(&sound(Some(2)), Place { silenced: true, ..at(Some(1), all, 0) }, true), Err(Blocked::Muted));
        assert_eq!(route(&sound(Some(2)), Place { self_muted: true, ..at(Some(1), all, 0) }, true), Err(Blocked::SelfMuted));
        assert_eq!(route(&sound(None), Place { self_muted: true, ..at(Some(1), all, 0) }, true), Ok(Route::Api), "the real soundboard plays while self-muted");
    }

    #[test]
    fn the_cooldown_counts_down() {
        let t = Instant::now();
        assert_eq!(cooldown_left(t, t), Some(COOLDOWN));
        assert!(cooldown_left(t, t + Duration::from_secs(2)).is_some_and(|d| d == COOLDOWN - Duration::from_secs(2)));
        assert_eq!(cooldown_left(t, t + COOLDOWN), None);
    }

    #[test]
    fn volume_scales_and_zero_mutes() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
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
