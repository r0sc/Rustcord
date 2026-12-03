//! The channel list's server header: the name pill, its dropdown (`header_menu`) and the Invite button.

use super::*;

/// right-click opens the dropdown below it), and a 32 px Invite button right of it when I may
/// invite.
pub fn server_header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, title: String, rect: Rect) {
    linked_roles::demo_open(cx, guild_id);
    app_directory::show(ui.ctx(), cx, guild_id);
    let c = cx.theme.colors.clone();
    let invite = invite_channel(cx.state, guild_id).filter(|&ch| can_invite(cx.state, ch));
    let pill_w = rect.width() - 16.0 - if invite.is_some() { 36.0 } else { 0.0 };
    let pill = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 16.0), vec2(pill_w, 32.0));
    let resp = ui.interact(pill, ui.make_persistent_id(("guild_header", guild_id)), Sense::click());
    let menu_open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if menu_open || resp.hovered() {
        ui.painter().rect_filled(pill, 8, row_fills(ui, &c).1);
    }
    let color = c.text.to_color32();
    // Chevron pointing down, up while the menu is open.
    let tip = pos2(pill.right() - 14.0, pill.center().y + if menu_open { -2.0 } else { 2.0 });
    let dy = if menu_open { 4.0 } else { -4.0 };
    ui.painter().add(Shape::line(vec![tip + vec2(-4.0, dy), tip, tip + vec2(4.0, dy)], Stroke::new(1.5, color)));
    // The server's mark (verified, partnered, boost level) before the name, with its tooltip.
    let guild = cx.state.guild(guild_id);
    let mark = guild.and_then(|g| icons::guild_mark(&g.features, g.premium_tier).map(|m| (m, mark_tip(m, g.premium_subscription_count))));
    let left = if mark.is_some() { 30.0 } else { 8.0 };
    if let Some(((icon, _), tip)) = &mark {
        let r = Rect::from_center_size(pos2(pill.left() + 16.0, pill.center().y), Vec2::splat(16.0));
        let bg = if menu_open || resp.hovered() { row_fills(ui, &c).1 } else { c.sidebar.to_color32() };
        icons::paint(ui.painter(), *icon, r, color, bg);
        ui.interact(r, ui.make_persistent_id(("guild_header_mark", guild_id)), Sense::hover()).on_hover_text(tip);
    }
    // Place names are set wide on glass.
    let font = if crate::theme::is_rustcord() { egui::FontId::new(cx.theme.font.size + 1.0, crate::theme::place_family()) } else { bold(cx.theme.font.size + 1.0) };
    let g = one_line(ui, title.as_str(), font, color, pill.width() - 32.0 - left);
    ui.painter().galley(pos2(pill.left() + left, pill.center().y - g.size().y / 2.0), g, color);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, menu_open, &title));
    let set = if resp.secondary_clicked() || demo_menu() { Some(egui::SetOpenCommand::Bool(true)) } else { resp.clicked().then_some(egui::SetOpenCommand::Toggle) };
    egui::Popup::menu(&resp).open_memory(set).gap(4.0).show(|ui| crate::ui::sidebar::dark_menu(ui, cx, |ui, cx| header_menu(ui, cx, guild_id)));
    if let Some(ch) = invite {
        let r = Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), Vec2::splat(32.0));
        let pal = Pal::new(cx.theme);
        let clicked = ui.scope_builder(UiBuilder::new().max_rect(r), |ui| invite_icon_button(ui, &pal)).inner.clicked();
        if clicked {
            open(cx, Modal::Invite { guild_id, channel_id: ch });
        }
    }
}

/// Tooltip of a server mark: its label, a boost level with the count ("Boost level 2, 9 boosts").
pub(in crate::ui) fn mark_tip((icon, label): (Icon, &str), boosts: u32) -> String {
    match boosts {
        0 => label.to_owned(),
        _ if matches!(icon, Icon::Verified | Icon::Partnered) => label.to_owned(),
        1 => format!("{label}, 1 boost"),
        n => format!("{label}, {n} boosts"),
    }
}

/// Test hook `RUSTCORD_OPEN=server-menu`: the header dropdown starts open (with
/// `RUSTCORD_POINTER` on a row, its submenu too). True once.
fn demo_menu() -> bool {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    !DONE.load(std::sync::atomic::Ordering::Relaxed)
        && !DONE.swap(true, std::sync::atomic::Ordering::Relaxed)
        && std::env::var("RUSTCORD_OPEN").is_ok_and(|v| v.split(',').any(|s| s.trim() == "server-menu"))
}

/// 32 px "Invite People" button: a person with a plus.
fn invite_icon_button(ui: &mut egui::Ui, pal: &Pal) -> egui::Response {
    vector_button(ui, pal, Icon::PersonAdd, "Invite people", 32.0, false, pal.text)
}

/// 28 px "More" button.
pub(in crate::ui) fn more_button(ui: &mut egui::Ui, pal: &Pal) -> egui::Response {
    vector_button(ui, pal, Icon::More, "More", 28.0, false, pal.text)
}

/// The header dropdown (§4.2 order): Invite People, Server Settings, Create Channel / Category, Create Event |
/// Notification Settings ▸ (with Mute Server ▸), Privacy Settings | Edit Per-server Profile,
/// Hide Muted Channels | Leave Server | Copy Server ID. Mark As Read is the server icon's.
fn header_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    menu_setup(ui);
    // Invite people in `text`: menu items never carry the accent (docs/DESIGN.md §2.3).
    let text = cx.theme.colors.text.to_color32();
    invite_item(ui, cx, guild_id, text);
    settings_item(ui, cx, guild_id, text);
    create_items(ui, cx, guild_id, text);
    // The header's server is the open one, where the event form shows.
    if crate::backend::can_create_events(cx.state, guild_id).is_ok() && menu_item(ui, "Create event", MenuIcon::Icon(Icon::Plus), text) {
        crate::ui::sidebar::create_event(ui.ctx(), guild_id);
    }
    app_directory::menu_entry(ui, cx, guild_id, text);
    ui.separator();
    notification_menu(ui, cx, guild_id, None, true);
    sounds_item(ui, cx, guild_id);
    privacy_item(ui, cx, guild_id, text);
    linked_roles::menu_entry(ui, cx, guild_id, text);
    ui.separator();
    server_profile_item(ui, cx, guild_id, text);
    hide_muted_item(ui, cx, guild_id, text);
    crate::plugins::menus::guild_items(ui, cx, guild_id, &mut |ui, label, glyph| menu_item(ui, label, MenuIcon::Glyph(glyph), text));
    leave_item(ui, cx, guild_id);
    // Settings > Advanced > Developer Mode.
    let dev = cx.state.account.settings.developer_mode();
    if dev {
        ui.separator();
    }
    if dev && menu_item(ui, "Copy server ID", MenuIcon::Icon(Icon::IdCard), text) {
        ui.ctx().copy_text(guild_id.0.to_string());
    }
}
