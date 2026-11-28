//! Edit role > Manage members: everyone Rustcord has loaded who has the role, a remove x on each
//! row, and Add members (search by name, one click gives the role). A click is one request
//! (`PUT` / `DELETE /guilds/{g}/members/{u}/roles/{r}`, the gateway's member update shows it).
//! Who has a role comes from the member list and member searches; Discord's per-role member
//! list route is not used, so on a big server the list holds the loaded people only (it says so).

use super::*;
use crate::ui::server_menu::toggle_role;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    Display,
    Permissions,
    Members,
}

impl Tab {
    /// The editor's two flags as one tab (`perms_tab` is the page's own, `members` is this module's).
    pub(super) fn of(perms: bool, members: bool) -> Tab {
        match (members, perms) {
            (true, _) => Tab::Members,
            (false, true) => Tab::Permissions,
            (false, false) => Tab::Display,
        }
    }

    pub(super) fn flags(self) -> (bool, bool) {
        (self == Tab::Permissions, self == Tab::Members)
    }
}

#[derive(Clone, Default)]
struct Mem {
    /// The role whose tab is shown (cleared by Back).
    role: Option<Id>,
    filter: String,
    add: String,
    adding: bool,
}

fn mem_id() -> egui::Id {
    egui::Id::unique("rc_role_members")
}

pub(super) fn active(ui: &egui::Ui, role_id: Id) -> bool {
    // Test hook `RUSTCORD_NAV_DEMO=role-members` (offline only): the tab opens with the role.
    static DEMO: std::sync::Once = std::sync::Once::new();
    if crate::config::offline_mode() && crate::ui::sidebar::nav_demo("role-members") {
        DEMO.call_once(|| set_active(ui, role_id, true));
    }
    ui.data(|d| d.get_temp::<Mem>(mem_id())).is_some_and(|m| m.role == Some(role_id))
}

pub(super) fn set_active(ui: &egui::Ui, role_id: Id, on: bool) {
    ui.data_mut(|d| {
        let m = d.get_temp_mut_or_default::<Mem>(mem_id());
        if on && m.role != Some(role_id) {
            *m = Mem { role: Some(role_id), ..Default::default() };
        } else if !on && m.role == Some(role_id) {
            m.role = None;
        }
    });
}

/// Members Rustcord has loaded (member list, then member searches), each once, who match `q` (a
/// name part or an id; empty = all) and have (`has`) or lack the role.
fn loaded<'a>(state: &'a AppState, guild_id: Id, role_id: Id, has: bool, q: &str) -> Vec<&'a Member> {
    let listed = (state.member_lists.get(&guild_id).into_iter().flat_map(|l| &l.items)).filter_map(|it| match it {
        MemberListItem::Member { member, .. } => Some(member),
        MemberListItem::Group { .. } => None,
    });
    let found = (state.chat.member_search.iter()).filter(|s| s.guild_id == guild_id).flat_map(|s| &s.members);
    let mut seen: Vec<Id> = Vec::new();
    let mut out: Vec<&Member> = Vec::new();
    for m in listed.chain(found) {
        let Some(u) = &m.user else { continue };
        let named = q.is_empty() || [Some(u.username.as_str()), u.global_name.as_deref(), m.nick.as_deref()].into_iter().flatten().any(|n| n.to_lowercase().contains(q)) || u.id.to_string() == q;
        if m.roles.contains(&role_id) == has && named && !seen.contains(&u.id) {
            seen.push(u.id);
            out.push(m);
        }
    }
    out
}

/// Test hook `RUSTCORD_NAV_DEMO=role-members` (offline only): the known people as a search answer,
/// the first two with the role.
fn demo(state: &mut AppState, guild_id: Id, role_id: Id) {
    if !crate::config::offline_mode() || !crate::ui::sidebar::nav_demo("role-members") || !state.chat.member_search.is_empty() {
        return;
    }
    let mut users: Vec<crate::model::User> = state.users.values().cloned().collect();
    users.sort_by_key(|u| u.id);
    let members = users.into_iter().enumerate().map(|(i, u)| Member { user: Some(u), roles: if i < 2 { vec![role_id] } else { Vec::new() }, ..Default::default() }).collect();
    state.chat.member_search.push_back(crate::state::chat::MemberSearch { guild_id, query: "a".into(), members });
}

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, role_id: Id) {
    let pal = Pal::new(cx.theme);
    let mut mem = ui.data(|d| d.get_temp::<Mem>(mem_id())).unwrap_or_default();
    let (name, color) = match cx.state.guild(guild_id).and_then(|g| g.roles.iter().find(|r| r.id == role_id)) {
        Some(r) => (r.name.clone(), r.color),
        None => return,
    };
    ui.add_space(12.0);
    demo(cx.state, guild_id, role_id);
    // Whether I may hand this role out at all (Manage Roles, a role below mine); the editor's own
    // hint above says why not.
    let probe = AccountCommand::AddMemberRole { guild_id, user_id: Id(0), role_id };
    let why_not = cx.state.account_check(&probe).err();
    let can = why_not.is_none();
    ui.horizontal(|ui| {
        let label = if mem.adding { "Done" } else { "Add members" };
        let tip = if can { "Give this role to people, one click each" } else { why_not.unwrap_or_default() };
        let resp = button(ui, &pal, if mem.adding { Btn::Secondary } else { Btn::Primary }, label, can || mem.adding);
        let resp = if can || mem.adding { resp.on_hover_text(tip) } else { resp.on_disabled_hover_text(tip) };
        if resp.clicked() {
            mem.adding = !mem.adding;
            mem.add.clear();
        }
    });
    let mut toggle: Option<(Id, bool)> = None;
    if mem.adding {
        ui.add_space(8.0);
        let changed = search_field(ui, &mut mem.add, "Search members to add");
        let q = mem.add.trim().to_lowercase();
        if changed && cx.state.need_member_search(guild_id, &q, 100) {
            cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id, query: q.clone(), limit: 100 }));
        }
        let list = loaded(cx.state, guild_id, role_id, false, &q);
        if list.is_empty() {
            empty(ui, &pal, if q.is_empty() { "Type a name to find people." } else { "No one found." });
        }
        for m in list.into_iter().take(30) {
            if let Some(id) = member_row(ui, (&*cx.state, &mut *cx.images, &*cx.theme), &pal, guild_id, m, color, can.then_some("Add")) {
                toggle = Some((id, false));
            }
        }
        ui.add_space(12.0);
    }
    let q = mem.filter.trim().to_lowercase();
    let have = loaded(cx.state, guild_id, role_id, true, "");
    let total = super::role_counts(cx.state, guild_id).map(|c| c.get(&role_id).copied().unwrap_or(0));
    section_count(ui, cx.theme, &format!("Members with {name}"), total.unwrap_or(have.len()));
    if total.is_none() {
        hint(ui, cx.theme, "Shows the people Rustcord has loaded. Others on a big server appear after you search for them.");
    }
    ui.add_space(6.0);
    search_field(ui, &mut mem.filter, "Search members with this role");
    ui.add_space(6.0);
    let shown: Vec<&Member> = have.into_iter().filter(|m| m.user.as_ref().is_some_and(|u| q.is_empty() || [Some(u.username.as_str()), u.global_name.as_deref(), m.nick.as_deref()].into_iter().flatten().any(|n| n.to_lowercase().contains(&q)))).collect();
    if shown.is_empty() {
        empty(ui, &pal, if q.is_empty() { "No one loaded has this role yet." } else { "No one with this role matches." });
    }
    for m in shown {
        let remove = AccountCommand::RemoveMemberRole { guild_id, user_id: m.user.as_ref().map_or(Id(0), |u| u.id), role_id };
        let allowed = cx.state.account_check(&remove).is_ok();
        if let Some(id) = member_row(ui, (&*cx.state, &mut *cx.images, &*cx.theme), &pal, guild_id, m, color, allowed.then_some("Remove")) {
            toggle = Some((id, true));
        }
    }
    if let Some((user_id, has)) = toggle {
        toggle_role(cx, guild_id, user_id, role_id, has);
    }
    ui.data_mut(|d| d.insert_temp(mem_id(), mem));
}

/// One person: avatar, name, @username and the row's action ("Add" or "Remove"; None = not allowed,
/// nothing shown). Returns the person's id when the action was clicked.
fn member_row(ui: &mut egui::Ui, (state, images, theme): (&AppState, &mut crate::ui::images::ImageCache, &crate::theme::Theme), pal: &Pal, guild_id: Id, m: &Member, color: u32, action: Option<&'static str>) -> Option<Id> {
    let user = m.user.as_ref()?;
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
    if !ui.is_rect_visible(row) {
        return None;
    }
    if resp.hovered() {
        ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
    }
    let name = state.member_display_name(Some(guild_id), user, Some(m));
    let avatar = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0));
    let url = crate::ui::images::user_avatar_url(Some(guild_id), user, Some(m), 64, false);
    crate::ui::sidebar::user_avatar_at(ui, images, &url, avatar, false, 1.0, (user.id, &name));
    let ink = if color == 0 { pal.text } else { theme.readable_on_pane(rgb(color), pal.bg) };
    let w = (row.width() * 0.5).max(120.0);
    let n = one_line(ui, name, FontId::new(pal.body(), crate::theme::medium_family()), ink, w);
    ui.painter().galley(pos2(row.left() + 52.0, row.center().y - n.size().y), n, ink);
    let un = one_line(ui, format!("@{}", user.username), FontId::proportional(pal.meta()), pal.muted, w);
    ui.painter().galley(pos2(row.left() + 52.0, row.center().y + 1.0), un, pal.muted);
    let action = action?;
    let btn = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), Vec2::splat(28.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(btn));
    let resp = if action == "Remove" {
        crate::ui::messages::vector_button(&mut ui, pal, Icon::Close, "Remove the role from this person", 28.0, false, pal.danger)
    } else {
        crate::ui::messages::vector_button(&mut ui, pal, Icon::Plus, "Give this person the role", 28.0, false, pal.text)
    };
    resp.clicked().then_some(user.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_tabs_round_trip_through_the_two_flags() {
        for tab in [Tab::Display, Tab::Permissions, Tab::Members] {
            let (perms, members) = tab.flags();
            assert_eq!(Tab::of(perms, members), tab);
        }
        assert_eq!(Tab::of(true, true), Tab::Members, "the members tab wins if both are set");
    }

    fn member(id: u64, name: &str, roles: &[u64]) -> Member {
        Member { user: Some(crate::model::User { id: Id(id), username: name.into(), ..Default::default() }), roles: roles.iter().map(|r| Id(*r)).collect(), ..Default::default() }
    }

    #[test]
    fn loaded_members_split_by_role_and_match_names_or_ids_once() {
        let mut state = AppState::default();
        let g = Id(1);
        let found = vec![member(10, "alice", &[5]), member(11, "bob", &[]), member(12, "alina", &[])];
        state.chat.member_search.push_back(crate::state::chat::MemberSearch { guild_id: g, query: "a".into(), members: found.clone() });
        state.chat.member_search.push_back(crate::state::chat::MemberSearch { guild_id: g, query: "al".into(), members: found });
        let names = |v: Vec<&Member>| v.iter().filter_map(|m| m.user.as_ref().map(|u| u.username.clone())).collect::<Vec<_>>();
        assert_eq!(names(loaded(&state, g, Id(5), true, "")), ["alice"], "listed twice, shown once");
        assert_eq!(names(loaded(&state, g, Id(5), false, "")), ["bob", "alina"]);
        assert_eq!(names(loaded(&state, g, Id(5), false, "ali")), ["alina"]);
        assert_eq!(names(loaded(&state, g, Id(5), false, "11")), ["bob"], "an id finds the person");
        assert!(loaded(&state, Id(2), Id(5), true, "").is_empty(), "another server's search is not used");
    }
}
