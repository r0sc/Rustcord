//! View verification code (a person's menu in my call): the code both sides of an end-to-end
//! encrypted call get from their two keys (DAVE), to compare outside Rustcord, and the mark that
//! says the comparison matched. The mark stays on this device and holds while the code is the same.

use super::*;
use crate::ui::messages::{Btn, button};
use crate::voice::dave::{self, Code};
use egui::RichText;

fn id() -> egui::Id {
    egui::Id::unique("rc_verify_code_dialog")
}

fn opened(ctx: &egui::Context) -> Option<Id> {
    ctx.data(|d| d.get_temp::<Id>(id()))
}

/// In `user_menu`: the row that opens the dialog, for someone whose keys are known.
pub(super) fn menu_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    if !dave::can_verify(user) {
        return;
    }
    let marked = matches!(dave::verification_code(user), Code::Ready(c) if dave::is_verified(&cx.settings.verified_codes, user, &c));
    let icon = if marked { Icon::Verified } else { Icon::Shield };
    if menu_item(ui, "View verification code", MenuIcon::Icon(icon), cx.theme.colors.text.to_color32()) {
        ui.ctx().data_mut(|d| d.insert_temp(id(), user));
    }
}

/// The dialog, drawn over every screen from the user panel's call.
pub(super) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    // Test hook (`RUSTCORD_CALL_DEMO=verify,verify-open`, offline only): opens the first person's dialog once.
    static DEMO: std::sync::Once = std::sync::Once::new();
    if opened(ctx).is_none() && crate::ui::call::demo_wants("verify-open") && let Some(first) = dave::first_peer() {
        DEMO.call_once(|| _ = ctx.data_mut(|d| d.insert_temp(id(), first)));
    }
    let Some(user) = opened(ctx) else { return };
    let close = |ctx: &egui::Context| ctx.data_mut(|d| d.remove::<Id>(id()));
    let esc = !cx.view.dialog_open() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if esc {
        return close(ctx);
    }
    let name = cx.state.users.get(&user).map_or_else(|| "this person".to_owned(), |u| cx.state.member_display_name(cx.state.selected_guild, u, None));
    let code = dave::verification_code(user);
    let marked = matches!(&code, Code::Ready(c) if dave::is_verified(&cx.settings.verified_codes, user, c));
    let was_marked = cx.settings.verified_codes.iter().any(|v| v.id == user);
    let (theme, pal) = (cx.theme.clone(), Pal::new(cx.theme));
    let mut toggle = false;
    let resp = crate::ui::dialog_closable(ctx, &theme, "rc_verify_code", 440.0, "Verification code", true, |ui| {
        match &code {
            Code::Ready(c) => {
                crate::ui::dialog_text(ui, &theme, &format!("Compare this code with {name} somewhere other than this call, such as a message in another app or in person. If they match, nobody sits between your two devices."));
                code_grid(ui, &pal, c);
                if marked {
                    ui.add(egui::Label::new(RichText::new("Marked as verified on this device.").size(pal.meta()).color(pal.tk.positive_text)).wrap());
                } else if was_marked {
                    let text = if cx.settings.call_device_key {
                        format!("The code changed since you verified {name}: one of your devices has a new key. Compare again.")
                    } else {
                        format!("The code changed since you verified {name}. Codes change with every call unless both of you keep a device key (My account > Call encryption). Compare again.")
                    };
                    ui.add(egui::Label::new(RichText::new(text).size(pal.meta()).color(pal.tk.attention)).wrap());
                }
            }
            Code::Pending => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
                    ui.label(RichText::new("Working out the code…").color(pal.muted));
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            Code::Failed => crate::ui::dialog_text(ui, &theme, "The code could not be worked out. Leave the call and join it again."),
            Code::Unavailable => crate::ui::dialog_text(ui, &theme, &format!("There is no code while this call is not end-to-end encrypted with {name}, for example after they left.")),
        }
        ui.add_space(8.0);
        crate::ui::dialog_footer(ui, |ui| {
            if matches!(code, Code::Ready(_)) {
                let (kind, label) = if marked { (Btn::Secondary, "Remove mark") } else { (Btn::Primary, "Mark as verified") };
                toggle = button(ui, &pal, kind, label, true).clicked();
            }
            button(ui, &pal, Btn::Ghost, "Close", true).clicked()
        })
    });
    if toggle && let Code::Ready(c) = &code {
        if !dave::set_verified(&mut cx.settings.verified_codes, user, (!marked).then_some(c.as_str())) {
            cx.view.toast("Too many people are marked as verified on this device.".to_owned(), true);
        } else if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
    if resp.inner || resp.should_close() {
        close(ctx);
    }
}

/// The code, nine groups of five digits in three rows, in the mono face.
fn code_grid(ui: &mut egui::Ui, pal: &Pal, code: &str) {
    let groups: Vec<&str> = code.split(' ').collect();
    ui.add_space(4.0);
    for row in groups.chunks(3) {
        ui.label(RichText::new(row.join("   ")).monospace().size(20.0).color(pal.text));
    }
    ui.add_space(4.0);
}
