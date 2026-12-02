//! What the gateway says about voice channels besides who is in them: the status line under the
//! name and the time since the channel became active (op 43 / CHANNEL_INFO and the live updates,
//! docs/VOICE_NOTES.md §1.3). Not cached; READY empties it (it sits in `CallState`).

use crate::model::{Id, MIN_VOICE_BITRATE, VoiceInfoEvent, max_voice_bitrate};
use crate::voice::audio::DEFAULT_BITRATE;
use crate::state::{AppState, Notification};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A stream's thumbnail is asked for at most once per this long.
pub const PREVIEW_EVERY: Duration = Duration::from_secs(60);

/// `CallState::info`.
#[derive(Debug, Default)]
pub struct VoiceInfo {
    /// Channel -> its status (never empty).
    status: HashMap<Id, String>,
    /// Channel -> when it became active, unix milliseconds.
    start: HashMap<Id, i64>,
    /// Voice channel or call -> its running Activities (EMBEDDED_ACTIVITY_UPDATE).
    activities: HashMap<Id, Vec<ActivityInfo>>,
    /// Stream key -> who watches it and whether it is paused (STREAM_CREATE / STREAM_UPDATE).
    streams: HashMap<String, StreamInfo>,
    /// Stream key -> its thumbnail fetch.
    previews: HashMap<String, Preview>,
}

/// A running Activity: its application, instance and the people in it.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityInfo {
    pub app: Id,
    pub instance: String,
    pub users: Vec<Id>,
}

/// Most Activities kept per channel.
const MAX_ACTIVITIES: usize = 8;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct StreamInfo {
    pub viewers: Vec<Id>,
    pub paused: bool,
}

#[derive(Debug)]
struct Preview {
    asked: Instant,
    /// The thumbnail's address once Discord answered; kept while the next ask is pending.
    url: Option<String>,
    /// The last ask failed (shown as "No preview").
    failed: bool,
}

impl VoiceInfo {
    /// The call or channel is gone: its Activities go.
    pub(in crate::state) fn forget_channel(&mut self, channel_id: Id) {
        self.activities.remove(&channel_id);
    }

    /// `user` left `channel_id`: they are no longer in its Activities, and one without people is dropped.
    pub(in crate::state) fn forget_user(&mut self, channel_id: Id, user: Id) {
        let Some(list) = self.activities.get_mut(&channel_id) else { return };
        for a in list.iter_mut() {
            a.users.retain(|u| *u != user);
        }
        list.retain(|a| !a.users.is_empty());
        if list.is_empty() {
            self.activities.remove(&channel_id);
        }
    }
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

    /// The Activities running in a voice channel or call, with their people: only those still in
    /// the channel, so someone who left voice (or a call that ended) no longer shows in one.
    pub fn voice_activities(&self, channel_id: Id) -> Vec<ActivityInfo> {
        let (Some(list), Some(here)) = (self.calls.info.activities.get(&channel_id), self.voice_states.get(&channel_id)) else { return Vec::new() };
        list.iter()
            .map(|a| ActivityInfo { users: a.users.iter().copied().filter(|u| here.contains_key(u)).collect(), ..a.clone() })
            .filter(|a| !a.users.is_empty())
            .collect()
    }

    /// What the voice task should use now: the connected channel's bitrate (bit/s) and video
    /// quality mode (0 = not known). The bitrate is the channel's, held to the server's boost tier
    /// (a DM call and a channel without one: 64 kbit/s); Discord has no further cap by Nitro.
    pub fn voice_quality(&self) -> (u32, u8) {
        let Some(ch) = self.voice.channel_id.and_then(|c| self.channels.get(&c)) else { return (DEFAULT_BITRATE, 0) };
        let Some(g) = ch.guild_id.and_then(|g| self.guild(g)) else { return (DEFAULT_BITRATE, 0) };
        let bps = ch.bitrate.unwrap_or(DEFAULT_BITRATE).clamp(MIN_VOICE_BITRATE, max_voice_bitrate(g.premium_tier));
        (bps, ch.video_quality_mode.unwrap_or(1))
    }

    /// Who watches this stream and whether it is paused, as far as Discord told.
    pub fn stream_info(&self, key: &str) -> Option<&StreamInfo> {
        self.calls.info.streams.get(key)
    }

    /// The thumbnail address fetched for a stream, and whether the last fetch failed.
    pub fn stream_preview(&self, key: &str) -> (Option<&str>, bool) {
        self.calls.info.previews.get(key).map_or((None, false), |p| (p.url.as_deref(), p.failed))
    }

    /// Whether to ask for this stream's thumbnail now: the first time, then at most once per
    /// `PREVIEW_EVERY`. True marks it asked (the caller sends the request).
    pub fn want_stream_preview(&mut self, key: &str, now: Instant) -> bool {
        let p = &mut self.calls.info.previews;
        if p.get(key).is_some_and(|p| now.duration_since(p.asked) < PREVIEW_EVERY) {
            return false;
        }
        p.entry(key.to_owned()).and_modify(|p| p.asked = now).or_insert(Preview { asked: now, url: None, failed: false });
        true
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
            VoiceInfoEvent::Activity { channel_id, app, instance, users } => {
                let list = info.activities.entry(channel_id).or_default();
                list.retain(|a| !(a.app == app && a.instance == instance));
                if !users.is_empty() && list.len() < MAX_ACTIVITIES {
                    list.push(ActivityInfo { app, instance, users });
                }
                if list.is_empty() {
                    info.activities.remove(&channel_id);
                }
            }
            VoiceInfoEvent::Stream { key, viewers, paused } => _ = info.streams.insert(key, StreamInfo { viewers, paused }),
            VoiceInfoEvent::StreamEnded { key } => {
                info.streams.remove(&key);
                info.previews.remove(&key);
            }
            VoiceInfoEvent::StreamPreview { key, result } => {
                if let Some(p) = info.previews.get_mut(&key) {
                    (p.url, p.failed) = match result {
                        Ok(url) => (Some(url), false),
                        Err(_) => (p.url.take(), true),
                    };
                }
            }
        }
        None
    }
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
    fn an_activity_lives_while_someone_is_in_it() {
        let mut s = AppState::default();
        let act = |instance: &str, users: &[u64]| VoiceInfoEvent::Activity { channel_id: Id(5), app: Id(77), instance: instance.into(), users: users.iter().map(|u| Id(*u)).collect() };
        for u in [2, 3, 4] {
            s.voice_states.entry(Id(5)).or_default().insert(Id(u), VoiceState { user_id: Id(u), channel_id: Some(Id(5)), ..Default::default() });
        }
        _ = s.on_voice_info(act("a", &[2]));
        _ = s.on_voice_info(act("b", &[3]));
        _ = s.on_voice_info(act("a", &[2, 4]));
        assert_eq!(s.voice_activities(Id(5)).iter().map(|a| (a.instance.as_str(), a.users.len())).collect::<Vec<_>>(), [("b", 1), ("a", 2)]);
        // Someone who left voice drops out of it; an Activity whose people all left is not shown.
        s.voice_states.get_mut(&Id(5)).unwrap().remove(&Id(3));
        s.voice_states.get_mut(&Id(5)).unwrap().remove(&Id(4));
        assert_eq!(s.voice_activities(Id(5)).iter().map(|a| (a.instance.as_str(), a.users.clone())).collect::<Vec<_>>(), [("a", vec![Id(2)])]);
        _ = s.on_voice_info(act("a", &[]));
        _ = s.on_voice_info(act("b", &[]));
        assert!(s.voice_activities(Id(5)).is_empty());
        assert!(s.voice_activities(Id(6)).is_empty());
    }

    #[test]
    fn leaving_the_channel_or_the_call_ending_clears_the_activity_from_state() {
        let mut s = AppState::default();
        let act = |instance: &str, users: &[u64]| VoiceInfoEvent::Activity { channel_id: Id(5), app: Id(77), instance: instance.into(), users: users.iter().map(|u| Id(*u)).collect() };
        _ = s.on_voice_info(act("a", &[2, 3]));
        _ = s.on_voice_info(act("b", &[3]));
        s.calls.info.forget_user(Id(5), Id(3));
        assert_eq!(s.calls.info.activities[&Id(5)], [ActivityInfo { app: Id(77), instance: "a".into(), users: vec![Id(2)] }], "b had only them");
        s.calls.info.forget_user(Id(6), Id(2));
        s.calls.info.forget_user(Id(5), Id(2));
        assert!(s.calls.info.activities.is_empty(), "the last one out leaves nothing behind");
        _ = s.on_voice_info(act("a", &[2]));
        s.calls.info.forget_channel(Id(5));
        assert!(s.calls.info.activities.is_empty());
    }

    #[test]
    fn a_voice_update_that_leaves_takes_the_person_out_of_the_activity() {
        let mut s = AppState::default();
        let state = |user: u64, ch: Option<u64>| VoiceState { user_id: Id(user), channel_id: ch.map(Id), ..Default::default() };
        for u in [2, 3] {
            s.on_voice_state(state(u, Some(5)));
        }
        _ = s.on_voice_info(VoiceInfoEvent::Activity { channel_id: Id(5), app: Id(77), instance: "a".into(), users: vec![Id(2), Id(3)] });
        s.on_voice_state(state(3, None));
        assert_eq!(s.calls.info.activities[&Id(5)][0].users, [Id(2)]);
        s.on_voice_state(state(2, Some(5)));
        assert_eq!(s.calls.info.activities[&Id(5)][0].users, [Id(2)], "an update inside the channel changes nothing");
        s.on_voice_state(state(2, Some(6)));
        assert!(s.calls.info.activities.is_empty(), "moving to another channel is leaving this one");
    }

    #[test]
    fn the_voice_task_gets_the_channels_bitrate_held_to_the_boost_tier() {
        use crate::model::{Channel, Guild, channel_type};
        let mut s = AppState::default();
        assert_eq!(s.voice_quality(), (64_000, 0), "no call");
        s.guilds.push(Guild { id: Id(1), premium_tier: 0, ..Default::default() });
        let mut ch = Channel { id: Id(5), kind: channel_type::GUILD_VOICE, guild_id: Some(Id(1)), bitrate: Some(256_000), video_quality_mode: Some(2), ..Default::default() };
        s.channels.insert(Id(5), ch.clone());
        s.voice.channel_id = Some(Id(5));
        assert_eq!(s.voice_quality(), (96_000, 2), "a free server cannot go past 96 kbit/s");
        s.guilds[0].premium_tier = 2;
        assert_eq!(s.voice_quality().0, 256_000);
        ch.bitrate = None;
        ch.video_quality_mode = None;
        s.channels.insert(Id(5), ch);
        assert_eq!(s.voice_quality(), (64_000, 1), "the defaults: 64 kbit/s, auto");
        s.voice.channel_id = Some(Id(99));
        assert_eq!(s.voice_quality(), (64_000, 0), "a channel nobody knows");
    }

    #[test]
    fn streams_keep_viewers_and_pause_until_they_end() {
        let mut s = AppState::default();
        let k = "guild:1:5:2";
        _ = s.on_voice_info(VoiceInfoEvent::Stream { key: k.into(), viewers: vec![Id(3)], paused: false });
        assert_eq!(s.stream_info(k), Some(&StreamInfo { viewers: vec![Id(3)], paused: false }));
        _ = s.on_voice_info(VoiceInfoEvent::Stream { key: k.into(), viewers: vec![], paused: true });
        assert_eq!(s.stream_info(k).map(|i| (i.viewers.len(), i.paused)), Some((0, true)));
        _ = s.on_voice_info(VoiceInfoEvent::StreamEnded { key: k.into() });
        assert_eq!(s.stream_info(k), None);
    }

    #[test]
    fn a_thumbnail_is_asked_once_a_minute_per_stream() {
        let mut s = AppState::default();
        let (a, b, t0) = ("guild:1:5:2", "guild:1:5:3", Instant::now());
        assert!(s.want_stream_preview(a, t0));
        assert!(!s.want_stream_preview(a, t0 + Duration::from_secs(59)));
        assert!(s.want_stream_preview(b, t0 + Duration::from_secs(1)), "another stream has its own minute");
        _ = s.on_voice_info(VoiceInfoEvent::StreamPreview { key: a.into(), result: Ok("https://x/p.jpg".into()) });
        assert_eq!(s.stream_preview(a), (Some("https://x/p.jpg"), false));
        assert!(s.want_stream_preview(a, t0 + Duration::from_secs(61)));
        _ = s.on_voice_info(VoiceInfoEvent::StreamPreview { key: a.into(), result: Err("404".into()) });
        assert_eq!(s.stream_preview(a), (Some("https://x/p.jpg"), true), "the old picture stays, marked failed");
        _ = s.on_voice_info(VoiceInfoEvent::StreamPreview { key: "gone".into(), result: Ok("u".into()) });
        assert_eq!(s.stream_preview("gone"), (None, false), "an answer nobody asked for is dropped");
    }
}
