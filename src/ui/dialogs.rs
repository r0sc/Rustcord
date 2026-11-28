//! The shared modal look (docs/DESIGN.md §9): `dialog` and its text, button row and footer.

use super::{TITLE_BAR_H, icons, messages, motion};
use crate::theme::Theme;

/// Shared modal look (docs/DESIGN.md §9 modals: E3 on the scrim, radius 2r, 24 px padding,
/// 440 / 520 / 640 wide): the title on the left and a × ("Close") at the top right, then `add`.
/// Esc, the × or a click on the backdrop make `should_close()` true; the caller then clears its
/// `ViewState` field. Narrow windows shrink it; it sits under the title bar, centred in the room
/// left and at most that tall, `add` scrolling under the title and above `dialog_footer` /
/// `dialog_buttons`.
pub fn dialog<R>(ctx: &egui::Context, theme: &Theme, salt: &str, width: f32, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::ModalResponse<R> {
    dialog_closable(ctx, theme, salt, width, title, true, add)
}

/// A requested dialog width on the spec's tiers (confirm 440, form 520, wide 640); wider ones
/// (plugin windows) keep theirs.
fn dialog_width(width: f32) -> f32 {
    if width > 700.0 {
        return width;
    }
    [440.0, 520.0, 640.0f32].into_iter().min_by(|a, b| (a - width).abs().total_cmp(&(b - width).abs()).then(b.total_cmp(a))).unwrap_or(width)
}

/// `dialog` without the × while `closable` is false (busy, and Esc would not cancel it either).
pub fn dialog_closable<R>(ctx: &egui::Context, theme: &Theme, salt: &str, width: f32, title: &str, closable: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::ModalResponse<R> {
    let pal = messages::Pal::new(theme);
    let style = ctx.global_style();
    let frame = egui::Frame::popup(&style)
        .fill(pal.tk.raised)
        .shadow(style.visuals.window_shadow)
        .corner_radius(pal.modal_radius())
        .inner_margin(egui::Margin::same(24));
    let width = dialog_width(width).min(ctx.content_rect().width() - 80.0).max(200.0);
    // 12 px under the title bar and above the window bottom (as the profile modal), centred there.
    let max_h = (ctx.content_rect().height() - TITLE_BAR_H - 24.0 - 48.0).max(120.0);
    let id = egui::Id::unique(salt);
    let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, TITLE_BAR_H / 2.0));
    motion::modal(ctx, area, frame, pal.tk.scrim, |ui| {
        ui.set_width(width);
        // An area's ui is only as tall as last frame's contents; the scroll area takes its height
        // from it, so without this the dialog could never grow.
        ui.set_max_height(max_h);
        ui.spacing_mut().item_spacing.y = 8.0;
        let corner = ui.max_rect().right_top();
        ui.scope(|ui| {
            ui.set_max_width(width - 40.0);
            ui.set_min_height(32.0);
            ui.label(pal.title_text(title));
        });
        let x = egui::Rect::from_min_size(corner + egui::vec2(-28.0, -4.0), egui::Vec2::splat(32.0));
        if closable && messages::vector_button(&mut ui.new_child(egui::UiBuilder::new().max_rect(x)), &pal, icons::Icon::Close, "Close", 32.0, false, pal.text).clicked() {
            ui.close_kind(egui::UiKind::Modal);
        }
        // No fade: it would dim the pinned buttons. Scroll areas inside `add` keep theirs.
        let fade = ui.spacing().scroll.fade;
        ui.spacing_mut().scroll.fade.strength = 0.0;
        let out = egui::ScrollArea::vertical().max_height(ui.available_height()).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().scroll.fade = fade;
            add(ui)
        })
        .inner;
        // The frame's outer rect: the content plus its 24 px margin.
        messages::sheen(ui.painter(), ui.min_rect().expand(24.0), f32::from(pal.modal_radius()), &pal.tk);
        out
    })
}

/// Body text of a dialog: muted, wrapped.
pub fn dialog_text(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(theme.colors.text_muted.to_color32())).wrap());
}

/// Ghost "Cancel" + the action, right-aligned at the dialog's bottom. Some(true) = the action
/// (primary, or danger when `danger`; disabled unless `enabled`), Some(false) = Cancel.
pub fn dialog_buttons(ui: &mut egui::Ui, theme: &Theme, action: &str, danger: bool, enabled: bool) -> Option<bool> {
    let pal = messages::Pal::new(theme);
    let kind = if danger { messages::Btn::Danger } else { messages::Btn::Primary };
    ui.add_space(8.0);
    dialog_footer(ui, |ui| {
        if messages::button(ui, &pal, kind, action, enabled).clicked() {
            return Some(true);
        }
        messages::button(ui, &pal, messages::Btn::Ghost, "Cancel", true).clicked().then_some(false)
    })
}

/// A dialog's last row, 40 px, right to left, 12 px between its buttons (40 tall). While the
/// body scrolls it stays at the dialog's bottom (sticky), over the body scrolled under it, so
/// its buttons are always in sight.
pub fn dialog_footer<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let (natural, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
    let rect = natural.translate(egui::vec2(0.0, (ui.clip_rect().bottom() - natural.bottom()).min(0.0)));
    if rect != natural {
        let cover = rect.with_min_y(rect.top() - 8.0);
        ui.painter().rect_filled(cover, 0.0, ui.stack().bg_color());
        // Discord marks an overflowing body with a line above the footer, so the cut reads as scrollable.
        ui.painter().hline(cover.x_range(), cover.top(), ui.visuals().widgets.noninteractive.bg_stroke);
        // Clicks there must not reach the body under it.
        ui.interact(cover, ui.scope_id().with("rc_dialog_footer"), egui::Sense::click());
    }
    // A child at that spot: the cursor (and the scrolled content's size) stay as allocated above.
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    row.spacing_mut().item_spacing.x = 12.0;
    row.spacing_mut().interact_size.y = 40.0;
    add(&mut row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_widths_snap_to_the_three_tiers() {
        let snapped: Vec<f32> = [442.0, 460.0, 480.0, 520.0, 602.0, 800.0].into_iter().map(dialog_width).collect();
        assert_eq!(snapped, [440.0, 440.0, 520.0, 520.0, 640.0, 800.0]);
    }
}
