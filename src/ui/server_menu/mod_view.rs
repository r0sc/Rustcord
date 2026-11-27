//! Mod View: one member's account, roles, timeout and recent messages in the server, with the
//! moderation actions next to them. Opened from a member's menu (and the server settings'
//! Members page) for people with a moderation permission; it rides on `Modal::Moderate`
//! (`ServerMenuUi::mod_view` set), so Esc, the backdrop and the single-modal rule work as for
//! Kick and Ban. The member (`GET /users/{u}/profile?guild_id=`) and their messages (a guild
//! search by author, newest first, one page) load in parallel into a slot the backend fills.

use super::*;
use crate::backend::{CommunityCommand, Fetch, ModMessages, ModView, ModViewSlot, TIMEOUT_PRESETS};
use crate::model::{Message, Role};

/// The open Mod View's draft.
#[derive(Debug)]
pub(super) struct ModViewUi {
    slot: ModViewSlot,
    /// Timeout length picked (seconds).
    secs: u32,
}

fn lock(slot: &ModViewSlot) -> std::sync::MutexGuard<'_, ModView> {
    slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Opens the Mod View for a member and asks for what it shows (two requests, one click).
pub(super) fn open(cx: &mut UiCx<'_>, guild_id: Id, user_id: Id) {
    let slot = ModViewSlot::default();
    let cmd = CommunityCommand::ModView { guild_id, user_id, slot: slot.clone() };
    if let Err(why) = cmd.check(cx.state) {
        return cx.view.toast(why, true);
    }
    super::open(cx, Modal::Moderate { guild_id, user_id, ban: false });
    cx.view.server_menu_ui.mod_view = Some(ModViewUi { slot, secs: 3600 });
    cx.cmd.send(Command::Community(cmd));
}

/// Test hook `RUSTCORD_MOD_DEMO=1` with `RUSTCORD_OPEN=modal:kick`: the Mod View with sample
/// data instead of a request (offline screenshots).
pub(super) fn demo_wanted(cx: &UiCx<'_>) -> bool {
    cx.view.server_menu_ui.mod_view.is_none() && std::env::var_os("RUSTCORD_MOD_DEMO").is_some()
}

pub(super) fn demo(cx: &mut UiCx<'_>, guild_id: Id, user_id: Id) {
    use crate::api::community::ModMember;
    let user = cx.state.users.get(&user_id).cloned().unwrap_or_default();
    let channels: Vec<Id> = cx.state.channels.values().filter(|c| c.guild_id == Some(guild_id) && c.is_text_chat()).map(|c| c.id).take(2).collect();
    let roles: Vec<Id> = cx.state.guild(guild_id).map(|g| g.roles.iter().filter(|r| r.id != guild_id).map(|r| r.id).take(3).collect()).unwrap_or_default();
    let now = chrono::Utc::now();
    let member = ModMember {
        user_id,
        username: user.username.clone(),
        global_name: user.global_name.clone(),
        roles,
        joined_at: Some((now - chrono::Duration::days(212)).to_rfc3339()),
        timeout_until: Some((now + chrono::Duration::hours(3)).to_rfc3339()),
        in_server: true,
        ..Default::default()
    };
    let text = ["Does anyone know when the next event starts?", "ok that was not a joke, please stop", "https://example.com/rules is where it is written down"];
    let list = text
        .iter()
        .enumerate()
        .map(|(i, t)| Message {
            id: Id::from_timestamp_ms((now - chrono::Duration::hours(i as i64 * 7 + 1)).timestamp_millis() as u64),
            channel_id: channels.get(i % channels.len().max(1)).copied().unwrap_or_default(),
            author: user.clone(),
            content: (*t).to_owned(),
            timestamp: (now - chrono::Duration::hours(i as i64 * 7 + 1)).to_rfc3339(),
            ..Default::default()
        })
        .collect();
    let slot = ModViewSlot::default();
    *lock(&slot) = ModView { member: Fetch::Ready(member), messages: Fetch::Ready(ModMessages { total: 14, list }) };
    cx.view.server_menu_ui.mod_view = Some(ModViewUi { slot, secs: 3600 });
}

/// "12.03.2026" of an ISO time.
fn day(iso: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(iso).ok()?;
    Some(t.with_timezone(&chrono::Local).format("%d.%m.%Y").to_string())
}

/// The account's creation day, from the snowflake.
fn created(user_id: Id) -> Option<String> {
    let t = chrono::DateTime::from_timestamp_millis(i64::try_from(user_id.timestamp_ms()).ok()?)?;
    day(&t.to_rfc3339())
}

/// "Label    value" rows.
fn fact(ui: &mut egui::Ui, pal: &Pal, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui_with_layout(vec2(120.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(label).size(pal.meta()).color(pal.muted)).selectable(false)));
        ui.add(egui::Label::new(RichText::new(value).color(pal.text)).truncate());
    });
}

enum Act {
    Timeout(Option<u32>),
    Kick,
    Ban,
    Jump(Id, Id),
}

/// The timeout end and role ids to show: the cached member's (the gateway keeps it current after a
/// timeout or a role change), else what the profile fetch said when the view opened.
fn live_state(cached: Option<&crate::model::Member>, fetched: Option<(Option<String>, Vec<Id>)>) -> (Option<String>, Vec<Id>) {
    match (cached, fetched) {
        (Some(m), _) => (m.communication_disabled_until.clone(), m.roles.clone()),
        (None, Some(f)) => f,
        (None, None) => (None, Vec::new()),
    }
}

/// The Mod View (`Modal::Moderate` with `ServerMenuUi::mod_view` set).
pub(super) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, user_id: Id) {
    let Some(slot) = cx.view.server_menu_ui.mod_view.as_ref().map(|v| v.slot.clone()) else { return };
    // The dialog needs the theme while its content needs all of `cx`.
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let data = lock(&slot);
    let fetched = match &data.member {
        Fetch::Ready(m) => Some(m.clone()),
        _ => None,
    };
    let user = cx.state.users.get(&user_id).cloned().or_else(|| fetched.as_ref().map(|m| crate::model::User { id: user_id, username: m.username.clone(), global_name: m.global_name.clone(), avatar: m.avatar.clone(), ..Default::default() }));
    let member = crate::backend::cached_member(cx.state, guild_id, user_id).cloned();
    let member = member.as_ref();
    let name = user.as_ref().map_or_else(|| user_id.to_string(), |u| cx.state.member_display_name(Some(guild_id), u, member));
    let (until, role_ids) = live_state(member, fetched.as_ref().map(|m| (m.timeout_until.clone(), m.roles.clone())));
    let timed_out = until.filter(|t| chrono::DateTime::parse_from_rfc3339(t).is_ok_and(|t| t > chrono::Utc::now()));
    let mut roles: Vec<Role> = cx.state.guild(guild_id).map(|g| g.roles.iter().filter(|r| r.id != guild_id && role_ids.contains(&r.id)).cloned().collect()).unwrap_or_default();
    roles.sort_by_key(|r| std::cmp::Reverse((r.position, r.id)));
    let pills: Vec<_> = roles.into_iter().map(|r| (r.name.clone(), r.color, Some(r))).collect();

    // A member the lists don't hold: the profile fetched on open carries the roles.
    let can_timeout = match (member, &fetched) {
        (None, Some(f)) if f.in_server => crate::backend::timeout_gate(cx.state, guild_id, user_id, &f.roles),
        _ => CommunityCommand::Timeout { guild_id, user_id, secs: Some(60), reason: None }.check(cx.state),
    };
    let (can_kick, can_ban) = (
        cx.state.account_check(&AccountCommand::KickMember { guild_id, user_id, reason: None }),
        cx.state.account_check(&AccountCommand::BanMember { guild_id, user_id, reason: None, delete_message_seconds: 0 }),
    );
    let mut secs = cx.view.server_menu_ui.mod_view.as_ref().map_or(3600, |v| v.secs);
    let mut act = None;
    let resp = dialog(ctx, &theme, "rc_mod_view", 640.0, &format!("Mod view: {name}"), |ui| {
        // Who: avatar, names, marks.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if let Some(u) = &user {
                let url = super::super::images::user_avatar_url(Some(guild_id), u, member, 96, false);
                super::super::images::avatar(ui, cx.images, &url, 48.0, false, Some((user_id, &name)));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(RichText::new(&name).font(bold(pal.ui() + 2.0)).color(pal.text)).truncate());
                let handle = user.as_ref().map(|u| u.username.clone()).filter(|u| !u.is_empty());
                if let Some(h) = handle {
                    ui.add(egui::Label::new(RichText::new(h).size(pal.meta()).color(pal.muted)).truncate());
                }
            });
        });
        ui.add_space(4.0);
        if let Some(until) = &timed_out {
            let c = &theme.colors;
            ui.label(RichText::new(format!("Timed out until {}", super::super::format_timestamp(until))).size(pal.meta()).color(c.danger.to_color32()));
        }
        if let Fetch::Failed(e) = &data.member {
            error_text(ui, &theme, &format!("Couldn't load this member: {e}"));
        }
        ui.add_space(4.0);
        if let Some(c) = created(user_id) {
            fact(ui, &pal, "Account created", &c);
        }
        if let Some(j) = fetched.as_ref().and_then(|m| m.joined_at.as_deref()).and_then(day) {
            fact(ui, &pal, "Joined the server", &j);
        }
        if let Some(b) = fetched.as_ref().and_then(|m| m.booster_since.as_deref()).and_then(day) {
            fact(ui, &pal, "Boosting since", &b);
        }
        if let Some(n) = fetched.as_ref().and_then(|m| m.nick.as_deref()).filter(|n| !n.is_empty()) {
            fact(ui, &pal, "Server nickname", n);
        }
        if fetched.as_ref().is_some_and(|m| !m.in_server) {
            ui.label(RichText::new("Not a member of this server").size(pal.meta()).color(pal.muted));
        }
        if !pills.is_empty() {
            field_label(ui, &theme, "Roles");
            super::super::profile::role_pills(ui, cx.images, &pal, &pills, 3);
        }

        // What I can do about it.
        field_label(ui, &theme, "Actions");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_enabled_ui(can_timeout.is_ok(), |ui| {
                ui.allocate_ui(vec2(170.0, 32.0), |ui| choice(ui, "rc_mod_timeout", &mut secs, &TIMEOUT_PRESETS));
                if button(ui, &pal, Btn::Secondary, "Time out", true).clicked() {
                    act = Some(Act::Timeout(Some(secs)));
                }
                if timed_out.is_some() && button(ui, &pal, Btn::Ghost, "Remove timeout", true).clicked() {
                    act = Some(Act::Timeout(None));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if button(ui, &pal, Btn::Danger, "Ban", can_ban.is_ok()).clicked() {
                    act = Some(Act::Ban);
                }
                if button(ui, &pal, Btn::Secondary, "Kick", can_kick.is_ok()).clicked() {
                    act = Some(Act::Kick);
                }
            });
        });
        if let Err(why) = can_timeout {
            ui.label(RichText::new(why).size(pal.meta()).color(pal.muted));
        }

        // Their messages.
        match &data.messages {
            Fetch::Loading => {
                field_label(ui, &theme, "Messages");
                ui.label(RichText::new("Loading…").color(pal.muted));
            }
            Fetch::Failed(e) => {
                field_label(ui, &theme, "Messages");
                error_text(ui, &theme, &format!("Couldn't load their messages: {e}"));
            }
            Fetch::Ready(found) => {
                let shown = if found.total as usize > found.list.len() { format!("Latest {} of {} messages", found.list.len(), found.total) } else { format!("{} messages", found.list.len()) };
                field_label(ui, &theme, if found.list.is_empty() { "Messages" } else { &shown });
                if found.list.is_empty() {
                    ui.label(RichText::new("No messages from this member in the channels you can read.").color(pal.muted));
                }
                ui.spacing_mut().item_spacing.y = 6.0;
                let mut last = None;
                for m in &found.list {
                    if last != Some(m.channel_id) {
                        last = Some(m.channel_id);
                        let label = cx.state.channels.get(&m.channel_id).map_or_else(|| "unknown channel".to_owned(), |c| format!("{}{}", super::super::messages::channel_prefix(c.kind), cx.state.channel_name(m.channel_id)));
                        ui.add(egui::Label::new(RichText::new(label).size(pal.meta()).family(crate::theme::bold_family()).color(pal.muted)).selectable(false).truncate());
                    }
                    if super::super::messages::message_card(ui, cx, &pal, Some(guild_id), m, &[]).clicked() {
                        act = Some(Act::Jump(m.channel_id, m.id));
                    }
                }
            }
        }
    });
    drop(data);
    if let Some(v) = cx.view.server_menu_ui.mod_view.as_mut() {
        v.secs = secs;
    }
    match act {
        Some(Act::Timeout(s)) => {
            // Gated above (the member may be known only from the fetched profile).
            match can_timeout {
                Ok(()) => cx.cmd.send(Command::Community(CommunityCommand::Timeout { guild_id, user_id, secs: s, reason: None })),
                Err(why) => cx.view.toast(why, true),
            }
        }
        Some(Act::Kick) => super::open(cx, Modal::Moderate { guild_id, user_id, ban: false }),
        Some(Act::Ban) => super::open(cx, Modal::Moderate { guild_id, user_id, ban: true }),
        Some(Act::Jump(ch, mid)) => {
            cx.view.server_settings = None;
            super::close(cx);
            super::super::messages::jump_to(ctx, cx, ch, mid);
        }
        None if resp.should_close() => super::close(cx),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cached_member_wins_over_the_profile_fetched_on_open() {
        let m = crate::model::Member { roles: vec![Id(2)], communication_disabled_until: Some("2030-01-01T00:00:00Z".into()), ..Default::default() };
        let old = Some((None, vec![Id(1)]));
        assert_eq!(live_state(Some(&m), old.clone()), (Some("2030-01-01T00:00:00Z".into()), vec![Id(2)]));
        assert_eq!(live_state(None, old.clone()), (None, vec![Id(1)]));
        assert_eq!(live_state(None, None), (None, vec![]));
    }

    #[test]
    fn days_come_from_iso_times_and_snowflakes() {
        assert!(day("2024-03-12T10:00:00+00:00").is_some_and(|d| d.len() == 10 && d.contains(".2024")));
        assert_eq!(day("not a time"), None);
        // 2016-01-01 in snowflake time.
        let id = Id::from_timestamp_ms(1_451_606_400_000);
        assert!(created(id).is_some_and(|d| d.ends_with(".2016") || d.ends_with("2015")));
    }
}
