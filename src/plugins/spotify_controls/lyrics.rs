//! The lyrics tab of SpotifyControls: opened by the player's lyrics button as a tab after the
//! channel tabs, it takes the chat area where the Friends page sits while it is in front. Going to
//! another channel, server or page (or clicking a channel tab) puts it behind the chat; its X, a
//! middle-click or the lyrics button again closes it. Dragged into the split pane (`ui::tabs`) it
//! stays there beside the chat until that pane closes (behind again) or its tab is clicked (front). The look follows Apple Music's: big bold
//! lines on a soft wash of the cover's colours (the cover's smallest picture decoded at 5 px and
//! stretched); the sung line bright, the others dim and more out of focus the further away they
//! are; on a new line the list glides up on the house spring and the lines under it follow a
//! stagger later; a click on a line seeks there.
//! Scrolling by hand sharpens every line; after 3 s at rest the view glides back. An instrumental
//! break shows three dots that fill up until the singing starts. Plain lyrics are still and sharp.
//! Nothing loops: frames are asked for only while something moves, at the next line and, during
//! a break, 20 times a second.

use super::bar::{Look, look};
use super::{control, cover, found, locked, lrc, player};
use crate::model::Id;
use crate::now_playing::spotify::player::{Op, Player};
use crate::ui::icons::{self, Icon};
use crate::ui::{UiCx, motion, one_line, semibold};
use egui::epaint::{RectShape, TextShape};
use egui::{Color32, FontId, Galley, Pos2, Rect, Sense, Vec2, pos2, vec2};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The glide to a new line (skill §8: a large move, up to 400 ms), then the stagger.
const GLIDE: f32 = 0.40;
/// Hand scrolling rests this long before the view glides back to the sung line.
const REST: f64 = 3.0;
const HEADER_H: f32 = 72.0;
/// Room under the lines for "Lyrics from LRCLIB".
const FOOT_H: f32 = 40.0;

/// Where the tab came to the front: it goes behind the chat once any of these changes.
#[derive(Clone, Copy, PartialEq)]
struct At {
    guild: Option<Id>,
    channel: Option<Id>,
    pages: [bool; 3],
}

/// Where the open tab shows.
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Behind,
    /// In front, since `At`.
    Front(At),
    /// In the split pane beside the chat (navigation leaves it there).
    Split,
}

/// The tab: None = closed.
static TAB: Mutex<Option<Spot>> = Mutex::new(None);

fn here(cx: &UiCx<'_>) -> At {
    let v = &cx.view;
    At { guild: cx.state.selected_guild, channel: cx.state.selected_channel, pages: [v.quests_ui.open, v.requests_ui.open, v.unreads_ui.open] }
}

fn slot() -> std::sync::MutexGuard<'static, Option<Spot>> {
    TAB.lock().unwrap_or_else(|e| e.into_inner())
}

/// The tab: None = none, Some(true) = in front. A new place puts it behind (not out of the split
/// pane), the plugin going off closes it.
pub fn tab(cx: &UiCx<'_>) -> Option<bool> {
    let mut tab = slot();
    if !super::on() {
        *tab = None;
    }
    if let Some(Spot::Front(a)) = *tab
        && a != here(cx)
    {
        *tab = Some(Spot::Behind);
    }
    tab.map(|s| matches!(s, Spot::Front(_)))
}

/// The lyrics are in the split pane.
pub fn in_split() -> bool {
    super::on() && *slot() == Some(Spot::Split)
}

/// The lyrics show, in front or in the split pane (the player's lyrics button is lit).
pub(super) fn shown(cx: &UiCx<'_>) -> bool {
    is_open(cx) || in_split()
}

/// The lyrics take the chat area.
pub fn is_open(cx: &UiCx<'_>) -> bool {
    tab(cx) == Some(true)
}

/// The tab's grow as it opens (armed here, played by the tab bar).
pub fn grow_id() -> egui::Id {
    egui::Id::unique("rc_tab_lyrics_grow")
}

/// Opens the tab, or brings it to the front.
pub fn front(ctx: &egui::Context, cx: &UiCx<'_>) {
    let mut tab = slot();
    if tab.is_none() {
        motion::anim(ctx, grow_id(), false, motion::FAST, 0.0);
    }
    *tab = Some(Spot::Front(here(cx)));
    ctx.request_repaint();
}

/// Puts the tab behind the chat (not out of the split pane).
pub fn back(ctx: &egui::Context) {
    let mut tab = slot();
    if matches!(*tab, Some(Spot::Front(_))) {
        *tab = Some(Spot::Behind);
    }
    ctx.request_repaint();
}

/// Into the split pane (`ui::tabs::split_lyrics` clears what was there).
pub fn split(ctx: &egui::Context) {
    let mut tab = slot();
    if tab.is_none() {
        motion::anim(ctx, grow_id(), false, motion::FAST, 0.0);
    }
    *tab = Some(Spot::Split);
    ctx.request_repaint();
}

/// Out of the split pane, behind the chat (its close button, or a chat or thread taking the pane).
pub fn unsplit(ctx: &egui::Context) {
    let mut tab = slot();
    if *tab == Some(Spot::Split) {
        *tab = Some(Spot::Behind);
        ctx.request_repaint();
    }
}

pub fn close(ctx: &egui::Context) {
    *slot() = None;
    ctx.request_repaint();
}

/// The player's lyrics button: closes the lyrics where they show, else opens them or brings them to the front.
pub(super) fn toggle(ctx: &egui::Context, cx: &UiCx<'_>) {
    if shown(cx) { close(ctx) } else { front(ctx, cx) }
}

/// The tab bar over the page's area, the lyrics under it.
pub fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    cx.view.tabs_ui.split_focus = false; // a split is not on screen here
    let (pane, under_tabs) = (ui.max_rect(), ui.painter().add(egui::Shape::Noop));
    crate::ui::tabs::bar(ui, cx);
    let rect = ui.available_rect_before_wrap();
    view(ui, cx, if crate::theme::is_rustcord() { pane } else { rect }, under_tabs, rect, 0.0);
}

/// The lyrics in the split pane (`ui.max_rect()`), `inset` px kept free at the header's right end
/// for the pane's close button.
pub fn show_split(ui: &mut egui::Ui, cx: &mut UiCx<'_>, inset: f32) {
    let (rect, under) = (ui.max_rect(), ui.painter().add(egui::Shape::Noop));
    view(ui, cx, rect, under, rect, inset);
}

/// Header and lyrics in `rect` over the wash at `wash_rect` (painted into the `under` slot).
fn view(ui: &mut egui::Ui, cx: &mut UiCx<'_>, wash_rect: Rect, under: egui::layers::ShapeIdx, rect: Rect, inset: f32) {
    let ctx = ui.ctx().clone();
    let (p, premium) = player();
    if let Some(p) = &p {
        wash(ui, cx, wash_rect, under, p);
    }
    let look = look(cx);
    let head = Rect::from_min_size(rect.min, vec2(rect.width() - inset, HEADER_H));
    header(ui, cx, &look, head, p.as_ref());
    let body = rect.with_min_y(head.bottom());
    let Some(p) = p else {
        note(ui, cx, body, "Nothing is playing", "Play a song on Spotify or in Apple Music and its lyrics show here.", None);
        return;
    };
    match found(&ctx, &p) {
        lrc::Found::Loading => {
            note(ui, cx, body, "Looking for lyrics…", "", None);
        }
        lrc::Found::Failed(why) => {
            if note(ui, cx, body, "Couldn't load the lyrics", &why, Some("Try again")) {
                lrc::retry(&super::song(&p));
                ctx.request_repaint();
            }
        }
        lrc::Found::Ready(l) => match &*l {
            lrc::Lyrics::Synced(lines) => synced(ui, cx, body, &p, lines, premium),
            lrc::Lyrics::Plain(lines) => plain(ui, cx, body, lines),
            lrc::Lyrics::Instrumental => {
                note(ui, cx, body, "This song is instrumental", "", None);
            }
            lrc::Lyrics::Missing => {
                note(ui, cx, body, "No lyrics for this song", "LRCLIB doesn't have them yet.", None);
            }
        },
    }
}

/// The cover's colours as a soft wash: its smallest picture at 5 px, stretched (the texture's
/// linear filter blends it), inset a little so its edges never show.
fn wash(ui: &egui::Ui, cx: &mut UiCx<'_>, rect: Rect, slot: egui::layers::ShapeIdx, p: &Player) {
    let ctx = ui.ctx().clone();
    let Some(tex) = cover(&ctx, cx, p.cover_small.as_deref(), 5) else { return };
    let rc = crate::theme::is_rustcord();
    // Rustcord, in front: the cover's colours wash the aurora behind every pane too (`super::frame`), so this one is lighter.
    let tint = Color32::WHITE.gamma_multiply(if rc && is_open(cx) { 0.2 } else if cx.theme.dark { 0.38 } else { 0.26 });
    ui.painter().set(slot, RectShape::filled(rect, if rc { crate::ui::glass::PANE_R } else { 0 }, tint).with_texture(tex, Rect::from_min_max(pos2(0.15, 0.15), pos2(0.85, 0.85))));
}

/// The song: cover, title, artists.
fn header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, look: &Look, head: Rect, p: Option<&Player>) {
    let ctx = ui.ctx().clone();
    let size = cx.theme.font.size;
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let art = Rect::from_min_size(pos2(head.left() + 24.0, head.center().y - 20.0), Vec2::splat(40.0));
    let left = art.right() + 12.0;
    let max_w = head.right() - 24.0 - left;
    match p {
        Some(p) => {
            match cover(&ctx, cx, p.cover.as_deref(), 80) {
                _ if crate::theme::is_rustcord() => super::chip::lit_cover(ui, cx, art, p.cover.as_deref(), look),
                Some(tex) => {
                    egui::Image::from_texture(egui::load::SizedTexture::new(tex, Vec2::splat(40.0))).corner_radius(8).paint_at(ui, art);
                }
                None => {
                    let fill = text.gamma_multiply(0.08);
                    ui.painter().rect_filled(art, 8, fill);
                    icons::paint(ui.painter(), Icon::Listening, Rect::from_center_size(art.center(), Vec2::splat(20.0)), muted, Color32::TRANSPARENT);
                }
            }
            let face = if crate::theme::is_rustcord() { FontId::new(size + 1.0, crate::theme::place_family()) } else { semibold(size + 1.0) };
            let title = one_line(ui, p.title.as_str(), face, text, max_w);
            let artist = one_line(ui, p.artist_line(), FontId::proportional(size - 1.0), muted, max_w);
            let top = art.center().y - (title.size().y + artist.size().y) / 2.0;
            let below = top + title.size().y;
            ui.painter().galley(pos2(left, top), title, text);
            ui.painter().galley(pos2(left, below), artist, muted);
        }
        None => {
            let title = one_line(ui, "Lyrics", semibold(size + 1.0), text, max_w + art.width() + 12.0);
            ui.painter().galley(pos2(art.left(), head.center().y - title.size().y / 2.0), title, text);
        }
    }
}

/// A quiet note in the middle of `body`: the lyrics mark, a title and a line; Some(label) adds a
/// button (true when clicked).
fn note(ui: &mut egui::Ui, cx: &UiCx<'_>, body: Rect, title: &str, sub: &str, action: Option<&str>) -> bool {
    let size = cx.theme.font.size;
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let mid = pos2(body.center().x, body.top() + body.height() * 0.4);
    ui.painter().circle_filled(mid - vec2(0.0, 44.0), 32.0, text.gamma_multiply(0.07));
    icons::paint(ui.painter(), Icon::Mic, Rect::from_center_size(mid - vec2(0.0, 44.0), Vec2::splat(28.0)), muted, Color32::TRANSPARENT);
    let wrap = (body.width() - 48.0).clamp(120.0, 420.0);
    let t = ui.painter().layout(title.to_owned(), semibold(size + 3.0), text, wrap);
    let mut y = mid.y + 4.0;
    ui.painter().galley(pos2(mid.x - t.size().x / 2.0, y), t.clone(), text);
    y += t.size().y + 4.0;
    if !sub.is_empty() {
        let s = ui.painter().layout(sub.to_owned(), FontId::proportional(size - 1.0), muted, wrap);
        ui.painter().galley(pos2(mid.x - s.size().x / 2.0, y), s.clone(), muted);
        y += s.size().y;
    }
    action.is_some_and(|label| ui.put(Rect::from_center_size(pos2(mid.x, y + 28.0), vec2(120.0, 32.0)), egui::Button::new(label)).clicked())
}

/// The glide to the sung line: the focus (the content y that sits at the anchor) moves `from`
/// -> the line's y from `at` (ctx time), each line `k` lines under it a stagger later.
#[derive(Clone, Copy)]
struct Glide {
    active: Option<usize>,
    from: f32,
    at: f64,
    song: u64,
}

/// Hand scrolling: the offset on top of the glide, and until when it rests.
#[derive(Clone, Copy, Default)]
struct Hand {
    offset: f32,
    until: f64,
}

fn song_key(p: &Player) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    (&p.title, &p.album, p.duration_ms).hash(&mut h);
    h.finish()
}

/// The focus of line `i` at `t`: the house spring stretched over GLIDE, `i - active` staggers late.
fn focus_at(g: &Glide, to: f32, i: usize, t: f64, dur: f32, gap: f32) -> f32 {
    let delay = gap * i.saturating_sub(g.active.unwrap_or(0)).min(motion::STAGGER_MAX) as f32;
    let u = if dur > 0.0 { (((t - g.at) as f32 - delay) / dur).clamp(0.0, 1.0) } else { 1.0 };
    egui::lerp(g.from..=to, motion::springy(u * motion::SPRING_T))
}

fn synced(ui: &mut egui::Ui, cx: &mut UiCx<'_>, full: Rect, p: &Player, lines: &[lrc::Line], premium: Option<bool>) {
    let ctx = ui.ctx().clone();
    // The lines end (and fade out) above the source line.
    let area = full.with_max_y(full.bottom() - FOOT_H);
    if lines.is_empty() {
        return;
    }
    let (now, t) = (crate::config::clock_now(), ctx.input(|i| i.time));
    let pos = p.position(now);
    let lock = locked(premium).or(p.refuses(&Op::Seek(0)));
    let text = cx.theme.colors.text.to_color32();
    let dim = if cx.theme.dark { 0.30 } else { 0.38 };
    let active = lrc::line_at(lines, pos);
    let rc = crate::theme::is_rustcord();

    // Layout: big bold lines, left aligned, wrapped at most 720 px wide.
    let size = (area.width() * 0.045).clamp(22.0, 34.0);
    let font = FontId::new(size, face());
    let pad_x = (area.width() * 0.07).clamp(24.0, 64.0);
    let wrap = (area.width() - 2.0 * pad_x).clamp(120.0, 720.0);
    let (gap, dots_h) = (size * 0.7, size * 0.8);
    let galleys: Vec<Option<Arc<Galley>>> = lines.iter().map(|l| (!l.text.is_empty()).then(|| ui.painter().layout(l.text.clone(), font.clone(), Color32::PLACEHOLDER, wrap))).collect();
    let mut ys = Vec::with_capacity(lines.len());
    let mut y = 0.0;
    for g in &galleys {
        ys.push(y);
        y += g.as_ref().map_or(dots_h, |g| g.size().y) + gap;
    }
    let last_y = *ys.last().unwrap_or(&0.0);

    // The glide: a new sung line starts it from where that line's row is now (interruptible).
    let (dur, stagger) = (motion::secs(&ctx, GLIDE), motion::secs(&ctx, motion::STAGGER));
    let gid = egui::Id::unique("rc_lyrics_glide");
    let song = song_key(p);
    let target = |a: Option<usize>| ys.get(a.unwrap_or(0)).copied().unwrap_or(0.0);
    let mut g = ctx.data(|d| d.get_temp::<Glide>(gid)).filter(|g| g.song == song).unwrap_or(Glide { active, from: target(active), at: f64::NEG_INFINITY, song });
    if g.active != active {
        let from = focus_at(&g, target(g.active), active.unwrap_or(0), t, dur, stagger);
        g = Glide { active, from, at: t, song };
    }
    ctx.data_mut(|d| d.insert_temp(gid, g));
    let to = target(g.active);
    if t - g.at < f64::from(dur + stagger * motion::STAGGER_MAX as f32) {
        ctx.request_repaint();
    }

    // Hand scrolling on top, gliding back after REST.
    let hid = egui::Id::unique("rc_lyrics_hand");
    let mut hand = ctx.data(|d| d.get_temp::<Hand>(hid)).unwrap_or_default();
    let mut m = hand.offset;
    if m != 0.0 && t > hand.until {
        let u = if dur > 0.0 { ((t - hand.until) as f32 / dur).min(1.0) } else { 1.0 };
        m *= 1.0 - egui::emath::easing::cubic_in_out(u);
        if u >= 1.0 {
            (hand.offset, m) = (0.0, 0.0);
        } else {
            ctx.request_repaint();
        }
    }
    let wheel = if ui.rect_contains_pointer(area) { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
    let now_focus = focus_at(&g, to, active.unwrap_or(0), t, dur, stagger);
    if wheel != 0.0 {
        m = (now_focus + m - wheel).clamp(0.0, last_y) - now_focus;
        hand = Hand { offset: m, until: t + REST };
    }
    ctx.data_mut(|d| d.insert_temp(hid, hand));
    if m != 0.0 && t <= hand.until {
        // One frame when the rest is over, to start the glide back.
        ctx.request_repaint_after(Duration::from_secs_f64(hand.until - t + 0.01));
    }
    let sharp = motion::anim(&ctx, egui::Id::unique("rc_lyrics_sharp"), t < hand.until, motion::BASE, motion::BASE);

    // The lines, from the anchor a third down.
    let anchor = area.top() + area.height() * 0.32;
    let painter = ui.painter_at(area);
    let lid = egui::Id::unique("rc_lyrics_line");
    let a_idx = active.unwrap_or(0) as f32;
    for (i, (line, gal)) in lines.iter().zip(&galleys).enumerate() {
        let h = gal.as_ref().map_or(dots_h, |g| g.size().y);
        let top = anchor + ys[i] - focus_at(&g, to, i, t, dur, stagger) - m;
        if top + h < area.top() || top > area.bottom() {
            continue;
        }
        let sung = active == Some(i);
        let e = motion::value(&ctx, lid.with(i), if sung { 1.0 } else { 0.0 }, motion::BASE);
        // Soft edges: a line fades out over the last 56 px at the top and the bottom.
        let edge = ((top + h * 0.5 - area.top()) / 56.0).min((area.bottom() - top - h * 0.5) / 56.0).clamp(0.0, 1.0);
        let base = egui::lerp(dim..=1.0, e);
        let alpha = egui::lerp(base..=base.max(0.72), sharp) * edge;
        let blur = (1.0 - e) * (i as f32 - a_idx).abs().min(4.0) * 0.55 * (1.0 - sharp);
        let x = area.left() + pad_x;
        let w = gal.as_ref().map_or(size * 1.4, |g| g.size().x);
        let row = Rect::from_min_size(pos2(x, top), vec2(w, h)).expand2(vec2(14.0, size * 0.22));
        let resp = ui.interact(row.intersect(area), lid.with(("hit", i)), if lock.is_none() { Sense::click() } else { Sense::hover() });
        let hot = lock.is_none() && resp.hovered();
        let hv = motion::anim(&ctx, resp.id, hot, motion::FAST, motion::FAST * motion::OUT);
        if hv > 0.0 {
            painter.rect_filled(row, 12.0, text.gamma_multiply(0.07 * hv * edge));
        }
        let what = if line.text.is_empty() { "Instrumental break" } else { line.text.as_str() };
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, lock.is_none(), sung, what));
        if lock.is_none() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            control(&ctx, cx, Op::Seek(line.at_ms));
        }
        match gal {
            Some(gal) => paint_line(&painter, pos2(x, top), gal, text, alpha, blur, if rc { e } else { 0.0 }),
            None => {
                // A break: the dots fill up towards the next line while it is the sung one.
                let fill = sung.then(|| {
                    let end = lines.get(i + 1).map_or(p.duration_ms, |n| n.at_ms);
                    if p.playing {
                        ctx.request_repaint_after(Duration::from_millis(50));
                    }
                    (pos.saturating_sub(line.at_ms)) as f32 / end.saturating_sub(line.at_ms).max(1) as f32
                });
                dots(&painter, pos2(x, top + h / 2.0), size, if rc { super::chip::GLOW } else { text }, dim * edge, edge, fill);
            }
        }
    }
    // The next line starts: one frame then.
    if p.playing
        && let Some(next) = lines.get(active.map_or(0, |a| a + 1))
    {
        ctx.request_repaint_after(Duration::from_millis(next.at_ms.saturating_sub(pos) + 5));
    }
    source(ui, cx, full, pad_x);
}

/// The lines' face: bold, the wide place face in the Rustcord design.
fn face() -> egui::FontFamily {
    if crate::theme::is_rustcord() { crate::theme::place_family() } else { crate::theme::bold_family() }
}

/// `g` at `pos` in `color` x `alpha`; out of focus (`blur` px), drawn once in the middle and
/// around a ring of that radius (a cheap blur: each copy is faint, together they make `alpha`).
/// `glow` (Rustcord, the sung line): a soft light of the lens's colour around it, two faint rings.
fn paint_line(painter: &egui::Painter, pos: Pos2, g: &Arc<Galley>, color: Color32, alpha: f32, blur: f32, glow: f32) {
    if glow > 0.0 {
        for (r, a) in [(3.0, 0.05), (7.0, 0.025)] {
            for k in 0..8 {
                let turn = k as f32 * std::f32::consts::TAU / 8.0;
                painter.add(TextShape::new(pos + vec2(turn.cos(), turn.sin()) * r, g.clone(), super::chip::GLOW).with_opacity_factor(alpha * a * glow));
            }
        }
    }
    if blur < 0.35 {
        painter.add(TextShape::new(pos, g.clone(), color).with_opacity_factor(alpha));
        return;
    }
    painter.add(TextShape::new(pos, g.clone(), color).with_opacity_factor(alpha * 0.36));
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        painter.add(TextShape::new(pos + vec2(a.cos(), a.sin()) * blur, g.clone(), color).with_opacity_factor(alpha * 0.08));
    }
}

/// Three dots from `left_mid`: dim, or lit one after another as `fill` goes 0 -> 1.
fn dots(painter: &egui::Painter, left_mid: Pos2, size: f32, color: Color32, dim: f32, bright: f32, fill: Option<f32>) {
    let (r, step) = (size * 0.14, size * 0.5);
    for k in 0..3 {
        let lit = fill.map_or(0.0, |q| (q * 3.0 - k as f32).clamp(0.0, 1.0));
        painter.circle_filled(left_mid + vec2(r + k as f32 * step, 0.0), r * (1.0 + 0.15 * lit), color.gamma_multiply(egui::lerp(dim..=bright, lit)));
    }
}

/// "Lyrics from LRCLIB" under the lines.
fn source(ui: &egui::Ui, cx: &UiCx<'_>, area: Rect, pad_x: f32) {
    let muted = cx.theme.colors.text_muted.to_color32();
    ui.painter().text(pos2(area.left() + pad_x, area.bottom() - 16.0), egui::Align2::LEFT_BOTTOM, "Lyrics from LRCLIB", FontId::proportional((cx.theme.font.size - 3.0).max(10.0)), muted);
}

/// Lyrics without times: still, sharp lines that the wheel scrolls.
fn plain(ui: &mut egui::Ui, cx: &mut UiCx<'_>, full: Rect, lines: &[String]) {
    let ctx = ui.ctx().clone();
    let area = full.with_max_y(full.bottom() - FOOT_H);
    let text = cx.theme.colors.text.to_color32();
    let size = (area.width() * 0.035).clamp(18.0, 26.0);
    let font = FontId::new(size, face());
    let pad_x = (area.width() * 0.07).clamp(24.0, 64.0);
    let wrap = (area.width() - 2.0 * pad_x).clamp(120.0, 720.0);
    let galleys: Vec<Arc<Galley>> = lines.iter().map(|l| ui.painter().layout(l.clone(), font.clone(), Color32::PLACEHOLDER, wrap)).collect();
    let content_h: f32 = galleys.iter().map(|g| g.size().y.max(size * 0.6) + size * 0.45).sum();
    let hid = egui::Id::unique("rc_lyrics_plain");
    let mut m = ctx.data(|d| d.get_temp::<f32>(hid)).unwrap_or(0.0);
    if ui.rect_contains_pointer(area) {
        m -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    m = m.clamp(0.0, (content_h - area.height() + 112.0).max(0.0));
    ctx.data_mut(|d| d.insert_temp(hid, m));
    let painter = ui.painter_at(area);
    // The first line starts below the top fade.
    let mut y = area.top() + 56.0 - m;
    for g in galleys {
        let h = g.size().y.max(size * 0.6);
        let edge = ((y + h * 0.5 - area.top()) / 56.0).min((area.bottom() - y - h * 0.5) / 56.0).clamp(0.0, 1.0);
        if edge > 0.0 {
            painter.add(TextShape::new(pos2(area.left() + pad_x, y), g, text).with_opacity_factor(0.92 * edge));
        }
        y += h + size * 0.45;
    }
    source(ui, cx, full, pad_x);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_under_the_sung_one_follow_a_stagger_later() {
        let g = Glide { active: Some(4), from: 0.0, at: 10.0, song: 0 };
        let at = |i, t| focus_at(&g, 100.0, i, t, GLIDE, motion::STAGGER);
        assert_eq!(at(4, 10.0), 0.0, "it starts where it was");
        assert!(at(4, 10.2) > at(6, 10.2) && at(6, 10.2) > at(9, 10.2), "lower lines lag");
        assert_eq!(at(2, 10.2), at(4, 10.2), "lines above move with the sung one");
        assert_eq!(at(30, 10.2), at(4 + motion::STAGGER_MAX, 10.2), "the stagger stops growing");
        assert_eq!((at(4, 11.0), at(30, 11.0)), (100.0, 100.0), "all settle");
        assert_eq!(focus_at(&g, 100.0, 9, 10.0, 0.0, 0.0), 100.0, "reduced motion: at once");
    }
}
