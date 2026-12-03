//! Entry rows above the categories that open a dialog: Channels & roles (onboarding) and the
//! Server guide of a community that has them. They look like the Events row; a click opens the dialog, which asks
//! the server for its content (nothing is fetched before).

use super::*;
use crate::ui::onboarding;

/// One row: icon, label, a click opens the dialog. Hidden rows are not drawn at all.
fn row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: &str, icon: Icon, label: &str) -> egui::Response {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(ROW_H)), Sense::hover());
    let resp = ui.interact(row, ui.make_persistent_id(("entry_row", id)), Sense::click());
    ui.add_space(6.0);
    if in_view(ui, row) {
        let c = &cx.theme.colors;
        let hovered = resp.hovered() || resp.has_focus();
        let hover = row_fills(ui, c).1.gamma_multiply(crate::ui::motion::trail(ui.ctx(), resp.id.with("trail"), resp.hovered()));
        ui.painter().rect_filled(row.shrink2(vec2(ROW_INSET, 0.0)), CornerRadius::from(cx.theme.layout.corner_radius), hover);
        let color = row_text_color(c, false, hovered);
        crate::ui::icons::paint(ui.painter(), icon, Rect::from_center_size(pos2(row.left() + ROW_INSET + 18.0, row.center().y), Vec2::splat(16.0)), color, c.sidebar.to_color32());
        let font = FontId::new(cx.theme.font.size, crate::theme::medium_family());
        let left = row.left() + ROW_INSET + 36.0;
        let g = one_line(ui, label, font, color, row.right() - ROW_INSET - 8.0 - left);
        ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, color);
        if resp.has_focus() {
            row_focus(ui, cx, row);
        }
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    resp
}

/// Channels & roles, for a community whose onboarding is not known to be empty.
pub(super) fn onboarding_entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if !onboarding::entry_shown(ui.ctx(), cx, guild_id) {
        return;
    }
    if row(ui, cx, "onboarding", Icon::Directory, "Channels & roles").clicked() {
        onboarding::open(ui.ctx(), cx, guild_id);
    }
}

/// The Server guide, for a community whose guide is not known to be empty.
pub(super) fn guide_entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if !onboarding::guide_entry_shown(ui.ctx(), cx, guild_id) {
        return;
    }
    if row(ui, cx, "guide", Icon::Bulb, "Server guide").clicked() {
        onboarding::open_guide(ui.ctx(), cx, guild_id);
    }
}
