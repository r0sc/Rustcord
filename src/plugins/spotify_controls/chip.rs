//! SpotifyControls in the Rustcord design: the player is the user chip's top section, over a soft rule, not a
//! card of its own. The cover in its own light, the title in the wide place face, the volume and lyrics at the
//! row's end; the sung line (`bar::line_row`); a lit seek bar with the times under it; previous, play / pause in a lens (the rail's) and next in
//! the middle, shuffle and repeat at the ends.

use super::bar::{Look, button, clock, line_row, look, seek_input, volume};
use super::{control, cover, locked, lyrics};
use crate::now_playing::spotify::player::{Op, Player, Repeat, Source};
use crate::ui::icons::{self, Icon};
use crate::ui::{UiCx, light, motion, one_line};
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Response, Role, Sense, Shape, Stroke, Vec2, WidgetInfo, pos2, vec2};
use std::time::Instant;

const PAD: f32 = 14.0;
const COVER: f32 = 48.0;
const SEEK_H: f32 = 22.0;
const BTN: f32 = 32.0;
const LENS: f32 = 40.0;
/// The section: 14, the cover row, 12, the seek bar with the times under it, 6, the controls, 12.
pub(super) const H: f32 = PAD + COVER + 12.0 + SEEK_H + 6.0 + LENS + 12.0;
/// The sung line's row under the cover row, with its room (added to `H` while it shows).
pub(super) const LINE_H: f32 = 28.0;
/// The lens's light (lighter than Bloom): lit toggles, the seek bar, the sung line of the lyrics.
pub(super) const GLOW: Color32 = Color32::from_rgb(214, 140, 255);
/// Bloom, the design's accent: the light under the lit parts.
const BLOOM: Color32 = Color32::from_rgb(164, 43, 234);

pub(super) fn draw(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, p: &Player, premium: Option<bool>, line: f32) {
    let ctx = ui.ctx().clone();
    let look = look(cx);
    let lock = locked(premium);
    let now = crate::config::clock_now();
    let inner = Rect::from_min_max(pos2(rect.left() + PAD, rect.top() + PAD), pos2(rect.right() - PAD, rect.bottom()));

    // The cover row: the picture, the title over the artists (both open the song), volume and lyrics.
    let art = Rect::from_min_size(inner.min, Vec2::splat(COVER));
    lit_cover(ui, cx, art, p.cover.as_deref(), &look);
    let end = |i: f32| Rect::from_center_size(pos2(inner.right() + 4.0 - BTN / 2.0 - i * (BTN + 2.0), art.center().y), Vec2::splat(BTN));
    let open = lyrics::shown(cx);
    if button(ui, &look, end(0.0), "rc_spotify_lyrics", Icon::Mic, if open { "Hide lyrics" } else { "Lyrics" }, true, Some(open)).clicked() {
        lyrics::toggle(&ctx, cx);
    }
    let mut text_end = end(0.0).left();
    if let Some(v) = p.volume {
        volume(ui, cx, &look, end(1.0), v, lock);
        text_end = end(1.0).left();
    }
    song(ui, cx, &look, Rect::from_min_max(pos2(art.right() + 12.0, art.top()), pos2(text_end - 6.0, art.bottom())), p);

    let row = Rect::from_min_size(pos2(inner.left() - 6.0, art.bottom() + 8.0), vec2(inner.width() + 12.0, LINE_H - 4.0));
    line_row(ui, cx, &look, row, p, line, FontId::proportional(cx.theme.font.size - 2.0));
    let below = art.bottom() + LINE_H * line;

    seek(ui, cx, Rect::from_min_size(pos2(inner.left(), below + 12.0), vec2(inner.width(), SEEK_H)), p, lock.or(p.refuses(&Op::Seek(0))), now);

    // The controls: previous, the lens, next in the middle; shuffle and repeat at the ends.
    let cy = below + 12.0 + SEEK_H + 6.0 + LENS / 2.0;
    let at = |x: f32| Rect::from_center_size(pos2(x, cy), Vec2::splat(BTN));
    let mid = inner.center().x;
    // Each button is off while Premium is missing or the app behind the song refuses it.
    let off = |op: Op| lock.or(p.refuses(&op));
    let l = off(Op::Shuffle(true));
    if button(ui, &look, at(inner.left() - 4.0 + BTN / 2.0), "rc_spotify_shuffle", Icon::Shuffle, l.unwrap_or(if p.shuffle { "Disable shuffle" } else { "Enable shuffle" }), l.is_none(), Some(p.shuffle)).clicked() {
        control(&ctx, cx, Op::Shuffle(!p.shuffle));
    }
    let side = LENS / 2.0 + 10.0 + BTN / 2.0;
    let l = off(Op::Previous);
    if button(ui, &look, at(mid - side), "rc_spotify_previous", Icon::Previous, l.unwrap_or("Previous"), l.is_none(), None).clicked() {
        control(&ctx, cx, p.previous(now));
    }
    if lens_button(ui, cx, Rect::from_center_size(pos2(mid, cy), Vec2::splat(LENS)), p.playing, lock).clicked() {
        control(&ctx, cx, if p.playing { Op::Pause } else { Op::Play });
    }
    let l = off(Op::Next);
    if button(ui, &look, at(mid + side), "rc_spotify_next", Icon::Next, l.unwrap_or("Next"), l.is_none(), None).clicked() {
        control(&ctx, cx, Op::Next);
    }
    let (icon, what) = match p.repeat {
        Repeat::Off => (Icon::Repeat, "Enable repeat"),
        Repeat::Context => (Icon::Repeat, "Enable repeat one"),
        Repeat::Track => (Icon::RepeatOne, "Disable repeat"),
    };
    let l = off(Op::Repeat(p.repeat.next()));
    if button(ui, &look, at(inner.right() + 4.0 - BTN / 2.0), "rc_spotify_repeat", icon, l.unwrap_or(what), l.is_none(), Some(p.repeat != Repeat::Off)).clicked() {
        control(&ctx, cx, Op::Repeat(p.repeat.next()));
    }
}

/// The picture with its own light around it (its colours fading out 16 px past its edges) and a pane's rim; a
/// `Listening` plate without one.
pub(super) fn lit_cover(ui: &egui::Ui, cx: &mut UiCx<'_>, art: Rect, url: Option<&str>, look: &Look) {
    let ctx = ui.ctx().clone();
    let cr = CornerRadius::same(12);
    match cover(&ctx, cx, url, 96) {
        Some(tex) => {
            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().add(cover_light(art, tex));
            ui.painter().add(RectShape::filled(art, cr, Color32::WHITE).with_texture(tex, full));
        }
        None => {
            ui.painter().rect_filled(art, cr, Color32::from_white_alpha(14));
            icons::paint(ui.painter(), Icon::Listening, Rect::from_center_size(art.center(), Vec2::splat(22.0)), look.muted, Color32::TRANSPARENT);
        }
    }
    let white = Color32::from_white_alpha;
    let rim = [(0.0, white(77)), (0.24, white(19)), (0.52, white(5)), (1.0, Color32::from_rgba_unmultiplied(70, 224, 206, 25))];
    ui.painter().add(light::rim_diagonal(art, cr, &rim));
}

/// A frame round `art` in the picture's own colours, half strong at the edge and clear 16 px out: each side
/// samples the picture's edge (a mesh: epaint's blur leaves seams on small rounded shapes).
fn cover_light(art: Rect, tex: egui::TextureId) -> Shape {
    let (inner, outer) = (art.shrink(4.0), art.expand(16.0));
    let corners = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    let uv = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    let mut mesh = Mesh::with_texture(tex);
    for (p, uv) in corners(inner).into_iter().zip(uv) {
        mesh.vertices.push(Vertex { pos: p, uv, color: Color32::WHITE.gamma_multiply(0.5) });
    }
    for (p, uv) in corners(outer).into_iter().zip(uv) {
        mesh.vertices.push(Vertex { pos: p, uv, color: Color32::TRANSPARENT });
    }
    for i in 0..4u32 {
        let j = (i + 1) % 4;
        mesh.indices.extend([i, j, 4 + j, i, 4 + j, 4 + i]);
    }
    Shape::mesh(mesh)
}

/// Light round `c`: `color` at radius `r_in`, clear at `r_out`, eased (a mesh of three rings, no seams).
fn halo(c: Pos2, r_in: f32, r_out: f32, color: Color32) -> Shape {
    const N: u32 = 48;
    let mut mesh = Mesh::default();
    for i in 0..N {
        let d = Vec2::angled(i as f32 * std::f32::consts::TAU / N as f32);
        for (r, k) in [(r_in, 1.0), (r_in + (r_out - r_in) * 0.4, 0.35), (r_out, 0.0)] {
            mesh.vertices.push(Vertex { pos: c + d * r, uv: WHITE_UV, color: color.gamma_multiply(k) });
        }
    }
    for i in 0..N {
        let (a, b) = (3 * i, 3 * ((i + 1) % N));
        for k in 0..2 {
            mesh.indices.extend([a + k, b + k, b + k + 1, a + k, b + k + 1, a + k + 1]);
        }
    }
    Shape::mesh(mesh)
}

/// The title (the wide place face) over the artists in `area`; a click opens the song in Spotify.
fn song(ui: &mut egui::Ui, cx: &UiCx<'_>, look: &Look, area: Rect, p: &Player) {
    let ctx = ui.ctx().clone();
    let size = cx.theme.font.size;
    let max_w = area.width().max(0.0);
    let link = ui.interact(area, ui.make_persistent_id("rc_spotify_song"), if p.url().is_some() { Sense::click() } else { Sense::hover() });
    let title = one_line(ui, p.title.as_str(), FontId::new(size, crate::theme::place_family()), look.text, max_w);
    let artist = one_line(ui, p.artist_line(), FontId::proportional(size - 2.0), look.muted, max_w);
    let (title_w, title_h) = (title.size().x, title.size().y);
    let top = area.center().y - (title_h + artist.size().y) / 2.0;
    ui.painter().galley(pos2(area.left(), top), title, look.text);
    if link.hovered() && p.url().is_some() {
        ui.painter().hline(area.left()..=area.left() + title_w, top + title_h - 2.0, Stroke::new(1.0, look.text));
    }
    ui.painter().galley(pos2(area.left(), top + title_h), artist, look.muted);
    let what = format!("{} by {}", p.title, p.artist_line());
    link.widget_info(|| WidgetInfo::labeled(Role::Link, true, &what));
    if let Some(url) = p.url() {
        if link.on_hover_text("Open in Spotify").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    } else if p.source != Source::Spotify {
        link.on_hover_text("Playing in Apple Music");
    }
}

/// The seek bar lit like the rail's lens: the played part in its light over a glow, a lit knob (bigger while
/// hot), the position and the length under its ends.
fn seek(ui: &mut egui::Ui, cx: &UiCx<'_>, row: Rect, p: &Player, lock: Option<&str>, now: Instant) {
    let ctx = ui.ctx().clone();
    let track = Rect::from_min_max(pos2(row.left(), row.top() + 3.0), pos2(row.right(), row.top() + 7.0));
    let (frac, hot, id) = seek_input(ui, cx, track, track.expand2(vec2(6.0, 8.0)), p, lock, now);
    let k = motion::anim(&ctx, id.with("knob"), hot, motion::FAST, motion::FAST * motion::OUT);
    let painter = ui.painter();
    painter.rect_filled(track, 2.0, Color32::from_white_alpha(36));
    let x = track.left() + track.width() * frac;
    let played = track.with_max_x(x);
    let on = lock.is_none();
    if on && played.width() > 0.5 {
        painter.add(light::glow(played, 2.0, BLOOM.additive().gamma_multiply(0.35 + 0.25 * k), 10.0));
    }
    painter.rect_filled(played, 2.0, if on { GLOW } else { look_off() });
    if on {
        let knob = Rect::from_center_size(pos2(x, track.center().y), Vec2::splat(9.0 + 4.0 * k));
        painter.add(halo(knob.center(), knob.width() / 2.0 - 1.0, knob.width() / 2.0 + 8.0, BLOOM.additive().gamma_multiply(0.6 + 0.3 * k)));
        painter.circle_filled(knob.center(), knob.width() / 2.0, Color32::WHITE);
    }
    let small = FontId::proportional((cx.theme.font.size - 4.0).max(10.0));
    let muted = cx.theme.colors.text_muted.to_color32();
    let shown = (frac * p.duration_ms.max(1) as f32) as u64;
    painter.text(pos2(track.left(), track.bottom() + 5.0), egui::Align2::LEFT_TOP, clock(shown), small.clone(), muted);
    painter.text(pos2(track.right(), track.bottom() + 5.0), egui::Align2::RIGHT_TOP, clock(p.duration_ms), small, muted);
}

/// A part that is off (no Premium): plain and faint.
fn look_off() -> Color32 {
    Color32::from_white_alpha(70)
}

/// Play / pause in a lens like the rail's selected server: the aurora seen closer under violet glass, its bloom
/// and rim, its light brighter while hot. Off (no Premium): a faint plate.
fn lens_button(ui: &mut egui::Ui, cx: &UiCx<'_>, rect: Rect, playing: bool, lock: Option<&str>) -> Response {
    let ctx = ui.ctx().clone();
    let tip = lock.unwrap_or(if playing { "Pause" } else { "Play" });
    let on = lock.is_none();
    let resp = ui.interact(rect, ui.make_persistent_id("rc_spotify_play"), if on { Sense::click() } else { Sense::hover() });
    let lit = motion::anim(&ctx, resp.id, on && (resp.hovered() || resp.has_focus()), motion::FAST, motion::FAST * motion::OUT);
    let drawn = if on { motion::pressed(&resp, rect) } else { rect };
    let ink = if on { Color32::WHITE } else { look_off() };
    if on {
        ui.painter().add(halo(drawn.center(), LENS / 2.0 - 2.0, LENS / 2.0 + 20.0, BLOOM.additive().gamma_multiply(0.4 + 0.35 * lit)));
        ui.painter().add(Shape::Vec(crate::ui::sidebar::lens_shapes(&ctx, drawn, drawn, &cx.theme.tokens(), 0.0)));
    } else {
        ui.painter().rect_filled(drawn, 18, Color32::from_white_alpha(14));
    }
    let icon = if playing { Icon::Pause } else { Icon::Play };
    icons::paint(ui.painter(), icon, Rect::from_center_size(drawn.center() + vec2(if playing { 0.0 } else { 1.0 }, 0.0), Vec2::splat(18.0)), ink, Color32::TRANSPARENT);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, tip));
    resp.on_hover_text(tip).on_hover_cursor(if on { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_halo_is_full_at_its_inner_ring_and_clear_at_its_outer() {
        let Shape::Mesh(m) = halo(pos2(50.0, 50.0), 10.0, 30.0, Color32::from_rgb(164, 43, 234)) else { panic!("a mesh") };
        assert_eq!(m.vertices.len(), 48 * 3);
        assert!(m.vertices.iter().step_by(3).all(|v| v.color.a() == 255 && ((v.pos - pos2(50.0, 50.0)).length() - 10.0).abs() < 1e-3));
        assert!(m.vertices.iter().skip(2).step_by(3).all(|v| v.color == Color32::TRANSPARENT));
        assert_eq!(m.indices.len(), 48 * 12);
    }
}
