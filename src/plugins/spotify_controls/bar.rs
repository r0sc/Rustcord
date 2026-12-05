//! The player bar above the user panel: the cover with the title and artists (a click opens the
//! song in Spotify), the sung line once the song's synced lyrics are in (a click shows the lyrics
//! tab), the seek bar with the position and length (click or drag to seek), and the
//! controls: shuffle, previous, play / pause, next, repeat, lyrics and volume. Discord design: the
//! top section of the user panel, over a hairline; Rustcord design: the user chip's top section
//! (`chip.rs`). It opens over BASE when Spotify starts and closes over half that.

use super::{chip, control, cover, found, locked, lrc, lyrics, player};
use crate::now_playing::spotify::player::{Op, Player, Repeat, Source};
use crate::ui::icons::{self, Icon};
use crate::ui::{UiCx, motion, one_line, semibold};
use egui::{Color32, CornerRadius, FontId, Rect, Response, Role, Sense, Stroke, Vec2, WidgetInfo, pos2, vec2};
use std::time::{Duration, Instant};

const COVER: f32 = 40.0;
const SEEK_H: f32 = 18.0;
const BTN: f32 = 32.0;
const PAD: f32 = 8.0;
/// The sung line's row under the cover row, with its room (Discord design).
const LINE_H: f32 = 22.0;

fn rc() -> bool {
    crate::theme::is_rustcord()
}

/// The bar: padding, the cover row, the sung line's row (`line` of it open), 8, the seek row, 4, the
/// buttons, padding less 2 (Discord); the chip's section (Rustcord).
fn bar_h(line: f32) -> f32 {
    if rc() { chip::H + chip::LINE_H * line } else { 2.0 * PAD + COVER + LINE_H * line + 8.0 + SEEK_H + 4.0 + BTN - 2.0 }
}

/// How far the sung line's row is open: it opens over BASE once the song's synced lyrics are in
/// (LRCLIB is asked once per song, as by the lyrics tab) and stays while the next song's load.
fn line_open(ctx: &egui::Context, p: Option<&Player>) -> f32 {
    let id = egui::Id::unique("rc_spotify_line_row");
    let on = p.is_some_and(|p| match found(ctx, p) {
        lrc::Found::Ready(l) => matches!(*l, lrc::Lyrics::Synced(_)),
        lrc::Found::Loading => ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false),
        lrc::Found::Failed(_) => false,
    });
    ctx.data_mut(|d| d.insert_temp(id, on));
    motion::anim(ctx, id.with("open"), on, motion::BASE, motion::BASE * motion::OUT)
}

/// The sung line now: its index and text ("" before the first line and in a break), and in how many
/// ms the next one starts. None until the song's synced lyrics are in.
fn sung(ctx: &egui::Context, p: &Player, now: Instant) -> Option<(Option<usize>, String, Option<u64>)> {
    let lrc::Found::Ready(l) = found(ctx, p) else { return None };
    let lrc::Lyrics::Synced(lines) = &*l else { return None };
    let pos = p.position(now);
    let i = lrc::line_at(lines, pos);
    let next = lines.get(i.map_or(0, |i| i + 1)).map(|n| n.at_ms.saturating_sub(pos));
    Some((i, i.map(|i| lines[i].text.clone()).unwrap_or_default(), next))
}

/// The sung line's row at `row` (`open` of it shown): a lit `Mic` and the line, rising in 6 px over
/// BASE when it changes; three dots in a break. A click brings the lyrics tab to the front.
pub(super) fn line_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, look: &Look, row: Rect, p: &Player, open: f32, font: FontId) {
    let ctx = ui.ctx().clone();
    let now = crate::config::clock_now();
    let Some((i, text, next)) = sung(&ctx, p, now).filter(|_| open > 0.0) else { return };
    if p.playing
        && let Some(ms) = next
    {
        ctx.request_repaint_after(Duration::from_millis(ms + 5));
    }
    let resp = ui.interact(row, ui.make_persistent_id("rc_spotify_line"), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    // The change: (index, text, since) of the line shown.
    let id = resp.id.with("since");
    let t = ctx.input(|inp| inp.time);
    let since = match ctx.data(|d| d.get_temp::<(Option<usize>, String, f64)>(id)) {
        Some((j, s, at)) if j == i && s == text => at,
        _ => {
            ctx.data_mut(|d| d.insert_temp(id, (i, text.clone(), t)));
            t
        }
    };
    let dur = motion::secs(&ctx, motion::BASE);
    let k = if dur > 0.0 { motion::ease((((t - since) as f32) / dur).clamp(0.0, 1.0)) } else { 1.0 };
    if k < 1.0 {
        ctx.request_repaint();
    }
    let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
    if hot {
        painter.rect_filled(row, look.radius, look.hover.gamma_multiply(open));
    }
    let icon = Rect::from_center_size(pos2(row.left() + 6.0 + 7.0, row.center().y), Vec2::splat(14.0));
    icons::paint(&painter, Icon::Mic, icon, look.accent.gamma_multiply(open), Color32::TRANSPARENT);
    let left = icon.right() + 8.0;
    let rise = vec2(0.0, 6.0 * (1.0 - k));
    let a = open * k;
    if text.is_empty() {
        for n in 0..3 {
            painter.circle_filled(pos2(left + 2.0 + n as f32 * 7.0, row.center().y) + rise, 1.75, look.muted.gamma_multiply(a));
        }
    } else {
        let color = if hot { look.text } else { look.text.gamma_multiply(0.86) };
        let g = one_line(ui, text.as_str(), font, color, (row.right() - 6.0 - left).max(0.0));
        painter.galley(pos2(left, row.center().y - g.size().y / 2.0) + rise, g, color.gamma_multiply(a));
    }
    let what = if text.is_empty() { "Instrumental break. Show lyrics".to_owned() } else { format!("{text}. Show lyrics") };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &what));
    if resp.on_hover_text("Show lyrics").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        lyrics::front(&ctx, cx);
    }
}

/// Under the bar: the hairline (Discord); the section's rule is inside it (Rustcord).
fn below() -> f32 {
    if rc() { 0.0 } else { 1.0 }
}

/// What the bar takes above the panel now, eased open over BASE and closed over BASE x OUT.
pub fn reserve(ctx: &egui::Context) -> f32 {
    let t = motion::anim(ctx, egui::Id::unique("rc_spotify_bar"), super::shown(), motion::BASE, motion::BASE * motion::OUT);
    (bar_h(line_open(ctx, player().0.as_ref())) + below()) * t
}

/// The bar in the top `rect` of the panel's area (`reserve` high), laid out at its full size
/// against its bottom and clipped, so the panel's rising top edge reveals it. While it closes it
/// shows the last song and takes no clicks.
pub fn bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect) {
    if rect.height() < 0.5 {
        return;
    }
    let ctx = ui.ctx().clone();
    let last = egui::Id::unique("rc_spotify_last");
    let (live, premium) = player();
    let p = match live.clone() {
        Some(p) => {
            ctx.data_mut(|d| d.insert_temp(last, p.clone()));
            p
        }
        None => match ctx.data(|d| d.get_temp::<Player>(last)) {
            Some(p) => p,
            None => return,
        },
    };
    let line = line_open(&ctx, live.as_ref());
    let full = bar_h(line) + below();
    let body = Rect::from_min_size(pos2(rect.left(), rect.bottom() - full), vec2(rect.width(), bar_h(line)));
    if p.playing {
        // The clock and the bar move once a second.
        let pos = p.position(crate::config::clock_now());
        ctx.request_repaint_after(Duration::from_millis(1000 - pos % 1000 + 5));
    }
    ui.scope(|ui| {
        // Rustcord: the lens's light may reach past the section's foot into the chip.
        let clip = if rc() { rect.with_max_y(rect.bottom() + 32.0) } else { rect };
        ui.set_clip_rect(ui.clip_rect().intersect(clip));
        ui.multiply_opacity((rect.height() / full).min(1.0));
        if live.is_none() {
            ui.disable();
        }
        if rc() {
            ui.painter().hline(body.left() + 16.0..=body.right() - 16.0, body.bottom() - 0.5, Stroke::new(1.0, Color32::from_white_alpha(20)));
            chip::draw(ui, cx, body, &p, premium, line);
        } else {
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, cx.theme.tokens().rule));
            draw(ui, cx, body.shrink(PAD), &p, premium, line);
        }
    });
}

/// `m:ss`, or `h:mm:ss` from an hour on.
pub(super) fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The colours of the bar's parts (the lyrics view's buttons too).
pub(super) struct Look {
    pub(super) text: Color32,
    pub(super) muted: Color32,
    pub(super) accent: Color32,
    hover: Color32,
    radius: CornerRadius,
}

pub(super) fn look(cx: &UiCx<'_>) -> Look {
    let c = &cx.theme.colors;
    Look {
        text: c.text.to_color32(),
        muted: c.text_muted.to_color32(),
        accent: if rc() { chip::GLOW } else { cx.theme.tokens().accent_ink },
        hover: crate::ui::sidebar::pill_fill(c).blend(c.text.to_color32().gamma_multiply(0.06)),
        radius: CornerRadius::from(cx.theme.layout.corner_radius.clamp(0.0, 16.0)),
    }
}

fn draw(ui: &mut egui::Ui, cx: &mut UiCx<'_>, inner: Rect, p: &Player, premium: Option<bool>, line: f32) {
    let ctx = ui.ctx().clone();
    let look = look(cx);
    let size = cx.theme.font.size;
    let now = crate::config::clock_now();
    let lock = locked(premium);

    // The cover, the title over the artists; all of it opens the song.
    let art = Rect::from_min_size(inner.min, Vec2::splat(COVER));
    let chip = 6;
    match cover(&ctx, cx, p.cover.as_deref(), 80) {
        Some(tex) => {
            egui::Image::from_texture(egui::load::SizedTexture::new(tex, Vec2::splat(COVER))).corner_radius(chip).paint_at(ui, art);
        }
        None => {
            let fill = cx.theme.colors.code_background.to_color32();
            ui.painter().rect_filled(art, chip, fill);
            icons::paint(ui.painter(), Icon::Listening, Rect::from_center_size(art.center(), Vec2::splat(20.0)), look.muted, fill);
        }
    }
    let left = art.right() + 10.0;
    let max_w = inner.right() - left;
    let link = ui.interact(Rect::from_min_max(art.min, pos2(inner.right(), art.bottom())), ui.make_persistent_id("rc_spotify_song"), if p.url().is_some() { Sense::click() } else { Sense::hover() });
    let hot = link.hovered() && p.url().is_some();
    let title = one_line(ui, p.title.as_str(), semibold(size - 1.0), look.text, max_w);
    let artist = one_line(ui, p.artist_line(), FontId::proportional(size - 3.0), look.muted, max_w);
    let (title_w, title_h) = (title.size().x, title.size().y);
    let top = art.center().y - (title_h + artist.size().y) / 2.0;
    ui.painter().galley(pos2(left, top), title, look.text);
    if hot {
        ui.painter().hline(left..=left + title_w, top + title_h - 2.0, Stroke::new(1.0, look.text));
    }
    ui.painter().galley(pos2(left, top + title_h), artist, look.muted);
    let what = format!("{} by {}", p.title, p.artist_line());
    link.widget_info(|| WidgetInfo::labeled(Role::Link, true, &what));
    if let Some(url) = p.url() {
        if link.on_hover_text("Open in Spotify").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    } else if p.source != Source::Spotify {
        link.on_hover_text("Playing in Apple Music");
    }

    let row = Rect::from_min_size(pos2(inner.left() - 4.0, art.bottom() + 4.0), vec2(inner.width() + 8.0, LINE_H - 2.0));
    line_row(ui, cx, &look, row, p, line, FontId::proportional(size - 3.0));
    let below = art.bottom() + LINE_H * line;

    seek(ui, cx, &look, Rect::from_min_size(pos2(inner.left(), below + 8.0), vec2(inner.width(), SEEK_H)), p, lock.or(p.refuses(&Op::Seek(0))), now);

    // The controls: five from the left, lyrics and volume at the right.
    let row = Rect::from_min_size(pos2(inner.left() - 4.0, below + 8.0 + SEEK_H + 4.0), vec2(inner.width() + 8.0, BTN));
    let at = |i: f32| Rect::from_min_size(pos2(row.left() + i * (BTN + 2.0), row.top()), Vec2::splat(BTN));
    // Each button is off while Premium is missing or the app behind the song refuses it.
    let off = |op: Op| lock.or(p.refuses(&op));
    let l = off(Op::Shuffle(true));
    if button(ui, &look, at(0.0), "rc_spotify_shuffle", Icon::Shuffle, l.unwrap_or(if p.shuffle { "Disable shuffle" } else { "Enable shuffle" }), l.is_none(), Some(p.shuffle)).clicked() {
        control(&ctx, cx, Op::Shuffle(!p.shuffle));
    }
    let l = off(Op::Previous);
    if button(ui, &look, at(1.0), "rc_spotify_previous", Icon::Previous, l.unwrap_or("Previous"), l.is_none(), None).clicked() {
        control(&ctx, cx, p.previous(now));
    }
    if play_button(ui, &look, at(2.0), p.playing, lock).clicked() {
        control(&ctx, cx, if p.playing { Op::Pause } else { Op::Play });
    }
    let l = off(Op::Next);
    if button(ui, &look, at(3.0), "rc_spotify_next", Icon::Next, l.unwrap_or("Next"), l.is_none(), None).clicked() {
        control(&ctx, cx, Op::Next);
    }
    let (icon, what) = match p.repeat {
        Repeat::Off => (Icon::Repeat, "Enable repeat"),
        Repeat::Context => (Icon::Repeat, "Enable repeat one"),
        Repeat::Track => (Icon::RepeatOne, "Disable repeat"),
    };
    let l = off(Op::Repeat(p.repeat.next()));
    if button(ui, &look, at(4.0), "rc_spotify_repeat", icon, l.unwrap_or(what), l.is_none(), Some(p.repeat != Repeat::Off)).clicked() {
        control(&ctx, cx, Op::Repeat(p.repeat.next()));
    }
    let right = |i: f32| Rect::from_min_size(pos2(row.right() - (i + 1.0) * BTN - i * 2.0, row.top()), Vec2::splat(BTN));
    let open = lyrics::shown(cx);
    if button(ui, &look, right(1.0), "rc_spotify_lyrics", Icon::Mic, if open { "Hide lyrics" } else { "Lyrics" }, true, Some(open)).clicked() {
        lyrics::toggle(&ctx, cx);
    }
    // Volume only where the device has one and there is room beside the five.
    if let Some(v) = p.volume.filter(|_| right(0.0).left() >= at(5.0).left() + BTN) {
        volume(ui, cx, &look, right(0.0), v, lock);
    }
}

/// The seek bar: the position left, the length right. Hover shows the knob, a click or a drag
/// seeks (on release); the time follows the drag.
fn seek(ui: &mut egui::Ui, cx: &UiCx<'_>, look: &Look, row: Rect, p: &Player, lock: Option<&str>, now: Instant) {
    let ctx = ui.ctx().clone();
    let small = FontId::proportional((cx.theme.font.size - 4.0).max(10.0));
    let label_w = ui.painter().layout_no_wrap(clock(p.duration_ms.max(600_000)), small.clone(), look.muted).size().x;
    let track = Rect::from_min_max(pos2(row.left() + label_w + 8.0, row.center().y - 2.0), pos2(row.right() - label_w - 8.0, row.center().y + 2.0));
    let (frac, hot, id) = seek_input(ui, cx, track, track.expand2(vec2(6.0, 7.0)), p, lock, now);
    let dur = p.duration_ms.max(1) as f32;
    let knob = motion::anim(&ctx, id, hot, motion::FAST, motion::FAST * motion::OUT);
    let painter = ui.painter();
    painter.rect_filled(track, 2.0, look.text.gamma_multiply(0.2));
    let x = track.left() + track.width() * frac;
    painter.rect_filled(track.with_max_x(x), 2.0, if hot { look.accent } else { look.text.gamma_multiply(0.9) });
    if knob > 0.0 {
        painter.circle_filled(pos2(x, track.center().y), 6.0 * knob, look.text);
    }
    let shown = (frac * dur) as u64;
    painter.text(pos2(track.left() - 8.0, row.center().y), egui::Align2::RIGHT_CENTER, clock(shown), small.clone(), look.muted);
    painter.text(pos2(track.right() + 8.0, row.center().y), egui::Align2::LEFT_CENTER, clock(p.duration_ms), small, look.muted);
}

/// The seek bar's input over `track` (`hit` catches it): a click or a drag seeks when it ends, the shown
/// position follows the press. The fraction shown, whether it is hot, the response's id.
pub(super) fn seek_input(ui: &mut egui::Ui, cx: &UiCx<'_>, track: Rect, hit: Rect, p: &Player, lock: Option<&str>, now: Instant) -> (f32, bool, egui::Id) {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(hit, ui.make_persistent_id("rc_spotify_seek"), if lock.is_none() { Sense::click_and_drag() } else { Sense::hover() });
    let held = resp.is_pointer_button_down_on() || resp.dragged();
    // Where the press or drag is (None without one): the bar and the time follow it.
    let frac_at = |x: f32| ((x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
    let pointer = resp.interact_pointer_pos().map(|p| frac_at(p.x));
    let dur = p.duration_ms.max(1) as f32;
    let frac = pointer.unwrap_or(p.position(now) as f32 / dur);
    if (resp.clicked() || resp.drag_stopped())
        && let Some(f) = pointer
    {
        control(&ctx, cx, Op::Seek((f * dur) as u64));
    }
    let hot = lock.is_none() && (resp.hovered() || held);
    let label = format!("{} of {}", clock((frac * dur) as u64), clock(p.duration_ms));
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, lock.is_none(), &label));
    let id = resp.id;
    if let Some(why) = lock {
        resp.on_hover_text(why);
    }
    (frac, hot, id)
}

/// An icon button; `toggled` = Some(on) for shuffle, repeat and lyrics (lit in the accent with a dot).
#[allow(clippy::too_many_arguments)]
pub(super) fn button(ui: &mut egui::Ui, look: &Look, rect: Rect, id: &str, icon: Icon, tip: &str, enabled: bool, toggled: Option<bool>) -> Response {
    let resp = ui.interact(rect, ui.make_persistent_id(id), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && (resp.hovered() || resp.has_focus());
    let drawn = if enabled { motion::pressed(&resp, rect) } else { rect };
    if hot {
        ui.painter().rect_filled(drawn, look.radius, look.hover);
    }
    let lit = toggled == Some(true);
    let color = if !enabled {
        look.muted.gamma_multiply(0.4)
    } else if lit {
        look.accent
    } else if hot {
        look.text
    } else {
        look.muted
    };
    icons::paint(ui.painter(), icon, drawn.shrink(7.0), color, Color32::TRANSPARENT);
    if lit {
        ui.painter().circle_filled(pos2(drawn.center().x, drawn.bottom() - 2.5), 1.5, color);
    }
    resp.widget_info(|| match toggled {
        Some(on) => WidgetInfo::selected(Role::Button, enabled, on, tip),
        None => WidgetInfo::labeled(Role::Button, enabled, tip),
    });
    let cursor = if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default };
    resp.on_hover_text(tip).on_hover_cursor(cursor)
}

/// Play / Pause: a disc in the text colour with the icon cut in the bar's dark.
fn play_button(ui: &mut egui::Ui, look: &Look, rect: Rect, playing: bool, lock: Option<&str>) -> Response {
    let tip = lock.unwrap_or(if playing { "Pause" } else { "Play" });
    let on = lock.is_none();
    let resp = ui.interact(rect, ui.make_persistent_id("rc_spotify_play"), if on { Sense::click() } else { Sense::hover() });
    let grow = if on && (resp.hovered() || resp.has_focus()) { 1.0 } else { 0.0 };
    let drawn = if on { motion::pressed(&resp, rect) } else { rect };
    let disc = if on { look.text } else { look.muted.gamma_multiply(0.4) };
    let ink = Color32::from_gray(if look.text.r() > 128 { 18 } else { 245 });
    ui.painter().circle_filled(drawn.center(), drawn.width() / 2.0 - 1.0 + grow, disc);
    let icon = if playing { Icon::Pause } else { Icon::Play };
    icons::paint(ui.painter(), icon, Rect::from_center_size(drawn.center() + vec2(if playing { 0.0 } else { 0.75 }, 0.0), Vec2::splat(16.0)), ink, disc);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, tip));
    resp.on_hover_text(tip).on_hover_cursor(if on { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
}

/// The speaker: a click opens a slider; a drag shows at once and is sent when it ends.
pub(super) fn volume(ui: &mut egui::Ui, cx: &UiCx<'_>, look: &Look, rect: Rect, v: u8, lock: Option<&str>) {
    let icon = if v == 0 { Icon::VoiceOff } else { Icon::Voice };
    let resp = button(ui, look, rect, "rc_spotify_volume", icon, lock.unwrap_or("Volume"), lock.is_none(), None);
    if lock.is_some() {
        return;
    }
    let ctx = ui.ctx().clone();
    egui::Popup::menu(&resp).align(egui::RectAlign::TOP_END).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let mut value = v;
        ui.spacing_mut().slider_width = 140.0;
        let r = ui.add(egui::Slider::new(&mut value, 0..=100).suffix(" %"));
        if r.changed() {
            crate::now_playing::spotify::player::apply(&Op::Volume(value));
        }
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            control(&ctx, cx, Op::Volume(value));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_clock_reads_like_spotifys() {
        assert_eq!(super::clock(0), "0:00");
        assert_eq!(super::clock(61_999), "1:01");
        assert_eq!(super::clock(3_725_000), "1:02:05");
    }
}
