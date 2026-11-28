//! Text-to-speech for `/tts` (chat-005, app-014): which of my messages go out with `tts: true`,
//! and which incoming ones are read aloud on the narrator's speech thread (`super::say`).
//! Settings: Accessibility > "Allow the /tts command" (synced, 6.16, on unless set off) and the
//! device's "Read /tts messages from" (`Settings::tts_scope`) and rate.

use crate::config::{Settings, TtsScope};
use crate::model::{GatewayEvent, Id, Message};
use crate::state::AppState;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Nonces of the messages I send with `/tts` (bounded; a retry resends the same nonce).
static TTS_NONCES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// The message with `nonce` goes out as a text-to-speech message (composer `/tts`).
pub fn mark(nonce: &str) {
    let mut list = TTS_NONCES.lock().unwrap_or_else(|e| e.into_inner());
    list.push_back(nonce.to_owned());
    while list.len() > 32 {
        list.pop_front();
    }
}

/// `tts` of the message body with `nonce` (`api::send_body`).
pub fn is_tts(nonce: &str) -> bool {
    TTS_NONCES.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|n| n == nonce)
}

/// Accessibility > Allow the /tts command: playback and the command itself, on unless set off.
pub fn allowed(state: &AppState) -> bool {
    state.account.settings.proto_varint(6, &[16], true).is_none_or(|v| v != 0)
}

/// `/tts text` as the user typed it: the text after the command (None for any other message,
/// and for a bare `/tts`).
pub fn parse_command(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/tts")?;
    rest.starts_with(char::is_whitespace).then(|| rest.trim()).filter(|r| !r.is_empty())
}

/// Whether a text-to-speech message is read aloud: allowed, the scope fits, not in Streamer Mode,
/// and neither a hidden author nor a muted channel.
fn wanted(allowed: bool, scope: TtsScope, open_channel: bool, streamer: bool, hidden: bool, muted: bool) -> bool {
    allowed && !streamer && !hidden && !muted && match scope {
        TtsScope::All => true,
        TtsScope::Current => open_channel,
        TtsScope::Never => false,
    }
}

/// What to say for a message created now: "<name> says <text>", or None to stay quiet. Called
/// before the state takes the event (the author is checked against the hidden list).
pub fn read_aloud(state: &AppState, settings: &Settings, ev: &GatewayEvent, open: Option<Id>) -> Option<String> {
    let GatewayEvent::MessageCreate(msg) = ev else { return None };
    if !msg.tts || !state.can_view(msg.channel_id) {
        return None;
    }
    let hidden = state.is_hidden_author(msg.author.id);
    let guild = state.channels.get(&msg.channel_id).and_then(|c| c.guild_id);
    let muted = state.is_channel_muted(msg.channel_id) || guild.is_some_and(|g| state.is_guild_muted(g));
    wanted(allowed(state), settings.tts_scope, open == Some(msg.channel_id), settings.streamer.enabled, hidden, muted).then(|| spoken(state, msg))
}

/// "<name> says <text>" for the speech engine: mentions by name, at most 200 characters.
pub fn spoken(state: &AppState, msg: &Message) -> String {
    let guild = state.channels.get(&msg.channel_id).and_then(|c| c.guild_id);
    let name = state.member_display_name(guild, &msg.author, msg.member.as_ref());
    format!("{name} says {}", crate::state::notification_body(msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_needs_text() {
        assert_eq!(parse_command("/tts hello there"), Some("hello there"));
        assert_eq!(parse_command("  /tts   hi \n"), Some("hi"));
        assert_eq!(parse_command("/tts"), None);
        assert_eq!(parse_command("/tts   "), None);
        assert_eq!(parse_command("/ttsx hi"), None);
        assert_eq!(parse_command("say /tts hi"), None);
    }

    #[test]
    fn sent_messages_carry_tts_by_nonce() {
        assert!(!is_tts("tts-nonce-1"));
        mark("tts-nonce-1");
        assert!(is_tts("tts-nonce-1"));
        assert!(!is_tts("tts-nonce-2"));
    }

    #[test]
    fn playback_follows_scope_and_the_quiet_cases() {
        use TtsScope::*;
        assert!(wanted(true, All, false, false, false, false));
        assert!(!wanted(true, Current, false, false, false, false));
        assert!(wanted(true, Current, true, false, false, false));
        assert!(!wanted(true, Never, true, false, false, false));
        assert!(!wanted(false, All, true, false, false, false), "Allow /tts off");
        assert!(!wanted(true, All, true, true, false, false), "Streamer Mode");
        assert!(!wanted(true, All, true, false, true, false), "blocked or ignored author");
        assert!(!wanted(true, All, true, false, false, true), "muted channel");
    }
}
