//! The navigation keys beside Back and Forward (Ctrl+Alt+A, Ctrl+Shift+Alt+V, Ctrl+Shift+Alt+Up / Down,
//! Ctrl+Shift+N, Ctrl+Shift+T, Ctrl+[ or Ctrl+', Ctrl+Shift+H); each does what clicking its control does.
//! OWNERSHIP: navigation (docs/ARCHITECTURE.md).

/// Consumes every press of `k` this pass, repeats too (a focused text field never sees them), with
/// exactly its modifiers (Alt+Right is not Ctrl+Alt+Right); true when one was a new press.
pub(super) fn press(ctx: &egui::Context, k: &egui::KeyboardShortcut) -> bool {
    ctx.input_mut(|i| {
        let mut new = false;
        i.events.retain(|e| match e {
            egui::Event::Key { key, pressed: true, repeat, modifiers, .. } if *key == k.logical_key && modifiers.matches_exact(k.modifiers) => {
                new |= !repeat;
                false
            }
            _ => true,
        });
        new
    })
}

use super::super::user_settings::{Bind, shortcut};
use super::super::{Modal, UiCx, ViewState, dm_call, friends, server_menu, sidebar};
use crate::model::{Id, channel_type as ct};
use crate::state::AppState;
use egui::{Key, KeyboardShortcut, Modifiers};

/// The keys of the leftover list, each the same as clicking its control.
const EXTRA: [Bind; 8] = [Bind::BackToVoice, Bind::JumpToCall, Bind::PrevMention, Bind::NextMention, Bind::AddServer, Bind::NewGroupDm, Bind::StartCall, Bind::Help];

/// The help center, as a link to Discord's page.
const HELP: &str = "https://support.discord.com/hc/en-us";

/// Ctrl+' also starts the call, as Ctrl+[ does.
const START_CALL_ALT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Quote);

/// The navigation keys that are not Back and Forward; not under a settings page or a dialog.
pub(super) fn run(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if cx.view.chat_hidden() {
        return;
    }
    let hit = EXTRA.into_iter().find(|&b| shortcut(cx.settings, b).is_some_and(|k| press(ctx, &k)));
    let hit = hit.or_else(|| (alt_free(cx.settings) && press(ctx, &START_CALL_ALT)).then_some(Bind::StartCall));
    if let Some(b) = hit {
        act(ctx, cx, b);
    }
}

/// Ctrl+' belongs to Start call only while that bind has its default key and no other bind took it.
fn alt_free(s: &crate::config::Settings) -> bool {
    shortcut(s, Bind::StartCall) == shortcut_default(Bind::StartCall) && Bind::ALL.into_iter().filter(|&b| b != Bind::StartCall).all(|b| shortcut(s, b) != Some(START_CALL_ALT))
}

fn shortcut_default(b: Bind) -> Option<KeyboardShortcut> {
    shortcut(&crate::config::Settings::default(), b)
}

fn act(ctx: &egui::Context, cx: &mut UiCx<'_>, b: Bind) {
    match b {
        // The voice panel's channel name and the title bar's call pill: open the call's channel.
        Bind::BackToVoice | Bind::JumpToCall => match cx.state.voice.channel_id {
            Some(ch) => {
                cx.state.select_channel(ch);
                sidebar::reveal(ctx, ch);
            }
            None => cx.view.toast("You are not in a call", false),
        },
        Bind::PrevMention | Bind::NextMention => match next_mention(cx.state, cx.view, &cx.settings.pinned_channels, b == Bind::NextMention) {
            Some(c) => {
                cx.state.select_channel(c);
                sidebar::reveal(ctx, c);
            }
            None => cx.view.toast("No other channel here has a mention", false),
        },
        Bind::AddServer => server_menu::open(cx, Modal::JoinServer),
        Bind::NewGroupDm => friends::open_group_dm(cx),
        Bind::StartCall => match cx.state.selected_channel.filter(|&c| can_call_here(cx.state, c)) {
            Some(ch) => dm_call::open_and_join(cx, ch, false),
            None if cx.state.selected_channel.is_some_and(|c| cx.state.voice.channel_id == Some(c)) => cx.view.toast("You are already in this call", false),
            None => cx.view.toast("Open a direct message to start a call", false),
        },
        Bind::Help => ctx.open_url(egui::OpenUrl::new_tab(HELP)),
        _ => {}
    }
}

/// The DM chat header shows Start Voice Call: a direct message or group, not a request, not the call I am in.
fn can_call_here(s: &AppState, ch: Id) -> bool {
    s.channels.get(&ch).is_some_and(crate::model::Channel::is_dm_like) && s.voice.channel_id != Some(ch) && !s.is_message_request(ch)
}

/// The next (`down`) or previous entry of `list` after `at` that `ok` accepts, wrapping around.
fn pick(list: &[Id], at: Option<Id>, down: bool, ok: impl Fn(Id) -> bool) -> Option<Id> {
    let n = list.len();
    let order: Vec<usize> = match at.and_then(|a| list.iter().position(|&x| x == a)) {
        Some(p) if down => (1..n).map(|i| (p + i) % n).collect(),
        Some(p) => (1..n).map(|i| (p + n - i) % n).collect(),
        None if down => (0..n).collect(),
        None => (0..n).rev().collect(),
    };
    order.into_iter().map(|i| list[i]).find(|&x| ok(x))
}

/// The channel Ctrl+Shift+Alt+Up / Down lands on: the next one with a mention in the open server's
/// list or the DM list, voice channels left out (a click there joins).
fn next_mention(s: &AppState, v: &ViewState, pinned: &[Id], down: bool) -> Option<Id> {
    let list = match s.selected_guild {
        Some(g) => sidebar::listed_channels(s, v, g, pinned),
        None => sidebar::listed_dms(s, v).0,
    };
    pick(&list, s.selected_channel, down, |id| {
        s.mention_count(id) > 0 && s.channels.get(&id).is_some_and(|c| !matches!(c.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE) && (c.is_text_chat() || matches!(c.kind, ct::GUILD_FORUM | ct::GUILD_MEDIA)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mention_keys_wrap_and_skip_channels_without_one() {
        let list = [Id(1), Id(2), Id(3), Id(4)];
        let with = |x: Id| x == Id(1) || x == Id(3);
        assert_eq!(pick(&list, Some(Id(1)), true, with), Some(Id(3)));
        assert_eq!(pick(&list, Some(Id(3)), true, with), Some(Id(1)), "wraps");
        assert_eq!(pick(&list, Some(Id(3)), false, with), Some(Id(1)));
        assert_eq!(pick(&list, Some(Id(2)), false, with), Some(Id(1)));
        assert_eq!(pick(&list, None, true, with), Some(Id(1)));
        assert_eq!(pick(&list, None, false, with), Some(Id(3)));
        assert_eq!(pick(&list, Some(Id(1)), true, |x| x == Id(1)), None, "only the open one has a mention");
    }

    #[test]
    fn ctrl_quote_follows_start_call_and_yields_to_another_bind() {
        let mut s = crate::config::Settings::default();
        assert!(alt_free(&s));
        s.keybinds.insert("start_call".into(), String::new());
        assert!(!alt_free(&s), "cleared Start call key");
        let mut t = crate::config::Settings::default();
        t.keybinds.insert("help".into(), "Ctrl+Quote".into());
        assert!(!alt_free(&t), "another bind has Ctrl+'");
    }

    #[test]
    fn the_leftover_keys_have_their_defaults() {
        let s = crate::config::Settings::default();
        let want = [
            (Bind::BackToVoice, Modifiers::COMMAND | Modifiers::ALT, Key::A),
            (Bind::JumpToCall, Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT, Key::V),
            (Bind::PrevMention, Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT, Key::ArrowUp),
            (Bind::NextMention, Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT, Key::ArrowDown),
            (Bind::AddServer, Modifiers::COMMAND | Modifiers::SHIFT, Key::N),
            (Bind::NewGroupDm, Modifiers::COMMAND | Modifiers::SHIFT, Key::T),
            (Bind::StartCall, Modifiers::COMMAND, Key::OpenBracket),
            (Bind::Help, Modifiers::COMMAND | Modifiers::SHIFT, Key::H),
        ];
        for (b, m, k) in want {
            assert_eq!(shortcut(&s, b), Some(KeyboardShortcut::new(m, k)), "{b:?}");
            assert!(EXTRA.contains(&b));
        }
    }

    #[test]
    fn a_call_starts_only_in_a_direct_message_that_is_not_the_open_call() {
        use crate::model::Channel;
        let mut s = AppState::default();
        let ch = |id, kind| Channel { id: Id(id), kind, ..Default::default() };
        for c in [ch(1, ct::DM), ch(2, ct::GROUP_DM), ch(3, ct::GUILD_TEXT)] {
            s.channels.insert(c.id, c);
        }
        assert!(can_call_here(&s, Id(1)) && can_call_here(&s, Id(2)));
        assert!(!can_call_here(&s, Id(3)), "a server channel has no call button");
        s.voice.channel_id = Some(Id(1));
        assert!(!can_call_here(&s, Id(1)), "already in it");
        assert!(!can_call_here(&s, Id(9)), "unknown channel");
    }
}
