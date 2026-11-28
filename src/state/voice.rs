//! Voice states: who is in which voice channel (VOICE_STATE_UPDATE and the voice module's events).

use super::AppState;
use crate::model::*;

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
        self.voice_states.retain(|_, users| {
            if users.get(&user).is_some_and(|old| old.guild_id == guild) {
                users.remove(&user);
            }
            !users.is_empty()
        });
        if let Some(ch) = v.channel_id {
            self.voice_states.entry(ch).or_default().insert(user, v);
        }
    }

    pub(super) fn clear_guild_voice(&mut self, guild_id: Id) {
        self.voice_states.retain(|_, users| {
            users.retain(|_, v| v.guild_id != Some(guild_id));
            !users.is_empty()
        });
    }
}
