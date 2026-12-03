//! Display-name styles (docs/COSMETICS_NOTES.md §7).

use super::{name_fonts, reach};
use crate::model::*;
use crate::ui::rgb;
use egui::epaint::TextShape;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, FontFamily, FontId, Galley, Pos2, Shape, Vec2, vec2};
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

/// `t` (0..=1) along evenly spaced colour stops.
fn sample(colors: &[Color32], t: f32) -> Color32 {
    let n = colors.len();
    if n < 2 {
        return colors.first().copied().unwrap_or(Color32::WHITE);
    }
    let x = t.clamp(0.0, 1.0) * (n - 1) as f32;
    let i = (x.floor() as usize).min(n - 2);
    colors[i].lerp_to_gamma(colors[i + 1], x - i as f32)
}

/// The style's colours, readable on the app background.
fn style_colors(style: Option<&NameStyle>, dark: bool) -> Vec<Color32> {
    style.map(|s| s.colors.iter().take(5).map(|&c| readable(rgb(c), dark)).collect()).unwrap_or_default()
}

/// A display name in its style, truncated at `max_w`: one colour (solid, and the core of neon /
/// toon / pop), a gradient across the letters (gradient, glow, prism), or the colours cycling
/// per letter (gummy). Without a style (or colours) the name is `fallback` (role colour).
pub fn name_galley(ui: &egui::Ui, name: &str, font: FontId, style: Option<&NameStyle>, fallback: Color32, max_w: f32) -> Arc<Galley> {
    let family = name_family(ui.ctx(), style, font.family);
    // Discord's letter spacing belongs to its own faces, not to the stand-ins.
    let spacing = match (&family, style.and_then(|s| s.font_id)) {
        (FontFamily::Name(_), Some(id)) => name_fonts::spacing_em(id) * font.size,
        _ => 0.0,
    };
    let font = FontId::new(font.size, family);
    let fmt = |color| TextFormat { extra_letter_spacing: spacing, ..TextFormat::simple(font.clone(), color) };
    let dark = ui.visuals().dark_mode;
    let colors = style_colors(style, dark);
    let mut job = LayoutJob { wrap: TextWrapping::truncate_at_width(max_w.max(0.0)), break_on_newline: false, ..Default::default() };
    let n = name.chars().count();
    let effect = style.and_then(|s| s.effect_id).unwrap_or(1);
    let per_char = |job: &mut LayoutJob, color: &dyn Fn(usize) -> Color32| {
        for (i, (at, ch)) in name.char_indices().enumerate() {
            crate::theme::append_boxed(job, &name[at..at + ch.len_utf8()], &fmt(color(i)));
        }
    };
    match (effect, colors.len()) {
        (_, 0) => crate::theme::append_boxed(&mut job, name, &fmt(fallback)),
        (2 | 6 | 7, 2..) => per_char(&mut job, &|i| sample(&colors, i as f32 / (n.max(2) - 1) as f32)),
        (8, 2..) => per_char(&mut job, &|i| colors[i % colors.len()]),
        // Neon and pop: a light core over the glow / darker shadow (light themes: neon's core
        // deeper, a light one would vanish on the light background; pop's the colour itself).
        (3 | 5, _) => {
            let core = match (dark, effect) {
                (true, _) => colors[0].lerp_to_gamma(Color32::WHITE, 0.55),
                (false, 3) => colors[0].lerp_to_gamma(Color32::BLACK, 0.35),
                (false, _) => colors[0],
            };
            crate::theme::append_boxed(&mut job, name, &fmt(core));
        }
        _ => crate::theme::append_boxed(&mut job, name, &fmt(colors[0])),
    }
    ui.painter().layout_job(job)
}

/// What neon (soft glow), toon (dark outline) and pop (drop shadow) draw under the name: paint
/// it (or `set` a slot) before the name galley at `pos`; `dark`: the mode of what it sits on.
/// `Noop` for the other styles.
pub fn name_underlay(pos: Pos2, galley: &Arc<Galley>, style: Option<&NameStyle>, dark: bool) -> Shape {
    let Some(&c) = style.and_then(|s| s.colors.first()) else { return Shape::Noop };
    let c = rgb(c);
    let (offsets, color): (Vec<Vec2>, Color32) = match style.and_then(|s| s.effect_id) {
        // Neon: a soft glow, faint copies on two rings (1.5 and 3 px) that fade outwards. Light
        // backgrounds: the inner ring at half strength (Discord's lighter shadow there); the full
        // glow reads as a highlighter box.
        Some(3) => {
            let ring = |n: usize, r: f32| (0..n).map(move |i| Vec2::angled(i as f32 * std::f32::consts::TAU / n as f32) * r);
            if dark { (ring(8, 1.5).chain(ring(12, 3.0)).collect(), c.gamma_multiply(0.08)) } else { (ring(8, 1.5).collect(), c.gamma_multiply(0.04)) }
        }
        // Toon: a dark outline; light backgrounds: a light one (a dark one muddies the name).
        Some(4) => {
            let outline = if dark { Color32::from_black_alpha(200) } else { Color32::from_white_alpha(170) };
            ([(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)].map(Vec2::from).to_vec(), outline)
        }
        // Pop: one crisp shadow, the colour 40 % darker; light backgrounds: the colour at 30 %.
        Some(5) => (vec![vec2(1.5, 1.5)], if dark { c.lerp_to_gamma(Color32::BLACK, 0.4) } else { c.gamma_multiply(0.3) }),
        _ => return Shape::Noop,
    };
    let copy = |&d: &Vec2| Shape::Text(TextShape::new(pos + d, galley.clone(), color).with_override_text_color(color));
    Shape::Vec(offsets.iter().map(copy).collect())
}

/// `name_galley` + `name_underlay` painted at `pos` (layouts that paint the name themselves).
pub fn paint_name(painter: &egui::Painter, pos: Pos2, galley: Arc<Galley>, style: Option<&NameStyle>, fallback: Color32, dark: bool) {
    painter.add(name_underlay(pos, &galley, style, dark));
    painter.galley(pos, galley, fallback);
}

#[cfg(test)]
mod tests {
    use super::super::contrast;
    use super::*;

    #[test]
    fn name_colours_read_and_blend() {
        let dark_bg = rgb(0x121214);
        let c = readable(rgb(0x101010), true);
        assert!(contrast(c, dark_bg) >= 3.0, "{c:?}");
        assert_eq!(readable(rgb(0xFFC490), true), rgb(0xFFC490), "already readable");
        let stops = [Color32::BLACK, Color32::WHITE];
        assert_eq!((sample(&stops, 0.0), sample(&stops, 1.0)), (Color32::BLACK, Color32::WHITE));
        assert_eq!(sample(&[Color32::RED], 0.5), Color32::RED);
        // Without the downloaded face the pixel font stands in as monospace, the others as the UI font.
        let ctx = egui::Context::default();
        let family = |id| name_family(&ctx, Some(&NameStyle { font_id: Some(id), ..Default::default() }), FontFamily::Proportional);
        assert_eq!(family(17), FontFamily::Proportional, "no face: the caller's family");
        assert_eq!((family(8), family(14), family(3), family(11), family(999)), (FontFamily::Monospace, FontFamily::Monospace, FontFamily::Proportional, FontFamily::Proportional, FontFamily::Proportional));
    }
}
