//! The ∨ menus of the call controls: the voice panel's microphone and headphones, and the call bar's camera,
//! microphone and headphones (Discord's arrows next to the buttons). Local only: a pick goes to the voice task
//! and is saved, like on the Voice & Video page.

use crate::backend::Command;
use crate::ui::UiCx;
use crate::ui::messages::{MenuIcon, menu_item, menu_setup};
use crate::voice::video::VideoCommand;
use egui::RectAlign;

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
            let glyph = if current.as_ref() == name { "✔" } else { "" };
            if menu_item(ui, name.map_or("Default", String::as_str), MenuIcon::Glyph(glyph), text) {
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
