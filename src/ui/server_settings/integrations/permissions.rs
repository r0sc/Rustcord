//! Server settings > Integrations > an app: who may use its commands and where. The app-wide
//! rules and each command's own rules are lists of allows and denies for roles, members and
//! channels (@everyone and "All channels" are entries like any other). All of the app's entries
//! are read with one request when its page opens (`CommunityCommand::CommandPermsGet`); each
//! card edits a draft and its own Save sends one request for that command
//! (`CommandPermsSave`), never more than one per click. A command without rules of its own is
//! "Synced with app"; "Sync with app" empties its list. Editable with Manage Server and Manage
//! Roles, otherwise read-only. The command list is the server's command index.
//!
//! Live-only: whether a user token may use these routes and the exact bodies
//! (api/apps/permissions.rs); a refusal shows in the card in Discord's words.

use super::*;
use crate::api::apps::permissions::{self as wire, CommandPerms, MAX_OVERRIDES, Override};
use crate::backend::{CommandIndex, CommandPermsSlot, CommunityCommand, Fetch, IndexScope, Reply};
use std::sync::Arc;

#[derive(Debug, Default)]
pub(in crate::ui::server_settings) struct State {
    /// The app whose page is open.
    pub(super) app: Option<Id>,
    slot: Option<CommandPermsSlot>,
    /// The edits per entry (a command's id, or the app's id): None of them = as saved.
    drafts: HashMap<Id, Vec<Override>>,
    /// The saves on their way, and why one failed.
    saves: HashMap<Id, Reply>,
    failed: HashMap<Id, String>,
    /// The command whose card is open.
    open: Option<Id>,
    /// The member search box of the Add menu, and the text a search was last asked for.
    query: String,
    asked: String,
}

/// One command of the app as the page lists it (a subcommand shares its parent's entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub id: Id,
    pub name: String,
    pub description: String,
    pub needs: Option<u64>,
}

/// The app's commands in the index, one row per command id, by name.
pub(super) fn rows(indexes: &[Arc<CommandIndex>], app: Id) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for (index, c) in indexes.iter().flat_map(|i| i.commands.iter().chain(&i.users).chain(&i.messages).map(move |c| (i, c))).filter(|(_, c)| c.app == app) {
        // A command with subcommands is described by their names (its own description is not in the index).
        let sub = c.shown.get(1..).filter(|rest| !rest.is_empty() && !c.user).map(|rest| rest.join(" "));
        if let Some(r) = out.iter_mut().find(|r| r.id == c.id) {
            if let Some(sub) = sub {
                r.description.push_str(", ");
                r.description.push_str(&sub);
            }
            continue;
        }
        // A subcommand's row is its parent: the name is the first word.
        let name = if c.user || index.messages.iter().any(|m| m.id == c.id) { c.shown.join(" ") } else { format!("/{}", c.shown.first().cloned().unwrap_or_default()) };
        let description = sub.map_or_else(|| c.description.clone(), |sub| format!("Subcommands: {sub}"));
        out.push(Row { id: c.id, name, description, needs: c.needs });
    }
    out.sort_by_key(|r| r.name.to_lowercase());
    out
}

/// What a member needs to use a command when no rule says otherwise.
pub(super) fn needs_text(needs: Option<u64>) -> String {
    match needs {
        None => "Everyone can use it unless a rule says otherwise.".into(),
        Some(0) => "Only administrators can use it unless a rule says otherwise.".into(),
        Some(bits) => {
            let names: Vec<&str> = super::super::perm_names().filter(|(b, _)| bits & (1u64 << b) != 0).map(|(_, n)| n).collect();
            match names.len() {
                0 => "Members need a permission by default.".into(),
                1..=3 => format!("Members need {} by default.", names.join(", ")),
                n => format!("Members need {}, {} and {} more by default.", names[0], names[1], n - 2),
            }
        }
    }
}

/// Would these rules shut me out? True when @everyone is denied and neither I nor a role of
/// mine is allowed (administrators and the owner are not held back by them).
pub(super) fn lockout(list: &[Override], guild_id: Id, me: Id, my_roles: &[Id]) -> bool {
    let denied = list.iter().any(|o| o.kind == wire::ROLE && o.id == wire::everyone(guild_id) && !o.allow);
    let allowed = list.iter().any(|o| o.allow && ((o.kind == wire::USER && o.id == me) || (o.kind == wire::ROLE && my_roles.contains(&o.id))));
    let me_denied = list.iter().any(|o| !o.allow && ((o.kind == wire::USER && o.id == me) || (o.kind == wire::ROLE && o.id != wire::everyone(guild_id) && my_roles.contains(&o.id))));
    (denied || me_denied) && !allowed
}

/// Adds `id` as an allow, or leaves the list alone when it is full or already there.
pub(super) fn add(list: &mut Vec<Override>, id: Id, kind: u8) {
    if list.len() < MAX_OVERRIDES && !list.iter().any(|o| o.id == id && o.kind == kind) {
        list.push(Override { id, kind, allow: true });
    }
}

/// May I change them?
fn write_check(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::CommandPermsSave { guild_id, app: Id(0), entry: Id(0), overrides: Vec::new(), reply: Reply::default() }.check(state)
}

/// A channel of the server: the command indexes are asked for by channel.
fn any_channel(state: &AppState, guild_id: Id) -> Option<Id> {
    state.channels.values().filter(|c| c.guild_id == Some(guild_id)).map(|c| c.id).min()
}

/// Opens an app's page: asks for the rules, and the command indexes when they are not here yet.
pub(super) fn open(cx: &mut UiCx<'_>, guild_id: Id, app: Id) {
    cx.view.server_settings_ui.integrations = State { app: Some(app), ..State::default() };
    fetch(cx, guild_id, app);
    ask_indexes(cx, guild_id, app, false);
}

/// The indexes this page has to ask for: the server's own, if the cache lacks it. `want_command_index`
/// also marks my own apps' index as loading; nothing is sent for it here, so it is unmarked again
/// (it would stay loading, and the composer would never ask for it).
fn indexes_to_ask(state: &mut AppState, guild_id: Id, ch: Id, retry: bool) -> Vec<IndexScope> {
    let scopes = if retry { state.retry_command_index(ch) } else { state.want_command_index(ch) };
    scopes
        .into_iter()
        .filter(|scope| {
            let mine = *scope == IndexScope::Guild(guild_id);
            if !mine {
                state.chat.commands.indexes.remove(scope);
            }
            mine
        })
        .collect()
}

/// One request for the server's command index when the cache lacks it (`retry`: a failed one
/// again, on the user's click).
fn ask_indexes(cx: &mut UiCx<'_>, guild_id: Id, app: Id, retry: bool) {
    let Some(ch) = any_channel(cx.state, guild_id) else { return };
    for scope in indexes_to_ask(cx.state, guild_id, ch, retry) {
        if crate::config::offline_mode() {
            cx.state.apply_command_index(scope, Ok(Arc::new(demo_index(app))));
        } else {
            cx.cmd.send(Command::Chat(ChatCommand::FetchCommandIndex { scope }));
        }
    }
}

/// A page's way back: an arrow and the parent's name, level with the title below it. The 8 px of
/// padding its hover fill needs sit outside the page column, so the arrow starts at the column's edge.
fn back_control(ui: &mut egui::Ui, pal: &Pal, label: &str, tip: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(pal.ui()), pal.text);
    let (slot, _) = ui.allocate_exact_size(vec2(16.0 + 6.0 + galley.size().x + 8.0, 32.0), Sense::hover());
    let rect = Rect::from_min_max(slot.min - vec2(8.0, 0.0), slot.max);
    let resp = ui.interact(rect, ui.make_persistent_id(("rc_back", label)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Back to {label}")));
    let hot = resp.hovered() || resp.has_focus();
    if hot {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.hover);
    }
    let color = if hot { pal.text } else { pal.muted };
    icons::paint(ui.painter(), Icon::ArrowLeft, Rect::from_center_size(pos2(slot.left() + 8.0, slot.center().y), Vec2::splat(16.0)), color, Color32::TRANSPARENT);
    ui.painter().galley(pos2(slot.left() + 22.0, slot.center().y - galley.size().y / 2.0), galley, color);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Opens a command's card (the offline test hook).
pub(super) fn open_card(cx: &mut UiCx<'_>, command: Id) {
    cx.view.server_settings_ui.integrations.open = Some(command);
}

fn fetch(cx: &mut UiCx<'_>, guild_id: Id, app: Id) {
    let slot = CommandPermsSlot::default();
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo(cx.state, guild_id, app));
    } else if (CommunityCommand::CommandPermsGet { guild_id, app, slot: slot.clone() }).check(cx.state).is_ok() {
        cx.cmd.send(Command::Community(CommunityCommand::CommandPermsGet { guild_id, app, slot: slot.clone() }));
    }
    cx.view.server_settings_ui.integrations.slot = Some(slot);
}

/// Offline sample rules: the app-wide entry denies @everyone but allows one role; the first
/// command is shut to one channel's worth of "All channels".
fn demo(state: &AppState, guild_id: Id, app: Id) -> Vec<CommandPerms> {
    let role = state.guild(guild_id).and_then(|g| g.roles.iter().find(|r| r.id != guild_id).map(|r| r.id));
    let channel = state.channels.values().find(|c| c.guild_id == Some(guild_id) && c.kind == 0).map(|c| c.id);
    let mut all = vec![Override { id: wire::everyone(guild_id), kind: wire::ROLE, allow: false }];
    all.extend(role.map(|id| Override { id, kind: wire::ROLE, allow: true }));
    let mut one = vec![Override { id: wire::all_channels(guild_id), kind: wire::CHANNEL, allow: false }];
    one.extend(channel.map(|id| Override { id, kind: wire::CHANNEL, allow: true }));
    vec![CommandPerms { id: app, overrides: all }, CommandPerms { id: Id(101), overrides: one }]
}

/// Offline sample commands of the demo apps.
fn demo_index(app: Id) -> CommandIndex {
    use crate::api::apps::Slash;
    let slash = |id, path: &[&str], description: &str, needs| Slash { id: Id(id), app, shown: path.iter().map(|s| (*s).to_owned()).collect(), path: path.iter().map(|s| (*s).to_owned()).collect(), description: description.into(), needs, ..Default::default() };
    CommandIndex {
        commands: vec![
            slash(101, &["ticket", "new"], "Open a ticket", None),
            slash(101, &["ticket", "close"], "Close this ticket", None),
            slash(102, &["panel"], "Post the ticket panel", Some(crate::model::perm::MANAGE_GUILD)),
        ],
        users: vec![Slash { user: true, ..slash(103, &["Open ticket"], "", None) }],
        ..CommandIndex::default()
    }
}

/// The entry's rules as the server has them.
fn saved_of(list: &[CommandPerms], entry: Id) -> Vec<Override> {
    list.iter().find(|p| p.id == entry).map(|p| p.overrides.clone()).unwrap_or_default()
}

/// What a card asks for once drawn.
enum Do {
    Save(Id, Vec<Override>),
    Reset(Id),
    Toggle(Id),
    /// The Add menu's member search text.
    Search(String),
}

/// The app's page. Returns true while it should stay open (false: back to the list).
pub(super) fn page(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, app: Id, title: &str) -> bool {
    // The answers of the saves that came back: a saved entry replaces its rules in the list in place.
    {
        let s = &mut cx.view.server_settings_ui.integrations;
        let done: Vec<(Id, Result<(), String>)> = s.saves.iter().filter_map(|(e, r)| Some((*e, r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?))).collect();
        for (entry, result) in done {
            s.saves.remove(&entry);
            match result {
                Ok(()) => {
                    s.failed.remove(&entry);
                    if let (Some(overrides), Some(slot)) = (s.drafts.remove(&entry), &s.slot)
                        && let Fetch::Ready(list) = &mut *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    {
                        list.retain(|p| p.id != entry);
                        list.push(CommandPerms { id: entry, overrides });
                    }
                }
                Err(e) => drop(s.failed.insert(entry, e)),
            }
        }
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let can = write_check(state, guild_id);
    let index = any_channel(state, guild_id).map(|ch| state.channel_commands(ch));
    let loaded = cx.view.server_settings_ui.integrations.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let (mut retry_index, mut retry, mut todo) = (false, false, Vec::new());
    let back = back_control(ui, &pal, "Integrations", "Back to the apps in this server");
    page_title(ui, theme, &format!("{title} permissions"));
    hint(ui, theme, "Choose who can use this app's commands and in which channels. A command without rules of its own follows the app's.");
    if let Err(why) = can {
        hint(ui, theme, &format!("{why} You can look but not change."));
    }
    match &loaded {
        None | Some(Fetch::Loading) => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(list)) => {
            let env = Env { state, guild_id, app, can, pal: &pal, theme };
            let s = &mut cx.view.server_settings_ui.integrations;
            section(ui, theme, "Whole app");
            card(ui, &env, s, list, app, &mut todo);
            let commands = index.as_ref().map(|i| rows(&i.ready, app)).unwrap_or_default();
            section_count(ui, theme, "Commands", commands.len());
            ui.add_space(4.0);
            match &index {
                None => hint(ui, theme, "This server has no channel to ask for its commands."),
                Some(i) if !commands.is_empty() => {
                    for row in &commands {
                        command_row(ui, &env, s, list, row, &mut todo);
                    }
                }
                Some(i) if i.loading => hint(ui, theme, "Loading the commands…"),
                Some(i) if i.failed.is_some() => {
                    error_text(ui, theme, i.failed.as_deref().unwrap_or_default());
                    retry_index = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
                }
                Some(_) => empty(ui, &pal, "No commands from this app are visible to you in this server."),
            }
            ui.add_space(24.0);
        }
    }
    // After the drawing: one request per Save click.
    for t in todo {
        match t {
            Do::Toggle(id) => {
                let s = &mut cx.view.server_settings_ui.integrations;
                s.open = if s.open == Some(id) { None } else { Some(id) };
            }
            Do::Search(q) => {
                if !crate::config::offline_mode() && cx.state.need_member_search(guild_id, &q, crate::ui::autocomplete::SEARCH_LIMIT) {
                    cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id, query: q.clone(), limit: crate::ui::autocomplete::SEARCH_LIMIT }));
                }
                cx.view.server_settings_ui.integrations.asked = q;
            }
            Do::Reset(entry) => {
                let s = &mut cx.view.server_settings_ui.integrations;
                s.drafts.remove(&entry);
                s.failed.remove(&entry);
            }
            Do::Save(entry, overrides) => save(cx, guild_id, app, entry, overrides),
        }
    }
    if retry {
        fetch(cx, guild_id, app);
    }
    if retry_index {
        ask_indexes(cx, guild_id, app, true);
    }
    !back
}

fn save(cx: &mut UiCx<'_>, guild_id: Id, app: Id, entry: Id, overrides: Vec<Override>) {
    if write_check(cx.state, guild_id).is_err() || cx.view.server_settings_ui.integrations.saves.contains_key(&entry) {
        return;
    }
    let s = &mut cx.view.server_settings_ui.integrations;
    s.failed.remove(&entry);
    let reply = Reply::default();
    if crate::config::offline_mode() {
        // No backend offline: the sample takes the edits.
        if let Some(slot) = &s.slot
            && let Fetch::Ready(list) = &mut *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            list.retain(|p| p.id != entry);
            list.push(CommandPerms { id: entry, overrides });
        }
        s.drafts.remove(&entry);
        return;
    }
    s.saves.insert(entry, reply.clone());
    cx.cmd.send(Command::Community(CommunityCommand::CommandPermsSave { guild_id, app, entry, overrides, reply }));
}

struct Env<'a> {
    state: &'a AppState,
    guild_id: Id,
    app: Id,
    can: Result<(), &'static str>,
    pal: &'a Pal,
    theme: &'a crate::theme::Theme,
}

impl Env<'_> {
    /// The name and colour of an override's target.
    fn target(&self, o: &Override) -> (String, Color32) {
        let pal = self.pal;
        match o.kind {
            wire::ROLE if o.id == wire::everyone(self.guild_id) => ("@everyone".into(), pal.muted),
            wire::ROLE => match self.state.guild(self.guild_id).and_then(|g| g.roles.iter().find(|r| r.id == o.id)) {
                Some(r) => (r.name.clone(), role_color(r, pal)),
                None => ("Deleted role".into(), pal.muted),
            },
            wire::USER => {
                let name = self.state.users.get(&o.id).or(self.state.me.as_ref().filter(|u| u.id == o.id)).map(|u| self.state.real_display_name(Some(self.guild_id), u, None));
                (name.unwrap_or_else(|| format!("Member {}", o.id)), pal.text)
            }
            _ if o.id == wire::all_channels(self.guild_id) => ("All channels".into(), pal.muted),
            _ => match self.state.channels.get(&o.id) {
                Some(c) if matches!(c.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE) => (format!("{} (voice)", self.state.channel_name(o.id)), pal.text),
                Some(_) => (format!("# {}", self.state.channel_name(o.id)), pal.text),
                None => ("Deleted channel".into(), pal.muted),
            },
        }
    }
}

/// A command's row: its name, whether it follows the app, and its card when open.
fn command_row(ui: &mut egui::Ui, env: &Env<'_>, s: &mut State, list: &[CommandPerms], row: &Row, todo: &mut Vec<Do>) {
    let pal = env.pal;
    let synced = saved_of(list, row.id).is_empty() && !s.drafts.get(&row.id).is_some_and(|d| !d.is_empty());
    let open = s.open == Some(row.id);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let fill = if resp.hovered() || open { pal.tk.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, pal.radius, fill);
    let status = if synced { "Synced with app" } else { "Not synced" };
    let status_g = ui.painter().layout_no_wrap(status.into(), FontId::proportional(pal.meta()), if synced { pal.muted } else { pal.text });
    let room = rect.width() - status_g.size().x - 56.0;
    let name = one_line(ui, row.name.clone(), FontId::new(pal.ui(), crate::theme::medium_family()), pal.text, room);
    ui.painter().galley(pos2(rect.left() + 12.0, rect.top() + 8.0), name, pal.text);
    let desc = if row.description.is_empty() { "No description".to_owned() } else { row.description.clone() };
    let desc = one_line(ui, desc, FontId::proportional(pal.meta()), pal.muted, room);
    ui.painter().galley(pos2(rect.left() + 12.0, rect.top() + 29.0), desc, pal.muted);
    let sx = rect.right() - 34.0 - status_g.size().x;
    ui.painter().galley(pos2(sx, rect.center().y - status_g.size().y / 2.0), status_g, pal.muted);
    icons::paint(ui.painter(), if open { Icon::ChevronUp } else { Icon::ChevronDown }, Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(14.0)), pal.muted, Color32::TRANSPARENT);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {status}", row.name)));
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if open { "Hide this command's rules" } else { "Show this command's rules" }).clicked() {
        todo.push(Do::Toggle(row.id));
    }
    if open {
        hint(ui, env.theme, &needs_text(row.needs));
        card(ui, env, s, list, row.id, todo);
    }
    hairline(ui, pal);
}

/// The rules of one entry with their edits, the two Add menus and Save.
fn card(ui: &mut egui::Ui, env: &Env<'_>, s: &mut State, list: &[CommandPerms], entry: Id, todo: &mut Vec<Do>) {
    let pal = env.pal;
    let state = env.state;
    let saved = saved_of(list, entry);
    let mut cur = s.drafts.get(&entry).cloned().unwrap_or_else(|| saved.clone());
    let pending = s.saves.contains_key(&entry);
    let can = env.can.is_ok() && !pending;
    let me = state.me.as_ref().map(|u| u.id).unwrap_or_default();
    let my_roles: Vec<Id> = state.my_members.get(&env.guild_id).map(|m| m.roles.clone()).unwrap_or_default();
    let mut removed = None;
    let mut flipped = None;
    for (title, channels) in [("Roles and members", false), ("Channels", true)] {
        let mine: Vec<usize> = (0..cur.len()).filter(|i| (cur[*i].kind == wire::CHANNEL) == channels).collect();
        field_label(ui, env.theme, title);
        if mine.is_empty() {
            let none = if channels { "No channel rules: it works in every channel you can use commands in." } else { "No role or member rules." };
            ui.label(RichText::new(none).size(pal.meta()).color(pal.muted));
        }
        for i in mine {
            let o = cur[i];
            let (name, color) = env.target(&o);
            egui::Sides::new().height(36.0).shrink_left().show(
                ui,
                |ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    if o.kind == wire::ROLE {
                        ui.painter().circle_filled(dot.center(), 5.0, color);
                    }
                    ui.add(egui::Label::new(RichText::new(&name).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                },
                |ui| {
                    let x = ui.add_enabled_ui(can, |ui| vector_button(ui, pal, Icon::Close, &format!("Remove the rule for {name}"), 24.0, false, pal.text)).inner;
                    if x.clicked() {
                        removed = Some(i);
                    }
                    for (label, allow, kind) in [("Deny", false, Btn::Danger), ("Allow", true, Btn::Primary)] {
                        let on = o.allow == allow;
                        let r = button(ui, pal, if on { kind } else { Btn::Ghost }, label, can);
                        if r.on_hover_text(format!("{label} {name}")).clicked() && !on {
                            flipped = Some((i, allow));
                        }
                    }
                },
            );
            hairline(ui, pal);
        }
    }
    if let Some(i) = removed {
        cur.remove(i);
    }
    if let Some((i, allow)) = flipped {
        cur[i].allow = allow;
    }
    // The Add menus: one click adds one allow.
    ui.add_space(8.0);
    let full = cur.len() >= MAX_OVERRIDES;
    ui.horizontal(|ui| {
        let why = if full { Some("A command holds at most 100 rules.") } else { env.can.err() };
        let mut b = button(ui, pal, Btn::Secondary, "Add role or member", can && !full);
        if let Some(w) = why {
            b = b.on_disabled_hover_text(w);
        }
        egui::Popup::menu(&b).show(|ui| {
            menu_setup(ui);
            if !cur.iter().any(|o| o.kind == wire::ROLE && o.id == wire::everyone(env.guild_id)) && menu_item(ui, "@everyone", MenuIcon::Glyph(""), pal.muted) {
                add(&mut cur, wire::everyone(env.guild_id), wire::ROLE);
            }
            if let Some(g) = state.guild(env.guild_id) {
                let left: Vec<_> = sorted_roles(&g.roles).into_iter().filter(|r| r.id != env.guild_id && !cur.iter().any(|o| o.kind == wire::ROLE && o.id == r.id)).collect();
                for r in left {
                    let color = if r.color == 0 { pal.text } else { crate::theme::readable_on(rgb(r.color), pal.tk.raised) };
                    if menu_item(ui, &r.name, MenuIcon::Glyph(""), color) {
                        add(&mut cur, r.id, wire::ROLE);
                    }
                }
            }
            ui.separator();
            ui.label(RichText::new("Members").size(pal.meta()).color(pal.muted));
            ui.add(egui::TextEdit::singleline(&mut s.query).hint_text("Search members").desired_width(f32::INFINITY));
            let q = s.query.trim().to_lowercase();
            // Typed text asks the server's member search (once per text); nothing typed lists the cached members.
            let people: Vec<(Id, String)> = if q.is_empty() {
                let all = crate::ui::pick::member_opts(state, Some(env.guild_id), Id(0));
                all.iter().filter_map(|o| Some((Id(o.value.parse().ok()?), o.label.clone()))).take(40).collect()
            } else {
                if s.asked != q {
                    todo.push(Do::Search(q.clone()));
                }
                super::super::audit_log::member_matches(state, env.guild_id, &q, 25).into_iter().map(|u| (u.id, u.name)).collect()
            };
            let people: Vec<_> = people.into_iter().filter(|(id, _)| !cur.iter().any(|o| o.kind == wire::USER && o.id == *id)).collect();
            for (id, name) in people {
                if menu_item(ui, &name, MenuIcon::Glyph(""), pal.text) {
                    add(&mut cur, id, wire::USER);
                }
            }
        });
        let mut b = button(ui, pal, Btn::Secondary, "Add channel", can && !full);
        if let Some(w) = if full { Some("A command holds at most 100 rules.") } else { env.can.err() } {
            b = b.on_disabled_hover_text(w);
        }
        egui::Popup::menu(&b).show(|ui| {
            menu_setup(ui);
            if !cur.iter().any(|o| o.kind == wire::CHANNEL && o.id == wire::all_channels(env.guild_id)) && menu_item(ui, "All channels", MenuIcon::Glyph(""), pal.muted) {
                add(&mut cur, wire::all_channels(env.guild_id), wire::CHANNEL);
            }
            let mut chans: Vec<_> = state.channels.values().filter(|c| c.guild_id == Some(env.guild_id) && !matches!(c.kind, ct::GUILD_CATEGORY) && !cur.iter().any(|o| o.kind == wire::CHANNEL && o.id == c.id)).collect();
            chans.sort_by_key(|c| (c.position, c.id));
            for c in chans.into_iter().take(100) {
                let label = if matches!(c.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE) { format!("{} (voice)", state.channel_name(c.id)) } else { format!("# {}", state.channel_name(c.id)) };
                if menu_item(ui, &label, MenuIcon::Glyph(""), pal.text) {
                    add(&mut cur, c.id, wire::CHANNEL);
                }
            }
        });
    });
    let dirty = cur != saved;
    if dirty {
        s.drafts.insert(entry, cur.clone());
    } else {
        s.drafts.remove(&entry);
    }
    if dirty && lockout(&cur, env.guild_id, me, &my_roles) && state.guild_permissions(env.guild_id) & crate::model::perm::ADMINISTRATOR == 0 {
        ui.add_space(4.0);
        ui.label(RichText::new("With these rules you could not use this command yourself. Allow your role or yourself first.").size(pal.meta()).color(pal.danger));
    }
    if let Some(e) = s.failed.get(&entry) {
        ui.add_space(4.0);
        error_text(ui, env.theme, e);
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let label = if pending { "Saving…" } else { "Save" };
        let mut b = button(ui, pal, Btn::Primary, label, can && dirty);
        if let Err(why) = env.can {
            b = b.on_disabled_hover_text(why);
        }
        if b.clicked() {
            todo.push(Do::Save(entry, cur.clone()));
        }
        if button(ui, pal, Btn::Ghost, "Reset", dirty && !pending).clicked() {
            todo.push(Do::Reset(entry));
        }
        // A command can give up its own rules and follow the app again (saved with Save).
        let own = entry != env.app && !cur.is_empty();
        if own && button(ui, pal, Btn::Secondary, "Sync with app", can).on_hover_text("Remove this command's rules so it follows the app's").clicked() {
            s.drafts.insert(entry, Vec::new());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(id: u64, kind: u8, allow: bool) -> Override {
        Override { id: Id(id), kind, allow }
    }

    #[test]
    fn the_page_asks_only_for_the_servers_index_and_leaves_no_other_one_loading() {
        let mut s = AppState::default();
        let ch = crate::model::Channel { id: Id(5), guild_id: Some(Id(1)), kind: crate::model::channel_type::GUILD_TEXT, ..Default::default() };
        s.channels.insert(ch.id, ch);
        assert_eq!(indexes_to_ask(&mut s, Id(1), Id(5), false), [IndexScope::Guild(Id(1))]);
        assert!(!s.chat.commands.indexes.contains_key(&IndexScope::User), "my own apps' index is not marked as loading");
        assert!(indexes_to_ask(&mut s, Id(1), Id(5), false).is_empty(), "loading counts as asked");
        // The composer, later, still gets to ask for the other one.
        assert_eq!(s.want_command_index(Id(5)), [IndexScope::User]);
    }

    #[test]
    fn one_row_per_command_by_name() {
        let i = [Arc::new(demo_index(Id(11)))];
        let r = rows(&i, Id(11));
        assert_eq!(r.iter().map(|r| (r.id.0, r.name.as_str())).collect::<Vec<_>>(), [(102, "/panel"), (101, "/ticket"), (103, "Open ticket")], "a subcommand is its parent's row");
        assert_eq!(r[1].description, "Subcommands: new, close");
        assert_eq!(r[0].description, "Post the ticket panel");
        assert!(rows(&i, Id(12)).is_empty(), "another app's commands are not listed");
    }

    #[test]
    fn the_default_is_told_in_words() {
        assert!(needs_text(None).starts_with("Everyone"));
        assert!(needs_text(Some(0)).starts_with("Only administrators"));
        assert_eq!(needs_text(Some(crate::model::perm::MANAGE_GUILD)), "Members need Manage Server by default.");
        let many = needs_text(Some(crate::model::perm::MANAGE_GUILD | crate::model::perm::MANAGE_ROLES | crate::model::perm::KICK_MEMBERS | crate::model::perm::BAN_MEMBERS));
        assert!(many.contains("and 2 more"), "{many}");
    }

    #[test]
    fn shutting_everyone_out_without_letting_myself_in_is_flagged() {
        let g = Id(50);
        let deny_all = [o(50, wire::ROLE, false)];
        assert!(lockout(&deny_all, g, Id(1), &[Id(7)]));
        assert!(!lockout(&[deny_all[0], o(7, wire::ROLE, true)], g, Id(1), &[Id(7)]), "my role is let in");
        assert!(!lockout(&[deny_all[0], o(1, wire::USER, true)], g, Id(1), &[]), "I am let in");
        assert!(lockout(&[o(7, wire::ROLE, false)], g, Id(1), &[Id(7)]), "my own role is denied");
        assert!(!lockout(&[o(7, wire::ROLE, false)], g, Id(1), &[Id(8)]), "someone else's role");
        assert!(!lockout(&[], g, Id(1), &[]));
    }

    #[test]
    fn adding_skips_repeats_and_respects_the_limit() {
        let mut l = Vec::new();
        add(&mut l, Id(1), wire::ROLE);
        add(&mut l, Id(1), wire::ROLE);
        add(&mut l, Id(1), wire::USER);
        assert_eq!(l.len(), 2, "the same id as a role and as a member are two targets");
        let mut full: Vec<Override> = (1..=MAX_OVERRIDES as u64).map(|i| o(i, wire::ROLE, true)).collect();
        add(&mut full, Id(999), wire::ROLE);
        assert_eq!(full.len(), MAX_OVERRIDES);
    }

    #[test]
    fn only_those_with_manage_server_and_manage_roles_may_save() {
        assert!(write_check(&AppState::default(), Id(1)).is_err());
    }
}
