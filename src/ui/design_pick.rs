//! The first-start chooser: once, on the main screen, a dialog asks which design to use (Rustcord, preselected, or
//! Discord). Due while `Settings::design` is None, so new users see it right after login and upgraders on their next
//! start; offline runs (screenshots, measurements) never do, unless `RUSTCORD_OPEN=design-pick` asks for it.

use super::{UiCx, glass, messages, user_settings};
use crate::config::{self, Design};

/// Where the `design-pick` test hook leaves its flag (egui temp data).
fn demo_id() -> egui::Id {
    egui::Id::unique("rc_design_pick_demo")
}

/// Test hook (`RUSTCORD_OPEN=design-pick`): show the chooser in an offline run too.
pub fn demo(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(demo_id(), true));
}

fn due(design: Option<Design>, offline: bool, demo: bool) -> bool {
    design.is_none() && (!offline || demo)
}

/// The chooser, while it is due; "Continue" wears the picked design and saves.
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if !due(cx.settings.design, config::offline_mode(), ctx.data(|d| d.get_temp(demo_id())).unwrap_or(false)) {
        return;
    }
    let pick_id = egui::Id::unique("rc_design_pick_choice");
    let mut picked = ctx.data(|d| d.get_temp(pick_id)).unwrap_or(Design::Rustcord);
    let (theme, settings) = (&*cx.theme, &*cx.settings);
    let pal = messages::Pal::new(theme);
    let resp = super::dialog_closable(ctx, theme, "design_pick", 640.0, "Pick your design", false, |ui| {
        ui.add_space(8.0);
        picked = user_settings::design_cards(ui, theme, settings, picked).unwrap_or(picked);
        ui.add_space(8.0);
        super::dialog_text(ui, theme, "You can change this any time in Settings > Appearance.");
        ui.add_space(8.0);
        super::dialog_footer(ui, |ui| messages::button(ui, &pal, messages::Btn::Primary, "Continue", true).clicked())
    });
    ctx.data_mut(|d| d.insert_temp(pick_id, picked));
    if resp.inner {
        glass::switch_design(ctx, cx, picked);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unchosen_design_asks_and_offline_runs_only_on_request() {
        for (design, offline, demo, due_) in [
            (None, false, false, true),
            (None, false, true, true),
            (None, true, false, false),
            (None, true, true, true),
            (Some(Design::Rustcord), false, false, false),
            (Some(Design::Discord), false, true, false),
            (Some(Design::Discord), true, true, false),
        ] {
            assert_eq!(due(design, offline, demo), due_, "{design:?} offline {offline} demo {demo}");
        }
    }
}
