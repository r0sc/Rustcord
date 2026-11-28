//! Settings → Connections (docs/COSMETICS_NOTES.md §10): my connected accounts, loaded with one
//! `GET /users/@me/connections` each time the page opens. Each card has "Display on profile" /
//! "Display as status" switches (`PATCH`; the answer reloads the list) and a remove button
//! behind a confirmation (`DELETE`, which also leaves servers joined through the account).
//! "Add a connection" asks for the service's authorize page (`GET /connections/{type}/authorize`)
//! and opens it in the browser; discord.com finishes the link there, then "Reload" refreshes the list.
//! OWNERSHIP: cosmetics-display engineer.

use super::super::messages::Pal;
use super::super::{UiCx, bold, cosmetics, hint, one_line};
use crate::backend::{Command, ConnectionChange, LinkReply, SocialCommand};
use crate::model::ConnectedAccount;
use egui::{Frame, Margin, Rect, RichText, Sense, Vec2, pos2, vec2};

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let pal = Pal::new(cx.theme);
    demo(ui.ctx(), cx);
    // Shown in the previous pass too = still the same opening; otherwise load the list once.
    let seen = egui::Id::unique("rc_connections_page_pass");
    let pass = ui.ctx().cumulative_pass_nr();
    let last = ui.ctx().data(|d| d.get_temp::<u64>(seen));
    ui.ctx().data_mut(|d| d.insert_temp(seen, pass));
    if last.is_none_or(|p| p + 1 < pass) {
        // An answer that came in while the page was closed must not open the browser now.
        ui.ctx().data_mut(|d| d.remove_temp::<(String, LinkReply)>(asking()));
        if !super::super::sidebar::nav_demo("profile") {
            cx.cmd.send(Command::Social(SocialCommand::FetchConnections));
        }
    }
    hint(ui, cx.theme, "Accounts linked to your profile. Adding one opens the service's page in your browser.");
    ui.add_space(8.0);
    add_row(ui, cx, &pal);
    let list = match &cx.state.social.connections {
        None => {
            ui.spinner();
            return;
        }
        Some(Err(e)) => {
            // Devices' and Authorized Apps' empty state (lists.rs `loaded`); Retry sends the fetch again.
            let reason = e.split_once(": ").map_or(e.as_str(), |(_, r)| r);
            super::empty_state(ui, cx, "🔌", "Couldn't load connections", reason, None);
            if ui.vertical_centered(|ui| ui.button("Retry").clicked()).inner {
                cx.state.social.connections = None;
                cx.cmd.send(Command::Social(SocialCommand::FetchConnections));
            }
            return;
        }
        Some(Ok(list)) => list.iter().filter(|a| cosmetics::shown_connection(&a.kind)).cloned().collect::<Vec<_>>(),
    };
    // Only above the cards: the spinner and the empty state start where Devices' do.
    ui.add_space(12.0);
    if list.is_empty() {
        hint(ui, cx.theme, "No connected accounts.");
    }
    for a in &list {
        card(ui, cx, &pal, a);
        ui.add_space(8.0);
    }
}

/// Services Add offers: those whose authorize page needs nothing typed first. Domain, Mastodon and
/// Bluesky ask for a name before they can start, so they stay on discord.com.
const SERVICES: [&str; 21] = [
    "amazon-music", "bungie", "crunchyroll", "ebay", "epicgames", "facebook", "github", "letterboxd", "paypal", "playstation", "reddit", "roblox", "spotify", "steam", "tiktok", "twitch",
    "twitter", "xbox", "youtube", "battlenet", "riotgames",
];

/// The request for one service's authorize page that is under way (service, answer slot).
fn asking() -> egui::Id {
    egui::Id::unique("rc_connection_asking")
}

/// The service whose page was opened and whose link I have not reloaded the list for yet.
fn awaiting() -> egui::Id {
    egui::Id::unique("rc_connection_awaiting")
}

/// What an answered authorize request does: the https link to open, or the toast text.
fn answer(service: &str, reply: Result<String, String>) -> Result<String, String> {
    reply.map_err(|e| format!("Could not start linking {service}: {e}"))
}

/// "Add a connection" with its service menu; shows the waiting line once a page was opened.
fn add_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal) {
    let ctx = ui.ctx().clone();
    let pending: Option<(String, LinkReply)> = ctx.data(|d| d.get_temp(asking()));
    if let Some((kind, reply)) = &pending {
        let done = reply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(r) = done {
            ctx.data_mut(|d| d.remove_temp::<(String, LinkReply)>(asking()));
            let service = cosmetics::platform(kind).0;
            match answer(&service, r) {
                Ok(url) => {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                    ctx.data_mut(|d| d.insert_temp(awaiting(), service));
                }
                Err(e) => cx.view.toast(e, true),
            }
        }
    }
    let busy = ctx.data(|d| d.get_temp::<(String, LinkReply)>(asking())).is_some();
    let mut pick = None;
    ui.horizontal(|ui| {
        let label = if busy { "Opening…" } else { "Add a connection" };
        let b = crate::ui::messages::button(ui, pal, crate::ui::messages::Btn::Secondary, label, !busy);
        egui::Popup::menu(&b).show(|ui| {
            crate::ui::messages::menu_setup(ui);
            let mut list: Vec<(String, &str)> = SERVICES.iter().map(|k| (cosmetics::platform(k).0, *k)).collect();
            list.sort_by_key(|(n, _)| n.to_lowercase());
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (name, kind) in &list {
                    if crate::ui::messages::menu_item(ui, name, crate::ui::messages::MenuIcon::Glyph(""), pal.text) {
                        pick = Some(*kind);
                    }
                }
            });
        });
    });
    if let Some(kind) = pick {
        let reply = LinkReply::default();
        ctx.data_mut(|d| d.insert_temp(asking(), (kind.to_owned(), reply.clone())));
        cx.cmd.send(Command::Social(SocialCommand::AuthorizeConnection { kind: kind.to_owned(), reply }));
    }
    if let Some(service) = ctx.data(|d| d.get_temp::<String>(awaiting())) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.label(RichText::new(format!("Finish linking {service} in your browser, then reload the list.")).size(pal.meta()).color(pal.muted));
            if crate::ui::messages::button(ui, pal, crate::ui::messages::Btn::Ghost, "Reload", true).clicked() {
                ctx.data_mut(|d| d.remove_temp::<String>(awaiting()));
                cx.cmd.send(Command::Social(SocialCommand::FetchConnections));
            }
        });
    }
}

/// One account: icon, name, platform, ✔; the remove button; the switches.
fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, a: &ConnectedAccount) {
    let (platform, _) = cosmetics::platform(&a.kind);
    Frame::new().fill(pal.tint()).corner_radius(pal.card_radius()).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let icon = Rect::from_min_size(pos2(head.left(), head.center().y - 16.0), Vec2::splat(32.0));
        cosmetics::paint_platform_icon(ui.painter(), icon, &a.kind);
        let x = icon.right() + 12.0;
        let name = one_line(ui, a.name.as_str(), bold(pal.size), pal.text, head.right() - x - 100.0);
        let sub = one_line(ui, if a.verified { format!("{platform} · Verified") } else { platform.clone() }, egui::FontId::proportional(pal.meta()), pal.muted, head.right() - x - 100.0);
        let top = head.center().y - (name.size().y + sub.size().y) / 2.0;
        let name_h = name.size().y;
        ui.painter().galley(pos2(x, top), name, pal.text);
        ui.painter().galley(pos2(x, top + name_h), sub, pal.muted);
        let mut refresh = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(head.right() - 68.0, head.top() + 2.0), pos2(head.right() - 36.0, head.max.y))));
        if crate::ui::messages::vector_button(&mut refresh, pal, crate::ui::icons::Icon::Refresh, "Refresh", 32.0, false, pal.text).clicked() {
            cx.cmd.send(Command::Social(SocialCommand::RefreshConnection { kind: a.kind.clone(), id: a.id.clone() }));
        }
        let mut remove = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(head.right() - 32.0, head.top() + 2.0), head.max)));
        if crate::ui::messages::vector_button(&mut remove, pal, crate::ui::icons::Icon::Trash, "Remove", 32.0, false, pal.danger).clicked() {
            let body = format!("Disconnect your {platform} account \"{}\"? Servers you joined through it may remove you.", a.name);
            cx.view.confirm("Remove this connection?", body, "Remove", Command::Social(SocialCommand::RemoveConnection { kind: a.kind.clone(), id: a.id.clone() }));
        }
        ui.add_space(6.0);
        let mut visible = a.visibility.unwrap_or(0) == 1;
        if toggle(ui, pal, "Display on profile", &mut visible) {
            update(cx, a, ConnectionChange { visibility: Some(visible), ..Default::default() });
        }
        if a.has_details() {
            let mut details = a.metadata_visibility == Some(1);
            if toggle(ui, pal, "Display details on profile", &mut details) {
                update(cx, a, ConnectionChange { metadata_visibility: Some(details), ..Default::default() });
            }
        }
        if let Some(mut on) = a.show_activity
            && toggle(ui, pal, "Display as status", &mut on)
        {
            update(cx, a, ConnectionChange { show_activity: Some(on), ..Default::default() });
        }
    });
}

fn toggle(ui: &mut egui::Ui, pal: &Pal, label: &str, on: &mut bool) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| super::switch(ui, pal, on, label).changed()).inner
    })
    .inner
}

/// Shows the switch at once, then sends the change (the answer reloads the list).
fn update(cx: &mut UiCx<'_>, a: &ConnectedAccount, change: ConnectionChange) {
    if let Some(Ok(list)) = &mut cx.state.social.connections
        && let Some(c) = list.iter_mut().find(|c| c.kind == a.kind && c.id == a.id)
    {
        apply(c, &change);
    }
    cx.cmd.send(Command::Social(SocialCommand::UpdateConnection { kind: a.kind.clone(), id: a.id.clone(), change }));
}

/// The flipped switches, as the list shows them before the answer comes.
fn apply(c: &mut ConnectedAccount, change: &ConnectionChange) {
    if let Some(v) = change.visibility {
        c.visibility = Some(u8::from(v));
    }
    if let Some(v) = change.metadata_visibility {
        c.metadata_visibility = Some(u8::from(v));
    }
    if change.show_activity.is_some() {
        c.show_activity = change.show_activity;
    }
}

/// `RUSTCORD_NAV_DEMO=profile`: sample connections (no request); with `connect:waiting` the page
/// also shows the line after a service's page was opened.
fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if cx.state.social.connections.is_some() || !super::super::sidebar::nav_demo("profile") {
        return;
    }
    let acc = |kind: &str, name: &str, verified: bool, visible: u8, activity: Option<bool>| ConnectedAccount {
        kind: kind.into(),
        id: format!("{name}-id"),
        name: name.into(),
        verified,
        visibility: Some(visible),
        show_activity: activity,
        metadata_visibility: Some(1),
        metadata: (kind != "steam").then(|| serde_json::Map::from_iter([("followers".to_owned(), serde_json::json!("128"))])),
    };
    if super::super::sidebar::nav_demo_value("connect") == Some("waiting") {
        ctx.data_mut(|d| d.insert_temp(awaiting(), cosmetics::platform("github").0));
    }
    cx.state.social.connections = Some(Ok(vec![
        acc("github", "ferris-dev", true, 1, None),
        acc("spotify", "Ferris", true, 1, Some(true)),
        acc("steam", "crabby", false, 0, Some(false)),
    ]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_service_has_a_name_and_the_menu_order_is_alphabetical() {
        for k in SERVICES {
            assert!(!cosmetics::platform(k).0.is_empty() && cosmetics::shown_connection(k), "{k}");
        }
        let mut names: Vec<String> = SERVICES.iter().map(|k| cosmetics::platform(k).0).collect();
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), n, "no service twice");
        assert_eq!(names[0], "Amazon Music");
    }

    #[test]
    fn details_show_only_with_something_to_hide() {
        let acc = |vis, meta: Option<&str>| ConnectedAccount {
            metadata_visibility: vis,
            metadata: meta.map(|m| serde_json::from_str(m).unwrap()),
            ..Default::default()
        };
        assert!(acc(Some(1), Some(r#"{"followers":"3"}"#)).has_details());
        assert!(!acc(Some(1), Some("{}")).has_details(), "empty details");
        assert!(!acc(Some(1), None).has_details(), "no details");
        assert!(!acc(None, Some(r#"{"a":"b"}"#)).has_details(), "the wire did not say");
        let wire: ConnectedAccount = serde_json::from_str(r#"{"type":"github","id":"1","name":"n","metadata":null,"metadata_visibility":0}"#).unwrap();
        assert_eq!((wire.metadata_visibility, wire.has_details()), (Some(0), false));
    }

    #[test]
    fn a_flipped_switch_shows_before_the_answer() {
        let mut c = ConnectedAccount { visibility: Some(1), show_activity: Some(false), ..Default::default() };
        apply(&mut c, &ConnectionChange { metadata_visibility: Some(false), ..Default::default() });
        assert_eq!((c.visibility, c.metadata_visibility, c.show_activity), (Some(1), Some(0), Some(false)));
        apply(&mut c, &ConnectionChange { visibility: Some(false), show_activity: Some(true), ..Default::default() });
        assert_eq!((c.visibility, c.metadata_visibility, c.show_activity), (Some(0), Some(0), Some(true)));
    }

    #[test]
    fn an_answer_opens_the_link_or_names_the_service_in_the_error() {
        assert_eq!(answer("GitHub", Ok("https://github.com/x".into())), Ok("https://github.com/x".into()));
        assert_eq!(answer("GitHub", Err("Not connected".into())), Err("Could not start linking GitHub: Not connected".into()));
    }
}
