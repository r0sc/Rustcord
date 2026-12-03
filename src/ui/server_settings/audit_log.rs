//! Server settings > Audit log: what moderators and admins changed, newest first, read only
//! (View Audit Log). One request when the page opens, one per filter change (picks are debounced
//! so a quick second pick sends one request) and one per Load more; nothing on a timer. A filter
//! is a person and/or a kind of action. A failed Load more keeps the rows shown and offers Try
//! again below them. A row with changes opens on click or Enter to list them.

use super::*;
use crate::api::community::{ACTIONS, AuditEntry, AuditFilter, AuditPage, AuditUser, action_label, audit_sentence};
use crate::backend::{AuditSlot, CommunityCommand, Fetch};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// How long a changed filter waits for another change before its request goes out.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// Offline: rows per page, small so Load more can be tried.
const DEMO_PAGE: usize = 6;

#[derive(Debug, Default)]
pub(super) struct State {
    /// What the pickers show, and what the rows and the request in flight belong to.
    filter: AuditFilter,
    requested: AuditFilter,
    /// When the pickers last changed and the request has not gone out yet.
    changed_at: Option<Instant>,
    pending: Option<(AuditSlot, bool)>,
    entries: Vec<AuditEntry>,
    /// People named so far and the ones who acted (the user picker's list).
    users: HashMap<Id, AuditUser>,
    /// Webhooks, integrations, threads, events and rules named by the answers.
    names: HashMap<Id, String>,
    actors: Vec<Id>,
    /// A full page came: older entries may follow.
    more: bool,
    loaded: bool,
    /// The last request's error, and whether it was a Load more (the rows are kept then).
    error: Option<(String, bool)>,
    /// Rows opened to show their changes.
    open: HashSet<Id>,
    /// The user picker's search box, and the text a member search was last asked for.
    user_query: String,
    user_asked: String,
}

/// Members whose name contains `q` (lowercase, not empty): the loaded member list first, then
/// what the member search answered, each person once, at most `limit`.
pub(super) fn member_matches(state: &AppState, guild_id: Id, q: &str, limit: usize) -> Vec<AuditUser> {
    use crate::model::MemberListItem;
    let listed = state.member_lists.get(&guild_id).into_iter().flat_map(|l| &l.items).filter_map(|it| match it {
        MemberListItem::Member { member, .. } => Some(member),
        _ => None,
    });
    let found = state.chat.member_search.iter().rev().filter(|s| s.guild_id == guild_id).flat_map(|s| &s.members);
    let mut out: Vec<AuditUser> = Vec::new();
    for m in listed.chain(found) {
        let Some(u) = &m.user else { continue };
        let name = m.nick.as_deref().filter(|n| !n.is_empty()).unwrap_or_else(|| u.display_name());
        let hit = [name, u.username.as_str()].iter().any(|n| n.to_lowercase().contains(q));
        if hit && out.len() < limit && !out.iter().any(|o| o.id == u.id) {
            out.push(AuditUser { id: u.id, name: u.display_name().to_owned(), avatar: u.avatar.clone() });
        }
    }
    out
}

/// May I read the log?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::AuditLog { guild_id, filter: AuditFilter::default(), before: None, slot: AuditSlot::default() }.check(state)
}

/// The page opening: the newest entries.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_ok() {
        start(cx, guild_id, None);
    }
}

/// Sends the request for the pickers' filter: `before` None replaces the rows, Some adds older ones.
fn start(cx: &mut UiCx<'_>, guild_id: Id, before: Option<Id>) {
    let s = &mut cx.view.server_settings_ui.audit;
    (s.requested, s.changed_at, s.error) = (s.filter, None, None);
    if before.is_none() {
        (s.entries, s.more, s.loaded) = (Vec::new(), false, false);
        s.open.clear();
    }
    if crate::config::offline_mode() {
        // No backend offline: the sample answers (filtered, paged).
        let page = demo_page(s.filter, before);
        let more = page.entries.len() >= DEMO_PAGE;
        apply(s, page, more);
        return;
    }
    let slot = AuditSlot::default();
    s.pending = Some((slot.clone(), before.is_some()));
    cx.cmd.send(Command::Community(CommunityCommand::AuditLog { guild_id, filter: s.filter, before, slot }));
}

/// Adds an answer's rows and people.
fn apply(s: &mut State, page: AuditPage, more: bool) {
    for u in page.users {
        s.users.insert(u.id, u);
    }
    s.names.extend(page.names);
    for e in &page.entries {
        if let Some(u) = e.user_id.filter(|u| !s.actors.contains(u)) {
            s.actors.push(u);
        }
    }
    s.entries.extend(page.entries);
    (s.more, s.loaded) = (more, true);
}

/// Reads the answer of the request in flight.
fn poll(s: &mut State) {
    let Some((slot, appended)) = s.pending.take() else { return };
    let answer = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    match answer {
        Fetch::Loading => s.pending = Some((slot, appended)),
        Fetch::Ready(page) => {
            let more = page.may_have_more();
            apply(s, page, more);
        }
        Fetch::Failed(e) => s.error = Some((e, appended)),
    }
}

/// "nick" -> "Nick", "communication_disabled_until" -> "Communication disabled until", `$add` -> "Roles added".
fn key_label(key: &str) -> String {
    match key {
        "$add" => "Roles added".to_owned(),
        "$remove" => "Roles removed".to_owned(),
        _ => {
            let mut c = key.trim_start_matches('$').replace('_', " ").chars().collect::<Vec<_>>();
            if let Some(f) = c.first_mut() {
                *f = f.to_ascii_uppercase();
            }
            c.into_iter().collect()
        }
    }
}

/// One changed value as a line: "Name: old -> new", or just the names for the role lists.
fn change_line(c: &crate::api::community::AuditChange) -> String {
    let label = key_label(&c.key);
    match (c.old.as_deref(), c.new.as_deref()) {
        (None, Some(new)) if c.key.starts_with('$') => format!("{label}: {new}"),
        (Some(old), Some(new)) => format!("{label}: {old} \u{2192} {new}"),
        (None, Some(new)) => format!("{label}: {new}"),
        (Some(old), None) => format!("{label}: {old} \u{2192} none"),
        (None, None) => label,
    }
}

/// What the entry's target is called: a person, a channel, a role, else the name it carries.
fn target_name(e: &AuditEntry, s: &State, state: &AppState, guild_id: Id) -> String {
    if let Some(t) = e.target_id {
        if let Some(u) = s.users.get(&t) {
            return format!("@{}", u.name);
        }
        if let Some(c) = state.channels.get(&t) {
            return if matches!(c.kind, crate::model::channel_type::GUILD_TEXT | crate::model::channel_type::GUILD_ANNOUNCEMENT) { format!("#{}", c.name.clone().unwrap_or_default()) } else { c.name.clone().unwrap_or_default() };
        }
        if let Some(r) = state.guild(guild_id).and_then(|g| g.roles.iter().find(|r| r.id == t)) {
            return r.name.clone();
        }
        if let Some(n) = s.names.get(&t) {
            return n.clone();
        }
    }
    // A created or deleted thing names itself in its changes.
    ["name", "code"].iter().find_map(|k| e.changes.iter().find(|c| c.key == *k).and_then(|c| c.new.clone().or_else(|| c.old.clone()))).unwrap_or_default()
}

fn channel_name(id: Option<Id>, state: &AppState) -> String {
    id.and_then(|c| state.channels.get(&c)).map(|c| format!("#{}", c.name.clone().unwrap_or_default())).unwrap_or_default()
}

/// The time an entry was made: its snowflake.
fn when(id: Id) -> String {
    i64::try_from(id.timestamp_ms()).ok().and_then(chrono::DateTime::from_timestamp_millis).map(|t| crate::ui::format_timestamp(&t.to_rfc3339())).unwrap_or_default()
}

/// One entry: who, what, when, the reason, and its changes when opened. True = clicked.
fn entry_row(ui: &mut egui::Ui, pal: &Pal, e: &AuditEntry, text: (String, String), (open, line): (bool, Option<&str>)) -> bool {
    let (actor, rest) = text;
    let expandable = !e.changes.is_empty();
    let bg = ui.painter().add(egui::Shape::Noop);
    let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::hover());
            if expandable {
                icons::paint(ui.painter(), if open { Icon::ChevronDown } else { Icon::ChevronRight }, Rect::from_center_size(r.center(), Vec2::splat(14.0)), pal.muted, Color32::TRANSPARENT);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::Sides::new().shrink_left().show(
                    ui,
                    |ui| {
                        let mut job = egui::text::LayoutJob::default();
                        let medium = FontId::new(pal.ui(), crate::theme::medium_family());
                        job.append(&actor, 0.0, egui::TextFormat { font_id: medium, color: pal.text, ..Default::default() });
                        job.append(&format!(" {rest}"), 0.0, egui::TextFormat { font_id: FontId::proportional(pal.ui()), color: pal.text, ..Default::default() });
                        ui.add(egui::Label::new(job).wrap());
                    },
                    |ui| {
                        ui.label(RichText::new(when(e.id)).size(pal.meta()).color(pal.muted));
                    },
                );
                if let Some(r) = &e.reason {
                    ui.add(egui::Label::new(RichText::new(format!("Reason: {r}")).size(pal.meta()).color(pal.muted)).wrap());
                }
                if open && let Some(l) = line {
                    for part in l.lines() {
                        ui.add(egui::Label::new(RichText::new(part).size(pal.meta()).color(pal.muted)).wrap().selectable(true));
                    }
                }
            });
        });
    });
    let rect = frame.response.rect;
    hairline_at(ui, pal, rect);
    if !expandable {
        return false;
    }
    let resp = ui.interact(rect, ui.make_persistent_id(("audit_row", e.id.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &actor));
    if resp.hovered() {
        ui.painter().set(bg, egui::epaint::RectShape::filled(rect, 4.0, pal.tk.hover));
    }
    if resp.has_focus() {
        focus_ring(ui, pal, rect.shrink(2.0), 4.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The `rule` hairline at the bottom of a row.
fn hairline_at(ui: &egui::Ui, pal: &Pal, rect: Rect) {
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal.tk.rule));
}

pub(super) fn audit_log(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let ctx = ui.ctx().clone();
    poll(&mut cx.view.server_settings_ui.audit);
    // A changed filter goes out once it has been still for a moment (the repaint is only asked for while it waits).
    if let Some(t) = cx.view.server_settings_ui.audit.changed_at {
        let s = &mut cx.view.server_settings_ui.audit;
        if s.filter == s.requested {
            s.changed_at = None;
        } else if t.elapsed() >= DEBOUNCE {
            start(cx, guild_id, None);
        } else {
            ctx.request_repaint_after(DEBOUNCE - t.elapsed());
        }
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let check = allowed(state, guild_id);
    let s = &mut cx.view.server_settings_ui.audit;
    let (mut retry, mut more, mut clicked) = (false, false, None);
    page_title(ui, theme, "Audit log");
    hint(ui, theme, "What moderators and admins changed in this server, newest first. Discord keeps the last 45 days.");
    if let Err(why) = check {
        hint(ui, theme, why);
        return;
    }
    // Filters.
    let mut filter = s.filter;
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.vertical(|ui| {
            field_label(ui, theme, "User");
            let shown = filter.user_id.map_or("All users".to_owned(), |u| s.users.get(&u).map_or_else(|| format!("User {u}"), |u| u.name.clone()));
            egui::ComboBox::from_id_salt("rc_audit_user").selected_text(shown).width(200.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                if ui.selectable_label(filter.user_id.is_none(), "All users").clicked() {
                    filter.user_id = None;
                    ui.close();
                }
                // Anyone on the server, not only people already in the log: the existing member
                // search answers for what is typed (one request per text).
                ui.add(egui::TextEdit::singleline(&mut s.user_query).hint_text("Search members").desired_width(f32::INFINITY));
                let q = s.user_query.trim().to_lowercase();
                if !q.is_empty() && s.user_asked != q {
                    if !crate::config::offline_mode() && state.need_member_search(guild_id, &q, crate::ui::autocomplete::SEARCH_LIMIT) {
                        cx.cmd.send(Command::Chat(crate::backend::ChatCommand::SearchMembers { guild_id, query: q.clone(), limit: crate::ui::autocomplete::SEARCH_LIMIT }));
                    }
                    s.user_asked.clone_from(&q);
                }
                if !q.is_empty() {
                    for u in member_matches(state, guild_id, &q, 25) {
                        if ui.selectable_label(filter.user_id == Some(u.id), &u.name).clicked() {
                            filter.user_id = Some(u.id);
                            s.users.entry(u.id).or_insert(u);
                            ui.close();
                        }
                    }
                    ui.separator();
                }
                let mut people: Vec<(String, Id)> = s.actors.iter().chain(filter.user_id.iter()).map(|id| (s.users.get(id).map_or_else(|| format!("User {id}"), |u| u.name.clone()), *id)).collect();
                people.sort();
                people.dedup();
                for (name, id) in people {
                    if ui.selectable_label(filter.user_id == Some(id), name).clicked() {
                        filter.user_id = Some(id);
                        ui.close();
                    }
                }
            });
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            field_label(ui, theme, "Action");
            let shown = filter.action_type.map_or("All actions".to_owned(), action_label);
            egui::ComboBox::from_id_salt("rc_audit_action").selected_text(shown).width(220.0).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                if ui.selectable_label(filter.action_type.is_none(), "All actions").clicked() {
                    filter.action_type = None;
                }
                let mut group = "";
                for (id, g, label, _) in ACTIONS {
                    if g != group {
                        group = g;
                        ui.add_space(4.0);
                        ui.label(RichText::new(g).size(pal.meta()).color(pal.muted));
                    }
                    if ui.selectable_label(filter.action_type == Some(id), label).clicked() {
                        filter.action_type = Some(id);
                    }
                }
            });
        });
    });
    if filter != s.filter {
        s.filter = filter;
        s.changed_at = Some(Instant::now());
        ctx.request_repaint_after(DEBOUNCE);
    }
    ui.add_space(8.0);
    // Rows.
    let loading = s.pending.is_some();
    let kept_rows = !s.entries.is_empty();
    for e in &s.entries {
        let actor = e.user_id.map_or_else(|| "Discord".to_owned(), |u| s.users.get(&u).map_or_else(|| format!("User {u}"), |u| u.name.clone()));
        let rest = audit_sentence(e.action, &target_name(e, s, state, guild_id), &channel_name(e.channel_id, state));
        let details = e.changes.iter().map(change_line).collect::<Vec<_>>().join("\n");
        let open = s.open.contains(&e.id);
        if entry_row(ui, &pal, e, (actor, rest), (open, Some(&details))) {
            clicked = Some(e.id);
        }
    }
    if let Some(id) = clicked && !s.open.remove(&id) {
        s.open.insert(id);
    }
    match &s.error {
        Some((e, _)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        None if loading => {
            ui.add_space(8.0);
            hint(ui, theme, "Loading…");
        }
        None if s.loaded && !kept_rows => empty(ui, &pal, "No actions match."),
        None if s.more => {
            ui.add_space(12.0);
            more = button(ui, &pal, Btn::Secondary, "Load more", true).clicked();
        }
        None => {}
    }
    ui.add_space(24.0);
    if retry {
        let before = if s.error.as_ref().is_some_and(|(_, appended)| *appended) { s.entries.last().map(|e| e.id) } else { None };
        start(cx, guild_id, before);
    } else if more {
        let before = s.entries.last().map(|e| e.id);
        start(cx, guild_id, before);
    }
}

// ---------------------------------------------------------------------------
// Offline sample
// ---------------------------------------------------------------------------

/// The sample log (newest first): 2026-11-30 12:00 UTC and a few hours back.
fn demo_all() -> (Vec<AuditEntry>, Vec<AuditUser>) {
    use crate::api::community::AuditChange as C;
    let base = 1_796_040_000_000_u64; // 2026-11-30 12:00 UTC
    let id = |mins: u64| Id::from_timestamp_ms(base - mins * 60_000);
    let ch = |key: &str, old: Option<&str>, new: Option<&str>| C { key: key.into(), old: old.map(str::to_owned), new: new.map(str::to_owned) };
    let e = |mins, user, target: Option<u64>, action, changes: Vec<C>, reason: Option<&str>| AuditEntry { id: id(mins), user_id: Some(Id(user)), target_id: target.map(Id), action, changes, reason: reason.map(str::to_owned), ..AuditEntry::default() };
    let entries = vec![
        e(4, 7, Some(304), 22, vec![], Some("Giveaway spam in three channels")),
        e(31, 8, Some(303), 25, vec![ch("$add", None, Some("Helpers")), ch("$remove", None, Some("Newcomer"))], None),
        e(95, 7, None, 1, vec![ch("name", Some("Rust workshop"), Some("Rust Workshop")), ch("verification_level", Some("1"), Some("2"))], Some("Tidy up the name")),
        e(140, 8, Some(302), 24, vec![ch("communication_disabled_until", None, Some("2026-11-30T10:00:00+00:00"))], Some("Cool down")),
        e(180, 7, None, 42, vec![ch("code", Some("a1B2c3"), None), ch("max_uses", Some("10"), None)], None),
        e(260, 9, None, 12, vec![ch("name", Some("old-ideas"), None), ch("type", Some("0"), None)], None),
        e(300, 8, Some(301), 72, vec![], None),
        e(420, 9, None, 10, vec![ch("name", None, Some("showcase")), ch("type", None, Some("0"))], None),
        e(600, 7, Some(305), 23, vec![], Some("Appeal accepted")),
    ];
    let users = [(7, "Ana"), (8, "Ben"), (9, "Cleo"), (301, "Mira"), (302, "Tomas"), (303, "Lena"), (304, "Kim"), (305, "Joe")].map(|(i, n)| AuditUser { id: Id(i), name: n.to_owned(), avatar: None }).to_vec();
    (entries, users)
}

/// What the sample answers for a filter and `before`: `DEMO_PAGE` rows.
fn demo_page(filter: AuditFilter, before: Option<Id>) -> AuditPage {
    let (all, users) = demo_all();
    let entries = all
        .into_iter()
        .filter(|e| filter.user_id.is_none_or(|u| e.user_id == Some(u)) && filter.action_type.is_none_or(|a| e.action == a) && before.is_none_or(|b| e.id < b))
        .take(DEMO_PAGE)
        .collect();
    AuditPage { entries, users, ..AuditPage::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::community::AuditChange;

    #[test]
    fn keys_read_as_words() {
        assert_eq!(key_label("nick"), "Nick");
        assert_eq!(key_label("communication_disabled_until"), "Communication disabled until");
        assert_eq!((key_label("$add").as_str(), key_label("$remove").as_str()), ("Roles added", "Roles removed"));
    }

    #[test]
    fn a_change_shows_old_and_new() {
        let c = |key: &str, old: Option<&str>, new: Option<&str>| AuditChange { key: key.into(), old: old.map(str::to_owned), new: new.map(str::to_owned) };
        assert_eq!(change_line(&c("name", Some("a"), Some("b"))), "Name: a \u{2192} b");
        assert_eq!(change_line(&c("topic", None, Some("hi"))), "Topic: hi");
        assert_eq!(change_line(&c("topic", Some("hi"), None)), "Topic: hi \u{2192} none");
        assert_eq!(change_line(&c("$add", None, Some("Mods"))), "Roles added: Mods");
    }

    #[test]
    fn the_sample_pages_and_filters() {
        let first = demo_page(AuditFilter::default(), None);
        assert_eq!(first.entries.len(), DEMO_PAGE);
        let next = demo_page(AuditFilter::default(), first.entries.last().map(|e| e.id));
        assert!(next.entries.len() < DEMO_PAGE && next.entries.iter().all(|e| e.id < first.entries[DEMO_PAGE - 1].id), "the rest, older than the last shown");
        let bans = demo_page(AuditFilter { action_type: Some(22), ..AuditFilter::default() }, None);
        assert!(bans.entries.iter().all(|e| e.action == 22) && !bans.entries.is_empty());
        let ana = demo_page(AuditFilter { user_id: Some(Id(7)), ..AuditFilter::default() }, None);
        assert!(ana.entries.iter().all(|e| e.user_id == Some(Id(7))));
    }

    #[test]
    fn rows_come_from_their_snowflake_and_filters_keep_the_people() {
        let mut s = State::default();
        let (entries, users) = demo_all();
        apply(&mut s, AuditPage { entries, users, ..AuditPage::default() }, false);
        assert!(s.loaded && !s.more && s.actors.len() == 3 && s.users.len() == 8);
        assert!(when(s.entries[0].id).contains(':'), "a time is shown");
        // A second page adds rows and keeps the earlier people.
        apply(&mut s, AuditPage { entries: vec![AuditEntry { id: Id(1), user_id: Some(Id(9)), ..AuditEntry::default() }], ..AuditPage::default() }, true);
        assert_eq!((s.entries.len(), s.actors.len(), s.more), (10, 3, true));
    }

    #[test]
    fn the_user_picker_finds_members_the_search_answered() {
        use crate::model::{Member, User};
        let g = Id(1);
        let member = |id: u64, name: &str, nick: Option<&str>| Member { user: Some(User { id: Id(id), username: name.to_owned(), ..User::default() }), nick: nick.map(str::to_owned), ..Member::default() };
        let mut state = AppState::default();
        assert!(member_matches(&state, g, "ann", 25).is_empty());
        state.chat.member_search.push_back(crate::state::chat::MemberSearch { guild_id: g, query: "an".into(), members: vec![member(7, "ann", None), member(8, "joanna", Some("Jo")), member(9, "bob", None)] });
        state.chat.member_search.push_back(crate::state::chat::MemberSearch { guild_id: Id(2), query: "an".into(), members: vec![member(10, "anya", None)] });
        let names = |q: &str, limit| member_matches(&state, g, q, limit).into_iter().map(|u| u.id.0).collect::<Vec<_>>();
        assert_eq!(names("ann", 25), [7, 8], "username or nick contains it, other servers are not searched");
        assert_eq!(names("jo", 25), [8], "a nickname counts");
        assert_eq!(names("ann", 1).len(), 1, "at most the limit");
    }

    #[test]
    fn a_webhook_or_rule_is_named_from_the_answer() {
        let mut s = State::default();
        let e = AuditEntry { id: Id(5), target_id: Some(Id(11)), action: 51, ..AuditEntry::default() };
        let state = AppState::default();
        assert_eq!(target_name(&e, &s, &state, Id(1)), "", "unknown until the answer names it");
        apply(&mut s, AuditPage { names: vec![(Id(11), "Deploys".into())], ..AuditPage::default() }, false);
        assert_eq!(target_name(&e, &s, &state, Id(1)), "Deploys");
    }

    #[test]
    fn a_failed_load_more_keeps_the_rows() {
        let mut s = State::default();
        let (entries, users) = demo_all();
        apply(&mut s, AuditPage { entries, users, ..AuditPage::default() }, true);
        let slot = AuditSlot::default();
        *slot.lock().unwrap() = Fetch::Failed("Discord is busy".into());
        s.pending = Some((slot, true));
        poll(&mut s);
        assert_eq!(s.entries.len(), 9, "rows stay");
        assert_eq!(s.error, Some(("Discord is busy".to_owned(), true)));
        assert!(s.pending.is_none());
    }

    #[test]
    fn only_view_audit_log_opens_the_page() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }
}
