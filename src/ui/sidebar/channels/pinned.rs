//! Pin channels: a channel's right-click menu gets Pin to top / Unpin; the pinned channels of a server
//! list above its categories, under a "Pinned" label, only for you. Local (`Settings::pinned_channels`,
//! this device); Discord's own place for this is not confirmed, so nothing is synced. A pinned channel
//! is listed there instead of in its category. Test hook: `RUSTCORD_NAV_DEMO=pinned` pins the second
//! and the last channel of the open server (not saved).

use super::*;
use crate::state::SidebarItem;

/// The id of the "Pinned" label in the item list. Never a real category: its fold and menu are not used.
pub(super) const HEADER: Id = Id(0);
/// Bound of `Settings::pinned_channels` (the oldest pin drops first).
const MAX_PINNED: usize = 100;

/// `items` with the pinned channels that are listed in them moved to the top, under the label.
pub(super) fn arrange(items: Vec<SidebarItem>, pinned: &[Id]) -> Vec<SidebarItem> {
    let listed: Vec<Id> = pinned.iter().copied().filter(|p| items.iter().any(|i| matches!(i, SidebarItem::Channel { id } if id == p))).collect();
    if listed.is_empty() {
        return items;
    }
    let mut out = vec![SidebarItem::Category { id: HEADER, name: "Pinned".into() }];
    out.extend(listed.iter().map(|&id| SidebarItem::Channel { id }));
    out.extend(items.into_iter().filter(|i| !matches!(i, SidebarItem::Channel { id } if listed.contains(id))));
    out
}

/// The "Pinned" label: a pin icon and the word, no fold arrow (there is nothing to fold).
pub(super) fn header(ui: &mut egui::Ui, cx: &UiCx<'_>) {
    let c = &cx.theme.colors;
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Pinned channels"));
    if in_view(ui, row) {
        let color = c.text_muted.to_color32();
        icons::paint(ui.painter(), Icon::Pin, Rect::from_center_size(pos2(row.left() + PAD - 2.0, row.center().y), Vec2::splat(12.0)), color, Color32::TRANSPARENT);
        let left = row.left() + PAD + 8.0;
        let g = one_line(ui, "Pinned", super::super::super::semibold(cx.theme.font.size - 2.0), color, row.right() - PAD - left);
        ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, color);
    }
}

/// The channel menu's entry: Pin to top, or Unpin when it is pinned.
pub(super) fn menu_entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, text: Color32) {
    let pinned = cx.settings.pinned_channels.contains(&id);
    if menu_item(ui, if pinned { "Unpin" } else { "Pin to top" }, MenuIcon::Icon(Icon::Pin), text) {
        toggle(&mut cx.settings.pinned_channels, id);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
}

fn toggle(list: &mut Vec<Id>, id: Id) {
    if let Some(i) = list.iter().position(|c| *c == id) {
        list.remove(i);
    } else {
        if list.len() >= MAX_PINNED {
            list.remove(0);
        }
        list.push(id);
    }
}

/// Test hook (offline): two pins in the open server.
pub(super) fn demo(cx: &mut UiCx<'_>, items: &[SidebarItem]) {
    if !crate::config::offline_mode() || !nav_demo("pinned") {
        return;
    }
    let channels: Vec<Id> = items.iter().filter_map(|i| if let SidebarItem::Channel { id } = i { Some(*id) } else { None }).collect();
    if let (Some(&a), Some(&b)) = (channels.get(1), channels.last()) {
        cx.settings.pinned_channels = vec![a, b];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(id: u64) -> SidebarItem {
        SidebarItem::Channel { id: Id(id) }
    }

    fn cat(id: u64) -> SidebarItem {
        SidebarItem::Category { id: Id(id), name: format!("c{id}") }
    }

    #[test]
    fn pinned_channels_move_to_the_top_in_pin_order() {
        let items = vec![cat(10), ch(1), ch(2), cat(11), ch(3)];
        let out = arrange(items.clone(), &[Id(3), Id(1)]);
        assert_eq!(out, [SidebarItem::Category { id: HEADER, name: "Pinned".into() }, ch(3), ch(1), cat(10), ch(2), cat(11)]);
        assert_eq!(arrange(items.clone(), &[]), items, "nothing pinned: the list as it was");
    }

    #[test]
    fn a_pin_that_is_not_listed_shows_nothing() {
        // Another server's channel, a deleted one or one this member can't see.
        let items = vec![cat(10), ch(1)];
        assert_eq!(arrange(items.clone(), &[Id(99)]), items);
    }

    #[test]
    fn toggling_pins_and_unpins_and_stays_bounded() {
        let mut list = Vec::new();
        toggle(&mut list, Id(1));
        toggle(&mut list, Id(2));
        assert_eq!(list, [Id(1), Id(2)]);
        toggle(&mut list, Id(1));
        assert_eq!(list, [Id(2)]);
        for i in 10..10 + MAX_PINNED as u64 + 5 {
            toggle(&mut list, Id(i));
        }
        assert_eq!(list.len(), MAX_PINNED);
        assert!(!list.contains(&Id(2)), "the oldest pin dropped first");
    }
}
