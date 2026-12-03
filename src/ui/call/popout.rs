//! Pop out: the call view in a second native window (an immediate egui viewport) with Stay on top and
//! Full screen. The window draws the very same `call::show` from the same state (the frame slots and
//! textures of the call view, no new capture, no new subscription); the main window meanwhile shows a
//! card with Pop in. Closing the window, Pop in or the end of the call brings it back. Position and
//! size are remembered in `Settings::call_window` (this device); Stay on top too, Full screen never.
//! The window repaints only with the root: on a new video frame, an event or input (a child window's
//! input asks for the parent's pass). Test hooks: `RUSTCORD_CALL_DEMO=popout` pops out at once (the
//! root shows the card), `popout-embedded` draws the window inside the root so a screenshot shows it.

use super::{BAR_H, BUTTON, FG, FG_MUTED, STAGE, TileKey, paint_video, stage_button};
use crate::config::CallWindow;
use crate::ui::icons::Icon;
use crate::ui::{UiCx, bold, messages};
use crate::voice::video::VideoKey;
use egui::{Context, Frame, Pos2, Rect, Sense, Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel, pos2, vec2};
use std::time::{Duration, Instant};

const SIZE: Vec2 = vec2(960.0, 600.0);
const MIN_SIZE: Vec2 = vec2(480.0, 320.0);
/// The own-stream preview in the window's corner.
const PREVIEW: Vec2 = vec2(192.0, 108.0);
/// A moved or resized window is written to disk this long after the last change.
const SAVE_AFTER: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct PopOut {
    pub(super) on: bool,
    /// While the window's own pass runs: `call::show` draws its buttons and leaves the chat out.
    pub(super) inside: bool,
    /// Constant for the window's life: a changed builder would move and resize the open window.
    builder: Option<ViewportBuilder>,
    /// Outer position and inner size at the last pass.
    last: Option<[f32; 4]>,
    /// A change not yet on disk.
    dirty: Option<Instant>,
    /// The title the window has now.
    title: String,
}

fn id() -> ViewportId {
    ViewportId::from_hash_of("rc_call_popout")
}

/// Size and position of a new window from the remembered ones. The size stays within the monitor; the
/// position is dropped when the window would sit where its title bar can't be reached.
fn place(saved: Option<[f32; 4]>, monitor: Option<Vec2>) -> (Vec2, Option<Pos2>) {
    let Some([x, y, w, h]) = saved.filter(|r| r.iter().all(|v| v.is_finite())) else { return (SIZE, None) };
    let cap = monitor.unwrap_or(vec2(7680.0, 4320.0));
    let size = vec2(w, h).max(MIN_SIZE).min(cap.max(MIN_SIZE));
    let reachable = (-8000.0..16000.0).contains(&x) && (-20.0..16000.0).contains(&y);
    (size, reachable.then(|| pos2(x, y)))
}

fn builder(title: &str, win: &CallWindow, monitor: Option<Vec2>) -> ViewportBuilder {
    let (size, pos) = place(win.rect, monitor);
    let mut b = ViewportBuilder::default().with_title(title).with_inner_size(size).with_min_inner_size(MIN_SIZE).with_window_level(if win.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
    if let Some(p) = pos {
        b = b.with_position(p);
    }
    b
}

/// Once per frame from `call::pip_view` (every `main_layout` pass): the window while popped out.
pub(in crate::ui) fn window(ctx: &Context, cx: &mut UiCx<'_>) {
    if cx.view.call_ui.popout.on && cx.state.voice.channel_id.is_none() {
        // The call ended: the window goes with it (not drawn, so egui drops it).
        end(cx);
    }
    if !cx.view.call_ui.popout.on {
        return;
    }
    let Some(ch) = cx.state.voice.channel_id else { return };
    if super::demo::wants_embedded() && !ctx.embed_viewports() {
        ctx.set_embed_viewports(true);
    }
    let monitor = ctx.input(|i| i.viewport().monitor_size);
    let title = format!("{} - Rustcord", cx.state.channel_name(ch));
    let build = cx.view.call_ui.popout.builder.get_or_insert_with(|| builder(&title, &cx.settings.call_window, monitor)).clone();
    cx.view.call_ui.popout.inside = true;
    let mut close = false;
    // A move to another voice channel renames the open window (the builder's title is only the first one).
    let retitle = cx.view.call_ui.popout.title != title;
    cx.view.call_ui.popout.title.clone_from(&title);
    ctx.show_viewport_immediate(id(), build, |ui, _| {
        let ctx = ui.ctx().clone();
        if retitle {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
        }
        close = ctx.input(|i| i.viewport().close_requested());
        egui::CentralPanel::default().frame(Frame::new().fill(STAGE)).show(ui, |ui| super::show(ui, cx, 0.0));
        let full = ctx.input(|i| i.viewport().fullscreen).unwrap_or(false);
        if full && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        note_geometry(&ctx, cx, full);
    });
    cx.view.call_ui.popout.inside = false;
    if close {
        end(cx);
    }
}

/// Remembers where the window is (not while it is full screen or minimized) and writes it a second after it stopped changing.
fn note_geometry(ctx: &Context, cx: &mut UiCx<'_>, full: bool) {
    let po = &mut cx.view.call_ui.popout;
    if !po.on {
        return;
    }
    let (outer, inner, min) = ctx.input(|i| {
        let v = i.viewport();
        (v.outer_rect, v.inner_rect, v.minimized.unwrap_or(false))
    });
    if let (Some(o), Some(n), false, false) = (outer, inner, full, min) {
        let now = [o.min.x, o.min.y, n.width(), n.height()];
        if po.last != Some(now) {
            // The first pass reports the window where it opened: that is no change.
            if po.last.is_some() {
                po.dirty = Some(Instant::now());
            }
            po.last = Some(now);
            cx.settings.call_window.rect = Some(now);
        }
    }
    if let Some(t) = po.dirty {
        if t.elapsed() >= SAVE_AFTER {
            po.dirty = None;
            save(cx);
        } else {
            ctx.request_repaint_after_for(SAVE_AFTER - t.elapsed(), ViewportId::ROOT);
        }
    }
}

fn save(cx: &mut UiCx<'_>) {
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}

/// Pop in, close, or the call ended: the window goes, its place is written down.
fn end(cx: &mut UiCx<'_>) {
    let po = &mut cx.view.call_ui.popout;
    let dirty = po.dirty.is_some();
    *po = PopOut::default();
    if dirty {
        save(cx);
    }
}

/// Where `call::show` is drawn in the main window: the call, or the card while it is popped out.
pub(in crate::ui) fn main_view(ui: &mut egui::Ui, cx: &mut UiCx<'_>, chat_w: f32) {
    if !cx.view.call_ui.popout.on {
        return super::show(ui, cx, chat_w);
    }
    let pal = messages::Pal::new(cx.theme);
    let fill = cx.theme.colors.background.to_color32();
    let mut back = false;
    // The call's text chat stays in this window beside the card (the pop-out has no room for it).
    let chat = cx.view.call_ui.chat;
    if chat && chat_w > 0.0 {
        let r = egui::Panel::right("call_chat").exact_size(chat_w).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(fill)).show(ui, |ui| messages::show(ui, cx)).response.rect;
        ui.painter().vline(r.left() + 0.5, r.y_range(), crate::ui::sidebar::line(&cx.theme.colors));
    } else if !chat {
        super::pickers::close_if_open(ui.ctx(), cx);
    }
    let wide = ui.ctx().content_rect().width() >= crate::ui::MEMBER_LIST_MIN_WINDOW_W;
    egui::CentralPanel::default().frame(Frame::new().fill(fill)).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 56.0).max(24.0));
            ui.label(egui::RichText::new("Your call is in its own window").font(bold(pal.size + 3.0)).color(pal.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Pop in to bring it back here.").color(pal.muted));
            ui.add_space(16.0);
            back = messages::small_button(ui, &pal, "Pop in", pal.text).on_hover_text("Bring the call back into this window").clicked();
            if wide {
                ui.add_space(8.0);
                if messages::small_button(ui, &pal, if chat { "Hide chat" } else { "Show chat" }, pal.text).clicked() {
                    cx.view.call_ui.chat = !chat;
                }
            }
        });
    });
    if back {
        end(cx);
    }
}

/// A DM's call area while it is popped out: the same card as the page's, one row high.
pub(in crate::ui) fn dm_card(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let pal = messages::Pal::new(cx.theme);
    let mut back = false;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 30.0).max(8.0));
        ui.label(egui::RichText::new("Your call is in its own window").font(bold(pal.size + 1.0)).color(pal.text));
        ui.add_space(6.0);
        back = messages::small_button(ui, &pal, "Pop in", pal.text).on_hover_text("Bring the call back into this window").clicked();
    });
    if back {
        end(cx);
    }
}

/// Pop out at the right of the strip above a DM's call stage (the header of a server call has its own).
pub(in crate::ui) fn dm_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let r = ui.max_rect();
    let at = Rect::from_center_size(pos2(r.right() - 28.0, r.center().y), vec2(32.0, 32.0));
    if stage_button(ui, at, "dm_call_popout", Icon::External, "Pop out", false).clicked() {
        cx.view.call_ui.popout.on = true;
    }
}

/// Width the header's window buttons take (36 px each): Pop out and Full screen, or Stay on top, Full screen and Pop in.
pub(super) fn buttons_w(inside: bool) -> f32 {
    if inside { 108.0 } else { 72.0 }
}

/// The header's window buttons, right to left from `more` (the More options button's rect).
pub(super) fn buttons(ui: &mut egui::Ui, cx: &mut UiCx<'_>, more: Rect) {
    let at = |k: f32| more.translate(vec2(-36.0 * k, 0.0));
    let ctx = ui.ctx().clone();
    let inside = cx.view.call_ui.popout.inside;
    // Full screen is in both: the root window here, the pop-out window there.
    let full = ctx.input(|i| i.viewport().fullscreen).unwrap_or(false);
        if stage_button(ui, at(2.0), "call_full", Icon::Expand, if full { "Leave full screen" } else { "Full screen" }, full).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
    }
    if !inside {
        if stage_button(ui, at(1.0), "call_popout", Icon::External, "Pop out", false).clicked() {
            cx.view.call_ui.popout.on = true;
        }
        return;
    }
    if stage_button(ui, at(1.0), "call_popin", Icon::Collapse, "Pop in", false).clicked() {
        end(cx);
    }
    let top = cx.settings.call_window.on_top;
    if stage_button(ui, at(3.0), "call_top", Icon::Pin, if top { "Stop staying on top" } else { "Stay on top" }, top).clicked() {
        cx.settings.call_window.on_top = !top;
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if top { WindowLevel::Normal } else { WindowLevel::AlwaysOnTop }));
        save(cx);
    }
}

/// In the window: my own stream, small in the top right corner, while another tile is expanded (the
/// grid shows it as a tile otherwise). The video is the one the tile paints (the same texture).
pub(super) fn self_preview(ui: &mut egui::Ui, cx: &mut UiCx<'_>, stage: Rect) {
    if !cx.view.call_ui.popout.inside {
        return;
    }
    let (Some(key), Some(me)) = (cx.state.voice.video.screen_share.clone(), cx.state.me.as_ref().map(|u| u.id)) else { return };
    if !preview_wanted(cx.view.call_ui.focus.as_ref(), me) || stage.height() < PREVIEW.y + BAR_H + 24.0 {
        return;
    }
    let r = Rect::from_min_size(pos2(stage.right() - 16.0 - PREVIEW.x, stage.top() + 12.0), PREVIEW);
    let resp = ui.interact(r, ui.make_persistent_id("call_self_preview"), Sense::hover());
    resp.on_hover_text("Your stream");
    let p = ui.painter();
    if paint_video(p, &mut cx.view.call_ui, &VideoKey::Stream(key), r, true) {
        p.rect_stroke(r, 8, egui::Stroke::new(1.0, egui::Color32::from_white_alpha(40)), egui::StrokeKind::Inside);
        let g = p.layout_no_wrap("You".into(), bold(11.0), FG);
        let pill = Rect::from_min_size(r.left_bottom() + vec2(6.0, -6.0 - g.size().y - 6.0), g.size() + vec2(12.0, 6.0));
        p.rect_filled(pill, 4, egui::Color32::from_black_alpha(160));
        p.galley(pill.min + vec2(6.0, 3.0), g, FG);
    } else {
        p.rect_filled(r, 8, BUTTON);
        p.text(r.center(), egui::Align2::CENTER_CENTER, "Your stream", bold(11.0), FG_MUTED);
    }
}

/// The corner preview shows while some other tile than my own stream is expanded.
fn preview_wanted(focus: Option<&TileKey>, me: crate::model::Id) -> bool {
    focus.is_some_and(|f| *f != TileKey::Stream(me))
}

/// While the window is up and the main one is minimized, the root's ui must still run (it draws the window).
pub(super) fn keep_painting(ctx: &Context, popped: bool) {
    if popped && ctx.input(|i| i.viewport().visible()) == Some(false) {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Id;

    #[test]
    fn a_remembered_place_is_kept_when_reachable() {
        let mon = Some(vec2(1920.0, 1080.0));
        assert_eq!(place(None, mon), (SIZE, None));
        assert_eq!(place(Some([100.0, 50.0, 800.0, 500.0]), mon), (vec2(800.0, 500.0), Some(pos2(100.0, 50.0))));
        // A second monitor to the left or right is fine.
        assert_eq!(place(Some([-1500.0, 10.0, 800.0, 500.0]), mon).1, Some(pos2(-1500.0, 10.0)));
    }

    #[test]
    fn an_unreachable_place_or_a_wrong_size_is_dropped() {
        let mon = Some(vec2(1920.0, 1080.0));
        assert_eq!(place(Some([-20000.0, 0.0, 800.0, 500.0]), mon).1, None, "far left of every screen");
        assert_eq!(place(Some([100.0, -400.0, 800.0, 500.0]), mon).1, None, "title bar above the screen");
        assert_eq!(place(Some([f32::NAN, 0.0, 800.0, 500.0]), mon), (SIZE, None));
        assert_eq!(place(Some([0.0, 0.0, 10.0, 10.0]), mon).0, MIN_SIZE);
        assert_eq!(place(Some([0.0, 0.0, 9000.0, 9000.0]), mon).0, vec2(1920.0, 1080.0));
    }

    #[test]
    fn the_window_settings_survive_a_save_and_an_old_file() {
        let s = crate::config::Settings { call_window: CallWindow { on_top: true, rect: Some([1.0, 2.0, 3.0, 4.0]) }, ..Default::default() };
        let back: crate::config::Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.call_window, s.call_window);
        let old: crate::config::Settings = toml::from_str("theme = \"Nightshade\"").unwrap();
        assert_eq!(old.call_window, CallWindow::default());
    }

    #[test]
    fn the_corner_preview_waits_for_another_expanded_tile() {
        assert!(!preview_wanted(None, Id(1)));
        assert!(!preview_wanted(Some(&TileKey::Stream(Id(1))), Id(1)));
        assert!(preview_wanted(Some(&TileKey::Stream(Id(2))), Id(1)));
        assert!(preview_wanted(Some(&TileKey::User(Id(1))), Id(1)));
    }
}
