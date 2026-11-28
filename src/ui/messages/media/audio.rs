//! Audio attachments (mp3, flac, wav, ogg Opus, m4a) as a player card: name, size, Download, a
//! play / pause button, the time, a seek bar and a volume control. Nothing loads until Play is
//! clicked; one file plays at a time (`plugins::voice_messages::files`). Keyboard: Space and
//! Enter on the buttons, Left and Right on the bars. The volume is the session's, shared by
//! every audio card.

use super::*;
use crate::plugins::voice_messages::files::{self, Phase, Status};

const WIDTH: f32 = 420.0;

/// Whether `a` gets a player card.
pub(super) fn is_audio(a: &Attachment) -> bool {
    files::is_audio(a.content_type.as_deref(), &a.filename) && a.size <= files::MAX_BYTES && !a.is_spoiler() && markdown::is_web_scheme(&a.url)
}

/// `m:ss` (or `h:mm:ss`) of a time in milliseconds.
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// What the card says besides the buttons, from the player's state.
fn caption(st: Option<&Status>) -> String {
    match st {
        None => "Play to listen".into(),
        Some(s) if s.error.is_some() => s.error.clone().unwrap_or_default(),
        Some(s) if s.phase == Phase::Loading => "Loading…".into(),
        Some(s) if s.total_ms > 0 => format!("{} / {}", clock(s.pos_ms), clock(s.total_ms)),
        Some(s) => clock(s.pos_ms),
    }
}

/// `RUSTCORD_MSG_DEMO=audio-playing` (offline only): the first demo file shows as playing at 1:23 of
/// 3:33 without opening any speaker.
fn demo_status(a: &Attachment) -> Option<Status> {
    (crate::config::offline_mode() && super::super::demo("audio-playing") && a.id.0 == 8100).then_some(Status { phase: Phase::Playing, pos_ms: 83_000, total_ms: 213_000, error: None })
}

fn volume_id() -> egui::Id {
    egui::Id::unique("rc_audio_volume")
}

/// (volume 0..1, muted) of the session.
fn volume_of(ctx: &egui::Context) -> (f32, bool) {
    ctx.data(|d| d.get_temp(volume_id())).unwrap_or((1.0, false))
}

/// The card for `a`; false when it is no audio file (the caller draws another card or the chip).
pub(super) fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, i: usize, a: &Attachment) -> bool {
    if !is_audio(a) {
        return false;
    }
    let pal = lc.pal;
    files::seen(a.id.0);
    let st = files::status(a.id.0).or_else(|| demo_status(a));
    let (mut volume, mut muted) = volume_of(ui.ctx());
    let playing = matches!(st.as_ref().map(|s| s.phase), Some(Phase::Playing | Phase::Loading));
    let mut play = false;
    let mut jump = None;
    Frame::new().fill(pal.surface).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(WIDTH));
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            icons::paint(ui.painter(), Icon::Voice, r, pal.muted, pal.surface);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_max_width(ui.available_width() - 40.0);
                ui.add(Label::new(RichText::new(&a.filename).color(pal.text)).truncate());
                ui.add(Label::new(RichText::new(human_size(a.size)).size(pal.meta()).color(pal.muted)).selectable(false));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if vector_button(ui, &pal, Icon::Download, "Download", 28.0, false, pal.text).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&a.url));
                }
            });
        });
        ui.horizontal(|ui| {
            play = vector_button(ui, &pal, if playing { Icon::Pause } else { Icon::Play }, if playing { "Pause" } else { "Play" }, 32.0, false, pal.text).clicked();
            let error = st.as_ref().is_some_and(|s| s.error.is_some());
            let text = RichText::new(caption(st.as_ref())).size(pal.meta()).color(if error { pal.danger } else { pal.muted });
            // Only the ticking time in the mono face (steady width); words stay in the UI face.
            let clock = st.as_ref().is_some_and(|s| !error && s.phase != Phase::Loading);
            ui.add(Label::new(if clock { text.monospace() } else { text }).selectable(false));
            // Right to left: the volume, then the seek bar takes what is left.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                volume_control(ui, &pal, (msg.id, i), &mut volume, &mut muted);
                let total = st.as_ref().map_or(0, |s| s.total_ms);
                let pos = st.as_ref().map_or(0, |s| s.pos_ms);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(60.0), 24.0), Sense::hover());
                jump = seek_bar(ui, &pal, rect, ui.make_persistent_id(("rc_audio_seek", msg.id, i)), pos, total);
            });
        });
    });
    ui.ctx().data_mut(|d| d.insert_temp(volume_id(), (volume, muted)));
    files::set_volume(if muted { 0.0 } else { volume });
    if play {
        files::toggle(a.id.0, &a.url, cx.settings.voice_output.as_deref(), if muted { 0.0 } else { volume });
    }
    if let Some(ms) = jump {
        files::seek(a.id.0, ms);
    }
    if playing {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    true
}

/// The seek bar in `rect`: a click or drag asks for a position (returned on release), Left and
/// Right move 5 s. Disabled (no jump) until the length is known.
fn seek_bar(ui: &mut egui::Ui, pal: &Pal, rect: Rect, id: egui::Id, pos: u64, total: u64) -> Option<u64> {
    let r = ui.interact(rect, id, if total > 0 { Sense::click_and_drag() } else { Sense::hover() });
    r.widget_info(|| egui::WidgetInfo::slider(total > 0, pos as f64 / 1000.0, "Seek"));
    let at = |x: f32| (((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * total as f64) as u64;
    let (mut shown, mut jump) = (pos, None);
    if total > 0 {
        if let Some(p) = r.interact_pointer_pos() {
            shown = at(p.x);
            if r.clicked() || r.drag_stopped() {
                jump = Some(shown);
            }
        }
        if r.has_focus() {
            let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
            let step = [(Key::ArrowLeft, -5000i64), (Key::ArrowRight, 5000)].into_iter().find(|(k, _)| ui.input_mut(|i| i.consume_key(Modifiers::NONE, *k)));
            if let Some((_, d)) = step {
                jump = Some((pos as i64 + d).clamp(0, total as i64) as u64);
            }
        }
    }
    let p = ui.painter();
    let cy = rect.center().y;
    let x = |ms: u64| rect.left() + rect.width() * if total > 0 { (ms as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
    let line = |a: f32, b: f32, c: Color32| p.rect_filled(Rect::from_min_max(pos2(a, cy - 2.0), pos2(b, cy + 2.0)), 2, c);
    line(rect.left(), rect.right(), pal.muted.gamma_multiply(0.3));
    line(rect.left(), x(shown), pal.accent);
    if total > 0 && (r.hovered() || r.dragged() || r.has_focus()) {
        p.circle_filled(pos2(x(shown), cy), 6.0, pal.text);
    }
    if r.has_focus() {
        focus_ring(ui, pal, rect.shrink2(vec2(0.0, 6.0)), 4.0);
    }
    if total > 0 && let Some(h) = r.hover_pos() {
        r.on_hover_text_at_pointer(clock(at(h.x))).on_hover_cursor(CursorIcon::PointingHand);
    }
    jump
}

/// A mute button, with a 56 px slider to its left while the pointer is near or it is used.
fn volume_control(ui: &mut egui::Ui, pal: &Pal, salt: (Id, usize), volume: &mut f32, muted: &mut bool) {
    let silent = *muted || *volume <= 0.0;
    let b = vector_button(ui, pal, if silent { Icon::VoiceOff } else { Icon::Voice }, if silent { "Unmute" } else { "Mute" }, 28.0, false, pal.text);
    if b.clicked() {
        *muted = !silent;
        if !*muted && *volume <= 0.0 {
            *volume = 1.0;
        }
    }
    let (slider, _) = ui.allocate_exact_size(vec2(56.0, 24.0), Sense::hover());
    let r = ui.interact(slider, ui.make_persistent_id(("rc_audio_volume", salt)), Sense::click_and_drag());
    let open = ui.rect_contains_pointer(slider.union(b.rect)) || r.dragged() || r.has_focus();
    if !open {
        return;
    }
    r.widget_info(|| egui::WidgetInfo::slider(true, f64::from(if *muted { 0.0 } else { *volume }), "Volume"));
    if let Some(p) = r.interact_pointer_pos() {
        *volume = ((p.x - slider.left()) / slider.width()).clamp(0.0, 1.0);
        *muted = *volume <= 0.0;
    }
    if r.has_focus() {
        let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
        for (k, d) in [(Key::ArrowLeft, -0.1), (Key::ArrowRight, 0.1)] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, k)) {
                *volume = (*volume + d).clamp(0.0, 1.0);
                *muted = *volume <= 0.0;
            }
        }
    }
    let v = if *muted { 0.0 } else { *volume };
    let p = ui.painter();
    let cy = slider.center().y;
    p.rect_filled(Rect::from_min_max(pos2(slider.left(), cy - 2.0), pos2(slider.right(), cy + 2.0)), 2, pal.muted.gamma_multiply(0.3));
    p.rect_filled(Rect::from_min_max(pos2(slider.left(), cy - 2.0), pos2(slider.left() + slider.width() * v, cy + 2.0)), 2, pal.accent);
    p.circle_filled(pos2(slider.left() + slider.width() * v, cy), 6.0, pal.text);
    if r.has_focus() {
        focus_ring(ui, pal, slider.shrink2(vec2(0.0, 6.0)), 4.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_clocks() {
        assert_eq!([0, 999, 61_000, 3_599_000, 3_725_000].map(clock), ["0:00", "0:00", "1:01", "59:59", "1:02:05"]);
    }

    #[test]
    fn the_caption_follows_the_player() {
        let st = |phase, pos_ms, total_ms, error: Option<&str>| Status { phase, pos_ms, total_ms, error: error.map(str::to_owned) };
        assert_eq!(caption(None), "Play to listen");
        assert_eq!(caption(Some(&st(Phase::Loading, 0, 0, None))), "Loading…");
        assert_eq!(caption(Some(&st(Phase::Playing, 65_000, 200_000, None))), "1:05 / 3:20");
        assert_eq!(caption(Some(&st(Phase::Ended, 0, 0, Some("This file is too large to play here.")))), "This file is too large to play here.");
    }

    #[test]
    fn only_small_audio_files_on_web_hosts_get_a_player() {
        let a = |name: &str, ct: Option<&str>, size: u64, url: &str| Attachment { filename: name.into(), content_type: ct.map(str::to_owned), size, url: url.into(), ..Default::default() };
        let cdn = "https://cdn.discordapp.com/attachments/1/2/x";
        assert!(is_audio(&a("song.flac", None, 5_000_000, cdn)));
        assert!(is_audio(&a("blob", Some("audio/mpeg"), 5_000_000, cdn)));
        assert!(!is_audio(&a("song.mp3", None, files::MAX_BYTES + 1, cdn)), "too large stays a chip");
        assert!(!is_audio(&a("SPOILER_song.mp3", None, 1, cdn)));
        assert!(!is_audio(&a("song.mp3", None, 1, "file:///etc/passwd")));
        assert!(!is_audio(&a("clip.mp4", Some("video/mp4"), 1, cdn)));
    }
}
