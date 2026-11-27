//! Permission bits used by the client.
#![allow(dead_code)] // complete table; not every bit is checked yet

use super::*;

/// Permission bitfield, string on the wire, u64 in memory.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Perms(pub u64);

impl Serialize for Perms {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for Perms {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        u64_lenient(d).map(Perms)
    }
}

    pub const ADD_REACTIONS: u64 = 1 << 6;
    pub const ADMINISTRATOR: u64 = 1 << 3;
    pub const MANAGE_CHANNELS: u64 = 1 << 4;
    pub const VIEW_CHANNEL: u64 = 1 << 10;
    pub const SEND_MESSAGES: u64 = 1 << 11;
    pub const MANAGE_MESSAGES: u64 = 1 << 13;
    pub const ATTACH_FILES: u64 = 1 << 15;
    pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
    pub const MENTION_EVERYONE: u64 = 1 << 17;
    pub const USE_EXTERNAL_EMOJIS: u64 = 1 << 18;
    pub const MANAGE_THREADS: u64 = 1 << 34;
    pub const CREATE_PUBLIC_THREADS: u64 = 1 << 35;
    pub const CREATE_PRIVATE_THREADS: u64 = 1 << 36;
    pub const SEND_MESSAGES_IN_THREADS: u64 = 1 << 38;
    pub const SEND_POLLS: u64 = 1 << 49;
    pub const BYPASS_SLOWMODE: u64 = 1 << 52;
    // Server administration (FEATURES_NOTES Part 3).
    pub const CREATE_INSTANT_INVITE: u64 = 1 << 0;
    pub const KICK_MEMBERS: u64 = 1 << 1;
    pub const BAN_MEMBERS: u64 = 1 << 2;
    pub const MANAGE_GUILD: u64 = 1 << 5;
    pub const VIEW_AUDIT_LOG: u64 = 1 << 7;
    pub const CHANGE_NICKNAME: u64 = 1 << 26;
    pub const MANAGE_NICKNAMES: u64 = 1 << 27;
    pub const MANAGE_ROLES: u64 = 1 << 28;
    pub const MANAGE_WEBHOOKS: u64 = 1 << 29;
    pub const MANAGE_GUILD_EXPRESSIONS: u64 = 1 << 30;
    pub const MODERATE_MEMBERS: u64 = 1 << 40;
    pub const CREATE_GUILD_EXPRESSIONS: u64 = 1 << 43;
    // Text and general (remaining documented bits).
    pub const PRIORITY_SPEAKER: u64 = 1 << 8;
    pub const STREAM: u64 = 1 << 9;
    pub const SEND_TTS_MESSAGES: u64 = 1 << 12;
    pub const EMBED_LINKS: u64 = 1 << 14;
    pub const VIEW_GUILD_INSIGHTS: u64 = 1 << 19;
    pub const USE_APPLICATION_COMMANDS: u64 = 1 << 31;
    pub const USE_EXTERNAL_STICKERS: u64 = 1 << 37;
    pub const USE_EMBEDDED_ACTIVITIES: u64 = 1 << 39;
    pub const VIEW_CREATOR_MONETIZATION_ANALYTICS: u64 = 1 << 41;
    pub const SEND_VOICE_MESSAGES: u64 = 1 << 46;
    pub const SET_VOICE_CHANNEL_STATUS: u64 = 1 << 48;
    pub const USE_EXTERNAL_APPS: u64 = 1 << 50;
    pub const PIN_MESSAGES: u64 = 1 << 51;
    // Voice.
    pub const CONNECT: u64 = 1 << 20;
    pub const SPEAK: u64 = 1 << 21;
    pub const MUTE_MEMBERS: u64 = 1 << 22;
    pub const DEAFEN_MEMBERS: u64 = 1 << 23;
    pub const MOVE_MEMBERS: u64 = 1 << 24;
    pub const USE_VAD: u64 = 1 << 25;
    // Stage and events.
    pub const REQUEST_TO_SPEAK: u64 = 1 << 32;
    pub const MANAGE_EVENTS: u64 = 1 << 33;
    pub const CREATE_EVENTS: u64 = 1 << 44;
    // Soundboard.
    pub const USE_SOUNDBOARD: u64 = 1 << 42;
    pub const USE_EXTERNAL_SOUNDS: u64 = 1 << 45;
    pub const ALL: u64 = u64::MAX;
