//! Server settings > Welcome screen (Community group): the description and up to five
//! recommended channels, each with an emoji and a line, that people see when they join. Read
//! when the page opens (`CommunityCommand::WelcomeGet`) and saved by the page's bar, one
//! `WelcomeSave` per click (Manage Server). The switch is the screen's `enabled` when the
//! answer says it, else the server's WELCOME_SCREEN_ENABLED feature. The wire format is
//! unconfirmed (api/community/welcome.rs). Test hook:
//! `RUSTCORD_OPEN=server-settings:welcome screen`.

use super::access::{Row, act};
use super::*;
use crate::api::community::{MAX_WELCOME_CHANNELS, MAX_WELCOME_DESCRIPTION, MAX_WELCOME_LINE, WelcomeChannel, WelcomeScreen};
use crate::backend::{CommunityCommand, Fetch, Reply, WelcomeSlot};

#[derive(Debug, Default)]
pub(super) struct State {
    /// The edits (None = as saved).
    draft: Option<WelcomeScreen>,
    slot: Option<WelcomeSlot>,
    /// The save on its way.
    save: Option<Reply>,
}

/// May I edit the welcome screen?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::WelcomeSave { guild_id, screen: Box::default(), reply: Reply::default() }.check(state)
}

fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// Channels a welcome screen can list: the ones people read and write in.
fn pickable(state: &AppState, guild_id: Id) -> Vec<(Id, String)> {
    let mut v: Vec<_> = state
        .channels
        .values()
        .filter(|c| c.guild_id == Some(guild_id) && matches!(c.kind, ct::GUILD_TEXT | ct::GUILD_ANNOUNCEMENT | ct::GUILD_FORUM))
        .map(|c| (c.position, c.id, c.name.clone().unwrap_or_default()))
        .collect();
    v.sort();
    v.into_iter().map(|(_, id, name)| (id, name)).collect()
}

/// Does the server's own feature list say the screen is on?
fn feature_on(state: &AppState, guild_id: Id) -> bool {
    state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "WELCOME_SCREEN_ENABLED"))
}

/// What the page edits: the answer with the switch settled.
fn settle(mut w: WelcomeScreen, feature: bool) -> WelcomeScreen {
    w.enabled = Some(w.enabled.unwrap_or(feature));
    w
}

/// Drops `enabled` from an edit that left the switch as loaded.
fn keep_switch(edit: &mut WelcomeScreen, base: &WelcomeScreen) {
    if edit.enabled == base.enabled {
        edit.enabled = None;
    }
}

/// Offline sample over the fixture server's own channels.
fn demo(state: &AppState, guild_id: Id) -> WelcomeScreen {
    let channels = pickable(state, guild_id);
    let line = |i: usize, text: &str, emoji: &str| channels.get(i).map(|c| WelcomeChannel { channel_id: c.0, description: text.into(), emoji_id: None, emoji_name: Some(emoji.into()) });
    WelcomeScreen {
        enabled: Some(true),
        description: "A small place to build things in Rust. Say hello, then look around.".into(),
        channels: [line(0, "Say hello and tell us what you build", "👋"), line(1, "Ask for a second pair of eyes", "🔍"), line(2, "Show what you made", "🛠")].into_iter().flatten().collect(),
    }
}

/// Asks for the screen; offline a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = WelcomeSlot::default();
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo(cx.state, guild_id));
        cx.view.server_settings_ui.welcome.slot = Some(slot);
        return;
    }
    cx.view.server_settings_ui.welcome.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::WelcomeGet { guild_id, slot }));
}

/// One recommended channel: emoji, channel, its line, and the move and remove buttons.
fn channel_row(ui: &mut egui::Ui, pal: &Pal, c: &mut WelcomeChannel, channels: &[(Id, String)], (i, n): (usize, usize), can: bool) -> Option<Row> {
    let mut out = None;
    ui.horizontal(|ui| {
        let (custom, name) = (c.emoji_id, c.emoji_name.clone().unwrap_or_default());
        let mut emoji = name;
        if custom.is_some() {
            ui.add_enabled(false, TextEdit::singleline(&mut emoji).desired_width(56.0)).on_disabled_hover_text("A custom emoji. Clear it to pick another.");
            if vector_button(ui, pal, Icon::Close, "Clear the emoji", 28.0, false, pal.text).clicked() {
                (c.emoji_id, c.emoji_name) = (None, None);
            }
        } else if ui.add_enabled(can, TextEdit::singleline(&mut emoji).hint_text("🙂").char_limit(8).desired_width(56.0)).changed() {
            c.emoji_name = Some(emoji.trim().to_owned()).filter(|e| !e.is_empty());
        }
        let shown = channels.iter().find(|ch| ch.0 == c.channel_id).map_or_else(|| "Pick a channel".to_owned(), |ch| format!("#{}", ch.1));
        ui.add_enabled_ui(can, |ui| {
            egui::ComboBox::from_id_salt(("rc_welcome_channel", i)).width(170.0).selected_text(shown).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                egui::ScrollArea::vertical().max_height(260.0).auto_shrink([true, true]).show(ui, |ui| {
                    for (id, name) in channels {
                        if ui.selectable_label(c.channel_id == *id, format!("#{name}")).clicked() {
                            c.channel_id = *id;
                        }
                    }
                });
            });
        });
        let w = (ui.available_width() - 3.0 * 28.0 - 4.0 * ui.spacing().item_spacing.x).clamp(100.0, 360.0);
        ui.add_enabled(can, TextEdit::singleline(&mut c.description).hint_text("What is it for?").char_limit(MAX_WELCOME_LINE + 10).desired_width(w));
        ui.add_enabled_ui(can && i > 0, |ui| {
            if vector_button(ui, pal, Icon::ChevronUp, "Move channel up", 28.0, false, pal.text).clicked() {
                out = Some(Row::Up);
            }
        });
        ui.add_enabled_ui(can && i + 1 < n, |ui| {
            if vector_button(ui, pal, Icon::ChevronDown, "Move channel down", 28.0, false, pal.text).clicked() {
                out = Some(Row::Down);
            }
        });
        ui.add_enabled_ui(can, |ui| {
            if vector_button(ui, pal, Icon::Trash, "Remove channel", 28.0, false, pal.danger).clicked() {
                out = Some(Row::Remove);
            }
        });
    });
    out
}

/// Where a click on Save sends the page: the sample takes the edits offline.
fn save(cx: &mut UiCx<'_>, guild_id: Id) {
    let op = op(guild_id);
    let Some(mut edit) = cx.view.server_settings_ui.welcome.draft.clone() else { return };
    // The switch goes out only when it was flipped: a description edit must not turn a live screen off.
    let loaded = cx.view.server_settings_ui.welcome.slot.as_ref().and_then(|s| match &*s.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        Fetch::Ready(w) => Some(w.clone()),
        _ => None,
    });
    if let Some(base) = loaded {
        keep_switch(&mut edit, &settle(base, feature_on(cx.state, guild_id)));
    }
    if !cx.state.account.begin(op) {
        return;
    }
    cx.view.server_settings_ui.op = Some(op);
    if crate::config::offline_mode() {
        if let Some(slot) = &cx.view.server_settings_ui.welcome.slot {
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(edit);
        }
        cx.state.account.ops.insert(op, OpState::Done(None));
    } else {
        let reply = Reply::default();
        cx.view.server_settings_ui.welcome.save = Some(reply.clone());
        cx.cmd.send(Command::Community(CommunityCommand::WelcomeSave { guild_id, screen: Box::new(edit), reply }));
    }
}

pub(super) fn welcome(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let answer = cx.view.server_settings_ui.welcome.save.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        cx.view.server_settings_ui.welcome.save = None;
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        cx.view.server_settings_ui.welcome.draft = None;
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let can = check.is_ok();
    let channels = pickable(cx.state, guild_id);
    let (feature, guide) = (feature_on(cx.state, guild_id), cx.state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "GUILD_SERVER_GUIDE")));
    let saved = cx.view.server_settings_ui.welcome.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let s = &mut cx.view.server_settings_ui.welcome;
    let (mut retry, mut dirty, mut problem) = (false, false, None);
    page_title(ui, theme, "Welcome screen");
    hint(ui, theme, "Greet people who join with a short description and up to five channels to start in.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    match &saved {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if can { "Loading…" } else { "The welcome screen is only shown to members who can manage the server." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(loaded)) => {
            let base = settle(loaded.clone(), feature);
            let mut cur = s.draft.clone().unwrap_or_else(|| base.clone());
            ui.add_space(8.0);
            if let Some(v) = switch_row(ui, &pal, "Welcome screen", "People see it when they join.", cur.enabled == Some(true), can) {
                cur.enabled = Some(v);
            }
            if guide {
                hint(ui, theme, "While the Server guide is on, new members see the guide instead.");
            }
            section(ui, theme, "Description");
            ui.add_space(4.0);
            ui.add_enabled(can, TextEdit::multiline(&mut cur.description).hint_text("Tell people what your server is about").desired_rows(3).char_limit(MAX_WELCOME_DESCRIPTION + 20).desired_width(f32::INFINITY));
            hint(ui, theme, &format!("{} of {MAX_WELCOME_DESCRIPTION} characters", cur.description.chars().count()));
            section_count(ui, theme, "Recommended channels", cur.channels.len());
            hint(ui, theme, "Each one gets an emoji and a line about what it is for.");
            ui.add_space(4.0);
            let n = cur.channels.len();
            let mut change = None;
            for (i, c) in cur.channels.iter_mut().enumerate() {
                if let Some(r) = channel_row(ui, &pal, c, &channels, (i, n), can) {
                    change = Some((i, r));
                }
            }
            if let Some((i, r)) = change {
                act(&mut cur.channels, i, r);
            }
            let free = channels.iter().find(|c| !cur.channels.iter().any(|x| x.channel_id == c.0)).map(|c| c.0);
            let add = button(ui, &pal, Btn::Secondary, "Add channel", can && cur.channels.len() < MAX_WELCOME_CHANNELS && free.is_some());
            if add.clicked() {
                cur.channels.push(WelcomeChannel { channel_id: free.unwrap_or_default(), ..WelcomeChannel::default() });
            }
            problem = cur.problem();
            dirty = cur != base;
            s.draft = dirty.then_some(cur);
            ui.add_space(24.0);
        }
    }
    match save_bar(ui, cx, dirty, problem) {
        Some(true) => save(cx, guild_id),
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.welcome.draft = None;
        }
        None => {}
    }
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_managers_open_the_page() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }

    #[test]
    fn the_switch_is_the_answers_or_the_servers_feature() {
        assert_eq!(settle(WelcomeScreen::default(), true).enabled, Some(true));
        assert_eq!(settle(WelcomeScreen::default(), false).enabled, Some(false));
        assert_eq!(settle(WelcomeScreen { enabled: Some(false), ..WelcomeScreen::default() }, true).enabled, Some(false), "the answer wins");
    }

    #[test]
    fn a_description_edit_sends_no_switch() {
        let base = settle(WelcomeScreen::default(), true);
        let mut edit = WelcomeScreen { description: "new".into(), ..base.clone() };
        keep_switch(&mut edit, &base);
        assert_eq!(edit.enabled, None);
        let mut flipped = WelcomeScreen { enabled: Some(false), ..base.clone() };
        keep_switch(&mut flipped, &base);
        assert_eq!(flipped.enabled, Some(false));
    }

    #[test]
    fn channels_move_and_go_and_the_sample_saves() {
        let mut w = WelcomeScreen { channels: vec![WelcomeChannel { channel_id: Id(1), description: "a".into(), ..Default::default() }, WelcomeChannel { channel_id: Id(2), description: "b".into(), ..Default::default() }], ..Default::default() };
        act(&mut w.channels, 0, Row::Down);
        assert_eq!(w.channels[0].channel_id, Id(2));
        act(&mut w.channels, 1, Row::Remove);
        assert_eq!(w.channels.len(), 1);
        assert_eq!(demo(&AppState::default(), Id(1)).problem(), None);
    }
}
