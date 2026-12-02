//! Voice states: who is in which voice channel (VOICE_STATE_UPDATE and the voice module's events).

use super::AppState;
use crate::model::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Whether my microphone is open for the silence notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mic {
    /// Not in a call: everything is forgotten.
    NotInCall,
    /// In a call but muted, deafened, push to talk or not allowed to speak: nothing to hear.
    Closed,
    /// In a call with the mic open for voice activity.
    Open,
}

/// The silence notice ("No sound from your microphone"): the mic is open and has not sent any
/// sound since the call began or the mic opened. The level (0..=1) is the voice module's
/// `LocalLevel`, which only arrives when it moves, so the watch runs on time and the caller wakes
/// the UI when `tick` says how long is left. One sound clears it for the rest of the call.
#[derive(Debug, Default)]
pub struct SilenceWatch {
    since: Option<Instant>,
    heard: bool,
    dismissed: bool,
}

impl SilenceWatch {
    /// How long an open mic may stay silent before the notice.
    pub const AFTER: Duration = Duration::from_secs(15);
    /// The level that counts as sound.
    pub const SOUND: f32 = 0.03;

    /// Once per pass. None: nothing to warn about; Some(left): the notice stands in `left`
    /// (zero = now).
    pub fn tick(&mut self, now: Instant, level: f32, mic: Mic, after: Duration) -> Option<Duration> {
        match mic {
            Mic::NotInCall => {
                *self = Self::default();
                return None;
            }
            Mic::Closed => {
                (self.since, self.heard) = (None, false);
                return None;
            }
            Mic::Open => {}
        }
        let since = *self.since.get_or_insert(now);
        self.heard |= level >= Self::SOUND;
        (!self.heard && !self.dismissed).then(|| after.saturating_sub(now.saturating_duration_since(since)))
    }

    /// Hides the notice until the call ends.
    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }
}

/// `AppState::stages`: the live stages by stage channel, from READY / GUILD_CREATE and
/// STAGE_INSTANCE_*. A stage channel without one is a room the audience waits in.
#[derive(Debug, Default)]
pub struct StageState {
    live: HashMap<Id, StageInstance>,
}

impl StageState {
    pub fn get(&self, channel_id: Id) -> Option<&StageInstance> {
        self.live.get(&channel_id)
    }

    pub fn set_all(&mut self, list: Vec<StageInstance>) {
        self.live = list.into_iter().map(|s| (s.channel_id, s)).collect();
    }

    pub fn set_guild(&mut self, guild_id: Id, list: Vec<StageInstance>) {
        self.forget_guild(guild_id);
        self.live.extend(list.into_iter().map(|s| (s.channel_id, s)));
    }

    pub fn forget_guild(&mut self, guild_id: Id) {
        self.live.retain(|_, s| s.guild_id != guild_id);
    }

    pub fn upsert(&mut self, s: StageInstance) {
        self.live.insert(s.channel_id, s);
    }

    pub fn remove(&mut self, channel_id: Id) {
        self.live.remove(&channel_id);
    }
}

impl AppState {
    /// Apply a `BackendEvent::Voice`. Returns user-facing text worth a toast.
    pub fn apply_voice(&mut self, ev: crate::voice::VoiceEvent) -> Option<String> {
        use crate::voice::VoiceEvent as V;
        let v = &mut self.voice;
        match ev {
            V::Moved { channel_id } => (v.channel_id, v.connected, v.moved_to) = (Some(channel_id), false, Some(channel_id)),
            V::Connecting { channel_id } => {
                (v.channel_id, v.connected) = (Some(channel_id), false);
                v.moved_to = v.moved_to.filter(|m| *m == channel_id);
            }
            V::Connected { channel_id } => (v.channel_id, v.connected) = (Some(channel_id), true),
            V::Disconnected { reason } => {
                (v.channel_id, v.connected, v.moved_to) = (None, false, None);
                v.speaking.clear();
                v.video.end_call();
                return reason;
            }
            V::Speaking { user_id, speaking: true } => _ = v.speaking.insert(user_id),
            V::Speaking { user_id, speaking: false } => _ = v.speaking.remove(&user_id),
            V::LocalLevel(level) => v.level = level,
            V::Error(e) => return Some(e),
            V::Devices { inputs, outputs } => (v.inputs, v.outputs) = (inputs, outputs),
            V::Video(ev) => return v.video.apply(ev),
        }
        None
    }

    /// One VOICE_STATE_UPDATE: a user is in at most one channel per guild (per DM call
    /// scope when `guild_id` is None), so the previous entry goes first.
    pub(super) fn on_voice_state(&mut self, mut v: VoiceState) {
        // The user object lives in `users` (as for DM recipients), not twice in memory.
        if let Some(u) = v.member.as_mut().and_then(|m| m.user.take()) {
            self.users.insert(u.id, u);
        }
        let (guild, user) = (v.guild_id, v.user_id);
        // The channels they left (not the one they are in now): their Activities lose them.
        let mut left = Vec::new();
        self.voice_states.retain(|ch, users| {
            if users.get(&user).is_some_and(|old| old.guild_id == guild) {
                users.remove(&user);
                if v.channel_id != Some(*ch) {
                    left.push(*ch);
                }
            }
            !users.is_empty()
        });
        for ch in left {
            self.calls.info.forget_user(ch, user);
        }
        if let Some(ch) = v.channel_id {
            self.voice_states.entry(ch).or_default().insert(user, v);
        }
    }

    pub(super) fn clear_guild_voice(&mut self, guild_id: Id) {
        self.stages.forget_guild(guild_id);
        self.voice_states.retain(|_, users| {
            users.retain(|_, v| v.guild_id != Some(guild_id));
            !users.is_empty()
        });
    }

    // ----- what my permissions allow in a voice channel (the owner and administrators have them all)

    /// Why I can't join voice channel `id`: no Connect, or it is full and I can't move members in.
    pub fn join_block(&self, id: Id) -> Option<&'static str> {
        let ch = self.channels.get(&id)?;
        let here = self.voice_states.get(&id);
        let me_in = self.me.as_ref().is_some_and(|m| here.is_some_and(|s| s.contains_key(&m.id)));
        join_block(self.channel_permissions(id), ch.user_limit.unwrap_or(0), here.map_or(0, HashMap::len), me_in)
    }

    /// Speak: without it I stay muted in `id`.
    pub fn can_speak(&self, id: Id) -> bool {
        self.allowed(id, perm::SPEAK)
    }

    /// Video: the camera and Go Live (Discord's Stream permission).
    pub fn can_video(&self, id: Id) -> bool {
        self.allowed(id, perm::STREAM)
    }

    /// Use Voice Activity: without it the channel is push to talk for me.
    pub fn can_use_vad(&self, id: Id) -> bool {
        self.allowed(id, perm::USE_VAD)
    }

    /// A channel the cache does not know blocks nothing.
    fn allowed(&self, id: Id, bit: u64) -> bool {
        !self.channels.contains_key(&id) || self.channel_permissions(id) & bit != 0
    }

    // ----- stage channels

    /// Stage moderators run the stage: Manage Channels, Mute Members and Move Members there
    /// (Discord's own definition; owners and administrators have them all).
    pub fn can_moderate_stage(&self, channel_id: Id) -> bool {
        const NEED: u64 = perm::MANAGE_CHANNELS | perm::MUTE_MEMBERS | perm::MOVE_MEMBERS;
        self.channel_permissions(channel_id) & NEED == NEED
    }

    /// Audience members may raise a hand with Request to Speak.
    pub fn can_request_to_speak(&self, channel_id: Id) -> bool {
        self.channel_permissions(channel_id) & perm::REQUEST_TO_SPEAK != 0
    }

    /// Who is on stage and who listens in `channel_id`, as (speakers, audience): speakers by id,
    /// the audience with raised hands first (oldest first), then by id. `me` counts as part of
    /// the audience before my own voice state arrives.
    pub fn stage_people(&self, channel_id: Id) -> (Vec<Id>, Vec<Id>) {
        let states = self.voice_states.get(&channel_id);
        let mut ids: Vec<Id> = states.map(|m| m.keys().copied().collect()).unwrap_or_default();
        let me = self.me.as_ref().map(|u| u.id).filter(|me| self.voice.channel_id == Some(channel_id) && !ids.contains(me));
        ids.extend(me);
        let (mut speakers, mut audience): (Vec<Id>, Vec<Id>) = ids.into_iter().partition(|id| states.and_then(|m| m.get(id)).is_some_and(|v| !v.suppress));
        speakers.sort();
        let hand = |id: &Id| states.and_then(|m| m.get(id)).and_then(|v| v.request_to_speak_timestamp.clone());
        audience.sort_by_key(|id| (hand(id).is_none(), hand(id), *id));
        (speakers, audience)
    }

    /// Whether the user has a hand up in this stage.
    pub fn hand_raised(&self, channel_id: Id, user_id: Id) -> bool {
        self.voice_states.get(&channel_id).and_then(|m| m.get(&user_id)).is_some_and(|v| v.suppress && v.request_to_speak_timestamp.is_some())
    }
}

/// The toast when I may not join a voice channel.
pub const NO_CONNECT: &str = "You don't have permission to join this voice channel.";
/// The toast when it is full.
pub const FULL: &str = "This voice channel is full.";

/// `join_block` from plain numbers: my permissions there, its user limit, how many are in, whether I am.
fn join_block(perms: u64, limit: u32, inside: usize, me_in: bool) -> Option<&'static str> {
    if perms & perm::CONNECT == 0 {
        return Some(NO_CONNECT);
    }
    (limit > 0 && !me_in && inside >= limit as usize && perms & perm::MOVE_MEMBERS == 0).then_some(FULL)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CH: Id = Id(5);
    const G: Id = Id(10);
    const ME: Id = Id(1);

    fn vs(user: u64, suppress: bool, hand: Option<&str>) -> (Id, VoiceState) {
        (Id(user), VoiceState { channel_id: Some(CH), guild_id: Some(G), user_id: Id(user), suppress, request_to_speak_timestamp: hand.map(str::to_owned), ..Default::default() })
    }

    #[test]
    fn a_stage_splits_speakers_from_the_audience_with_hands_first() {
        let mut s = AppState::default();
        s.voice_states.insert(CH, [vs(3, false, None), vs(2, true, None), vs(4, true, Some("2026-01-01T10:00:02+00:00")), vs(5, true, Some("2026-01-01T10:00:01+00:00"))].into_iter().collect());
        let (speakers, audience) = s.stage_people(CH);
        assert_eq!(speakers, [Id(3)]);
        assert_eq!(audience, [Id(5), Id(4), Id(2)]);
        assert!(s.hand_raised(CH, Id(4)) && !s.hand_raised(CH, Id(2)) && !s.hand_raised(CH, Id(3)));
    }

    #[test]
    fn stages_follow_the_events_and_a_guild_payload() {
        let mut s = AppState::default();
        let stage = |ch: u64, guild: Id| StageInstance { id: Id(ch), guild_id: guild, channel_id: Id(ch), topic: format!("t{ch}"), privacy_level: 2 };
        s.stages.set_all(vec![stage(5, G), stage(6, Id(11))]);
        s.stages.upsert(StageInstance { topic: "new".into(), ..stage(5, G) });
        assert_eq!(s.stages.get(Id(5)).map(|x| x.topic.as_str()), Some("new"));
        s.stages.set_guild(G, vec![stage(7, G)]);
        assert!(s.stages.get(Id(5)).is_none() && s.stages.get(Id(7)).is_some() && s.stages.get(Id(6)).is_some());
        s.clear_guild_voice(G);
        assert!(s.stages.get(Id(7)).is_none() && s.stages.get(Id(6)).is_some());
        s.stages.remove(Id(6));
        assert!(s.stages.get(Id(6)).is_none());
    }

    #[test]
    fn stage_moderators_need_all_three_permissions() {
        let mut s = AppState { me: Some(User { id: ME, ..Default::default() }), ..Default::default() };
        let role = |bits: u64| vec![Role { id: G, permissions: Perms(perm::VIEW_CHANNEL | bits), ..Default::default() }];
        s.guilds = vec![Guild { id: G, owner_id: Id(99), roles: role(perm::MUTE_MEMBERS | perm::MOVE_MEMBERS | perm::REQUEST_TO_SPEAK), ..Default::default() }];
        s.my_members.insert(G, Member::default());
        s.channels.insert(CH, Channel { id: CH, kind: channel_type::GUILD_STAGE_VOICE, guild_id: Some(G), ..Default::default() });
        assert!(!s.can_moderate_stage(CH) && s.can_request_to_speak(CH));
        s.guilds[0].roles = role(perm::MANAGE_CHANNELS | perm::MUTE_MEMBERS | perm::MOVE_MEMBERS);
        assert!(s.can_moderate_stage(CH) && !s.can_request_to_speak(CH));
    }

    #[test]
    fn a_locked_or_full_channel_blocks_a_join_unless_i_may_move_members() {
        assert_eq!(join_block(0, 0, 0, false), Some(NO_CONNECT));
        assert_eq!(join_block(perm::CONNECT, 0, 50, false), None, "no limit");
        assert_eq!(join_block(perm::CONNECT, 2, 2, false), Some(FULL));
        assert_eq!(join_block(perm::CONNECT, 2, 1, false), None);
        assert_eq!(join_block(perm::CONNECT, 2, 2, true), None, "already inside");
        assert_eq!(join_block(perm::CONNECT | perm::MOVE_MEMBERS, 2, 2, false), None, "Move Members goes past the limit");
        assert_eq!(join_block(perm::ALL, 1, 1, false), None, "owners and administrators");
    }

    #[test]
    fn voice_permissions_follow_the_channel_overwrites() {
        const VC: Id = Id(7);
        let mut s = AppState { me: Some(User { id: ME, ..Default::default() }), ..Default::default() };
        let everyone = perm::VIEW_CHANNEL | perm::CONNECT | perm::SPEAK | perm::STREAM | perm::USE_VAD;
        s.guilds = vec![Guild { id: G, owner_id: Id(99), roles: vec![Role { id: G, permissions: Perms(everyone), ..Default::default() }], ..Default::default() }];
        s.my_members.insert(G, Member::default());
        let deny = |bits| vec![Overwrite { id: G, kind: 0, allow: Perms(0), deny: Perms(bits) }];
        let voice = |overwrites, limit| Channel { id: VC, kind: channel_type::GUILD_VOICE, guild_id: Some(G), permission_overwrites: overwrites, user_limit: limit, ..Default::default() };
        s.channels.insert(VC, voice(Vec::new(), Some(1)));
        assert!(s.join_block(VC).is_none() && s.can_speak(VC) && s.can_video(VC) && s.can_use_vad(VC));
        s.voice_states.insert(VC, [(Id(2), VoiceState { channel_id: Some(VC), guild_id: Some(G), user_id: Id(2), ..Default::default() })].into_iter().collect());
        assert_eq!(s.join_block(VC), Some(FULL));
        s.channels.insert(VC, voice(deny(perm::CONNECT | perm::SPEAK | perm::STREAM | perm::USE_VAD), None));
        assert_eq!(s.join_block(VC), Some(NO_CONNECT));
        assert!(!s.can_speak(VC) && !s.can_video(VC) && !s.can_use_vad(VC));
        // Without a view of the channel nothing is allowed; an unknown channel blocks nothing.
        assert!(s.can_speak(Id(404)) && s.join_block(Id(404)).is_none());
    }

    #[test]
    fn the_silence_notice_waits_for_an_open_mic_that_sends_nothing() {
        let (t0, after) = (Instant::now(), Duration::from_secs(15));
        let at = |secs| t0 + Duration::from_secs(secs);
        let mut w = SilenceWatch::default();
        assert_eq!(w.tick(t0, 0.0, Mic::Open, after), Some(after));
        assert_eq!(w.tick(at(10), 0.0, Mic::Open, after), Some(Duration::from_secs(5)));
        assert_eq!(w.tick(at(15), 0.0, Mic::Open, after), Some(Duration::ZERO), "now");
        // Muted: no notice, and the clock starts over when the mic opens again.
        assert_eq!(w.tick(at(20), 0.0, Mic::Closed, after), None);
        assert_eq!(w.tick(at(30), 0.0, Mic::Open, after), Some(after));
        // Sound clears it for the rest of the call, however quiet it gets after.
        assert_eq!(w.tick(at(31), 0.2, Mic::Open, after), None);
        assert_eq!(w.tick(at(100), 0.0, Mic::Open, after), None);
        // A level just under the threshold is not sound.
        let mut w = SilenceWatch::default();
        assert!(w.tick(t0, SilenceWatch::SOUND - 0.01, Mic::Open, after).is_some());
    }

    #[test]
    fn dismissing_lasts_until_the_call_ends() {
        let (t0, after) = (Instant::now(), Duration::from_secs(15));
        let mut w = SilenceWatch::default();
        assert!(w.tick(t0, 0.0, Mic::Open, after).is_some());
        w.dismiss();
        assert_eq!(w.tick(t0 + after, 0.0, Mic::Open, after), None);
        assert_eq!(w.tick(t0 + after, 0.0, Mic::Closed, after), None);
        assert_eq!(w.tick(t0 + after, 0.0, Mic::Open, after), None, "still dismissed");
        w.tick(t0, 0.0, Mic::NotInCall, after);
        assert!(w.tick(t0, 0.0, Mic::Open, after).is_some(), "a new call");
    }
}
