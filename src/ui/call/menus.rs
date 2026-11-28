//! The ∨ menus of the call controls: the voice panel's microphone and headphones, and the call bar's camera,
//! microphone and headphones (Discord's arrows next to the buttons). Local only: a pick goes to the voice task
//! and is saved, like on the Voice & Video page.

use crate::backend::Command;
use crate::ui::UiCx;
use crate::ui::icons::{self, Icon};
use crate::ui::messages::{MenuIcon, menu_item, menu_setup};
use crate::voice::video::VideoCommand;
use egui::{Color32, Rect, RectAlign, Sense, Vec2, pos2, vec2};

/// The icon of a device in a list (app-028): a headset for names that say headset, headphones,
/// earbuds or AirPods, else a microphone (`output` false) or a speaker.
pub(in crate::ui) fn device_icon(name: Option<&str>, output: bool) -> Icon {
    let n = name.unwrap_or_default().to_lowercase();
    if ["headset", "headphone", "earphone", "earbud", "airpods", "hands-free", "handsfree"].iter().any(|k| n.contains(k)) {
        Icon::Headphones
    } else if output {
        Icon::Voice
    } else {
        Icon::Mic
    }
}

/// One device in a list: its icon, its name (cut to fit) and a tick on the picked one. True when
/// clicked or activated from the keyboard.
pub(in crate::ui) fn device_row(ui: &mut egui::Ui, icon: Icon, name: &str, selected: bool, text: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let tk = crate::theme::applied_tokens(ui.ctx());
    let hot = resp.hovered() || resp.has_focus();
    let muted = ui.visuals().weak_text_color();
    let fill = if hot { tk.hover } else { Color32::TRANSPARENT };
    let radius = ui.visuals().widgets.inactive.corner_radius;
    let p = ui.painter();
    p.rect_filled(rect, radius, fill);
    icons::paint(p, icon, Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0)), if hot { text } else { muted }, ui.visuals().window_fill.blend(fill));
    let g = crate::ui::one_line(ui, name, egui::FontId::new(ui.style().text_styles[&egui::TextStyle::Button].size, crate::theme::medium_family()), text, rect.width() - 32.0 - 36.0);
    let cut = g.elided;
    ui.painter().galley(pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0), g, text);
    if selected {
        icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(16.0)), text, ui.visuals().window_fill.blend(fill));
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, selected, name));
    // A cut name can be read in full: two endpoints of one dock begin alike.
    let resp = if cut { resp.on_hover_text(name) } else { resp };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn save(cx: &mut UiCx<'_>) {
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}

fn open_page(cx: &mut UiCx<'_>) {
    cx.view.settings_page = crate::ui::user_settings::Page::VoiceVideo;
    cx.view.settings_open = true;
}

/// The menu of the microphone / headphones (`output`) arrow: the devices of the last `ListVoiceDevices`,
/// Default first and the pick ticked, for the microphone the input mode (Voice activity / Push to talk),
/// the volume, then a link to Voice & Video. `align` puts it above (`TOP_START`) or beside its arrow.
pub(in crate::ui) fn device_menu(cx: &mut UiCx<'_>, chevron: &egui::Response, output: bool, align: RectAlign) {
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let (list, current) = if output { (&cx.state.voice.outputs, &cx.settings.voice_output) } else { (&cx.state.voice.inputs, &cx.settings.voice_input) };
    let ptt = cx.settings.push_to_talk && cx.settings.push_to_talk_key != 0;
    let noise_on = cx.settings.noise_suppression;
    let (mut pick, mut page, mut volume, mut mode, mut noise) = (None, false, false, None, false);
    // Close on a click outside only: a click on the slider must not close the menu, a row closes it by hand.
    egui::Popup::menu(chevron).align(align).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_setup(ui);
        ui.set_max_width(280.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.label(egui::RichText::new(if output { "Output device" } else { "Input device" }).size(12.0).color(muted));
        for name in std::iter::once(None).chain(list.iter().map(Some)) {
            let shown = name.map(String::as_str);
            if device_row(ui, device_icon(shown, output), shown.unwrap_or("Default"), current.as_ref() == name, text) {
                pick = Some(name.cloned());
                ui.close();
            }
        }
        if !output {
            ui.separator();
            ui.label(egui::RichText::new("Input mode").size(12.0).color(muted));
            for (label, push) in [("Voice activity", false), ("Push to talk", true)] {
                if menu_item(ui, label, MenuIcon::Glyph(if ptt == push { "✔" } else { "" }), text) {
                    mode = Some(push);
                    ui.close();
                }
            }
        }
        ui.separator();
        ui.label(egui::RichText::new(if output { "Output volume" } else { "Input volume" }).size(12.0).color(muted));
        let (value, max) = if output {
            (&mut cx.settings.voice_output_volume, crate::voice::audio::MAX_OUTPUT_VOLUME)
        } else {
            (&mut cx.settings.voice_input_volume, crate::voice::audio::MAX_INPUT_VOLUME)
        };
        // Indented like the row text, the value box ending on the icon column.
        // A fixed value box, so the menu keeps its width from 0 to 200 %.
        let pad = ui.spacing().button_padding.x;
        ui.spacing_mut().interact_size.x = 52.0;
        let sp = ui.spacing();
        let width = ui.available_width() - 2.0 * pad - sp.item_spacing.x - sp.interact_size.x;
        let r = ui
            .horizontal(|ui| {
                ui.add_space(pad);
                ui.spacing_mut().slider_width = width.max(60.0);
                ui.add(egui::Slider::new(value, 0..=max).suffix(" %"))
            })
            .inner;
        if r.changed() {
            if output {
                crate::voice::audio::set_output_volume(*value);
            } else {
                crate::voice::audio::set_input_volume(*value);
            }
        }
        // shortcut: saved when a drag ends or a click/typed value lands (a small toml write), not per drag frame.
        volume = r.drag_stopped() || (r.changed() && !r.dragged());
        if !output {
            ui.separator();
            let label = if noise_on { "Turn off noise suppression" } else { "Turn on noise suppression" };
            noise = menu_item(ui, label, MenuIcon::Icon(crate::ui::icons::Icon::NoiseSuppression), text);
            if noise {
                ui.close();
            }
        }
        ui.separator();
        page = menu_item(ui, "Voice settings", MenuIcon::Glyph("⚙"), text);
        if page {
            ui.close();
        }
    });
    let mut changed = volume;
    if noise {
        cx.settings.noise_suppression = !noise_on;
        cx.settings.keep_input_profile_honest();
        crate::voice::audio::set_noise_suppression(!noise_on);
        changed = true;
    }
    if let Some(name) = pick {
        *(if output { &mut cx.settings.voice_output } else { &mut cx.settings.voice_input }) = name;
        cx.cmd.send(Command::SetVoiceDevices { input: cx.settings.voice_input.clone(), output: cx.settings.voice_output.clone() });
        changed = true;
    }
    if let Some(push) = mode {
        if push && cx.settings.push_to_talk_key == 0 {
            // Push to talk needs a key: the page records one.
            page = true;
        } else {
            changed |= crate::ui::user_settings::set_quick_mode(cx.settings, push, cx.cmd);
        }
    }
    if changed {
        save(cx);
    }
    if page {
        open_page(cx);
    }
}

/// The menu of my own stream's tile: change what it shows (the picker in switch mode) or stop it.
pub(in crate::ui) fn my_stream_menu(cx: &mut UiCx<'_>, tile: &egui::Response) {
    let (text, danger) = (cx.theme.colors.text.to_color32(), cx.theme.colors.danger.to_color32());
    let (mut change, mut stop) = (false, false);
    egui::Popup::context_menu(tile).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_setup(ui);
        change = menu_item(ui, "Change window or screen", MenuIcon::Icon(Icon::Screen), text);
        if change {
            ui.close();
        }
        ui.separator();
        stop = menu_item(ui, "Stop streaming", MenuIcon::Icon(Icon::Close), danger);
        if stop {
            ui.close();
        }
    });
    if change {
        crate::ui::screen_share::open_switch(cx);
    }
    if stop {
        super::toggle_share(cx);
    }
}

/// The menu of the call bar's camera arrow: the cameras of the last `ListCameras`, Default first and the pick
/// ticked. A pick is saved; while the camera is on it switches over to it (`StartCamera` replaces the running one).
pub(in crate::ui) fn camera_menu(cx: &mut UiCx<'_>, chevron: &egui::Response) {
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let (cams, current) = (&cx.state.voice.video.cameras, &cx.settings.camera);
    let (mut pick, mut page) = (None, false);
    egui::Popup::menu(chevron).align(RectAlign::TOP_START).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_setup(ui);
        ui.set_max_width(280.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.label(egui::RichText::new("Camera").size(12.0).color(muted));
        if cams.is_empty() {
            ui.label(egui::RichText::new("No camera found").size(12.0).color(muted));
        }
        for cam in std::iter::once(None).chain(cams.iter().map(Some)) {
            let id = cam.map(|c| c.id.as_str());
            let glyph = if current.as_deref() == id { "✔" } else { "" };
            if menu_item(ui, cam.map_or("Default", |c| c.name.as_str()), MenuIcon::Glyph(glyph), text) {
                pick = Some(id.map(str::to_owned));
                ui.close();
            }
        }
        ui.separator();
        page = menu_item(ui, "Video settings", MenuIcon::Glyph("⚙"), text);
        if page {
            ui.close();
        }
    });
    if let Some(device) = pick {
        cx.settings.camera = device.clone();
        if cx.state.voice.video.camera_on {
            cx.cmd.send(Command::Video(VideoCommand::StartCamera { device }));
        }
        save(cx);
    }
    if page {
        open_page(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_get_a_headset_a_speaker_or_a_microphone() {
        assert_eq!(device_icon(Some("Headset Microphone (Logitech G435)"), false), Icon::Headphones);
        assert_eq!(device_icon(Some("Headphones (USB Audio)"), true), Icon::Headphones);
        assert_eq!(device_icon(Some("Speakers (Realtek Audio)"), true), Icon::Voice);
        assert_eq!(device_icon(Some("Microphone Array (Realtek Audio)"), false), Icon::Mic);
        assert_eq!(device_icon(None, true), Icon::Voice, "Default output");
        assert_eq!(device_icon(None, false), Icon::Mic, "Default input");
        assert_eq!(device_icon(Some("AirPods Pro"), true), Icon::Headphones);
    }
}
