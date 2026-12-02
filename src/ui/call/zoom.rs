//! Zoom and pan of a watched stream: the wheel zooms about the pointer (up to `MAX` times the fitted
//! picture), a drag pans, a double-click or Esc puts it back; with the tile focused, + and - zoom,
//! the arrow keys pan and 0 resets. Local only, per stream, forgotten with the stream.
//! OWNERSHIP: video-ui engineer.

use super::*;
use crate::ui::viewer::{clamp_pan, zoom_about};
use egui::{Key, Modifiers};

/// The most the picture is magnified (times its fitted size).
pub(super) const MAX: f32 = 8.0;
/// One wheel notch (40 points) and one key press.
const WHEEL_STEP: f32 = 1.1;
const KEY_STEP: f32 = 1.25;
const PAN_STEP: f32 = 60.0;

/// A zoomed stream: the magnification and where the picture's centre sits from the tile's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Zoom {
    pub scale: f32,
    pub pan: Vec2,
}

impl Zoom {
    /// The zoomed picture for the fitted one `fit`.
    pub(super) fn image(self, fit: Rect) -> Rect {
        Rect::from_center_size(fit.center() + self.pan, fit.size() * self.scale)
    }
}

/// `scale` (clamped to 1..=MAX) about `at` (from the tile's centre); None = fitted again. `fit` is
/// the fitted picture's size, `room` the tile's.
pub(super) fn rescale(z: Option<Zoom>, scale: f32, at: Vec2, fit: Vec2, room: Vec2) -> Option<Zoom> {
    let Zoom { scale: s0, pan } = z.unwrap_or(Zoom { scale: 1.0, pan: Vec2::ZERO });
    let s1 = scale.clamp(1.0, MAX);
    (s1 > 1.0 + 1e-4).then(|| Zoom { scale: s1, pan: clamp_pan(zoom_about(s0, s1, pan, at), fit * s1, room) })
}

/// `z` moved by `by`, kept inside the picture.
pub(super) fn panned(z: Zoom, by: Vec2, fit: Vec2, room: Vec2) -> Zoom {
    Zoom { pan: clamp_pan(z.pan + by, fit * z.scale, room), ..z }
}

fn pressed(ui: &mut egui::Ui, k: Key) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, k))
}

/// The wheel, drag, double-click, Esc and keys of the stream tile `resp` that shows `key` in `rect`.
pub(super) fn interact(ui: &mut egui::Ui, cx: &mut UiCx<'_>, key: &VideoKey, resp: &egui::Response, rect: Rect) {
    let Some(size) = cx.view.call_ui.textures.get(key).map(|t| t.1.size_vec2()) else { return };
    let (fit, room) = (super::fit(rect, size).size(), rect.size());
    let cur = cx.view.call_ui.zoom.get(key).copied();
    let mut next = cur;
    let esc = cur.is_some() && cx.view.modal.is_none() && pressed(ui, Key::Escape);
    if cur.is_some() && (resp.double_clicked() || esc) {
        next = None;
    } else {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        // Fully zoomed out, scrolling down is the stage's own scrolling.
        if resp.hovered() && wheel != 0.0 && (wheel > 0.0 || cur.is_some()) {
            let at = resp.hover_pos().map_or(Vec2::ZERO, |p| p - rect.center());
            next = rescale(cur, cur.map_or(1.0, |z| z.scale) * WHEEL_STEP.powf(wheel / 40.0), at, fit, room);
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        if let (Some(z), true) = (next, resp.dragged()) {
            next = Some(panned(z, resp.drag_delta(), fit, room));
        }
        if resp.has_focus() {
            let scale = next.map_or(1.0, |z| z.scale);
            if pressed(ui, Key::Plus) || pressed(ui, Key::Equals) {
                next = rescale(next, scale * KEY_STEP, Vec2::ZERO, fit, room);
            } else if pressed(ui, Key::Minus) {
                next = rescale(next, scale / KEY_STEP, Vec2::ZERO, fit, room);
            } else if pressed(ui, Key::Num0) {
                next = None;
            }
            if let Some(z) = next {
                for (k, by) in [(Key::ArrowLeft, vec2(PAN_STEP, 0.0)), (Key::ArrowRight, vec2(-PAN_STEP, 0.0)), (Key::ArrowUp, vec2(0.0, PAN_STEP)), (Key::ArrowDown, vec2(0.0, -PAN_STEP))] {
                    if pressed(ui, k) {
                        next = Some(panned(z, by, fit, room));
                    }
                }
            }
        }
    }
    if next != cur {
        match next {
            Some(z) => _ = cx.view.call_ui.zoom.insert(key.clone(), z),
            None => _ = cx.view.call_ui.zoom.remove(key),
        }
        ui.ctx().request_repaint();
    }
    if next.is_some() {
        resp.clone().on_hover_cursor(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_zooms_about_the_pointer_and_stops_at_the_ends() {
        let (fit, room) = (vec2(160.0, 90.0), vec2(160.0, 90.0));
        let at = vec2(40.0, -10.0);
        let z = rescale(None, 2.0, at, fit, room).unwrap();
        // The picture point under the pointer stays there.
        assert!(((at - z.pan) / z.scale - at).length() < 1e-3, "the point under the pointer stays: {:?}", z.pan);
        assert_eq!(rescale(Some(z), 1.0, at, fit, room), None, "back to fitted");
        assert_eq!(rescale(Some(z), 0.2, at, fit, room), None, "never smaller than fitted");
        assert_eq!(rescale(None, 100.0, Vec2::ZERO, fit, room).map(|z| z.scale), Some(MAX), "never above MAX");
    }

    #[test]
    fn a_pan_stays_inside_the_picture() {
        let (fit, room) = (vec2(160.0, 90.0), vec2(160.0, 90.0));
        let z = Zoom { scale: 2.0, pan: Vec2::ZERO };
        assert_eq!(panned(z, vec2(500.0, -500.0), fit, room).pan, vec2(80.0, -45.0), "half the overflow at most");
        // A picture letterboxed in a wide tile stays centred along the bars until it outgrows them.
        let wide = vec2(400.0, 90.0);
        assert_eq!(panned(Zoom { scale: 1.2, pan: Vec2::ZERO }, vec2(30.0, 0.0), fit, wide).pan.x, 0.0);
    }

    #[test]
    fn the_zoomed_picture_is_the_fitted_one_scaled_about_the_tile_centre() {
        let fit = Rect::from_center_size(pos2(100.0, 50.0), vec2(160.0, 90.0));
        let r = Zoom { scale: 2.0, pan: vec2(10.0, 0.0) }.image(fit);
        assert_eq!((r.center(), r.size()), (pos2(110.0, 50.0), vec2(320.0, 180.0)));
    }
}
