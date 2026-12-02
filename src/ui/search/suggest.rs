//! The filter suggestions under the header's search box: filter names while a word is being typed
//! (`fr` gives `from:`), then the values that fit (members, channels, kinds, dates). Up / Down move
//! the highlight, Tab takes the highlighted row (the first when none is), Enter takes it only after
//! the arrows moved (else Enter searches), a click takes any row. Draws only; the box applies the pick.
//! OWNERSHIP: ui-messages implementer.

use super::filters::Sug;
use super::Pal;
use egui::{pos2, vec2, Align2, FontId, Frame, Key, Margin, Order, Rect, Sense, Stroke};

const ROW_H: f32 = 32.0;

/// The popup's layer, to tell a click on it from a click away (the box must keep its focus).
pub(super) fn layer() -> egui::LayerId {
    egui::LayerId::new(Order::Foreground, egui::Id::unique("rc_search_suggest"))
}

fn selected_id() -> egui::Id {
    egui::Id::unique("rc_search_suggest_sel")
}

/// Moves the highlight with the arrow keys (taken before the box sees them); None = not moved yet.
/// A change of the list (`reset`) starts over.
pub(super) fn step(ctx: &egui::Context, count: usize, reset: bool) -> Option<usize> {
    let mut sel: Option<usize> = if reset { None } else { ctx.data(|d| d.get_temp(selected_id())).flatten() };
    let (down, up) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)));
    let n = count.max(1);
    if down {
        sel = Some(sel.map_or(0, |s| (s + 1) % n));
    } else if up {
        sel = Some(sel.map_or(n - 1, |s| (s + n - 1) % n));
    }
    sel = sel.filter(|s| *s < count);
    ctx.data_mut(|d| d.insert_temp(selected_id(), sel));
    sel
}

/// The keys that take a row this pass, consumed so the box never sees them: Tab (the highlighted
/// row or the first) and Enter (only once the highlight moved).
pub(super) fn take_key(ctx: &egui::Context, sel: Option<usize>) -> Option<usize> {
    let (tab, enter) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Tab), sel.is_some() && i.consume_key(egui::Modifiers::NONE, Key::Enter)));
    (tab || enter).then(|| sel.unwrap_or(0))
}

/// The list under the box (`anchor` = the box's rect). Returns the row that was clicked.
pub(super) fn popup(ctx: &egui::Context, pal: &Pal, anchor: Rect, rows: &[Sug], selected: Option<usize>) -> Option<usize> {
    let frame = Frame::popup(&ctx.global_style()).fill(pal.tk.raised).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::same(8));
    let mut out = None;
    let w = anchor.width().max(280.0);
    egui::Area::new(layer().id).order(Order::Foreground).pivot(Align2::RIGHT_TOP).fixed_pos(anchor.right_bottom() + vec2(0.0, 6.0)).fade_in(false).show(ctx, |ui| {
        crate::ui::motion::own(ctx, ui.layer_id());
        frame.show(ui, |ui| {
            ui.set_width(w - 16.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let hot = ui.visuals().widgets.hovered.weak_bg_fill;
            for (i, s) in rows.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(w - 16.0, ROW_H), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &s.label));
                if resp.hovered() || selected == Some(i) {
                    ui.painter().rect_filled(rect, pal.radius, hot);
                }
                let detail = (!s.detail.is_empty()).then(|| ui.painter().layout_no_wrap(s.detail.clone(), FontId::proportional(pal.meta()), pal.muted));
                let room = rect.width() - 24.0 - detail.as_ref().map_or(0.0, |d| d.size().x + 12.0);
                let g = crate::ui::one_line(ui, s.label.as_str(), FontId::proportional(pal.size), pal.text, room.max(40.0));
                ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, pal.text);
                if let Some(d) = detail {
                    ui.painter().galley(pos2(rect.right() - 12.0 - d.size().x, rect.center().y - d.size().y / 2.0), d, pal.muted);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    out = Some(i);
                }
            }
        });
    });
    out
}
