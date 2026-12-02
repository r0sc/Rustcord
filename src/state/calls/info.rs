//! What the gateway says about voice channels besides who is in them: the status line under the
//! name and the time since the channel became active (op 43 / CHANNEL_INFO and the live updates,
//! docs/VOICE_NOTES.md §1.3). Not cached; READY empties it (it sits in `CallState`).

use crate::model::{Id, VoiceInfoEvent};
use crate::state::{AppState, Notification};
use std::collections::HashMap;

/// `CallState::info`.
#[derive(Debug, Default)]
pub struct VoiceInfo {
    /// Channel -> its status (never empty).
    status: HashMap<Id, String>,
    /// Channel -> when it became active, unix milliseconds.
    start: HashMap<Id, i64>,
}

impl AppState {
    /// A voice channel's status line.
    pub fn voice_status(&self, channel_id: Id) -> Option<&str> {
        self.calls.info.status.get(&channel_id).map(String::as_str)
    }

    /// Seconds the voice channel has been active at `now_ms`, from the start time Discord sent
    /// (None: unknown, or nobody is in it).
    pub fn voice_active_secs(&self, channel_id: Id, now_ms: i64) -> Option<u64> {
        let start = *self.calls.info.start.get(&channel_id)?;
        self.voice_states.get(&channel_id).filter(|m| !m.is_empty())?;
        Some((now_ms - start).max(0) as u64 / 1000)
    }

    pub(in crate::state) fn on_voice_info(&mut self, ev: VoiceInfoEvent) -> Option<Notification> {
        let info = &mut self.calls.info;
        match ev {
            VoiceInfoEvent::Channel { id, status, start } => {
                match status {
                    Some(Some(s)) => _ = info.status.insert(id, s),
                    Some(None) => _ = info.status.remove(&id),
                    None => {}
                }
                match start {
                    Some(Some(t)) => _ = info.start.insert(id, t),
                    Some(None) => _ = info.start.remove(&id),
                    None => {}
                }
            }
        }
        None
    }
}

/// "42:07" under an hour, else "3:42:07".
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::VoiceState;

    #[test]
    fn status_and_start_follow_the_events() {
        let mut s = AppState::default();
        let ch = Id(5);
        _ = s.on_voice_info(VoiceInfoEvent::Channel { id: ch, status: Some(Some("Movie night".into())), start: Some(Some(10_000)) });
        assert_eq!(s.voice_status(ch), Some("Movie night"));
        assert_eq!(s.voice_active_secs(ch, 75_000), None, "nobody in it");
        s.voice_states.entry(ch).or_default().insert(Id(2), VoiceState { user_id: Id(2), channel_id: Some(ch), ..Default::default() });
        assert_eq!(s.voice_active_secs(ch, 75_000), Some(65));
        assert_eq!(s.voice_active_secs(ch, 5_000), Some(0), "never negative");
        _ = s.on_voice_info(VoiceInfoEvent::Channel { id: ch, status: None, start: Some(None) });
        assert_eq!((s.voice_status(ch), s.voice_active_secs(ch, 75_000)), (Some("Movie night"), None), "a field not sent stays");
        _ = s.on_voice_info(VoiceInfoEvent::Channel { id: ch, status: Some(None), start: None });
        assert_eq!(s.voice_status(ch), None);
    }

    #[test]
    fn the_clock_shows_hours_only_when_there_are_some() {
        assert_eq!((clock(7).as_str(), clock(2527).as_str(), clock(13327).as_str()), ("0:07", "42:07", "3:42:07"));
    }
}
