//! Per-person levels that only this device hears (right-click a person in my call): User volume
//! 0-200 % and "Mute for you only", and on a Go Live stream its own Stream volume and Mute. Kept in
//! `Settings::user_audio` (all accounts on this device, like custom names) and published to a global
//! the mixer reads; nothing is sent to Discord (its synced audio settings come later).

use crate::model::Id;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

pub const MAX_VOLUME: u16 = 200;
/// Bound of `Settings::user_audio`.
pub const MAX_ENTRIES: usize = 500;

/// One person's levels; a field at its default (100 %, not muted) is not stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<u16>,
    pub muted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_volume: Option<u16>,
    pub stream_muted: bool,
}

impl Level {
    fn is_default(&self) -> bool {
        self.volume.is_none() && !self.muted && self.stream_volume.is_none() && !self.stream_muted
    }

    /// The factor for the voice (`stream` false) or the stream audio of this person.
    fn gain(&self, stream: bool) -> f32 {
        let (volume, muted) = if stream { (self.stream_volume, self.stream_muted) } else { (self.volume, self.muted) };
        gain(volume.unwrap_or(100), muted)
    }
}

/// A volume in percent (clamped to `MAX_VOLUME`) as the mixer's factor; muted is silence.
pub fn gain(percent: u16, muted: bool) -> f32 {
    if muted { 0.0 } else { f32::from(percent.min(MAX_VOLUME)) / 100.0 }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: Id,
    #[serde(flatten)]
    pub level: Level,
}

static GLOBAL: LazyLock<RwLock<HashMap<Id, Level>>> = LazyLock::new(Default::default);

/// Hands the list to the mixer. Call after loading and after each change.
pub fn publish(list: &[Entry]) {
    *GLOBAL.write().unwrap_or_else(|e| e.into_inner()) = list.iter().map(|e| (e.id, e.level.clone())).collect();
}

/// The mixer's factor for `user`'s voice or stream audio (1.0 when nothing is set).
pub fn factor(user: Id, stream: bool) -> f32 {
    GLOBAL.read().unwrap_or_else(|e| e.into_inner()).get(&user).map_or(1.0, |l| l.gain(stream))
}

/// `user`'s levels in the list (the defaults when absent).
pub fn get(list: &[Entry], user: Id) -> Level {
    list.iter().find(|e| e.id == user).map(|e| e.level.clone()).unwrap_or_default()
}

/// Changes `user`'s levels with `f`, drops the entry when it is back at the defaults (the caller publishes: `Settings::publish`).
/// A new entry past `MAX_ENTRIES` is refused (false).
pub fn update(list: &mut Vec<Entry>, user: Id, f: impl FnOnce(&mut Level)) -> bool {
    let i = match list.iter().position(|e| e.id == user) {
        Some(i) => i,
        None if list.len() >= MAX_ENTRIES => return false,
        None => {
            list.push(Entry { id: user, level: Level::default() });
            list.len() - 1
        }
    };
    f(&mut list[i].level);
    let l = &mut list[i].level;
    // 100 % is the default, not a stored choice.
    l.volume = l.volume.filter(|&v| v != 100).map(|v| v.min(MAX_VOLUME));
    l.stream_volume = l.stream_volume.filter(|&v| v != 100).map(|v| v.min(MAX_VOLUME));
    if list[i].level.is_default() {
        list.remove(i);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_is_linear_and_mute_is_silence() {
        assert_eq!(gain(100, false), 1.0);
        assert_eq!(gain(0, false), 0.0);
        assert_eq!(gain(200, false), 2.0);
        assert_eq!(gain(500, false), 2.0, "past the slider's end");
        assert_eq!(gain(150, true), 0.0);
    }

    #[test]
    fn voice_and_stream_are_apart() {
        let l = Level { muted: true, stream_volume: Some(50), ..Level::default() };
        assert_eq!((l.gain(false), l.gain(true)), (0.0, 0.5));
    }

    #[test]
    fn defaults_are_not_stored() {
        let mut list = Vec::new();
        assert!(update(&mut list, Id(1), |l| l.volume = Some(150)));
        assert_eq!(get(&list, Id(1)).volume, Some(150));
        assert!(update(&mut list, Id(1), |l| l.volume = Some(100)));
        assert!(list.is_empty());
        update(&mut list, Id(2), |l| l.muted = true);
        assert_eq!(list.len(), 1);
        update(&mut list, Id(2), |l| l.muted = false);
        assert!(list.is_empty());
    }

    #[test]
    fn list_is_bounded_and_round_trips() {
        let mut list: Vec<Entry> = (1..=MAX_ENTRIES as u64).map(|i| Entry { id: Id(i), level: Level { muted: true, ..Level::default() } }).collect();
        assert!(!update(&mut list, Id(9999), |l| l.muted = true));
        assert!(update(&mut list, Id(1), |l| l.volume = Some(20)), "an existing one still changes");
        #[derive(Serialize, Deserialize)]
        struct W {
            user_audio: Vec<Entry>,
        }
        let w = W { user_audio: vec![Entry { id: Id(7), level: Level { volume: Some(30), stream_muted: true, ..Level::default() } }] };
        let back: W = toml::from_str(&toml::to_string(&w).unwrap()).unwrap();
        assert_eq!(back.user_audio, w.user_audio);
    }
}
