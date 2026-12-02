//! Notification overrides: one list of a server's channels that differ from its defaults, and the
//! bell in the chat header for the open channel. Each row is the channel's own mute and level
//! menu, one request per click.

use super::{LEVELS, UiCx, menu_setup, mute_items, notification_menu, notify_state};
use crate::model::{Id, channel_type as ct};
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

/// The channels of `guild_id` with an active mute or their own level, in the server's order.
pub(super) fn overridden(cx: &UiCx<'_>, guild_id: Id) -> Vec<(Id, &'static str)> {
    let Some(s) = cx.state.guild_settings.get(&Some(guild_id)) else { return Vec::new() };
    let mut rows: Vec<(Id, &'static str, i32)> = s
        .channel_overrides
        .iter()
        .filter(|o| cx.state.channels.contains_key(&o.channel_id))
        .filter_map(|o| {
            let muted = crate::state::mute_active(o.muted, &o.mute_config);
            summary(muted, o.message_notifications).map(|t| (o.channel_id, t, cx.state.channels[&o.channel_id].position))
        })
        .collect();
    rows.sort_by_key(|r| (r.2, r.0));
    rows.into_iter().map(|(c, t, _)| (c, t)).collect()
}

/// "Overrides" in the server's Notifications menu: a row per channel with its own setting, each
/// opening that channel's menu; an empty line says there are none.
pub(super) fn list(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let text = cx.theme.colors.text.to_color32();
    let muted = cx.theme.colors.text_muted.to_color32();
    let rows = overridden(cx, guild_id);
    ui.separator();
    ui.menu_button(RichText::new("Notification overrides").color(text), |ui| {
        menu_setup(ui);
        if rows.is_empty() {
            ui.label(RichText::new("No channel has its own setting").color(muted));
        }
        for (ch, what) in rows {
            let name = cx.state.channel_name(ch);
            ui.menu_button(RichText::new(format!("#{name}  ({what})")).color(text), |ui| {
                menu_setup(ui);
                mute_items(ui, cx, Some(guild_id), Some(ch), "channel");
                notification_menu(ui, cx, guild_id, Some(ch), false);
            });
        }
    });
}

/// The header bell of a server channel: lit while it is muted, opens its mute and level menu.
pub(in crate::ui) fn bell(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id) {
    let Some(c) = cx.state.channels.get(&ch) else { return };
    let Some(guild_id) = c.guild_id.filter(|_| c.kind != ct::GUILD_CATEGORY) else { return };
    let (muted, ..) = notify_state(cx.state, Some(guild_id), Some(ch));
    let tip = if muted { "Notification settings (muted)" } else { "Notification settings" };
    let resp = vector_button(ui, pal, Icon::Bell, tip, 32.0, muted, pal.text);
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
}
