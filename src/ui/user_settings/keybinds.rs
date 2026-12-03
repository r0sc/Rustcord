//! Settings → Keybinds (docs/SETTINGS_NOTES.md §3 Keybinds, this device only): the app's
//! shortcuts with Discord's defaults, each re-recordable (click, press the new combination;
//! Esc cancels, Backspace clears; Shift+Esc can be recorded). `shortcut` is what the call sites read (inbox, search, pins,
//! accept call, the quick switcher's keys in `ui/switcher.rs`); mute / deafen / Streamer Mode are handled in `app::frame`. Push to talk stays
//! on Voice & Video (it needs a key-up, outside egui). The message box's own keys (Ctrl+B / I / U, Ctrl+E, Ctrl+G,
//! Ctrl+Shift+U, `ui/composer/keys.rs`) are fixed, as in Discord, and listed under Built in.
//! OWNERSHIP: user-settings engineer.

pub(super) mod global;

use super::super::messages::Pal;
use super::super::{UiCx, hint, section};
use crate::config::Settings;
use crate::model::Id;
use egui::{Key, KeyboardShortcut, ModifierNames, Modifiers, RichText, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    ToggleMute,
    ToggleDeafen,
    ToggleStreamerMode,
    Inbox,
    Search,
    Pins,
    AcceptCall,
    Soundboard,
    PushToMute,
    ToggleVad,
    Disconnect,
    JoinVoice,
    QuickSwitcher,
    Shortcuts,
    OpenSettings,
    Reconnect,
    PrevChannel,
    NextChannel,
    PrevUnread,
    NextUnread,
    PrevServer,
    NextServer,
    MarkServerRead,
    FocusMode,
    MemberList,
    LastServer,
    Back,
    Forward,
    BackToVoice,
    JumpToCall,
    PrevMention,
    NextMention,
    AddServer,
    NewGroupDm,
    StartCall,
    Help,
}

impl Bind {
    pub(in crate::ui) const ALL: [Bind; 36] = [
        Bind::ToggleMute,
        Bind::ToggleDeafen,
        Bind::ToggleStreamerMode,
        Bind::Inbox,
        Bind::Search,
        Bind::Pins,
        Bind::AcceptCall,
        Bind::Soundboard,
        Bind::PushToMute,
        Bind::ToggleVad,
        Bind::Disconnect,
        Bind::JoinVoice,
        Bind::QuickSwitcher,
        Bind::Shortcuts,
        Bind::OpenSettings,
        Bind::Reconnect,
        Bind::PrevChannel,
        Bind::NextChannel,
        Bind::PrevUnread,
        Bind::NextUnread,
        Bind::PrevServer,
        Bind::NextServer,
        Bind::MarkServerRead,
        Bind::FocusMode,
        Bind::MemberList,
        Bind::LastServer,
        Bind::Back,
        Bind::Forward,
        Bind::BackToVoice,
        Bind::JumpToCall,
        Bind::PrevMention,
        Bind::NextMention,
        Bind::AddServer,
        Bind::NewGroupDm,
        Bind::StartCall,
        Bind::Help,
    ];

    /// Key in `Settings::keybinds`.
    fn name(self) -> &'static str {
        match self {
            Bind::ToggleMute => "toggle_mute",
            Bind::ToggleDeafen => "toggle_deafen",
            Bind::ToggleStreamerMode => "toggle_streamer_mode",
            Bind::Inbox => "inbox",
            Bind::Search => "search",
            Bind::Pins => "pins",
            Bind::AcceptCall => "accept_call",
            Bind::Soundboard => "soundboard",
            Bind::PushToMute => "push_to_mute",
            Bind::ToggleVad => "toggle_vad",
            Bind::Disconnect => "disconnect",
            Bind::JoinVoice => "join_voice",
            Bind::QuickSwitcher => "quick_switcher",
            Bind::Shortcuts => "shortcuts",
            Bind::OpenSettings => "open_settings",
            Bind::Reconnect => "reconnect",
            Bind::PrevChannel => "prev_channel",
            Bind::NextChannel => "next_channel",
            Bind::PrevUnread => "prev_unread",
            Bind::NextUnread => "next_unread",
            Bind::PrevServer => "prev_server",
            Bind::NextServer => "next_server",
            Bind::MarkServerRead => "mark_server_read",
            Bind::FocusMode => "focus_mode",
            Bind::MemberList => "member_list",
            Bind::LastServer => "last_server",
            Bind::Back => "back",
            Bind::Forward => "forward",
            Bind::BackToVoice => "back_to_voice",
            Bind::JumpToCall => "jump_to_call",
            Bind::PrevMention => "prev_mention",
            Bind::NextMention => "next_mention",
            Bind::AddServer => "add_server",
            Bind::NewGroupDm => "new_group_dm",
            Bind::StartCall => "start_call",
            Bind::Help => "help",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Bind::ToggleMute => "Toggle mute",
            Bind::ToggleDeafen => "Toggle deafen",
            Bind::ToggleStreamerMode => "Toggle streamer mode",
            Bind::Inbox => "Open inbox",
            Bind::Search => "Search the channel",
            Bind::Pins => "Pinned messages",
            Bind::AcceptCall => "Answer incoming call",
            Bind::Soundboard => "Open soundboard",
            Bind::PushToMute => "Push to mute",
            Bind::ToggleVad => "Toggle voice activity",
            Bind::Disconnect => "Disconnect from voice",
            Bind::JoinVoice => "Switch to voice channel",
            Bind::QuickSwitcher => "Open quick switcher",
            Bind::Shortcuts => "Show keyboard shortcuts",
            Bind::OpenSettings => "Open settings",
            Bind::Reconnect => "Reconnect to Discord",
            Bind::PrevChannel => "Previous channel",
            Bind::NextChannel => "Next channel",
            Bind::PrevUnread => "Previous unread channel",
            Bind::NextUnread => "Next unread channel",
            Bind::PrevServer => "Previous server",
            Bind::NextServer => "Next server",
            Bind::MarkServerRead => "Mark server as read",
            Bind::FocusMode => "Focus mode",
            Bind::MemberList => "Toggle member list",
            Bind::LastServer => "Switch between the last server and Direct messages",
            Bind::Back => "Go back",
            Bind::Forward => "Go forward",
            Bind::BackToVoice => "Back to the voice channel",
            Bind::JumpToCall => "Jump to the call",
            Bind::PrevMention => "Previous channel with mentions",
            Bind::NextMention => "Next channel with mentions",
            Bind::AddServer => "Add a server",
            Bind::NewGroupDm => "New group DM",
            Bind::StartCall => "Start a call in this direct message",
            Bind::Help => "Open the help center",
        }
    }

    fn default_text(self) -> &'static str {
        match self {
            Bind::ToggleMute => "Ctrl+Shift+M",
            Bind::ToggleDeafen => "Ctrl+Shift+D",
            Bind::ToggleStreamerMode => "",
            Bind::Inbox => "Ctrl+I",
            Bind::Search => "Ctrl+F",
            Bind::Pins => "Ctrl+P",
            Bind::AcceptCall => "Ctrl+Enter",
            Bind::Soundboard => "Ctrl+Shift+B",
            Bind::PushToMute | Bind::ToggleVad | Bind::Disconnect | Bind::JoinVoice => "",
            Bind::QuickSwitcher => "Ctrl+K",
            Bind::Shortcuts => "Ctrl+Slash",
            Bind::OpenSettings => "Ctrl+Comma",
            Bind::Reconnect => "Ctrl+R",
            Bind::PrevChannel => "Alt+Up",
            Bind::NextChannel => "Alt+Down",
            Bind::PrevUnread => "Alt+Shift+Up",
            Bind::NextUnread => "Alt+Shift+Down",
            Bind::PrevServer => "Ctrl+Alt+Up",
            Bind::NextServer => "Ctrl+Alt+Down",
            Bind::MarkServerRead => "Shift+Escape",
            Bind::FocusMode => "Ctrl+Shift+F",
            Bind::MemberList => "Ctrl+U",
            Bind::LastServer => "Ctrl+Alt+Right",
            Bind::Back => "Alt+Left",
            Bind::Forward => "Alt+Right",
            Bind::BackToVoice => "Ctrl+Alt+A",
            Bind::JumpToCall => "Ctrl+Alt+Shift+V",
            Bind::PrevMention => "Ctrl+Alt+Shift+Up",
            Bind::NextMention => "Ctrl+Alt+Shift+Down",
            Bind::AddServer => "Ctrl+Shift+N",
            Bind::NewGroupDm => "Ctrl+Shift+T",
            Bind::StartCall => "Ctrl+OpenBracket",
            Bind::Help => "Ctrl+Shift+H",
        }
    }
}

/// The shortcut bound to `b` (the user's, else the default); None = unbound.
pub fn shortcut(s: &Settings, b: Bind) -> Option<KeyboardShortcut> {
    parse(s.keybinds.get(b.name()).map_or(b.default_text(), String::as_str))
}

/// `Settings::keybinds` entry of Switch to voice channel's target: "<server id>:<channel id>".
const TARGET_NAME: &str = "join_voice.channel";

/// The voice channel the Switch to voice channel key joins, if one was picked.
pub(in crate::ui) fn voice_target(s: &Settings) -> Option<(Id, Id)> {
    let (guild, channel) = s.keybinds.get(TARGET_NAME)?.split_once(':')?;
    Some((Id(guild.parse().ok()?), Id(channel.parse().ok()?)))
}

/// The voice and stage channels of my servers as (server, channel, "Server / channel"), in the
/// order of the server list and the channel list.
fn voice_channels(state: &crate::state::AppState) -> Vec<(Id, Id, String)> {
    use crate::model::channel_type::{GUILD_STAGE_VOICE, GUILD_VOICE};
    let mut out = Vec::new();
    for g in &state.guilds {
        // Only channels the sidebar shows: the names of hidden ones stay hidden.
        let items = state.sidebar_channels_with(g.id, false);
        out.extend(items.iter().filter_map(|i| match i { crate::state::SidebarItem::Channel { id } => state.channels.get(id), _ => None }).filter(|c| matches!(c.kind, GUILD_VOICE | GUILD_STAGE_VOICE)).map(|c| (g.id, c.id, format!("{} / {}", g.name, c.name.as_deref().unwrap_or("voice channel")))));
    }
    out
}

/// The picked channel is still one the account can see.
pub(super) fn can_join_pick(state: &crate::state::AppState, channel: Id) -> bool {
    voice_channels(state).iter().any(|e| e.1 == channel)
}

/// Switch to voice channel's row below the key: the channel the key joins.
fn channel_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal) -> bool {
    let list = voice_channels(cx.state);
    let current = voice_target(cx.settings);
    let shown = current.and_then(|(_, c)| list.iter().find(|e| e.1 == c)).map_or("Pick a channel", |e| e.2.as_str()).to_owned();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Channel").color(pal.muted));
        egui::ComboBox::from_id_salt("rc_join_voice_channel").selected_text(shown).width(280.0).icon(super::combo_icon).show_ui(ui, |ui| {
            if list.is_empty() {
                ui.label(RichText::new("No voice channels in your servers").color(pal.muted));
            }
            for (guild, channel, label) in &list {
                if ui.selectable_label(current.is_some_and(|t| t.1 == *channel), label).clicked() {
                    cx.settings.keybinds.insert(TARGET_NAME.into(), format!("{}:{}", guild.0, channel.0));
                    changed = true;
                }
            }
        });
    });
    changed
}

/// "Ctrl+Shift+M" (egui key names; "Ctrl" is the platform command key).
pub(in crate::ui) fn parse(text: &str) -> Option<KeyboardShortcut> {
    let (mut mods, mut key) = (Modifiers::NONE, None);
    for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" => mods |= Modifiers::COMMAND,
            "shift" => mods.shift = true,
            "alt" => mods.alt = true,
            _ => key = Some(Key::from_name(part)?),
        }
    }
    Some(KeyboardShortcut::new(mods, key?))
}

fn format(k: &KeyboardShortcut) -> String {
    k.format(&ModifierNames::NAMES, false)
}

/// Bind being recorded, in egui temp memory.
fn recording_id() -> egui::Id {
    egui::Id::unique("rc_keybind_recording")
}

/// The page. True when `cx.settings` changed.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>) -> bool {
    let pal = Pal::new(cx.theme);
    let ctx = ui.ctx().clone();
    let mut recording: Option<usize> = ctx.data(|d| d.get_temp(recording_id()));
    let mut changed = false;
    // The next key press (with its modifiers) becomes the shortcut; Esc cancels, Backspace clears.
    if let Some(i) = recording {
        let pressed = ctx.input_mut(|inp| {
            let hit = inp.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            });
            if hit.is_some() {
                inp.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            }
            hit
        });
        if let Some((key, mods)) = pressed {
            let b = Bind::ALL[i];
            let text = match key {
                Key::Escape if mods.is_none() => None,
                Key::Backspace | Key::Delete => Some(String::new()),
                _ => Some(format(&KeyboardShortcut::new(mods, key))),
            };
            if let Some(t) = text {
                if t == b.default_text() {
                    cx.settings.keybinds.remove(b.name());
                } else {
                    cx.settings.keybinds.insert(b.name().into(), t);
                }
                changed = true;
            }
            recording = None;
        }
    }
    hint(ui, cx.theme, "Click a shortcut, then press the new keys. Esc cancels, Backspace removes it.");
    section(ui, cx.theme, "Keybinds");
    hint(
        ui,
        cx.theme,
        if cfg!(windows) { "Switch on Background to use the call keys while another app is in front." } else { "Keybinds work while Rustcord is in front on this system." },
    );
    for (i, b) in Bind::ALL.into_iter().enumerate() {
        if b == Bind::QuickSwitcher {
            section(ui, cx.theme, "Navigation");
        }
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.label(RichText::new(b.label()).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let custom = cx.settings.keybinds.contains_key(b.name());
                if custom && super::super::messages::vector_button(ui, &pal, crate::ui::icons::Icon::Reset, "Reset to default", 28.0, false, pal.text).clicked() {
                    cx.settings.keybinds.remove(b.name());
                    changed = true;
                }
                let text = match (recording == Some(i), shortcut(cx.settings, b)) {
                    (true, _) => "Press keys…".to_owned(),
                    (false, Some(k)) => format(&k),
                    (false, None) => "None".to_owned(),
                };
                // Recording: link blue, so it never reads as the accent.
                let color = if recording == Some(i) { pal.link } else { pal.text };
                let btn = egui::Button::new(RichText::new(text).color(color).monospace()).min_size(vec2(170.0, 30.0));
                if ui.add(btn).on_hover_text("Record a new shortcut").clicked() {
                    recording = if recording == Some(i) { None } else { Some(i) };
                }
                // Mute and deafen can work while another app is in front (Windows): the user's choice.
                if global::can_be_global(b) {
                    let on = global::is_global(cx.settings, b);
                    let tip = "Also works while another app is in front. Rustcord then holds this key system-wide, so no other app gets it.";
                    if ui.add(egui::Button::new("Background").selected(on).min_size(vec2(0.0, 30.0))).on_hover_text(tip).clicked() {
                        global::set_global(cx.settings, b, !on);
                        changed = true;
                    }
                }
            });
        });
        if global::is_global(cx.settings, b) && global::failed(b) {
            hint(ui, cx.theme, "Another app already holds this key, so it works only while Rustcord is in front. Record another one.");
        }
        match b {
            Bind::PushToMute => hint(
                ui,
                cx.theme,
                if cfg!(windows) { "Hold it to stop sending your voice. It works in any app, and the key still reaches that app." } else { "Hold it to stop sending your voice, while Rustcord is in front." },
            ),
            Bind::ToggleVad => hint(ui, cx.theme, "Switches between voice activity and push to talk. Push to talk needs a key on Voice & video."),
            Bind::JoinVoice => changed |= channel_row(ui, cx, &pal),
            Bind::StartCall => hint(ui, cx.theme, "Ctrl+' starts the call too. Both need a direct message or group that is not a message request."),
            Bind::Help => hint(ui, cx.theme, "Opens Discord's help center in your browser."),
            Bind::Forward => hint(ui, cx.theme, "The side buttons of a mouse (4 and 5) go back and forward too. Back and forward keep the last 50 places you opened in this session."),
            _ => {}
        }
    }
    section(ui, cx.theme, "Voice");
    ui.horizontal(|ui| {
        ui.label(RichText::new("Push to talk").color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.link("Set in Voice & video").clicked() {
                cx.view.settings_page = super::Page::VoiceVideo;
            }
        });
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Push to talk (priority)").color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.link("Set in Voice & video").clicked() {
                cx.view.settings_page = super::Page::VoiceVideo;
            }
        });
    });
    section(ui, cx.theme, "Built in");
    let built_in = [
        ("Close settings, popups and dialogs", "Esc"),
        ("Mark channel as read", "Esc"),
        ("Jump to the oldest unread message", "Shift+PageUp"),
        ("Scroll the chat a page up / down", "PageUp / PageDown"),
        ("Decline an incoming call", "Esc"),
        ("Mark the top unread channel as read", "Ctrl+Shift+E"),
        ("Move the focused server or channel", "Ctrl+D, arrows, Enter"),
        ("Jump to the next / previous part of the window", "F6 / Shift+F6"),
        ("Zoom in / out / reset", "Ctrl + / Ctrl − / Ctrl 0"),
        ("New line in a message", "Shift+Enter"),
        ("Bold / italic / underline the selected text", "Ctrl+B / Ctrl+I / Ctrl+U"),
        ("Emoji / GIF / sticker picker", "Ctrl+E / Ctrl+G / Ctrl+S"),
        ("Upload a file", "Ctrl+Shift+U"),
        ("Insert a GIF's link instead of sending it", "Shift+click"),
    ];
    for (what, keys) in built_in {
        ui.horizontal(|ui| {
            ui.label(RichText::new(what).color(pal.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(keys).monospace().color(pal.muted)));
        });
    }
    ctx.data_mut(|d| match recording {
        Some(i) => _ = d.insert_temp(recording_id(), i),
        None => d.remove::<usize>(recording_id()),
    });
    changed
}

/// A shortcut is being recorded (the global keybinds wait meanwhile).
pub(in crate::ui) fn recording(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<usize>(recording_id()).is_some())
}

/// Leaving the page stops a recording.
pub(super) fn stop_recording(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<usize>(recording_id()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_voice_channel_target_parses_and_the_picker_lists_voice_and_stage_channels_by_server() {
        use crate::model::{Channel, Guild, channel_type};
        let mut s = Settings::default();
        assert_eq!(voice_target(&s), None);
        s.keybinds.insert(TARGET_NAME.into(), "10:20".into());
        assert_eq!(voice_target(&s), Some((Id(10), Id(20))));
        s.keybinds.insert(TARGET_NAME.into(), "garbage".into());
        assert_eq!(voice_target(&s), None);

        let mut state = crate::state::AppState::default();
        state.me = Some(crate::model::User { id: Id(5), ..Default::default() });
        // I own Rust; in Games I hold no role that lets me see its channels.
        state.guilds = vec![Guild { id: Id(1), name: "Rust".into(), owner_id: Id(5), ..Default::default() }, Guild { id: Id(2), name: "Games".into(), owner_id: Id(6), ..Default::default() }];
        let ch = |id, guild, kind, name: &str, position| Channel { id: Id(id), guild_id: Some(Id(guild)), kind, name: Some(name.into()), position, ..Default::default() };
        for c in [
            ch(11, 1, channel_type::GUILD_VOICE, "Lounge", 2),
            ch(12, 1, channel_type::GUILD_TEXT, "general", 0),
            ch(13, 1, channel_type::GUILD_STAGE_VOICE, "Stage", 1),
            ch(21, 2, channel_type::GUILD_VOICE, "Match", 0),
        ] {
            state.channels.insert(c.id, c);
        }
        let labels: Vec<_> = voice_channels(&state).into_iter().map(|e| e.2).collect();
        assert_eq!(labels, ["Rust / Stage", "Rust / Lounge"], "a channel I cannot view is not listed");
        assert!(can_join_pick(&state, Id(11)) && !can_join_pick(&state, Id(21)));
    }

    #[test]
    fn the_new_voice_keys_start_unbound_and_only_call_keys_can_work_in_the_background() {
        for b in [Bind::PushToMute, Bind::ToggleVad, Bind::Disconnect, Bind::JoinVoice] {
            assert_eq!(shortcut(&Settings::default(), b), None, "{b:?} has no default key");
        }
        assert!(!global::can_be_global(Bind::PushToMute), "it reads the key state, nothing to register");
        assert!(!global::can_be_global(Bind::Inbox));
        assert_eq!(global::can_be_global(Bind::Disconnect), cfg!(windows));
    }

    #[test]
    fn shortcuts_parse_format_and_override() {
        for b in Bind::ALL {
            let text = b.default_text();
            assert_eq!(parse(text).map(|k| format(&k)).unwrap_or_default(), text, "{b:?}");
        }
        let mut s = Settings::default();
        assert_eq!(shortcut(&s, Bind::Inbox), Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::I)));
        s.keybinds.insert("inbox".into(), "Alt+Shift+F5".into());
        assert_eq!(shortcut(&s, Bind::Inbox), Some(KeyboardShortcut::new(Modifiers::ALT | Modifiers::SHIFT, Key::F5)));
        s.keybinds.insert("inbox".into(), String::new());
        assert_eq!(shortcut(&s, Bind::Inbox), None);
        // Every bind has its own key name and no two defaults collide (Ctrl+Shift+F vs Ctrl+F).
        let names: std::collections::HashSet<_> = Bind::ALL.iter().map(|b| b.name()).collect();
        assert_eq!(names.len(), Bind::ALL.len());
        let defaults: Vec<_> = Bind::ALL.iter().map(|b| b.default_text()).filter(|t| !t.is_empty()).collect();
        assert_eq!(defaults.iter().collect::<std::collections::HashSet<_>>().len(), defaults.len());
        assert_eq!(parse("Ctrl+Nope"), None);
        assert_eq!(parse("Shift+Escape"), Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Escape)));
        assert_eq!(parse("Ctrl+Comma"), Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma)));
        assert_eq!(parse("Ctrl+Slash"), Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash)));
        assert_eq!(parse("Ctrl+Minus").map(|k| k.logical_key), Some(Key::Minus));
    }
}
