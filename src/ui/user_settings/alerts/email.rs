//! Notifications > Email: which emails Discord sends. The settings are read when the page opens
//! (one request) and every switch sends one request of its own; "Unsubscribe from all" is one
//! request too. The answer of the read waits in `api::account::email_settings_known`.

use super::super::{Pal, hint, section, switch_row};
use crate::ui::button_row;
use crate::api::account::{EMAIL_CATEGORIES, EmailSettings, email_settings_known, forget_email_settings};
use crate::backend::{AccountCommand, AccountOp, Command, OpKind};
use crate::state::account::OpState;
use crate::ui::UiCx;
use crate::ui::messages::{Btn, button};
use egui::RichText;

fn op(kind: OpKind) -> AccountOp {
    AccountOp { kind, target: None }
}

/// The categories one click changes, as the request wants them.
fn changes(clicked: Option<(&'static str, bool)>, all_off: bool, known: &EmailSettings) -> Vec<(&'static str, bool)> {
    match clicked {
        Some(c) => vec![c],
        None if all_off => known.categories.iter().filter(|c| c.1).map(|c| (c.0, false)).collect(),
        None => Vec::new(),
    }
}

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    section(ui, cx.theme, "Email");
    let pal = Pal::new(cx.theme);
    let fetch = op(OpKind::FetchEmailSettings);
    let set = op(OpKind::SetEmailSettings);
    // Not drawn in the pass before: the page just opened, so read the settings again.
    let (key, pass) = (egui::Id::unique("rc_email_drawn"), ui.ctx().cumulative_pass_nr());
    let last: Option<u64> = ui.data_mut(|d| d.get_temp(key));
    ui.data_mut(|d| d.insert_temp(key, pass));
    if last.is_none_or(|p| pass > p + 1) {
        forget_email_settings();
        if cx.state.account.ops.get(&fetch) != Some(&OpState::Pending) {
            cx.state.account.ops.remove(&fetch);
        }
    }
    if crate::ui::sidebar::nav_demo("email") {
        crate::api::account::seed_email_settings(EmailSettings { categories: EMAIL_CATEGORIES.iter().enumerate().map(|(i, c)| (c.0, i % 2 == 0)).collect() });
    }
    let known = email_settings_known();
    match (cx.state.account.ops.get(&fetch).cloned(), &known) {
        (Some(OpState::Failed(e)), _) => {
            ui.label(RichText::new(&e).size(pal.meta()).color(pal.danger));
            if button(ui, &pal, Btn::Secondary, "Try again", true).clicked() && cx.state.account.begin(fetch) {
                cx.cmd.send(Command::Account(AccountCommand::FetchEmailSettings));
            }
            return;
        }
        (Some(OpState::Pending), _) => return loading(ui, &pal),
        (None, None) if !crate::ui::sidebar::nav_demo("email") => {
            if cx.state.account.begin(fetch) {
                cx.cmd.send(Command::Account(AccountCommand::FetchEmailSettings));
            }
            return loading(ui, &pal);
        }
        _ => {}
    }
    let Some(known) = known else { return };
    if known.categories.is_empty() {
        hint(ui, cx.theme, "Discord did not list any email categories for your account.");
        return;
    }
    let busy = cx.state.account.ops.get(&set) == Some(&OpState::Pending);
    let mut clicked = None;
    ui.add_enabled_ui(!busy, |ui| {
        for (key, label, tip) in EMAIL_CATEGORIES {
            let Some(mut on) = known.get(key) else { continue };
            if switch_row(ui, cx.theme, label, Some(tip), &mut on) {
                clicked = Some((key, on));
            }
        }
    });
    let any_on = known.categories.iter().any(|c| c.1);
    ui.add_space(6.0);
    let mut all_off = false;
    ui.horizontal(|ui| {
        button_row(ui);
        let b = button(ui, &pal, Btn::Secondary, "Unsubscribe from all", any_on && !busy);
        all_off = b.on_hover_text("Turns every email category off in one request").clicked();
        if busy {
            ui.add(egui::Spinner::new().size(14.0));
        }
    });
    let changes = changes(clicked, all_off, &known);
    if !changes.is_empty() && cx.state.account.begin(set) {
        cx.cmd.send(Command::Account(AccountCommand::SetEmailSettings { changes }));
    }
    // A failed save: the switches still show what Discord has; say why.
    if let Some(OpState::Failed(e)) = cx.state.account.ops.get(&set).cloned() {
        cx.state.account.ops.remove(&set);
        cx.view.toast(e, true);
    }
}

fn loading(ui: &mut egui::Ui, pal: &Pal) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0));
        ui.label(RichText::new("Loading your email settings").size(pal.meta()).color(pal.muted));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> EmailSettings {
        EmailSettings { categories: vec![("social", true), ("tips", false), ("communication", true)] }
    }

    #[test]
    fn one_switch_is_one_change() {
        assert_eq!(changes(Some(("tips", true)), false, &known()), [("tips", true)]);
    }

    #[test]
    fn unsubscribe_all_turns_off_only_what_is_on() {
        assert_eq!(changes(None, true, &known()), [("social", false), ("communication", false)]);
        assert!(changes(None, false, &known()).is_empty());
    }
}
