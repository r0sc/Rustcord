use super::*;

mod role_members;
pub(super) mod links;

/// New positions after moving the role at `from` to slot `to` (after its removal) of `order`
/// (highest first, @everyone not included): the roles in between take over the positions of
/// the slots they land on, so roles outside the range keep theirs. Only changes are returned.
pub(super) fn reorder(order: &[(Id, i32)], from: usize, to: usize) -> Vec<(Id, i32)> {
    if from >= order.len() {
        return Vec::new();
    }
    let mut ids: Vec<Id> = order.iter().map(|r| r.0).collect();
    let id = ids.remove(from);
    let to = to.min(ids.len());
    ids.insert(to, id);
    (from.min(to)..=from.max(to)).filter(|&k| ids[k] != order[k].0).map(|k| (ids[k], order[k].1)).collect()
}

pub(super) fn roles(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    demo_managed(cx.state);
    // Create Role answered: edit the new role once its GUILD_ROLE_CREATE is in.
    if let Some(OpState::Done(Some(id))) = op_state(cx.state, cx.view.server_settings_ui.op)
        && cx.state.guild(guild_id).is_some_and(|g| g.roles.iter().any(|r| r.id == *id))
    {
        let id = *id;
        settled(cx);
        cx.view.server_settings = Some((guild_id, Page::Role(id)));
        return;
    }
    let pal = Pal::new(cx.theme);
    let Some(g) = cx.state.guild(guild_id) else { return };
    let mut acts = Vec::new();
    let theme = &*cx.theme;
    let state = &*cx.state;
    let s = &mut cx.view.server_settings_ui;
    page_title(ui, theme, "Roles");
    // @everyone: the Default Permissions card, over the search (as on the web).
    let (card, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    ui.painter().rect(card, pal.radius, if resp.hovered() { pal.tk.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside);
    if resp.has_focus() {
        focus_ring(ui, &pal, card, f32::from(pal.radius));
    }
    ui.painter().text(pos2(card.left() + 16.0, card.center().y - 9.0), Align2::LEFT_CENTER, "Default permissions", FontId::new(pal.ui(), crate::theme::medium_family()), pal.text);
    ui.painter().text(pos2(card.left() + 16.0, card.center().y + 10.0), Align2::LEFT_CENTER, "@everyone: what every member of the server can do", FontId::proportional(pal.meta()), pal.muted);
    icons::paint(ui.painter(), Icon::ChevronRight, Rect::from_center_size(pos2(card.right() - 18.0, card.center().y), Vec2::splat(20.0)), if hot { pal.text } else { pal.muted }, Color32::TRANSPARENT);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        acts.push(Act::Go(Page::Role(guild_id)));
    }
    ui.add_space(12.0);
    let create = AccountCommand::CreateRole { guild_id, role: RolePatch { name: Some("new role".into()), ..Default::default() } };
    let can_create = state.account_check(&create);
    let creating = matches!(op_state(state, s.op), Some(OpState::Pending));
    ui.horizontal(|ui| {
        search_field(ui, &mut s.filter, "Search roles");
        let mut b = accent_button(ui, theme, if creating { "Creating…" } else { "Create role" }, can_create.is_ok() && !creating);
        if let Err(w) = can_create {
            b = b.on_disabled_hover_text(w);
        }
        if b.clicked() {
            acts.push(Act::Save(create));
        }
    });
    if let Some(OpState::Failed(e)) = op_state(state, s.op) {
        error_text(ui, theme, e);
    }
    let list: Vec<&GuildRole> = sorted_roles(&g.roles).into_iter().filter(|r| r.id != guild_id).collect();
    section_count(ui, theme, "Roles", list.len());
    let counts = role_counts(state, guild_id);
    let q = s.filter.trim().to_lowercase();
    let order: Vec<(Id, i32)> = list.iter().map(|r| (r.id, r.position)).collect();
    let mut rows: Vec<(Id, Rect)> = Vec::new();
    let mut menu_for = None;
    for r in list.iter().filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q)) {
        let movable = q.is_empty() && state.can_manage_role(guild_id, r.id);
        let sense = if movable { Sense::click_and_drag() } else { Sense::click() };
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), sense);
        rows.push((r.id, row));
        let hot = resp.hovered() || resp.has_focus() || s.drag == Some(r.id);
        if hot {
            ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
        }
        if movable && hot {
            icons::paint(ui.painter(), Icon::Grip, Rect::from_center_size(pos2(row.left() + 10.0, row.center().y), Vec2::splat(16.0)), pal.muted, Color32::TRANSPARENT);
        }
        // Shield-ish dot in the role colour.
        paint_dot(ui.painter(), pos2(row.left() + 30.0, row.center().y), 6.0, &style_colors(r.color, r.extra_colors(), pal.muted));
        let name = one_line(ui, r.name.clone(), FontId::new(pal.body(), crate::theme::medium_family()), pal.text, row.width() - if r.managed { 250.0 } else { 160.0 });
        if r.managed {
            ui.painter().text(pos2(row.right() - 112.0, row.center().y), Align2::RIGHT_CENTER, "Managed", FontId::proportional(pal.meta()), pal.muted);
        }
        ui.painter().galley(pos2(row.left() + 46.0, row.center().y - name.size().y / 2.0), name, pal.text);
        if let Some(n) = counts.as_ref().map(|c| c.get(&r.id).copied().unwrap_or(0)) {
            let count = ui.painter().text(pos2(row.right() - 48.0, row.center().y), Align2::RIGHT_CENTER, n.to_string(), FontId::proportional(pal.meta()), pal.muted);
            icons::paint(ui.painter(), Icon::Person, Rect::from_center_size(pos2(count.left() - 10.0, row.center().y), Vec2::splat(14.0)), pal.muted, Color32::TRANSPARENT);
        }
        // "…": Edit / Delete Role, Copy Role ID (its popup is drawn after the rows).
        let dots = Rect::from_center_size(pos2(row.right() - 22.0, row.center().y), Vec2::splat(28.0));
        let more = ui.scope_builder(UiBuilder::new().max_rect(dots), |ui| server_menu::more_button(ui, &pal)).inner;
        if more.clicked() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more)) {
            menu_for = Some((r.id, r.name.clone(), more));
        }
        hairline(ui, &pal);
        if resp.drag_started() {
            s.drag = Some(r.id);
        }
        if resp.on_hover_cursor(if movable { egui::CursorIcon::Grab } else { egui::CursorIcon::PointingHand }).clicked() {
            acts.push(Act::Go(Page::Role(r.id)));
        }
    }
    // Drag reorder: the gap under the pointer gets a `focus` line; dropping sends the moved range.
    if let Some(dragged) = s.drag {
        let y = ui.ctx().pointer_interact_pos().map_or(f32::MAX, |p| p.y);
        let gap = rows.iter().position(|(_, r)| y < r.center().y).unwrap_or(rows.len());
        let line_y = rows.get(gap).map_or_else(|| rows.last().map_or(0.0, |(_, r)| r.bottom()), |(_, r)| r.top());
        if let Some((_, first)) = rows.first() {
            ui.painter().hline(first.x_range(), line_y, Stroke::new(2.0, pal.tk.focus));
        }
        if !ui.input(|i| i.pointer.any_down()) {
            s.drag = None;
            let from = order.iter().position(|o| o.0 == dragged);
            if let Some(from) = from {
                let to = if gap > from { gap - 1 } else { gap };
                let positions = reorder(&order, from, to);
                if !positions.is_empty() {
                    let cmd = AccountCommand::ReorderRoles { guild_id, positions };
                    match state.account_check(&cmd) {
                        Ok(()) => acts.push(Act::Send(cmd)),
                        Err(why) => acts.push(Act::Toast(why)),
                    }
                }
            }
        }
    }
    if list.is_empty() {
        empty(ui, &pal, "No roles yet. Create one to group members and their permissions.");
    }
    if let Some((role_id, name, resp)) = menu_for {
        egui::Popup::menu(&resp).show(|ui| {
            menu_setup(ui);
            if menu_item(ui, "Edit role", MenuIcon::Icon(Icon::Edit), pal.text) {
                acts.push(Act::Go(Page::Role(role_id)));
            }
            let delete = AccountCommand::DeleteRole { guild_id, role_id };
            let managed = list.iter().any(|r| r.id == role_id && r.managed);
            if !managed && state.account_check(&delete).is_ok() && menu_item(ui, "Delete role", MenuIcon::Icon(Icon::Trash), pal.danger) {
                let body = "Members lose it and its permissions. You can't undo this.".to_owned();
                acts.push(Act::Ask { title: format!("Delete {name}?"), body, button: "Delete role", then: delete, danger: true, watch: false });
            }
            // Settings > Advanced > Developer Mode.
            let dev = cx.state.account.settings.developer_mode();
            if dev {
                ui.separator();
            }
            if dev && menu_item(ui, "Copy role ID", MenuIcon::Icon(Icon::IdCard), pal.text) {
                ui.ctx().copy_text(role_id.0.to_string());
            }
        });
    }
    apply(cx, guild_id, acts);
}

/// Test hook `RUSTCORD_ROLE_DEMO=managed` (offline only): the role named Contributors is managed.
fn demo_managed(state: &mut AppState) {
    if crate::config::offline_mode() && std::env::var("RUSTCORD_ROLE_DEMO").is_ok_and(|v| v == "managed") {
        for r in state.guilds.iter_mut().flat_map(|g| g.roles.iter_mut()).filter(|r| r.name == "Contributors") {
            r.managed = true;
        }
    }
}

/// Why a managed role can't be handed out or deleted.
pub(super) const MANAGED_WHY: &str = "This role is managed by an app or integration, so it can't be given to people by hand, taken away or deleted.";

/// The editor's note on a managed role: who manages it when a loaded bot holds it.
fn managed_note(state: &AppState, guild_id: Id, role_id: Id) -> String {
    let bot = (state.member_lists.get(&guild_id).into_iter().flat_map(|l| &l.items)).find_map(|it| match it {
        MemberListItem::Member { member, .. } if member.roles.contains(&role_id) => member.user.as_ref().filter(|u| u.bot),
        _ => None,
    });
    let by = bot.map_or_else(|| "an app, an integration or Server Boosts".to_owned(), |u| u.global_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| u.username.clone()));
    format!("Managed by {by}. It can't be given to people by hand, taken away or deleted. Its name, colour and permissions can still be edited.")
}

/// Members per role, only while the member list holds every member (small servers): a count
/// from part of the list would mislead.
// shortcut: no counts on larger servers; `GET /guilds/{g}/roles/member-counts` would give them.
pub(super) fn role_counts(state: &AppState, guild_id: Id) -> Option<HashMap<Id, usize>> {
    let list = state.member_lists.get(&guild_id)?;
    let members: Vec<&Member> = (list.items.iter())
        .filter_map(|it| match it {
            MemberListItem::Member { member, .. } => Some(member),
            MemberListItem::Group { .. } => None,
        })
        .collect();
    if members.is_empty() || members.len() < list.member_count as usize {
        return None;
    }
    let mut counts = HashMap::new();
    for r in members.iter().flat_map(|m| &m.roles) {
        *counts.entry(*r).or_insert(0) += 1;
    }
    Some(counts)
}

/// Role colour swatches offered next to the custom picker (two rows: bright, dark).
pub(super) const SWATCHES: [u32; 20] = [
    0x1ABC9C, 0x2ECC71, 0x3498DB, 0x9B59B6, 0xE91E63, 0xF1C40F, 0xE67E22, 0xE74C3C, 0x95A5A6, 0x607D8B, //
    0x11806A, 0x1F8B4C, 0x206694, 0x71368A, 0xAD1457, 0xC27C0E, 0xA84300, 0x992D22, 0x979C9F, 0x546E7A,
];
/// Where a permission applies: server-wide (roles), text-like channels, voice-like channels.
pub(super) const G: u8 = 1;
pub(super) const T: u8 = 2;
pub(super) const V: u8 = 4;
/// Permission toggles grouped like the official client: (bit, name, what it allows, where).
pub(super) type PermRow = (u8, &'static str, &'static str, u8);
pub(super) const PERMS: &[(&str, &[PermRow])] = &[
    (
        "General server permissions",
        &[
            (10, "View Channels", "See channels (and read them, with Read Message History)", G | T | V),
            (4, "Manage Channels", "Create, edit or delete channels", G | T | V),
            (28, "Manage Roles", "Create roles and edit or delete roles below their highest role", G | T | V),
            (43, "Create Expressions", "Add custom emoji, stickers and sounds", G),
            (30, "Manage Expressions", "Edit or remove custom emoji, stickers and sounds", G),
            (7, "View Audit Log", "See who changed what in the server", G),
            (29, "Manage Webhooks", "Create, edit or delete webhooks", G | T),
            (5, "Manage Server", "Change the server's name, icon and settings", G),
            (19, "View Server Insights", "See the server's growth and engagement numbers", G),
            (41, "View Creator Monetization Analytics", "See earnings and subscriber numbers for server subscriptions", G),
        ],
    ),
    (
        "Membership permissions",
        &[
            (0, "Create Invite", "Invite new people to this server", G | T | V),
            (26, "Change Nickname", "Change their own nickname", G),
            (27, "Manage Nicknames", "Change other members' nicknames", G),
            (1, "Kick Members", "Remove members; they can rejoin with a new invite", G),
            (2, "Ban Members", "Ban members and delete their recent messages", G),
            (40, "Timeout Members", "Stop members from chatting or speaking for a while", G),
        ],
    ),
    (
        "Text channel permissions",
        &[
            (11, "Send Messages", "Send messages in text channels", G | T | V),
            (38, "Send Messages in Threads", "Send messages in threads", G | T),
            (35, "Create Public Threads", "Create threads everyone in the channel can see", G | T),
            (36, "Create Private Threads", "Create invite-only threads", G | T),
            (14, "Embed Links", "Links show a preview", G | T | V),
            (15, "Attach Files", "Upload files and media", G | T | V),
            (6, "Add Reactions", "Add new emoji reactions to messages", G | T | V),
            (18, "Use External Emoji", "Use emoji from other servers", G | T | V),
            (37, "Use External Stickers", "Use stickers from other servers", G | T | V),
            (17, "Mention @everyone, @here and All Roles", "Notify everyone, everyone online, or any role", G | T | V),
            (13, "Manage Messages", "Delete others' messages", G | T | V),
            (51, "Pin Messages", "Pin and unpin messages", G | T | V),
            (34, "Manage Threads", "Rename, archive, lock and delete threads", G | T),
            (16, "Read Message History", "Read earlier messages", G | T | V),
            (12, "Send Text-to-Speech Messages", "Send /tts messages", G | T | V),
            (46, "Send Voice Messages", "Send voice messages", G | T | V),
            (49, "Create Polls", "Create polls", G | T | V),
            (52, "Bypass Slowmode", "Not affected by slowmode", G | T | V),
        ],
    ),
    (
        "Voice channel permissions",
        &[
            (20, "Connect", "Join voice channels", G | V),
            (21, "Speak", "Talk in voice channels", G | V),
            (9, "Video", "Share their camera, screen or a game", G | V),
            (42, "Use Soundboard", "Play sounds from the soundboard", G | V),
            (45, "Use External Sounds", "Use sounds from other servers", G | V),
            (25, "Use Voice Activity", "Talk without push-to-talk", G | V),
            (8, "Priority Speaker", "Be heard more easily", G | V),
            (22, "Mute Members", "Mute others in voice channels", G | V),
            (23, "Deafen Members", "Deafen others in voice channels", G | V),
            (24, "Move Members", "Move or disconnect members between voice channels", G | V),
            (32, "Request to Speak", "Ask to speak in Stage channels", G | V),
            (48, "Set Voice Channel Status", "Set the status line shown under a voice channel", G | V),
        ],
    ),
    (
        "App permissions",
        &[
            (31, "Use Application Commands", "Use commands from apps", G | T | V),
            (39, "Use Activities", "Use activities in voice channels", G | V),
            (50, "Use External Apps", "Use apps that are not added to the server", G | T | V),
        ],
    ),
    ("Event permissions", &[(44, "Create Events", "Create server events", G | V), (33, "Manage Events", "Edit and cancel events", G | V)]),
    ("Advanced permissions", &[(3, "Administrator", "Every permission, and it overrides channel permissions. Give it with care.", G)]),
];

pub(super) fn role_editor(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, role_id: Id) {
    demo_managed(cx.state);
    let saved = settled(cx).is_some();
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let Some(role) = state.guild(guild_id).and_then(|g| g.roles.iter().find(|r| r.id == role_id)) else { return };
    let everyone = role_id == guild_id;
    let check = state.account_check(&AccountCommand::UpdateRole { guild_id, role_id, patch: RolePatch::default() });
    let can = check.is_ok();
    let mine = state.guild_permissions(guild_id);
    let s = &mut cx.view.server_settings_ui;
    let mut acts = Vec::new();
    let mut view_as = false;
    let back = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        vector_icon(ui, Icon::ChevronLeft, 16.0, pal.muted, Color32::TRANSPARENT);
        ui.label(RichText::new("Back").color(pal.muted));
    });
    let back = ui.interact(back.response.rect, ui.make_persistent_id("rc_role_back"), Sense::click());
    back.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Back"));
    if back.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        acts.push(Act::Go(Page::Roles));
        role_members::set_active(ui, role_id, false);
    }
    page_title(ui, theme, &format!("Edit {}", if everyone { "@everyone" } else { &role.name }));
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    if role.managed {
        hint(ui, theme, &managed_note(state, guild_id, role_id));
    }
    if !everyone {
        // Display | Permissions | Manage members: the shared segmented control (§9), never an accent underline.
        links::demo_open(&mut s.links);
        let mut tab = if s.links.open { role_members::Tab::Links } else { role_members::Tab::of(s.perms_tab, role_members::active(ui, role_id)) };
        let tabs = [(role_members::Tab::Display, "Display"), (role_members::Tab::Permissions, "Permissions"), (role_members::Tab::Members, "Manage members"), (role_members::Tab::Links, "Links")];
        ui.allocate_ui(vec2(ui.available_width().min(580.0), 36.0), |ui| crate::ui::login::segmented(ui, theme, &mut tab, &tabs));
        let (perms, members) = tab.flags();
        s.perms_tab = perms;
        s.links.open = tab == role_members::Tab::Links;
        role_members::set_active(ui, role_id, members);
        if s.links.open {
            // Its own draft and save bar.
            apply(cx, guild_id, acts);
            links::show(ui, cx, guild_id, role_id, saved, can);
            return;
        }
        if members {
            // Nothing here is a draft: no save bar.
            apply(cx, guild_id, acts);
            role_members::show(ui, cx, guild_id, role_id);
            return;
        }
    }
    if everyone || s.perms_tab {
        let bits = s.role.permissions.unwrap_or(role.permissions.0);
        for (title, rows) in PERMS {
            section(ui, theme, title);
            for &(bit, name, tip, _) in rows.iter().filter(|r| r.3 & G != 0) {
                let b = 1u64 << bit;
                // Only bits I have myself may change (`account_check` repeats this on save).
                if let Some(on) = switch_row(ui, &pal, name, tip, bits & b != 0, can && mine & b != 0) {
                    set(&mut s.role.permissions, role.permissions.0, if on { bits | b } else { bits & !b });
                }
            }
        }
    } else {
        field_label(ui, theme, "Role name");
        text_field(ui, &mut s.role.name, &role.name, 100, 1, can);
        field_label(ui, theme, "Role colour");
        let color = s.role.color.unwrap_or(role.color);
        let extra = s.role.extra_colors.unwrap_or_else(|| role.extra_colors());
        // Gradient and holographic colours are a Server Boost perk (Discord drops a role back to
        // solid when the boosts end); the guild feature says whether the server has the perk.
        let enhanced_ok = state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "ENHANCED_ROLE_COLORS")) || role.extra_colors().iter().any(Option::is_some);
        let mut style = style_of(color, extra);
        if enhanced_ok {
            let before = style;
            ui.add_enabled_ui(can, |ui| {
                ui.allocate_ui(vec2(ui.available_width().min(420.0), 36.0), |ui| {
                    crate::ui::login::segmented(ui, theme, &mut style, &[(Style::Solid, "Solid"), (Style::Gradient, "Gradient"), (Style::Holographic, "Holographic")]);
                });
            });
            if style != before {
                let (c, e) = switch_style(style, color, extra);
                set(&mut s.role.color, role.color, c);
                set(&mut s.role.extra_colors, role.extra_colors(), e);
            }
        } else {
            hint(ui, theme, "Gradient and holographic role colours are a Server Boost perk.");
        }
        let color = s.role.color.unwrap_or(role.color);
        let extra = s.role.extra_colors.unwrap_or_else(|| role.extra_colors());
        if style == Style::Holographic {
            hint(ui, theme, "Holographic roles use fixed colours.");
        } else {
            if style == Style::Gradient {
                hint(ui, theme, "First colour");
            }
            if let Some(c) = color_picker(ui, &pal, can, color, style == Style::Solid, "rc_role_c1") {
                set(&mut s.role.color, role.color, c);
            }
            if style == Style::Gradient {
                hint(ui, theme, "Second colour");
                if let Some(c) = color_picker(ui, &pal, can, extra[0].unwrap_or(0), false, "rc_role_c2") {
                    set(&mut s.role.extra_colors, role.extra_colors(), [Some(c), extra[1]]);
                }
            }
        }
        // The role as members see it.
        let (color, extra) = (s.role.color.unwrap_or(role.color), s.role.extra_colors.unwrap_or_else(|| role.extra_colors()));
        let preview = style_colors(color, extra, pal.muted);
        let label: Vec<Color32> = preview.iter().map(|&c| theme.readable_on_pane(c, pal.bg)).collect();
        let name = s.role.name.as_deref().unwrap_or(&role.name);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            paint_dot(ui.painter(), dot.center(), 6.0, &preview);
            ui.add(egui::Label::new(gradient_job(name, FontId::new(pal.body(), crate::theme::medium_family()), &label)).selectable(false));
        });
        icon_row(ui, &mut *cx.images, theme, &pal, state, guild_id, role, &mut s.role, can);
        ui.add_space(12.0);
        hairline(ui, &pal);
        let hoist = s.role.hoist.unwrap_or(role.hoist);
        if let Some(v) = switch_row(ui, &pal, "Display role members separately from online members", "", hoist, can) {
            set(&mut s.role.hoist, role.hoist, v);
        }
        let mention = s.role.mentionable.unwrap_or(role.mentionable);
        if let Some(v) = switch_row(ui, &pal, "Allow anyone to @mention this role", "Members without the Mention @everyone permission can ping it too.", mention, can) {
            set(&mut s.role.mentionable, role.mentionable, v);
        }
        ui.add_space(16.0);
        if state.can_view_as_role(guild_id) {
            let tip = "See the channels and messages this role sees. Nothing is sent as the role.";
            view_as = button(ui, &pal, Btn::Secondary, "View server as role", true).on_hover_text(tip).clicked();
            ui.add_space(8.0);
        }
        let delete = AccountCommand::DeleteRole { guild_id, role_id };
        if !role.managed && state.account_check(&delete).is_ok() && danger_button(ui, &pal, "Delete role", true).clicked() {
            let body = "Members lose it and its permissions. You can't undo this.".to_owned();
            acts.push(Act::Ask { title: format!("Delete {}?", role.name), body, button: "Delete role", then: delete, danger: true, watch: false });
        }
    }
    let dirty = s.role != RolePatch::default();
    let name_ok = s.role.name.as_ref().is_none_or(|n| !n.trim().is_empty());
    let patch = s.role.clone().keep_saved_colors(role);
    let emoji_ok = s.role.unicode_emoji.as_ref().and_then(Option::as_deref).is_none_or(valid_role_emoji);
    let why_not = if !emoji_ok { Some("Use a single emoji for the role icon.") } else if name_ok { state.account_check(&AccountCommand::UpdateRole { guild_id, role_id, patch: patch.clone() }).err() } else { Some("A role needs a name.") };
    match save_bar(ui, cx, dirty, why_not) {
        Some(true) => acts.push(Act::Save(AccountCommand::UpdateRole { guild_id, role_id, patch })),
        Some(false) => reset(cx),
        None => {}
    }
    apply(cx, guild_id, acts);
    if view_as {
        // Leave the settings: the sidebar and chat now show what this role sees.
        cx.state.set_view_as(Some((guild_id, role_id)));
        cx.view.server_settings = None;
    }
}

/// Whether a server may give roles icons (Discord's `ROLE_ICONS` perk, Boost level 2).
fn role_icons_ok(state: &AppState, guild_id: Id) -> bool {
    state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "ROLE_ICONS"))
}

/// A role's icon as a unicode emoji: one short symbol, no letters, digits or spaces.
pub(super) fn valid_role_emoji(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t.chars().count() <= 8 && t.chars().all(|c| !c.is_alphanumeric() && !c.is_whitespace() && !c.is_ascii())
}

/// The picked image replaces a saved emoji (Discord keeps one of the two).
pub(super) fn pick_icon_image(draft: &mut RolePatch, saved: &crate::model::Role, path: PathBuf) {
    draft.icon = Some(Some(path));
    draft.unicode_emoji = saved.unicode_emoji.as_ref().filter(|e| !e.is_empty()).map(|_| None);
}

/// Typed emoji: it replaces a saved or picked image; text equal to the saved one is no change.
pub(super) fn pick_icon_emoji(draft: &mut RolePatch, saved: &crate::model::Role, text: &str) {
    let text = text.trim();
    let had_emoji = saved.unicode_emoji.as_ref().is_some_and(|e| !e.is_empty());
    draft.unicode_emoji = if text.is_empty() {
        had_emoji.then_some(None)
    } else {
        (saved.unicode_emoji.as_deref() != Some(text)).then(|| Some(text.to_owned()))
    };
    draft.icon = (!text.is_empty() && saved.icon.as_ref().is_some_and(|i| !i.is_empty())).then_some(None);
}

/// Remove: whichever icon the role would have.
pub(super) fn clear_icon(draft: &mut RolePatch, saved: &crate::model::Role) {
    draft.icon = saved.icon.as_ref().filter(|i| !i.is_empty()).map(|_| None);
    draft.unicode_emoji = saved.unicode_emoji.as_ref().filter(|e| !e.is_empty()).map(|_| None);
}

/// What the role would show after saving: an image (picked file or saved hash) or an emoji.
fn icon_now<'a>(draft: &'a RolePatch, saved: &'a crate::model::Role) -> (Option<&'a PathBuf>, bool, Option<&'a str>) {
    let picked = draft.icon.as_ref().and_then(Option::as_ref);
    let saved_image = match &draft.icon {
        None => saved.icon.as_deref().is_some_and(|i| !i.is_empty()),
        Some(_) => false,
    };
    let emoji = match &draft.unicode_emoji {
        None => saved.unicode_emoji.as_deref(),
        Some(e) => e.as_deref(),
    };
    (picked, saved_image, emoji.filter(|e| !e.is_empty()))
}

/// The Display tab's "Role icon": an image or an emoji, shown while the server has the perk.
#[allow(clippy::too_many_arguments)]
fn icon_row(ui: &mut egui::Ui, images: &mut crate::ui::images::ImageCache, theme: &crate::theme::Theme, pal: &Pal, state: &AppState, guild_id: Id, saved: &crate::model::Role, draft: &mut RolePatch, can: bool) {
    let (picked, saved_image, emoji) = icon_now(draft, saved);
    let has = picked.is_some() || saved_image || emoji.is_some();
    let ok = role_icons_ok(state, guild_id);
    field_label(ui, theme, "Role icon");
    if !ok && !has {
        hint(ui, theme, "Role icons are a Server Boost perk.");
        return;
    }
    let has_pick = picked.is_some();
    let (picked_name, emoji_text) = (picked.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()), emoji.map(str::to_owned));
    let url = (picked.is_none() && saved_image).then(|| saved.icon.as_deref().and_then(|h| cdn::role_icon_url(saved.id, h, 64))).flatten();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 16.0, pal.surface);
        if let Some(e) = &emoji_text {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, e, FontId::proportional(18.0), pal.text);
        } else if has_pick {
            icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), pal.text, Color32::TRANSPARENT);
        } else if let Some(t) = url.and_then(|u| images.get(ui.ctx(), &u, 64, false)) {
            egui::Image::from_texture(t).corner_radius(16).paint_at(ui, rect);
        }
        let enabled = can && ok;
        if button(ui, pal, Btn::Secondary, "Upload image", enabled).clicked()
            && let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
        {
            pick_icon_image(draft, saved, path);
        }
        if has && button(ui, pal, Btn::Ghost, "Remove", can).clicked() {
            clear_icon(draft, saved);
        }
    });
    if let Some(n) = picked_name {
        hint(ui, theme, &n);
    }
    let mut text = emoji_text.unwrap_or_default();
    let before = text.clone();
    ui.add_enabled(can && ok, TextEdit::singleline(&mut text).char_limit(8).hint_text("Or paste an emoji").desired_width(180.0));
    if text != before {
        pick_icon_emoji(draft, saved, &text);
    }
    if !text.trim().is_empty() && !valid_role_emoji(&text) {
        error_text(ui, theme, "Use a single emoji.");
    }
    hint(ui, theme, "Shown beside the role's members' names. Images are resized to 128×128.");
}

/// How a role is coloured (the Display tab's "Role style").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Style {
    Solid,
    Gradient,
    Holographic,
}

pub(super) fn style_of(color: u32, extra: [Option<u32>; 2]) -> Style {
    if extra == [None, None] {
        Style::Solid
    } else if [Some(color), extra[0], extra[1]] == crate::model::RoleColors::HOLOGRAPHIC.map(Some) {
        Style::Holographic
    } else {
        Style::Gradient
    }
}

/// The colours a style switch starts from (primary, extra): a gradient keeps its colours and
/// otherwise starts from a second default colour; holographic takes the three fixed ones.
pub(super) fn switch_style(to: Style, color: u32, extra: [Option<u32>; 2]) -> (u32, [Option<u32>; 2]) {
    let [h1, h2, h3] = crate::model::RoleColors::HOLOGRAPHIC;
    match to {
        Style::Solid => (color, [None, None]),
        Style::Gradient => {
            let first = if color == 0 { SWATCHES[4] } else { color };
            (first, [Some(extra[0].unwrap_or_else(|| SWATCHES.into_iter().find(|&c| c != first).unwrap_or(SWATCHES[0]))), None])
        }
        Style::Holographic => (h1, [Some(h2), Some(h3)]),
    }
}

/// A role's colours for painting: the primary one (`fallback` when it has none), then the rest.
pub(super) fn style_colors(color: u32, extra: [Option<u32>; 2], fallback: Color32) -> Vec<Color32> {
    let first = if color == 0 { fallback } else { rgb(color) };
    std::iter::once(first).chain(extra.into_iter().flatten().map(rgb)).collect()
}

/// The colour at `t` (0..=1) along evenly spaced stops.
pub(super) fn lerp_at(colors: &[Color32], t: f32) -> Color32 {
    match colors {
        [] => Color32::TRANSPARENT,
        [one] => *one,
        _ => {
            let x = t.clamp(0.0, 1.0) * (colors.len() - 1) as f32;
            let i = (x.floor() as usize).min(colors.len() - 2);
            colors[i].lerp_to_gamma(colors[i + 1], x - i as f32)
        }
    }
}

/// A filled circle in the role's colours (left to right).
pub(super) fn paint_dot(painter: &egui::Painter, center: egui::Pos2, r: f32, colors: &[Color32]) {
    if colors.len() < 2 {
        painter.circle_filled(center, r, colors.first().copied().unwrap_or(Color32::GRAY));
        return;
    }
    const N: u32 = 24;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, lerp_at(colors, 0.5));
    for i in 0..=N {
        let a = std::f32::consts::TAU * i as f32 / N as f32;
        mesh.colored_vertex(center + vec2(a.cos(), a.sin()) * r, lerp_at(colors, (a.cos() + 1.0) / 2.0));
    }
    // A 1 px transparent ring outside the edge smooths it like `circle_filled`.
    for i in 0..=N {
        let a = std::f32::consts::TAU * i as f32 / N as f32;
        mesh.colored_vertex(center + vec2(a.cos(), a.sin()) * (r + 1.0), Color32::TRANSPARENT);
    }
    for i in 0..N {
        mesh.add_triangle(0, 1 + i, 2 + i);
        let o = N + 2 + i;
        mesh.add_triangle(1 + i, o, o + 1);
        mesh.add_triangle(1 + i, o + 1, 2 + i);
    }
    painter.add(mesh);
}

/// `text` with the colours spread over its letters.
pub(super) fn gradient_job(text: &str, font: FontId, colors: &[Color32]) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let n = text.chars().count().max(2) - 1;
    for (i, ch) in text.chars().enumerate() {
        let format = egui::TextFormat { font_id: font.clone(), color: lerp_at(colors, i as f32 / n as f32), ..Default::default() };
        job.append(&ch.to_string(), 0.0, format);
    }
    job
}

/// The colour choices of one colour: the default (grey, `allow_default`), the custom picker and
/// the swatches. Some(new colour) when one is picked.
pub(super) fn color_picker(ui: &mut egui::Ui, pal: &Pal, enabled: bool, color: u32, allow_default: bool, salt: &str) -> Option<u32> {
    let mut picked = None;
    ui.push_id(salt, |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                if allow_default && swatch(ui, pal, 0, color == 0).on_hover_text("Default").clicked() {
                    picked = Some(0);
                }
                let mut c = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
                if ui.color_edit_button_srgb(&mut c).on_hover_text("Custom colour").changed() {
                    picked = Some(u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]));
                }
                for sw in SWATCHES {
                    if swatch(ui, pal, sw, color == sw).clicked() {
                        picked = Some(sw);
                    }
                }
            });
        });
    });
    picked
}

/// 24 px colour square (0 = the default grey), ticked when selected.
pub(super) fn swatch(ui: &mut egui::Ui, pal: &Pal, color: u32, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let fill = rgb(if color == 0 { 0x99AAB5 } else { color });
    ui.painter().rect_filled(rect, 4, fill);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_stroke(rect, 4, Stroke::new(2.0, pal.text), egui::StrokeKind::Outside);
    }
    if selected {
        icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), Color32::WHITE, Color32::TRANSPARENT);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, format!("#{color:06X}")));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_permission_is_listed_once_with_its_discord_bit() {
        let bits: Vec<u8> = PERMS.iter().flat_map(|(_, rows)| rows.iter().map(|r| r.0)).collect();
        let mut sorted = bits.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), bits.len());
        let name = |bit| PERMS.iter().flat_map(|(_, r)| r.iter()).find(|r| r.0 == bit).map(|r| r.1);
        assert_eq!(name(19), Some("View Server Insights"));
        assert_eq!(name(32), Some("Request to Speak"));
        assert_eq!(name(41), Some("View Creator Monetization Analytics"));
        assert_eq!(name(48), Some("Set Voice Channel Status"));
    }

    #[test]
    fn role_icons_follow_the_perk_and_keep_one_of_image_and_emoji() {
        let mut state = AppState::default();
        state.guilds.push(crate::model::Guild { id: Id(1), ..Default::default() });
        assert!(!role_icons_ok(&state, Id(1)), "needs ROLE_ICONS");
        state.guilds[0].features.push("ROLE_ICONS".into());
        assert!(role_icons_ok(&state, Id(1)));

        assert!(valid_role_emoji("🦀") && valid_role_emoji(" 🏳️‍🌈 "));
        assert!(!valid_role_emoji("") && !valid_role_emoji("ab") && !valid_role_emoji("1") && !valid_role_emoji("two words"));

        let with_image = crate::model::Role { id: Id(5), icon: Some("h".into()), ..Default::default() };
        let with_emoji = crate::model::Role { id: Id(5), unicode_emoji: Some("🦀".into()), ..Default::default() };
        let mut d = RolePatch::default();
        pick_icon_emoji(&mut d, &with_image, "🔥");
        assert_eq!((d.unicode_emoji.clone(), d.icon.clone()), (Some(Some("🔥".into())), Some(None)), "an emoji drops the saved image");
        pick_icon_emoji(&mut d, &with_emoji, "🦀");
        assert_eq!(d, RolePatch::default(), "the saved emoji again is no change");
        pick_icon_image(&mut d, &with_emoji, PathBuf::from("a.png"));
        assert_eq!((d.icon.clone(), d.unicode_emoji.clone()), (Some(Some(PathBuf::from("a.png"))), Some(None)), "an image drops the saved emoji");
        clear_icon(&mut d, &with_image);
        assert_eq!((d.icon.clone(), d.unicode_emoji.clone()), (Some(None), None));
        clear_icon(&mut d, &crate::model::Role::default());
        assert_eq!(d, RolePatch::default(), "nothing saved, nothing to remove");
    }

    #[test]
    fn role_styles_switch_and_paint() {
        let [h1, h2, h3] = crate::model::RoleColors::HOLOGRAPHIC;
        assert_eq!(style_of(5, [None, None]), Style::Solid);
        assert_eq!(style_of(5, [Some(6), None]), Style::Gradient);
        assert_eq!(style_of(h1, [Some(h2), Some(h3)]), Style::Holographic);
        assert_eq!(switch_style(Style::Holographic, 5, [None, None]), (h1, [Some(h2), Some(h3)]));
        assert_eq!(switch_style(Style::Solid, 5, [Some(6), None]), (5, [None, None]));
        assert!(switch_style(Style::Gradient, 5, [None, None]).1[0].is_some());
        assert_eq!(switch_style(Style::Gradient, SWATCHES[2], [None, None]).1[0], Some(SWATCHES[0]), "the second colour differs from the first");
        assert_eq!(switch_style(Style::Gradient, 0, [Some(6), None]), (SWATCHES[4], [Some(6), None]), "no colour yet: start from one");
        let (a, b) = (Color32::from_rgb(0, 0, 0), Color32::from_rgb(200, 100, 0));
        assert_eq!((lerp_at(&[a, b], 0.0), lerp_at(&[a, b], 1.0), lerp_at(&[a], 0.5)), (a, b, a));
        assert_eq!(lerp_at(&[a, b, a], 0.5), b);
        assert_eq!(style_colors(0, [Some(0xFF0000), None], b).len(), 2);
        assert_eq!(style_colors(0, [None, None], b), vec![b], "no colour: the fallback");
    }

    #[test]
    fn reorder_moves_only_the_range() {
        let (a, b, c, d) = (Id(1), Id(2), Id(3), Id(4));
        let order = [(a, 9), (b, 5), (c, 4), (d, 1)];
        // b to the top: a and b swap positions, d keeps its own.
        assert_eq!(reorder(&order, 1, 0), vec![(b, 9), (a, 5)]);
        // a below c (slot 2 once a is out of the list).
        assert_eq!(reorder(&order, 0, 2), vec![(b, 9), (c, 5), (a, 4)]);
        assert_eq!(reorder(&order, 2, 2), vec![], "dropped where it was");
        assert_eq!(reorder(&order, 9, 0), vec![]);
    }
}
