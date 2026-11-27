//! The moderation items of a member's menu (Timeout ▸, Server mute, Server deafen, Move to ▸,
//! Disconnect) and a channel's Clone channel ▸. Every item is offered only when the local gate
//! (`CommunityCommand::check`) lets its request through; each click sends one request, and the
//! gateway's member and voice updates show the result.

use super::*;
use crate::backend::{CommunityCommand, TIMEOUT_PRESETS, cached_member};

/// Sends one gated request, or says why not.
pub(super) fn send(cx: &mut UiCx<'_>, cmd: CommunityCommand) {
    match cmd.check(cx.state) {
        Ok(()) => cx.cmd.send(Command::Community(cmd)),
        Err(why) => cx.view.toast(why, true),
    }
}

fn timeout_cmd(guild_id: Id, user_id: Id, secs: Option<u32>, reason: Option<String>) -> CommunityCommand {
    CommunityCommand::Timeout { guild_id, user_id, secs, reason }
}

/// May I time this member out (or lift it)?
pub(super) fn can_timeout(state: &AppState, guild_id: Id, user_id: Id) -> bool {
    timeout_cmd(guild_id, user_id, Some(60), None).check(state).is_ok()
}

/// "Timeout ▸": the presets, an optional reason (the audit log's), and Remove timeout while one
/// runs. A click sends at once; a timeout is lifted the same way.
pub(super) fn timeout_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, user_id: Id) {
    let pal = Pal::new(cx.theme);
    let until = cached_member(cx.state, guild_id, user_id).filter(|m| m.timed_out()).and_then(|m| m.communication_disabled_until.clone());
    let keep_open = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::new(RichText::new("Timeout").color(pal.text)).config(keep_open).ui(ui, |ui| {
        menu_setup(ui);
        ui.set_width(240.0);
        if let Some(t) = &until {
            ui.label(RichText::new(format!("Timed out until {}", super::super::format_timestamp(t))).size(pal.meta()).color(pal.muted));
            if menu_item(ui, "Remove timeout", MenuIcon::Icon(Icon::Check), pal.text) {
                send(cx, timeout_cmd(guild_id, user_id, None, None));
                ui.close();
            }
            ui.separator();
        }
        let reason = &mut cx.view.server_menu_ui.reason;
        ui.add(TextEdit::singleline(reason).char_limit(512).hint_text("Reason (optional)").desired_width(f32::INFINITY));
        ui.separator();
        for (secs, label) in TIMEOUT_PRESETS {
            if menu_item(ui, label, MenuIcon::Glyph(""), pal.text) {
                let reason = Some(cx.view.server_menu_ui.reason.trim().to_owned()).filter(|r| !r.is_empty());
                cx.view.server_menu_ui.reason.clear();
                send(cx, timeout_cmd(guild_id, user_id, Some(secs), reason));
                ui.close();
            }
        }
    });
}

