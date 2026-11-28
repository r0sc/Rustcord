//! The built-in slash commands (extra-005): a "Built-in" group in the `/` picker next to the
//! apps' commands. Picking one opens its fields like any command; Enter runs it here, never as
//! an interaction.
//!
//! - Text: `/shrug`, `/tableflip`, `/unflip` (a face after the optional message), `/me`
//!   (italic), `/spoiler` (hidden). They go out as one ordinary message, with the box's slowmode
//!   and length rules.
//! - `/nick [member] nickname`: the same write as the member menu's Change nickname.
//! - `/kick` and `/ban member [reason]`: open the member menu's confirmation dialog with the
//!   reason filled in; nothing is sent until its button is clicked.
//! - `/timeout member duration [reason]`: the member menu's Timeout (the duration "Remove
//!   timeout" lifts one).
//! - `/thread`: the new-thread dialog.
//!
//! Every command that acts on someone is shown only with the permission for it and checked again
//! with the member menu's gate (`account_check`, `CommunityCommand::check`) on Enter; two-factor
//! questions come from the backend's usual prompt.
//! OWNERSHIP: composer engineer.

use crate::api::apps::Choice;
use crate::backend::{AccountCommand, CommandOption, CommunityCommand, Command, IndexApp, OptionValue, Slash, TIMEOUT_PRESETS, option_kind as k};
use crate::model::{perm, Id};
use crate::ui::UiCx;
use serde_json::Value;
use std::sync::OnceLock;

/// The "app" the built-in commands belong to. Not a real application id.
pub(super) const APP: Id = Id(1);
/// Longest nickname Discord takes.
const NICK_MAX: u32 = 32;

/// The group's heading and rail entry.
pub(super) fn app() -> &'static IndexApp {
    static APP_INFO: OnceLock<IndexApp> = OnceLock::new();
    APP_INFO.get_or_init(|| IndexApp { id: APP, name: "Built-in".into(), icon: None, bot_id: None })
}

fn opt(kind: u8, name: &str, required: bool, description: &str) -> CommandOption {
    CommandOption { name: name.into(), shown: name.into(), description: description.into(), kind, required, ..Default::default() }
}

/// Every built-in command, in the order the empty `/` lists them.
pub(super) fn all() -> &'static [Slash] {
    static LIST: OnceLock<Vec<Slash>> = OnceLock::new();
    LIST.get_or_init(|| {
        let message = |required| CommandOption { max_length: Some(1900), ..opt(k::STRING, "message", required, "Your message") };
        let reason = || CommandOption { max_length: Some(512), ..opt(k::STRING, "reason", false, "Why (shown in the audit log)") };
        let member = |what: &str| opt(k::USER, "member", true, what);
        let durations = TIMEOUT_PRESETS.iter().map(|(secs, label)| Choice { name: (*label).into(), value: Value::String(secs.to_string()) });
        let duration = CommandOption { choices: durations.chain([Choice { name: "Remove the timeout".into(), value: Value::String("0".into()) }]).collect(), ..opt(k::STRING, "duration", true, "How long") };
        let nick = CommandOption { max_length: Some(NICK_MAX), min_length: Some(1), ..opt(k::STRING, "nickname", false, "The new nickname (leave it out to reset it)") };
        // (name, description, options, permission it needs, works in DMs)
        #[allow(clippy::type_complexity)]
        let rows: Vec<(&str, &str, Vec<CommandOption>, Option<u64>, bool)> = vec![
            ("shrug", "Adds a shrug face to your message", vec![message(false)], None, true),
            ("tableflip", "Adds a table flip to your message", vec![message(false)], None, true),
            ("unflip", "Adds a table back up to your message", vec![message(false)], None, true),
            ("me", "Shows your message in italics", vec![message(true)], None, true),
            ("spoiler", "Hides your message behind a spoiler", vec![message(true)], None, true),
            ("nick", "Change your nickname here, or a member's", vec![nick, opt(k::USER, "member", false, "Whose nickname (yours when empty)")], None, false),
            ("thread", "Start a thread in this channel", vec![], Some(perm::CREATE_PUBLIC_THREADS), false),
            ("timeout", "Time a member out, or lift it", vec![member("Who"), duration, reason()], Some(perm::MODERATE_MEMBERS), false),
            ("kick", "Kick a member (you confirm first)", vec![member("Who"), reason()], Some(perm::KICK_MEMBERS), false),
            ("ban", "Ban a member (you confirm first)", vec![member("Who"), reason()], Some(perm::BAN_MEMBERS), false),
        ];
        rows.into_iter()
            .zip(1u64..)
            .map(|((name, description, options, needs, dm), id)| Slash {
                id: Id(id),
                app: APP,
                path: vec![name.into()],
                shown: vec![name.into()],
                description: description.into(),
                required: options.iter().filter(|o| o.required).map(|o| o.name.clone()).collect(),
                options,
                needs,
                dm_permission: dm,
                ..Default::default()
            })
            .collect()
    })
}

/// Whether `c` is listed where `perms` (in a server when `guild`) are mine: the permission it
/// needs, and for /nick either of the two nickname permissions. Run again on Enter.
pub(super) fn listed(guild: bool, perms: u64, c: &Slash) -> bool {
    if !guild {
        return c.dm_permission;
    }
    let admin = perms & perm::ADMINISTRATOR != 0;
    match c.path.first().map(String::as_str) {
        Some("nick") => admin || perms & (perm::CHANGE_NICKNAME | perm::MANAGE_NICKNAMES) != 0,
        _ => c.needs.is_none_or(|n| admin || perms & n == n),
    }
}

/// The text a text command sends, or None for the commands that do something else. `message`
/// is the trimmed option.
pub(super) fn text_of(name: &str, message: &str) -> Option<String> {
    let with = |face: &str| if message.is_empty() { face.to_owned() } else { format!("{message} {face}") };
    Some(match name {
        // The backslash and the underscores are escaped so Discord's markdown leaves the face whole.
        "shrug" => with("¯\\\\\\_(ツ)\\_/¯"),
        "tableflip" => with("(╯°□°)╯︵ ┻━┻"),
        "unflip" => with("┬─┬ノ( º _ ºノ)"),
        "me" => format!("_{message}_"),
        "spoiler" => format!("||{message}||"),
        _ => return None,
    })
}

fn string<'a>(options: &'a [OptionValue], name: &str) -> Option<&'a str> {
    options.iter().find(|o| o.name == name).and_then(|o| o.value.as_str())
}

fn member(options: &[OptionValue], name: &str) -> Option<Id> {
    string(options, name).and_then(|s| s.parse().ok()).map(Id)
}

/// A reason as the member menu sends it: trimmed, None when empty.
fn reason(options: &[OptionValue]) -> Option<String> {
    string(options, "reason").map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned)
}

/// Runs the built-in command `name` with its checked `options` on the user's Enter. `Err` is
/// what the box says (the draft stays).
pub(super) fn run(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, name: &str, options: &[OptionValue]) -> Result<(), String> {
    if let Some(text) = text_of(name, string(options, "message").map_or("", str::trim)) {
        return send_text(cx, ch, guild_id, &text);
    }
    let server = guild_id.ok_or_else(|| format!("/{name} works in servers only"))?;
    match name {
        "nick" => {
            let me = cx.state.me.as_ref().map(|u| u.id);
            let target = member(options, "member").filter(|m| Some(*m) != me);
            let nick = string(options, "nickname").map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
            let cmd = match target {
                Some(user_id) => AccountCommand::SetNick { guild_id: server, user_id, nick },
                None => AccountCommand::SetMyNick { guild_id: server, nick },
            };
            cx.state.account_check(&cmd).map_err(|why| why.to_string())?;
            cx.cmd.send(Command::Account(cmd));
            cx.view.toast("Changing the nickname…", false);
        }
        "kick" | "ban" => {
            let user_id = member(options, "member").ok_or("Pick a member from the list")?;
            let ban = name == "ban";
            let cmd = if ban {
                AccountCommand::BanMember { guild_id: server, user_id, reason: None, delete_message_seconds: 0 }
            } else {
                AccountCommand::KickMember { guild_id: server, user_id, reason: None }
            };
            cx.state.account_check(&cmd).map_err(|why| why.to_string())?;
            // The dialog is the confirmation, with the same ban / kick / 2FA path as the member menu.
            crate::ui::server_menu::open(cx, crate::ui::Modal::Moderate { guild_id: server, user_id, ban });
            cx.view.server_menu_ui.text = reason(options).unwrap_or_default();
        }
        "timeout" => {
            let user_id = member(options, "member").ok_or("Pick a member from the list")?;
            let secs = string(options, "duration").and_then(|s| s.parse::<u32>().ok()).ok_or("Pick a duration from the list")?;
            let cmd = CommunityCommand::Timeout { guild_id: server, user_id, secs: Some(secs).filter(|s| *s > 0), reason: reason(options) };
            cmd.check(cx.state)?;
            cx.cmd.send(Command::Community(cmd));
            cx.view.toast(if secs > 0 { "Timing the member out…" } else { "Lifting the timeout…" }, false);
        }
        "thread" => {
            if cx.state.channel_permissions(ch) & perm::CREATE_PUBLIC_THREADS == 0 {
                return Err("You can't start threads here".into());
            }
            crate::ui::threads::open_create(cx, ch, None);
        }
        _ => return Err(format!("/{name} is not a command")),
    }
    Ok(())
}

/// One ordinary message, under the box's own rules.
fn send_text(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, text: &str) -> Result<(), String> {
    let max_len = crate::plugins::compose::max_len(cx.state.me.as_ref().map_or(0, |u| u.premium_type));
    let content = super::prepare_send(text, false, max_len).ok_or_else(|| format!("Message is over {max_len} characters"))?;
    if super::slowmode_wait(cx, ch).max(super::cooldown_ms(cx, ch, std::time::Instant::now())) > 0 {
        return Err("Slowmode is on: try again in a moment".into());
    }
    super::send(cx, ch, guild_id, content, Vec::new(), false, false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(n: &str) -> &'static Slash {
        all().iter().find(|c| c.path[0] == n).unwrap()
    }

    #[test]
    fn text_commands_build_one_message() {
        assert_eq!(text_of("shrug", "").as_deref(), Some("¯\\\\\\_(ツ)\\_/¯"));
        assert_eq!(text_of("shrug", "oh well").as_deref(), Some("oh well ¯\\\\\\_(ツ)\\_/¯"));
        assert_eq!(text_of("tableflip", "no").as_deref(), Some("no (╯°□°)╯︵ ┻━┻"));
        assert_eq!(text_of("unflip", "").as_deref(), Some("┬─┬ノ( º _ ºノ)"));
        assert_eq!(text_of("me", "waves").as_deref(), Some("_waves_"));
        assert_eq!(text_of("spoiler", "twist").as_deref(), Some("||twist||"));
        assert_eq!(text_of("kick", "x"), None, "acting commands send no text");
    }

    #[test]
    fn the_list_is_unique_and_names_what_it_needs() {
        let ids: std::collections::HashSet<_> = all().iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), all().len());
        assert!(all().iter().all(|c| c.app == APP && c.path == c.shown));
        assert_eq!(named("kick").required, ["member"]);
        assert_eq!(named("timeout").required, ["member", "duration"]);
        assert_eq!(named("timeout").options[1].choices.len(), TIMEOUT_PRESETS.len() + 1);
        assert_eq!(named("me").required, ["message"]);
        assert!(named("shrug").required.is_empty());
    }

    #[test]
    fn commands_are_listed_only_where_i_may_use_them() {
        let (kick, nick, shrug, thread) = (named("kick"), named("nick"), named("shrug"), named("thread"));
        assert!(listed(true, 0, shrug) && listed(false, 0, shrug), "text works everywhere");
        assert!(!listed(true, 0, kick) && listed(true, perm::KICK_MEMBERS, kick) && listed(true, perm::ADMINISTRATOR, kick));
        assert!(!listed(true, perm::BAN_MEMBERS, kick), "another permission is not enough");
        assert!(!listed(true, 0, nick) && listed(true, perm::CHANGE_NICKNAME, nick) && listed(true, perm::MANAGE_NICKNAMES, nick));
        assert!(!listed(false, perm::ADMINISTRATOR, kick) && !listed(false, 0, nick) && !listed(false, 0, thread), "server only");
    }

    #[test]
    fn options_read_back_as_the_box_checked_them() {
        let v = |name: &str, value: Value| OptionValue { name: name.into(), kind: k::STRING, value };
        let opts = [v("member", Value::String("42".into())), v("reason", Value::String("  spam  ".into()))];
        assert_eq!(member(&opts, "member"), Some(Id(42)));
        assert_eq!(reason(&opts).as_deref(), Some("spam"));
        assert_eq!(reason(&[v("reason", Value::String("  ".into()))]), None);
    }
}
