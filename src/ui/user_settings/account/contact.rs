//! Change my email, add, change or remove my phone number: the dialogs behind the Edit, Add and
//! Remove buttons of My Account. One request per click (the code to the inbox or phone, then the
//! value with the code). Every password or 2FA check Discord asks for comes back as the settings
//! prompt (`security::mfa_dialog`); nothing here reads a password. The typed code lives in a
//! zeroizing buffer and goes only into its command. Live-only sequences: `api/account/contact.rs`.

use super::super::{field_label, finish_op, op_line, op_state};
use crate::api::account::{clean_phone, email_ok};
use crate::auth::Secret;
use crate::backend::{AccountCommand, Command, OpKind};
use crate::state::account::OpState;
use crate::ui::messages::Pal;
use crate::ui::{UiCx, dialog_buttons, dialog_closable, dialog_text};
use egui::TextEdit;
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    Email,
    Phone,
    RemovePhone,
}

/// The open dialog and what was typed (dropped with the settings layer).
#[derive(Default)]
pub(super) struct Form {
    flow: Option<Flow>,
    /// The code went out: the second step.
    sent: bool,
    /// The new email, or the phone number.
    value: String,
    code: Zeroizing<String>,
    /// Add (no number yet) rather than Change.
    adding: bool,
}

impl Form {
    pub(super) fn open(&mut self, flow: Flow, adding: bool) {
        *self = Self { flow: Some(flow), adding, code: Zeroizing::new(String::with_capacity(32)), ..Self::default() };
    }
}

fn kinds(flow: Flow) -> (OpKind, OpKind) {
    match flow {
        Flow::Email => (OpKind::RequestEmailCode, OpKind::ChangeEmail),
        Flow::Phone => (OpKind::RequestPhoneCode, OpKind::SetPhone),
        Flow::RemovePhone => (OpKind::RemovePhone, OpKind::RemovePhone),
    }
}

/// Whether the main button of a step may be pressed.
fn ready(flow: Flow, sent: bool, value: &str, code: &str) -> bool {
    let code_ok = code.chars().filter(char::is_ascii_digit).count() >= 4;
    match (flow, sent) {
        (Flow::RemovePhone, _) | (Flow::Email, false) => true,
        (Flow::Email, true) => email_ok(value) && code_ok,
        (Flow::Phone, false) => clean_phone(value).is_some(),
        (Flow::Phone, true) => code_ok,
    }
}

fn send(cx: &mut UiCx<'_>, cmd: AccountCommand) {
    if cx.state.account.begin(cmd.op()) {
        cx.cmd.send(Command::Account(cmd));
    }
}

/// The open dialog, drawn over My Account.
pub(super) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>, current_email: Option<&str>) {
    let mut form = std::mem::take(&mut cx.view.user_settings_ui.account.contact);
    demo(&mut form);
    if let Some(flow) = form.flow
        && draw(ctx, cx, &mut form, flow, current_email)
    {
        form = Form::default();
    }
    cx.view.user_settings_ui.account.contact = form;
}

/// Test hook `RUSTCORD_NAV_DEMO=contact:<email|email-code|phone|phone-code|remove>` (offline
/// only, through `nav_demo`): that dialog opens once; nothing is sent.
fn demo(form: &mut Form) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(which) = crate::ui::sidebar::nav_demo_value("contact").filter(|_| crate::config::offline_mode()) else { return };
    ONCE.call_once(|| {
        let (flow, sent) = match which {
            "email" => (Flow::Email, false),
            "email-code" => (Flow::Email, true),
            "phone" => (Flow::Phone, false),
            "phone-code" => (Flow::Phone, true),
            _ => (Flow::RemovePhone, false),
        };
        form.open(flow, which.starts_with("phone"));
        form.sent = sent;
        form.value = if flow == Flow::Phone { "+49 151 2345678".into() } else { String::new() };
    });
}

/// True when the dialog is finished (saved, removed or closed).
fn draw(ctx: &egui::Context, cx: &mut UiCx<'_>, form: &mut Form, flow: Flow, current_email: Option<&str>) -> bool {
    let (first, second) = kinds(flow);
    // The first answer moves on to the second step; the last one ends the dialog.
    if flow != Flow::RemovePhone && !form.sent && matches!(op_state(cx, first), Some(OpState::Done(_))) {
        finish_op(cx, first);
        form.sent = true;
    }
    if (form.sent || flow == Flow::RemovePhone) && matches!(op_state(cx, second), Some(OpState::Done(_))) {
        finish_op(cx, second);
        return true;
    }
    let step_kind = if form.sent || flow == Flow::RemovePhone { second } else { first };
    let state = op_state(cx, step_kind);
    let busy = state == Some(OpState::Pending);
    let (theme, pal) = (cx.theme.clone(), Pal::new(cx.theme));
    let title = match flow {
        Flow::Email => "Change your email",
        Flow::Phone if form.adding => "Add a phone number",
        Flow::Phone => "Change your phone number",
        Flow::RemovePhone => "Remove your phone number",
    };
    let sent = form.sent;
    // The account row masks the address until Reveal; so does this text.
    let masked = current_email.map(super::mask_email);
    let action = match (flow, sent) {
        (Flow::RemovePhone, _) => "Remove",
        (_, false) => "Send code",
        (Flow::Email, true) => "Change email",
        (Flow::Phone, true) => "Save number",
    };
    let enabled = ready(flow, sent, &form.value, &form.code) && !busy;
    // Esc is this dialog's, not the settings layer's.
    let esc = !busy && cx.state.account.mfa.is_none() && !cx.view.dialog_open() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let (value, code) = (&mut form.value, &mut form.code);
    let value_empty = value.is_empty();
    let resp = dialog_closable(ctx, &theme, "rc_contact", 440.0, title, !busy, |ui| {
        let text = match (flow, sent) {
            (Flow::Email, false) => format!("Discord emails a code to {}. You enter it next, with the new address.", masked.as_deref().unwrap_or("your current address")),
            (Flow::Email, true) => "Enter the code from your email and the new address.".to_owned(),
            (Flow::Phone, false) => "Discord texts a code to the number. Use the country code, like +49 151 2345678.".to_owned(),
            (Flow::Phone, true) => format!("Enter the code sent to {value}."),
            (Flow::RemovePhone, _) => "Discord asks you to confirm it's you first. Without a number, a phone can no longer be used to sign in or to recover the account.".to_owned(),
        };
        dialog_text(ui, &theme, &text);
        ui.add_enabled_ui(!busy, |ui| match (flow, sent) {
            (Flow::Phone, false) => {
                field_label(ui, &pal, "Phone number");
                let r = ui.add(TextEdit::singleline(value).hint_text("+49 151 2345678").char_limit(24).desired_width(f32::INFINITY));
                if r.ctx.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
            }
            (Flow::Email | Flow::Phone, true) => {
                if flow == Flow::Email {
                    field_label(ui, &pal, "New email address");
                    let r = ui.add(TextEdit::singleline(value).hint_text("name@example.com").char_limit(256).desired_width(f32::INFINITY));
                    if value_empty && r.ctx.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    ui.add_space(8.0);
                }
                field_label(ui, &pal, "Code");
                let id = egui::Id::unique("rc_contact_code");
                let r = ui.add(TextEdit::singleline(&mut **code).id(id).char_limit(12).hint_text("123456").desired_width(f32::INFINITY));
                crate::ui::login::forget_history(ui.ctx(), id);
                if (flow == Flow::Phone || !value_empty) && r.ctx.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
            }
            _ => {}
        });
        op_line(ui, &pal, state.as_ref(), "Waiting for Discord…");
        dialog_buttons(ui, &theme, action, flow == Flow::RemovePhone, enabled)
    });
    if resp.inner == Some(true) && enabled {
        let cmd = match (flow, sent) {
            (Flow::Email, false) => AccountCommand::RequestEmailCode,
            (Flow::Email, true) => AccountCommand::ChangeEmail { email: form.value.trim().to_owned(), code: Secret::new(form.code.to_string()) },
            (Flow::Phone, false) => AccountCommand::RequestPhoneCode { phone: form.value.clone() },
            (Flow::Phone, true) => AccountCommand::SetPhone { phone: form.value.clone(), code: Secret::new(form.code.to_string()) },
            (Flow::RemovePhone, _) => AccountCommand::RemovePhone,
        };
        // A new try starts clean: the last answer's error goes.
        finish_op(cx, step_kind);
        send(cx, cmd);
        return false;
    }
    // Not while a request is out or Discord's check waits above it.
    let close = esc || resp.inner == Some(false) || resp.should_close();
    if close && !busy && cx.state.account.mfa.is_none() {
        finish_op(cx, first);
        finish_op(cx, second);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_asks_for_what_it_needs() {
        assert!(ready(Flow::Email, false, "", ""), "the code goes to the current inbox first");
        assert!(!ready(Flow::Email, true, "a@b.org", "12"));
        assert!(!ready(Flow::Email, true, "nope", "123456"));
        assert!(ready(Flow::Email, true, "a@b.org", "123 456"));
        assert!(!ready(Flow::Phone, false, "0151 123456", ""));
        assert!(ready(Flow::Phone, false, "+49 151 2345678", ""));
        assert!(ready(Flow::Phone, true, "+49 151 2345678", "123456"));
        assert!(ready(Flow::RemovePhone, false, "", ""));
    }

    #[test]
    fn opening_clears_the_last_dialog() {
        let mut f = Form::default();
        f.open(Flow::Phone, true);
        f.value = "+1".into();
        f.sent = true;
        f.open(Flow::Email, false);
        assert!(f.flow == Some(Flow::Email) && !f.sent && f.value.is_empty() && !f.adding);
    }
}
