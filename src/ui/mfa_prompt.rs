//! The two-factor re-check of a waiting server action (kick, ban, role or channel edit, transfer
//! ownership, delete server) on any screen outside User Settings, which draws its own copy of
//! this prompt (`user_settings::account::security::mfa_dialog`). The backend keeps the action
//! and a ticket (`AccountEvent::Mfa`); Confirm sends `FinishMfa` and the backend retries the
//! action once, Cancel / Esc sends `CancelMfa`.

use super::messages::{Btn, Pal, button};
use super::{UiCx, dialog_buttons, dialog_closable, dialog_text};
use crate::api::account::MfaKind;
use crate::auth::Secret;
use crate::backend::{AccountCommand, Command, MfaPrompt};
use crate::state::account::OpState;
use egui::{RichText, TextEdit};
use zeroize::Zeroizing;

const PASSWORD_MAX: usize = 128;

/// What is typed: the chosen method and its code (wiped when the prompt goes).
#[derive(Default)]
pub struct MfaForm {
    kind: Option<MfaKind>,
    code: Zeroizing<String>,
}

fn label(k: MfaKind) -> &'static str {
    match k {
        MfaKind::Totp => "Authenticator",
        MfaKind::Backup => "Backup code",
        MfaKind::Sms => "SMS",
        MfaKind::Password => "Password",
    }
}

/// Whether `code` is complete for `kind` (6 digits, 8 characters, or any password).
fn complete(kind: MfaKind, code: &str) -> bool {
    match kind {
        MfaKind::Password => !code.is_empty(),
        MfaKind::Backup => code.chars().filter(char::is_ascii_alphanumeric).count() == 8,
        MfaKind::Totp | MfaKind::Sms => code.chars().filter(char::is_ascii_digit).count() == 6,
    }
}

pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    // User Settings draws the prompt itself while it is open.
    let prompt = cx.state.account.mfa.clone().filter(|p| !p.methods.is_empty() && !cx.view.settings_open);
    let Some(prompt) = prompt else {
        if cx.view.mfa_form.kind.take().is_some() {
            cx.view.mfa_form.code = Zeroizing::default();
        }
        return;
    };
    let form = &mut cx.view.mfa_form;
    if form.kind.is_none_or(|k| !prompt.methods.contains(&k)) {
        (form.kind, form.code) = (Some(prompt.methods[0]), Zeroizing::default());
    }
    let kind = form.kind.unwrap_or(MfaKind::Totp);
    let (theme, pal) = (cx.theme.clone(), Pal::new(cx.theme));
    let esc = !cx.view.dialog_open() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let (mut pick, mut sms, mut enter) = (None, false, false);
    let code = &mut cx.view.mfa_form.code;
    let ready = complete(kind, code);
    let need_sms = kind == MfaKind::Sms && prompt.sms_phone.is_none();
    let resp = dialog_closable(ctx, &theme, "rc_mfa_global", 440.0, "Confirm it's you", !prompt.busy, |ui| {
        let text = match kind {
            MfaKind::Totp => "Enter the 6-digit code from your authenticator app.".to_owned(),
            MfaKind::Backup => "Enter one of your 8-character backup codes.".to_owned(),
            MfaKind::Sms => prompt.sms_phone.as_ref().map_or_else(|| "Discord texts a code to your phone.".to_owned(), |p| format!("Enter the code sent to {p}.")),
            MfaKind::Password => "Enter your password to continue.".to_owned(),
        };
        dialog_text(ui, &theme, &text);
        if prompt.methods.len() > 1 {
            let options: Vec<_> = prompt.methods.iter().map(|&m| (m, label(m))).collect();
            let mut picked = kind;
            super::login::segmented(ui, &theme, &mut picked, &options);
            pick = (picked != kind).then_some(picked);
        }
        ui.add_enabled_ui(!prompt.busy, |ui| {
            if need_sms {
                sms = button(ui, &pal, Btn::Secondary, "Send code", true).clicked();
            } else {
                let (password, max, hint) = match kind {
                    MfaKind::Password => (true, PASSWORD_MAX, "Password"),
                    MfaKind::Backup => (false, 9, "abcd-1234"),
                    _ => (false, 7, "123456"),
                };
                let id = egui::Id::unique("rc_mfa_global_code");
                let r = ui.add(TextEdit::singleline(&mut **code).id(id).password(password).char_limit(max).hint_text(hint).desired_width(f32::INFINITY));
                super::login::forget_history(ui.ctx(), id);
                if !prompt.busy && r.ctx.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
        });
        if prompt.busy {
            ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
        }
        if let Some(e) = &prompt.error {
            ui.add(egui::Label::new(RichText::new(e).size(pal.meta()).color(pal.danger)).wrap());
        }
        dialog_buttons(ui, &theme, "Confirm", false, ready && !need_sms && !prompt.busy)
    });
    if let Some(m) = pick {
        (cx.view.mfa_form.kind, cx.view.mfa_form.code) = (Some(m), Zeroizing::default());
    }
    if resp.inner == Some(true) || enter && ready && !need_sms && !prompt.busy {
        let code = Secret::new(std::mem::take(&mut *cx.view.mfa_form.code));
        cx.cmd.send(Command::Account(AccountCommand::FinishMfa { kind, code }));
        if let Some(p) = cx.state.account.mfa.as_mut() {
            (p.busy, p.error) = (true, None);
        }
    } else if sms {
        cx.cmd.send(Command::Account(AccountCommand::MfaSms));
        if let Some(p) = cx.state.account.mfa.as_mut() {
            p.busy = true;
        }
    } else if !prompt.busy && (esc || resp.inner == Some(false) || resp.should_close()) {
        cancel(cx, &prompt);
    }
}

/// Cancel: the backend drops the action (and its ticket); its progress entry goes too.
fn cancel(cx: &mut UiCx<'_>, prompt: &MfaPrompt) {
    cx.cmd.send(Command::Account(AccountCommand::CancelMfa));
    cx.state.account.mfa = None;
    if cx.state.account.ops.get(&prompt.op) == Some(&OpState::Pending) {
        cx.state.account.ops.remove(&prompt.op);
    }
    cx.view.mfa_form = MfaForm::default();
}

/// Test hook `RUSTCORD_OPEN=mfa`: a kick waiting for its code (nothing is sent offline).
pub fn demo(state: &mut crate::state::AppState) {
    let op = AccountCommand::KickMember { guild_id: crate::model::Id(1), user_id: crate::model::Id(2), reason: None }.op();
    let methods = vec![MfaKind::Totp, MfaKind::Backup];
    state.account.mfa = Some(MfaPrompt { op, methods, sms_phone: None, error: None, busy: false });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_complete_when_it_has_the_length_of_its_method() {
        assert!(complete(MfaKind::Totp, "123 456"));
        assert!(!complete(MfaKind::Totp, "12345"));
        assert!(complete(MfaKind::Backup, "abcd-1234"));
        assert!(!complete(MfaKind::Backup, "abcd-123"));
        assert!(complete(MfaKind::Password, "x"));
        assert!(!complete(MfaKind::Password, ""));
    }
}
