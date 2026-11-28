//! Small things the box does with what was typed (extra-004, extra-006, extra-035, chat-004), all
//! on the user's own Enter: `@silent ` at the start, `+:emoji:` (react to the last message),
//! `s/old/new` (edit my last message), emoticons to emoji, and over-long text as `message.txt`.

use super::super::{pickers, UiCx};
use super::tray::check_size;
use super::{PendingFile, Tray};
use crate::api::upload::MAX_FILES;
use crate::backend::{Command, UploadFile, UploadSource};
use crate::model::{perm, Emoji, Id};
use std::sync::Arc;

/// What a message that is only a command asks for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Quick {
    /// `+:name:`, `+😀` or `+<:name:id>`: react to the last message in the channel.
    React(String),
    /// `s/old/new` (a trailing `/` is fine, `\/` is a slash): my last message with the first `old` replaced.
    Substitute { old: String, new: String },
}

/// `text` without a leading `@silent ` (the message goes out without notifications).
pub(super) fn strip_silent(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("@silent")?;
    rest.starts_with(char::is_whitespace).then(|| rest.trim_start()).filter(|r| !r.is_empty())
}

pub(super) fn parse_quick(text: &str) -> Option<Quick> {
    let t = text.trim();
    if let Some(token) = t.strip_prefix('+') {
        let token = token.trim();
        let shortcode = token.len() > 2 && token.starts_with(':') && token.ends_with(':') && !token[1..token.len() - 1].contains([':', ' ']);
        let wire = token.starts_with("<:") || token.starts_with("<a:");
        let wire = wire && !token.contains(' ') && super::super::pickers::parse_emoji(token).is_some_and(|e| e.id.is_some());
        return (shortcode || wire || emojis::get(token).is_some()).then(|| Quick::React(token.to_owned()));
    }
    let rest = t.strip_prefix("s/").filter(|r| !r.contains('\n'))?;
    let mut parts = Vec::new();
    let (mut cur, mut chars) = (String::new(), rest.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('/') => cur.push('/'),
                Some(o) => cur.extend(['\\', o]),
                None => cur.push('\\'),
            },
            '/' => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    // s/old/new, or with the closing slash.
    let [old, new] = match <[String; 3]>::try_from(parts) {
        Ok([a, b, c]) if c.is_empty() => [a, b],
        Ok(_) => return None,
        Err(two) => <[String; 2]>::try_from(two).ok()?,
    };
    (!old.is_empty()).then_some(Quick::Substitute { old, new })
}

/// `content` with the first `old` replaced, None when it is not in there or nothing would change.
pub(super) fn substitute(content: &str, old: &str, new: &str) -> Option<String> {
    let out = content.replacen(old, new, 1);
    (out != content).then_some(out)
}

/// The text `s/old/new` makes of `content`, or why not: `old` is not in it, nothing is left of it
/// (`text_only`: no attachments keep the message alive) or it grows past `max` characters.
/// `clean` is the outgoing text filter (ClearURLs).
fn substitution(content: &str, old: &str, new: &str, max: usize, text_only: bool, clean: impl FnOnce(String) -> String) -> Result<String, String> {
    let out = substitute(content, old, new).ok_or_else(|| format!("\"{old}\" is not in your last message"))?;
    if out.trim().is_empty() && text_only {
        return Err("That would leave your message empty".into());
    }
    let out = clean(out);
    if out.chars().count() > max {
        return Err(format!("That would make your message over {max} characters"));
    }
    Ok(out)
}

/// Whether I may react: in a server Read Message History is needed, and Add Reactions only for an
/// emoji nobody used on that message yet (`there`); DMs (`dm`) always.
fn react_allowed(dm: bool, perms: u64, there: bool) -> Result<(), String> {
    if dm {
        return Ok(());
    }
    if perms & perm::READ_MESSAGE_HISTORY == 0 {
        return Err("You can't react here: Read Message History is missing".into());
    }
    if !there && perms & perm::ADD_REACTIONS == 0 {
        return Err("You can't add reactions here".into());
    }
    Ok(())
}

/// The reaction for `token` of `+token`: a unicode emoji, a `:shortcode:` (unicode first, then
/// `custom(name)`: the wire text of a custom emoji I can use here) or a custom emoji's wire text.
pub(super) fn react_emoji(token: &str, custom: impl Fn(&str) -> Option<String>, usable_id: impl Fn(Id) -> bool) -> Option<Emoji> {
    let wire = match token.strip_prefix(':').and_then(|t| t.strip_suffix(':')) {
        Some(name) => crate::emoji::by_shortcode(name).map(|e| e.as_str().to_owned()).or_else(|| custom(name))?,
        None => token.to_owned(),
    };
    // A custom emoji by wire text goes through the same Nitro / permission gate as the picker.
    super::super::pickers::parse_emoji(&wire).filter(|e| e.id.is_none_or(&usable_id))
}

/// Emoticons Discord turns into emoji (typed as their own word).
const EMOTICONS: &[(&str, &str)] = &[
    (":)", "🙂"),
    (":-)", "🙂"),
    (":(", "🙁"),
    (":-(", "🙁"),
    (":D", "😄"),
    (":-D", "😄"),
    (";)", "😉"),
    (";-)", "😉"),
    (":P", "😛"),
    (":p", "😛"),
    (":-P", "😛"),
    (":O", "😮"),
    (":o", "😮"),
    (":-O", "😮"),
    (":/", "😕"),
    (":-/", "😕"),
    (":|", "😐"),
    (":-|", "😐"),
    (":*", "😘"),
    (":-*", "😘"),
    (":'(", "😢"),
    (">:(", "😠"),
    ("8-)", "😎"),
    ("B-)", "😎"),
    ("<3", "❤️"),
];

/// `text` with every emoticon that stands alone between spaces turned into its emoji; inline
/// code and code blocks stay as typed.
pub(super) fn emoticons(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_code, mut word) = (false, String::new());
    let mut flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        match EMOTICONS.iter().find(|(k, _)| *k == word.as_str()).filter(|_| !in_code) {
            Some((_, e)) => out.push_str(e),
            None => out.push_str(word),
        }
        in_code ^= word.matches('`').count() % 2 == 1;
        word.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// `text` as the tray's `message.txt`.
fn text_file(text: &str) -> PendingFile {
    let bytes: Arc<[u8]> = text.as_bytes().into();
    let size = bytes.len() as u64;
    PendingFile { file: UploadFile { source: UploadSource::Bytes(bytes), filename: "message.txt".into(), spoiler: false, description: None }, size, thumb: None }
}

/// Puts `text` in the tray as `message.txt` (`limit`: the channel's upload limit in bytes).
pub(super) fn attach_text(tray: &mut Tray, text: &str, limit: u64) -> Result<(), String> {
    if tray.files.len() + tray.loading >= MAX_FILES {
        return Err(format!("Up to {MAX_FILES} files per message"));
    }
    let file = text_file(text.trim());
    check_size("message.txt", file.size, limit)?;
    tray.files.push(file);
    Ok(())
}

/// The first paste of this pass that would take a box holding `len` chars over `max`, taken
/// from the input so the box never sees it. None when the text would not fit the tray anyway
/// (then it is pasted as text and the send explains).
pub(super) fn long_paste(ctx: &egui::Context, len: usize, max: usize, tray: &Tray, limit: u64) -> Option<String> {
    if tray.files.len() + tray.loading >= MAX_FILES {
        return None;
    }
    ctx.input_mut(|i| {
        let mut taken = None;
        i.events.retain(|e| match e {
            egui::Event::Paste(s) if taken.is_none() && len + s.chars().count() > max && s.len() as u64 <= limit => {
                taken = Some(s.clone());
                false
            }
            _ => true,
        });
        taken
    })
}

/// A file name the user typed in the tray: no path parts or control chars, None when nothing is left.
pub(super) fn clean_name(name: &str) -> Option<String> {
    let n: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\')).collect();
    let n = n.trim();
    (!n.is_empty()).then(|| n.to_owned())
}

/// Whether "Convert emoticons to emoji" is on (Settings > Chat, default on).
pub(super) fn convert_emoticons(cx: &UiCx<'_>) -> bool {
    cx.state.account.settings.proto_varint(6, &[21], true).is_none_or(|v| v != 0)
}

/// `/tts text` (chat-005): Some(Ok(text)) to send as a spoken message, Some(Err(why)) when I may
/// not, None for any other message. Needs "Allow the /tts command" and, in servers, the
/// Send Text-to-Speech Messages permission; a message with files goes out as typed.
pub(super) fn tts_command(cx: &UiCx<'_>, ch: Id, text: &str, with_files: bool) -> Option<Result<String, String>> {
    let spoken = crate::plugins::voice::tts::parse_command(text).filter(|_| !with_files)?;
    let dm = cx.state.channels.get(&ch).is_some_and(|c| c.guild_id.is_none());
    Some(if !crate::plugins::voice::tts::allowed(cx.state) {
        Err("/tts is off: turn on \"Allow the /tts command\" in Accessibility settings".into())
    } else if !dm && cx.state.channel_permissions(ch) & perm::SEND_TTS_MESSAGES == 0 {
        Err("You can't send /tts messages here".into())
    } else {
        Ok(spoken.to_owned())
    })
}

/// Runs a `Quick` message with the user's Enter: one reaction or one edit, nothing else.
pub(super) fn run_quick(cx: &mut UiCx<'_>, ch: Id, quick: Quick) -> Result<(), String> {
    match quick {
        Quick::React(token) => {
            let dm = cx.state.channels.get(&ch).is_some_and(|c| c.guild_id.is_none());
            // The newest message on screen: the jump window while one is open, else the history.
            let last = super::super::messages::shown(cx.state, ch).last().ok_or_else(|| "There is no message to react to".to_owned())?;
            let state = &*cx.state;
            let custom = |name: &str| {
                pickers::custom_emoji(state, ch).into_iter().flat_map(|(_, _, list)| list).find(|(e, usable)| *usable && e.name == name).map(|(e, _)| pickers::custom_text(e))
            };
            let usable_id = |id: Id| pickers::custom_emoji(state, ch).into_iter().flat_map(|(_, _, list)| list).any(|(e, usable)| usable && e.id == id);
            let emoji = react_emoji(&token, custom, usable_id).ok_or_else(|| format!("{token} is not an emoji you can use here"))?;
            let there = last.reactions.iter().any(|r| super::super::messages::same_emoji(&r.emoji, &emoji));
            react_allowed(dm, state.channel_permissions(ch), there)?;
            cx.cmd.send(Command::AddReaction { channel_id: ch, message_id: last.id, emoji });
        }
        Quick::Substitute { old, new } => {
            let me = cx.state.me.as_ref().map(|u| u.id);
            let last = cx.state.messages.get(&ch).and_then(|c| c.msgs.iter().rev().find(|m| Some(m.author.id) == me && m.can_edit())).ok_or_else(|| "You have no message here to edit".to_owned())?;
            let max = crate::plugins::compose::max_len(cx.state.me.as_ref().map_or(0, |u| u.premium_type));
            let content = substitution(&last.content, &old, &new, max, last.attachments.is_empty(), crate::plugins::chat::outgoing)?;
            let message_id = last.id;
            cx.cmd.send(Command::EditMessage { channel_id: ch, message_id, content });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One pass; the texture changes nobody uploads are dropped.
    fn run(ctx: &egui::Context, raw: egui::RawInput, f: impl FnMut(&mut egui::Ui)) {
        ctx.run_ui(raw, f).textures_delta.clear();
    }

    #[test]
    fn silent_prefix_is_cut_with_its_space() {
        assert_eq!(strip_silent("@silent hello"), Some("hello"));
        assert_eq!(strip_silent("@silent   two\nlines"), Some("two\nlines"));
        assert_eq!(strip_silent("@silent"), None);
        assert_eq!(strip_silent("@silent  "), None);
        assert_eq!(strip_silent("@silentfoo bar"), None);
        assert_eq!(strip_silent("hi @silent there"), None);
        assert_eq!(strip_silent("@everyone"), None);
    }

    #[test]
    fn silent_messages_carry_flag_4096() {
        let nonce = "tools-silent-nonce";
        assert_eq!(crate::plugins::chat::send_flags(nonce), 0);
        crate::plugins::chat::mark_silent(nonce);
        assert_eq!(crate::plugins::chat::send_flags(nonce), 4096);
    }

    #[test]
    fn quick_commands_parse_only_when_they_are_the_whole_message() {
        assert_eq!(parse_quick("+:smile:"), Some(Quick::React(":smile:".into())));
        assert_eq!(parse_quick(" +👍 "), Some(Quick::React("👍".into())));
        assert_eq!(parse_quick("+<:pog:123>"), Some(Quick::React("<:pog:123>".into())));
        assert_eq!(parse_quick("+<a:wave:7>"), Some(Quick::React("<a:wave:7>".into())));
        for not_emoji in ["+<@12>", "+<#34>", "+<https://x.y>", "+<t:1700000000:R>", "+<@&5>"] {
            assert_eq!(parse_quick(not_emoji), None, "{not_emoji}");
        }
        assert_eq!(parse_quick("+1"), None);
        assert_eq!(parse_quick("+ one more"), None);
        assert_eq!(parse_quick("+::"), None);
        assert_eq!(parse_quick("+:a b:"), None);
        assert_eq!(parse_quick("s/teh/the"), Some(Quick::Substitute { old: "teh".into(), new: "the".into() }));
        assert_eq!(parse_quick("s/a b/c d/"), Some(Quick::Substitute { old: "a b".into(), new: "c d".into() }));
        assert_eq!(parse_quick(r"s/a\/b/c"), Some(Quick::Substitute { old: "a/b".into(), new: "c".into() }));
        assert_eq!(parse_quick("s/gone/"), Some(Quick::Substitute { old: "gone".into(), new: String::new() }));
        assert_eq!(parse_quick("s//x"), None);
        assert_eq!(parse_quick("s/a/b/c"), None);
        assert_eq!(parse_quick("s/only"), None);
        assert_eq!(parse_quick("s/a/b\nmore"), None);
        assert_eq!(parse_quick("sorry/a/b"), None);
    }

    #[test]
    fn substitution_replaces_the_first_hit_and_refuses_no_ops() {
        assert_eq!(substitute("teh cat and teh dog", "teh", "the").as_deref(), Some("the cat and teh dog"));
        assert_eq!(substitute("hi", "x", "y"), None);
        assert_eq!(substitute("hi", "hi", "hi"), None);
    }

    #[test]
    fn a_substitution_keeps_the_message_within_its_limits() {
        let id = |s: String| s;
        assert_eq!(substitution("teh cat", "teh", "the", 10, true, id).as_deref(), Ok("the cat"));
        assert_eq!(substitution("teh cat", "dog", "the", 10, true, id), Err("\"dog\" is not in your last message".into()));
        assert_eq!(substitution("hi", "hi", " ", 10, true, id), Err("That would leave your message empty".into()));
        assert_eq!(substitution("hi", "hi", " ", 10, false, id).as_deref(), Ok(" "), "an attachment keeps it alive");
        assert_eq!(substitution("ab", "a", "xxxxxxxxxx", 5, true, id), Err("That would make your message over 5 characters".into()));
        assert_eq!(substitution("ab", "a", "xxx", 5, true, id).as_deref(), Ok("xxxb"), "exactly at the limit is fine");
        // ClearURLs may shorten it back under the limit.
        assert!(substitution("ab", "a", "xxxxxxxxxx", 5, true, |s| s.replace('x', "")).is_ok());
    }

    #[test]
    fn reacting_needs_history_and_a_new_emoji_needs_add_reactions() {
        let (h, a) = (perm::READ_MESSAGE_HISTORY, perm::ADD_REACTIONS);
        assert!(react_allowed(false, h | a, false).is_ok());
        assert!(react_allowed(false, h, true).is_ok(), "joining an existing reaction needs no Add Reactions");
        assert_eq!(react_allowed(false, h, false), Err("You can't add reactions here".into()));
        assert!(react_allowed(false, a, true).unwrap_err().contains("Read Message History"));
        assert!(react_allowed(true, 0, false).is_ok(), "DMs");
    }

    #[test]
    fn reactions_resolve_unicode_shortcodes_and_custom_emoji() {
        let custom = |n: &str| (n == "pog").then(|| "<:pog:42>".to_owned());
        let any = |_: Id| true;
        assert_eq!(react_emoji("👍", custom, any).and_then(|e| e.name).as_deref(), Some("👍"));
        assert_eq!(react_emoji(":+1:", custom, any).and_then(|e| e.name).as_deref(), Some("👍"));
        let pog = react_emoji(":pog:", custom, any).unwrap();
        assert_eq!((pog.id.map(|i| i.0), pog.name.as_deref()), (Some(42), Some("pog")));
        assert!(react_emoji(":nope:", custom, any).is_none());
        assert!(react_emoji("<a:wave:7>", custom, any).is_some_and(|e| e.animated));
        assert_eq!(react_emoji(":slight_smile:", custom, any).and_then(|e| e.name).as_deref(), Some("🙂"));
        let only_42 = |id: Id| id.0 == 42;
        assert!(react_emoji("<:pog:42>", custom, only_42).is_some());
        assert!(react_emoji("<a:wave:7>", custom, only_42).is_none(), "wire text of an emoji I may not use");
    }

    #[test]
    fn emoticons_become_emoji_only_as_words_and_never_in_code() {
        assert_eq!(emoticons("hi :) bye"), "hi 🙂 bye");
        assert_eq!(emoticons(":)\n<3 :D"), "🙂\n❤️ 😄");
        assert_eq!(emoticons("https://x.org :/"), "https://x.org 😕");
        assert_eq!(emoticons("a:)b :)) 8)x Option B)"), "a:)b :)) 8)x Option B)");
        assert_eq!(emoticons("`:)` :)"), "`:)` 🙂");
        assert_eq!(emoticons("``` :) ``` :)"), "``` :) ``` 🙂");
        assert_eq!(emoticons("  two  spaces :( "), "  two  spaces 🙁 ");
    }

    #[test]
    fn long_text_becomes_a_txt_file_within_the_tray_limits() {
        let mut tray = Tray::default();
        attach_text(&mut tray, "  héllo 
", 100).unwrap();
        let f = &tray.files[0];
        assert_eq!((f.file.filename.as_str(), f.size), ("message.txt", 6));
        assert!(matches!(&f.file.source, UploadSource::Bytes(b) if b[..] == *"héllo".as_bytes()));
        assert_eq!(attach_text(&mut tray, "0123456789", 5), Err("message.txt is over the 5 B limit".into()));
        tray.loading = MAX_FILES;
        assert!(attach_text(&mut tray, "x", 100).is_err(), "no free slot");
    }

    #[test]
    fn a_paste_over_the_limit_is_taken_once() {
        let ctx = egui::Context::default();
        let tray = Tray::default();
        let raw = || egui::RawInput { events: vec![egui::Event::Paste("a".repeat(30)), egui::Event::Paste("b".into())], ..Default::default() };
        run(&ctx, raw(), |ui| {
            assert_eq!(long_paste(ui.ctx(), 0, 100, &tray, 1 << 20), None, "fits");
        });
        run(&ctx, raw(), |ui| {
            assert_eq!(long_paste(ui.ctx(), 80, 100, &tray, 1 << 20), Some("a".repeat(30)), "box 80 + 30 > 100");
            assert_eq!(long_paste(ui.ctx(), 80, 100, &tray, 1 << 20), None, "taken: the second paste fits");
            assert!(ui.input(|i| i.events.iter().filter(|e| matches!(e, egui::Event::Paste(_))).count()) == 1);
        });
        run(&ctx, raw(), |ui| assert_eq!(long_paste(ui.ctx(), 80, 100, &tray, 10), None, "over the upload limit: stays text"));
    }

    #[test]
    fn typed_file_names_lose_paths_and_control_chars() {
        assert_eq!(clean_name("  report.pdf "), Some("report.pdf".into()));
        assert_eq!(clean_name("../etc/pa\\ss\twd"), Some("..etcpasswd".into()));
        assert_eq!(clean_name(" / \n"), None);
    }
}
