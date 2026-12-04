//! The Rustcord design's panes: every column is a slice of the blurred aurora under a dark tint, grain, a soft
//! top glow and a lit rim, floating with gaps on the window's backdrop (`theme::glass`). In the Discord design
//! every helper here gives back the old value or paints nothing.

use super::{UiCx, light, messages, motion, sidebar, tabs};
use crate::config::{Design, ServerList, Settings};
use crate::theme::{self, Rgba, Theme, ThemeColors, glass as look};
use egui::epaint::{Mesh, RectShape, Shadow, Vertex, WHITE_UV};
use egui::emath::TSTransform;
use egui::{Color32, Context, CornerRadius, LayerId, Margin, Painter, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

pub use crate::theme::glass::Level;

/// Corner radius of a pane.
pub const PANE_R: u8 = 22;
/// The space between panes and to the window edge.
const GAP: f32 = 10.0;

/// Where a column sits: its outer margin leaves the gap on the sides that border the window or another pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Rail,
    List,
    Right,
    Center,
}

/// 10 px between panes in the Rustcord design, none in the Discord design.
pub fn gap() -> f32 {
    if theme::is_rustcord() { GAP } else { 0.0 }
}

pub fn rail_w_for(rustcord: bool, list: ServerList) -> f32 {
    match (rustcord, list) {
        (false, _) => 72.0,
        (true, ServerList::Icons) => 84.0,
        (true, ServerList::Names) => 220.0,
    }
}

/// The server column, outer margin included (72 in the Discord design).
pub fn rail_w(s: &Settings) -> f32 {
    rail_w_for(theme::is_rustcord(), s.server_list)
}

/// What is inside `rail_w`: the capsule's width.
pub fn rail_inner(s: &Settings) -> f32 {
    rail_w(s) - 2.0 * gap()
}

/// What the channel list's width budget subtracts for the server column and the gaps around the panes.
pub fn chrome_w(s: &Settings) -> f32 {
    if theme::is_rustcord() { rail_w(s) + 3.0 * GAP } else { rail_w(s) }
}

pub fn margins_for(rustcord: bool, at: Gap, lists: f32) -> Margin {
    if !rustcord {
        return Margin::ZERO;
    }
    let g = |k: f32| (GAP * k).round() as i8;
    match at {
        Gap::Rail => Margin { left: g(lists), right: g(lists), top: g(1.0), bottom: 0 },
        Gap::List => Margin { left: 0, right: g(lists), top: g(1.0), bottom: 0 },
        Gap::Right => Margin { left: 0, right: g(1.0), top: g(1.0), bottom: g(1.0) },
        Gap::Center => Margin { left: g(1.0 - lists), right: g(1.0), top: g(1.0), bottom: g(1.0) },
    }
}

/// A column's frame: the flat fill in the Discord design, only the outer margin (the pane is painted inside) in the Rustcord design.
pub fn frame(fill: Rgba, at: Gap, lists: f32) -> egui::Frame {
    if theme::is_rustcord() {
        egui::Frame::new().outer_margin(margins_for(true, at, lists))
    } else {
        egui::Frame::new().fill(fill.to_color32())
    }
}

/// The rim's colour along the diagonal: lit at the top left, teal at the bottom right.
fn rim() -> [(f32, Color32); 5] {
    let white = Color32::from_white_alpha;
    [(0.0, white(128)), (0.24, white(31)), (0.52, white(8)), (0.78, white(6)), (1.0, Color32::from_rgba_unmultiplied(70, 224, 206, 41))]
}

/// What `begin` reserves and the panes drawn since add their shadows to, in `ctx` temp data: the slot on the
/// background layer, and (rect, radius, level) per pane.
#[derive(Clone, Default)]
struct Pending {
    slot: Option<egui::layers::ShapeIdx>,
    panes: Vec<(Rect, u8, Level)>,
}

fn pending_id() -> egui::Id {
    egui::Id::unique("rc_glass_pending")
}

fn shape(ctx: &Context, rect: Rect, shadow: Rect, r: u8, level: Level) -> Shape {
    let Some(f) = look::frame(ctx).filter(|_| theme::is_rustcord()) else { return Shape::Noop };
    let i = level as usize;
    let cr = CornerRadius::same(r);
    if !f.hc {
        ctx.data_mut(|d| {
            let p = d.get_temp_mut_or_default::<Pending>(pending_id());
            if p.slot.is_some() {
                p.panes.push((shadow, r, level));
            }
        });
    }
    if !f.glass {
        let mut shapes = vec![RectShape::filled(rect, cr, f.solid[i]).into()];
        if f.border != Stroke::NONE {
            shapes.push(RectShape::stroke(rect, cr, f.border, StrokeKind::Inside).into());
        }
        return Shape::Vec(shapes);
    }
    let mut shapes = Vec::with_capacity(5);
    if let Some(tex) = f.tex {
        let uv = Rect::from_min_max(((rect.min - f.window.min) / f.window.size()).to_pos2(), ((rect.max - f.window.min) / f.window.size()).to_pos2());
        shapes.push(RectShape::filled(rect, cr, Color32::WHITE).with_texture(tex, uv).into());
        shapes.extend(wash(ctx, rect, cr, f.window));
    }
    shapes.push(RectShape::filled(rect, cr, f.tints[i]).into());
    if let Some(grain) = f.grain {
        let uv = Rect::from_min_max((rect.min.to_vec2() / 160.0).to_pos2(), (rect.max.to_vec2() / 160.0).to_pos2());
        shapes.push(RectShape::filled(rect, cr, Color32::WHITE).with_texture(grain, uv).into());
    }
    // The top glow: white fading out over the first 48 px, and in and out sideways over the corners' curve (no hard edge).
    let (x0, x1, y0, y1) = (rect.left() + f32::from(r), rect.right() - f32::from(r), rect.top(), rect.top() + 48.0);
    if x1 - x0 > 32.0 {
        let mut mesh = Mesh::default();
        for (x, k) in [(x0, 0), (x0 + 16.0, 1), (x1 - 16.0, 1), (x1, 0)] {
            for (y, a) in [(y0, 14 * k), (y1, 0)] {
                mesh.vertices.push(Vertex { pos: pos2(x, y), uv: WHITE_UV, color: Color32::from_white_alpha(a) });
            }
        }
        mesh.indices.extend((0..3).flat_map(|i| [2 * i, 2 * i + 2, 2 * i + 3, 2 * i, 2 * i + 3, 2 * i + 1]));
        shapes.push(Shape::mesh(mesh));
    }
    shapes.push(light::rim_diagonal(rect, cr, &rim()));
    Shape::Vec(shapes)
}

/// One pane at `rect` with radius `r` as a shape (for a `Shape::Noop` slot added before the content); Noop in the Discord design.
#[allow(dead_code)] // the rail, the user chip and the voice dock (later lanes)
pub fn pane_shape(ctx: &Context, rect: Rect, r: u8, level: Level) -> Shape {
    shape(ctx, rect, rect, r, level)
}

/// A pane at `rect` on `painter` (its shadow follows the part the painter's clip shows).
pub fn pane_at(ctx: &Context, painter: &Painter, rect: Rect, r: u8, level: Level) {
    painter.add(shape(ctx, rect, rect.intersect(painter.clip_rect()), r, level));
}

/// A pane over `ui.max_rect()`.
pub fn pane(ui: &Ui, level: Level) {
    pane_at(ui.ctx(), ui.painter(), ui.max_rect(), PANE_R, level);
}

/// The channel list's card: the flat card of the Discord design, a side pane above the user panel's reserve in the Rustcord design.
pub fn card(ui: &Ui, full: Rect, c: &ThemeColors, card: Rgba, reserve: f32) {
    if theme::is_rustcord() {
        pane_at(ui.ctx(), ui.painter(), full.with_max_y(full.bottom() - reserve), PANE_R, Level::Side);
    } else {
        sidebar::paint_card(ui.painter(), full, &ThemeColors { sidebar: card, ..c.clone() });
    }
}

/// The chat's pane with the tab bar and the header inside it (the Discord design draws those across the page, outside).
pub fn chat_pane(ui: &mut Ui, cx: &mut UiCx<'_>) {
    if theme::is_rustcord() {
        pane(ui, Level::Chat);
        tabs::bar(ui, cx);
        messages::chat_header(ui, cx);
    }
}

/// Runs `add` in what is left of `ui` under the panels `chat_pane` showed in it (views read `ui.max_rect()`, which
/// those panels do not shrink); the Discord design showed none, so `add` runs in `ui` itself.
pub fn below<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !theme::is_rustcord() {
        return add(ui);
    }
    let rest = ui.available_rect_before_wrap();
    ui.scope_builder(egui::UiBuilder::new().id_salt("chat_rest").max_rect(rest), add).inner
}

/// The hairline between columns; none between panes.
pub fn edge(c: &ThemeColors) -> Stroke {
    if theme::is_rustcord() { Stroke::NONE } else { sidebar::line(c) }
}

/// The title bar's fill: none on the main screen of the Rustcord design (it sits on the aurora).
pub fn title_fill(theme: &Theme, main: bool) -> Color32 {
    if !theme::is_rustcord() {
        theme.panel_fills().frame.to_color32()
    } else if main {
        Color32::TRANSPARENT
    } else {
        theme.colors.guild_bar.to_color32()
    }
}

/// The dimming behind the settings layer: none on the aurora.
pub fn scrim(c: Color32) -> Color32 {
    if theme::is_rustcord() { Color32::TRANSPARENT } else { c }
}

/// How the settings layer settles while it fades in: 0.98 -> 1 in the Discord design, a 16 px rise in the Rustcord design.
pub fn settings_motion(rect: Rect, shown: f32) -> TSTransform {
    if theme::is_rustcord() {
        TSTransform::from_translation(vec2(0.0, 16.0 * (1.0 - shown)))
    } else {
        motion::about(rect.center(), egui::lerp(0.98..=1.0, shown))
    }
}

/// A colour over the aurora (SpotifyControls' lyrics: the cover's colours): a small texture stretched over the
/// window at `alpha`, in the gaps and under every pane's tint. Set each frame it shows; gone a frame after the last.
#[derive(Clone, Copy)]
struct Wash {
    tex: egui::TextureId,
    alpha: f32,
    pass: u64,
}

fn wash_id() -> egui::Id {
    egui::Id::unique("rc_glass_wash")
}

pub fn set_wash(ctx: &Context, tex: egui::TextureId, alpha: f32) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(wash_id(), Wash { tex, alpha, pass }));
}

/// The wash over `rect`, its picture mapped to the window (inset so its edges never show).
fn wash(ctx: &Context, rect: Rect, cr: CornerRadius, window: Rect) -> Option<Shape> {
    let w = ctx.data(|d| d.get_temp::<Wash>(wash_id())).filter(|w| w.pass + 1 >= ctx.cumulative_pass_nr() && w.alpha > 0.0)?;
    Some(RectShape::filled(rect, cr, Color32::WHITE.gamma_multiply(w.alpha)).with_texture(w.tex, wash_uv(rect, window)).into())
}

/// Where `rect` samples the wash: the window spans 0.15..0.85 of the picture.
fn wash_uv(rect: Rect, window: Rect) -> Rect {
    let at = |p: egui::Pos2| pos2(0.15, 0.15) + ((p - window.min) / window.size()) * 0.7;
    Rect::from_min_max(at(rect.min), at(rect.max))
}

/// Reserves the place of this frame's shadows: one slot on the background layer before any panel, so they all sit under every pane.
pub fn begin(ctx: &Context) {
    if let Some(f) = look::frame(ctx).filter(|f| f.glass && theme::is_rustcord())
        && let Some(w) = wash(ctx, f.window, CornerRadius::ZERO, f.window)
    {
        ctx.layer_painter(LayerId::background()).add(w);
    }
    let slot = ctx.layer_painter(LayerId::background()).add(Shape::Noop);
    ctx.data_mut(|d| d.insert_temp(pending_id(), Pending { slot: Some(slot), panes: Vec::new() }));
}

/// Fills the slot `begin` reserved with the shadows of the panes drawn since.
pub fn end(ctx: &Context) {
    let Some(Pending { slot: Some(slot), panes }) = ctx.data_mut(|d| d.remove_temp::<Pending>(pending_id())) else { return };
    let shade = |offset: [i8; 2], blur: u8, alpha: u8| Shadow { offset, blur, spread: 0, color: Color32::from_black_alpha(alpha) };
    let shapes = panes.into_iter().flat_map(|(rect, r, level)| {
        let pair = match level {
            Level::Float => [shade([0, 28], 64, 184), shade([0, 2], 6, 102)],
            _ => [shade([0, 20], 48, 150), shade([0, 2], 6, 89)],
        };
        pair.map(|s| Shape::from(s.as_shape(rect, CornerRadius::same(r))))
    });
    ctx.layer_painter(LayerId::background()).set(slot, Shape::Vec(shapes.collect()));
}

/// Switches the design (Appearance, the first-start chooser): the theme follows at once; the caller saves.
#[allow(dead_code)] // Appearance and the first-start chooser (a later lane)
pub fn switch_design(ctx: &Context, cx: &mut UiCx<'_>, d: Design) {
    cx.settings.design = Some(d);
    cx.settings.publish();
    *cx.theme = theme::wear(cx.settings);
    theme::set_discord_font(ctx, cx.settings.use_discord_font && d == Design::Discord);
    cx.view.theme_dirty = true;
}

/// Wears the theme again after the backdrop, glass or Reduce transparency changed.
#[allow(dead_code)] // Appearance (a later lane)
pub fn rewear(cx: &mut UiCx<'_>) {
    cx.settings.publish();
    *cx.theme = theme::wear(cx.settings);
    cx.view.theme_dirty = true;
}

impl messages::Pal {
    /// The header and composer bands: the page colour, none on glass (the pane shows through).
    pub fn band(&self) -> Color32 {
        if theme::is_rustcord() { Color32::TRANSPARENT } else { self.bg }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discord_design_has_no_margins() {
        for at in [Gap::Rail, Gap::List, Gap::Right, Gap::Center] {
            assert_eq!(margins_for(false, at, 1.0), Margin::ZERO);
        }
    }

    #[test]
    fn the_rustcord_design_leaves_10_px_gaps() {
        assert_eq!(margins_for(true, Gap::Center, 0.0).left, 10);
        assert_eq!(margins_for(true, Gap::Center, 1.0).left, 0);
        assert_eq!(margins_for(true, Gap::Rail, 1.0), Margin { left: 10, right: 10, top: 10, bottom: 0 });
        assert_eq!(margins_for(true, Gap::Right, 1.0), Margin { left: 0, right: 10, top: 10, bottom: 10 });
    }

    #[test]
    fn the_server_column_has_a_width_per_design() {
        assert_eq!(rail_w_for(false, ServerList::Names), 72.0);
        assert_eq!(rail_w_for(true, ServerList::Icons), 84.0);
        assert_eq!(rail_w_for(true, ServerList::Names), 220.0);
    }

    #[test]
    fn the_wash_spans_the_window_and_each_pane_takes_its_own_part() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 500.0));
        let whole = wash_uv(window, window);
        assert!((whole.min - pos2(0.15, 0.15)).length() < 1e-5 && (whole.max - pos2(0.85, 0.85)).length() < 1e-5);
        let right_half = wash_uv(Rect::from_min_max(pos2(500.0, 0.0), pos2(1000.0, 500.0)), window);
        assert!((right_half.min.x - 0.5).abs() < 1e-5 && (right_half.max.x - 0.85).abs() < 1e-5);
    }
}
