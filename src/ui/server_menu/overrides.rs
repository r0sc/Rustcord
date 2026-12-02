//! Notification overrides: one list of a server's channels that differ from its defaults, and the
//! bell in the chat header for the open channel. Each row is the channel's own mute and level
//! menu, one request per click.

use super::{LEVELS, UiCx, menu_setup, mute_items, notification_menu, notify_state};
use crate::model::{Id, channel_type as ct};
use crate::state::{AppState, SidebarItem};
use crate::ui::icons::Icon;
use crate::ui::messages::{Pal, vector_button};
use egui::RichText;

/// What a channel override says, for the row's right side; None while it follows the defaults.
pub(super) fn summary(muted: bool, level: u8) -> Option<&'static str> {
    if muted {
        return Some("Muted");
    }
    LEVELS.iter().find(|(_, l)| *l == level).map(|(label, _)| *label)
}

/// The channels of `guild_id` with an active mute or their own level, in the sidebar's order
/// (`sidebar_channels_with`, hidden channels too): uncategorised channels first, then each
/// category followed by its channels.
pub(super) fn overridden(state: &AppState, guild_id: Id) -> Vec<(Id, &'static str)> {
    let Some(s) = state.guild_settings.get(&Some(guild_id)) else { return Vec::new() };
    let what = |ch: Id| s.channel_overrides.iter().find(|o| o.channel_id == ch).and_then(|o| summary(crate::state::mute_active(o.muted, &o.mute_config), o.message_notifications));
    state
        .sidebar_channels_with(guild_id, true)
        .into_iter()
        .map(|item| match item {
            SidebarItem::Category { id, .. } | SidebarItem::Channel { id } => id,
        })
        .filter_map(|id| what(id).map(|t| (id, t)))
        .collect()
}

/// A row's name: "#" for text channels, a kind word after the name for the rest.
fn row_label(cx: &UiCx<'_>, ch: Id) -> String {
    let name = cx.state.channel_name(ch);
    match cx.state.channels.get(&ch).map(|c| c.kind) {
        Some(ct::GUILD_CATEGORY) => format!("{name} · category"),
        Some(ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE) => format!("{name} · voice"),
        _ => format!("#{name}"),
    }
}

/// "Overrides" in the server's Notifications menu: a row per channel with its own setting, each
/// opening that channel's menu; an empty line says there are none.
pub(super) fn list(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let text = cx.theme.colors.text.to_color32();
    let muted = cx.theme.colors.text_muted.to_color32();
    let rows = overridden(cx.state, guild_id);
    ui.separator();
    ui.menu_button(RichText::new("Notification overrides").color(text), |ui| {
        menu_setup(ui);
        if rows.is_empty() {
            ui.label(RichText::new("No channel has its own setting").color(muted));
        }
        for (ch, what) in rows {
            let label = row_label(cx, ch);
            let noun = if cx.state.channels.get(&ch).is_some_and(|c| c.kind == ct::GUILD_CATEGORY) { "category" } else { "channel" };
            ui.menu_button(RichText::new(format!("{label}  ({what})")).color(text), |ui| {
                menu_setup(ui);
                mute_items(ui, cx, Some(guild_id), Some(ch), noun);
                notification_menu(ui, cx, guild_id, Some(ch), false);
            });
        }
    });
}

/// The guild a header bell belongs to: a server channel that is no category and no thread (a
/// thread has its own settings in its menu, `threads.rs`).
pub(in crate::ui) fn bell_guild(state: &crate::state::AppState, ch: Id) -> Option<Id> {
    let c = state.channels.get(&ch)?;
    c.guild_id.filter(|_| c.kind != ct::GUILD_CATEGORY && !c.is_thread())
}

/// The header bell of a server channel: crossed out while it is muted, opens its mute and level menu.
pub(in crate::ui) fn bell(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id) {
    let Some(guild_id) = bell_guild(cx.state, ch) else { return };
    let muted = notify_state(cx.state, Some(guild_id), Some(ch)).0 || cx.state.is_channel_muted(ch);
    let tip = if muted { "Notification settings (muted)" } else { "Notification settings" };
    let icon = if muted { Icon::BellOff } else { Icon::Bell };
    let resp = vector_button(ui, pal, icon, tip, 32.0, false, pal.text);
    egui::Popup::menu(&resp).show(|ui| {
        menu_setup(ui);
        mute_items(ui, cx, Some(guild_id), Some(ch), "channel");
        notification_menu(ui, cx, guild_id, Some(ch), false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_names_the_mute_first_then_the_level() {
        assert_eq!(summary(true, 0), Some("Muted"));
        assert_eq!(summary(false, 1), Some("Only @mentions"));
        assert_eq!(summary(false, 3), None, "inherit is no override");
    }

    #[test]
    fn overrides_follow_the_sidebar_order() {
        let mut s = AppState::default();
        let g = Id(9);
        s.guilds.push(crate::model::Guild { id: g, ..Default::default() });
        // A category at 0 holding a voice channel at 0 and a text channel at 1, and an
        // uncategorised text channel at 5: the sidebar puts that one first and text above voice.
        for (id, kind, position, parent) in [(1, ct::GUILD_CATEGORY, 0, None), (2, ct::GUILD_VOICE, 0, Some(Id(1))), (3, ct::GUILD_TEXT, 1, Some(Id(1))), (4, ct::GUILD_TEXT, 5, None)] {
            s.channels.insert(Id(id), crate::model::Channel { id: Id(id), kind, position, parent_id: parent, guild_id: Some(g), ..Default::default() });
        }
        let o = |id, muted, level| crate::model::ChannelOverride { channel_id: Id(id), muted, mute_config: None, message_notifications: level };
        let settings = crate::model::GuildSettings { guild_id: Some(g), channel_overrides: vec![o(2, true, 3), o(3, false, 1), o(4, false, 2), o(1, false, 3)], ..Default::default() };
        s.guild_settings.insert(Some(g), settings);
        assert_eq!(overridden(&s, g), [(Id(4), "Nothing"), (Id(3), "Only @mentions"), (Id(2), "Muted")]);
    }

    #[test]
    fn the_bell_is_for_text_channels_not_threads_or_categories() {
        let mut s = crate::state::AppState::default();
        for (id, kind) in [(1, ct::GUILD_TEXT), (2, ct::GUILD_CATEGORY), (3, ct::PUBLIC_THREAD)] {
            s.channels.insert(Id(id), crate::model::Channel { id: Id(id), kind, guild_id: Some(Id(9)), ..Default::default() });
        }
        assert_eq!(bell_guild(&s, Id(1)), Some(Id(9)));
        assert_eq!(bell_guild(&s, Id(2)), None);
        assert_eq!(bell_guild(&s, Id(3)), None);
    }
}
