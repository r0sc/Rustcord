//! The rows of a person's menu that only change what this device hears (`voice::levels`): User
//! volume and Mute for you only, and on a Go Live tile Stream volume and Mute. Local first;
//! Discord's synced audio settings come later.

use super::*;
use crate::voice::levels;

/// Someone else in the call I am in (their menu offers the rows below).
pub(in crate::ui) fn in_my_call(state: &AppState, user: Id) -> bool {
    let with_me = state.voice.channel_id.is_some_and(|ch| state.voice_states.get(&ch).is_some_and(|u| u.contains_key(&user)));
    with_me && state.me.as_ref().is_some_and(|m| m.id != user)
}

fn save(cx: &mut UiCx<'_>) {
    cx.settings.publish();
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}

/// The volume slider row and the mute row of `user`'s voice (`stream` false) or stream.
fn rows(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id, stream: bool) {
    let level = levels::get(&cx.settings.user_audio, user);
    let (volume, muted) = if stream { (level.stream_volume, level.stream_muted) } else { (level.volume, level.muted) };
    let text = cx.theme.colors.text.to_color32();
    // Level with the text of the menu rows (their padding).
    const INDENT: f32 = 8.0;
    ui.horizontal(|ui| {
        ui.add_space(INDENT);
        ui.label(egui::RichText::new(if stream { "Stream volume" } else { "User volume" }).size(12.0).color(ui.visuals().weak_text_color()));
    });
    let mut v = volume.unwrap_or(100);
    ui.spacing_mut().slider_width = (ui.available_width() - 64.0 - INDENT).max(80.0);
    let resp = ui.horizontal(|ui| {
        ui.add_space(INDENT);
        ui.add_enabled(!muted, egui::Slider::new(&mut v, 0..=levels::MAX_VOLUME).suffix(" %"))
    }).inner;
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, if stream { "Stream volume" } else { "User volume" }));
    let (changed, done) = (resp.changed(), resp.drag_stopped() || (resp.changed() && !resp.dragged()));
    if changed {
        levels::update(&mut cx.settings.user_audio, user, |l| if stream { l.stream_volume = Some(v) } else { l.volume = Some(v) });
        cx.settings.publish();
        if done {
            save(cx);
        }
    } else if resp.drag_stopped() {
        save(cx);
    }
    let label = if stream { "Mute stream" } else { "Mute for you only" };
    if menu_item(ui, label, MenuIcon::Check(muted), text) {
        levels::update(&mut cx.settings.user_audio, user, |l| if stream { l.stream_muted = !muted } else { l.muted = !muted });
        cx.settings.publish();
        save(cx);
    }
}

/// In `user_menu`: User volume and Mute for you only for someone in my call. With VolumeBooster on,
/// its slider (up to 400 %) is the volume row and only the mute row is here.
pub(super) fn user_rows(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    if !in_my_call(cx.state, user) {
        return;
    }
    ui.separator();
    if crate::plugins::enabled(crate::plugins::Plugin::VolumeBooster) {
        let muted = levels::get(&cx.settings.user_audio, user).muted;
        if menu_item(ui, "Mute for you only", MenuIcon::Check(muted), cx.theme.colors.text.to_color32()) {
            levels::update(&mut cx.settings.user_audio, user, |l| l.muted = !muted);
            save(cx);
        }
    } else {
        rows(ui, cx, user, false);
    }
    ui.separator();
}

/// The right-click menu of someone's Go Live tile: their profile, Stream volume and Mute.
pub(in crate::ui) fn stream_context_menu(resp: &egui::Response, cx: &mut UiCx<'_>, user: Id, guild_id: Option<Id>, at: (egui::Pos2, Align2)) {
    egui::Popup::context_menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let max = ui.ctx().content_rect().height() - 28.0; // the menu frame adds its margin
        dark::menu(ui, cx, |ui, cx| {
            egui::ScrollArea::vertical().max_height(max).show(ui, |ui| {
                menu_setup(ui);
                if menu_item(ui, "Profile", MenuIcon::Glyph("👤"), cx.theme.colors.text.to_color32()) {
                    cx.view.open_profile_at(user, guild_id, at);
                }
                if in_my_call(cx.state, user) {
                    ui.separator();
                    rows(ui, cx, user, true);
                }
            });
        });
        let clicked = ui.ctx().data_mut(|d| d.remove_temp::<Option<egui::LayerId>>(super::super::messages::menu_click_id())).flatten();
        if clicked == Some(ui.layer_id()) {
            ui.close();
        }
    });
}
