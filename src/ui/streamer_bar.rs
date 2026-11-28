//! The bar under the title bar while Streamer Mode is on: a neutral raised bar (the purple budget is one fill per view, §1), the
//! Streaming icon in the live pink says so, Disable
//! turns the mode off, the x hides only the bar until the mode is turned on again.

use super::icons::Icon;
use super::icons;
use super::messages::{Btn, Pal, button, vector_button};
use super::{UiCx, one_line, semibold};
use egui::{Align, Layout, UiBuilder, vec2};

const BAR_H: f32 = 40.0;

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
    let (fill, ink) = (pal.tk.raised, pal.text);
    // The x is the only control that is not a button: draw it in the text colour at rest.
    let icon_pal = Pal { muted: ink, ..pal };
    let (mut disable, mut hide) = (false, false);
    egui::Panel::top("streamer_bar").exact_size(BAR_H).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(fill)).show(ui, |ui| {
        let rect = ui.max_rect();
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::right_to_left(Align::Center)), |ui| {
            hide = vector_button(ui, &icon_pal, Icon::Close, "Hide this bar", 24.0, false, ink).clicked();
            disable = button(ui, &pal, Btn::Secondary, "Disable", true).on_hover_text("Turn Streamer mode off").clicked();
        });
        let text = one_line(ui, "Streamer mode is on", semibold(pal.body()), ink, rect.width() - 240.0);
        let at = rect.center() - vec2(text.size().x + 26.0, text.size().y) / 2.0;
        icons::paint(ui.painter(), Icon::Streaming, egui::Rect::from_min_size(egui::pos2(at.x, rect.center().y - 9.0), vec2(18.0, 18.0)), pal.tk.live, fill);
        ui.painter().galley(egui::pos2(at.x + 26.0, at.y), text, ink);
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
