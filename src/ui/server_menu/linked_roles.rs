//! Server menu > Linked roles: the roles a server gives to members whose connected accounts pass
//! its checks. The dialog lists them (from the server's role list, no request); a click on one asks
//! for its requirements and my standing (`CommunityCommand::LinkedRole`: one read when the role is
//! opened, one per Reload, never for all roles). A missing platform shows "Connect <service>",
//! which asks for that service's authorize page and opens it in the browser (the existing
//! Connections flow: Rustcord never sees a credential); Get role / Remove role is one request per
//! click (`ClaimLinkedRole`) and the gateway's member update shows the result.
//! The routes are unconfirmed (`api/community/linked.rs`): the dialog says so when a read fails.
//! The dialog rides on `Modal::PrivacySettings` (`privacy_modal` hands over while `active`), as
//! `ui/mod.rs` has no variant of its own for it.
//! Test hook `RUSTCORD_ROLE_DEMO=linked-roles` (offline only): the dialog opens once with sample
//! roles; `linked-roles:role` opens the first role, `linked-roles:done` as one I may remove.

use super::{UiCx, close, open as open_dialog};
use crate::api::community::LinkedRole;
use crate::api::guild_admin::{Requirement, comparison, is_flag};
use crate::backend::{Command, CommunityCommand, Fetch, LinkReply, LinkedSlot, Reply, SocialCommand};
use crate::model::{Id, Role, RoleTags};
use crate::ui::icons::Icon;
use crate::ui::messages::{Btn, MenuIcon, Pal, button, menu_item};
use crate::ui::{Modal, dialog, dialog_footer, hint};
use egui::{Color32, Frame, Margin, RichText, Sense, vec2};
use std::sync::PoisonError;

/// What the open dialog knows (reset with the dialog).
#[derive(Debug, Default)]
pub(super) struct LinkedUi {
    /// The role whose page is open (None = the list).
    role: Option<Id>,
    slot: Option<LinkedSlot>,
    data: Option<Result<LinkedRole, String>>,
    /// Get role (true) or Remove role (false) on its way.
    claim: Option<(bool, Reply)>,
    /// What the last click ended in: text, is it an error.
    note: Option<(String, bool)>,
    /// The authorize page being asked for: (service, answer).
    connect: Option<(String, LinkReply)>,
    /// A page was opened for this service: Reload follows.
    awaiting: Option<String>,
}

/// The server's linked roles, highest first.
pub(in crate::ui) fn roles(state: &crate::state::AppState, guild_id: Id) -> Vec<Role> {
    let mut list: Vec<Role> = state.guild(guild_id).map(|g| g.roles.iter().filter(|r| r.linked()).cloned().collect()).unwrap_or_default();
    list.sort_by_key(|r| std::cmp::Reverse(r.position));
    list
}

/// The server menu's entry, only for a server that has a linked role.
pub(super) fn menu_entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, text: Color32) {
    if !roles(cx.state, guild_id).is_empty() && menu_item(ui, "Linked roles", MenuIcon::Icon(Icon::Link), text) {
        open(cx, guild_id);
    }
}

pub(in crate::ui) fn open(cx: &mut UiCx<'_>, guild_id: Id) {
    open_dialog(cx, Modal::PrivacySettings { guild_id });
    cx.view.server_menu_ui.linked = Some(LinkedUi::default());
}

/// Whether the open `Modal::PrivacySettings` is this dialog.
pub(super) fn active(cx: &UiCx<'_>) -> bool {
    cx.view.server_menu_ui.linked.is_some()
}

/// One requirement's standing: platform checks are known from my connections, an app's checks only
/// from the server's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Met,
    /// A platform I have not connected.
    Missing,
    /// An app checks it: nothing to tell from here.
    App,
}

fn standing(r: &Requirement, connected: &[String]) -> Standing {
    if r.connection_type.is_empty() || r.connection_type == "application" {
        Standing::App
    } else if connected.contains(&r.connection_type) {
        Standing::Met
    } else {
        Standing::Missing
    }
}

/// The rule as a sentence: "Level is at least 10", "Maintainer is true".
fn sentence(r: &Requirement) -> String {
    let what = if r.connection_type == "application" || r.connection_type.is_empty() {
        r.name.clone()
    } else {
        format!("{} {}", crate::ui::cosmetics::platform(&r.connection_type).0, r.key)
    };
    if is_flag(r.kind) { format!("{what} {}", comparison(r.kind)) } else { format!("{what} {} {}", comparison(r.kind), r.value) }
}

/// The groups of a role's rules in order: (group number, its rules).
fn groups(links: &crate::api::guild_admin::RoleLinks) -> Vec<(usize, Vec<&Requirement>)> {
    let mut out: Vec<(usize, Vec<&Requirement>)> = Vec::new();
    for r in &links.requirements {
        match out.iter_mut().find(|(g, _)| *g == r.group) {
            Some((_, v)) => v.push(r),
            None => out.push((r.group, vec![r])),
        }
    }
    out
}

/// Platforms the rules need that I have not connected, each once.
fn missing(links: &crate::api::guild_admin::RoleLinks, connected: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in &links.requirements {
        if standing(r, connected) == Standing::Missing && !out.contains(&r.connection_type) {
            out.push(r.connection_type.clone());
        }
    }
    out
}

/// The apps whose checks the rules use, each once: a member proves those on the app's own page.
fn verify_apps(links: &crate::api::guild_admin::RoleLinks, connected: &[String]) -> Vec<Id> {
    let mut out: Vec<Id> = Vec::new();
    for app in links.requirements.iter().filter(|r| standing(r, connected) == Standing::App).filter_map(|r| r.application_id) {
        if !out.contains(&app) {
            out.push(app);
        }
    }
    out
}

/// The one line above the rules.
fn verdict(held: bool, eligible: Option<bool>) -> &'static str {
    match (held, eligible) {
        (true, _) => "You have this role.",
        (false, Some(true)) => "Your connected accounts pass the checks. Get the role below.",
        (false, Some(false)) => "Your connected accounts don't pass the checks yet.",
        (false, None) => "Discord decides when you press Get role; it didn't tell which checks you pass.",
    }
}

/// Asks for a role's page (one read).
fn load(cx: &mut UiCx<'_>, guild_id: Id, role_id: Id) {
    let Some(ui) = cx.view.server_menu_ui.linked.as_mut() else { return };
    (ui.role, ui.data, ui.note, ui.claim) = (Some(role_id), None, None, None);
    if crate::config::offline_mode() {
        ui.data = Some(Ok(demo_role()));
        ui.slot = None;
        return;
    }
    let slot = LinkedSlot::default();
    ui.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::LinkedRole { guild_id, role_id, slot }));
    if cx.state.social.connections.is_none() {
        cx.cmd.send(Command::Social(SocialCommand::FetchConnections));
    }
}

/// Takes the answers that arrived (the role's page, a claim, an authorize page).
fn poll(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let mut open_url = None;
    let Some(l) = cx.view.server_menu_ui.linked.as_mut() else { return };
    if let Some(slot) = l.slot.clone() {
        match std::mem::take(&mut *slot.lock().unwrap_or_else(PoisonError::into_inner)) {
            Fetch::Ready(r) => (l.slot, l.data) = (None, Some(Ok(r))),
            Fetch::Failed(e) => (l.slot, l.data) = (None, Some(Err(e))),
            Fetch::Loading => {}
        }
    }
    if let Some((give, reply)) = l.claim.clone()
        && let Some(r) = reply.lock().unwrap_or_else(PoisonError::into_inner).take()
    {
        l.claim = None;
        l.note = Some(match r {
            Ok(()) => (if give { "Requested. The role shows up in a moment." } else { "The role is being taken away." }.to_owned(), false),
            Err(e) => (format!("Could not {} the role: {e}", if give { "get" } else { "remove" }), true),
        });
    }
    if let Some((service, reply)) = l.connect.clone()
        && let Some(r) = reply.lock().unwrap_or_else(PoisonError::into_inner).take()
    {
        l.connect = None;
        match r {
            Ok(url) => (open_url, l.awaiting) = (Some(url), Some(service)),
            Err(e) => l.note = Some((format!("Could not start linking {service}: {e}"), true)),
        }
    }
    if let Some(url) = open_url {
        ctx.open_url(egui::OpenUrl::new_tab(url));
    }
}

/// `Modal::PrivacySettings` while `active`.
pub(super) fn modal(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    poll(ctx, cx);
    let name = cx.state.guild(guild_id).map(|g| g.name.clone()).unwrap_or_default();
    let list = roles(cx.state, guild_id);
    let held: Vec<Id> = cx.state.my_members.get(&guild_id).map(|m| m.roles.clone()).unwrap_or_default();
    let connected: Vec<String> = match &cx.state.social.connections {
        Some(Ok(l)) => l.iter().map(|a| a.kind.clone()).collect(),
        _ => Vec::new(),
    };
    let connections_known = matches!(cx.state.social.connections, Some(Ok(_)));
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let (opened, data, note, claiming, connecting, awaiting) = {
        let l = cx.view.server_menu_ui.linked.as_ref();
        (l.and_then(|l| l.role), l.and_then(|l| l.data.clone()), l.and_then(|l| l.note.clone()), l.is_some_and(|l| l.claim.is_some()), l.is_some_and(|l| l.connect.is_some()), l.and_then(|l| l.awaiting.clone()))
    };
    let loading = cx.view.server_menu_ui.linked.as_ref().is_some_and(|l| l.slot.is_some());
    let role = opened.and_then(|id| list.iter().find(|r| r.id == id));
    // What a click did: (open a role, back to the list, connect a platform, claim, reload, settings).
    let (mut pick, mut back, mut connect, mut claim, mut reload, mut settings, mut verify) = (None, false, None, None, false, false, None);
    let title = match role {
        Some(r) => r.name.clone(),
        None => format!("Linked roles in {name}"),
    };
    let resp = dialog(ctx, theme, "rc_linked_roles", 520.0, &title, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let Some(role) = role else {
            hint(ui, theme, "A server gives these roles to members whose connected accounts pass its checks, such as account age or data from an app.");
            ui.add_space(4.0);
            for r in &list {
                let has = held.contains(&r.id);
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                let fill = if resp.hovered() || resp.has_focus() { pal.tk.hover } else { pal.tint() };
                ui.painter().rect_filled(rect, pal.card_radius(), fill);
                let color = if r.color != 0 { crate::theme::readable_on(crate::ui::rgb(r.color), fill) } else { pal.text };
                ui.painter().text(rect.left_center() + vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, &r.name, egui::FontId::new(pal.ui(), crate::theme::medium_family()), color);
                let tail = if has { "You have it" } else { "Check" };
                ui.painter().text(rect.right_center() - vec2(14.0, 0.0), egui::Align2::RIGHT_CENTER, tail, egui::FontId::proportional(pal.meta()), pal.muted);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {tail}", r.name)));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("See what this role asks for").clicked() {
                    pick = Some(r.id);
                }
            }
            ui.add_space(8.0);
            return dialog_footer(ui, |ui| button(ui, &pal, Btn::Primary, "Done", true).clicked());
        };
        let has = held.contains(&role.id);
        if button(ui, &pal, Btn::Ghost, "All linked roles", true).on_hover_text("Back to the list").clicked() {
            back = true;
        }
        match &data {
            None => {
                ui.add_space(8.0);
                ui.spinner();
            }
            Some(Err(e)) => {
                crate::ui::server_menu::error_text(ui, theme, &format!("Could not load what this role asks for: {e}"));
                if button(ui, &pal, Btn::Secondary, "Retry", !loading).clicked() {
                    reload = true;
                }
            }
            Some(Ok(d)) => {
                ui.add(egui::Label::new(RichText::new(verdict(has, d.eligible)).color(pal.text)).wrap());
                if d.links.requirements.is_empty() {
                    hint(ui, theme, "This role has no checks that Rustcord can show.");
                }
                let all = groups(&d.links);
                for (i, (_, rules)) in all.iter().enumerate() {
                    if i > 0 {
                        ui.label(RichText::new("or").size(pal.meta()).color(pal.muted));
                    }
                    Frame::new().fill(pal.tint()).corner_radius(pal.card_radius()).inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        if rules.len() > 1 {
                            ui.label(RichText::new("All of these").size(pal.meta()).color(pal.muted));
                        }
                        for r in rules {
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(RichText::new(sentence(r)).color(pal.text)).wrap());
                                let (text, color) = match standing(r, &connected) {
                                    Standing::Met => ("Connected", pal.muted),
                                    Standing::Missing if connections_known => ("Not connected", pal.tk.danger_label),
                                    Standing::Missing => ("Needs a connection", pal.muted),
                                    Standing::App => ("Checked by the app", pal.muted),
                                };
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(text).size(pal.meta()).color(color)));
                            });
                        }
                    });
                }
                for kind in missing(&d.links, &connected) {
                    let service = crate::ui::cosmetics::platform(&kind).0;
                    if button(ui, &pal, Btn::Secondary, &format!("Connect {service}"), !connecting).on_hover_text(format!("Opens {service}'s page in your browser to link the account")).clicked() {
                        connect = Some(kind);
                    }
                }
                let apps = verify_apps(&d.links, &connected);
                for &app in &apps {
                    if button(ui, &pal, Btn::Secondary, "Verify with the app", !connecting).on_hover_text("Opens the app's page in your browser to prove what it checks").clicked() {
                        verify = Some(app);
                    }
                }
                if apps.is_empty() && d.links.requirements.iter().any(|r| standing(r, &connected) == Standing::App) && button(ui, &pal, Btn::Ghost, "Open Connections", true).on_hover_text("Your accounts and the apps you linked, in settings").clicked() {
                    settings = true;
                }
                if let Some(service) = &awaiting {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(format!("Finish linking {service} in your browser, then reload.")).size(pal.meta()).color(pal.muted)).wrap());
                        if button(ui, &pal, Btn::Ghost, "Reload", !loading).clicked() {
                            reload = true;
                        }
                    });
                }
                ui.add_space(4.0);
                if let Some((text, error)) = &note {
                    if *error {
                        crate::ui::server_menu::error_text(ui, theme, text);
                    } else {
                        hint(ui, theme, text);
                    }
                }
                return dialog_footer(ui, |ui| {
                    let (label, ok, tip) = if has {
                        ("Remove role", !claiming, "Give this role up. You can get it again while your accounts pass the checks")
                    } else {
                        ("Get role", !claiming && d.eligible != Some(false), if d.eligible == Some(false) { "Your accounts don't pass the checks yet" } else { "Ask the server for this role" })
                    };
                    let clicked = button(ui, &pal, if has { Btn::Secondary } else { Btn::Primary }, if claiming { "Working" } else { label }, ok).on_hover_text(tip).clicked();
                    if clicked {
                        claim = Some(!has);
                    }
                    button(ui, &pal, Btn::Ghost, "Done", true).clicked()
                });
            }
        }
        ui.add_space(8.0);
        dialog_footer(ui, |ui| button(ui, &pal, Btn::Ghost, "Done", true).clicked())
    });
    if let Some(id) = pick {
        load(cx, guild_id, id);
    }
    if back && let Some(l) = cx.view.server_menu_ui.linked.as_mut() {
        *l = LinkedUi::default();
    }
    if reload && let Some(id) = opened {
        if let Some(l) = cx.view.server_menu_ui.linked.as_mut() {
            l.awaiting = None;
        }
        load(cx, guild_id, id);
        cx.cmd.send(Command::Social(SocialCommand::FetchConnections));
    }
    if let (Some(kind), Some(l)) = (connect, cx.view.server_menu_ui.linked.as_mut()) {
        let reply = LinkReply::default();
        l.connect = Some((kind.clone(), reply.clone()));
        cx.cmd.send(Command::Social(SocialCommand::AuthorizeConnection { kind, reply }));
    }
    if let (Some(app), Some(l)) = (verify, cx.view.server_menu_ui.linked.as_mut()) {
        let reply = LinkReply::default();
        l.connect = Some(("the app".to_owned(), reply.clone()));
        cx.cmd.send(Command::Community(CommunityCommand::AppVerifyUrl { app, reply }));
    }
    if let (Some(give), Some(id), Some(l)) = (claim, opened, cx.view.server_menu_ui.linked.as_mut()) {
        let reply = Reply::default();
        (l.claim, l.note) = (Some((give, reply.clone())), None);
        cx.cmd.send(Command::Community(CommunityCommand::ClaimLinkedRole { guild_id, role_id: id, give, reply }));
    }
    if settings {
        close(cx);
        (cx.view.settings_open, cx.view.settings_page) = (true, crate::ui::user_settings::Page::Connections);
        return;
    }
    if resp.inner || resp.should_close() {
        close(cx);
    }
}

/// Offline sample: a level check of an app, a yes or no, and a GitHub account.
fn demo_role() -> LinkedRole {
    let rule = |kind: &str, field: &str, op, value: &str, app: Option<&str>| {
        let mut v = serde_json::json!({"connection_type": kind, "connection_metadata_field": field, "operator": op, "value": value});
        if let Some(a) = app {
            v["application_id"] = serde_json::json!(a);
        }
        v
    };
    let raw = serde_json::json!([[rule("application", "level", 2, "10", Some("42")), rule("github", "verified", 7, "1", None)], [rule("steam", "verified", 7, "1", None)]]);
    let mut links = crate::api::guild_admin::RoleLinks::parse(raw).unwrap_or_default();
    links.requirements[0].name = "Level".into();
    LinkedRole { links, eligible: Some(false) }
}

/// The test hook: opens the dialog once with a linked role in the open server.
pub(super) fn demo_open(cx: &mut UiCx<'_>, guild_id: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(mode) = std::env::var("RUSTCORD_ROLE_DEMO").ok().filter(|v| crate::config::offline_mode() && v.starts_with("linked-roles")) else { return };
    ONCE.call_once(|| {
        let tags = Some(RoleTags { guild_connections: true });
        let role = |id, name: &str, position, color| Role { id: Id(id), name: name.into(), position, color, tags, ..Default::default() };
        if let Some(g) = cx.state.guilds.iter_mut().find(|g| g.id == guild_id) {
            g.roles.push(role(7_700_000_000_000_020, "Verified Rustacean", 3, 0xE0_6C_2D));
            g.roles.push(role(7_700_000_000_000_021, "Maintainer", 2, 0));
        }
        if mode.ends_with(":done") && let Some(m) = cx.state.my_members.get_mut(&guild_id) {
            m.roles.push(Id(7_700_000_000_000_020));
        }
        open(cx, guild_id);
        if mode.contains(":role") || mode.ends_with(":done") {
            load(cx, guild_id, Id(7_700_000_000_000_020));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: &str, op: u8, value: &str) -> Requirement {
        Requirement { key: "f".into(), name: "Level".into(), kind: op, value: value.into(), connection_type: kind.into(), ..Default::default() }
    }

    #[test]
    fn a_platform_rule_is_met_by_a_connection_and_an_app_rule_is_the_apps() {
        let have = ["github".to_owned()];
        assert_eq!(standing(&rule("github", 7, ""), &have), Standing::Met);
        assert_eq!(standing(&rule("steam", 7, ""), &have), Standing::Missing);
        assert_eq!(standing(&rule("application", 2, "3"), &have), Standing::App);
        assert_eq!(standing(&rule("", 2, "3"), &[]), Standing::App);
    }

    #[test]
    fn rules_read_as_sentences() {
        assert_eq!(sentence(&rule("application", 2, "10")), "Level is at least 10");
        assert_eq!(sentence(&rule("application", 7, "1")), "Level is true");
        assert_eq!(sentence(&rule("github", 7, "1")), "GitHub f is true");
    }

    #[test]
    fn only_platforms_i_lack_get_a_connect_button_once_each() {
        let links = crate::api::guild_admin::RoleLinks { requirements: vec![rule("steam", 7, ""), rule("steam", 7, ""), rule("github", 7, ""), rule("application", 2, "1")], offered: Vec::new() };
        assert_eq!(missing(&links, &["github".to_owned()]), ["steam"]);
        assert!(missing(&links, &["github".to_owned(), "steam".to_owned()]).is_empty());
    }

    #[test]
    fn each_app_gets_one_verify_button() {
        let app = |id| Requirement { application_id: Some(Id(id)), ..rule("application", 2, "1") };
        let links = crate::api::guild_admin::RoleLinks { requirements: vec![app(7), app(7), app(9), rule("steam", 7, "")], offered: Vec::new() };
        assert_eq!(verify_apps(&links, &[]), [Id(7), Id(9)]);
    }

    #[test]
    fn the_verdict_never_claims_what_the_server_did_not_say() {
        assert_eq!(verdict(true, Some(false)), "You have this role.");
        assert!(verdict(false, Some(true)).contains("pass"));
        assert!(verdict(false, Some(false)).contains("don't pass"));
        assert!(verdict(false, None).contains("didn't tell"));
    }

    #[test]
    fn rules_group_in_order_of_their_group_number() {
        let mut a = rule("github", 7, "");
        let mut b = rule("steam", 7, "");
        let mut c = rule("twitch", 7, "");
        (a.group, b.group, c.group) = (0, 1, 0);
        let links = crate::api::guild_admin::RoleLinks { requirements: vec![a, b, c], offered: Vec::new() };
        let g = groups(&links);
        assert_eq!((g.len(), g[0].1.len(), g[1].1.len()), (2, 2, 1));
    }

    #[test]
    fn only_linked_roles_are_listed_highest_first() {
        let role = |id, position, linked: bool| Role { id: Id(id), position, tags: linked.then_some(RoleTags { guild_connections: true }), ..Default::default() };
        let mut s = crate::state::AppState::default();
        s.guilds = vec![crate::model::Guild { id: Id(1), roles: vec![role(10, 1, true), role(11, 5, false), role(12, 3, true)], ..Default::default() }];
        assert_eq!(roles(&s, Id(1)).iter().map(|r| r.id.0).collect::<Vec<_>>(), [12, 10]);
        assert!(roles(&s, Id(2)).is_empty());
    }
}
