//! "Always preview video" (Voice & video > Video and streams, a synced switch): the camera button
//! opens a preview of my camera in a dialog first, and the camera goes live in the call only with
//! "Turn on camera". The preview is `VideoCommand::StartCameraPreview` (local, nothing is sent);
//! Cancel, Esc, the call ending or the camera starting elsewhere close it and release the camera.

use super::{CallUi, VideoKey, paint_video};
use crate::backend::Command;
use crate::ui::UiCx;
use crate::voice::video::{VideoCommand, capture, set_camera_preview};
use egui::{Rect, Sense, vec2};

/// Settings > Voice & video > Always preview video (synced, proto 5.5, off by default).
pub(in crate::ui) fn always_preview(state: &crate::state::AppState) -> bool {
    state.account.settings.proto_varint(5, &[5], false).is_some_and(|v| v != 0)
}

/// The camera button opens the preview first: the setting is on, the camera can be used here, and
/// the call's stage (where the dialog is drawn) is showing.
pub(super) fn wanted(cx: &UiCx<'_>) -> bool {
    capture::SUPPORTED && super::is_open(cx.state) && always_preview(cx.state)
}

/// Opens the dialog and starts the preview of the picked camera.
pub(super) fn open(cx: &mut UiCx<'_>) {
    cx.view.call_ui.cam_preview = true;
    set_camera_preview(true);
    cx.cmd.send(Command::Video(VideoCommand::ListCameras));
    cx.cmd.send(Command::Video(VideoCommand::StartCameraPreview { device: cx.settings.camera.clone() }));
}

/// Ends the preview: the dialog goes and the camera is released.
fn close(cx: &mut UiCx<'_>) {
    cx.view.call_ui.cam_preview = false;
    set_camera_preview(false);
    cx.cmd.send(Command::Video(VideoCommand::StopCameraPreview));
}

/// Whether the open dialog still makes sense: connected to the call, and the camera not on yet.
fn still_needed(connected: bool, camera_on: bool) -> bool {
    connected && !camera_on
}

/// The dialog, drawn by `stage` while `CallUi::cam_preview` is set.
pub(super) fn dialog(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    if !still_needed(cx.state.voice.connected, cx.state.voice.video.camera_on) {
        return close(cx);
    }
    let Some(me) = cx.state.me.as_ref().map(|u| VideoKey::User(u.id)) else { return };
    let theme = cx.theme.clone();
    let resp = crate::ui::dialog(ui.ctx(), &theme, "rc_cam_preview", 520.0, "Camera preview", |ui| {
        crate::ui::dialog_text(ui, &theme, "This is what others will see. Nothing is sent until you turn your camera on.");
        let w = ui.available_width();
        let mut picked = None;
        let cams = &cx.state.voice.video.cameras;
        let shown = cx.settings.camera.as_deref().and_then(|id| cams.iter().find(|c| c.id == id)).map_or("Default", |c| c.name.as_str());
        egui::ComboBox::from_id_salt("rc_cam_preview_pick").width(w).selected_text(shown).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
            if ui.selectable_label(cx.settings.camera.is_none(), "Default").clicked() {
                picked = Some(None);
            }
            for c in cams {
                if ui.selectable_label(cx.settings.camera.as_deref() == Some(c.id.as_str()), &c.name).clicked() {
                    picked = Some(Some(c.id.clone()));
                }
            }
        });
        let (rect, _) = ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0), Sense::hover());
        paint_frame(ui, cx, &me, rect);
        if let Some(device) = picked {
            cx.settings.camera = device.clone();
            if let Err(e) = cx.settings.save() {
                cx.view.toast(format!("Could not save settings: {e}"), true);
            }
            cx.cmd.send(Command::Video(VideoCommand::StartCameraPreview { device }));
        }
        crate::ui::dialog_buttons(ui, &theme, "Turn on camera", false, true)
    });
    match resp.inner {
        Some(true) => {
            // The device is released by the backend before the call's own capture opens it.
            cx.view.call_ui.cam_preview = false;
            set_camera_preview(false);
            cx.cmd.send(Command::Video(VideoCommand::StartCamera { device: cx.settings.camera.clone() }));
        }
        Some(false) => close(cx),
        None if resp.should_close() => close(cx),
        None => {}
    }
}

/// My preview frame letterboxed into `rect`, or the placeholder before the first frame.
fn paint_frame(ui: &mut egui::Ui, cx: &mut UiCx<'_>, me: &VideoKey, rect: Rect) {
    let live = ui.is_rect_visible(rect) && paint_video(ui.painter(), &mut cx.view.call_ui, me, rect, true);
    if !live {
        let c = &cx.theme.colors;
        ui.painter().rect_filled(rect, 8, c.code_background.to_color32());
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Starting camera…", egui::FontId::proportional(14.0), c.text_muted.to_color32());
    }
}

/// Whether the preview has to be running now: the Voice & video page shows its Test video, or this
/// dialog is open. `call::sync` stops it otherwise (the camera light must not stay on).
pub(super) fn needed(call: &CallUi, voice_page_open: bool) -> bool {
    call.cam_preview || voice_page_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_lives_while_connected_and_the_camera_is_off() {
        assert!(still_needed(true, false));
        assert!(!still_needed(false, false), "the call ended");
        assert!(!still_needed(true, true), "the camera was turned on");
    }

    #[test]
    fn the_preview_is_needed_by_the_page_or_the_dialog() {
        let mut call = CallUi::default();
        assert!(!needed(&call, false));
        assert!(needed(&call, true));
        call.cam_preview = true;
        assert!(needed(&call, false));
    }
}
