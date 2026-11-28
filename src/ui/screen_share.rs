//! Screen share picker (`Modal::ScreenShare`, opened by a screen-share button while I don't
//! share): Screens / Windows tabs filled by the `ListScreenSources` its opening sends (⟳ lists
//! again), the sources by name (no thumbnails), quality (720p / 1080p / Source, 15 / 30 / 60 fps;
//! what the account's Nitro and the server's boost level do not allow is dimmed with a lock and
//! the plan that unlocks it as its tooltip, still focusable, `go_live_caps`) and Go Live → `StartScreenShare` (no application audio). The user picks the source; nothing is
//! preselected.
//! OWNERSHIP: video-ui engineer.

use super::messages::{Pal, vector_button};
use super::icons::{self, Icon};
use super::{Modal, UiCx, dialog, dialog_buttons, one_line};
use crate::backend::Command;
use crate::voice::video::{GoLiveCaps, SOURCE_HEIGHT, ScreenSource, VideoCommand, go_live_caps};
use egui::{Color32, FontId, Rect, Role, Sense, Stroke, StrokeKind, Vec2, WidgetInfo, pos2, vec2};

/// The picker's choices (`CallUi::share`), reset on every opening.
pub struct ShareForm {
    /// Windows tab (else Screens).
    windows: bool,
    pick: Option<ScreenSource>,
    /// Lines (720, 1080 or `SOURCE_HEIGHT`).
    height: u32,
    fps: u8,
}

impl Default for ShareForm {
    fn default() -> Self {
        ShareForm { windows: false, pick: None, height: 720, fps: 30 }
    }
}

/// What the call's account may send: my Nitro, the boost level of the call's server (DM calls: 0).
fn caps_of(state: &crate::state::AppState) -> GoLiveCaps {
    let tier = (state.voice.channel_id.and_then(|c| state.channels.get(&c)).and_then(|c| c.guild_id))
        .and_then(|g| state.guild(g))
        .map_or(0, |g| g.premium_tier);
    go_live_caps(state.me.as_ref().map_or(0, |u| u.premium_type), tier)
}

/// One quality chip. One the account may not use is dimmed with the house lock, does nothing when
/// clicked, and says what unlocks it in its tooltip (and to a screen reader); it is still
/// reachable with Tab, so the reason is too.
fn chip<T: PartialEq + Copy>(ui: &mut egui::Ui, pal: &Pal, cur: &mut T, value: T, label: &str, allowed: bool, needs: &str) {
    const LOCK: f32 = 14.0;
    let selected = *cur == value && allowed;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x;
    let pad = ui.spacing().button_padding;
    let lock_w = if allowed { 0.0 } else { LOCK + 4.0 };
    let size = vec2(text_w + 2.0 * pad.x + lock_w, ui.spacing().interact_size.y);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let v = ui.style().interact_selectable(&r, selected);
    let sel = ui.visuals().selection;
    let (fill, stroke, ink) = if selected { (sel.bg_fill, sel.stroke, sel.stroke.color) } else { (v.weak_bg_fill, v.bg_stroke, v.fg_stroke.color) };
    let alpha = if allowed { 1.0 } else { 0.55 };
    let p = ui.painter();
    p.rect(rect.expand(v.expansion), v.corner_radius, fill, stroke, StrokeKind::Inside);
    if r.has_focus() {
        p.rect_stroke(rect, v.corner_radius, Stroke::new(2.0, pal.tk.focus), StrokeKind::Outside);
    }
    let x = rect.left() + pad.x;
    p.text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, label, font, ink.gamma_multiply(alpha));
    if !allowed {
        icons::paint(p, Icon::Lock, Rect::from_center_size(pos2(rect.right() - pad.x - LOCK / 2.0, rect.center().y), Vec2::splat(LOCK)), pal.muted, fill);
    }
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, allowed, selected, if allowed { label.to_owned() } else { format!("{label}, locked. {needs}") }));
    if !allowed {
        // The plan that unlocks it, under the pointer and also under the keyboard focus.
        if r.has_focus() {
            r.show_tooltip_text(needs);
        } else {
            r.clone().on_hover_text(needs);
        }
    }
    if r.clicked() && allowed {
        *cur = value;
    }
}

/// Opens the picker and lists the screens and windows (local, no request).
pub(super) fn open(cx: &mut UiCx<'_>) {
    cx.view.call_ui.share = ShareForm::default();
    cx.cmd.send(Command::Video(VideoCommand::ListScreenSources));
    cx.view.modal = Some(Modal::ScreenShare);
}

/// Test hook (call.rs `demo`): a source picked.
pub(super) fn demo_pick(f: &mut ShareForm, source: ScreenSource) {
    f.pick = Some(source);
}

/// `Modal::ScreenShare`.
pub fn modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let theme = &*cx.theme;
    let pal = Pal::new(theme);
    let v = &cx.state.voice.video;
    let connected = cx.state.voice.connected;
    let caps = caps_of(cx.state);
    let f = &mut cx.view.call_ui.share;
    let mut refresh = false;
    let resp = dialog(ctx, theme, "rc_screen_share", 602.0, "Share your screen", |ui| {
        ui.horizontal(|ui| {
            // Screens | Windows: the shared segmented control (§9).
            let mut windows = f.windows;
            ui.allocate_ui(vec2(240.0, 36.0), |ui| crate::ui::login::segmented(ui, theme, &mut windows, &[(false, "Screens"), (true, "Windows")]));
            if windows != f.windows {
                (f.windows, f.pick) = (windows, None);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                refresh = vector_button(ui, &pal, Icon::Refresh, "Refresh the list", 32.0, false, pal.text).clicked();
            });
        });
        let rows: Vec<(ScreenSource, &str, String)> = if f.windows {
            v.windows.iter().map(|w| (w.source, w.title.as_str(), w.process.clone())).collect()
        } else {
            let detail = |w: u32, h: u32, primary: bool| format!("{w} × {h}{}", if primary { ", main screen" } else { "" });
            v.monitors.iter().map(|m| (m.source, m.name.as_str(), detail(m.width, m.height, m.primary))).collect()
        };
        egui::Frame::new().fill(pal.bg).corner_radius(pal.card_radius()).inner_margin(4).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if rows.is_empty() {
                    let text = if f.windows { "No windows to share. Open one, then refresh the list." } else { "No screens found. Refresh the list." };
                    ui.add_sized(vec2(ui.available_width(), 44.0), egui::Label::new(egui::RichText::new(text).color(pal.muted)));
                }
                for (source, title, detail) in &rows {
                    if source_row(ui, &pal, title, detail, f.pick == Some(*source)).clicked() {
                        f.pick = Some(*source);
                    }
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            // Chip height first, so the first label is centred like the later ones.
            ui.set_min_height(ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y);
            ui.label(egui::RichText::new("Resolution").color(pal.muted));
            for (h, label, needs) in [(720, "720p", ""), (1080, "1080p", "1080p needs Nitro or a server at boost level 2."), (SOURCE_HEIGHT, "Source", "Source resolution needs Nitro.")] {
                chip(ui, &pal, &mut f.height, h, label, h <= caps.max_height, needs);
            }
            ui.add_space(24.0);
            ui.label(egui::RichText::new("Frame rate").color(pal.muted));
            for (fps, label, needs) in [(15, "15 FPS", ""), (30, "30 FPS", ""), (60, "60 FPS", "60 FPS needs Nitro or a server at boost level 1.")] {
                chip(ui, &pal, &mut f.fps, fps, label, fps <= caps.fps, needs);
            }
        });
        // A picked source must still be listed (⟳ may have dropped it).
        let ok = connected && f.pick.is_some_and(|p| rows.iter().any(|r| r.0 == p));
        dialog_buttons(ui, theme, "Go live", false, ok)
    });
    if refresh {
        cx.cmd.send(Command::Video(VideoCommand::ListScreenSources));
    }
    match resp.inner {
        Some(true) if let Some(source) = f.pick => {
            // Clamped again: the call (and its server) may have changed since the picker opened.
            let (fps, max_height) = (f.fps.min(caps.fps), f.height.min(caps.max_height));
            cx.cmd.send(Command::Video(VideoCommand::StartScreenShare { source, fps, max_height, audio: false }));
            cx.state.voice.video.share_starting = true;
            cx.view.modal = None;
        }
        Some(_) => cx.view.modal = None,
        None if resp.should_close() => cx.view.modal = None,
        None => {}
    }
}

/// A 44 px source row: screen icon, title, muted detail; the pick has the `selected` fill and a
/// 2 px `text` ring (never the accent).
fn source_row(ui: &mut egui::Ui, pal: &Pal, title: &str, detail: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let fill = if selected {
        pal.tk.selected
    } else if resp.hovered() || resp.has_focus() {
        pal.tk.hover
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    let r = pal.radius.saturating_sub(4).max(2);
    p.rect_filled(rect, r, fill);
    if selected {
        p.rect_stroke(rect, r, Stroke::new(2.0, pal.text), StrokeKind::Inside);
    }
    let icon = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(20.0));
    icons::paint(p, Icon::Screen, icon, if selected { pal.text } else { pal.muted }, fill);
    let max_w = rect.width() - 52.0;
    let t = one_line(ui, title, FontId::new(pal.body(), crate::theme::medium_family()), pal.text, max_w);
    let d = one_line(ui, detail, FontId::proportional(pal.meta()), pal.muted, max_w);
    let top = rect.center().y - (t.size().y + d.size().y) / 2.0;
    let y = top + t.size().y;
    p.galley(pos2(rect.left() + 44.0, top), t, pal.text);
    p.galley(pos2(rect.left() + 44.0, y), d, pal.muted);
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, title));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Guild, Id, User};
    use crate::state::AppState;

    /// One pass drawing two chips (720p allowed, 1080p locked) with `events` as the input.
    fn pass(ctx: &egui::Context, height: &mut u32, events: Vec<egui::Event>) {
        let pal = Pal::new(&crate::theme::Theme::find("Nightshade"));
        let raw = egui::RawInput { events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            chip(ui, &pal, height, 720, "720p", true, "");
            chip(ui, &pal, height, 1080, "1080p", false, "1080p needs Nitro or a server at boost level 2.");
        });
        out.textures_delta.clear();
    }

    fn key(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn a_locked_chip_can_be_focused_with_the_keyboard_but_never_picked() {
        let ctx = egui::Context::default();
        let mut height = 720;
        pass(&ctx, &mut height, vec![]);
        // Tab twice: the allowed chip, then the locked one holds the focus.
        let mut focus = Vec::new();
        for _ in 0..2 {
            pass(&ctx, &mut height, vec![key(egui::Key::Tab, true)]);
            pass(&ctx, &mut height, vec![key(egui::Key::Tab, false)]);
            focus.push(ctx.memory(|m| m.focused()));
        }
        assert!(focus[0].is_some() && focus[1].is_some() && focus[0] != focus[1], "the locked chip is the second stop: {focus:?}");
        pass(&ctx, &mut height, vec![key(egui::Key::Enter, true)]);
        pass(&ctx, &mut height, vec![key(egui::Key::Enter, false)]);
        assert_eq!(height, 720, "Enter on a locked chip picks nothing");
    }

    #[test]
    fn caps_follow_my_nitro_and_the_calls_server() {
        let mut s = AppState::default();
        s.me = Some(User { premium_type: 0, ..Default::default() });
        s.guilds.push(Guild { id: Id(1), premium_tier: 2, ..Default::default() });
        s.channels.insert(Id(5), Channel { id: Id(5), guild_id: Some(Id(1)), ..Default::default() });
        assert_eq!(caps_of(&s), go_live_caps(0, 0), "not in a call: a DM-like call");
        s.voice.channel_id = Some(Id(5));
        assert_eq!(caps_of(&s), GoLiveCaps { max_height: 1080, fps: 60 });
        s.me.as_mut().unwrap().premium_type = 2;
        assert_eq!(caps_of(&s).max_height, SOURCE_HEIGHT);
    }
}
