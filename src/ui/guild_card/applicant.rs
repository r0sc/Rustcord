//! The applicant's side on a server's tag card: Check status asks where my application stands,
//! Withdraw application takes it back, Apply again follows a decline or a withdrawal. Each is one
//! click and one request (`CommunityCommand::JoinStatus` / `WithdrawJoin`); nothing is polled and
//! nothing is withdrawn but by the click. The answers wait in egui memory per server.
//! Test hook: `RUSTCORD_NAV_DEMO=profile,tag-card:applied` with `applicant:<submitted|declined|
//! approved|none>` (the status line of the card, nothing sent).

use super::error_line;
use crate::api::community::{JoinRequest, JoinStatus};
use crate::backend::{AccountCommand, Command, CommunityCommand, Fetch, JoinStatusSlot, Reply};
use crate::model::Id;
use crate::ui::messages::{Btn, Pal, button};
use crate::ui::UiCx;
use egui::RichText;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What the card knows about my application to one server.
#[derive(Clone, Default)]
struct Entry {
    slot: Option<JoinStatusSlot>,
    /// The answer: Some(None) = I have no application.
    status: Option<Option<JoinRequest>>,
    error: Option<String>,
    withdraw: Option<Reply>,
}

fn entry_id(g: Id) -> egui::Id {
    egui::Id::unique(("rc_applicant", g.0))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the card offers around the Apply button. `sent`: I sent one this session.
pub(super) fn section(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, g: Id, sent: bool) {
    demo(ui.ctx(), g);
    let mut e: Entry = ui.ctx().data_mut(|d| d.remove_temp(entry_id(g))).unwrap_or_default();
    poll(cx, g, &mut e);
    let status = e.status.clone().flatten();
    let open = withdrawable(&e.status, sent);
    let waiting = e.slot.is_some() || e.withdraw.is_some();
    if let Some(s) = &status {
        ui.add(egui::Label::new(RichText::new(s.sentence()).size(pal.meta()).color(pal.muted)).wrap().selectable(true));
    } else if matches!(e.status, Some(None)) {
        ui.add(egui::Label::new(RichText::new("You have no application for this server.").size(pal.meta()).color(pal.muted)).wrap().selectable(false));
    } else if sent {
        ui.add(egui::Label::new(RichText::new("The server's moderators will review it.").size(pal.meta()).color(pal.muted)).wrap().selectable(false));
    }
    if let Some(err) = &e.error {
        error_line(ui, pal, err);
    }
    ui.add_space(2.0);
    let check = wide(ui, pal, Btn::Secondary, if e.slot.is_some() { "Checking" } else { "Check status" }, !waiting).on_hover_text("Ask Discord where your application stands");
    if check.clicked() {
        let slot = JoinStatusSlot::default();
        cx.cmd.send(Command::Community(CommunityCommand::JoinStatus { guild_id: g, slot: slot.clone() }));
        (e.slot, e.error) = (Some(slot), None);
    }
    if open && wide(ui, pal, Btn::Secondary, if e.withdraw.is_some() { "Withdrawing" } else { "Withdraw application" }, !waiting).on_hover_text("Take your application back. You can apply again later").clicked() {
        let reply = Reply::default();
        cx.cmd.send(Command::Community(CommunityCommand::WithdrawJoin { guild_id: g, reply: reply.clone() }));
        (e.withdraw, e.error) = (Some(reply), None);
    }
    ui.ctx().data_mut(|d| d.insert_temp(entry_id(g), e));
}

/// Withdraw while it can be: the answer says so, or (no answer yet) I sent one this session.
fn withdrawable(answer: &Option<Option<JoinRequest>>, sent: bool) -> bool {
    match answer {
        Some(Some(s)) => s.can_withdraw(),
        Some(None) => false,
        None => sent,
    }
}

/// The card's main button after what Check status found: a pending application is "Application
/// sent" even if I did not send it here; a declined, withdrawn or missing one is "Apply to join".
pub(super) fn main_action(ctx: &egui::Context, g: Id, which: super::Cta) -> super::Cta {
    use super::Cta;
    let answer = ctx.data(|d| d.get_temp::<Entry>(entry_id(g))).and_then(|e| e.status);
    match (which, answer.as_ref().map(|a| a.as_ref().map(JoinRequest::status))) {
        (Cta::Apply, Some(Some(JoinStatus::Started | JoinStatus::Submitted))) => Cta::Applied,
        (Cta::Applied, Some(None | Some(JoinStatus::Rejected | JoinStatus::Withdrawn))) => Cta::Apply,
        _ => which,
    }
}

/// A new application starts: the old answer no longer holds.
pub(super) fn forget(ctx: &egui::Context, g: Id) {
    ctx.data_mut(|d| d.remove_temp::<Entry>(entry_id(g)));
}

/// A full-width button as the card's main action is.
fn wide(ui: &mut egui::Ui, pal: &Pal, kind: Btn, label: &str, enabled: bool) -> egui::Response {
    ui.allocate_ui_with_layout(egui::vec2(super::WIDTH - 32.0, 32.0), egui::Layout::top_down_justified(egui::Align::Center), |ui| button(ui, pal, kind, label, enabled)).inner
}

/// Takes the answers that arrived.
fn poll(cx: &mut UiCx<'_>, g: Id, e: &mut Entry) {
    if let Some(slot) = e.slot.clone() {
        match std::mem::take(&mut *lock(&slot)) {
            Fetch::Ready(r) => {
                // An approval makes me a member: the card turns to Go to server by itself.
                (e.slot, e.status) = (None, Some(r));
            }
            Fetch::Failed(err) => (e.slot, e.error) = (None, Some(format!("Could not check: {err}"))),
            Fetch::Loading => {}
        }
    }
    if let Some(reply) = e.withdraw.clone()
        && let Some(r) = lock(&reply).take()
    {
        e.withdraw = None;
        match r {
            Ok(()) => {
                e.status = Some(Some(JoinRequest { application_status: "WITHDRAWN".into(), rejection_reason: None }));
                let op = AccountCommand::SubmitJoinRequest { guild_id: g, version: None, form_fields: Vec::new() }.op();
                cx.state.account.ops.remove(&op);
            }
            Err(err) => e.error = Some(format!("Could not withdraw: {err}")),
        }
    }
}

/// `applicant:<submitted|declined|approved|none>`: that answer already on the card.
fn demo(ctx: &egui::Context, g: Id) {
    let Some(kind) = crate::ui::sidebar::nav_demo_value("applicant") else { return };
    if ctx.data(|d| d.get_temp::<Entry>(entry_id(g))).is_some() {
        return;
    }
    let req = |s: &str, why: Option<&str>| Some(JoinRequest { application_status: s.into(), rejection_reason: why.map(str::to_owned) });
    let status = match kind {
        "submitted" => req("SUBMITTED", None),
        "declined" => req("REJECTED", Some("We only take people who read the rules.")),
        "approved" => req("APPROVED", None),
        _ => None,
    };
    ctx.data_mut(|d| d.insert_temp(entry_id(g), Entry { status: Some(status), ..Default::default() }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::guild_card::Cta;

    fn req(s: &str) -> Option<JoinRequest> {
        Some(JoinRequest { application_status: s.into(), rejection_reason: None })
    }

    #[test]
    fn withdraw_shows_only_while_an_application_is_open() {
        assert!(withdrawable(&Some(req("SUBMITTED")), false));
        assert!(!withdrawable(&Some(req("REJECTED")), true));
        assert!(!withdrawable(&Some(None), true), "Discord says there is none");
        assert!(withdrawable(&None, true) && !withdrawable(&None, false));
    }

    #[test]
    fn the_main_button_follows_the_answer() {
        let ctx = egui::Context::default();
        let put = |a: Option<Option<JoinRequest>>| ctx.data_mut(|d| d.insert_temp(entry_id(Id(1)), Entry { status: a, ..Default::default() }));
        assert_eq!(main_action(&ctx, Id(1), Cta::Apply), Cta::Apply);
        put(Some(req("SUBMITTED")));
        assert_eq!(main_action(&ctx, Id(1), Cta::Apply), Cta::Applied);
        put(Some(req("REJECTED")));
        assert_eq!(main_action(&ctx, Id(1), Cta::Applied), Cta::Apply);
        put(Some(None));
        assert_eq!(main_action(&ctx, Id(1), Cta::Applied), Cta::Apply);
        put(Some(req("APPROVED")));
        assert_eq!(main_action(&ctx, Id(1), Cta::Applied), Cta::Applied);
        forget(&ctx, Id(1));
        assert_eq!(main_action(&ctx, Id(1), Cta::Applied), Cta::Applied);
    }
}
