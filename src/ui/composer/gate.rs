//! A server's verification level in the composer: while my account falls short, the box says what
//! is still needed (verified email, account age, time as a member, verified phone), with a
//! countdown for the time gates that repaints once a second while shown. A banner offers to
//! resend the verification mail (one request per click). Moderators, owners and anyone with a
//! role are not blocked (`model::gate`). Test hooks `RUSTCORD_MSG_DEMO=gate-email` / `gate-age` /
//! `gate-member` / `gate-phone`: that gate with a fixed time, nothing sent.

use super::{Pal, UiCx};
use crate::backend::{AccountCommand, Command};
use crate::model::{Need, perm, verification_need};
use crate::state::account::OpState;
use crate::ui::messages::{Btn, button, demo};
use egui::{Frame, Label, Layout, Margin, RichText, Align, FontId, vec2};
use std::time::Duration;

/// Rights that run a server: the verification level does not apply to them.
const RUNS_SERVER: u64 = perm::ADMINISTRATOR | perm::MANAGE_GUILD | perm::MANAGE_CHANNELS | perm::MANAGE_ROLES | perm::MANAGE_MESSAGES | perm::KICK_MEMBERS | perm::BAN_MEMBERS;

/// What still blocks me from sending in `ch` (None for a DM, a server without a level, or when I
/// am exempt).
pub(super) fn blocker(cx: &UiCx<'_>, ch: crate::model::Id, now_ms: u64) -> Option<Need> {
    if let Some(n) = demo_need() {
        return Some(n);
    }
    let guild = cx.state.channels.get(&ch)?.guild_id.and_then(|g| cx.state.guild(g))?;
    let me = cx.state.me.as_ref()?;
    let member = cx.state.my_members.get(&guild.id);
    let exempt = guild.owner_id == me.id || member.is_some_and(|m| !m.roles.is_empty()) || cx.state.channel_permissions(ch) & RUNS_SERVER != 0;
    verification_need(guild.verification_level, exempt, me, member, now_ms)
}

fn demo_need() -> Option<Need> {
    [("gate-email", Need::Email), ("gate-age", Need::AccountAge(272_000)), ("gate-member", Need::MemberFor(541_000)), ("gate-phone", Need::Phone)].into_iter().find(|(f, _)| demo(f)).map(|(_, n)| n)
}

/// The box's place while blocked: the line, the rule as its tooltip, and the next repaint at the
/// next full second of a countdown.
pub(super) fn notice(ui: &mut egui::Ui, pal: &Pal, card: Frame, need: Need) {
    card.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(Label::new(RichText::new(need.line()).color(pal.muted)).selectable(false)).on_hover_text(need.rule());
    });
    if let Some(ms) = need.wait_ms().filter(|_| demo_need().is_none()) {
        ui.ctx().request_repaint_after(Duration::from_millis(ms % 1000 + 20));
    }
}

fn dismissed_id() -> egui::Id {
    egui::Id::unique("rc_verify_banner_dismissed")
}

/// "Verify your email" above the box while my email is unverified, with Resend email. A click on
/// Not now hides it for this run, unless the server blocks me on it.
pub(super) fn banner(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, need: Option<Need>) {
    let unverified = cx.state.me.as_ref().is_some_and(|u| u.verified == Some(false)) || demo_need() == Some(Need::Email);
    let hidden = ui.ctx().data(|d| d.get_temp::<bool>(dismissed_id())).unwrap_or(false);
    if !unverified || (hidden && need != Some(Need::Email)) {
        return;
    }
    let op = AccountCommand::ResendVerification.op();
    let state = cx.state.account.ops.get(&op).cloned();
    let sending = state == Some(OpState::Pending);
    let (text, color) = match &state {
        Some(OpState::Done(_)) => ("Email sent. Check your inbox, and your spam folder.".to_owned(), pal.muted),
        Some(OpState::Failed(e)) => (e.clone(), pal.danger),
        _ => ("Verify your email address. Discord sent a link to your inbox.".to_owned(), pal.text),
    };
    let frame = Frame::new().fill(pal.surface).corner_radius(pal.card_radius()).inner_margin(Margin { left: 16, right: 12, top: 10, bottom: 10 });
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            // The two buttons take about 190 px; the line gets the rest, cut with "…" when short.
            let line_w = (ui.available_width() - 190.0).max(80.0);
            ui.allocate_ui_with_layout(vec2(line_w, 32.0), Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(text).font(FontId::proportional(pal.body())).color(color)).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, pal, Btn::Primary, if sending { "Sending…" } else { "Resend email" }, !sending).clicked() && cx.state.account.begin(op) {
                    cx.cmd.send(Command::Account(AccountCommand::ResendVerification));
                }
                if need != Some(Need::Email) && button(ui, pal, Btn::Ghost, "Not now", true).clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(dismissed_id(), true));
                }
            });
        });
    });
    ui.add_space(8.0);
}
