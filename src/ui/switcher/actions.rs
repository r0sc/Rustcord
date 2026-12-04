//! The switcher's actions (`>` in Ctrl+K): status, voice, the open server or channel and the app,
//! each run through the code its button already uses. Local state only; no request of its own.
//! Adding one: a variant, then its line in `available`, `label`, `icon`, `keybind` and `run`.
//! OWNERSHIP: navigation (docs/ARCHITECTURE.md).

use super::{Info, score};
use crate::config::Design;
use crate::spaces::Space;
use crate::model::{Id, UserStatus, channel_type as ct};
use crate::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::user_settings::{Bind, shortcut};
use crate::ui::{Modal, UiCx, server_menu, sidebar, user_settings};

/// What a `>` result does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum Action {
    Status(UserStatus),
    /// Do not disturb, ending by itself after an hour.
    DndHour,
    JoinVoice(Id),
    Disconnect,
    /// The microphone: mute, or unmute.
    Mute,
    Deafen,
    MuteServer,
    MuteChannel,
    MarkServerRead,
    /// The Unreads page.
    CatchUp,
    /// The Clean up servers window.
    CleanUp,
    /// Show only this space's servers; none: all servers.
    Space(Option<u64>),
    FocusMode,
    /// Switch to this design.
    Design(Design),
    StreamerMode,
}

/// What the actions depend on, read once per pass (plain data, so tests need no UI).
pub(super) struct Env<'a> {
    pub state: &'a AppState,
    pub mute: bool,
    pub deaf: bool,
    pub focus: bool,
    pub streamer: bool,
    pub design: Design,
    pub spaces: &'a [Space],
    pub active_space: Option<u64>,
}

impl<'a> Env<'a> {
    pub fn of(cx: &'a UiCx<'_>) -> Self {
        Self {
            state: cx.state,
            mute: cx.view.self_mute,
            deaf: cx.view.self_deaf,
            focus: cx.view.focus_mode,
            streamer: cx.settings.streamer.enabled,
            design: cx.settings.design.unwrap_or_default(),
            spaces: &cx.settings.spaces,
            active_space: cx.settings.active_space,
        }
    }

    /// The muted mic as the user panel shows it: deafening mutes too.
    fn mic_off(&self) -> bool {
        self.mute || self.deaf
    }

    /// The channel "this channel" means: any open one but a thread (its mute is another setting).
    fn channel(&self) -> Option<Id> {
        self.state.selected_channel.filter(|c| self.state.channels.get(c).is_some_and(|c| !c.is_thread()))
    }
}

/// The actions that apply now, in the order they are listed.
fn available(e: &Env<'_>) -> Vec<Action> {
    let s = e.state;
    let mut v: Vec<Action> = [UserStatus::Online, UserStatus::Idle, UserStatus::Dnd, UserStatus::Invisible].into_iter().filter(|&u| s.chat.my_status != Some(u)).map(Action::Status).collect();
    v.push(Action::DndHour);
    if let Some(g) = s.selected_guild {
        let mut rooms: Vec<_> = s.channels.values().filter(|c| c.guild_id == Some(g) && matches!(c.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE)).collect();
        rooms.retain(|c| s.voice.channel_id != Some(c.id) && s.can_view(c.id) && s.join_block(c.id).is_none());
        rooms.sort_by_key(|c| (c.position, c.id.0));
        v.extend(rooms.into_iter().map(|c| Action::JoinVoice(c.id)));
    }
    if s.voice.channel_id.is_some() {
        v.push(Action::Disconnect);
    }
    v.extend([Action::Mute, Action::Deafen]);
    if let Some(g) = s.selected_guild {
        v.push(Action::MuteServer);
        if s.channels.values().any(|c| c.guild_id == Some(g) && s.is_unread(c.id)) {
            v.push(Action::MarkServerRead);
        }
    }
    if e.channel().is_some() {
        v.push(Action::MuteChannel);
    }
    v.push(Action::CatchUp);
    v.push(Action::CleanUp);
    if e.active_space.is_some() {
        v.push(Action::Space(None));
    }
    v.extend(e.spaces.iter().filter(|p| e.active_space != Some(p.id)).map(|p| Action::Space(Some(p.id))));
    v.push(Action::FocusMode);
    v.push(Action::Design(if e.design == Design::Rustcord { Design::Discord } else { Design::Rustcord }));
    v.push(Action::StreamerMode);
    v
}

fn label(e: &Env<'_>, a: Action) -> String {
    let (s, on) = (e.state, |b: bool, yes: &'static str, no: &'static str| if b { yes } else { no });
    match a {
        Action::Status(u) => format!("Set status to {}", sidebar::status_label(u)),
        Action::DndHour => "Do not disturb for 1 hour".into(),
        Action::JoinVoice(c) => format!("Join {}", s.channel_name(c)),
        Action::Disconnect => "Disconnect from voice".into(),
        Action::Mute => on(e.mic_off(), "Unmute microphone", "Mute microphone").into(),
        Action::Deafen => on(e.deaf, "Undeafen", "Deafen").into(),
        Action::MuteServer => on(server_menu::is_muted(s, s.selected_guild, None), "Unmute this server", "Mute this server").into(),
        Action::MuteChannel => {
            let dm = s.selected_guild.is_none();
            let noun = if dm { "conversation" } else { "channel" };
            let muted = server_menu::is_muted(s, s.selected_guild, e.channel());
            format!("{} this {noun}", on(muted, "Unmute", "Mute"))
        }
        Action::MarkServerRead => "Mark this server as read".into(),
        Action::CatchUp => "Catch up".into(),
        Action::CleanUp => "Clean up servers".into(),
        Action::Space(None) => "Show all servers".into(),
        Action::Space(Some(id)) => format!("Switch to space: {}", e.spaces.iter().find(|p| p.id == id).map_or("", |p| &p.name)),
        Action::FocusMode => on(e.focus, "Turn off focus mode", "Turn on focus mode").into(),
        Action::Design(Design::Rustcord) => "Switch to the Rustcord design".into(),
        Action::Design(Design::Discord) => "Switch to the Discord design".into(),
        Action::StreamerMode => on(e.streamer, "Turn off streamer mode", "Turn on streamer mode").into(),
    }
}

/// The key that does the same, if the action has one.
fn keybind(a: Action) -> Option<Bind> {
    match a {
        Action::Disconnect => Some(Bind::Disconnect),
        Action::Mute => Some(Bind::ToggleMute),
        Action::Deafen => Some(Bind::ToggleDeafen),
        Action::MarkServerRead => Some(Bind::MarkServerRead),
        Action::FocusMode => Some(Bind::FocusMode),
        Action::StreamerMode => Some(Bind::ToggleStreamerMode),
        _ => None,
    }
}

/// The actions whose label matches `q` (the text after `>`), best first; all of them for no text.
pub(super) fn find(e: &Env<'_>, q: &str) -> Vec<Action> {
    let q = q.trim().to_lowercase();
    let mut found: Vec<(u32, Action)> = available(e).into_iter().filter_map(|a| Some((if q.is_empty() { 0 } else { score(&label(e, a), &q)? }, a))).collect();
    found.sort_by_key(|(sc, _)| std::cmp::Reverse(*sc));
    found.into_iter().map(|(_, a)| a).collect()
}

/// The row's text: the label, and the key on the right.
pub(super) fn info(ctx: &egui::Context, cx: &UiCx<'_>, a: Action) -> Info {
    let key = keybind(a).and_then(|b| shortcut(cx.settings, b)).map(|k| ctx.format_shortcut(&k));
    Info { name: label(&Env::of(cx), a), kind: "action", context: key, unread: false, mentions: 0 }
}

/// The icon for the row's left slot; a status is drawn as its dot by the caller.
pub(super) fn icon(e: &Env<'_>, a: Action) -> Icon {
    match a {
        // A status is drawn as its dot (`status_of`).
        Action::Status(_) => Icon::Person,
        Action::Design(_) => Icon::Desktop,
        Action::DndHour => Icon::Clock,
        Action::JoinVoice(_) => Icon::Voice,
        Action::Disconnect => Icon::Hangup,
        Action::Mute if e.mic_off() => Icon::MicOff,
        Action::Mute => Icon::Mic,
        Action::Deafen if e.deaf => Icon::Deafened,
        Action::Deafen => Icon::Headphones,
        Action::MuteServer | Action::MuteChannel => Icon::BellOff,
        Action::MarkServerRead => Icon::Check,
        Action::CatchUp => Icon::Inbox,
        Action::CleanUp => Icon::Archive,
        Action::Space(_) => Icon::Grip,
        Action::FocusMode => Icon::Expand,
        Action::StreamerMode => Icon::Streaming,
    }
}

/// The status a row shows as its dot instead of an icon.
pub(super) fn status_of(a: Action) -> Option<UserStatus> {
    match a {
        Action::Status(u) => Some(u),
        _ => None,
    }
}

/// Does what the action's own button does, and says so for what shows no change.
pub(super) fn run(ctx: &egui::Context, cx: &mut UiCx<'_>, a: Action) {
    let (g, ch) = (cx.state.selected_guild, Env::of(cx).channel());
    match a {
        Action::Status(u) => {
            if user_settings::set_status(cx, u, None) {
                cx.view.toast(format!("Your status is {}", sidebar::status_label(u)), false);
            }
        }
        Action::DndHour => user_settings::dnd_for_hour(cx),
        Action::JoinVoice(c) => sidebar::channels::join_voice(cx, c),
        Action::Disconnect => cx.cmd.send(crate::backend::Command::LeaveVoice),
        Action::Mute | Action::Deafen => crate::ui::call::toggle_mute(cx, a == Action::Mute),
        Action::MuteServer => {
            let mute = !server_menu::is_muted(cx.state, g, None);
            server_menu::set_muted(cx, g, None, mute);
        }
        Action::MuteChannel => {
            let mute = !server_menu::is_muted(cx.state, g, ch);
            server_menu::set_muted(cx, g, ch, mute);
        }
        Action::MarkServerRead => {
            if let Some(g) = g {
                server_menu::mark_server_read(cx, g);
            }
        }
        Action::CatchUp => crate::ui::unreads::open(cx),
        Action::CleanUp => cx.view.modal = Some(Modal::Cleanup),
        Action::Space(id) => {
            cx.settings.active_space = id;
            save(cx);
        }
        Action::FocusMode => super::toggle_focus(ctx, cx),
        Action::Design(d) => {
            crate::ui::glass::switch_design(ctx, cx, d);
            save(cx);
        }
        Action::StreamerMode => {
            user_settings::toggle_streamer(cx);
            save(cx);
        }
    }
}

fn save(cx: &mut UiCx<'_>) {
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        AppState::from_snapshot(serde_json::from_str(include_str!("../../../tests/fixtures/home/cache/snapshot.json")).unwrap())
    }

    fn env(s: &AppState) -> Env<'_> {
        Env { state: s, mute: false, deaf: false, focus: false, streamer: false, design: Design::Discord, spaces: &[], active_space: None }
    }

    fn labels(e: &Env<'_>, q: &str) -> Vec<String> {
        find(e, q).into_iter().map(|a| label(e, a)).collect()
    }

    #[test]
    fn an_empty_query_lists_what_applies_in_order() {
        let mut s = state();
        s.chat.my_status = Some(UserStatus::Online);
        s.select_guild(None);
        let l = labels(&env(&s), "");
        assert_eq!(&l[..4], ["Set status to Idle", "Set status to Do not disturb", "Set status to Invisible", "Do not disturb for 1 hour"]);
        assert!(l.contains(&"Mute microphone".to_owned()) && l.contains(&"Switch to the Rustcord design".to_owned()));
        assert!(!l.iter().any(|x| x.contains("Discord design") || x.starts_with("Join") || x.starts_with("Disconnect")), "{l:?}");
    }

    #[test]
    fn the_open_server_adds_its_actions_and_voice_rooms_to_join() {
        let mut s = state();
        s.select_guild(Some(Id(1565443437363200006)));
        let l = labels(&env(&s), "");
        assert!(l.iter().any(|x| x == "Mute this server"), "{l:?}");
        assert!(l.iter().any(|x| x.starts_with("Join ")), "{l:?}");
        s.voice.channel_id = Some(Id(1565443437363200014));
        let l = labels(&env(&s), "");
        assert!(!l.iter().any(|x| x.starts_with("Join ")), "the room I am in is not offered: {l:?}");
        assert!(l.iter().any(|x| x == "Disconnect from voice"));
        s.select_guild(None);
        assert!(!labels(&env(&s), "").iter().any(|x| x.contains("this server") || x.starts_with("Join ")));
    }

    #[test]
    fn the_toggles_name_what_a_click_does_next() {
        let s = state();
        let mut e = env(&s);
        e.mute = true;
        e.focus = true;
        e.streamer = true;
        e.design = Design::Rustcord;
        let l = labels(&e, "");
        for want in ["Unmute microphone", "Turn off focus mode", "Turn off streamer mode", "Switch to the Discord design"] {
            assert!(l.iter().any(|x| x == want), "{want} in {l:?}");
        }
        assert!(!l.iter().any(|x| x.starts_with("Disconnect")), "not in a call");
    }

    #[test]
    fn text_matches_the_label_fuzzily_best_first() {
        let s = state();
        let e = env(&s);
        assert_eq!(labels(&e, "mute").first().map(String::as_str), Some("Mute microphone"));
        assert_eq!(labels(&e, "dnd").first().map(String::as_str), Some("Set status to Do not disturb"));
        assert!(labels(&e, "zzzz").is_empty());
        assert_eq!(find(&e, " streamer "), [Action::StreamerMode]);
        assert_eq!(find(&e, "catch up"), [Action::CatchUp]);
        assert_eq!(find(&e, "clean up"), [Action::CleanUp]);
    }

    #[test]
    fn spaces_are_offered_only_when_they_exist() {
        let s = state();
        let sp = |id, name: &str| Space { id, name: name.into(), guilds: vec![], quiet_others: false };
        let spaces = [sp(1, "Work"), sp(2, "Games")];
        let mut e = env(&s);
        assert!(!labels(&e, "").iter().any(|x| x.contains("space") || x.contains("all servers")));
        e.spaces = &spaces;
        assert_eq!(labels(&e, "space"), ["Switch to space: Work", "Switch to space: Games"]);
        e.active_space = Some(1);
        assert_eq!(labels(&e, "space:"), ["Switch to space: Games"]);
        assert_eq!(find(&e, "show all"), [Action::Space(None)]);
    }

    #[test]
    fn keys_belong_to_the_actions_that_have_one() {
        assert_eq!(keybind(Action::Mute), Some(Bind::ToggleMute));
        assert_eq!(keybind(Action::Status(UserStatus::Idle)), None);
        assert_eq!(status_of(Action::Status(UserStatus::Dnd)), Some(UserStatus::Dnd));
    }
}
