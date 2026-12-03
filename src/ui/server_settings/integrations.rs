//! Server settings > Integrations: the apps added to the server (who added them and when) and
//! the Twitch or YouTube links, each with Remove. The list is
//! `GET /guilds/{g}/integrations` (`AccountState::extras`); removing one asks first, deletes it
//! (`DeleteIntegration`; an app's bot leaves with it) and asks for the list again. Manage Server.

use super::*;
use crate::api::guild_admin::{Extra, ExtraKind, Integration, MAX_INTEGRATIONS};
use crate::backend::ChatCommand;

mod permissions;
pub(super) use permissions::State;

/// Icon texture size (a 40 px icon at up to 2x).
const ICON_PX: u32 = 80;

/// May I see and remove integrations?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if state.guild_permissions(guild_id) & perm::MANAGE_GUILD != 0 { Ok(()) } else { Err("You need the Manage Server permission.") }
}

/// Texture keys of the open list (dropped when the page closes).
pub(super) fn icon_urls(list: &[Integration]) -> Vec<String> {
    list.iter().filter_map(icon_url).collect()
}

fn icon_url(i: &Integration) -> Option<String> {
    let app = i.application.as_ref()?;
    cdn::app_icon_url(app.id, app.icon.as_deref()?, ICON_PX)
}

/// Asks for the list; offline there is no backend, so a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        cx.state.account.extras.apply(guild_id, ExtraKind::Integrations, Ok(Extra::Integrations(demo())));
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Integrations);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Integrations }));
}

/// The name of an app on its permissions page: the integration's, else its id.
fn integration_title(state: &AppState, app: Id) -> String {
    let named = state.account.extras.integrations.as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.iter().find(|i| i.application.as_ref().is_some_and(|a| a.id == app)));
    named.map_or_else(|| format!("App {app}"), |i| i.title().to_owned())
}

/// Test hook (offline only): `RUSTCORD_PERMS_DEMO=<app id>[,<command id>]` opens that app's
/// permissions page once, with the command's card open.
fn demo_hook(cx: &mut UiCx<'_>, guild_id: Id) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DONE: AtomicBool = AtomicBool::new(false);
    let Ok(v) = std::env::var("RUSTCORD_PERMS_DEMO") else { return };
    if !crate::config::offline_mode() || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut parts = v.split(',').map(|p| p.trim().parse::<u64>().map(Id));
    if let Some(Ok(app)) = parts.next() {
        permissions::open(cx, guild_id, app);
        if let Some(Ok(cmd)) = parts.next() {
            permissions::open_card(cx, cmd);
        }
    }
}

/// Offline sample: two apps, a Twitch link and a YouTube link.
fn demo() -> Vec<Integration> {
    let user = |name: &str| Some(crate::api::guild_admin::AddedBy { id: Id(7), username: name.into(), global_name: None });
    let app = |id, name: &str| Some(crate::api::guild_admin::IntegrationApp { id: Id(id), name: name.into(), ..Default::default() });
    vec![
        Integration { id: Id(1), name: "Ticket Tool".into(), kind: "discord".into(), user: user("ana"), synced_at: Some("2026-09-14T10:00:00+00:00".into()), application: app(11, "Ticket Tool"), ..Default::default() },
        Integration { id: Id(1_100_000_000_000_000_000), name: "Rusty".into(), kind: "discord".into(), user: user("ben"), application: app(12, "Rusty"), ..Default::default() },
        Integration { id: Id(3), name: "ferris_live".into(), kind: "twitch".into(), user: user("ana"), subscriber_count: Some(128), ..Default::default() },
        Integration { id: Id(4), name: "Ferris Channel".into(), kind: "youtube".into(), user: user("ben"), subscriber_count: Some(1), ..Default::default() },
    ]
}

/// The line under a row's name: who added it and when, or the subscriber count.
fn subtitle(i: &Integration) -> String {
    let by = i.user.as_ref().map(|u| u.global_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| u.username.clone())).filter(|n| !n.is_empty());
    // Apps usually carry no sync time: the day the integration was made stands in.
    let when = i.synced_at.as_deref().map(crate::ui::format_timestamp).filter(|t| !t.is_empty()).or_else(|| Some(super::webhooks::created_on(i.id)).filter(|d| i.is_app() && !d.is_empty()));
    let mut parts = Vec::new();
    if !i.is_app() && let Some(n) = i.subscriber_count {
        parts.push(format!("{n} {}", if n == 1 { "subscriber" } else { "subscribers" }));
    }
    match (by, when) {
        (Some(b), Some(w)) => parts.push(format!("Added by {b} on {w}")),
        (Some(b), None) => parts.push(format!("Added by {b}")),
        (None, Some(w)) => parts.push(format!("Added on {w}")),
        (None, None) => {}
    }
    parts.join(" · ")
}

pub(super) fn integrations(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if let Some(app) = cx.view.server_settings_ui.integrations.app {
        let title = integration_title(cx.state, app);
        if !permissions::page(ui, cx, guild_id, app, &title) {
            cx.view.server_settings_ui.integrations = State::default();
        }
        return;
    }
    demo_hook(cx, guild_id);
    if settled(cx).is_some() {
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let check = allowed(state, guild_id);
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let busy = matches!(status, Some(OpState::Pending));
    let list = match &state.account.extras {
        x if x.guild_id == guild_id => x.integrations.as_ref(),
        _ => None,
    };
    let images = &mut *cx.images;
    let (mut acts, mut retry, mut open_app) = (Vec::new(), false, None);
    page_title(ui, theme, "Integrations");
    hint(ui, theme, "Apps added to this server and the Twitch or YouTube accounts linked to it. Removing an app takes it out of the server.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    if let Some(OpState::Failed(e)) = &status {
        error_text(ui, theme, e);
    }
    match list {
        None => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        Some(Err(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Ok(list)) => {
            let (apps, links): (Vec<&Integration>, Vec<&Integration>) = list.iter().partition(|i| i.is_app());
            for (title, rows, none) in [("Apps", apps, "No apps yet. Add one from its own page or an app directory."), ("Linked accounts", links, "No Twitch or YouTube accounts are linked.")] {
                section_count(ui, theme, title, rows.len());
                if title == "Apps" {
                    hint(ui, theme, &format!("{} of {MAX_INTEGRATIONS} integrations used, apps and linked accounts together", list.len()));
                }
                ui.add_space(4.0);
                if rows.is_empty() {
                    empty(ui, &pal, none);
                }
                for i in rows {
                    let remove = AccountCommand::DeleteIntegration { guild_id, integration_id: i.id };
                    let mut clicked = false;
                    egui::Sides::new().height(56.0).shrink_left().show(
                        ui,
                        |ui| {
                            let (icon, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                            match icon_url(i).and_then(|u| images.get(ui.ctx(), &u, ICON_PX, false)) {
                                Some(t) => egui::Image::from_texture(t).maintain_aspect_ratio(true).fit_to_exact_size(icon.size()).corner_radius(pal.radius).paint_at(ui, icon),
                                None => {
                                    ui.painter().rect_filled(icon, pal.radius, pal.tk.hover);
                                    let letter = i.title().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                                    ui.painter().text(icon.center(), Align2::CENTER_CENTER, letter, FontId::new(pal.heading(), crate::theme::medium_family()), pal.muted);
                                }
                            }
                            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), egui::Layout::top_down(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(egui::Label::new(RichText::new(i.title()).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                                let sub = format!("{} · {}", i.kind_label(), subtitle(i)).trim_end_matches(" · ").to_owned();
                                ui.add(egui::Label::new(RichText::new(sub).size(pal.meta()).color(pal.muted)).truncate());
                            });
                        },
                        |ui| {
                            let can = state.account_check(&remove).is_ok() && check.is_ok() && !busy;
                            let mut b = button(ui, &pal, Btn::Secondary, "Remove", can);
                            if let Err(why) = check {
                                b = b.on_disabled_hover_text(why);
                            }
                            clicked = b.on_hover_text(format!("Remove {}", i.title())).clicked();
                            if let Some(app) = i.application.as_ref().filter(|_| i.is_app()) {
                                let mut p = button(ui, &pal, Btn::Secondary, "Permissions", true);
                                p = p.on_hover_text(format!("Who can use the commands of {}", i.title()));
                                if p.clicked() {
                                    open_app = Some(app.id);
                                }
                            }
                        },
                    );
                    if clicked {
                        let body = if i.is_app() { "The app leaves the server and its commands stop working. Messages it sent stay." } else { "The linked account stops syncing its roles. Members keep the roles they have." };
                        acts.push(Act::Ask { title: format!("Remove {}?", i.title()), body: body.to_owned(), button: "Remove", then: remove, danger: true, watch: true });
                    }
                    hairline(ui, &pal);
                }
            }
        }
    }
    if let Some(app) = open_app {
        permissions::open(cx, guild_id, app);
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
    fn rows_say_who_added_them() {
        let d = demo();
        assert!(subtitle(&d[0]).starts_with("Added by ana on "));
        assert!(subtitle(&d[1]).starts_with("Added by ben on ") && subtitle(&d[1]).len() > 20, "no sync time: the id's day");
        assert_eq!(subtitle(&d[2]), "128 subscribers · Added by ana");
        assert_eq!(subtitle(&d[3]), "1 subscriber · Added by ben");
        assert_eq!(subtitle(&Integration::default()), "");
    }

    #[test]
    fn apps_and_links_split() {
        let d = demo();
        assert_eq!(d.iter().filter(|i| i.is_app()).count(), 2);
        assert!(icon_urls(&d).is_empty(), "no icon hash, no texture");
    }

    #[test]
    fn only_managers_may_look() {
        let state = AppState::default();
        assert!(allowed(&state, Id(1)).is_err());
    }
}
