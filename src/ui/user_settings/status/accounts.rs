//! "Switch accounts" in the account popout's second group: a flyout with the accounts signed in on
//! this device (the current one checked), one click to switch, a × to remove one that is not the
//! current, and Add account (up to five).

use super::flyout;
use crate::cache::accounts::MAX_ACCOUNTS;
use crate::model::Id;
use crate::ui::UiCx;
use crate::ui::icons::{self, Icon};
use crate::ui::login::accounts as login_accounts;
use crate::ui::messages::Pal;
use egui::{Align2, Color32, FontId, Rect, Sense, Vec2, pos2, vec2};

/// What a click in the flyout asked for; `act` carries it out once the popout's borrow is over.
pub(super) enum Pick {
    Switch(Id),
    Remove(Id),
    Add,
}

/// The row and its flyout. `item_r`: the menu rows' corner radius.
pub(super) fn switcher(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, item_r: u8) -> Option<Pick> {
    let ctx = ui.ctx().clone();
    let id = egui::Id::unique("rc_accounts_flyout");
    let open = egui::Popup::is_id_open(&ctx, id);
    let label = "Switch accounts";
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let fill = if open || resp.hovered() || resp.has_focus() { pal.bg.blend(pal.tk.hover) } else { pal.bg };
    ui.painter().rect_filled(row, item_r, fill);
    icons::paint(ui.painter(), Icon::Person, Rect::from_center_size(pos2(row.left() + 16.0, row.center().y), Vec2::splat(18.0)), pal.muted, fill);
    let g = crate::ui::one_line(ui, label, FontId::new(pal.ui(), crate::theme::medium_family()), pal.text, row.width() - 32.0 - 24.0);
    ui.painter().galley(pos2(row.left() + 32.0, row.center().y - g.size().y / 2.0), g, pal.text);
    let arrow = Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), Vec2::splat(14.0));
    ui.painter().add(egui::containers::menu::SubMenuButton::arrow_shape(arrow, pal.muted));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));

    let me = cx.state.me.as_ref().map(|u| u.id.0);
    let list = login_accounts::rows(cx.state.me.as_ref());
    // Saved accounts only: a signed-in one that was not remembered takes no place in the list.
    let full = crate::cache::accounts::get().full();
    let mut pick = None;
    flyout(&ctx, id, row, &resp, ui.layer_id(), &[], false, |ui| {
        let text = ui.visuals().text_color();
        for account in &list {
            let current = me == Some(account.id);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), login_accounts::ROW_H), Sense::click());
            let fill = if resp.hovered() || ui.rect_contains_pointer(r) || resp.has_focus() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().window_fill };
            ui.painter().rect_filled(r, item_r, fill);
            login_accounts::paint_picture(ui, cx, account, Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), Vec2::splat(28.0)));
            login_accounts::paint_name(ui, pal, account, current, r, (r.left() + 44.0, r.width() - 44.0 - 36.0), text);
            let x = Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), Vec2::splat(24.0));
            if current {
                icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(x.center(), Vec2::splat(16.0)), text, fill);
            } else {
                // Registered after the row (so it takes its own click) and always, so Tab reaches it; it shows
                // while the pointer is on the row or the row or the button has the focus.
                let xr = ui.interact(x, ui.make_persistent_id(("rc_account_flyout_remove", account.id)), Sense::click());
                if xr.has_focus() {
                    crate::ui::messages::focus_ring(ui, pal, x, 12.0);
                }
                if ui.rect_contains_pointer(r) || resp.has_focus() || xr.has_focus() {
                    if xr.hovered() {
                        ui.painter().circle_filled(x.center(), 12.0, fill.blend(pal.tk.hover));
                    }
                    icons::paint(ui.painter(), Icon::Close, Rect::from_center_size(x.center(), Vec2::splat(16.0)), if xr.hovered() || xr.has_focus() { text } else { pal.muted }, Color32::TRANSPARENT);
                }
                xr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {} from this device", account.name)));
                if xr.on_hover_text("Remove from this device").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    pick = Some(Pick::Remove(Id(account.id)));
                    continue;
                }
            }
            // Only a saved account can be signed in as again; the current one just shows.
            let saved = crate::cache::accounts::get().list.iter().any(|a| a.id == account.id);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, saved, current, account.name.clone()));
            if !current && saved && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                pick = Some(Pick::Switch(Id(account.id)));
            }
        }
        ui.separator();
        // Greyed out (five saved) it is no stop for Tab: nothing could be shown for its focus.
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), if full { Sense::hover() } else { Sense::click() });
        let fill = if full { ui.visuals().window_fill } else if resp.hovered() || resp.has_focus() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().window_fill };
        ui.painter().rect_filled(r, item_r, fill);
        let color = if full { pal.muted } else { text };
        icons::paint(ui.painter(), Icon::Plus, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)), color, fill);
        ui.painter().text(pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, "Add account", FontId::new(pal.ui(), crate::theme::medium_family()), color);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, !full, "Add account"));
        let resp = if full { resp.on_hover_text(format!("You can be signed in to {MAX_ACCOUNTS} accounts. Remove one first.")) } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
        if !full && resp.clicked() {
            pick = Some(Pick::Add);
        }
    });
    pick
}

/// Carries out a click of the flyout.
pub(super) fn act(cx: &mut UiCx<'_>, pick: Pick) {
    match pick {
        Pick::Switch(id) => login_accounts::switch_to(cx, id),
        Pick::Add => login_accounts::add_account(cx),
        Pick::Remove(id) => login_accounts::remove(cx, id),
    }
}
