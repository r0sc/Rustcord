//! Voice & Video: input / output device (`ListVoiceDevices` when the page opens, ⟳ to list
//! again), input volume, input mode (voice activity with its threshold over my live level, or push-to-talk
//! with a captured key), mute / deafen, and the camera (`VideoCommand::ListCameras`; the pick
//! is what the call UI starts; its preview while it is on in a call). Commands go to the local voice task, no request is sent. The
//! choices are kept in `Settings` (this device) and re-sent at startup (`restore`).
//! OWNERSHIP: user-settings engineer (docs/SOCIAL_UI_DESIGN.md).

use super::{field_label, switch_row};
use crate::backend::{Command, CommandSender};
use crate::config::{InputProfile, Settings};
use crate::ui::call::menus::{device_icon, device_row};
use crate::ui::messages::Pal;
use crate::ui::{hint, section};
use crate::voice::InputMode;
use crate::voice::video::{VideoCommand, VideoKey, capture};
use egui::{Key, Modifiers, PointerButton, Rect, RichText, Sense, Stroke, vec2};

/// The page's per-opening state (the choices live in `Settings`).
#[derive(Default)]
pub(super) struct VoiceForm {
    /// Device lists were requested in this opening.
    listed: bool,
    /// Waiting for the push-to-talk key; `mods` = modifiers when it started (a newly held one
    /// counts as the key).
    capturing: Option<Modifiers>,
    /// The same for the Push to talk (priority) key.
    capturing_priority: Option<Modifiers>,
    /// A choice changed and is not saved yet (saved once no button is held, not per drag step).
    dirty: bool,
    /// The "Reset voice settings?" question is open.
    reset_ask: bool,
}

impl VoiceForm {
    pub(super) fn opened(&mut self) {
        self.listed = false;
        self.capturing = None;
        self.capturing_priority = None;
        self.reset_ask = demo("reset");
    }
}

/// Test hook (offline only): `RUSTCORD_VOICE_DEMO=reset` opens the reset question with the page,
/// `devices` lists sample devices (a headset, speakers, a microphone) instead of the real ones, `video` scrolls to the
/// Video hardware acceleration row.
fn demo(what: &str) -> bool {
    std::env::var_os("RUSTCORD_OFFLINE").is_some() && std::env::var("RUSTCORD_VOICE_DEMO").is_ok_and(|v| v.split(',').any(|w| w == what))
}

/// The input profiles with what each does here (no echo cancellation yet).
const PROFILES: [(InputProfile, &str, &str); 3] = [
    (InputProfile::VoiceIsolation, "Voice isolation", "Noise suppression and automatic gain control: for a room with a fan, keys or other people."),
    (InputProfile::Studio, "Studio", "No processing at all: your microphone as it is, for a quiet room and a good microphone."),
    (InputProfile::Custom, "Custom", "Choose noise suppression and gain control yourself."),
];

/// `Settings::keybinds` entry of the Push to talk (priority) key: its virtual-key code in decimal
/// (the page records keys by code, like push-to-talk, so it has no `Bind`).
const PRIORITY_NAME: &str = "priority_ptt";

/// The saved Push to talk (priority) key; 0 = none.
pub(in crate::ui) fn priority_key(s: &Settings) -> u16 {
    s.keybinds.get(PRIORITY_NAME).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn set_priority_key(s: &mut Settings, vk: u16) {
    if vk == 0 {
        s.keybinds.remove(PRIORITY_NAME);
    } else {
        s.keybinds.insert(PRIORITY_NAME.into(), vk.to_string());
    }
    crate::voice::audio::set_priority_key(vk);
}

/// The saved input mode (push-to-talk only with a key).
fn input_mode(s: &Settings) -> InputMode {
    match s.push_to_talk_key {
        vk if s.push_to_talk && vk != 0 => InputMode::PushToTalk { vk },
        _ => InputMode::VoiceActivity { threshold_db: s.voice_threshold_db },
    }
}

/// The quick Voice activity / Push to talk switch (voice panel, call bar): the mode to send, or None
/// when nothing changes or push to talk has no key yet (the caller opens the page to record one).
pub(in crate::ui) fn quick_mode(s: &Settings, push_to_talk: bool) -> Option<InputMode> {
    if s.push_to_talk == push_to_talk || (push_to_talk && s.push_to_talk_key == 0) {
        return None;
    }
    Some(if push_to_talk { InputMode::PushToTalk { vk: s.push_to_talk_key } } else { InputMode::VoiceActivity { threshold_db: s.voice_threshold_db } })
}

/// Applies `quick_mode`: saved settings and the voice task. True when it changed.
pub(in crate::ui) fn set_quick_mode(s: &mut Settings, push_to_talk: bool, cmd: &CommandSender) -> bool {
    let Some(mode) = quick_mode(s, push_to_talk) else { return false };
    s.push_to_talk = push_to_talk;
    cmd.send(Command::SetVoiceInputMode(mode));
    true
}

/// At startup: hands the saved devices and input mode to the voice task (local, no request).
pub(in crate::ui) fn restore(s: &Settings, cmd: &CommandSender) {
    crate::voice::audio::set_input_volume(s.voice_input_volume);
    crate::voice::audio::set_output_volume(s.voice_output_volume);
    crate::voice::soundboard::set_volume(s.soundboard_volume);
    crate::voice::audio::recover_ducking();
    crate::voice::audio::set_noise_suppression(s.noise_suppression);
    crate::voice::audio::set_agc(s.voice_agc);
    crate::voice::transport::qos::set_high_priority(s.voice_qos);
    crate::voice::audio::set_attenuation(s.voice_attenuation, s.attenuate_when_i_speak, s.attenuate_when_others_speak);
    crate::voice::audio::set_ptt_release(s.push_to_talk_release_ms);
    crate::voice::audio::set_auto_sensitivity(s.voice_auto_sensitivity);
    crate::voice::audio::set_priority_key(priority_key(s));
    crate::voice::video::codec::load_prefs();
    if s.voice_input.is_some() || s.voice_output.is_some() {
        cmd.send(Command::SetVoiceDevices { input: s.voice_input.clone(), output: s.voice_output.clone() });
    }
    if input_mode(s) != InputMode::default() {
        cmd.send(Command::SetVoiceInputMode(input_mode(s)));
    }
}

/// Reset voice settings, confirmed: the defaults go to `Settings`, the audio task and the devices (local, no request).
fn reset(s: &mut Settings, cmd: &CommandSender) {
    s.reset_voice();
    crate::voice::video::codec::set_hardware(true);
    crate::voice::video::codec::save_prefs();
    set_priority_key(s, 0);
    crate::voice::audio::set_input_volume(s.voice_input_volume);
    crate::voice::audio::set_output_volume(s.voice_output_volume);
    crate::voice::soundboard::set_volume(s.soundboard_volume);
    crate::voice::audio::set_noise_suppression(s.noise_suppression);
    crate::voice::audio::set_agc(s.voice_agc);
    crate::voice::transport::qos::set_high_priority(s.voice_qos);
    crate::voice::audio::set_attenuation(s.voice_attenuation, s.attenuate_when_i_speak, s.attenuate_when_others_speak);
    crate::voice::audio::set_ptt_release(s.push_to_talk_release_ms);
    crate::voice::audio::set_auto_sensitivity(s.voice_auto_sensitivity);
    cmd.send(Command::SetVoiceDevices { input: None, output: None });
    cmd.send(Command::SetVoiceInputMode(input_mode(s)));
}

/// The "Reset voice settings?" dialog; Esc closes only the question. True when the reset happened.
fn reset_dialog(ui: &mut egui::Ui, cx: &mut crate::ui::UiCx<'_>) -> bool {
    let esc = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let theme = cx.theme.clone();
    let resp = crate::ui::dialog(ui.ctx(), &theme, "rc_voice_reset", 440.0, "Reset voice settings?", |ui| {
        crate::ui::dialog_text(ui, &theme, "Devices, volumes, input mode, sensitivity and the other voice and video choices on this device go back to their defaults.");
        crate::ui::dialog_buttons(ui, &theme, "Reset", true, true)
    });
    let f = &mut cx.view.user_settings_ui.voice;
    match resp.inner {
        Some(true) => {
            f.reset_ask = false;
            reset(cx.settings, cx.cmd);
            cx.view.toast("Voice settings were reset.", false);
            true
        }
        Some(false) => {
            f.reset_ask = false;
            false
        }
        None => {
            f.reset_ask &= !(esc || resp.should_close());
            false
        }
    }
}

/// The page. True when `Settings` should be saved now.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut crate::ui::UiCx<'_>) -> bool {
    let pal = Pal::new(cx.theme);
    let f = &mut cx.view.user_settings_ui.voice;
    if !f.listed {
        f.listed = true;
        cx.cmd.send(Command::ListVoiceDevices);
        if capture::SUPPORTED {
            cx.cmd.send(Command::Video(VideoCommand::ListCameras));
        }
    }

    if demo("devices") {
        let names = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect();
        cx.state.voice.inputs = names(&["Headset Microphone (USB Audio)", "Microphone Array (Realtek Audio)"]);
        cx.state.voice.outputs = names(&["Headphones (USB Audio)", "Speakers (Realtek Audio)", "Monitor (HDMI)"]);
    }
    // Devices: two columns when there is room.
    let v = &cx.state.voice;
    let s = &mut *cx.settings;
    let mut devices = false;
    let w = ui.available_width();
    let two = w >= 460.0;
    let col = if two { (w - 52.0) / 2.0 } else { w - 40.0 };
    let row = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
        for (label, list, pick) in [("Input device", &v.inputs, &mut s.voice_input), ("Output device", &v.outputs, &mut s.voice_output)] {
            let output = label.starts_with("Output");
            ui.vertical(|ui| {
                ui.set_width(col);
                field_label(ui, &pal, label);
                // The closed box has the icon too: painted into the room the em spaces leave in front of the name.
                let shown = format!("\u{2003}\u{2002}{}", pick.as_deref().unwrap_or("Default"));
                let boxed = egui::ComboBox::from_id_salt(("rc_voice_dev", label)).width(col).selected_text(shown).icon(super::combo_icon).show_ui(ui, |ui| {
                    for name in std::iter::once(None).chain(list.iter().map(Some)) {
                        let text = name.map(String::as_str);
                        if device_row(ui, device_icon(text, output), text.unwrap_or("Default"), pick.as_deref() == text, pal.text) {
                            let changed = pick.as_deref() != text;
                            *pick = text.map(str::to_owned);
                            devices |= changed;
                            ui.close();
                        }
                    }
                });
                let r = boxed.response.rect;
                let icon = device_icon(pick.as_deref(), output);
                crate::ui::icons::paint(ui.painter(), icon, egui::Rect::from_center_size(egui::pos2(r.left() + 8.0 + 8.0, r.center().y), vec2(16.0, 16.0)), pal.muted, pal.tk.raised);
            });
        }
        if crate::ui::messages::vector_button(ui, &pal, crate::ui::icons::Icon::Refresh, "Refresh devices", 28.0, false, pal.text).clicked() {
            cx.cmd.send(Command::ListVoiceDevices);
            if capture::SUPPORTED {
                cx.cmd.send(Command::Video(VideoCommand::ListCameras));
            }
        }
    };
    // Stacked when narrow: a wrapping row does not wrap a sized `vertical` child.
    if two {
        ui.horizontal_wrapped(row);
    } else {
        ui.vertical(row);
    }
    if devices {
        cx.cmd.send(Command::SetVoiceDevices { input: s.voice_input.clone(), output: s.voice_output.clone() });
        f.dirty = true;
    }

    // Volumes: side by side under their devices, stacked when narrow, like the row above.
    ui.add_space(16.0);
    let slider_w = (col - 76.0).max(120.0);
    let (mut input_changed, mut output_changed) = (false, false);
    let volumes = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
        ui.spacing_mut().slider_width = slider_w;
        ui.vertical(|ui| {
            ui.set_width(col);
            field_label(ui, &pal, "Input volume");
            input_changed = ui.add(egui::Slider::new(&mut s.voice_input_volume, 0..=crate::voice::audio::MAX_INPUT_VOLUME).suffix(" %")).changed();
        });
        ui.vertical(|ui| {
            ui.set_width(col);
            field_label(ui, &pal, "Output volume");
            output_changed = ui.add(egui::Slider::new(&mut s.voice_output_volume, 0..=crate::voice::audio::MAX_OUTPUT_VOLUME).suffix(" %")).changed();
        });
    };
    if two {
        ui.horizontal_wrapped(volumes);
    } else {
        ui.vertical(volumes);
    }
    // Live, also in a call: the audio thread reads them for every frame.
    if input_changed {
        crate::voice::audio::set_input_volume(s.voice_input_volume);
        f.dirty = true;
    }
    if output_changed {
        crate::voice::audio::set_output_volume(s.voice_output_volume);
        f.dirty = true;
    }

    section(ui, cx.theme, "Soundboard");
    hint(ui, cx.theme, "How loud the sounds other people play in a call are for you. 0 % mutes them.");
    ui.add_space(8.0);
    field_label(ui, &pal, "Soundboard volume");
    ui.spacing_mut().slider_width = slider_w;
    if ui.add(egui::Slider::new(&mut s.soundboard_volume, 0..=100).suffix(" %")).changed() {
        crate::voice::soundboard::set_volume(s.soundboard_volume);
        f.dirty = true;
    }

    section(ui, cx.theme, "Mic test");
    hint(ui, cx.theme, "Say something and hear yourself through your output device, with noise suppression and your volumes applied. Headphones keep it from echoing.");
    ui.add_space(8.0);
    mic_test(ui, cx.cmd, &pal, cx.theme.colors.code_background.to_color32(), v.level, v.channel_id.is_some());

    section(ui, cx.theme, "Input mode");
    let old_mode = input_mode(s);
    let mut mode = old_mode;
    // Two radio rows, 8 px apart; the unselected one ringed so it reads on dark pages.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.5, pal.tk.edge);
        let va = InputMode::VoiceActivity { threshold_db: s.voice_threshold_db };
        if ui.radio(matches!(mode, InputMode::VoiceActivity { .. }), "Voice activity").clicked() {
            mode = va;
        }
        if ui.radio(matches!(mode, InputMode::PushToTalk { .. }), "Push to talk").clicked() && !matches!(mode, InputMode::PushToTalk { .. }) {
            if s.push_to_talk_key == 0 {
                // No key yet: ask for one first; the mode switches once it is pressed.
                f.capturing = Some(ui.input(|i| i.modifiers));
            } else {
                mode = InputMode::PushToTalk { vk: s.push_to_talk_key };
            }
        }
    });
    if let Some(ch) = v.channel_id.filter(|c| !cx.state.can_use_vad(*c)) {
        hint(ui, cx.theme, &format!("You don't have permission to use voice activity in {}, so you need push to talk to be heard there.", cx.state.channel_name(ch)));
    }
    ui.add_space(16.0);
    match &mut mode {
        InputMode::VoiceActivity { threshold_db } => {
            // Live, also in a call: the audio thread reads the flag for every frame.
            if switch_row(ui, cx.theme, "Automatically determine input sensitivity", Some("Rustcord follows the noise in your room and opens the mic for louder sounds."), &mut s.voice_auto_sensitivity) {
                crate::voice::audio::set_auto_sensitivity(s.voice_auto_sensitivity);
                f.dirty = true;
            }
            ui.add_space(8.0);
            field_label(ui, &pal, "Input sensitivity");
            // Inactive while the automatic threshold is on; the meter still shows the level.
            ui.add_enabled_ui(!s.voice_auto_sensitivity, |ui| sensitivity(ui, &pal, threshold_db, s.voice_auto_sensitivity, (v.channel_id.is_some() || crate::voice::audio::mic_testing()).then_some(v.level)));
        }
        InputMode::PushToTalk { .. } => {}
    }
    if matches!(mode, InputMode::PushToTalk { .. }) || f.capturing.is_some() {
        field_label(ui, &pal, "Shortcut");
        let label = match f.capturing {
            Some(_) => "Press a key…".to_owned(),
            None => key_name(s.push_to_talk_key),
        };
        let resp = ui.add(egui::Button::new(RichText::new(label).color(pal.text)).min_size(vec2(160.0, 32.0)).selected(f.capturing.is_some()));
        let resp = resp.on_hover_text(if f.capturing.is_some() { "Esc cancels" } else { "Record a key" });
        if resp.clicked() && f.capturing.is_none() {
            f.capturing = Some(ui.input(|i| i.modifiers));
        } else if let Some(start) = f.capturing {
            match capture(ui, start) {
                Some(Some(vk)) => {
                    (s.push_to_talk_key, f.capturing) = (vk, None);
                    mode = InputMode::PushToTalk { vk };
                }
                Some(None) => f.capturing = None,
                None => {}
            }
        }
        if !cfg!(windows) {
            hint(ui, cx.theme, "Push to talk works while the Rustcord window is in front.");
        }
        ui.add_space(8.0);
        field_label(ui, &pal, "Push to talk release delay");
        ui.spacing_mut().slider_width = slider_w;
        // Live, also in a call: the audio thread reads it for every frame.
        if ui.add(egui::Slider::new(&mut s.push_to_talk_release_ms, 0..=crate::voice::audio::MAX_PTT_RELEASE_MS).suffix(" ms").step_by(10.0)).changed() {
            crate::voice::audio::set_ptt_release(s.push_to_talk_release_ms);
            f.dirty = true;
        }
    }
    if mode != old_mode {
        match mode {
            InputMode::VoiceActivity { threshold_db } => (s.push_to_talk, s.voice_threshold_db) = (false, threshold_db),
            InputMode::PushToTalk { vk } => (s.push_to_talk, s.push_to_talk_key) = (true, vk),
        }
        f.dirty = true;
        cx.cmd.send(Command::SetVoiceInputMode(mode));
    }

    priority_row(ui, cx.theme, s, f, &pal);

    section(ui, cx.theme, "Microphone and sound");
    let (old_mute, old_deaf) = (cx.view.self_mute, cx.view.self_deaf);
    // Shown like the user panel: deafened counts as muted.
    let (mut mute, mut deaf) = (old_mute || old_deaf, old_deaf);
    let m = switch_row(ui, cx.theme, "Mute", None, &mut mute);
    let d = switch_row(ui, cx.theme, "Deafen", None, &mut deaf);
    if m || d {
        let (mute, deaf) = crate::ui::sidebar::toggle_voice(old_mute, old_deaf, m);
        (cx.view.self_mute, cx.view.self_deaf) = (mute, deaf);
        if deaf != old_deaf {
            cx.cmd.send(Command::SetSelfDeaf(deaf));
        }
        if mute != old_mute {
            cx.cmd.send(Command::SetSelfMute(mute));
        }
    }

    section(ui, cx.theme, "Input profile");
    let old_profile = s.input_profile;
    let mut profile = old_profile;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.5, pal.tk.edge);
        for (p, label, text) in PROFILES {
            if ui.radio(profile == p, label).clicked() {
                profile = p;
            }
            hint(ui, cx.theme, text);
        }
    });
    if profile != old_profile {
        s.set_input_profile(profile);
        // Live, also in a call: the audio thread reads the flags for every frame.
        crate::voice::audio::set_noise_suppression(s.noise_suppression);
        crate::voice::audio::set_agc(s.voice_agc);
        cx.view.user_settings_ui.voice.dirty = true;
    }
    if s.input_profile == InputProfile::Custom {
        ui.add_space(8.0);
        let ns = switch_row(ui, cx.theme, "Noise suppression", Some("Takes keyboard clicks, fans and other background sound out of your voice before it is sent. Also a button in the voice panel."), &mut s.noise_suppression);
        let agc = switch_row(ui, cx.theme, "Automatic gain control", Some("Levels your voice so quiet and loud speech reach others at a similar volume."), &mut s.voice_agc);
        if ns || agc {
            crate::voice::audio::set_noise_suppression(s.noise_suppression);
            crate::voice::audio::set_agc(s.voice_agc);
            cx.view.user_settings_ui.voice.dirty = true;
        }
    }

    section(ui, cx.theme, "Advanced");
    // Read when the next voice connection opens.
    if switch_row(ui, cx.theme, "High packet priority", Some("Asks your network to treat voice packets as urgent. Applies to the next call you join."), &mut cx.settings.voice_qos) {
        crate::voice::transport::qos::set_high_priority(cx.settings.voice_qos);
        cx.view.user_settings_ui.voice.dirty = true;
    }
    // Read by the call view each frame.
    if switch_row(ui, cx.theme, "Warn when my microphone is silent", Some("A notice above the call controls when an open microphone has sent no sound for a while."), &mut cx.settings.silence_notice) {
        cx.view.user_settings_ui.voice.dirty = true;
    }

    if cfg!(windows) {
        section(ui, cx.theme, "Attenuation");
        hint(ui, cx.theme, "Lowers the volume of other apps while people talk, and puts it back right after. 0 % is off.");
        ui.add_space(8.0);
        let s = &mut *cx.settings;
        let mut changed = false;
        field_label(ui, &pal, "Attenuation strength");
        ui.spacing_mut().slider_width = slider_w;
        changed |= ui.add(egui::Slider::new(&mut s.voice_attenuation, 0..=100).suffix(" %")).changed();
        changed |= switch_row(ui, cx.theme, "When I speak", None, &mut s.attenuate_when_i_speak);
        changed |= switch_row(ui, cx.theme, "When others speak", None, &mut s.attenuate_when_others_speak);
        if changed {
            crate::voice::audio::set_attenuation(s.voice_attenuation, s.attenuate_when_i_speak, s.attenuate_when_others_speak);
            cx.view.user_settings_ui.voice.dirty = true;
        }
    }

    section(ui, cx.theme, "Video");
    field_label(ui, &pal, "Camera");
    if !capture::SUPPORTED {
        hint(ui, cx.theme, capture::NO_CAMERA);
        let f = &mut cx.view.user_settings_ui.voice;
        let save = f.dirty && !ui.input(|i| i.pointer.any_down());
        f.dirty &= !save;
        return save;
    }
    let cams = &cx.state.voice.video.cameras;
    let camera = &mut cx.settings.camera;
    let shown = camera.as_deref().and_then(|id| cams.iter().find(|c| c.id == id)).map_or("Default", |c| c.name.as_str());
    let mut picked = false;
    egui::ComboBox::from_id_salt("rc_camera").width(col.min(ui.available_width())).selected_text(shown).icon(super::combo_icon).show_ui(ui, |ui| {
        picked |= ui.selectable_value(camera, None, "Default").changed();
        for c in cams {
            if ui.selectable_label(camera.as_deref() == Some(c.id.as_str()), &c.name).clicked() {
                *camera = Some(c.id.clone());
                picked = true;
            }
        }
    });
    // Test video: my camera in the tile below without a call (`StartCameraPreview`, nothing is sent); in
    // a call with the camera on, the call's own preview shows in the same tile.
    let in_call = cx.state.voice.video.camera_on;
    // `RUSTCORD_CALL_DEMO=camtest` (offline, with a voice channel open): a test running on a synthetic frame, no device.
    let demo = crate::ui::call::demo_wants("camtest");
    let testing = crate::voice::video::camera_preview() || demo;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let (kind, label) = if testing { (crate::ui::messages::Btn::Secondary, "Stop test video") } else { (crate::ui::messages::Btn::Primary, "Test video") };
        if crate::ui::messages::button(ui, &pal, kind, label, !in_call).on_disabled_hover_text("Your camera is on in the call.").clicked() && !demo {
            crate::voice::video::set_camera_preview(!testing);
            cx.cmd.send(Command::Video(if testing { VideoCommand::StopCameraPreview } else { VideoCommand::StartCameraPreview { device: cx.settings.camera.clone() } }));
        }
    });
    // A camera picked while testing: the test follows it.
    if picked && testing {
        cx.cmd.send(Command::Video(VideoCommand::StartCameraPreview { device: cx.settings.camera.clone() }));
    }
    ui.add_space(8.0);
    let pw = col.min(ui.available_width()).min(360.0);
    let (rect, _) = ui.allocate_exact_size(vec2(pw, pw * 9.0 / 16.0), Sense::hover());
    let me = cx.state.me.as_ref().map(|u| VideoKey::User(u.id)).filter(|_| in_call || testing);
    // Scrolled out of view: not painted, so `call::sync` stops the preview frames.
    let live = me.as_ref().filter(|_| ui.is_rect_visible(rect)).is_some_and(|k| crate::ui::call::paint_video(ui.painter(), &mut cx.view.call_ui, k, rect, true));
    if !live {
        ui.painter().rect_filled(rect, pal.card_radius(), cx.theme.colors.sidebar.to_color32());
        let camera = egui::Rect::from_center_size(rect.center() - vec2(0.0, 10.0), egui::Vec2::splat(32.0));
        crate::ui::icons::paint(ui.painter(), crate::ui::icons::Icon::Camera, camera, pal.muted, cx.theme.colors.sidebar.to_color32());
        let text = if me.is_some() { "Starting camera…" } else { "Press Test video to see your camera" };
        ui.painter().text(rect.center() + vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(pal.meta()), pal.muted);
    }
    if cfg!(windows) {
        crate::voice::video::codec::probe(ui.ctx());
        ui.add_space(12.0);
        let mut on = crate::voice::video::codec::hardware();
        let hint = hardware_hint(crate::voice::video::codec::hardware_names());
        if switch_row(ui, cx.theme, "Video hardware acceleration", Some(&hint), &mut on) {
            crate::voice::video::codec::set_hardware(on);
            crate::voice::video::codec::save_prefs();
        }
        if self::demo("video") {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
    }
    let f = &mut cx.view.user_settings_ui.voice;
    f.dirty |= picked;
    let save = f.dirty && !ui.input(|i| i.pointer.any_down());
    f.dirty &= !save;
    save
}

/// The video hardware acceleration row's description: what it does, and what this computer offers.
fn hardware_hint(found: Option<&(Option<String>, Option<String>)>) -> String {
    let base = "Uses your graphics card to encode your camera and stream and to decode other people's video, so calls cost less processor time. Applies to the next video you start or watch; Rustcord switches to the processor by itself if the card fails.";
    match found {
        None => format!("{base} Looking for your graphics card's video support…"),
        Some((None, None)) => format!("{base} No hardware video encoder or decoder was found: the processor does the work."),
        Some((enc, dec)) => {
            let name = |n: &Option<String>| n.clone().unwrap_or_else(|| "the processor".into());
            let more = if dec.is_some() { " With it up to 12 videos can be shown at once." } else { "" };
            format!("{base} Encoding: {}. Decoding: {}.{more}", name(enc), name(dec))
        }
    }
}

/// Push to talk (priority): a key held to speak as a priority speaker. It works in a server voice
/// channel where I have the Priority Speaker permission; everyone else is lowered while I talk.
fn priority_row(ui: &mut egui::Ui, theme: &crate::theme::Theme, s: &mut Settings, f: &mut VoiceForm, pal: &Pal) {
    section(ui, theme, "Push to talk (priority)");
    hint(ui, theme, "Hold this key to talk as a priority speaker: everyone else in the voice channel is lowered while you do. It needs the Priority Speaker permission in that channel.");
    ui.add_space(8.0);
    if !cfg!(windows) {
        // No global key state there: the window's own keys (`set_priority_held`), as push to talk.
        hint(ui, theme, "It works while the Rustcord window is in front.");
    }
    let vk = priority_key(s);
    let label = if f.capturing_priority.is_some() { "Press a key…".to_owned() } else { key_name(vk) };
    ui.horizontal(|ui| {
        let btn = egui::Button::new(RichText::new(label).color(pal.text)).min_size(vec2(160.0, 32.0)).selected(f.capturing_priority.is_some());
        let resp = ui.add(btn).on_hover_text(if f.capturing_priority.is_some() { "Esc cancels" } else { "Record a key" });
        if resp.clicked() && f.capturing_priority.is_none() {
            f.capturing_priority = Some(ui.input(|i| i.modifiers));
        } else if let Some(start) = f.capturing_priority {
            match capture(ui, start) {
                Some(Some(vk)) => {
                    f.capturing_priority = None;
                    set_priority_key(s, vk);
                    f.dirty = true;
                }
                Some(None) => f.capturing_priority = None,
                None => {}
            }
        }
        if vk != 0 && crate::ui::messages::vector_button(ui, pal, crate::ui::icons::Icon::Reset, "Remove the key", 28.0, false, pal.text).clicked() {
            set_priority_key(s, 0);
            f.dirty = true;
        }
    });
}

/// Let's check / Stop testing, and while it runs the level of what the microphone hears. The test
/// ends with the page (`ui::call::sync`). In a call it mutes and deafens me, which the hint says.
fn mic_test(ui: &mut egui::Ui, cmd: &CommandSender, pal: &Pal, track: egui::Color32, level: f32, in_call: bool) {
    // `RUSTCORD_VOICE_DEMO=mictest` (offline): the running state with a fixed level, no device opened.
    let shown_demo = demo("mictest");
    let (testing, level) = (crate::voice::audio::mic_testing() || shown_demo, if shown_demo { 0.62 } else { level });
    ui.horizontal(|ui| {
        let kind = if testing { crate::ui::messages::Btn::Secondary } else { crate::ui::messages::Btn::Primary };
        if crate::ui::messages::button(ui, pal, kind, if testing { "Stop testing" } else { "Let's check" }, true).clicked() && !shown_demo {
            crate::voice::audio::set_mic_testing(!testing);
            cmd.send(Command::MicTest(!testing));
        }
        if testing {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(240.0), 8.0), Sense::hover());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Microphone level"));
            ui.painter().rect_filled(rect, 4.0, track);
            let fill = Rect::from_min_size(rect.min, vec2(rect.width() * level.clamp(0.0, 1.0), rect.height()));
            ui.painter().rect_filled(fill, 4.0, pal.tk.positive);
        }
    });
    if testing && in_call {
        ui.add_space(4.0);
        ui.label(RichText::new("You are muted and deafened in the call while this runs.").size(pal.meta()).color(pal.muted));
    }
}

/// The last section, as in Discord: Reset voice settings, with its question.
pub(super) fn reset_section(ui: &mut egui::Ui, cx: &mut crate::ui::UiCx<'_>, pal: &Pal) -> bool {
    section(ui, cx.theme, "Reset");
    hint(ui, cx.theme, "Puts every voice and video choice on this device back to its default.");
    ui.add_space(8.0);
    if crate::ui::messages::button(ui, pal, crate::ui::messages::Btn::Danger, "Reset voice settings", true).clicked() {
        cx.view.user_settings_ui.voice.reset_ask = true;
    }
    if cx.view.user_settings_ui.voice.reset_ask {
        let done = reset_dialog(ui, cx);
        cx.view.user_settings_ui.voice.dirty |= done;
    }
    let f = &mut cx.view.user_settings_ui.voice;
    let save = f.dirty && !ui.input(|i| i.pointer.any_down());
    f.dirty &= !save;
    save
}

/// Threshold slider (-100..=0 dB) over my live input level (`level` 0..=1 on the same scale;
/// None outside a call). True when changed.
fn sensitivity(ui: &mut egui::Ui, pal: &Pal, db: &mut f32, auto: bool, level: Option<f32>) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(w - 16.0, 8.0));
    let x_of = |db: f32| egui::lerp(track.left()..=track.right(), (db + 100.0) / 100.0);
    let mut changed = false;
    if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
        let new = (((p.x - track.left()) / track.width()).clamp(0.0, 1.0) * 100.0 - 100.0).round();
        changed = new != *db;
        *db = new;
    }
    let p = ui.painter();
    if auto {
        // Rustcord sets the threshold itself: no manual one is shown, only the level.
        p.rect_filled(track, 4.0, pal.tk.rule);
        if let Some(l) = level {
            let lx = egui::lerp(track.left()..=track.right(), l.clamp(0.0, 1.0));
            p.rect_filled(Rect::from_min_max(track.min, egui::pos2(lx, track.max.y)), 4.0, pal.text.gamma_multiply(0.5));
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, false, "Input level"));
        return false;
    }
    // Below the threshold amber, above it green (transmitting), like Discord's bar.
    p.rect_filled(Rect::from_min_max(track.min, egui::pos2(x_of(*db), track.max.y)), 4.0, pal.tk.attention.gamma_multiply(0.7));
    p.rect_filled(Rect::from_min_max(egui::pos2(x_of(*db), track.min.y), track.max), 4.0, pal.tk.positive.gamma_multiply(0.7));
    if let Some(l) = level {
        let lx = egui::lerp(track.left()..=track.right(), l.clamp(0.0, 1.0));
        p.rect_filled(Rect::from_min_max(track.min, egui::pos2(lx, track.max.y)), 4.0, pal.text.gamma_multiply(0.5));
    }
    let knob = egui::pos2(x_of(*db), track.center().y);
    p.circle(knob, 9.0, egui::Color32::WHITE, Stroke::new(1.0, pal.line()));
    let resp = resp.on_hover_text(format!("{:.0} dB", *db));
    resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*db), "Input sensitivity"));
    changed
}

/// One frame of key capture: Some(Some(vk)) = a key was pressed, Some(None) = cancelled (Esc,
/// consumed so the layer stays open), None = still waiting.
fn capture(ui: &mut egui::Ui, start: Modifiers) -> Option<Option<u16>> {
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            return Some(None);
        }
        for ev in &i.events {
            match ev {
                egui::Event::Key { key, pressed: true, .. } if let Some(vk) = vk_code(*key) => return Some(Some(vk)),
                egui::Event::PointerButton { button: PointerButton::Extra1, pressed: true, .. } => return Some(Some(0x05)),
                egui::Event::PointerButton { button: PointerButton::Extra2, pressed: true, .. } => return Some(Some(0x06)),
                _ => {}
            }
        }
        // Modifiers alone send no key event: a newly held one is the key.
        let m = i.modifiers;
        [(m.shift && !start.shift, 0x10), (m.ctrl && !start.ctrl, 0x11), (m.alt && !start.alt, 0x12)]
            .into_iter()
            .find(|(new, _)| *new)
            .map(|(_, vk)| Some(vk))
    })
}

/// Windows virtual-key code of an egui key (letters, digits, F1-F24, navigation, US punctuation).
fn vk_code(key: Key) -> Option<u16> {
    use Key::*;
    let (k, between) = (key as u16, |a: Key, b: Key| (a as u16..=b as u16).contains(&(key as u16)));
    Some(match key {
        _ if between(A, Z) => 0x41 + k - A as u16,
        _ if between(Num0, Num9) => 0x30 + k - Num0 as u16,
        _ if between(F1, F24) => 0x70 + k - F1 as u16,
        Space => 0x20,
        Tab => 0x09,
        Backspace => 0x08,
        Enter => 0x0D,
        Insert => 0x2D,
        Delete => 0x2E,
        Home => 0x24,
        End => 0x23,
        PageUp => 0x21,
        PageDown => 0x22,
        ArrowLeft => 0x25,
        ArrowUp => 0x26,
        ArrowRight => 0x27,
        ArrowDown => 0x28,
        Backtick => 0xC0,
        Minus => 0xBD,
        Equals => 0xBB,
        OpenBracket => 0xDB,
        CloseBracket => 0xDD,
        Backslash => 0xDC,
        Semicolon => 0xBA,
        Quote => 0xDE,
        Comma => 0xBC,
        Period => 0xBE,
        Slash => 0xBF,
        _ => return None,
    })
}

/// The push-to-talk key `vk` is held in this window's input (Linux, macOS: no global key state).
#[cfg_attr(windows, allow(dead_code))]
pub(super) fn key_held(i: &egui::InputState, vk: u16) -> bool {
    match vk {
        0 => false,
        0x05 => i.pointer.button_down(PointerButton::Extra1),
        0x06 => i.pointer.button_down(PointerButton::Extra2),
        0x10 => i.modifiers.shift,
        0x11 => i.modifiers.ctrl,
        0x12 => i.modifiers.alt,
        _ => Key::ALL.iter().find(|k| vk_code(**k) == Some(vk)).is_some_and(|k| i.key_down(*k)),
    }
}

fn key_name(vk: u16) -> String {
    match vk {
        0 => "Record keybind".into(),
        0x05 => "Mouse 4".into(),
        0x06 => "Mouse 5".into(),
        0x10 => "Shift".into(),
        0x11 => "Ctrl".into(),
        0x12 => "Alt".into(),
        _ => Key::ALL.iter().find(|k| vk_code(**k) == Some(vk)).map_or_else(|| format!("Key {vk:#04x}"), |k| k.symbol_or_name().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_row_says_what_this_computer_offers() {
        assert!(hardware_hint(None).ends_with("video support…"));
        assert!(hardware_hint(Some(&(None, None))).contains("the processor does the work"));
        let both = hardware_hint(Some(&(Some("AMD encoder".into()), None)));
        assert!(both.ends_with("Encoding: AMD encoder. Decoding: the processor."), "{both}");
        let dec = hardware_hint(Some(&(None, Some("GPU decoder".into()))));
        assert!(dec.ends_with("Decoding: GPU decoder. With it up to 12 videos can be shown at once."), "{dec}");
    }

    #[test]
    fn virtual_key_codes() {
        assert_eq!(vk_code(Key::A), Some(0x41));
        assert_eq!(vk_code(Key::Z), Some(0x5A));
        assert_eq!(vk_code(Key::Num0), Some(0x30));
        assert_eq!(vk_code(Key::Num9), Some(0x39));
        assert_eq!(vk_code(Key::F1), Some(0x70));
        assert_eq!(vk_code(Key::F24), Some(0x87));
        assert_eq!(vk_code(Key::Backtick), Some(0xC0));
        assert_eq!(vk_code(Key::Escape), None);
        assert_eq!(key_name(0x56), "V");
        assert_eq!(key_name(0x05), "Mouse 4");
        assert_eq!(key_name(0), "Record keybind");
    }

    #[test]
    fn quick_mode_switches_and_push_to_talk_needs_a_key() {
        let mut s = Settings { voice_threshold_db: -42.0, ..Settings::default() };
        assert_eq!(quick_mode(&s, false), None, "already voice activity");
        assert_eq!(quick_mode(&s, true), None, "no key recorded yet");
        s.push_to_talk_key = 0x56;
        assert_eq!(quick_mode(&s, true), Some(InputMode::PushToTalk { vk: 0x56 }));
        s.push_to_talk = true;
        assert_eq!(quick_mode(&s, true), None);
        assert_eq!(quick_mode(&s, false), Some(InputMode::VoiceActivity { threshold_db: -42.0 }));
    }
    #[test]
    fn push_to_talk_key_from_window_input() {
        let ctx = egui::Context::default();
        let held = |events: Vec<egui::Event>, vk: u16| {
            let mut out = false;
            ctx.run_pass(egui::RawInput { events, ..Default::default() }, |ctx| out = ctx.input(|i| key_held(i, vk))).drop_without_applying_deltas();
            out
        };
        let key = |pressed| egui::Event::Key { key: Key::V, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        assert!(held(vec![key(true)], 0x56), "V down");
        assert!(held(vec![], 0x56), "still held");
        assert!(!held(vec![], 0x41), "another key");
        assert!(!held(vec![key(false)], 0x56), "released");
        assert!(!held(vec![], 0));
    }
}
