//! The call view's header: the channel icon and name, the LIVE note while I share, the chips (channel status,
//! Activity), the ⋯ menu and the window buttons.

use super::*;

/// Channel icon and name, the LIVE note while I share, and the chat toggle.
pub(super) fn header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id) {
    let rect = ui.max_rect();
    let (cy, size) = (rect.center().y, cx.theme.font.size);
    let icon = cx.state.channels.get(&ch).map_or((Icon::Voice, None), |c| icons::of(c, cx.state));
    icons::paint_channel(ui.painter(), icon, Rect::from_center_size(pos2(rect.left() + 26.0, cy), Vec2::splat(20.0)), FG_MUTED, STAGE);
    let popped = cx.view.call_ui.popout.inside;
    let toggle = Rect::from_center_size(pos2(rect.right() - 32.0, cy), Vec2::splat(32.0));
    // Right to left: the chat toggle (not in the call's own window, whose chat would be the open channel's), More options, the window buttons.
    let more_at = if popped { toggle } else { toggle.translate(vec2(-36.0, 0.0)) };
    let edge = more_at.left() - popout::buttons_w(popped);
    let left = rect.left() + 44.0;
    let g = one_line(ui, cx.state.channel_name(ch), bold(size + 1.5), FG, (edge - 28.0 - left).max(80.0));
    let x = left + g.size().x + 12.0;
    ui.painter().galley(pos2(left, cy - g.size().y / 2.0), g, FG);
    let mut x = x;
    if cx.state.voice.video.screen_share.is_some() {
        let w = live_pill(ui.painter(), pos2(x, cy), cx.theme.tokens().danger_fill);
        let pill = Rect::from_min_size(pos2(x, cy - 8.0), vec2(w, 16.0));
        ui.interact(pill, ui.make_persistent_id("call_live"), Sense::hover()).on_hover_text("You are sharing your screen");
        x += w + 8.0;
    }
    hang::chips(ui, cx, ch, x, cy, edge - 8.0);
    let more = stage_button(ui, more_at, "call_more", Icon::More, "More options", false);
    view_menu(cx, &more);
    popout::buttons(ui, cx, more_at);
    let chat = cx.view.call_ui.chat;
    if !popped && stage_button(ui, toggle, "call_chat_toggle", Icon::Message, if chat { "Hide chat" } else { "Show chat" }, chat).clicked() {
        cx.view.call_ui.chat = !chat;
    }
}

/// The header's ⋯ menu: what the stage shows. Kept for this session only.
pub(super) fn view_menu(cx: &mut UiCx<'_>, more: &egui::Response) {
    let text = cx.theme.colors.text.to_color32();
    let ui_state = &mut cx.view.call_ui;
    let (label, focused) = (
        if ui_state.hidden > 0 { format!("Show non-video participants ({} hidden)", ui_state.hidden) } else { "Show non-video participants".to_owned() },
        ui_state.focus.is_some(),
    );
    let previews = &mut cx.settings.call_message_previews;
    let mut toggled = false;
    let mut hang_pick = None;
    let my_status = cx.state.chat.my_status.filter(|_| cx.state.voice.connected);
    let mine = crate::activity::hang::current();
    egui::Popup::menu(more).align(egui::RectAlign::BOTTOM_END).gap(4.0).show(|ui| {
        messages::menu_setup(ui);
        if messages::menu_item(ui, &label, messages::MenuIcon::Check(!ui_state.hide_voice_only), text) {
            ui_state.hide_voice_only = !ui_state.hide_voice_only;
        }
        // The strip only exists while a tile is expanded.
        if focused && messages::menu_item(ui, "Show members", messages::MenuIcon::Check(!ui_state.hide_strip), text) {
            ui_state.hide_strip = !ui_state.hide_strip;
        }
        if messages::menu_item(ui, "Show new message previews", messages::MenuIcon::Check(*previews), text) {
            *previews = !*previews;
            toggled = true;
        }
        if my_status.is_some() {
            ui.menu_button("Set a hang status", |ui| hang_pick = hang::picker_body(ui, ui.make_persistent_id("call_hang_draft"), mine.as_ref()));
        }
    });
    if let (Some(pick), Some(status)) = (hang_pick, my_status) {
        hang::apply(cx, status, pick);
    }
    if toggled && let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}
