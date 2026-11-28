//! Edit role > Links: the connection requirements of a linked role. Members get the role when
//! their connected accounts pass every requirement: checks an app offers (a number, a date or a
//! yes or no), or any of several such groups (a group is AND, the groups are OR). The settings are `GET .../roles/{r}/connections/configuration`
//! (`AccountState::extras`), edited as a draft and saved by the page's bar (`SetRoleLinks`,
//! Manage Roles). The wire format follows the unofficial docs and is not confirmed against a real
//! answer (`api/guild_admin/links.rs`): the tab says so when an answer does not parse.

use super::*;
use crate::api::guild_admin::{ExtraKind, Requirement, RoleLinks, comparison, is_flag};

/// The tab's unsaved edits.
#[derive(Debug, Default)]
pub(in crate::ui::server_settings) struct Draft {
    /// The tab is showing.
    pub(in crate::ui::server_settings) open: bool,
    /// The role whose settings were asked for.
    asked: Option<Id>,
    /// The requirements as edited (None = as saved).
    edited: Option<Vec<Requirement>>,
}

/// Test hook `RUSTCORD_ROLE_DEMO=links` (offline only): the tab opens once with the role editor.
pub(in crate::ui::server_settings) fn demo_open(draft: &mut Draft) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if crate::config::offline_mode() && std::env::var("RUSTCORD_ROLE_DEMO").is_ok_and(|v| v == "links") {
        ONCE.call_once(|| draft.open = true);
    }
}

/// Asks for the settings; offline a sample takes its place.
fn fetch(cx: &mut UiCx<'_>, guild_id: Id, role_id: Id) {
    if crate::config::offline_mode() {
        cx.state.account.extras.apply(guild_id, ExtraKind::RoleLinks(role_id), Ok(crate::api::guild_admin::Extra::RoleLinks(demo())));
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::RoleLinks(role_id));
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::RoleLinks(role_id) }));
}

/// Offline sample: two requirements and three checks to add from.
fn demo() -> RoleLinks {
    let rule = |field: &str, op, value: &str| serde_json::json!({"connection_type": "application", "connection_metadata_field": field, "operator": op, "value": value, "application_id": "42"});
    let raw = serde_json::json!([[rule("level", 2, "10"), rule("joined", 6, "2025-01-01")], [rule("maintainer", 7, "1")]]);
    let mut links = RoleLinks::parse(raw).unwrap_or_default();
    let check = |key: &str, name: &str, kind| Requirement { key: key.into(), name: name.into(), kind, connection_type: "application".into(), application_id: Some(Id(42)), ..Default::default() };
    links.offered = vec![check("level", "Level", 2), check("joined", "Joined the project", 6), check("maintainer", "Maintainer", 7), check("commits", "Commits", 2)];
    links.name_rules();
    links
}

/// Checks the apps offer that `group` does not use yet.
fn unused<'a>(links: &'a RoleLinks, now: &[Requirement], group: usize) -> Vec<&'a Requirement> {
    links.offered.iter().filter(|c| !now.iter().any(|r| r.group == group && r.key == c.key && r.application_id == c.application_id)).collect()
}

/// The label of a rule: the app's name for the check, else the platform and field.
fn label(r: &Requirement) -> String {
    if r.connection_type == "application" || r.connection_type.is_empty() { r.name.clone() } else { format!("{} {}", r.connection_type, r.key) }
}

/// Why the requirements can't be saved yet, if they can't.
fn problem(now: &[Requirement]) -> Option<&'static str> {
    now.iter().find_map(Requirement::problem)
}

pub(in crate::ui::server_settings) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, role_id: Id, saved: bool, can: bool) {
    if saved {
        cx.view.server_settings_ui.links.edited = None;
        cx.view.server_settings_ui.links.asked = None;
    }
    if can && cx.view.server_settings_ui.links.asked != Some(role_id) {
        cx.view.server_settings_ui.links.asked = Some(role_id);
        fetch(cx, guild_id, role_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let result = match &state.account.extras.role_links {
        Some((r, x)) if *r == role_id && state.account.extras.guild_id == guild_id => Some(x),
        _ => None,
    };
    let s = &mut cx.view.server_settings_ui.links;
    let (mut retry, mut changed) = (false, false);
    hint(ui, theme, "Members get this role when the accounts they connect pass every requirement of one group below. Groups are alternatives.");
    if !can {
        hint(ui, theme, "You need the Manage Roles permission, and the role must be below your highest role.");
    }
    match result {
        _ if !can => {}
        None => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        Some(Err(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            if e.contains("unknown shape") {
                hint(ui, theme, "Rustcord can't read this role's link settings yet, so nothing here can be changed.");
            } else {
                retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
            }
        }
        Some(Ok(links)) => {
            let mut now = s.edited.clone().unwrap_or_else(|| links.requirements.clone());
            section_count(ui, theme, "Requirements", now.len());
            ui.add_space(4.0);
            if now.is_empty() {
                empty(ui, &pal, "No requirements yet. Add one to let members earn this role through their connections.");
            }
            let mut remove = None;
            let mut prev: Option<usize> = None;
            for (i, r) in now.iter_mut().enumerate() {
                if prev.is_some_and(|g| g != r.group) {
                    ui.label(RichText::new("or").size(pal.meta()).color(pal.muted));
                }
                prev = Some(r.group);
                let shown = label(r);
                ui.horizontal(|ui| {
                    ui.set_min_height(40.0);
                    let name = FontId::new(pal.ui(), crate::theme::medium_family());
                    ui.label(RichText::new(&shown).font(name).color(pal.text));
                    ui.label(RichText::new(comparison(r.kind)).color(pal.muted));
                    if !is_flag(r.kind) {
                        let hint_text = if matches!(r.kind, 5 | 6) { "2026-11-28" } else { "0" };
                        let before = r.value.clone();
                        ui.add(TextEdit::singleline(&mut r.value).hint_text(hint_text).desired_width(120.0)).on_hover_text(format!("Value for {shown}"));
                        if r.value != before {
                            changed = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, &pal, Btn::Ghost, "Remove", can).on_hover_text(format!("Remove the {shown} requirement")).clicked() {
                            remove = Some(i);
                        }
                    });
                });
                if let Some(why) = r.problem() {
                    error_text(ui, theme, why);
                }
                hairline(ui, &pal);
            }
            if let Some(i) = remove {
                now.remove(i);
                changed = true;
            }
            ui.add_space(12.0);
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            let last = now.last().map_or(0, |r| r.group);
            if links.offered.is_empty() {
                hint(ui, theme, "This role has no app to take checks from.");
            }
            // Adding to the last group is AND, a new group is OR.
            for (id, text, group) in [("rc_links_add", "Add a requirement", last), ("rc_links_or", "Add an alternative", last + 1)] {
                let free = unused(links, &now, group);
                if free.is_empty() || (group > last && now.is_empty()) {
                    continue;
                }
                ui.add_enabled_ui(can, |ui| {
                    egui::ComboBox::from_id_salt(id).selected_text(text).width(260.0).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                        for c in &free {
                            if ui.selectable_label(false, format!("{} {}", c.name, comparison(c.kind))).clicked() {
                                now.push(Requirement::added(c, &today, group));
                                changed = true;
                            }
                        }
                    });
                });
            }
            if changed {
                s.edited = (now != links.requirements).then_some(now.clone());
            }
            let dirty = s.edited.is_some();
            let why_not = problem(&now);
            let body = RoleLinks::body(&now);
            if let Some(OpState::Failed(e)) = &status {
                error_text(ui, theme, e);
            }
            match save_bar(ui, cx, dirty, why_not) {
                Some(true) => {
                    let cmd = AccountCommand::SetRoleLinks { guild_id, role_id, body };
                    apply(cx, guild_id, vec![Act::Save(cmd)]);
                }
                Some(false) => cx.view.server_settings_ui.links.edited = None,
                None => {}
            }
        }
    }
    if retry {
        cx.view.server_settings_ui.links.asked = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unused_checks_can_be_added() {
        let links = demo();
        let free = unused(&links, &links.requirements, 0);
        assert_eq!(free.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["maintainer", "commits"]);
        assert_eq!(unused(&links, &links.requirements, 2).len(), 4, "a new group starts empty");
        assert!(unused(&RoleLinks::default(), &[], 0).is_empty());
    }

    #[test]
    fn a_bad_value_blocks_saving() {
        let mut now = demo().requirements;
        assert_eq!(problem(&now), None);
        now[0].value = "ten".into();
        assert!(problem(&now).is_some());
    }

    #[test]
    fn the_sample_parses_into_what_the_tab_edits() {
        let d = demo();
        assert_eq!((d.requirements.len(), d.offered.len(), d.apps()), (3, 4, vec![Id(42)]));
    }
}
