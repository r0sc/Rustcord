//! The commands I ran, as rows under the messages: the app and the command with "Sending…",
//! then (when the app answered in time) nothing, because its reply is a message; or "The
//! application did not respond", or Discord's refusal, each with Dismiss.
//!
//! OWNERSHIP: apps engineer.

use super::*;
use crate::state::chat::{CommandRun, RunStatus, RESPOND_AFTER};
use crate::ui::composer::commands::app_icon;

pub(super) fn rows(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx) {
    let runs: Vec<CommandRun> = cx.state.chat.commands.runs.iter().filter(|r| r.channel_id == lc.ch).cloned().collect();
    if runs.is_empty() {
        return;
    }
    let pal = lc.pal;
    let mut dismiss = None;
    for r in &runs {
        let status = r.shown_status();
        if status == RunStatus::Sending {
            // The only thing that moves: the window closing. Nothing redraws once it is over.
            ui.ctx().request_repaint_after(RESPOND_AFTER.saturating_sub(r.since.elapsed()));
        }
        ui.add_space(if lc.compact { 4.0 } else { crate::theme::group_gap(cx.settings.message_group_spacing) });
        Frame::new().inner_margin(Margin { left: 16, right: 16, top: 2, bottom: 2 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (rect, _) = ui.allocate_exact_size(vec2(AVATAR, AVATAR), Sense::hover());
                let app = r.app.clone().unwrap_or_default();
                app_icon(ui, cx, &pal, &app, rect);
                ui.add_space(GUTTER - AVATAR);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    let name = if app.name.is_empty() { "App" } else { app.name.as_str() };
                    ui.label(egui::RichText::new(name).size(pal.size).family(crate::theme::bold_family()).color(pal.text));
                    let (text, color) = match &status {
                        RunStatus::Sending => (format!("Sending {}…", r.name), pal.muted),
                        RunStatus::NoResponse => ("The application did not respond".to_owned(), pal.danger),
                        RunStatus::Refused(e) => (format!("Couldn't run {}: {e}", r.name), pal.danger),
                    };
                    ui.add(egui::Label::new(egui::RichText::new(text).size(pal.size).color(color)).wrap());
                    if status != RunStatus::Sending && small_button(ui, &pal, "Dismiss", pal.muted).clicked() {
                        dismiss = Some(r.nonce.clone());
                    }
                });
            });
        });
    }
    if let Some(nonce) = dismiss {
        cx.state.dismiss_run(&nonce);
        ui.ctx().request_repaint();
    }
}
