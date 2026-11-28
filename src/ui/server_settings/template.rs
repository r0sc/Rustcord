//! Server settings > Server template: share the server's channels, roles and settings as a link
//! (messages and members are not copied). A server has one template: this page creates it (name,
//! description), syncs it to the server as it is now, or deletes it. The template is
//! `GET /guilds/{g}/templates` (`AccountState::extras`); each write asks for it again. Manage Server.

use super::*;
use crate::api::guild_admin::{Extra, ExtraKind, Template};

/// Where a template code opens (the page is Discord's; Rustcord only shows and copies the link).
fn link(code: &str) -> String {
    format!("https://discord.new/{code}")
}

/// The form of a new template.
#[derive(Debug, Default)]
pub(super) struct Draft {
    name: String,
    description: String,
}

impl Draft {
    /// Why it can't be made yet, if it can't.
    fn problem(&self) -> Option<&'static str> {
        let (name, description) = (self.name.trim().chars().count(), self.description.trim().chars().count());
        if !(1..=100).contains(&name) {
            return Some("Give the template a name of up to 100 characters.");
        }
        (description > 120).then_some("The description has at most 120 characters.")
    }
}

/// Asks for the template; offline a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if cx.state.account_check(&AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Template }).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        // `RUSTCORD_TEMPLATE_DEMO=none` (offline only): a server without a template, for the form.
        let none = std::env::var("RUSTCORD_TEMPLATE_DEMO").is_ok_and(|v| v == "none");
        let t = Template { code: "hgM48av5Q69A".into(), name: "Rust Workshop starter".into(), description: Some("Channels and roles for a study group.".into()), usage_count: 7, is_dirty: Some(true) };
        cx.state.account.extras.apply(guild_id, ExtraKind::Template, Ok(Extra::Template((!none).then_some(t))));
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Template);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Template }));
}

pub(super) fn template(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        cx.view.server_settings_ui.template = Draft::default();
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    if state.guild(guild_id).is_none() {
        return;
    }
    let check = state.account_check(&AccountCommand::CreateTemplate { guild_id, name: String::new(), description: String::new() });
    let can = check.is_ok();
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let busy = matches!(status, Some(OpState::Pending));
    let saved = match &state.account.extras {
        x if x.guild_id == guild_id => x.template.as_ref(),
        _ => None,
    };
    let s = &mut cx.view.server_settings_ui;
    let (mut acts, mut retry) = (Vec::new(), false);
    page_title(ui, theme, "Server template");
    hint(ui, theme, "Share this server's channels, roles and settings as a link. Messages and members are not copied. Anyone with the link can start their own server from it.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    ui.add_space(8.0);
    match saved {
        None => hint(ui, theme, "Loading…"),
        Some(Err(e)) => {
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Ok(None)) => {
            let d = &mut s.template;
            ui.add_enabled_ui(can && !busy, |ui| {
                field_label(ui, theme, "Template name");
                ui.add(TextEdit::singleline(&mut d.name).hint_text("Name your template").char_limit(100).desired_width(f32::INFINITY));
                field_label(ui, theme, "Description (optional)");
                ui.add(TextEdit::multiline(&mut d.description).desired_rows(3).char_limit(120).desired_width(f32::INFINITY));
            });
            let problem = d.problem();
            ui.add_space(8.0);
            let mut go = button(ui, &pal, Btn::Primary, if busy { "Generating…" } else { "Generate template link" }, can && !busy && problem.is_none());
            if let Some(why) = problem.filter(|_| can) {
                go = go.on_disabled_hover_text(why);
            }
            if go.clicked() {
                acts.push(Act::Save(AccountCommand::CreateTemplate { guild_id, name: d.name.trim().to_owned(), description: d.description.trim().to_owned() }));
            }
            if let Some(OpState::Failed(e)) = &status {
                error_text(ui, theme, e);
            }
        }
        Some(Ok(Some(t))) => {
            section(ui, theme, &t.name);
            if let Some(d) = t.description.as_deref().filter(|d| !d.is_empty()) {
                hint(ui, theme, d);
            }
            field_label(ui, theme, "Template link");
            ui.horizontal(|ui| {
                let url = link(&t.code);
                let mut shown: &str = &url;
                ui.add(TextEdit::singleline(&mut shown).desired_width((ui.available_width() - 100.0).max(120.0)));
                if button(ui, &pal, Btn::Secondary, "Copy", true).on_hover_text("Copy the template link").clicked() {
                    ui.ctx().copy_text(url);
                }
            });
            let used = if t.usage_count == 1 { "Used once".to_owned() } else { format!("Used {} times", t.usage_count) };
            let (dirty, state_line) = match t.is_dirty {
                Some(true) => (true, "The server has changed since the template was last synced."),
                Some(false) => (false, "The template matches the server."),
                None => (true, ""),
            };
            hint(ui, theme, format!("{used}. {state_line}").trim_end());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let mut sync = button(ui, &pal, Btn::Secondary, if busy { "Working…" } else { "Sync template" }, can && !busy && dirty);
                if !dirty {
                    sync = sync.on_disabled_hover_text("Nothing has changed since the last sync.");
                }
                if sync.on_hover_text("Update the template to the server as it is now").clicked() {
                    acts.push(Act::Save(AccountCommand::SyncTemplate { guild_id, code: t.code.clone() }));
                }
                if button(ui, &pal, Btn::Danger, "Delete template", can && !busy).clicked() {
                    let then = AccountCommand::DeleteTemplate { guild_id, code: t.code.clone() };
                    let body = "The link stops working. Servers already made from it stay as they are.".to_owned();
                    acts.push(Act::Ask { title: "Delete this template?".into(), body, button: "Delete template", then, danger: true, watch: true });
                }
            });
            if let Some(OpState::Failed(e)) = &status {
                error_text(ui, theme, e);
            }
        }
    }
    apply(cx, guild_id, acts);
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_needs_a_name_and_a_short_description() {
        let mut d = Draft::default();
        assert!(d.problem().is_some());
        d.name = "  Study group ".into();
        assert_eq!(d.problem(), None);
        d.description = "x".repeat(121);
        assert!(d.problem().is_some());
        d.description = "x".repeat(120);
        assert_eq!(d.problem(), None);
    }

    #[test]
    fn the_link_is_the_template_page() {
        assert_eq!(link("abc123"), "https://discord.new/abc123");
    }
}
