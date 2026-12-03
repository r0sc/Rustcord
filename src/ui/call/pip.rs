//! Picture-in-picture: leaving the call view while a person's video or a watched stream was on keeps
//! it as a small view over the app. It reuses the video the call view already paints (`paint_video`:
//! the same frame slots and textures, no new capture, no new subscription) and is an in-window egui
//! Area: dragged by its picture, kept inside the window, a click returns to the call, the x closes it
//! until the call view is opened again. It repaints only when a new frame arrives; at rest it costs
//! no frames. Test hook: `RUSTCORD_CALL_DEMO=people,video,pip` (with `RUSTCORD_OPEN=voice:<id>,channel:<text id>`).

use super::{paint_video, paint_video_plain, FG};
use crate::model::Id;
use crate::ui::{icons, messages, motion, UiCx};
use crate::voice::video::stream::parse_stream_key;
use crate::voice::video::VideoKey;
use egui::{pos2, vec2, Color32, CursorIcon, FontId, LayerId, Order, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Vec2, WidgetInfo};
use std::collections::HashSet;

const SIZE: Vec2 = vec2(256.0, 144.0);
/// Distance kept from the window's edges, and the top below the title bar.
const MARGIN: f32 = 8.0;
const TOP: f32 = 48.0;
/// The default spot: the bottom right, above the composer.
const HOME: Vec2 = vec2(16.0, 88.0);
const CLOSE: f32 = 24.0;

#[derive(Default)]
pub(super) struct Pip {
    /// The video shown: the one the call view showed last (a stream before a camera).
    key: Option<VideoKey>,
    /// The x was clicked: hidden until the call view is open again.
    closed: bool,
    /// Where it was dragged to.
    pos: Option<Pos2>,
    /// While dragged: where the pointer holds it.
    grab: Option<Vec2>,
    /// The x was clicked on my own stream's view: hidden until I stream again.
    closed_share: Option<VideoKey>,
}

impl Pip {
    /// The stream key it keeps watched while the call view is closed (not after the x).
    pub(super) fn stream(&self) -> Option<&str> {
        match &self.key {
            Some(VideoKey::Stream(k)) if !self.closed => Some(k),
            _ => None,
        }
    }

    /// Once per frame from `sync`. `want`: the videos painted in the last pass; with the call view open
    /// the one to keep is chosen from them, with it closed the choice stays while its source lives.
    pub(super) fn track(&mut self, open: bool, in_call: bool, want: &HashSet<VideoKey>, focus: Option<&VideoKey>, me: Option<Id>, alive: impl Fn(&VideoKey) -> bool) {
        if !in_call {
            *self = Pip { pos: self.pos, ..Pip::default() };
        } else if open {
            self.closed = false;
            self.closed_share = None;
            self.key = pick(focus, self.key.as_ref(), want, |k| mine(k, me));
        } else if self.key.as_ref().is_some_and(|k| !alive(k)) {
            self.key = None;
        }
    }

    #[cfg(test)]
    pub(super) fn key(&self) -> Option<&VideoKey> {
        self.key.as_ref()
    }

    /// Test hook: the view shows `key` as if the call view had shown it.
    pub(super) fn demo(&mut self, key: VideoKey) {
        self.key = Some(key);
    }
}

/// My own camera and share preview are never kept: a view of myself would be no reason to leave.
fn mine(key: &VideoKey, me: Option<Id>) -> bool {
    match key {
        VideoKey::User(u) => Some(*u) == me,
        VideoKey::Stream(k) => parse_stream_key(k).is_some_and(|(_, _, owner)| Some(owner) == me),
        VideoKey::Media(_) => true,
    }
}

/// The expanded tile's video, else the current choice while it is still painted, else a stream, else a camera (the same one every pass).
fn pick(focus: Option<&VideoKey>, current: Option<&VideoKey>, want: &HashSet<VideoKey>, mine: impl Fn(&VideoKey) -> bool) -> Option<VideoKey> {
    let ok = |k: &&VideoKey| want.contains(*k) && !mine(k);
    if let Some(k) = focus.filter(ok).or(current.filter(ok)) {
        return Some(k.clone());
    }
    let mut keys: Vec<&VideoKey> = want.iter().filter(|k| !mine(k)).collect();
    keys.sort_by_key(|k| (!matches!(k, VideoKey::Stream(_)), format!("{k:?}")));
    keys.first().map(|&k| k.clone())
}

/// One of the two buttons of my own stream's view, right to left along its bottom edge.
fn own_pill(rect: Rect, i: usize) -> Rect {
    let (w, h) = ([64.0, 98.0][i], 22.0);
    let right = rect.right() - 8.0 - if i == 0 { 98.0 + 4.0 } else { 0.0 };
    Rect::from_min_size(pos2(right - w, rect.bottom() - 8.0 - h), vec2(w, h))
}

/// `pos` kept inside `window` (below the title bar).
fn clamp(pos: Pos2, window: Rect) -> Pos2 {
    let max = (window.right_bottom() - SIZE - Vec2::splat(MARGIN)).max(pos2(window.left() + MARGIN, window.top() + TOP));
    pos2(pos.x.clamp(window.left() + MARGIN, max.x), pos.y.clamp(window.top() + TOP, max.y))
}

/// How far a drag past the edge shows: it gives less and less, never more than `GIVE` px.
fn rubber(past: Vec2) -> Vec2 {
    const GIVE: f32 = 32.0;
    let f = |d: f32| d.signum() * GIVE * (1.0 - (-d.abs() / GIVE).exp());
    vec2(f(past.x), f(past.y))
}

/// Drawn every pass from `main_layout`; nothing unless I am in a call, the call view is not open and a
/// video was kept, or I am streaming (then my own stream is shown, with Settings and Stop streaming on hover).
pub(in crate::ui) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(ch) = cx.state.voice.channel_id else { return };
    let ui_state = &cx.view.call_ui;
    let away = !super::is_open(cx.state) && !ui_state.popout.on && ui_state.frames.is_some();
    let own_share = cx.state.voice.video.screen_share.clone().map(VideoKey::Stream);
    // Closing it hides it for this stream only: a new stream shows it again.
    let own = ui_state.pip.key.is_none() && own_share.is_some() && ui_state.pip.closed_share != own_share;
    let Some(key) = (if own { own_share.clone() } else { ui_state.pip.key.clone().filter(|_| !ui_state.pip.closed) }).filter(|_| away) else { return };
    let window = ctx.content_rect();
    let pip = &mut cx.view.call_ui.pip;
    // While held, the picture follows the pointer this very pass; past the window's edge it resists
    // (a rubber band) and springs back on release.
    let id = egui::Id::unique("rc_call_pip");
    let home = pip.pos.unwrap_or(window.right_bottom() - SIZE - HOME);
    let held_at = pip.grab.zip(ctx.pointer_latest_pos()).map(|(grab, p)| p - grab);
    let target = held_at.unwrap_or(home);
    let base = clamp(target, window);
    let over = rubber(target - base);
    if held_at.is_some() {
        motion::set_value(ctx, id.with("ox"), over.x);
        motion::set_value(ctx, id.with("oy"), over.y);
    }
    if held_at.is_some() || pip.pos.is_some() {
        pip.pos = Some(base);
    }
    let slack = if held_at.is_some() { over } else { vec2(motion::value(ctx, id.with("ox"), 0.0, motion::BASE), motion::value(ctx, id.with("oy"), 0.0, motion::BASE)) };
    let pos = base + slack;
    let owner = if own { cx.state.me.as_ref().map(|u| u.id) } else { match &key {
        VideoKey::Stream(k) => parse_stream_key(k).map(|(_, _, o)| o),
        VideoKey::User(u) => Some(*u),
        VideoKey::Media(_) => None,
    } };
    let name = if own { "You".to_owned() } else { owner.and_then(|o| cx.state.users.get(&o)).map_or_else(|| "Call".to_owned(), |u| u.display_name().to_owned()) };
    let stream = matches!(key, VideoKey::Stream(_));
    let pal = messages::Pal::new(cx.theme);
    let fade = motion::opened(ctx, LayerId::new(Order::Middle, id), motion::FAST);
    let (mut back, mut close, mut settings, mut stop) = (false, false, false, false);
    let mut held = None;
    egui::Area::new(id).order(Order::Middle).fixed_pos(pos).show(ctx, |ui| {
        ui.multiply_opacity(fade);
        let (rect, resp) = ui.allocate_exact_size(SIZE, Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Back to the call"));
        let x = Rect::from_min_size(pos2(rect.right() - CLOSE - 6.0, rect.top() + 6.0), Vec2::splat(CLOSE));
        let xr = ui.interact(x, id.with("close"), Sense::click());
        xr.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close the small video"));
        // My own stream: Settings and Stop streaming, bottom right, while the picture is hot.
        let (sr, tr) = (own_pill(rect, 0), own_pill(rect, 1));
        let (sresp, tresp) = if own { (Some(ui.interact(sr, id.with("settings"), Sense::click())), Some(ui.interact(tr, id.with("stop"), Sense::click()))) } else { (None, None) };
        let on = |r: &Option<egui::Response>| r.as_ref().is_some_and(|r| r.hovered() || r.has_focus());
        let hot = on(&sresp) || on(&tresp) || resp.hovered() || xr.hovered() || resp.has_focus() || xr.has_focus() || resp.dragged();
        // The dim and its controls fade in and out (FAST, eased; none with reduced motion).
        let k = motion::value(ctx, id.with("hot"), if hot { 1.0 } else { 0.0 }, motion::FAST);
        let p = ui.painter();
        p.rect_filled(rect, 8, Color32::BLACK);
        if own {
            paint_video(p, &mut cx.view.call_ui, &key, rect, true);
        } else {
            paint_video_plain(p, &mut cx.view.call_ui, &key, rect);
        }
        p.rect_stroke(rect, 8, Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
        // The name, bottom left, on a dark pill.
        let galley = p.layout_no_wrap(name.clone(), FontId::proportional(pal.meta()), FG);
        let pill = Rect::from_min_size(pos2(rect.left() + 8.0, rect.bottom() - 8.0 - galley.size().y - 8.0), galley.size() + vec2(16.0, 8.0));
        p.rect_filled(pill, 4, Color32::from_black_alpha(160));
        p.galley(pill.min + vec2(8.0, 4.0), galley, FG);
        if stream {
            let live = p.layout_no_wrap("Live".into(), FontId::proportional(pal.meta()), FG);
            let tag = Rect::from_min_size(pos2(rect.left() + 8.0, rect.top() + 8.0), live.size() + vec2(12.0, 6.0));
            p.rect_filled(tag, 4, crate::theme::Tokens::new(&cx.theme.colors).danger_fill);
            p.galley(tag.min + vec2(6.0, 3.0), live, FG);
        }
        if k > 0.0 {
            // Hover: the picture dims and says what a click does; the x appears.
            p.rect_filled(rect, 8, Color32::from_black_alpha(90).gamma_multiply(k));
            let say = p.layout_no_wrap("Back to call".into(), FontId::proportional(pal.ui()), FG.gamma_multiply(k));
            // On the same dark pill as the name, so the text reads over a light frame.
            let at = rect.center() - say.size() / 2.0 + vec2(10.0, 0.0);
            p.rect_filled(Rect::from_min_max(pos2(at.x - 34.0, at.y - 6.0), pos2(at.x + say.size().x + 10.0, at.y + say.size().y + 6.0)), 6, Color32::from_black_alpha(160).gamma_multiply(k));
            p.galley(at, say.clone(), FG.gamma_multiply(k));
            icons::paint(p, icons::Icon::Expand, Rect::from_center_size(rect.center() - vec2(say.size().x / 2.0 + 2.0, 0.0), Vec2::splat(18.0)), FG.gamma_multiply(k), Color32::TRANSPARENT);
            p.circle_filled(x.center(), CLOSE / 2.0, if xr.hovered() { Color32::from_black_alpha(220).gamma_multiply(k) } else { Color32::from_black_alpha(150).gamma_multiply(k) });
            icons::paint(p, icons::Icon::Close, Rect::from_center_size(x.center(), Vec2::splat(14.0)), FG.gamma_multiply(k), Color32::TRANSPARENT);
        }
        if let (Some(a), Some(b)) = (&sresp, &tresp) {
            for (r, rc, text) in [(a, sr, "Settings"), (b, tr, "Stop streaming")] {
                let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(pal.meta()), FG.gamma_multiply(k));
                ui.painter().rect_filled(rc, 4, Color32::from_black_alpha(if r.hovered() { 230 } else { 170 }).gamma_multiply(k));
                ui.painter().galley(rc.center() - g.size() / 2.0, g, FG.gamma_multiply(k));
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
                if r.has_focus() {
                    messages::focus_ring(ui, &pal, rc, 4.0);
                }
                r.clone().on_hover_cursor(CursorIcon::PointingHand);
            }
            settings = a.clicked();
            stop = b.clicked();
        }
        if resp.has_focus() {
            messages::focus_ring(ui, &pal, rect, 8.0);
        }
        if xr.has_focus() {
            messages::focus_ring(ui, &pal, x, CLOSE / 2.0);
        }
        resp.clone().on_hover_cursor(if resp.dragged() { CursorIcon::Grabbing } else { CursorIcon::PointingHand });
        xr.clone().on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Close");
        if resp.drag_started() {
            held = ctx.pointer_latest_pos().map(|p| Some(p - rect.min));
        } else if !resp.dragged() {
            held = Some(None);
        }
        close = xr.clicked();
        back = resp.clicked() && !close && !settings && !stop;
    });
    let pip = &mut cx.view.call_ui.pip;
    if let Some(h) = held {
        pip.grab = h;
    }
    if close {
        if own {
            pip.closed_share = own_share;
        } else {
            pip.closed = true;
        }
    } else if settings {
        crate::ui::screen_share::open_switch(cx);
    } else if stop {
        super::toggle_share(cx);
    } else if back {
        cx.state.select_channel(ch);
        cx.view.settings_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(keys: &[VideoKey]) -> HashSet<VideoKey> {
        keys.iter().cloned().collect()
    }

    #[test]
    fn a_stream_is_kept_before_a_camera_and_never_my_own() {
        let me = Some(Id(1));
        let stream = VideoKey::Stream("guild:5:6:7".into());
        let mine_share = VideoKey::Stream("guild:5:6:1".into());
        let want = set(&[VideoKey::User(Id(1)), VideoKey::User(Id(2)), mine_share, stream.clone()]);
        assert_eq!(pick(None, None, &want, |k| mine(k, me)), Some(stream.clone()));
        assert_eq!(pick(None, None, &set(&[VideoKey::User(Id(1)), VideoKey::User(Id(3)), VideoKey::User(Id(2))]), |k| mine(k, me)), Some(VideoKey::User(Id(2))));
        assert_eq!(pick(None, None, &set(&[VideoKey::User(Id(1))]), |k| mine(k, me)), None);
        // The choice stays while it is painted.
        assert_eq!(pick(None, Some(&VideoKey::User(Id(2))), &want, |k| mine(k, me)), Some(VideoKey::User(Id(2))));
        assert_eq!(pick(None, Some(&VideoKey::User(Id(9))), &want, |k| mine(k, me)), Some(stream));
    }

    #[test]
    fn the_choice_lives_with_the_call_and_its_source() {
        let mut p = Pip::default();
        let cam = VideoKey::User(Id(2));
        p.track(true, true, &set(std::slice::from_ref(&cam)), None, Some(Id(1)), |_| true);
        assert_eq!(p.key(), Some(&cam));
        p.closed = true;
        p.track(false, true, &set(&[]), None, Some(Id(1)), |_| true);
        assert_eq!(p.key(), Some(&cam), "kept while the call view is closed");
        assert!(p.closed);
        let st = VideoKey::Stream("guild:5:6:7".into());
        p.demo(st.clone());
        assert_eq!(p.stream(), None, "after the x the stream is no longer watched");
        p.closed = false;
        assert_eq!(p.stream(), Some("guild:5:6:7"));
        p.demo(cam.clone());
        p.closed = true;
        p.track(true, true, &set(std::slice::from_ref(&cam)), None, Some(Id(1)), |_| true);
        assert!(!p.closed, "the call view opening brings it back");
        p.track(false, true, &set(&[]), None, Some(Id(1)), |_| false);
        assert_eq!(p.key(), None, "the camera went off");
        p.demo(cam);
        p.pos = Some(pos2(5.0, 5.0));
        p.track(false, false, &set(&[]), None, None, |_| true);
        assert_eq!((p.key(), p.pos), (None, Some(pos2(5.0, 5.0))), "the call ended; the spot is remembered");
    }


    #[test]
    fn the_expanded_tile_wins_and_a_drag_past_the_edge_resists() {
        let me = Some(Id(1));
        let stream = VideoKey::Stream("guild:5:6:7".into());
        let cam = VideoKey::User(Id(2));
        let want = set(&[cam.clone(), stream]);
        assert_eq!(pick(Some(&cam), None, &want, |k| mine(k, me)), Some(cam.clone()), "the focused camera over a stream");
        assert_eq!(pick(Some(&VideoKey::User(Id(1))), Some(&cam), &want, |k| mine(k, me)), Some(cam), "my own tile is never kept");
        assert_eq!(rubber(Vec2::ZERO), Vec2::ZERO);
        let (a, b) = (rubber(vec2(10.0, 0.0)).x, rubber(vec2(500.0, 0.0)).x);
        assert!(a > 0.0 && a < 10.0 && b > a && b <= 32.0, "{a} {b}");
        assert!(rubber(vec2(-500.0, 0.0)).x < 0.0);
    }
    #[test]
    fn it_stays_inside_the_window() {
        let w = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        assert_eq!(clamp(pos2(-50.0, -50.0), w), pos2(MARGIN, TOP));
        let p = clamp(pos2(5000.0, 5000.0), w);
        assert_eq!((p.x + SIZE.x + MARGIN, p.y + SIZE.y + MARGIN), (1280.0, 800.0));
        let tiny = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        assert_eq!(clamp(pos2(50.0, 50.0), tiny), pos2(MARGIN, TOP), "a window smaller than the view still has a position");
    }
}
