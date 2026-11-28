//! Text-to-speech for `/tts` (chat-005, app-014): which of my messages go out with `tts: true`,
//! and which incoming ones are read aloud on the narrator's speech thread (`super::say`).
//! Settings: Accessibility > "Allow the /tts command" (synced, 6.16, on unless set off) and the
//! device's "Read /tts messages from" (`Settings::tts_scope`) and rate. Notifications >
//! "Text-to-speech notifications" reads every message aloud (all channels, the open channel, never;
//! never by default), kept in a small file of its own next to settings.toml.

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

/// Notifications > Text-to-speech notifications: whose messages (not only `/tts` ones) are read
/// aloud on this device. Never until set. Its own file (`tts-notifications`, one word), so it needs
/// no field in `Settings`.
pub fn notify_scope() -> TtsScope {
    let mut s = NOTIFY.lock().unwrap_or_else(|e| e.into_inner());
    *s.get_or_insert_with(|| std::fs::read_to_string(notify_file()).ok().and_then(|t| parse_scope(&t)).unwrap_or(TtsScope::Never))
}

/// The scope in use: read from the file once per run, then what `set_notify_scope` set.
static NOTIFY: Mutex<Option<TtsScope>> = Mutex::new(None);

/// Sets the scope for this run and saves it.
pub fn set_notify_scope(scope: TtsScope) -> Result<(), String> {
    *NOTIFY.lock().unwrap_or_else(|e| e.into_inner()) = Some(scope);
    super::drop_pending();
    crate::config::write_atomic(&notify_file(), scope_name(scope).as_bytes())
}

fn notify_file() -> std::path::PathBuf {
    crate::config::paths().config_dir.join("tts-notifications")
}

fn scope_name(s: TtsScope) -> &'static str {
    match s {
        TtsScope::All => "all",
        TtsScope::Current => "current",
        TtsScope::Never => "never",
    }
}

fn parse_scope(t: &str) -> Option<TtsScope> {
    [TtsScope::All, TtsScope::Current, TtsScope::Never].into_iter().find(|s| scope_name(*s) == t.trim())
}

/// Whether an ordinary message is read aloud: the scope fits, and it is not mine, not from a blocked
/// or ignored person, not in a muted channel or server, not in Streamer Mode or quiet hours.
fn every_message_wanted(scope: TtsScope, open_channel: bool, mine: bool, hidden: bool, muted: bool, streamer: bool, quiet: bool) -> bool {
    !mine && !hidden && !muted && !streamer && !quiet && match scope {
        TtsScope::All => true,
        TtsScope::Current => open_channel,
        TtsScope::Never => false,
    }
}

/// What to say for any message created now when Text-to-speech notifications are on; None to stay
/// quiet. In another channel than the open one it names the channel. Called like `read_aloud`.
pub fn read_every_message(state: &AppState, settings: &Settings, ev: &GatewayEvent, open: Option<Id>) -> Option<String> {
    let GatewayEvent::MessageCreate(msg) = ev else { return None };
    let scope = notify_scope();
    if scope == TtsScope::Never || !state.can_view(msg.channel_id) {
        return None;
    }
    let guild = state.channels.get(&msg.channel_id).and_then(|c| c.guild_id);
    let muted = state.is_channel_muted(msg.channel_id) || guild.is_some_and(|g| state.is_guild_muted(g));
    let (mine, hidden) = (state.is_me(msg.author.id), state.is_hidden_author(msg.author.id));
    let quiet = settings.quiet_hours.quiet_now();
    if settings.streamer.enabled {
        super::drop_pending();
    }
    let here = open == Some(msg.channel_id);
    if !every_message_wanted(scope, here, mine, hidden, muted, settings.streamer.enabled, quiet) {
        return None;
    }
    Some(spoken_in(state, msg, (!here && guild.is_some()).then(|| state.channel_name(msg.channel_id))))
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
    spoken_in(state, msg, None::<String>)
}

/// `spoken`, naming the channel ("<name> in #general says <text>") when `channel` is given.
fn spoken_in(state: &AppState, msg: &Message, channel: Option<impl std::fmt::Display>) -> String {
    let guild = state.channels.get(&msg.channel_id).and_then(|c| c.guild_id);
    let name = state.member_display_name(guild, &msg.author, msg.member.as_ref());
    let body = crate::state::notification_body(msg);
    match channel {
        Some(c) => format!("{name} in {c} says {body}"),
        None => format!("{name} says {body}"),
    }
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
    fn the_notification_scope_is_a_word_in_a_file() {
        for s in [TtsScope::All, TtsScope::Current, TtsScope::Never] {
            assert_eq!(parse_scope(scope_name(s)), Some(s));
        }
        assert_eq!(parse_scope(" all
"), Some(TtsScope::All));
        assert_eq!(parse_scope("everything"), None);
    }

    #[test]
    fn every_message_is_read_only_where_it_may_be() {
        use TtsScope::*;
        let w = |scope, open, mine, hidden, muted, streamer, quiet| every_message_wanted(scope, open, mine, hidden, muted, streamer, quiet);
        assert!(w(All, false, false, false, false, false, false));
        assert!(!w(Current, false, false, false, false, false, false) && w(Current, true, false, false, false, false, false));
        assert!(!w(Never, true, false, false, false, false, false), "the default");
        assert!(!w(All, true, true, false, false, false, false), "not my own messages");
        assert!(!w(All, true, false, true, false, false, false), "blocked or ignored");
        assert!(!w(All, true, false, false, true, false, false), "muted channel or server");
        assert!(!w(All, true, false, false, false, true, false), "Streamer Mode");
        assert!(!w(All, true, false, false, false, false, true), "quiet hours");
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
