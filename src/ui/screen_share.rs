//! Screen share picker (`Modal::ScreenShare`, opened by a screen-share button while I don't
//! share): Screens / Windows tabs filled by the `ListScreenSources` its opening sends (⟳ lists
//! again), the sources by name (no thumbnails), quality (720p / 1080p / Source, 15 / 30 / 60 fps;
//! what the account's Nitro and the server's boost level do not allow is dimmed with a lock and
//! the plan that unlocks it as its tooltip, still focusable, `go_live_caps`), the Sound switch (the window's app, or a screen without
//! Rustcord's own sound; off for capture cards and where capture has no sound yet) and Go Live → `StartScreenShare`. The user picks the
//! source; nothing is preselected.
//! OWNERSHIP: video-ui engineer.

use super::messages::{Pal, vector_button};
use super::icons::{self, Icon};
use super::{Modal, UiCx, dialog, dialog_buttons, one_line};
use crate::backend::Command;
use crate::voice::video::{GoLiveCaps, SOURCE_HEIGHT, ScreenSource, VideoCommand, device_source, go_live_caps, thumb};
use std::collections::HashMap;
use egui::{Color32, FontId, Rect, Role, Sense, Stroke, StrokeKind, Vec2, WidgetInfo, pos2, vec2};

/// What a card stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Screens,
    Windows,
    /// Capture cards and other video devices.
    Devices,
}

/// The picker's choices (`CallUi::share`), reset on every opening.
pub struct ShareForm {
    tab: Tab,
    pick: Option<ScreenSource>,
    /// Lines (720, 1080 or `SOURCE_HEIGHT`).
    height: u32,
    fps: u8,
    /// Sound: share the source's audio with the stream.
    sound: bool,
    /// The thumbnail textures, with the `Thumb::seq` each shows.
    textures: HashMap<ScreenSource, (u64, egui::TextureHandle)>,
    /// When (egui time) the thumbnails were last asked for.
    asked: Option<f64>,
    /// The page of `thumb::MAX_PER_REQUEST` cards the next grab covers (each grab takes the next page).
    page: usize,
    /// Opened while I stream: it changes what the running stream shows (the same stream, the same
    /// viewers) instead of starting one.
    switching: bool,
}

impl Default for ShareForm {
    fn default() -> Self {
        ShareForm { tab: Tab::Screens, pick: None, height: 720, fps: 30, sound: false, textures: HashMap::new(), asked: None, page: 0, switching: false }
    }
}

/// How often the thumbnails are grabbed again while the picker is open.
const REFRESH_S: f64 = 3.0;
/// Cards per row.
const COLUMNS: usize = 3;
const CARD_GAP: f32 = 8.0;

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

/// Opens the picker and lists the screens, windows and capture devices (local, no request).
pub(super) fn open(cx: &mut UiCx<'_>) {
    cx.view.call_ui.share = ShareForm::default();
    thumb::clear();
    cx.cmd.send(Command::Video(VideoCommand::ListScreenSources));
    cx.cmd.send(Command::Video(VideoCommand::ListCameras));
    cx.view.modal = Some(Modal::ScreenShare);
}

/// Opens the picker while I stream (the stream tile's button and menu): the running source and
/// quality are picked, and the button reads Switch. Nothing is stopped: the stream keeps its
/// viewers, only the capture and its limits change (`StartScreenShare` while sharing).
pub(super) fn open_switch(cx: &mut UiCx<'_>) {
    open(cx);
    to_switch(cx);
}

/// The open picker in switch mode: the running source on its tab, the running quality.
fn to_switch(cx: &mut UiCx<'_>) {
    let live = cx.view.call_ui.live;
    let f = &mut cx.view.call_ui.share;
    f.switching = true;
    if let Some((source, height, fps)) = live {
        f.pick = Some(source);
        f.tab = match source {
            ScreenSource::Monitor(_) => Tab::Screens,
            ScreenSource::Window(_) => Tab::Windows,
            ScreenSource::Device(_) => Tab::Devices,
        };
        (f.height, f.fps) = (height, fps);
        f.sound = cx.view.call_ui.live_sound;
    }
}

/// Why Sound cannot be switched on here, or None when it can.
fn no_sound(tab: Tab) -> Option<&'static str> {
    if !crate::voice::video::capture::audio::SUPPORTED {
        Some(crate::voice::video::capture::audio::NO_SOUND)
    } else if tab == Tab::Devices {
        Some("A capture card shares its picture only.")
    } else {
        None
    }
}

/// Test hook (call.rs `demo`): the switch mode of an already open picker, without a request.
pub(super) fn open_switch_demo(cx: &mut UiCx<'_>) {
    to_switch(cx);
}

/// Test hook (call.rs `demo`): a source picked, on the tab the flag names.
pub(super) fn demo_pick(f: &mut ShareForm, source: ScreenSource, flag: &str) {
    f.pick = Some(source);
    match flag {
        "picker-windows" => (f.tab, f.pick) = (Tab::Windows, Some(ScreenSource::Window(3))),
        "picker-devices" => (f.tab, f.pick) = (Tab::Devices, Some(device_source("usb#hdmi-capture"))),
        _ => {}
    }
}

/// Leaves the picker: its pictures go with it.
fn close(cx: &mut UiCx<'_>) {
    thumb::clear();
    cx.view.call_ui.share.textures.clear();
    cx.view.modal = None;
}

/// One source of the open tab.
struct Card {
    source: ScreenSource,
    title: String,
    detail: String,
}

fn cards(v: &crate::state::video::VideoStatus, tab: Tab) -> Vec<Card> {
    match tab {
        Tab::Windows => v.windows.iter().map(|w| Card { source: w.source, title: w.title.clone(), detail: w.process.clone() }).collect(),
        Tab::Screens => v
            .monitors
            .iter()
            .map(|m| Card { source: m.source, title: m.name.clone(), detail: format!("{} × {}{}", m.width, m.height, if m.primary { ", main screen" } else { "" }) })
            .collect(),
        Tab::Devices => v.cameras.iter().map(|c| Card { source: device_source(&c.id), title: c.name.clone(), detail: "Capture card or camera".into() }).collect(),
    }
}

/// Asks for new thumbnails now and then, and turns the grabbed pictures into textures.
fn thumbnails(ctx: &egui::Context, f: &mut ShareForm, cards: &[Card], cmd: &crate::backend::CommandSender) {
    if f.tab == Tab::Devices {
        return;
    }
    let now = ctx.input(|i| i.time);
    if !cards.is_empty() && f.asked.is_none_or(|t| now - t >= REFRESH_S) {
        f.asked = Some(now);
        let n = thumb::MAX_PER_REQUEST;
        if f.page * n >= cards.len() {
            f.page = 0;
        }
        let sources = cards.iter().skip(f.page * n).take(n).map(|c| c.source).collect();
        f.page += 1;
        thumb::wake_with(ctx);
        cmd.send(Command::Video(VideoCommand::Thumbnails { sources }));
    }
    for card in cards {
        let Some(t) = thumb::get(card.source) else { continue };
        let image = egui::ColorImage::from_rgba_unmultiplied([t.width as usize, t.height as usize], &t.rgba);
        match f.textures.get_mut(&card.source) {
            Some((seq, _)) if *seq == t.seq => {}
            Some((seq, tex)) => {
                tex.set(image, egui::TextureOptions::LINEAR);
                *seq = t.seq;
            }
            None => _ = f.textures.insert(card.source, (t.seq, ctx.load_texture(format!("rc_go_live_{:?}", card.source), image, egui::TextureOptions::LINEAR))),
        }
    }
    // The next grab is due then; the picture a grab brings wakes the UI itself (`thumb::wake_with`).
    if let Some(t) = f.asked.filter(|_| !cards.is_empty()) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((REFRESH_S - (now - t)).max(0.0)));
    }
}

/// `Modal::ScreenShare`.
pub fn modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let theme = &*cx.theme;
    let pal = Pal::new(theme);
    let connected = cx.state.voice.connected;
    let caps = caps_of(cx.state);
    // The stream ended while the dialog was open: there is nothing to switch.
    if cx.view.call_ui.share.switching && !cx.state.voice.video.sharing() {
        return close(cx);
    }
    let rows = cards(&cx.state.voice.video, cx.view.call_ui.share.tab);
    thumbnails(ctx, &mut cx.view.call_ui.share, &rows, cx.cmd);
    let f = &mut cx.view.call_ui.share;
    let mut refresh = false;
    let (switching, live) = (f.switching, cx.view.call_ui.live);
    let live_sound = cx.view.call_ui.live_sound;
    let f = &mut cx.view.call_ui.share;
    let resp = dialog(ctx, theme, "rc_screen_share", 640.0, if switching { "Change what you stream" } else { "Share your screen" }, |ui| {
        ui.horizontal(|ui| {
            // Screens | Windows | Capture cards: the shared segmented control (§9).
            let mut tab = f.tab;
            ui.allocate_ui(vec2(380.0, 36.0), |ui| crate::ui::login::segmented(ui, theme, &mut tab, &[(Tab::Screens, "Screens"), (Tab::Windows, "Windows"), (Tab::Devices, "Capture cards")]));
            if tab != f.tab {
                (f.tab, f.pick, f.asked, f.page) = (tab, None, None, 0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                refresh = vector_button(ui, &pal, Icon::Refresh, "Refresh the list", 32.0, false, pal.text).clicked();
            });
        });
        egui::Frame::new().fill(pal.bg).corner_radius(pal.card_radius()).inner_margin(CARD_GAP as i8).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                if rows.is_empty() {
                    let text = match f.tab {
                        Tab::Windows => "No windows to share. Open one, then refresh the list.",
                        Tab::Screens => "No screens found. Refresh the list.",
                        Tab::Devices => "No capture cards found. Connect one, then refresh the list.",
                    };
                    ui.add_sized(vec2(ui.available_width(), 44.0), egui::Label::new(egui::RichText::new(text).color(pal.muted)));
                }
                let width = (ui.available_width() - CARD_GAP * (COLUMNS as f32 - 1.0)) / COLUMNS as f32;
                let mut ids = Vec::with_capacity(rows.len());
                ui.spacing_mut().item_spacing = vec2(CARD_GAP, CARD_GAP);
                for line in rows.chunks(COLUMNS) {
                    ui.horizontal(|ui| {
                        for card in line {
                            let texture = f.textures.get(&card.source).map(|t| &t.1);
                            let r = source_card(ui, &pal, width, card, texture, f.tab == Tab::Devices, f.pick == Some(card.source));
                            ids.push(r.id);
                            if r.clicked() {
                                f.pick = Some(card.source);
                            }
                        }
                    });
                }
                arrow_keys(ui, &ids);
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
        sound_row(ui, &pal, f);
        // A picked source must still be listed (⟳ may have dropped it).
        let listed = connected && f.pick.is_some_and(|p| rows.iter().any(|r| r.source == p));
        // Switching to what is already running changes nothing: no button.
        let same = switching && live == f.pick.map(|p| (p, f.height.min(caps.max_height), f.fps.min(caps.fps))) && live_sound == (f.sound && no_sound(f.tab).is_none());
        dialog_buttons(ui, theme, if switching { "Switch" } else { "Go live" }, false, listed && !same)
    });
    if refresh {
        cx.view.call_ui.share.asked = None;
        cx.cmd.send(Command::Video(VideoCommand::ListScreenSources));
        cx.cmd.send(Command::Video(VideoCommand::ListCameras));
    }
    let f = &cx.view.call_ui.share;
    match resp.inner {
        Some(true) if let Some(source) = f.pick => {
            // Clamped again: the call (and its server) may have changed since the picker opened.
            let (fps, max_height) = (f.fps.min(caps.fps), f.height.min(caps.max_height));
            let audio = f.sound && no_sound(f.tab).is_none();
            cx.cmd.send(Command::Video(VideoCommand::StartScreenShare { source, fps, max_height, audio }));
            cx.view.call_ui.live = Some((source, max_height, fps));
            cx.view.call_ui.live_sound = audio;
            cx.state.voice.video.share_starting |= !switching;
            close(cx);
        }
        Some(_) => close(cx),
        None if resp.should_close() => close(cx),
        None => {}
    }
}

/// The Sound switch and what it shares; dimmed with the reason as its tooltip when it cannot be on.
fn sound_row(ui: &mut egui::Ui, pal: &Pal, f: &mut ShareForm) {
    let blocked = no_sound(f.tab);
    let mut on = f.sound && blocked.is_none();
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let r = ui.add_enabled_ui(blocked.is_none(), |ui| super::messages::switch(ui, pal, &mut on, "Sound")).inner;
        ui.label(egui::RichText::new("Sound").color(if blocked.is_none() { pal.text } else { pal.muted }));
        let hint = blocked.unwrap_or(if f.tab == Tab::Windows { "Viewers hear this window's app." } else { "Viewers hear everything on this computer except Rustcord." });
        ui.label(egui::RichText::new(hint).color(pal.muted));
        if let Some(why) = blocked {
            r.on_disabled_hover_text(why);
        }
    });
    if blocked.is_none() {
        f.sound = on;
    }
}

/// Left / Right move the focus between the cards, Up / Down a row.
fn arrow_keys(ui: &mut egui::Ui, ids: &[egui::Id]) {
    let Some(at) = ids.iter().position(|id| ui.memory(|m| m.has_focus(*id))) else { return };
    let step = ui.input_mut(|i| {
        [(egui::Key::ArrowLeft, -1), (egui::Key::ArrowRight, 1), (egui::Key::ArrowUp, -(COLUMNS as isize)), (egui::Key::ArrowDown, COLUMNS as isize)]
            .into_iter()
            .find(|(k, _)| i.consume_key(egui::Modifiers::NONE, *k))
            .map(|(_, s)| s)
    });
    if let Some(to) = step.and_then(|s| at.checked_add_signed(s)).and_then(|n| ids.get(n)) {
        ui.memory_mut(|m| m.request_focus(*to));
    }
}

/// A source card: a 16:9 picture (the thumbnail, or the screen icon until one arrives, or the
/// camera icon for a capture card), the title and a muted detail line. The pick has the `selected`
/// fill and a 2 px `text` ring (never the accent).
fn source_card(ui: &mut egui::Ui, pal: &Pal, width: f32, card: &Card, texture: Option<&egui::TextureHandle>, device: bool, selected: bool) -> egui::Response {
    const PAD: f32 = 6.0;
    let picture = vec2(width - 2.0 * PAD, (width - 2.0 * PAD) * 9.0 / 16.0);
    // The text sets the height: High Contrast's larger type keeps its padding under the detail line.
    let max_w = width - 2.0 * PAD - 2.0;
    let t = one_line(ui, &card.title, FontId::new(pal.body(), crate::theme::medium_family()), pal.text, max_w);
    let d = one_line(ui, &card.detail, FontId::proportional(pal.meta()), pal.muted, max_w);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, picture.y + 2.0 * PAD + 4.0 + t.size().y + d.size().y), Sense::click());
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
    let shot = Rect::from_min_size(rect.min + vec2(PAD, PAD), picture);
    let backdrop = Color32::from_black_alpha(70);
    p.rect_filled(shot, 4, backdrop);
    match texture {
        Some(t) => _ = p.image(t.id(), shot, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE),
        None => icons::paint(p, if device { Icon::Camera } else { Icon::Screen }, Rect::from_center_size(shot.center(), Vec2::splat(28.0)), pal.muted, pal.bg),
    }
    if selected {
        p.rect_stroke(rect, r, Stroke::new(2.0, pal.text), StrokeKind::Inside);
    } else if resp.has_focus() {
        p.rect_stroke(rect, r, Stroke::new(2.0, pal.tk.focus), StrokeKind::Inside);
    }
    let top = shot.bottom() + 4.0;
    let y = top + t.size().y;
    ui.painter().galley(pos2(shot.left() + 1.0, top), t, pal.text);
    ui.painter().galley(pos2(shot.left() + 1.0, y), d, pal.muted);
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, format!("{}, {}", card.title, card.detail)));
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

    #[test]
    fn each_tab_lists_its_own_sources_and_a_capture_card_keeps_its_source() {
        use crate::voice::video::{CameraInfo, MonitorInfo, WindowInfo};
        let v = crate::state::video::VideoStatus {
            monitors: vec![MonitorInfo { source: ScreenSource::Monitor(1), name: "Screen 1".into(), width: 2560, height: 1440, primary: true }],
            windows: vec![WindowInfo { source: ScreenSource::Window(2), title: "Terminal".into(), process: "wt.exe".into() }],
            cameras: vec![CameraInfo { id: "usb#a".into(), name: "Capture card".into() }, CameraInfo { id: "usb#b".into(), name: "Webcam".into() }],
            ..Default::default()
        };
        let screens = cards(&v, Tab::Screens);
        assert_eq!((screens[0].source, screens[0].detail.as_str()), (ScreenSource::Monitor(1), "2560 × 1440, main screen"));
        assert_eq!(cards(&v, Tab::Windows)[0].detail, "wt.exe");
        let devices = cards(&v, Tab::Devices);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].source, device_source("usb#a"));
        assert_ne!(devices[0].source, devices[1].source);
        assert!(matches!(devices[0].source, ScreenSource::Device(_)));
    }
}
