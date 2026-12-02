//! A game answered a friend's Ask to Join with "send them an invite" (SEND_ACTIVITY_JOIN_INVITE):
//! Rustcord asks first. Nothing is sent to that person until "Send invite" is clicked; Don't send,
//! Esc, a click beside the prompt and two minutes of silence send nothing (`rpc::RpcState`).

use super::messages::{button, Btn, Pal};
use super::{dialog, dialog_footer, dialog_text, UiCx};

/// The prompt while a game's answer waits (drawn by `ui::show_modals`).
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(p) = cx.state.rpc.invite_prompt() else { return };
    let game = cx.state.rpc.name(p.app).unwrap_or("A game").to_owned();
    let person = cx.state.users.get(&p.user).map_or_else(|| "this person".to_owned(), |u| u.display_name().to_owned());
    // At rest nothing redraws: wake once at the deadline so the prompt leaves on time.
    if let Some(left) = cx.state.rpc.invite_left() {
        ctx.request_repaint_after(left);
    }
    let theme = cx.theme.clone();
    let resp = dialog(ctx, &theme, "rc_game_invite", 440.0, "Send an invite?", |ui| {
        dialog_text(ui, &theme, &format!("{game} wants to invite {person} to your party. Rustcord sends one invite message to {person} only if you click Send invite."));
        let pal = Pal::new(&theme);
        ui.add_space(8.0);
        dialog_footer(ui, |ui| {
            if button(ui, &pal, Btn::Primary, "Send invite", true).clicked() {
                return Some(true);
            }
            button(ui, &pal, Btn::Ghost, "Don't send", true).clicked().then_some(false)
        })
    });
    match resp.inner {
        Some(send) => cx.state.rpc.answer_invite(send),
        None if resp.should_close() => cx.state.rpc.answer_invite(false),
        None => {}
    }
}

/// `RUSTCORD_OPEN=modal:invite` (offline only): a made-up game answers the first other person I know.
pub fn demo(state: &mut crate::state::AppState) {
    if !crate::config::offline_mode() {
        return;
    }
    let me = state.me.as_ref().map(|u| u.id);
    if let Some(user) = state.users.keys().filter(|u| Some(**u) != me).min().copied() {
        state.rpc.demo_party();
        state.rpc.apply(crate::rpc::RpcEvent::Invite { conn: 1, user, party_id: "demo-party".into() });
    }
}
