//! The Favorites section of the DM list: favourite DMs as ordinary DM rows, favourite server
//! channels as rows with the server's name under the channel's. A DM that is a favourite is
//! listed here and not again under Pinned or Direct messages.

use super::*;

/// The favourites to list: loaded channels whose name matches the filter, in the order added.
pub(super) fn listed(cx: &UiCx<'_>, query: &str) -> Vec<Id> {
    cx.settings.favorites.iter().copied().filter(|id| cx.state.channels.contains_key(id)).filter(|id| query.is_empty() || cx.state.channel_name(*id).to_lowercase().contains(query)).collect()
}

/// One favourite server channel: its icon, name, and the server under it; a click opens it.
pub(super) fn channel_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, list: &mut Plate) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(DM_ROW_H)), Sense::hover());
    let Some(ch) = cx.state.channels.get(&id) else { return };
    let guild = ch.guild_id.and_then(|g| cx.state.guild(g)).map(|g| g.name.clone()).unwrap_or_default();
    let name = cx.state.channel_name(id);
    let (selected, muted) = (cx.state.selected_channel == Some(id), cx.state.is_channel_muted(id));
    let unread = !muted && !selected && cx.state.is_unread(id);
    let mentions = cx.state.mention_count(id);
    let bg_slot = ui.painter().add(Shape::Noop);
    let resp = ui.interact(row, ui.make_persistent_id(("fav_channel", id)), Sense::click());
    if selected {
        list.select(row);
    }
    let fill = row_chrome(ui, cx, bg_slot, row, resp.id, resp.hovered(), unread, list);
    let c = &cx.theme.colors;
    let size = cx.theme.font.size;
    let color = row_text_color(c, muted, selected || unread || resp.hovered());
    let slot = Rect::from_center_size(pos2(row.left() + ROW_INSET + 24.0, row.center().y), Vec2::splat(20.0));
    icons::paint_channel(ui.painter(), icons::of(&cx.state.channels[&id], cx.state), slot, color, fill);
    let mut right = row.right() - ROW_INSET - 8.0;
    if mentions > 0 {
        right -= badge(ui, c, pos2(right, row.center().y), mentions, None) + 8.0;
    }
    // Where a DM row's name starts, so the two kinds line up.
    let left = row.left() + ROW_INSET + 8.0 + 32.0 + 12.0;
    let title = one_line(ui, name.as_str(), if unread { bold(size) } else { FontId::proportional(size) }, color, right - left);
    let muted_text = crate::theme::readable_on(c.text_muted.to_color32(), fill);
    let sub = one_line(ui, guild.as_str(), FontId::proportional(size - 3.0), muted_text, right - left);
    let top = row.center().y - (title.size().y + sub.size().y) / 2.0;
    let sub_at = pos2(left, top + title.size().y);
    ui.painter().galley(pos2(left, top), title, color);
    ui.painter().galley(sub_at, sub, muted_text);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &name));
    resp.context_menu(|ui| super::super::dark::menu(ui, cx, |ui, cx| menu(ui, cx, id)));
    if resp.clicked() {
        open_channel(cx, id);
    }
}

/// The row's right-click menu: mark as read, and off the list.
fn menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id) {
    menu_setup(ui);
    let text = cx.theme.colors.text.to_color32();
    if ui.add_enabled_ui(cx.state.is_unread(id), |ui| menu_item(ui, "Mark as read", MenuIcon::Glyph("✔"), text)).inner {
        mark_read(cx, [id]);
    }
    server_menu::favorite_item(ui, cx, id);
}
