//! Zoom and pan of a watched stream (in the grid the plain wheel scrolls the grid, Ctrl+wheel zooms there
//! and a drag does nothing): in the focused view the wheel zooms about the pointer (up to `MAX` times the fitted
//! picture), a drag pans, + and - zoom, the arrow keys pan. A double-click, Esc or 0 puts it back
//! (also from the grid). Wheel and drag follow the pointer at once; reset and the keys glide
//! (ease-in-out, `BASE` / `FAST`, none with Reduced motion). Local only, per stream, forgotten with
//! the stream.
//! OWNERSHIP: video-ui engineer.

use super::*;
use crate::ui::motion;
use crate::ui::viewer::{clamp_pan, zoom_about};
use egui::emath::easing;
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

/// The picture as fitted.
const FITTED: Zoom = Zoom { scale: 1.0, pan: Vec2::ZERO };

/// A glide from `from` to the target the zoom map holds (None = fitted), started at `at` (ctx time).
#[derive(Clone, Copy, Debug)]
pub(super) struct Glide {
    from: Zoom,
    at: f64,
    secs: f32,
}

/// `from` -> `to` at `k` (0..=1, already eased).
fn blend(from: Zoom, to: Zoom, k: f32) -> Zoom {
    Zoom { scale: egui::lerp(from.scale..=to.scale, k), pan: from.pan + (to.pan - from.pan) * k }
}

/// The zoom to paint now: the target, or part of the way from where a reset or key move began.
pub(super) fn shown(call: &mut CallUi, ctx: &egui::Context, key: &VideoKey) -> Option<Zoom> {
    let target = call.zoom.get(key).copied();
    // No glide running: the target as it is (None = fitted).
    let Some(g) = call.glide.get(key).copied() else { return target };
    let dur = motion::secs(ctx, g.secs);
    let lin = if dur > 0.0 { (ctx.input(|i| i.time) - g.at) as f32 / dur } else { 1.0 };
    if lin >= 1.0 {
        call.glide.remove(key);
        return target;
    }
    ctx.request_repaint();
    let z = blend(g.from, target.unwrap_or(FITTED), easing::cubic_in_out(lin.max(0.0)));
    (z.scale > 1.0 + 1e-4).then_some(z)
}

/// Whether the wheel zooms this stream: only in the focused stream view, and fully zoomed out
/// scrolling down is the stage's own scrolling.
fn wheel_zooms(focused: bool, wheel: f32, zoomed: bool) -> bool {
    focused && wheel != 0.0 && (wheel > 0.0 || zoomed)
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

/// The wheel, drag, double-click, Esc and keys of the stream tile `resp` that shows `key` in `rect`;
/// `focused`: it is the expanded tile (the only place that zooms with the plain wheel and pans; the grid zooms on Ctrl+wheel).
pub(super) fn interact(ui: &mut egui::Ui, cx: &mut UiCx<'_>, key: &VideoKey, resp: &egui::Response, rect: Rect, focused: bool) {
    let Some(size) = cx.view.call_ui.textures.get(key).map(|t| t.1.size_vec2()) else { return };
    let (fit, room) = (super::fit(rect, size).size(), rect.size());
    let cur = cx.view.call_ui.zoom.get(key).copied();
    let mut next = cur;
    // How long a glide the change gets: a reset takes BASE, a key step FAST; the pointer's own moves none.
    let mut glide = None;
    let esc = cur.is_some() && cx.view.modal.is_none() && pressed(ui, Key::Escape);
    if cur.is_some() && (resp.double_clicked() || esc) {
        (next, glide) = (None, Some(motion::BASE));
    } else if focused {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if resp.hovered() && wheel_zooms(focused, wheel, cur.is_some()) {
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
                (next, glide) = (rescale(next, scale * KEY_STEP, Vec2::ZERO, fit, room), Some(motion::FAST));
            } else if pressed(ui, Key::Minus) {
                (next, glide) = (rescale(next, scale / KEY_STEP, Vec2::ZERO, fit, room), Some(motion::FAST));
            } else if pressed(ui, Key::Num0) {
                (next, glide) = (None, Some(motion::BASE));
            }
            if let Some(z) = next {
                for (k, by) in [(Key::ArrowLeft, vec2(PAN_STEP, 0.0)), (Key::ArrowRight, vec2(-PAN_STEP, 0.0)), (Key::ArrowUp, vec2(0.0, PAN_STEP)), (Key::ArrowDown, vec2(0.0, -PAN_STEP))] {
                    if pressed(ui, k) {
                        (next, glide) = (Some(panned(z, by, fit, room)), Some(motion::FAST));
                    }
                }
            }
        }
    } else if resp.hovered() {
        // In the grid the plain wheel scrolls the grid; Ctrl+wheel zooms about the pointer.
        let by = ui.input(|i| i.zoom_delta());
        if by != 1.0 {
            let at = resp.hover_pos().map_or(Vec2::ZERO, |p| p - rect.center());
            next = rescale(cur, cur.map_or(1.0, |z| z.scale) * by, at, fit, room);
        }
    }
    if next != cur {
        // Where the picture is drawn now (mid-glide counts), so a new glide starts from there.
        let from = shown(&mut cx.view.call_ui, ui.ctx(), key).unwrap_or(FITTED);
        match glide {
            Some(secs) => _ = cx.view.call_ui.glide.insert(key.clone(), Glide { from, at: ui.input(|i| i.time), secs }),
            None => _ = cx.view.call_ui.glide.remove(key),
        }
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
    fn only_the_focused_stream_zooms_with_the_wheel() {
        assert!(!wheel_zooms(false, 40.0, true), "in the grid the wheel scrolls the grid, zoomed or not");
        assert!(wheel_zooms(true, 40.0, false), "up zooms in");
        assert!(!wheel_zooms(true, -40.0, false), "fully zoomed out, down scrolls the stage");
        assert!(wheel_zooms(true, -40.0, true), "down zooms out");
        assert!(!wheel_zooms(true, 0.0, true));
    }

    #[test]
    fn a_glide_runs_from_where_it_was_to_the_target() {
        let a = Zoom { scale: 3.0, pan: vec2(-60.0, 20.0) };
        assert_eq!(blend(a, FITTED, 0.0), a);
        assert_eq!(blend(a, FITTED, 1.0), FITTED);
        let mid = blend(a, FITTED, 0.5);
        assert_eq!((mid.scale, mid.pan), (2.0, vec2(-30.0, 10.0)));
    }

    #[test]
    fn shown_is_the_target_without_a_glide_and_blends_during_one() {
        let ctx = egui::Context::default();
        let key = VideoKey::Stream("k".into());
        let a = Zoom { scale: 3.0, pan: vec2(10.0, 0.0) };
        let mut call = CallUi::default();
        call.zoom.insert(key.clone(), a);
        assert_eq!(shown(&mut call, &ctx, &key), Some(a), "no glide: the zoom itself");
        call.glide.insert(key.clone(), Glide { from: FITTED, at: -5.0e5, secs: 1.0e6 });
        let mid = shown(&mut call, &ctx, &key).unwrap();
        assert!(mid.scale < a.scale, "mid-glide: part of the way");
        call.glide.insert(key.clone(), Glide { from: FITTED, at: -1.0e9, secs: 0.1 });
        assert_eq!(shown(&mut call, &ctx, &key), Some(a), "finished: the target");
        assert!(call.glide.is_empty(), "and the glide is gone");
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
