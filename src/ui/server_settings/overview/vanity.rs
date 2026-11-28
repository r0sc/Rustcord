//! Overview > Custom invite link: the short link a server reserves (`discord.gg/name`). Discord
//! gives it from boost level 3, or with the VANITY_URL feature (partnered and verified servers), so
//! the row says what unlocks it instead of hiding. Setting or removing it is its own dialog and
//! its own write (`SetVanity`), not part of the page's save bar; the current link comes from
//! `GET /guilds/{g}/vanity-url` (`AccountState::extras`), asked once the server's features are in.

use super::*;
use crate::api::guild_admin::{Extra, ExtraKind, Vanity, vanity_allowed, vanity_problem};
use crate::ui::{dialog_closable, dialog_text};

/// The server's own feature list, once the settings read has come in.
fn features(state: &AppState, guild_id: Id) -> Option<&[String]> {
    match &state.account.guild_config {
        Some((g, Some(Ok(cfg)))) if *g == guild_id => Some(&cfg.features),
        _ => None,
    }
}

/// The saved link of this server, if the read has come in.
fn saved(state: &AppState, guild_id: Id) -> Option<&Result<Vanity, String>> {
    let x = &state.account.extras;
    if x.guild_id == guild_id { x.vanity.as_ref() } else { None }
}

fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if crate::config::offline_mode() {
        cx.state.account.extras.apply(guild_id, ExtraKind::Vanity, Ok(Extra::Vanity(Vanity { code: Some("rust-workshop".into()), uses: 12 })));
        if std::env::var("RUSTCORD_VANITY_DEMO").is_ok_and(|v| v == "edit") {
            cx.view.server_settings_ui.vanity = Some("rust-workshop".into());
        }
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Vanity);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Vanity }));
}

/// The row. Nothing until the server's features are known.
pub(super) fn section_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, can: bool) {
    let pal = Pal::new(cx.theme);
    let Some(g) = cx.state.guild(guild_id) else { return };
    let (tier, boosts) = (g.premium_tier, g.premium_subscription_count);
    let Some(feats) = features(cx.state, guild_id) else { return };
    let allowed = vanity_allowed(feats, tier);
    section(ui, cx.theme, "Custom invite link");
    if !allowed {
        hint(ui, cx.theme, &format!("A custom invite link needs boost level 3, or a partnered or verified server. This server is at level {tier} with {boosts} {}.", if boosts == 1 { "boost" } else { "boosts" }));
        ui.add_space(8.0);
        button(ui, &pal, Btn::Secondary, "Set link", false).on_disabled_hover_text("Boost level 3 unlocks a custom invite link.");
        return;
    }
    if !cx.view.server_settings_ui.vanity_asked && can {
        cx.view.server_settings_ui.vanity_asked = true;
        fetch(cx, guild_id);
    }
    let (line, code) = match saved(cx.state, guild_id) {
        None => ("Loading…".to_owned(), None),
        Some(Err(e)) => (e.clone(), None),
        Some(Ok(v)) => match &v.code {
            Some(c) => (format!("discord.gg/{c} · {} {}", v.uses, if v.uses == 1 { "use" } else { "uses" }), Some(c.clone())),
            None => ("No custom link yet. Members join with the invites you create.".to_owned(), None),
        },
    };
    hint(ui, cx.theme, &line);
    ui.add_space(8.0);
    let loaded = matches!(saved(cx.state, guild_id), Some(Ok(_)));
    let label = if code.is_some() { "Change link" } else { "Set link" };
    let mut b = button(ui, &pal, Btn::Secondary, label, can && loaded);
    if !can {
        b = b.on_disabled_hover_text("You need the Manage Server permission.");
    }
    if b.clicked() {
        cx.view.server_settings_ui.vanity = Some(code.unwrap_or_default());
    }
    if let Some(Err(_)) = saved(cx.state, guild_id)
        && button(ui, &pal, Btn::Ghost, "Try again", can).clicked()
    {
        fetch(cx, guild_id);
    }
}

/// One frame of the dialog while `ServerSettingsUi::vanity` is set.
pub(super) fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    let Some(mut code) = cx.view.server_settings_ui.vanity.take() else { return };
    let (theme, pal) = (cx.theme.clone(), Pal::new(cx.theme));
    let op = AccountCommand::SetVanity { guild_id, code: None }.op();
    let status = cx.state.account.ops.get(&op).cloned();
    if matches!(status, Some(OpState::Done(_))) {
        cx.state.account.ops.remove(&op);
        fetch(cx, guild_id);
        return;
    }
    let busy = status == Some(OpState::Pending);
    let current = match saved(cx.state, guild_id) {
        Some(Ok(v)) => v.code.clone(),
        _ => None,
    };
    let esc = !cx.view.dialog_open() && !busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let problem = vanity_problem(&code);
    let changed = current.as_deref() != Some(code.as_str());
    let (mut remove, mut enter) = (false, false);
    let resp = dialog_closable(ctx, &theme, "rc_vanity", 460.0, "Custom invite link", !busy, |ui| {
        dialog_text(ui, &theme, "A short link that brings people straight to this server. Lowercase letters, numbers and dashes.");
        ui.add_enabled_ui(!busy, |ui| {
            let r = ui.add(TextEdit::singleline(&mut code).prefix("discord.gg/").hint_text("your-link").char_limit(25).desired_width(f32::INFINITY));
            code = code.to_lowercase();
            if r.ctx.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !code.is_empty()
                && let Some(why) = problem
            {
                error_text(ui, &theme, why);
            }
            if current.is_some() {
                ui.add_space(4.0);
                remove = button(ui, &pal, Btn::Ghost, "Remove link", true).clicked();
            }
        });
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, &theme, e);
        }
        crate::ui::dialog_buttons(ui, &theme, if busy { "Saving…" } else { "Save link" }, false, problem.is_none() && changed && !busy)
    });
    let go = resp.inner == Some(true) || (enter && problem.is_none() && changed);
    let cancel = !busy && (esc || resp.inner == Some(false) || resp.should_close());
    let send = if remove {
        Some(None)
    } else if go {
        Some(Some(code.clone()))
    } else {
        None
    };
    if let Some(code) = send.filter(|_| !busy) {
        let cmd = AccountCommand::SetVanity { guild_id, code };
        if cx.state.account_check(&cmd).is_ok() && cx.state.account.begin(op) {
            cx.cmd.send(Command::Account(cmd));
        }
    }
    if cancel {
        cx.state.account.ops.remove(&op);
        return;
    }
    cx.view.server_settings_ui.vanity = Some(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_wait_for_the_settings_read() {
        let mut state = AppState::default();
        assert!(features(&state, Id(1)).is_none());
        state.account.guild_config = Some((Id(1), None));
        assert!(features(&state, Id(1)).is_none());
        state.account.guild_config = Some((Id(1), Some(Ok(crate::model::GuildConfig { features: vec!["VANITY_URL".into()], ..Default::default() }))));
        assert_eq!(features(&state, Id(1)).map(<[String]>::len), Some(1));
        assert!(features(&state, Id(2)).is_none(), "another server's read is not this one's");
    }

    #[test]
    fn the_saved_link_is_per_server() {
        let mut state = AppState::default();
        state.account.extras.apply(Id(1), ExtraKind::Vanity, Ok(Extra::Vanity(Vanity { code: Some("rw".into()), uses: 3 })));
        assert!(matches!(saved(&state, Id(1)), Some(Ok(v)) if v.code.as_deref() == Some("rw")));
        assert!(saved(&state, Id(2)).is_none());
    }
}
