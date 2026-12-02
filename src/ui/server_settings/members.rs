use super::*;
use crate::api::guild_admin::members::{MemberHit, Signal};

pub(super) mod applications;
mod search;

/// A member object: from the member list, else from member search answers.
pub(super) fn member_of(state: &AppState, guild_id: Id, user_id: Id) -> Option<&Member> {
    state.find_member(guild_id, user_id).or_else(|| {
        (state.chat.member_search.iter().filter(|s| s.guild_id == guild_id).flat_map(|s| &s.members)).find(|m| m.user.as_ref().is_some_and(|u| u.id == user_id))
    })
}

/// One row of the page: the member, and what a search answer says about their joining.
struct Entry<'a> {
    uid: Id,
    member: &'a Member,
    hit: Option<&'a MemberHit>,
}

/// A small amber label for a safety signal at `at` (left, centre); the x after it, or `from` when
/// it does not fit before `right`.
fn signal_pill(ui: &egui::Ui, pal: &Pal, sig: Signal, at: egui::Pos2, right: f32) -> f32 {
    let label = one_line(ui, sig.label(), FontId::proportional(pal.meta()), pal.text, 150.0);
    let w = label.size().x + 16.0;
    if at.x + w > right {
        return at.x;
    }
    let pill = Rect::from_min_size(pos2(at.x, at.y - 11.0), vec2(w, 22.0));
    ui.painter().rect_filled(pill, (pal.radius / 2).max(2), pal.tk.attention.gamma_multiply(0.22));
    let ink = crate::theme::readable_on(pal.tk.attention, pal.tk.hover);
    ui.painter().galley(pos2(pill.left() + 8.0, pill.center().y - label.size().y / 2.0), label, ink);
    at.x + w + 4.0
}

pub(super) fn members(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let pal = Pal::new(cx.theme);
    page_title(ui, cx.theme, "Server members");
    let mut memo = search::memo(ui.ctx(), guild_id);
    let mut changed = search_field(ui, &mut memo.query.text, "Search by name or ID");
    changed |= search::toolbar(ui, cx, guild_id, &mut memo);
    if changed {
        memo.touch(ui.input(|i| i.time));
    }
    let mut memo = search::drive(ui, cx, guild_id, memo);
    let q = memo.query.text.trim().to_lowercase();
    // Without an answer from Discord the gateway's list is the page: beyond its first 100, op 8
    // search (the gateway debounces per guild).
    let fallback = search::page(cx.state, guild_id).is_none();
    if changed && fallback && cx.state.need_member_search(guild_id, &q, 100) {
        cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id, query: q.clone(), limit: 100 }));
    }
    let state = &*cx.state;
    let failed = search::error(state, guild_id).map(str::to_owned);
    let kept = memo.kept();
    // A failed Load more keeps the rows shown before it; its error and Try again come below them.
    let (answer, rows_kept) = search::rows(search::page(state, guild_id), kept.as_deref(), failed.is_some(), memo.waiting());
    let mut entries: Vec<Entry<'_>> = Vec::new();
    if let Some(p) = answer {
        entries.extend(p.rows.iter().map(|h| Entry { uid: h.user_id, member: &h.member, hit: Some(h) }));
    } else {
        let listed = (state.member_lists.get(&guild_id).into_iter().flat_map(|l| &l.items)).filter_map(|it| match it {
            MemberListItem::Member { member, .. } => Some(member),
            MemberListItem::Group { .. } => None,
        });
        let found = (state.chat.member_search.iter()).filter(|s| !q.is_empty() && s.guild_id == guild_id).flat_map(|s| &s.members);
        for m in listed.chain(found) {
            let Some(u) = &m.user else { continue };
            let hit = q.is_empty()
                || [Some(u.username.as_str()), u.global_name.as_deref(), m.nick.as_deref()].into_iter().flatten().any(|n| n.to_lowercase().contains(&q))
                || u.id.to_string() == q;
            if hit && !entries.iter().any(|e| e.uid == u.id) {
                entries.push(Entry { uid: u.id, member: m, hit: None });
            }
        }
    }
    // What Discord counts for the whole search; else the server's count while not searching.
    let total = match answer.and_then(|p| p.total) {
        Some(t) => t as usize,
        None if q.is_empty() => state.member_lists.get(&guild_id).map_or(0, |l| l.member_count as usize).max(entries.len()),
        None => entries.len(),
    };
    match total {
        0 if q.is_empty() => section(ui, cx.theme, "Members"),
        n => section_count(ui, cx.theme, "Members", n),
    }
    let (mut retry, mut retry_more) = (false, false);
    if let (Some(e), false) = (&failed, rows_kept) {
        ui.horizontal_wrapped(|ui| {
            error_text(ui, cx.theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        });
    }
    if memo.waiting() && answer.is_none() && failed.is_none() {
        ui.add(egui::Spinner::new().size(20.0).color(pal.muted));
    }
    if entries.is_empty() {
        let text = match (memo.query.is_plain(), answer.is_some()) {
            (true, false) => "Search to find members.",
            (true, true) => "Nobody here yet.",
            (false, _) => "No members match. Try another name or clear a filter.",
        };
        if answer.is_some() || !memo.waiting() {
            empty(ui, &pal, text);
        }
        if retry {
            memo.retry();
        }
        search::store(ui.ctx(), guild_id, memo);
        return;
    }
    // Once per frame, not per row: roles by rank, and whether I may hand out roles at all.
    let ranked: Vec<&GuildRole> = state.guild(guild_id).map(|g| sorted_roles(&g.roles)).unwrap_or_default();
    let manage_roles = state.guild_permissions(guild_id) & perm::MANAGE_ROLES != 0;
    let me = state.me.as_ref().map(|u| u.id);
    let hide_codes = cx.settings.streamer.hides_invites();
    let now = chrono::Utc::now();
    let images = &mut *cx.images;
    let (mut roles_for, mut menu_for) = (None, None);
    for Entry { uid, member: m, hit } in entries {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        if !ui.is_rect_visible(row) {
            continue;
        }
        // My own member object carries no user.
        let Some(u) = m.user.as_ref().or_else(|| state.users.get(&uid)).or(state.me.as_ref().filter(|me| me.id == uid)) else { continue };
        if resp.hovered() {
            ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
        }
        let name = state.member_display_name(Some(guild_id), u, Some(m));
        let avatar = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0));
        let url = super::super::images::user_avatar_url(Some(guild_id), u, Some(m), 64, false);
        super::super::sidebar::user_avatar_at(ui, images, &url, avatar, false, 1.0, (uid, &name));
        let color = state.role_color(guild_id, &m.roles).map_or(pal.text, |c| cx.theme.readable_on_pane(rgb(c), pal.bg));
        let name_w = (row.width() * 0.4).max(120.0);
        let n = one_line(ui, name.clone(), FontId::new(pal.body(), crate::theme::medium_family()), color, name_w);
        ui.painter().galley(pos2(row.left() + 52.0, row.center().y - n.size().y), n, color);
        // A searched row says when and how they joined; the plain list shows the handle.
        let sub = match hit.map(|h| search::join_line(state, h, hide_codes)).filter(|l| !l.is_empty()) {
            Some(line) => format!("@{} · {line}", u.username),
            None => format!("@{}", u.username),
        };
        let sub_w = if hit.is_some() { row.width() - 52.0 - 84.0 } else { name_w };
        let un = one_line(ui, sub, FontId::proportional(pal.meta()), pal.muted, sub_w);
        ui.painter().galley(pos2(row.left() + 52.0, row.center().y + 1.0), un, pal.muted);
        // Safety signals, then role pills while they fit, then "+N".
        let mut x = row.left() + 60.0 + name_w;
        let right = row.right() - 76.0;
        let pill_y = if hit.is_some() { row.center().y - 12.0 } else { row.center().y };
        for sig in hit.map(|h| h.signals(now)).unwrap_or_default() {
            x = signal_pill(ui, &pal, sig, pos2(x, pill_y), right);
        }
        let pills: Vec<&&GuildRole> = ranked.iter().filter(|r| m.roles.contains(&r.id)).collect();
        for (i, r) in pills.iter().enumerate() {
            let label = one_line(ui, r.name.clone(), FontId::proportional(pal.meta()), pal.text, 120.0);
            let w = label.size().x + 26.0;
            if x + w > right {
                let more = format!("+{}", pills.len() - i);
                ui.painter().text(pos2(x, pill_y), Align2::LEFT_CENTER, more, FontId::proportional(pal.meta()), pal.muted);
                break;
            }
            let pill = Rect::from_min_size(pos2(x, pill_y - 11.0), vec2(w, 22.0));
            // A role chip (§9): chip radius, neutral fill, the role's colour dot.
            ui.painter().rect_filled(pill, (pal.radius / 2).max(2), pal.tk.hover);
            ui.painter().circle_filled(pos2(pill.left() + 11.0, pill.center().y), 4.5, role_color(r, &pal));
            ui.painter().galley(pos2(pill.left() + 20.0, pill.center().y - label.size().y / 2.0), label, pal.text);
            x += w + 4.0;
        }
        let buttons = Rect::from_min_max(pos2(row.right() - 72.0, row.top()), row.right_bottom());
        ui.scope_builder(UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            // The full list (`assignable_roles`) is built only while its popup is open.
            let can_roles = manage_roles && (me == Some(uid) || state.outranks(guild_id, uid, &m.roles));
            let plus = ui.add_enabled_ui(can_roles, |ui| vector_button(ui, &pal, Icon::Plus, "Roles", 28.0, false, pal.text)).inner;
            if plus.clicked() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&plus)) {
                roles_for = Some((uid, plus));
            }
            let more = server_menu::more_button(ui, &pal);
            if more.clicked() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more)) {
                menu_for = Some((uid, more));
            }
        });
        hairline(ui, &pal);
    }
    if rows_kept {
        ui.add_space(8.0);
        match &failed {
            Some(e) => {
                ui.horizontal_wrapped(|ui| {
                    error_text(ui, cx.theme, e);
                    retry_more = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
                });
            }
            None => {
                ui.add(egui::Spinner::new().size(20.0).color(pal.muted));
            }
        }
    } else if let Some(cursor) = answer.and_then(|p| p.next_cursor()) {
        // More rows: one request per click.
        ui.add_space(8.0);
        if button(ui, &pal, Btn::Secondary, "Load more", !memo.waiting()).clicked() {
            memo.more(cx, guild_id, cursor);
        }
    }
    if retry {
        memo.retry();
    }
    if retry_more {
        memo.retry_more(cx, guild_id);
    }
    search::store(ui.ctx(), guild_id, memo);
    // The open popups, drawn with the whole `cx` (their items send).
    if let Some((uid, resp)) = roles_for {
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            menu_setup(ui);
            for (id, name, color, has) in server_menu::assignable_roles(cx.state, guild_id, uid) {
                let c = if color == 0 { pal.text } else { crate::theme::readable_on(rgb(color), pal.tk.raised) };
                if menu_item(ui, &name, MenuIcon::Check(has), c) {
                    server_menu::toggle_role(cx, guild_id, uid, id, has);
                }
            }
        });
    }
    if let Some((uid, resp)) = menu_for {
        egui::Popup::menu(&resp).show(|ui| {
            menu_setup(ui);
            if menu_item(ui, "Profile", MenuIcon::Icon(Icon::Person), pal.text) {
                cx.view.open_profile(uid, Some(guild_id), resp.rect.left_bottom());
            }
            server_menu::member_menu_items(ui, cx, guild_id, uid);
            // Settings > Advanced > Developer Mode.
            let dev = cx.state.account.settings.developer_mode();
            if dev {
                ui.separator();
            }
            if dev && menu_item(ui, "Copy user ID", MenuIcon::Icon(Icon::IdCard), pal.text) {
                ui.ctx().copy_text(uid.0.to_string());
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Invites and bans
// ---------------------------------------------------------------------------

/// Time left on an invite ("6d 23h", "45m"), "∞" for one that never expires.
pub(super) fn expires_in(inv: &crate::model::Invite, now: i64) -> String {
    let parse = |t: &str| chrono::DateTime::parse_from_rfc3339(t).ok().map(|t| t.timestamp());
    let end = inv.expires_at.as_deref().and_then(parse).or_else(|| {
        let age = inv.max_age.filter(|a| *a > 0)?;
        Some(parse(inv.created_at.as_deref()?)? + i64::from(age))
    });
    let Some(end) = end else { return "∞".into() };
    let left = end - now;
    match left {
        ..=0 => "Expired".into(),
        1..3600 => format!("{}m", (left + 59) / 60),
        3600..86_400 => format!("{}h {}m", left / 3600, left % 3600 / 60),
        _ => format!("{}d {}h", left / 86_400, left % 86_400 / 3600),
    }
}

pub(super) fn invites(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    // A confirmed revoke answered: refetch (INVITE_DELETE never reaches users).
    match op_state(cx.state, cx.view.server_settings_ui.op).cloned() {
        Some(OpState::Done(_)) => {
            if let Some(op) = cx.view.server_settings_ui.op.take() {
                cx.state.account.ops.remove(&op);
            }
            if let Some(v) = cx.state.account.invites.as_mut() {
                v.loading = true;
                cx.cmd.send(Command::Account(AccountCommand::FetchGuildInvites { guild_id }));
            }
        }
        Some(OpState::Failed(e)) => {
            if let Some(op) = cx.view.server_settings_ui.op.take() {
                cx.state.account.ops.remove(&op);
            }
            cx.view.toast(e, true);
        }
        _ => {}
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    // Streamer Mode: codes masked (revoking still works).
    let hide = cx.settings.streamer.hides_invites();
    page_title(ui, theme, "Invites");
    let Some(v) = cx.state.account.invites.as_ref() else {
        let why = cx.state.account_check(&AccountCommand::FetchGuildInvites { guild_id }).err();
        hint(ui, theme, why.unwrap_or(""));
        return;
    };
    let images = &mut *cx.images;
    let mut acts = Vec::new();
    let w = ui.available_width();
    let cols = [0.0, w * 0.42, w * 0.66, w * 0.8];
    let (head, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    for (x, label) in cols.iter().zip(["Inviter", "Invite code", "Uses", "Expires"]) {
        ui.painter().text(pos2(head.left() + x, head.center().y), Align2::LEFT_CENTER, label, super::super::semibold(pal.label()), pal.muted);
    }
    hairline(ui, &pal);
    if v.loading && v.invites.is_empty() {
        ui.add(egui::Spinner::new().size(20.0).color(pal.muted));
    }
    if let Some(e) = &v.error {
        error_text(ui, theme, e);
    }
    if !v.loading && v.error.is_none() && v.invites.is_empty() {
        empty(ui, &pal, "No invites yet. Invite people from the server menu.");
    }
    let now = chrono::Utc::now().timestamp();
    for inv in &v.invites {
        let (row, resp) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
        if !ui.is_rect_visible(row) {
            continue;
        }
        if resp.hovered() {
            ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
        }
        if let Some(u) = &inv.inviter {
            let r = Rect::from_center_size(pos2(row.left() + 16.0, row.center().y), Vec2::splat(24.0));
            let url = super::super::images::user_avatar_url(None, u, None, 48, false);
            super::super::sidebar::user_avatar_at(ui, images, &url, r, false, 1.0, (u.id, u.display_name()));
            let n = one_line(ui, u.display_name(), FontId::proportional(pal.size), pal.text, cols[1] - 44.0);
            ui.painter().galley(pos2(row.left() + 36.0, row.center().y - n.size().y / 2.0), n, pal.text);
        }
        let uses = match inv.max_uses.filter(|m| *m > 0) {
            Some(max) => format!("{}/{max}", inv.uses.unwrap_or(0)),
            None => inv.uses.unwrap_or(0).to_string(),
        };
        let shown = if hide { "•".repeat(inv.code.chars().count().min(10)) } else { inv.code.clone() };
        let code = one_line(ui, shown.clone(), FontId::monospace(pal.size - 1.0), pal.text, cols[2] - cols[1] - 8.0);
        ui.painter().galley(pos2(row.left() + cols[1], row.center().y - code.size().y / 2.0), code, pal.text);
        for (x, text) in [(cols[2], uses), (cols[3], expires_in(inv, now))] {
            ui.painter().text(pos2(row.left() + x, row.center().y), Align2::LEFT_CENTER, text, FontId::proportional(pal.size - 1.0), pal.text);
        }
        if resp.hovered() {
            let x = Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), Vec2::splat(24.0));
            if ui.scope_builder(UiBuilder::new().max_rect(x), |ui| vector_button(ui, &pal, Icon::Close, "Revoke invite", 24.0, false, pal.danger)).inner.clicked() {
                let then = AccountCommand::DeleteInvite { code: inv.code.clone() };
                let body = "Nobody can join with it afterwards.".to_owned();
                acts.push(Act::Ask { title: format!("Revoke {shown}?"), body, button: "Revoke invite", then, danger: true, watch: true });
            }
        }
        hairline(ui, &pal);
    }
    apply(cx, guild_id, acts);
}

pub(super) fn bans(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    page_title(ui, theme, "Bans");
    let Some(v) = cx.state.account.bans.as_ref() else {
        let why = cx.state.account_check(&AccountCommand::FetchBans { guild_id, after: None }).err();
        hint(ui, theme, why.unwrap_or(""));
        return;
    };
    let can_unban = cx.state.account_check(&AccountCommand::Unban { guild_id, user_id: Id(0) }).is_ok();
    let images = &mut *cx.images;
    let s = &mut cx.view.server_settings_ui;
    let mut acts = Vec::new();
    hint(ui, theme, &format!("{}{} bans", v.bans.len(), if v.has_more { "+" } else { "" }));
    search_field(ui, &mut s.filter, "Search bans by user");
    let q = s.filter.trim().to_lowercase();
    ui.add_space(8.0);
    if let Some(e) = &v.error {
        error_text(ui, theme, e);
    }
    if !s.ban_hits.as_ref().is_some_and(|(k, n, _)| *k == q && *n == v.bans.len()) {
        let hits = (v.bans.iter().enumerate()).filter(|(_, b)| {
            let u = &b.user;
            q.is_empty() || u.username.to_lowercase().contains(&q) || u.display_name().to_lowercase().contains(&q) || u.id.to_string() == q
        });
        s.ban_hits = Some((q.clone(), v.bans.len(), hits.map(|(i, _)| i).collect()));
    }
    let hits: &[usize] = s.ban_hits.as_ref().map_or(&[], |h| &h.2);
    // Only the rows in view are laid out (up to 10k bans): fixed pitch = row + spacing + hairline.
    let pitch = 48.0 + ui.spacing().item_spacing.y + 1.0;
    let (top, clip) = (ui.cursor().top(), ui.clip_rect());
    let first = (((clip.top() - top) / pitch).floor().max(0.0) as usize).min(hits.len());
    let last = (((clip.bottom() - top) / pitch).ceil().max(0.0) as usize).clamp(first, hits.len());
    ui.add_space(first as f32 * pitch);
    for b in hits[first..last].iter().filter_map(|&i| v.bans.get(i)) {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
        let hot = resp.hovered() || resp.has_focus();
        if hot {
            ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
        }
        let u = &b.user;
        let r = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0));
        let url = super::super::images::user_avatar_url(None, u, None, 64, false);
        super::super::sidebar::user_avatar_at(ui, images, &url, r, false, 1.0, (u.id, u.display_name()));
        let n = one_line(ui, u.display_name(), FontId::new(pal.body(), crate::theme::medium_family()), pal.text, row.width() - 200.0);
        ui.painter().galley(pos2(row.left() + 52.0, row.center().y - n.size().y), n, pal.text);
        let un = one_line(ui, format!("@{}", u.username), FontId::proportional(pal.meta()), pal.muted, row.width() - 200.0);
        ui.painter().galley(pos2(row.left() + 52.0, row.center().y + 1.0), un, pal.muted);
        if hot && can_unban {
            ui.painter().text(pos2(row.right() - 12.0, row.center().y), Align2::RIGHT_CENTER, "Revoke ban", FontId::new(pal.ui(), crate::theme::medium_family()), pal.danger);
        }
        let resp = resp.on_hover_text(b.reason.as_deref().unwrap_or("No reason given"));
        if can_unban && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let reason = b.reason.as_deref().unwrap_or("No reason given.");
            let body = format!("They can rejoin with an invite. Ban reason: {reason}");
            let then = AccountCommand::Unban { guild_id, user_id: u.id };
            acts.push(Act::Ask { title: format!("Revoke the ban of @{}?", u.username), body, button: "Revoke ban", then, danger: false, watch: false });
        }
        hairline(ui, &pal);
    }
    ui.add_space((hits.len() - last) as f32 * pitch);
    if v.loading {
        ui.add(egui::Spinner::new().size(20.0).color(pal.muted));
    } else if hits.is_empty() && v.error.is_none() {
        empty(ui, &pal, if q.is_empty() { "Nobody is banned from this server." } else { "No bans match. Try another name or ID." });
    }
    if let Some(after) = v.next_after() {
        ui.add_space(8.0);
        if button(ui, &pal, Btn::Secondary, "Load more", true).clicked() {
            acts.push(Act::MoreBans(after));
        }
    }
    apply(cx, guild_id, acts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Invite;

    #[test]
    fn invite_expiry() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-12T10:00:00+00:00").unwrap().timestamp();
        let inv = |expires: Option<&str>, max_age, created: Option<&str>| Invite {
            expires_at: expires.map(Into::into),
            max_age,
            created_at: created.map(Into::into),
            ..Default::default()
        };
        assert_eq!(expires_in(&inv(None, Some(0), None), now), "∞");
        assert_eq!(expires_in(&inv(Some("2026-11-19T09:00:00+00:00"), None, None), now), "6d 23h");
        assert_eq!(expires_in(&inv(None, Some(1800), Some("2026-11-12T09:50:00+00:00")), now), "20m");
        assert_eq!(expires_in(&inv(Some("2026-11-12T09:00:00+00:00"), None, None), now), "Expired");
    }
}
