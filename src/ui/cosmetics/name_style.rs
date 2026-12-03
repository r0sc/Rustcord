//! Display-name styles (docs/COSMETICS_NOTES.md §7).

use super::{name_fonts, reach};
use crate::model::*;
use crate::ui::rgb;
use crate::plugins::people::hsl;
use egui::epaint::{Mesh, Vertex};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, FontFamily, FontId, Galley, Pos2, Rect, Vec2, vec2};
use std::sync::Arc;

/// The family a name draws in: the font's own face once it is ready (`name_fonts`, fetched from
/// discord.com and cached), else the stand-in (`font_face`), else the given family.
fn name_family(ctx: &egui::Context, style: Option<&NameStyle>, default: FontFamily) -> FontFamily {
    match style.and_then(|s| s.font_id) {
        Some(id) => font_face(ctx, id).unwrap_or(default),
        None => default,
    }
}

/// The family a display-name font draws in (the picker's labels and names): its own face once
/// downloaded, until then the pixel / futuristic ones (8Bit, Mainframe) in the monospace face and
/// the rest None, which draws in the UI font.
pub fn font_face(ctx: &egui::Context, font_id: u32) -> Option<FontFamily> {
    match font_id {
        11 => Some(FontFamily::Proportional),
        id => name_fonts::family(ctx, id).or(match id {
            8 | 14 => Some(FontFamily::Monospace),
            _ => None,
        }),
    }
}

/// A style colour lightened (dark mode) / darkened until it reads on the background (≥ 3:1).
fn readable(c: Color32, dark: bool) -> Color32 {
    let (bg, to) = if dark { (rgb(0x121214), Color32::WHITE) } else { (rgb(0xFBFBFB), Color32::BLACK) };
    reach(c, &[bg], to, 3.0)
}

/// How a name shows its style in a place (Discord's effectDisplayType + loop): `Plain` = the
/// font only, `Still` = the effect drawn at rest, `Once` / `Loop` = it moves once / for as long
/// as it is drawn (`Still` under reduced motion).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameFx {
    Plain,
    Still,
    Once,
    Loop,
}

/// A display name laid out in its font, truncated at `max_w`, in one colour (`fallback`, the
/// role colour): its style's effect is added by `styled` / `paint_name`.
pub fn name_galley(ui: &egui::Ui, name: &str, font: FontId, style: Option<&NameStyle>, fallback: Color32, max_w: f32) -> Arc<Galley> {
    let family = name_family(ui.ctx(), style, font.family);
    // Discord's letter spacing belongs to its own faces, not to the stand-ins.
    let spacing = match (&family, style.and_then(|s| s.font_id)) {
        (FontFamily::Name(n), Some(id)) if n.starts_with("dn") => name_fonts::spacing_em(id) * font.size,
        _ => 0.0,
    };
    let mut job = LayoutJob { wrap: TextWrapping::truncate_at_width(max_w.max(0.0)), break_on_newline: false, ..Default::default() };
    let format = TextFormat { extra_letter_spacing: spacing, ..TextFormat::simple(FontId::new(font.size, family), fallback) };
    crate::theme::append_boxed(&mut job, name, &format);
    ui.painter().layout_job(job)
}

/// `styled` painted at `pos`.
pub fn paint_name(ui: &egui::Ui, pos: Pos2, galley: Arc<Galley>, style: Option<&NameStyle>, fx: NameFx) {
    ui.painter().galley(pos, styled(ui, galley, style, fx), Color32::WHITE);
}

// ---- Colours (Discord's `$0` helper, js 501803) ----------------------------------------------

/// `c` as (hue in degrees, saturation, lightness), HSL like chroma.js (grey: hue 0).
fn to_hsl(c: Color32) -> (f32, f32, f32) {
    let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h * 60.0, s, l)
}

/// The colours Discord derives from a main colour.
#[derive(Debug)]
struct Shades {
    main: Color32,
    light1: Color32,
    light2: Color32,
    dark2: Color32,
    toon_stroke: Color32,
    neon_stroke: Color32,
}

fn shades(main: Color32) -> Shades {
    let (h, s, l) = to_hsl(main);
    let with_l = |k: f32| hsl(h, s, (l * k).min(1.0));
    Shades {
        main,
        light1: with_l(1.2),
        light2: with_l(1.6),
        dark2: with_l(0.2),
        toon_stroke: hsl(h, s, (0.4 * l).max(0.12)),
        neon_stroke: hsl(h, (1.2 * s).min(1.0), (l + 0.1).min(0.6)),
    }
}

/// The style's colours (at most 5) as drawn: Discord's defaults without any, each made readable
/// (toon: against Discord's #333 in both modes). `(colours, count)`; none for a plain solid name.
fn palette(effect: u32, colors: &[u32], dark: bool) -> ([Color32; 5], usize) {
    const GRADIENT: [u32; 2] = [0x2AAEA6, 0xFFC490];
    const GUMMY: [u32; 4] = [0xE9A9D5, 0xA9DDF0, 0xB9A7EE, 0xB9EACB];
    const PRISM: [u32; 5] = [0xFE9242, 0x35ED7E, 0xFFE047, 0xFF4CD2, 0x5865F2];
    let default: &[u32] = match effect {
        2 | 6 => &GRADIENT,
        8 => &GUMMY,
        7 => &PRISM,
        4 => &[0xF42098],
        3 => &[0x691CED],
        5 => &[0x0FCF86],
        _ => &[],
    };
    let mut out = [Color32::WHITE; 5];
    let src = if colors.is_empty() { default } else { colors };
    let n = src.len().min(5);
    for (o, &c) in out.iter_mut().zip(src) {
        *o = if dark && matches!(effect, 3 | 5) { rgb(c) } else if effect == 4 { reach(rgb(c), &[rgb(0x333333)], Color32::WHITE, 3.0) } else { readable(rgb(c), dark) };
    }
    (out, n)
}

/// `t` along colour stops (positions ascending), clamped at both ends.
fn ramp(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let (first, last) = (stops[0], stops[stops.len() - 1]);
    if t <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return w[0].1.lerp_to_gamma(w[1].1, (t - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    last.1
}

/// CSS stops of a gradient / glow: one colour fills; else evenly from 10 % to 90 %.
fn spread(cols: &[Color32]) -> ([(f32, Color32); 5], usize) {
    let mut out = [(0.0, Color32::WHITE); 5];
    if let [c] = cols {
        out[0] = (0.0, *c);
        out[1] = (1.0, *c);
        return (out, 2);
    }
    for (k, (o, c)) in out.iter_mut().zip(cols).enumerate() {
        *o = (0.1 + 0.8 * k as f32 / (cols.len() - 1) as f32, *c);
    }
    (out, cols.len())
}

// ---- Motion (css72.css, keyframes.txt) ---------------------------------------------------------

/// The moving parts of an effect (the resting values when it stands still).
#[derive(Clone, Copy)]
struct Phase {
    toon: f32,
    main_dy: f32,
    shadow_dy: f32,
    pop_bg: f32,
    neon_mix: f32,
    scroll: f32,
}

/// `(seconds since it started moving, looped)` of a name that moves; None: it stands still.
type Clock = Option<(f32, bool)>;

const EASE: [f32; 4] = [0.44, 0.29, 0.48, 1.0];
const NEON_EASE: [f32; 4] = [0.24, 0.31, 0.36, 0.93];
const PERIOD: f32 = 4.0;

/// Where in a run (0..=1) a name is `delay` s after the start: looped it wraps, else it ends at 1.
fn progress(clock: Clock, period: f32, delay: f32) -> f32 {
    let Some((t, looped)) = clock else { return 0.0 };
    let x = ((t - delay) / period).max(0.0);
    if looped { x.fract() } else { x.min(1.0) }
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at time fraction `x`.
fn bezier([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    let at = |t: f32, a: f32, b: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(mid, x1, x2) < x { lo = mid } else { hi = mid }
    }
    at((lo + hi) / 2.0, y1, y2)
}

/// CSS keyframes at `u`: the timing function eases each segment.
fn keys(u: f32, frames: &[(f32, f32)], ease: [f32; 4]) -> f32 {
    for w in frames.windows(2) {
        if u <= w[1].0 {
            let local = if w[1].0 > w[0].0 { ((u - w[0].0) / (w[1].0 - w[0].0)).clamp(0.0, 1.0) } else { 1.0 };
            return w[0].1 + (w[1].1 - w[0].1) * bezier(ease, local);
        }
    }
    frames.last().map_or(0.0, |f| f.1)
}

fn phase(clock: Clock) -> Phase {
    let u = progress(clock, PERIOD, 0.0);
    Phase {
        toon: keys(u, &[(0.0, 0.0), (0.05, 0.0), (0.55, 1.0), (1.0, 1.0)], EASE),
        main_dy: keys(u, &[(0.0, 0.0), (0.18, -0.05), (0.35, 0.08), (0.5, 0.0), (1.0, 0.0)], EASE),
        shadow_dy: keys(u, &[(0.0, 0.08), (0.18, 0.13), (0.35, 0.0), (0.5, 0.08), (1.0, 0.08)], EASE),
        pop_bg: keys(u, &[(0.0, 0.0), (0.5, 1.0), (1.0, 1.0)], EASE),
        neon_mix: keys(u, &[(0.0, 0.0), (0.15, 0.0), (0.16, 1.0), (0.18, 0.0), (0.20, 0.0), (0.22, 1.0), (0.23, 0.0), (0.25, 0.0), (0.28, 1.0), (0.5, 0.0), (1.0, 0.0)], NEON_EASE),
        scroll: progress(clock, 2.0, 0.0),
    }
}

/// Gummy letter `i`'s squash and stretch (each letter 50 ms after the one before).
fn squish(clock: Clock, i: usize) -> Vec2 {
    let u = progress(clock, PERIOD, 0.05 * i as f32);
    let x = [(0.0, 1.0), (0.07, 1.28), (0.14, 0.82), (0.21, 1.1), (0.28, 0.96), (0.35, 1.0), (1.0, 1.0)];
    let y = [(0.0, 1.0), (0.07, 0.72), (0.14, 1.18), (0.21, 0.9), (0.28, 1.04), (0.35, 1.0), (1.0, 1.0)];
    vec2(keys(u, &x, EASE), keys(u, &y, EASE))
}

/// Once / Loop only move when motion is allowed (not reduced, animations not Never).
fn shown(fx: NameFx, moves: bool) -> NameFx {
    if moves || matches!(fx, NameFx::Plain | NameFx::Still) { fx } else { NameFx::Still }
}

/// Seconds until the effect's look changes again: 0 while it moves, None when it never will.
/// The effects move in a window of each run and hold the rest of it.
fn wake(effect: u32, (t, looped): (f32, bool), letters: usize) -> Option<f32> {
    let (period, from, to) = match effect {
        4 => (PERIOD, 0.2, 2.2),
        5 => (PERIOD, 0.0, 2.0),
        3 => (PERIOD, 0.6, 2.0),
        7 => (2.0, 0.0, 2.0),
        8 => (PERIOD, 0.0, 1.4 + 0.05 * letters.saturating_sub(1) as f32),
        _ => return None,
    };
    let c = if looped { t % period } else { t };
    if c < from {
        Some(from - c)
    } else if c < to {
        Some(0.0)
    } else if looped {
        Some(period - c + from)
    } else {
        None
    }
}
// ---- Drawing -----------------------------------------------------------------------------------

/// What a layer's glyph copies are filled with: one colour, or a function of the letter's
/// index and the point in the galley.
#[derive(Clone, Copy)]
enum Paint<'a> {
    Flat(Color32),
    At(&'a dyn Fn(usize, Pos2) -> Color32),
}

/// Copies of the glyphs at `offsets` (one colour rule, one grid), painted in order.
struct Layer<'a> {
    offsets: &'a [Vec2],
    /// Cells across and down each glyph quad: a colour changes smoothly over them.
    grid: (usize, usize),
    paint: Paint<'a>,
    scale: Option<&'a dyn Fn(usize) -> Vec2>,
}

fn layer<'a>(offsets: &'a [Vec2], paint: Paint<'a>) -> Layer<'a> {
    Layer { offsets, grid: (1, 1), paint, scale: None }
}

/// `n` offsets on a ring of radius `r`, moved by `shift` (the rest unused).
fn ring(n: usize, r: f32, shift: Vec2) -> [Vec2; 16] {
    let mut out = [Vec2::ZERO; 16];
    for (k, o) in out.iter_mut().enumerate().take(n) {
        *o = Vec2::angled(k as f32 * std::f32::consts::TAU / n as f32) * r + shift;
    }
    out
}

/// Outline copies: 8 are enough up to 1.5 px.
fn outline(r: f32, shift: Vec2) -> ([Vec2; 16], usize) {
    let n = if r <= 1.5 { 8 } else { 16 };
    (ring(n, r, shift), n)
}

/// The galley with every layer's glyph copies in its mesh (the last layer is the text itself,
/// one offset). Layout, rect and glyph positions stay: hover and Labels see the same name.
fn restyle(galley: &Galley, layers: &[Layer<'_>]) -> Arc<Galley> {
    let mut g = galley.clone();
    let (mut bounds, mut vertices, mut indices, mut letters) = (Rect::NOTHING, 0, 0, 0);
    for placed in &mut g.rows {
        let origin = placed.pos.to_vec2();
        let row = Arc::make_mut(&mut placed.row);
        if row.visuals.mesh.is_empty() {
            continue;
        }
        let old = std::mem::take(&mut row.visuals.mesh);
        debug_assert_eq!(row.visuals.glyph_vertex_range, 0..old.vertices.len(), "a name has no backgrounds or underlines");
        let mut mesh = Mesh::with_texture(old.texture_id);
        let mut text = (0, 0);
        for (li, layer) in layers.iter().enumerate() {
            let last = li + 1 == layers.len();
            debug_assert!(!last || layer.offsets.len() == 1);
            if last {
                text = (mesh.vertices.len(), mesh.indices.len());
            }
            for &offset in layer.offsets {
                let mut letter = letters;
                for glyph in &mut row.glyphs {
                    let old_first = glyph.first_vertex as usize;
                    if last {
                        glyph.first_vertex = mesh.vertices.len() as u32;
                    }
                    let this = letter;
                    if !glyph.chr.is_whitespace() && !glyph.is_color {
                        letter += 1;
                    }
                    if glyph.uv_rect.is_nothing() {
                        continue;
                    }
                    let quad = &old.vertices[old_first..old_first + 4];
                    let base = mesh.vertices.len() as u32;
                    if glyph.is_color {
                        // Emoji keep their own colours, once.
                        if last {
                            mesh.vertices.extend_from_slice(quad);
                            mesh.indices.extend([0, 1, 2, 2, 1, 3].map(|i| base + i));
                        }
                        continue;
                    }
                    let (cols, rows) = layer.grid;
                    let centre = glyph.logical_rect().center();
                    let scale = layer.scale.map_or(Vec2::splat(1.0), |f| f(this));
                    let at = |a: usize, b: usize, c: usize, d: usize, u: f32, v: f32| {
                        let top = quad[a].pos.lerp(quad[b].pos, u);
                        let bottom = quad[c].pos.lerp(quad[d].pos, u);
                        let uv = quad[a].uv.lerp(quad[b].uv, u).lerp(quad[c].uv.lerp(quad[d].uv, u), v);
                        (top.lerp(bottom, v), uv)
                    };
                    for j in 0..=rows {
                        for i in 0..=cols {
                            let (u, v) = (i as f32 / cols as f32, j as f32 / rows as f32);
                            let (pos, uv) = at(0, 1, 2, 3, u, v);
                            let color = match layer.paint {
                                Paint::Flat(c) => c,
                                Paint::At(f) => f(this, pos + origin),
                            };
                            mesh.vertices.push(Vertex { pos: centre + (pos - centre) * scale + offset, uv, color });
                        }
                    }
                    for j in 0..rows {
                        for i in 0..cols {
                            let a = base + (j * (cols + 1) + i) as u32;
                            let c = a + cols as u32 + 1;
                            mesh.indices.extend([a, a + 1, c, c, a + 1, c + 1]);
                        }
                    }
                }
            }
        }
        letters += row.glyphs.iter().filter(|g| !g.chr.is_whitespace() && !g.is_color).count();
        row.visuals.glyph_index_start = text.1;
        row.visuals.glyph_vertex_range = text.0..mesh.vertices.len();
        row.visuals.mesh_bounds = mesh.calc_bounds();
        bounds |= row.visuals.mesh_bounds.translate(origin);
        vertices += mesh.vertices.len();
        indices += mesh.indices.len();
        row.visuals.mesh = mesh;
    }
    g.mesh_bounds = bounds;
    g.num_vertices = vertices;
    g.num_indices = indices;
    Arc::new(g)
}

/// The name in its style's effect, drawn like Discord's (outline, gradient fill, shadow, glow
/// copies in the text mesh itself). The same galley for no style, `Plain`, and a solid name
/// without colours.
pub fn styled(ui: &egui::Ui, galley: Arc<Galley>, style: Option<&NameStyle>, fx: NameFx) -> Arc<Galley> {
    let Some(style) = style.filter(|_| fx != NameFx::Plain) else { return galley };
    let effect = style.effect_id.unwrap_or(1);
    let (cols, n) = palette(effect, &style.colors, ui.visuals().dark_mode);
    if n == 0 {
        return galley;
    }
    let (cols, dark) = (&cols[..n], ui.visuals().dark_mode);
    let moves = crate::ui::motion::secs(ui.ctx(), 1.0) > 0.0 && !crate::config::animations_never();
    let fx = shown(fx, moves);
    let letters = galley.job.text.chars().filter(|c| !c.is_whitespace()).count();
    let clock: Clock = match fx {
        NameFx::Once | NameFx::Loop if matches!(effect, 3 | 4 | 5 | 7 | 8) => {
            // The run restarts whenever a pass did not draw the name moving: hover start, appearing, selecting.
            // shortcut: two moving names with the same text and effect in one ui share one clock.
            let t = super::shown_for(ui.ctx(), ("rc_name_fx", ui.scope_id(), galley.job.text.as_str(), effect)) as f32;
            let clock = (t, fx == NameFx::Loop);
            match wake(effect, clock, letters) {
                Some(0.0) => ui.ctx().request_repaint(),
                Some(secs) => ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(secs)),
                None => {}
            }
            Some(clock)
        }
        _ => None,
    };
    let ph = phase(clock);
    let Shades { main, light1, light2, dark2, toon_stroke, neon_stroke } = shades(cols[0]);
    let s = galley.job.sections.first().map_or(14.0, |x| x.format.font_id.size);
    let (w, h) = (galley.rect.width().max(1.0), galley.rect.height().max(1.0));
    let (u, v) = (move |p: Pos2| p.x / w, move |p: Pos2| p.y / h);
    let own = [Vec2::ZERO];
    match effect {
        2 | 6 => {
            let (stops, k) = spread(cols);
            let fill = |_: usize, p: Pos2| ramp(&stops[..k], (u(p) + v(p)) / 2.0);
            restyle(&galley, &[layer(&own, Paint::At(&fill))])
        }
        7 => {
            let Some(sec) = galley.job.sections.first() else { return galley };
            let chars = galley.job.text.chars().count() as f32;
            let zero = ui.fonts_mut(|f| f.glyph_width(&sec.format.font_id, '0'));
            let cycle = (chars * zero).max(38.0);
            let fill = |_: usize, p: Pos2| {
                let t = ((p.x + ph.scroll * cycle) / cycle).rem_euclid(1.0) * n as f32;
                let k = (t as usize).min(n - 1);
                cols[k].lerp_to_gamma(cols[(k + 1) % n], t - k as f32)
            };
            restyle(&galley, &[Layer { grid: (3, 1), ..layer(&own, Paint::At(&fill)) }])
        }
        8 => {
            let fill = |i: usize, _: Pos2| cols[i % n];
            let squash = |i: usize| squish(clock, i);
            restyle(&galley, &[Layer { scale: clock.map(|_| &squash as &dyn Fn(usize) -> Vec2), ..layer(&own, Paint::At(&fill)) }])
        }
        4 => {
            let (o, k) = outline((1.6 + 0.04 * s) / 2.0, Vec2::ZERO);
            let stops = [(0.0, Color32::WHITE), (0.08, light2), (0.15, light1), (0.25, main), (0.45, light2), (0.55, main), (0.75, Color32::WHITE), (0.83, light2), (0.90, light1), (1.0, main)];
            let fill = |_: usize, p: Pos2| ramp(&stops, 0.75 * ph.toon + 0.25 * v(p));
            restyle(&galley, &[layer(&o[..k], Paint::Flat(toon_stroke)), Layer { grid: (1, 6), ..layer(&own, Paint::At(&fill)) }])
        }
        5 => {
            let stops = [(0.0, light1), (0.06, light1), (0.2, main), (0.5, main), (0.56, light1), (0.7, main), (1.0, main)];
            let shadow = |_: usize, p: Pos2| ramp(&stops, (1.0 - u(p) + v(p) + 2.0 * ph.pop_bg) / 4.0);
            let r = (1.2 + 0.04 * s) / 2.0;
            // Discord's shadow keeps the stroke width in its text clip: as fat as the outlined text.
            let (sh, ks) = outline(r, vec2(0.0, ph.shadow_dy * s));
            let centre = [vec2(0.0, ph.shadow_dy * s)];
            let (o, k) = outline(r, vec2(0.0, ph.main_dy * s));
            let text = [vec2(0.0, ph.main_dy * s)];
            restyle(&galley, &[Layer { grid: (2, 4), ..layer(&centre, Paint::At(&shadow)) }, Layer { grid: (2, 4), ..layer(&sh[..ks], Paint::At(&shadow)) }, layer(&o[..k], Paint::Flat(dark2)), layer(&text, Paint::Flat(Color32::WHITE))])
        }
        3 => {
            let r = 4.0 + 0.12 * s;
            let (inner, outer) = (ring(8, 0.25 * r, Vec2::ZERO), ring(12, 0.5 * r, Vec2::ZERO));
            let glow = |strength: f32| main.gamma_multiply(strength);
            let (o, k) = outline((1.0 + 0.04 * s) / 2.0, Vec2::ZERO);
            let (hh, ss, _) = to_hsl(main);
            let fill = if dark { Color32::WHITE.lerp_to_gamma(hsl(hh, if ss > 0.0 { (1.1 * ss + 0.1).min(1.0) } else { 0.0 }, 0.85), ph.neon_mix) } else { main.lerp_to_gamma(Color32::BLACK, 0.35) };
            let (stroke, text) = (layer(&o[..k], Paint::Flat(neon_stroke)), layer(&own, Paint::Flat(fill)));
            if dark {
                restyle(&galley, &[layer(&inner[..8], Paint::Flat(glow(0.08))), layer(&outer[..12], Paint::Flat(glow(0.08))), stroke, text])
            } else {
                restyle(&galley, &[layer(&inner[..8], Paint::Flat(glow(0.04))), stroke, text])
            }
        }
        _ => restyle(&galley, &[layer(&own, Paint::Flat(main))]),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{contrast, luminance};

    #[test]
    fn easing_and_keyframes() {
        assert!((bezier(EASE, 0.5) - 0.657).abs() < 0.01 && (bezier(NEON_EASE, 0.5) - 0.769).abs() < 0.01);
        assert!(bezier(EASE, 0.0).abs() < 1e-3 && (bezier(EASE, 1.0) - 1.0).abs() < 1e-3);
        let toon = |t: f32, looped| phase(Some((t, looped))).toon;
        assert_eq!((toon(0.1, false), toon(0.2, false), toon(2.2, false), toon(4.1, true), toon(9.0, false)), (0.0, 0.0, 1.0, 0.0, 1.0));
        assert!((toon(1.2, false) - 0.657).abs() < 0.01);
        assert_eq!(phase(Some((0.64, false))).neon_mix, 1.0);
        assert_eq!(phase(Some((2.0, false))).neon_mix, 0.0);
        assert!((phase(Some((1.0, true))).scroll - 0.5).abs() < 1e-6);
        let g = |t: f32| squish(Some((t, false)), 2);
        assert!((g(0.38) - vec2(1.28, 0.72)).length() < 1e-3 && g(0.1) == vec2(1.0, 1.0));
        let still = phase(None);
        assert!([still.toon, still.main_dy, still.pop_bg, still.neon_mix, still.scroll].iter().all(|v| v.abs() < 1e-6) && (still.shadow_dy - 0.08).abs() < 1e-6);
    }

    #[test]
    fn names_ask_for_frames_only_while_they_move() {
        assert_eq!(wake(4, (1.0, true), 5), Some(0.0));
        assert!((wake(4, (3.0, true), 5).unwrap() - 1.2).abs() < 1e-5);
        assert_eq!(wake(4, (4.5, false), 5), None);
        assert_eq!(wake(7, (13.7, true), 5), Some(0.0));
        assert_eq!(wake(2, (1.0, true), 5), None);
        assert!((wake(4, (0.1, false), 5).unwrap() - 0.1).abs() < 1e-5);
    }

    #[test]
    fn reduced_motion_keeps_names_still() {
        assert_eq!((shown(NameFx::Loop, false), shown(NameFx::Once, false), shown(NameFx::Plain, false), shown(NameFx::Loop, true)), (NameFx::Still, NameFx::Still, NameFx::Plain, NameFx::Loop));
    }

    use super::*;

    /// Within one channel step: chroma.js rounds a little differently.
    fn near(a: Color32, b: u32) -> bool {
        let b = rgb(b);
        a.r().abs_diff(b.r()) <= 1 && a.g().abs_diff(b.g()) <= 1 && a.b().abs_diff(b.b()) <= 1
    }

    #[test]
    fn shades_of_c32aff() {
        let s = shades(rgb(0xC32AFF));
        assert!(near(s.light1, 0xD465FF) && near(s.light2, 0xF5DCFF) && near(s.dark2, 0x2B003B), "{s:?}");
        assert!(near(s.toon_stroke, 0x550077) && near(s.neon_stroke, 0xC633FF), "{s:?}");
        assert!(near(shades(rgb(0xF42098)).toon_stroke, 0x69053E));
        let (h, sat, l) = to_hsl(rgb(0xC32AFF));
        assert!((h - 283.1).abs() < 0.3 && (sat - 1.0).abs() < 1e-3 && (l - 0.582).abs() < 1e-3, "{h} {sat} {l}");
        assert_eq!(to_hsl(rgb(0x808080)).0, 0.0);
        assert!(near(hsl(h, 1.0, 0.85), 0xE9B3FF), "neon flicker");
    }

    #[test]
    fn stops_follow_discords_css() {
        let (st, n) = spread(&[Color32::RED, Color32::GREEN]);
        assert!(n == 2 && st[0].0 == 0.1 && (st[1].0 - 0.9).abs() < 1e-6);
        let five = [Color32::RED; 5];
        let (st, n) = spread(&five);
        let at: Vec<f32> = st[..n].iter().map(|s| s.0).collect();
        assert!(at.iter().zip([0.1, 0.3, 0.5, 0.7, 0.9]).all(|(a, b)| (a - b).abs() < 1e-6), "{at:?}");
        let s = shades(rgb(0xC32AFF));
        let toon = [(0.0, Color32::WHITE), (0.08, s.light2), (0.15, s.light1), (0.25, s.main)];
        assert_eq!((ramp(&toon, 0.0), ramp(&toon, 0.08), ramp(&toon, 0.25), ramp(&toon, 2.0)), (Color32::WHITE, s.light2, s.main, s.main));
        assert_eq!(ramp(&[(0.0, Color32::RED), (1.0, Color32::RED)], 0.5), Color32::RED);
        let ring = ring(8, 2.0, vec2(0.0, 1.0));
        assert!((ring[0] - vec2(2.0, 1.0)).length() < 1e-5 && (ring[2] - vec2(0.0, 3.0)).length() < 1e-5 && ring[8] == Vec2::ZERO);
    }

    #[test]
    fn toon_galley() {
        let ctx = egui::Context::default();
        let style = NameStyle { effect_id: Some(4), colors: vec![0xC32AFF], ..Default::default() };
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let plain = name_galley(ui, "Ab", FontId::proportional(16.0), Some(&style), Color32::WHITE, f32::INFINITY);
            let g = styled(ui, plain.clone(), Some(&style), NameFx::Still);
            assert_eq!(g.rect, plain.rect, "layout is untouched");
            assert!(Arc::ptr_eq(&plain, &styled(ui, plain.clone(), Some(&style), NameFx::Plain)));
            assert!(Arc::ptr_eq(&plain, &styled(ui, plain.clone(), None, NameFx::Loop)));
            let row = &g.rows[0].row;
            assert_eq!(row.visuals.mesh.vertices.len(), 2 * (8 * 4 + 14));
            assert!(row.visuals.mesh.vertices[..64].iter().all(|v| near(v.color, 0x550077)));
            assert_eq!(row.visuals.glyph_vertex_range, 64..92);
            assert_eq!(row.glyphs[0].first_vertex, 64);
            let fill = &row.visuals.mesh.vertices[64..78];
            let (top, bottom) = (fill.iter().min_by(|a, b| a.pos.y.total_cmp(&b.pos.y)).unwrap(), fill.iter().max_by(|a, b| a.pos.y.total_cmp(&b.pos.y)).unwrap());
            assert!(luminance(top.color) > luminance(bottom.color), "light at the top");
            assert!(g.mesh_bounds.contains_rect(plain.mesh_bounds.expand(1.0)), "{:?} vs {:?}", g.mesh_bounds, plain.mesh_bounds);
            assert_eq!(g.num_vertices, row.visuals.mesh.vertices.len());
        });
        out.textures_delta.clear();
    }

    #[test]
    fn pop_galley() {
        let ctx = egui::Context::default();
        let style = NameStyle { effect_id: Some(5), colors: vec![0x0FCF86], ..Default::default() };
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let plain = name_galley(ui, "Ab", FontId::proportional(16.0), Some(&style), Color32::WHITE, f32::INFINITY);
            let g = styled(ui, plain.clone(), Some(&style), NameFx::Still);
            assert_eq!(g.rect, plain.rect);
            let low = |r: std::ops::Range<usize>| g.rows[0].row.visuals.mesh.vertices[r].iter().map(|v| v.pos.y).fold(f32::MIN, f32::max);
            // layers: 9 shadow copies (2 glyphs x 15 vertices each), 8 outline copies (2 x 4), text.
            let (shadow, outline) = (low(0..270), low(270..334));
            assert!(shadow > outline + 1.0, "{shadow} vs {outline}");
        });
        out.textures_delta.clear();
    }

    #[test]
    fn stand_ins_have_no_letter_spacing() {
        let ctx = egui::Context::default();
        let style = NameStyle { font_id: Some(12), ..Default::default() };
        let mut fonts = egui::FontDefinitions::default();
        let base = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name("rc-test".into()), base);
        ctx.set_fonts(fonts);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let family = FontFamily::Name("rc-test".into());
            let font = FontId::new(16.0, family);
            let a = name_galley(ui, "Ab", font.clone(), Some(&style), Color32::WHITE, f32::INFINITY);
            let b = name_galley(ui, "Ab", font, None, Color32::WHITE, f32::INFINITY);
            assert_eq!(a.rect.width(), b.rect.width());
        });
        out.textures_delta.clear();
    }

    #[test]
    fn name_colours_read_and_blend() {
        let dark_bg = rgb(0x121214);
        let c = readable(rgb(0x101010), true);
        assert!(contrast(c, dark_bg) >= 3.0, "{c:?}");
        assert_eq!(readable(rgb(0xFFC490), true), rgb(0xFFC490), "already readable");
        // Without the downloaded face the pixel font stands in as monospace, the others as the UI font.
        let ctx = egui::Context::default();
        let family = |id| name_family(&ctx, Some(&NameStyle { font_id: Some(id), ..Default::default() }), FontFamily::Proportional);
        assert_eq!(family(17), FontFamily::Proportional, "no face: the caller's family");
        assert_eq!((family(8), family(14), family(3), family(11), family(999)), (FontFamily::Monospace, FontFamily::Monospace, FontFamily::Proportional, FontFamily::Proportional, FontFamily::Proportional));
    }
}
