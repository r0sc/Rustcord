//! The boost bar above the channel list: the server's boost count and how far it is to the next
//! level, for a server whose settings switch it on. A click opens the Server boost page.

use super::*;
use crate::ui::server_settings::{self, Page};

/// Row height: the label line and the 4 px bar under it.
const BAR_ROW_H: f32 = 44.0;

pub(super) fn bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if !server_settings::bar_shown(guild_id) {
        return;
    }
    let Some((tier, boosts)) = cx.state.guild(guild_id).map(|g| (g.premium_tier.min(3), g.premium_subscription_count)) else { return };
    let (frac, words) = server_settings::progress(tier, boosts);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_ROW_H), Sense::hover());
    let resp = ui.interact(row, ui.make_persistent_id(("boost_bar", guild_id.0)), Sense::click());
    ui.add_space(6.0);
    if in_view(ui, row) {
        let c = &cx.theme.colors;
        let hovered = resp.hovered() || resp.has_focus();
        let hover = row_fills(ui, c).1.gamma_multiply(crate::ui::motion::trail(ui.ctx(), resp.id.with("trail"), resp.hovered()));
        let card = row.shrink2(vec2(ROW_INSET, 0.0));
        ui.painter().rect_filled(card, CornerRadius::from(cx.theme.layout.corner_radius), hover);
        let color = row_text_color(c, false, hovered);
        let icon = Rect::from_center_size(pos2(card.left() + 18.0, card.top() + 15.0), Vec2::splat(16.0));
        crate::ui::icons::paint(ui.painter(), Icon::Boost, icon, color, c.sidebar.to_color32());
        let font = FontId::new(cx.theme.font.size, crate::theme::medium_family());
        let left = card.left() + 36.0;
        let g = one_line(ui, words.as_str(), font, color, card.right() - 8.0 - left);
        ui.painter().galley(pos2(left, card.top() + 15.0 - g.size().y / 2.0), g, color);
        // The bar: `edge` @ 50 % track, `accent` fill (DESIGN: progress is "now").
        let bar = Rect::from_min_size(pos2(card.left() + 12.0, card.bottom() - 10.0), vec2(card.width() - 24.0, 4.0));
        ui.painter().rect_filled(bar, 2.0, cx.theme.tokens().edge.gamma_multiply(0.5));
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 2.0, c.accent.to_color32());
        if resp.has_focus() {
            row_focus(ui, cx, row);
        }
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Server boost, {words}")));
    if resp.on_hover_text("Server boost").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        server_settings::open(cx, guild_id, Page::Boost);
    }
}
