//! The server list of the Rustcord design: a floating glass capsule (Icons) or pane (Names) as tall as its
//! content, the selected server in a lit lens (a plate in Names), the Names rows and the unread dot. The Discord
//! design never gets here: every caller checks `is_rustcord()` or `names()` first.

use super::*;
use crate::theme::{Tokens, glass as look};
use crate::ui::glass::{self, Level};
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
use egui::{Painter, Pos2, StrokeKind};
use std::sync::atomic::{AtomicBool, Ordering};

/// The lens: 52 px, radius 18, over a 40 px tile.
const LENS: f32 = 52.0;
const LENS_R: u8 = 18;
/// Names rows: the tile and its radius; indent of a folder's servers.
const NAMES_TILE: f32 = 32.0;
const NAMES_R: f32 = 8.0;
const INDENT: f32 = 12.0;
/// Room a mention badge takes at the right end of a Names row.
const BADGE_ROOM: f32 = 34.0;

static NAMES: AtomicBool = AtomicBool::new(false);

/// Whether the rail draws Names rows this frame (set by `guild_bar_in`, read by the tile helpers).
pub(super) fn names() -> bool {
    NAMES.load(Ordering::Relaxed)
}

pub(super) fn set_names(on: bool) {
    NAMES.store(on, Ordering::Relaxed);
}

/// Space above the first and under the last item: in Icons room for the lens inside the pill's rounded ends (at 8 px
/// it filled the end and read as a block stuck on top), 8 px in Names.
pub(super) fn pad() -> f32 {
    if names() { 8.0 } else { 14.0 }
}

/// The capsule's height for `content` px of items: `pad` above and under them, at most `avail`.
pub(super) fn capsule_h(content: f32, pad: f32, avail: f32) -> f32 {
    (content + 2.0 * pad).min(avail)
}

/// The capsule's scroll view this pass: the visible y range, how far the items run past its top and bottom, and
/// the rail's own opacity. Set while the rail's items are laid out (Rustcord design only).
#[derive(Clone, Copy)]
struct Edges {
    view: egui::Rangef,
    past: (f32, f32),
    base: f32,
}

fn edges_id() -> egui::Id {
    egui::Id::unique("rc_rail_edges")
}

/// At the top of the rail's scroll content (`top`: its origin): what `fade_row` and the lens fade by this pass.
/// The content's height is last pass's (`end_edges`).
pub(super) fn begin_edges(ui: &egui::Ui, on: bool, top: f32) {
    let view = ui.clip_rect().y_range();
    let h = ui.data(|d| d.get_temp::<f32>(edges_id().with("h")));
    let edges = on.then(|| Edges { view, past: (view.min - top, h.map_or(0.0, |h| top + h - view.max)), base: ui.opacity() });
    ui.data_mut(|d| d.insert_temp(edges_id(), edges));
}

/// After the rail's scroll area: the content's height, for the next pass's `begin_edges`.
pub(super) fn end_edges(ctx: &egui::Context, content_h: f32) {
    ctx.data_mut(|d| d.insert_temp(edges_id().with("h"), content_h));
}

fn edges(ctx: &egui::Context) -> Option<Edges> {
    ctx.data(|d| d.get_temp::<Option<Edges>>(edges_id())).flatten()
}

/// Opacity of a row centred at `y`: toward an end the items run past it fades out (gone 8 px from the edge, whole
/// 48 px in) instead of being cut by the capsule's rounded end. The fade comes in over the first 8 px of scroll,
/// so a list at rest at its top keeps its first row whole.
fn fade(y: f32, e: &Edges) -> f32 {
    let end = |d: f32, past: f32| 1.0 - (past / 8.0).clamp(0.0, 1.0) * (1.0 - ((d - 8.0) / 40.0).clamp(0.0, 1.0));
    end(y - e.view.min, e.past.0) * end(e.view.max - y, e.past.1)
}

/// What the row at `row` paints from here on fades with it (`fade`); its tile, dot, badge and name alike.
pub(super) fn fade_row(ui: &mut egui::Ui, row: Rect) {
    if let Some(e) = edges(ui.ctx()) {
        ui.set_opacity(e.base * fade(row.center().y, &e));
    }
}

/// Back to the rail's own opacity after the rows (the drop line and anything after them never fade).
pub(super) fn end_rows(ui: &mut egui::Ui) {
    if let Some(e) = edges(ui.ctx()) {
        ui.set_opacity(e.base);
    }
}

/// Pane radius of the rail: a pill for the icons, a plain pane for the names.
pub(super) fn radius(names: bool) -> u8 {
    if names { glass::PANE_R } else { 32 }
}

/// x of the unread dot's centre (6 px wide, 3..9 px inside the pane): in the capsule at the row's left edge, in
/// Names 5 px left of the inset row.
pub(super) fn dot_x(row_left: f32, names: bool) -> f32 {
    if names { row_left - 2.0 } else { row_left + 6.0 }
}

/// A tile's corner radius: 14 in the capsule, 8 in Names, `ICON_R` in the Discord design.
pub(super) fn tile_r() -> f32 {
    if names() {
        NAMES_R
    } else if crate::theme::is_rustcord() {
        14.0
    } else {
        ICON_R
    }
}

/// Side of the tile (the dragged server's ghost too).
pub(super) fn tile_px() -> f32 {
    if names() { NAMES_TILE } else { ICON }
}

/// Half the gap between two rows: where a drop between them starts.
pub(super) fn half_gap() -> f32 {
    if names() { 2.0 } else { 4.0 }
}

/// A slot's row and its tile: Icons / Discord the full-width row with a 40 px tile in its middle, Names the row
/// inset 8 px with a 32 px tile 6 px from its left edge.
pub(super) fn slot_rects(row: Rect) -> (Rect, Rect) {
    if names() {
        let row = row.shrink2(vec2(8.0, 0.0));
        (row, Rect::from_min_size(pos2(row.left() + 6.0, row.center().y - NAMES_TILE / 2.0), Vec2::splat(NAMES_TILE)))
    } else {
        (row, Rect::from_center_size(row.center(), Vec2::splat(ICON)))
    }
}

/// What drops, focus and lifts aim at: the whole row in Names, the tile otherwise.
pub(super) fn hit(row: Rect, icon: Rect) -> Rect {
    if names() { row } else { icon }
}

/// A folder's servers sit 12 px in under it in Names.
pub(super) fn indented<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if !names() {
        return add(ui);
    }
    let rest = ui.available_rect_before_wrap();
    ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(rest.min + vec2(INDENT, 0.0), rest.max)), add).inner
}

/// The hover light of a Names row (the selected one has the plate); painted before the row's tile.
pub(super) fn row_back(ui: &egui::Ui, row: Rect, morph: f32, selected: bool) {
    if names() && !selected {
        ui.painter().rect_filled(row, NAMES_R, crate::theme::applied_tokens(ui.ctx()).hover.gamma_multiply(morph));
    }
}

/// A Names row's name, 10 px right of its tile: semibold `text` when selected or unread, else medium muted.
pub(super) fn label(ui: &egui::Ui, theme: &Theme, (row, icon): (Rect, Rect), text: &str, strong: bool, mentions: u32) {
    if !names() {
        return;
    }
    let (family, color) = if strong { (crate::theme::semibold_family(), theme.colors.text) } else { (crate::theme::medium_family(), theme.colors.text_muted) };
    let (x, color) = (icon.right() + 10.0, color.to_color32());
    let room = row.right() - 8.0 - x - if mentions > 0 { BADGE_ROOM } else { 0.0 };
    let g = one_line(ui, text, FontId::new(theme.font.size - 1.0, family), color, room);
    ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, color);
}

/// The unread dot, `alpha` 0..1 (the rail pill's tween): 6 px in `color`, centred on the row.
pub(super) fn unread_dot(p: &Painter, row: Rect, alpha: f32, color: Color32) {
    if alpha > 0.0 {
        p.circle_filled(pos2(dot_x(row.left(), names()), row.center().y), 3.0, color.gamma_multiply(alpha));
    }
}

/// The selection light of the rail, in `light`'s slot under the tiles: the lens (Icons) or the plate (Names) glides
/// to the selected row over 220 ms, its inner light a beat later. Same trip rule as the Discord pill: a trip that
/// starts or ends out of view jumps instead.
pub(super) fn lens(ui: &egui::Ui, halo: &Painter, light: egui::layers::ShapeIdx, top: f32, theme: &Theme) {
    use super::super::motion::{forget, value};
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    let sel = ctx.data(|d| d.get_temp::<(f32, u64)>(rail_sel_id())).filter(|(_, p)| *p == pass).map(|(y, _)| y - top);
    let base = egui::Id::unique("rc_rail_lens");
    let (y_id, fan_id, to_id) = (base.with("y"), base.with("fan"), base.with("to"));
    let last = ctx.data(|d| d.get_temp::<f32>(to_id));
    if let (Some(new), Some(old)) = (sel, last)
        && new != old
        && jumps(ui.clip_rect().y_range(), top + value(&ctx, y_id, old, 0.22), top + new)
    {
        forget(&ctx, y_id);
        forget(&ctx, fan_id);
    }
    if let Some(y) = sel {
        ctx.data_mut(|d| d.insert_temp(to_id, y));
    }
    let Some(to) = sel else { return };
    let (y, fan) = (value(&ctx, y_id, to, 0.22), value(&ctx, fan_id, to, 0.26));
    let tk = theme.tokens();
    let shapes = if names() {
        let x = ui.max_rect().x_range().shrink(8.0);
        plate(Rect::from_center_size(pos2(x.center(), top + y), vec2(x.span(), 40.0)), &tk)
    } else {
        let at = |dy: f32| Rect::from_center_size(pos2(ui.max_rect().center().x, top + dy), Vec2::splat(LENS));
        // The light around it only where it fits: the view's rectangle would cut it square over the rounded ends.
        let view = ui.clip_rect().y_range();
        let room = ((at(y).top() - view.min).min(view.max - at(y).bottom()) / 30.0).clamp(0.0, 1.0);
        lens_shapes(&ctx, at(y), at(fan), &tk, room)
    };
    let mut shape = Shape::Vec(shapes);
    if let Some(a) = edges(&ctx).map(|e| fade(top + y, &e)).filter(|a| *a < 1.0) {
        egui::epaint::shape_transform::adjust_colors(&mut shape, move |c| *c = c.gamma_multiply(a));
    }
    halo.set(light, shape);
}

/// Names: the selected row's plate, `selected` fill and the pane's rim at 60 %.
fn plate(row: Rect, tk: &Tokens) -> Vec<Shape> {
    let white = |a| Color32::from_white_alpha(a);
    let rim = [(0.0, white(77)), (0.24, white(19)), (0.52, white(5)), (0.78, white(4)), (1.0, Color32::from_rgba_unmultiplied(70, 224, 206, 25))];
    vec![RectShape::filled(row, NAMES_R, tk.selected).into(), crate::ui::light::rim_diagonal(row, CornerRadius::same(NAMES_R as u8), &rim)]
}

/// The lens: light around it (`glow` 0..1 of it), a slice of the aurora seen 12 % closer under a violet tint, the
/// bloom and the spot inside (at `fan`, which trails the glass), the specular rim. High Contrast: a plain outlined plate.
pub(crate) fn lens_shapes(ctx: &egui::Context, lens: Rect, fan: Rect, tk: &Tokens, glow: f32) -> Vec<Shape> {
    let Some(f) = look::frame(ctx) else { return Vec::new() };
    let cr = CornerRadius::same(LENS_R);
    if f.hc {
        return vec![RectShape::filled(lens, cr, tk.selected).into(), RectShape::stroke(lens, cr, f.border, StrokeKind::Inside).into()];
    }
    let mut out = Vec::new();
    if crate::ui::light::lit(tk) && glow > 0.0 {
        out.push(crate::ui::light::soft_glow(lens, f32::from(LENS_R), Color32::from_rgba_unmultiplied(164, 43, 234, 150).additive().gamma_multiply(glow), 30.0));
    }
    match f.tex.filter(|_| f.glass) {
        Some(tex) => {
            let uv = Rect::from_min_max(((lens.min - f.window.min) / f.window.size()).to_pos2(), ((lens.max - f.window.min) / f.window.size()).to_pos2());
            out.push(RectShape::filled(lens, cr, Color32::WHITE).with_texture(tex, Rect::from_center_size(uv.center(), uv.size() * 0.88)).into());
        }
        None => out.push(RectShape::filled(lens, cr, f.solid[Level::Float as usize]).into()),
    }
    out.push(RectShape::filled(lens, cr, Color32::from_rgba_unmultiplied(44, 24, 70, 158)).into());
    out.push(fan_mesh(fan));
    let white = Color32::from_white_alpha;
    let rim = [(0.0, white(191)), (0.34, white(31)), (0.58, white(10)), (1.0, Color32::from_rgba_unmultiplied(222, 160, 255, 178))];
    out.push(crate::ui::light::rim_diagonal(lens, cr, &rim));
    out
}

/// Colour along `stops` (position, colour) at `t`: premultiplied, like CSS gradients; clear past the last.
fn ramp(t: f32, stops: &[(f32, Color32)]) -> Color32 {
    let next = stops.iter().position(|s| s.0 > t).unwrap_or(stops.len());
    match (next.checked_sub(1).map(|i| stops[i]), stops.get(next)) {
        (Some((a, ca)), Some(&(b, cb))) => ca.lerp_to_gamma(cb, (t - a) / (b - a)),
        (None, Some(&(_, c))) => c,
        _ => Color32::TRANSPARENT,
    }
}

/// The lens's inner light at `p`: the bloom from under it (50 %, 112 %) plus the spot at its top left (28 %, 4 %).
fn light_at(r: Rect, p: Pos2) -> Color32 {
    let rgba = Color32::from_rgba_unmultiplied;
    let t = |(fx, fy): (f32, f32), (rx, ry): (f32, f32)| (((p.x - r.left() - fx * r.width()) / (rx * r.width())).powi(2) + ((p.y - r.top() - fy * r.height()) / (ry * r.height())).powi(2)).sqrt();
    let bloom = ramp(t((0.5, 1.12), (1.10, 0.80)), &[(0.0, rgba(214, 140, 255, 217)), (0.42, rgba(164, 43, 234, 115)), (0.74, rgba(164, 43, 234, 0))]);
    let spot = ramp(t((0.28, 0.04), (0.70, 0.55)), &[(0.0, Color32::from_white_alpha(51)), (0.70, Color32::from_white_alpha(0))]);
    let add = |a: u8, b: u8| a.saturating_add(b);
    Color32::from_rgba_premultiplied(add(bloom.r(), spot.r()), add(bloom.g(), spot.g()), add(bloom.b(), spot.b()), add(bloom.a(), spot.a()))
}

/// The rounded outline of `r` (radius 18) with a point at least every 4 px, clockwise from the top edge.
fn ring(r: Rect) -> Vec<Pos2> {
    let radius = f32::from(LENS_R);
    let steps = |len: f32| (len / 4.0).ceil().max(1.0) as usize;
    let n = steps(radius * FRAC_PI_2);
    let corners = [(r.right_top() + vec2(-radius, radius), -FRAC_PI_2), (r.right_bottom() - Vec2::splat(radius), 0.0), (r.left_bottom() + vec2(radius, -radius), FRAC_PI_2), (r.left_top() + Vec2::splat(radius), PI)];
    let mut pts: Vec<Pos2> = Vec::new();
    for (i, (c, a0)) in corners.into_iter().enumerate() {
        let start = c + radius * Vec2::angled(a0);
        // The straight run from the last corner's end (the first corner: from the top edge's left end).
        let from = pts.last().copied().unwrap_or(pos2(r.left() + radius, r.top()));
        let k = steps((start - from).length());
        pts.extend((usize::from(i > 0)..k).map(|j| from.lerp(start, j as f32 / k as f32)));
        pts.extend((0..=n).map(|j| c + radius * Vec2::angled(a0 + FRAC_PI_2 * j as f32 / n as f32)));
    }
    pts.pop(); // the last arc ends where the first run began
    pts
}

/// The inner light as a mesh: a centre vertex, an inner ring at half size and the outline, each coloured by
/// `light_at` (a single fan would fade the bloom to the clear centre in a wedge).
fn fan_mesh(r: Rect) -> Shape {
    let outer = ring(r);
    let c = r.center();
    let mut mesh = Mesh::default();
    let mut vertex = |pos: Pos2| mesh.vertices.push(Vertex { pos, uv: WHITE_UV, color: light_at(r, pos) });
    vertex(c);
    outer.iter().for_each(|p| vertex(c + (*p - c) * 0.5));
    outer.iter().for_each(|p| vertex(*p));
    let n = outer.len() as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.indices.extend([0, 1 + i, 1 + j, 1 + i, 1 + j, 1 + n + j, 1 + i, 1 + n + j, 1 + n + i]);
    }
    Shape::mesh(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capsule_is_as_tall_as_its_items_and_never_taller_than_the_room() {
        assert_eq!(capsule_h(100.0, 14.0, 500.0), 128.0);
        assert_eq!(capsule_h(600.0, 14.0, 500.0), 500.0);
    }

    #[test]
    fn rows_fade_only_toward_an_end_the_list_runs_past() {
        let e = |past| Edges { view: egui::Rangef::new(0.0, 500.0), past, base: 1.0 };
        assert_eq!(fade(28.0, &e((0.0, 300.0))), 1.0, "at rest at the top the first row is whole");
        assert_eq!(fade(8.0, &e((100.0, 0.0))), 0.0, "scrolled: a row centred 8 px from the top is gone");
        assert_eq!(fade(48.0, &e((100.0, 0.0))), 1.0, "and one 48 px in is whole");
        assert!(fade(480.0, &e((0.0, 300.0))) < 0.5, "the bottom fades while there is more below");
        assert_eq!(fade(480.0, &e((300.0, 0.0))), 1.0, "and not at the end");
    }

    #[test]
    fn the_unread_dot_sits_3_to_9_px_inside_the_pane() {
        assert_eq!(dot_x(10.0, false), 16.0, "the capsule: the row starts at its edge");
        assert_eq!(dot_x(18.0, true), 16.0, "Names: the row is inset 8 px");
    }

    #[test]
    fn the_lens_light_is_strongest_at_the_bottom() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), Vec2::splat(LENS));
        assert!(light_at(r, pos2(26.0, 50.0)).a() > light_at(r, pos2(26.0, 26.0)).a());
        assert!(ring(r).len() >= 40);
    }
}
