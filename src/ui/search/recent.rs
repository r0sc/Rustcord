//! Recent searches (extra-027): focusing the empty search box lists the last searches under it,
//! newest first, with Clear. A click or Enter on one searches it again; the list is kept on this
//! device (`Settings::recent_searches`) and holds only what the user typed and sent with Enter.

use super::{Pal, UiCx};
use crate::config::MAX_RECENT_SEARCHES;
use egui::{pos2, vec2, Align2, FontId, Frame, Key, Margin, Order, Rect, Sense, Stroke};

/// What the user did in the list this pass.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    /// Search this again.
    Pick(String),
    /// Forget them all.
    Clear,
}

/// Puts `query` first in `list` (an earlier copy, whatever its case, goes), at most
/// `MAX_RECENT_SEARCHES` long. True when the list changed.
pub(super) fn remember(list: &mut Vec<String>, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() || list.first().is_some_and(|f| f == q) {
        return false;
    }
    list.retain(|x| !x.eq_ignore_ascii_case(q) && x.to_lowercase() != q.to_lowercase());
    list.insert(0, q.to_owned());
    list.truncate(MAX_RECENT_SEARCHES);
    true
}

/// The popup's layer, to tell a click on it from a click away (the box must keep its focus).
pub(super) fn layer() -> egui::LayerId {
    egui::LayerId::new(Order::Foreground, egui::Id::unique("rc_recent_searches"))
}

fn selected_id() -> egui::Id {
    egui::Id::unique("rc_recent_searches_sel")
}

/// Moves the selection with the arrow keys (None = nothing picked, the box keeps Enter).
pub(super) fn step(ctx: &egui::Context, count: usize) -> Option<usize> {
    let mut sel: Option<usize> = ctx.data(|d| d.get_temp(selected_id())).flatten();
    let (down, up) = ctx.input(|i| (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp)));
    if down {
        sel = Some(sel.map_or(0, |s| (s + 1) % count.max(1)));
    } else if up {
        sel = Some(sel.map_or(count.saturating_sub(1), |s| (s + count.max(1) - 1) % count.max(1)));
    }
    sel = sel.filter(|s| *s < count);
    ctx.data_mut(|d| d.insert_temp(selected_id(), sel));
    sel
}

/// The height of the popup for `count` searches (its margins, heading and rows).
pub(super) fn height(count: usize) -> f32 {
    18.0 + 28.0 + 32.0 * count as f32
}

/// The list under the box (`anchor` = the box's rect): a heading with Clear and one row per
/// search. `selected`: the row the arrow keys are on. Draws only; the caller acts on the result.
pub(super) fn popup(ctx: &egui::Context, cx: &mut UiCx<'_>, pal: &Pal, anchor: Rect, selected: Option<usize>) -> Option<Action> {
    let frame = Frame::popup(&ctx.global_style()).fill(pal.tk.raised).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::same(8));
    let mut out = None;
    let w = anchor.width().max(400.0);
    egui::Area::new(layer().id).order(Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(anchor.right_bottom() + vec2(0.0, 6.0)).fade_in(false).show(ctx, |ui| {
        crate::ui::motion::own(ctx, ui.layer_id());
        frame.show(ui, |ui| {
            ui.set_width(w - 16.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let (head, _) = ui.allocate_exact_size(vec2(w - 16.0, 28.0), Sense::hover());
            ui.painter().text(pos2(head.left() + 8.0, head.center().y), Align2::LEFT_CENTER, "Recent searches", FontId::new(pal.label(), crate::theme::semibold_family()), pal.muted);
            let mut clear = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(pos2(head.right() - 30.0, head.center().y), vec2(60.0, 24.0))));
            if crate::ui::messages::small_button(&mut clear, pal, "Clear", pal.text).on_hover_text("Forget your recent searches").clicked() {
                out = Some(Action::Clear);
            }
            let hot = ui.visuals().widgets.hovered.weak_bg_fill;
            for (i, text) in cx.settings.recent_searches.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(w - 16.0, 32.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
                if resp.hovered() || selected == Some(i) {
                    ui.painter().rect_filled(rect, pal.radius, hot);
                }
                crate::ui::icons::paint(ui.painter(), crate::ui::icons::Icon::Clock, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(14.0, 14.0)), pal.muted, egui::Color32::TRANSPARENT);
                let g = crate::ui::one_line(ui, text.as_str(), FontId::proportional(pal.size), pal.text, rect.width() - 44.0);
                ui.painter().galley(pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0), g, pal.text);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    out = Some(Action::Pick(text.clone()));
                }
            }
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_goes_first_once_and_the_list_is_bounded() {
        let mut list = Vec::new();
        assert!(remember(&mut list, "  rust "));
        assert!(remember(&mut list, "egui"));
        assert_eq!(list, ["egui", "rust"]);
        assert!(!remember(&mut list, "egui"), "already first");
        assert!(remember(&mut list, "RUST"), "the same words in another case move up, not twice");
        assert_eq!(list, ["RUST", "egui"]);
        assert!(!remember(&mut list, "   "), "nothing to keep");
        for i in 0..20 {
            remember(&mut list, &format!("q{i}"));
        }
        assert_eq!(list.len(), MAX_RECENT_SEARCHES);
        assert_eq!(list[0], "q19");
    }
}
