//! The bar under the title bar while Streamer Mode is on (docs/DESIGN.md §callouts): it says so, Disable
//! turns the mode off, the x hides only the bar until the mode is turned on again.

use super::icons::Icon;
use super::messages::{Pal, vector_button};
use super::{UiCx, one_line, semibold};
use egui::{Align, Layout, Sense, UiBuilder, vec2};

const BAR_H: f32 = 32.0;

/// Whether the bar shows: the mode is on and the bar was not hidden. Turning the mode off brings the bar back for next time.
fn shown(enabled: bool, hidden: &mut bool) -> bool {
    if !enabled {
        *hidden = false;
    }
    enabled && !*hidden
}

/// Draws the bar; returns its height (0 when it is not shown).
pub fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>) -> f32 {
    if !shown(cx.settings.streamer.enabled, &mut cx.view.streamer_bar_hidden) {
        return 0.0;
    }
    let pal = Pal::new(cx.theme);
    let (fill, ink) = (cx.theme.colors.accent.to_color32(), cx.theme.colors.accent_text.to_color32());
    let (mut disable, mut hide) = (false, false);
    egui::Panel::top("streamer_bar").exact_size(BAR_H).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(fill)).show(ui, |ui| {
        let rect = ui.max_rect();
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::right_to_left(Align::Center)), |ui| {
            hide = vector_button(ui, &pal, Icon::Close, "Hide this bar", 24.0, false, ink).clicked();
            let label = one_line(ui, "Disable", semibold(pal.body()), ink, 120.0);
            let (btn, resp) = ui.allocate_exact_size(vec2(label.size().x + 20.0, 24.0), Sense::click());
            let resp = resp.on_hover_text("Turn Streamer mode off");
            let a = if resp.is_pointer_button_down_on() { 0.35 } else if resp.hovered() { 0.25 } else { 0.15 };
            ui.painter().rect_filled(btn, pal.radius, ink.gamma_multiply(a));
            ui.painter().galley(btn.center() - label.size() / 2.0, label, ink);
            disable = resp.clicked();
        });
        let text = one_line(ui, "Streamer mode is on", semibold(pal.body()), ink, rect.width() - 200.0);
        ui.painter().galley(rect.center() - text.size() / 2.0, text, ink);
    });
    if hide {
        cx.view.streamer_bar_hidden = true;
    }
    if disable {
        cx.settings.streamer.enabled = false;
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
    BAR_H
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn the_bar_shows_while_the_mode_is_on_until_hidden_and_returns_with_the_mode() {
        let mut hidden = false;
        assert!(!shown(false, &mut hidden));
        assert!(shown(true, &mut hidden));
        hidden = true;
        assert!(!shown(true, &mut hidden), "hidden stays hidden while the mode stays on");
        assert!(!shown(false, &mut hidden) && !hidden, "turning the mode off forgets the hiding");
        assert!(shown(true, &mut hidden));
    }
}
