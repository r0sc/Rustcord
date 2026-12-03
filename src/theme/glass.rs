//! The Rustcord design's look: the still aurora behind the panes (computed once per size on the CPU, at 1/8 of
//! the window and blurred), the grain tile, the contrast floor of the glass and the Rustcord theme. `ui::glass`
//! paints the panes from the `GlassFrame` published here.

use super::apply::{contrast_ratio, is_high_contrast, luminance};
use super::{Rgba, Theme, ThemeColors, ThemeFont, ThemeLayout, desaturate_by};
use crate::config::Backdrop;
use egui::{Color32, ColorImage, Context, LayerId, Pos2, Rect, TextureHandle, TextureId, TextureOptions, TextureWrapMode, epaint::RectShape, pos2};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Chat,
    Side,
    Float,
}

/// The aurora's ground, and the pane tint's colour.
pub const INK: [u8; 3] = [0x07, 0x06, 0x0d];
pub const TINT: [u8; 3] = [12, 10, 20];
pub const TEXT: Rgba = Rgba::rgb(0xf3, 0xf0, 0xf8);
pub const MUTED: Rgba = Rgba::rgb(0xa3, 0x9c, 0xb6);

/// The reference window every glow is placed in.
const REF: [f32; 2] = [1440.0, 900.0];
const GRAIN: usize = 160;
/// How long a new window size must hold before the aurora is rebuilt for it.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// One preset: colours (rgb, alpha) of the glows A (4 stops), B, C (3 stops), D, and the rays.
struct Look {
    a: [(u32, f32); 4],
    b: (u32, f32),
    c: [(u32, f32); 3],
    d: (u32, f32),
    rays: (u32, f32),
}

const LOOKS: [Look; 4] = [
    Look {
        a: [(0xA42BEA, 0.68), (0x8E24D0, 0.36), (0x561592, 0.12), (0x300B55, 0.0)],
        b: (0xC46BFF, 0.28),
        c: [(0x24C7B2, 0.58), (0x159A8E, 0.24), (0x0C5D5C, 0.0)],
        d: (0x4FE3D2, 0.20),
        rays: (0xC780FF, 0.45),
    },
    Look {
        a: [(0xA42BEA, 0.55), (0x7A1FB8, 0.30), (0x3F0F6E, 0.10), (0x24083F, 0.0)],
        b: (0xC46BFF, 0.20),
        c: [(0x6A2BD9, 0.40), (0x4A1C9E, 0.18), (0x22104A, 0.0)],
        d: (0x8E5CFF, 0.14),
        rays: (0xC780FF, 0.35),
    },
    Look {
        a: [(0x1FA8B8, 0.55), (0x168A99, 0.30), (0x0D5560, 0.10), (0x06323A, 0.0)],
        b: (0x6FE8F0, 0.22),
        c: [(0x2CCBB6, 0.50), (0x1A8F86, 0.22), (0x0C5D5C, 0.0)],
        d: (0x7FF0E0, 0.18),
        rays: (0x7FE6F0, 0.40),
    },
    Look {
        a: [(0xC2357A, 0.55), (0x9E2A66, 0.30), (0x5C1A40, 0.10), (0x33101F, 0.0)],
        b: (0xFF7AB0, 0.22),
        c: [(0xE07A3C, 0.45), (0xA8552A, 0.20), (0x5A2A14, 0.0)],
        d: (0xFFB08A, 0.16),
        rays: (0xFF9EC8, 0.35),
    },
];

fn look(preset: Backdrop) -> &'static Look {
    &LOOKS[preset as usize]
}

/// A glow: an ellipse (centre and radii as fractions of the reference window, rotated by `turn` degrees) whose
/// colour and alpha run through `stops` from its centre (0) to its edge (1).
struct Ellipse {
    at: [f32; 2],
    r: [f32; 2],
    turn: f32,
}

impl Ellipse {
    /// 0 at the centre, 1 on the edge, for the reference-window point `p`.
    fn t(&self, p: [f32; 2]) -> f32 {
        let (s, c) = (-self.turn).to_radians().sin_cos();
        let (dx, dy) = (p[0] - self.at[0] * REF[0], p[1] - self.at[1] * REF[1]);
        let (u, v) = ((c * dx - s * dy) / (self.r[0] * REF[0]), (s * dx + c * dy) / (self.r[1] * REF[1]));
        u.hypot(v)
    }
}

const A: Ellipse = Ellipse { at: [0.153, 0.156], r: [0.542, 0.522], turn: 24.0 };
const B: Ellipse = Ellipse { at: [0.417, 0.033], r: [0.278, 0.122], turn: 64.0 };
const C: Ellipse = Ellipse { at: [0.826, 1.067], r: [0.569, 0.40], turn: -6.0 };
const D: Ellipse = Ellipse { at: [0.993, 0.80], r: [0.208, 0.244], turn: 0.0 };
const RAY_MASK: Ellipse = Ellipse { at: [0.181, 0.133], r: [0.444, 0.422], turn: 24.0 };

fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((c >> s) & 0xff) as f32)
}

/// `(rgb, alpha)` of a ramp at `t`: linear between the stops (`at` = their offsets), the last one beyond.
fn ramp(at: &[f32], stops: &[(u32, f32)], t: f32) -> ([f32; 3], f32) {
    let i = at.iter().position(|&o| o > t).unwrap_or(at.len());
    if i == 0 || i == at.len() {
        let (c, a) = stops[i.saturating_sub(1)];
        return (rgb(c), a);
    }
    let k = (t - at[i - 1]) / (at[i] - at[i - 1]);
    let ((c0, a0), (c1, a1)) = (stops[i - 1], stops[i]);
    let (p, q) = (rgb(c0), rgb(c1));
    (std::array::from_fn(|n| p[n] + (q[n] - p[n]) * k), a0 + (a1 - a0) * k)
}

/// Uniform noise in 0..1 of an integer lattice point (an integer hash, no crate).
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// Smooth value noise in 0..1.
fn value(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let h = |dx, dy| hash(ix as i32 + dx, iy as i32 + dy, seed);
    let top = h(0, 0) + (h(1, 0) - h(0, 0)) * sx;
    let bottom = h(0, 1) + (h(1, 1) - h(0, 1)) * sx;
    top + (bottom - top) * sy
}

/// The aurora `size` px big, blurred with `blur` px sigma (`image::imageops::blur`), saturation baked into the
/// pixels with `super::desaturate_by` (the setting acts through `Rgba::to_color32`, never on texture pixels).
pub fn image(preset: Backdrop, size: [usize; 2], saturation: f32, blur: f32) -> ColorImage {
    let [w, h] = size.map(|v| v.max(1));
    let l = look(preset);
    let over = |px: &mut [f32; 3], (c, a): ([f32; 3], f32)| px.iter_mut().zip(c).for_each(|(p, c)| *p += (c - *p) * a);
    let (a_at, c_at, ends) = ([0.0, 0.30, 0.62, 1.0], [0.0, 0.40, 1.0], [0.0, 1.0]);
    let ray = l.rays;
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    for (x, y, out) in img.enumerate_pixels_mut() {
        let p = [(x as f32 + 0.5) / w as f32 * REF[0], (y as f32 + 0.5) / h as f32 * REF[1]];
        let mut px = INK.map(f32::from);
        for (e, at, stops) in [(&A, &a_at[..], &l.a[..]), (&B, &ends[..], &[l.b, (l.b.0, 0.0)][..]), (&C, &c_at[..], &l.c[..]), (&D, &ends[..], &[l.d, (l.d.0, 0.0)][..])] {
            let t = e.t(p);
            if t < 1.0 {
                over(&mut px, ramp(at, stops, t));
            }
        }
        // Vertical streaks: two octaves of value noise stretched along y, kept to the curtain by a mask.
        let (nx, ny) = (p[0] * 0.016, p[1] * 0.0011);
        let n = 0.5 + (value(nx, ny, 11) - 0.5) + (value(nx * 2.0, ny * 2.0, 12) - 0.5) / 2.0;
        let mask = (1.0 - RAY_MASK.t(p)).clamp(0.0, 1.0);
        let a = (2.6 * n - 1.25).clamp(0.0, 1.0) * ray.1 * mask;
        over(&mut px, (rgb(ray.0), a));
        let [r, g, b] = px.map(|v| v.round().clamp(0.0, 255.0) as u8);
        *out = image::Rgba([r, g, b, 255]);
    }
    let img = if blur > 0.0 { image::imageops::blur(&img, blur) } else { img };
    let pixels = img
        .pixels()
        .map(|p| {
            let [r, g, b, _] = desaturate_by(p.0, saturation);
            Color32::from_rgb(r, g, b)
        })
        .collect();
    ColorImage::new([w, h], pixels)
}

/// 160 x 160 white grain tile, alpha = clamp(0.08 n - 0.02, 0, 1) for uniform hash noise n (max ~15/255).
pub fn grain() -> ColorImage {
    let pixels = (0..GRAIN * GRAIN)
        .map(|i| {
            let n = hash((i % GRAIN) as i32, (i / GRAIN) as i32, 3);
            Color32::from_white_alpha(((0.08 * n - 0.02).clamp(0.0, 1.0) * 255.0).round() as u8)
        })
        .collect();
    ColorImage::new([GRAIN, GRAIN], pixels)
}

/// A 152 x 96 preview of `preset` (Appearance swatches): image(preset, [152, 96], saturation, 2.3).
#[allow(dead_code)] // Appearance (a later lane)
pub fn thumb(preset: Backdrop, saturation: f32) -> ColorImage {
    image(preset, [152, 96], saturation, 2.3)
}

/// What a backdrop looks like on average and at its brightest point.
pub struct Stats {
    pub mean: [u8; 3],
    /// The pixel of the greatest relative luminance.
    pub brightest: [u8; 3],
}

/// Over image(preset, [180, 112], 1.0, 2.75); computed once per preset.
pub fn stats(preset: Backdrop) -> Stats {
    static CACHE: [OnceLock<[[u8; 3]; 2]>; 4] = [const { OnceLock::new() }; 4];
    let [mean, brightest] = *CACHE[preset as usize].get_or_init(|| {
        let img = image(preset, [180, 112], 1.0, 2.75);
        let sum = img.pixels.iter().fold([0u64; 3], |s, p| [s[0] + u64::from(p.r()), s[1] + u64::from(p.g()), s[2] + u64::from(p.b())]);
        let mean = sum.map(|v| (v / img.pixels.len() as u64) as u8);
        let lum = |p: &Color32| luminance(Rgba([p.r(), p.g(), p.b(), 255]));
        let best = img.pixels.iter().max_by(|a, b| lum(a).total_cmp(&lum(b))).copied().unwrap_or_default();
        [mean, [best.r(), best.g(), best.b()]]
    });
    Stats { mean, brightest }
}

/// The brightest pixel under a pane tint of alpha `a`, plus 6 % white for the top glow and grain.
fn pane_pixel(bright: [u8; 3], a: f32) -> Rgba {
    let under = |i: usize| f32::from(bright[i]) * (1.0 - a) + f32::from(TINT[i]) * a;
    let [r, g, b] = [0, 1, 2].map(|i| (under(i) * 0.94 + 255.0 * 0.06).round() as u8);
    Rgba::rgb(r, g, b)
}

/// Smallest tint alpha (0.00..=0.95, step 0.01) at which TEXT reads >= 7:1 and MUTED >= 4.5:1 on the brightest
/// pixel under the tint, with 6 % white on top for the top glow and grain; 0.95 if none.
pub fn floor(stats: &Stats) -> f32 {
    (0..=95)
        .map(|k| k as f32 / 100.0)
        .find(|&a| {
            let px = pane_pixel(stats.brightest, a);
            contrast_ratio(TEXT, px) >= 7.0 && contrast_ratio(MUTED, px) >= 4.5
        })
        .unwrap_or(0.95)
}

/// Tint alpha of a pane: base (Chat .70, Side .58, Float .54) + (0.5 - glass) * 0.4, clamped to floor..=0.95.
pub fn alpha(level: Level, glass: f32, floor: f32) -> f32 {
    let base = match level {
        Level::Chat => 0.70,
        Level::Side => 0.58,
        Level::Float => 0.54,
    };
    (base + (0.5 - glass) * 0.4).max(floor).min(0.95)
}

/// The opaque colour a pane looks like on average: mean * (1 - a) + TINT * a.
pub fn stand_in(mean: [u8; 3], a: f32) -> Rgba {
    let at = |i: usize| (f32::from(mean[i]) * (1.0 - a) + f32::from(TINT[i]) * a).round() as u8;
    Rgba::rgb(at(0), at(1), at(2))
}

impl Theme {
    /// The Rustcord design's theme: the Nightshade colours with the pane colours replaced by opaque stand-ins of
    /// the glass (code that asks "what is behind me" needs an opaque colour), Ember for mentions.
    pub fn rustcord(backdrop: Backdrop, glass: f32, reduce: bool) -> Theme {
        let s = stats(backdrop);
        let pane = |level, solid: u32| {
            if reduce {
                let [_, r, g, b] = solid.to_be_bytes();
                Rgba::rgb(r, g, b)
            } else {
                stand_in(s.mean, alpha(level, glass, floor(&s)))
            }
        };
        Theme {
            name: "Rustcord".into(),
            dark: true,
            colors: ThemeColors {
                background: pane(Level::Chat, 0x16131F),
                sidebar: pane(Level::Side, 0x12101A),
                guild_bar: pane(Level::Float, 0x1A1724),
                surface: Rgba::rgb(0x1e, 0x1a, 0x29),
                text: TEXT,
                text_muted: MUTED,
                accent: Rgba::rgb(0xa4, 0x2b, 0xea),
                accent_text: Rgba::rgb(0xff, 0xff, 0xff),
                message_hover: Rgba([0xf3, 0xf0, 0xf8, 0x0d]),
                mention_highlight: Rgba([0xff, 0x9a, 0x5c, 0x1f]),
                ..Theme::nightshade().colors
            },
            font: ThemeFont::default(),
            layout: ThemeLayout { corner_radius: 8.0, compact: false },
            gradient: None,
            dark_sidebar: None,
        }
    }
}

/// What `ui::glass` needs to paint a pane, published every frame by `Cache::paint` (read with `frame`).
#[derive(Clone)]
pub struct GlassFrame {
    /// Rustcord design, not Reduce transparency, not High Contrast: panes are slices of the aurora.
    pub glass: bool,
    pub hc: bool,
    pub tex: Option<TextureId>,
    pub grain: Option<TextureId>,
    /// `ctx.viewport_rect()`: the uv of a pane is its rect over this.
    pub window: Rect,
    /// TINT at `alpha(level, glass(), floor)` for Chat, Side, Float.
    pub tints: [Color32; 3],
    /// Opaque pane colours of the applied theme (Chat, Side, Float).
    pub solid: [Color32; 3],
    /// High Contrast: 1.5 px muted text; Reduce transparency: 1 px rule; glass: none.
    pub border: egui::Stroke,
}

fn frame_id() -> egui::Id {
    egui::Id::unique("rc_glass_frame")
}

/// This frame's `GlassFrame` (None until the Rustcord design has painted its backdrop once).
pub fn frame(ctx: &Context) -> Option<GlassFrame> {
    ctx.data(|d| d.get_temp(frame_id()))
}

/// The applied theme's pane colours and what the frame needs of it, taken in `ThemeApplier::apply`.
#[derive(Default)]
struct Snapshot {
    panes: [Color32; 3],
    hc: bool,
    muted: Color32,
    rule: Color32,
}

/// What the aurora texture is built for: backdrop, saturation bits, size.
type Key = (Backdrop, u32, [usize; 2]);

/// The aurora and grain textures (with the key of the aurora's), the resize debounce and the theme snapshot.
#[derive(Default)]
pub(super) struct Cache {
    aurora: Option<(TextureHandle, Key)>,
    grain: Option<TextureHandle>,
    /// A window size the aurora is not built for yet, and since when it has held.
    pending: Option<([usize; 2], Instant)>,
    snap: Snapshot,
}

impl Cache {
    pub(super) fn snapshot(&mut self, theme: &Theme, rule: Color32) {
        let c = &theme.colors;
        self.snap = Snapshot {
            panes: [c.background, c.sidebar, c.guild_bar].map(Rgba::to_color32),
            hc: is_high_contrast(c),
            muted: c.text_muted.to_color32(),
            rule,
        };
    }

    /// Builds the aurora for `want` at once, or (only the size changed) once the size has held for 150 ms.
    fn refresh(&mut self, ctx: &Context, want: Key) {
        match &self.aurora {
            Some((_, k)) if *k == want => return self.pending = None,
            Some((_, k)) if k.0 == want.0 && k.1 == want.1 => {
                let since = self.pending.filter(|(size, _)| *size == want.2).map_or_else(Instant::now, |(_, t)| t);
                self.pending = Some((want.2, since));
                if since.elapsed() < DEBOUNCE {
                    return ctx.request_repaint_after(DEBOUNCE - since.elapsed());
                }
            }
            _ => {}
        }
        self.pending = None;
        let sat = f32::from_bits(want.1);
        let ppp = ctx.pixels_per_point();
        let img = image(want.0, want.2, sat, 2.75 * ppp);
        self.aurora = Some((ctx.load_texture("rc_aurora", img, TextureOptions::LINEAR), want));
    }

    /// The backdrop of the Rustcord design under everything, and this frame's `GlassFrame`.
    pub(super) fn paint(&mut self, ctx: &Context) {
        let window = ctx.viewport_rect();
        let (reduce, hc) = (super::reduce_transparency(), self.snap.hc);
        let glass = !reduce && !hc;
        let painter = ctx.layer_painter(LayerId::background());
        let (mut tex, mut grain_tex) = (None, None);
        if glass {
            let size = [window.width(), window.height()].map(|v| (v * ctx.pixels_per_point() / 8.0).round().max(1.0) as usize);
            self.refresh(ctx, (super::backdrop(), super::SATURATION.load(std::sync::atomic::Ordering::Relaxed), size));
            let grain = self.grain.get_or_insert_with(|| {
                ctx.load_texture("rc_grain", grain(), TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST })
            });
            grain_tex = Some(grain.id());
            if let Some((aurora, _)) = &self.aurora {
                tex = Some(aurora.id());
                painter.add(RectShape::filled(window, 0.0, Color32::WHITE).with_texture(aurora.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
            }
            painter.add(RectShape::filled(window, 0.0, Color32::WHITE).with_texture(grain.id(), Rect::from_min_max(Pos2::ZERO, pos2(window.width() / GRAIN as f32, window.height() / GRAIN as f32))));
        } else {
            let fill = if hc { self.snap.panes[2] } else { Color32::from_rgb(INK[0], INK[1], INK[2]) };
            painter.rect_filled(window, 0.0, fill);
        }
        let floor = floor(&stats(super::backdrop()));
        let tint = |level| {
            let a = alpha(level, super::glass(), floor);
            Color32::from_rgba_unmultiplied(TINT[0], TINT[1], TINT[2], (a * 255.0).round() as u8)
        };
        let border = match (hc, reduce) {
            (true, _) => egui::Stroke::new(1.5, self.snap.muted),
            (false, true) => egui::Stroke::new(1.0, self.snap.rule),
            _ => egui::Stroke::NONE,
        };
        let frame = GlassFrame {
            glass,
            hc,
            tex,
            grain: grain_tex,
            window,
            tints: [Level::Chat, Level::Side, Level::Float].map(tint),
            solid: self.snap.panes,
            border,
        };
        ctx.data_mut(|d| d.insert_temp(frame_id(), frame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVELS: [Level; 3] = [Level::Chat, Level::Side, Level::Float];
    const BACKDROPS: [Backdrop; 4] = [Backdrop::Aurora, Backdrop::Nightshade, Backdrop::Lagoon, Backdrop::Dusk];

    #[test]
    fn every_backdrop_reads_at_every_glass() {
        for b in BACKDROPS {
            let s = stats(b);
            let floor = floor(&s);
            for glass in [0.0, 0.5, 1.0] {
                for level in LEVELS {
                    let px = pane_pixel(s.brightest, alpha(level, glass, floor));
                    assert!(contrast_ratio(TEXT, px) >= 7.0, "{b:?} {level:?} {glass}: text");
                    assert!(contrast_ratio(MUTED, px) >= 4.5, "{b:?} {level:?} {glass}: muted");
                }
            }
        }
    }

    #[test]
    fn the_aurora_is_the_same_every_time() {
        let (a, b) = (image(Backdrop::Aurora, [180, 112], 1.0, 2.75), image(Backdrop::Aurora, [180, 112], 1.0, 2.75));
        assert_eq!((a.size, &a.pixels), ([180, 112], &b.pixels));
        let (tl, br) = (a.pixels[0], a.pixels[180 * 112 - 1]);
        assert!(tl.r() > tl.g(), "purple top left: {tl:?}");
        assert!(br.g() > br.r(), "teal bottom right: {br:?}");
    }

    #[test]
    fn saturation_zero_is_grey() {
        for p in &image(Backdrop::Aurora, [90, 56], 0.0, 1.0).pixels {
            assert!(p.r().abs_diff(p.g()) <= 1 && p.g().abs_diff(p.b()) <= 1, "{p:?}");
        }
    }

    #[test]
    fn grain_is_faint() {
        let g = grain();
        assert_eq!(g.size, [160, 160]);
        assert!(g.pixels.iter().all(|p| p.a() <= 16));
    }

    #[test]
    fn the_rustcord_theme_is_dark() {
        for b in BACKDROPS {
            for reduce in [false, true] {
                let c = Theme::rustcord(b, 0.5, reduce).colors;
                assert_eq!(super::super::Mode::of(&c), super::super::Mode::Dark, "{b:?} {reduce}");
                assert!(!is_high_contrast(&c));
                assert!([c.background, c.sidebar, c.guild_bar].iter().all(|p| p.0[3] == 255));
            }
        }
    }
}
