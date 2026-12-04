use super::*;

mod favorites;

/// DM rows under a "Direct messages" header, filtered by the header field; closed DMs are
/// left out until a new message arrives in them.
pub(super) fn dm_list(ui: &mut egui::Ui, cx: &mut UiCx<'_>, area: egui::ScrollArea) -> Option<egui::containers::scroll_area::ScrollAreaOutput<()>> {
    // Opening a closed DM (notification, quick restore of the last channel) lists it again.
    if let Some(open) = cx.state.selected_channel {
        cx.view.hidden_dms.remove(&open);
    }
    let query = cx.view.dm_filter.trim().to_lowercase();
    if crate::plugins::sidebar::adopt_plugin_pins(&mut cx.settings.pinned_dms) {
        let _ = cx.settings.save();
    }
    crate::plugins::sidebar::sync_pins(&cx.settings.pinned_dms);
    let favs = favorites::listed(cx, &query);
    let (mut ids, _) = listed_dms(cx.state, cx.view);
    // A favourite DM is listed once, under Favorites.
    ids.retain(|id| !cx.settings.favorites.contains(id));
    let pins = ids.iter().take_while(|id| cx.settings.pinned_dms.contains(id)).count();
    let (requests, spam) = cx.state.request_counts();
    // The "Message requests" row, while there are any or its page is open.
    let req = usize::from(requests + spam > 0 || cx.view.requests_ui.open);
    // The "Unreads" row, while there is something to catch up on or its page is open.
    let unreads = cx.view.unreads_ui.open || super::super::unreads::count(cx.state) > 0;
    let plate_id = egui::Id::unique(("rc_plate", 0u64));
    if ids.is_empty() && favs.is_empty() {
        let mut plate = Plate::new(ui, plate_id, crate::theme::row_h(DM_ROW_H), ui.max_rect().top());
        friends_row(ui, cx, Home::Friends, &mut plate);
        friends_row(ui, cx, Home::Quests, &mut plate);
        if unreads {
            friends_row(ui, cx, Home::Unreads, &mut plate);
        }
        if req == 1 {
            friends_row(ui, cx, Home::Requests, &mut plate);
        }
        plate.finish(ui, cx);
        dm_header(ui, cx, Head::Dms);
        empty_state(ui, cx, 24.0, if query.is_empty() { "No direct messages yet. Start one from your friends list." } else { "No conversations match that name." });
        return None;
    }
    // Rows are uniform (Friends, Quests, [Unreads], [Message requests], ["Favorites", the favourites],
    // ["Pinned", the pinned DMs], "Direct messages", the rest): only the visible ones are laid out.
    let mut rows = vec![Row::Home(Home::Friends), Row::Home(Home::Quests)];
    if unreads {
        rows.push(Row::Home(Home::Unreads));
    }
    if req == 1 {
        rows.push(Row::Home(Home::Requests));
    }
    if !favs.is_empty() {
        rows.push(Row::Head(Head::Favorites));
        rows.extend(favs.iter().map(|id| Row::Fav(*id)));
    }
    if pins > 0 {
        rows.push(Row::Head(Head::Pinned));
        rows.extend(ids[..pins].iter().map(|id| Row::Dm(*id)));
    }
    rows.push(Row::Head(Head::Dms));
    rows.extend(ids[pins..].iter().map(|id| Row::Dm(*id)));
    Some(area.show_rows(ui, crate::theme::row_h(DM_ROW_H), rows.len(), |ui, range| {
        // The closure's ui starts at the first visible row: the content's top is above it.
        let origin = ui.max_rect().top() - range.start as f32 * (crate::theme::row_h(DM_ROW_H) + ui.spacing().item_spacing.y);
        let mut plate = Plate::new(ui, plate_id, crate::theme::row_h(DM_ROW_H), origin);
        for row in &rows[range] {
            match *row {
                Row::Home(h) => friends_row(ui, cx, h, &mut plate),
                Row::Head(h) => dm_header(ui, cx, h),
                Row::Dm(id) => dm_row(ui, cx, id, &mut plate),
                Row::Fav(id) if cx.state.channels.get(&id).is_some_and(|c| c.guild_id.is_some()) => favorites::channel_row(ui, cx, id, &mut plate),
                Row::Fav(id) => dm_row(ui, cx, id, &mut plate),
            }
        }
        plate.finish(ui, cx);
    }))
}

/// One row of the DM list.
#[derive(Clone, Copy)]
enum Row {
    Home(Home),
    Head(Head),
    Dm(Id),
    Fav(Id),
}

/// The list's section headers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Head {
    Favorites,
    Pinned,
    Dms,
}

/// The DM ids as the list shows them (not closed, matching the filter, the pinned ones on
/// top) and how many are pinned.
pub(in crate::ui) fn listed_dms(s: &AppState, view: &ViewState) -> (Vec<Id>, usize) {
    let query = view.dm_filter.trim().to_lowercase();
    let mut ids: Vec<Id> = s
        .dm_order
        .iter()
        .copied()
        .filter(|&id| dm_listed(s, &view.hidden_dms, id) && !s.is_message_request(id))
        .filter(|&id| query.is_empty() || s.channel_name(id).to_lowercase().contains(&query))
        .collect();
    let pins = crate::plugins::sidebar::pins_first(&mut ids);
    (ids, pins)
}

/// The DM list's entries above the conversations.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Home {
    Friends,
    Quests,
    /// Every unread channel as one page (unreads.rs); the number of channels as the badge.
    Unreads,
    Requests,
}

/// "Friends" on top of the DM list: opens the Friends page (friends.rs); pending requests as a
/// badge. "Quests" (quests.rs, rewards to claim as the badge), "Unreads" (unreads.rs) and "Message requests"
/// (requests.rs, pending requests as the badge) sit under it.
fn friends_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, home: Home, plate: &mut Plate) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(DM_ROW_H)), Sense::hover());
    let bg_slot = ui.painter().add(Shape::Noop);
    let id = match home {
        Home::Friends => "friends_row",
        Home::Quests => "quests_row",
        Home::Unreads => "unreads_row",
        Home::Requests => "requests_row",
    };
    let resp = ui.interact(row, ui.make_persistent_id(id), Sense::click());
    let (quests, requests, unreads) = (cx.view.quests_ui.open, cx.view.requests_ui.open, cx.view.unreads_ui.open);
    let selected = match home {
        Home::Friends => super::super::friends::is_open(cx.state) && !quests && !requests && !unreads,
        Home::Quests => super::super::friends::is_open(cx.state) && quests,
        Home::Unreads => unreads && !quests && !requests,
        Home::Requests => requests && !quests,
    };
    if selected {
        plate.select(row);
    }
    let fill = row_chrome(ui, cx, bg_slot, row, resp.id, resp.hovered(), false, plate);
    let c = &cx.theme.colors;
    let color = row_text_color(c, false, selected || resp.hovered());
    let size = cx.theme.font.size;
    let icon = Rect::from_center_size(pos2(row.left() + ROW_INSET + 24.0, row.center().y), Vec2::splat(24.0));
    let (glyph, label) = match home {
        Home::Friends => (Icon::Members, "Friends"),
        Home::Quests => (Icon::Quest, "Quests"),
        Home::Unreads => (Icon::Inbox, "Unreads"),
        Home::Requests => (Icon::Envelope, "Message requests"),
    };
    icons::paint(ui.painter(), glyph, icon, color, fill);
    let mut right = row.right() - ROW_INSET - 8.0;
    let pending = match home {
        Home::Friends => cx.state.pending_count(),
        Home::Quests => cx.state.quests.claimable(),
        Home::Unreads => super::super::unreads::count(cx.state),
        Home::Requests => cx.state.request_counts().0,
    } as u32;
    if pending > 0 {
        right -= badge(ui, c, pos2(right, row.center().y), pending, None) + 8.0;
    }
    let left = row.left() + ROW_INSET + 52.0;
    let g = one_line(ui, label, FontId::proportional(size), color, right - left);
    ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, color);
    if resp.has_focus() {
        // The list's first row (the list clips above it): the ring traces the row's fill, inside it.
        let pal = Pal::new(cx.theme);
        super::super::messages::focus_ring(ui, &pal, row.shrink2(vec2(ROW_INSET + 4.0, 4.0)), (f32::from(pal.radius) - 4.0).max(0.0));
    }
    let name = if matches!(home, Home::Requests | Home::Unreads) && pending > 0 { format!("{label}, {pending}") } else { label.to_owned() };
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &name));
    if resp.clicked() {
        if home == Home::Requests {
            super::super::requests::open(cx);
        } else if home == Home::Unreads {
            super::super::unreads::open(cx);
        } else {
            super::super::friends::open(cx.state);
            cx.view.quests_ui.open = home == Home::Quests;
            cx.view.requests_ui.open = false;
            cx.view.unreads_ui.open = false;
            cx.view.settings_open = false;
        }
    }
}

/// Whether a DM is listed: never closed here, or a message arrived after it was closed.
pub(super) fn dm_listed(state: &AppState, hidden: &HashMap<Id, Option<Id>>, id: Id) -> bool {
    hidden.get(&id).is_none_or(|&closed_at| state.channels.get(&id).and_then(|c| c.last_message_id) > closed_at)
}

/// "Direct messages" with a "+" (Create DM: the group picker in friends.rs); PinDMs' "Pinned"
/// above the pinned DMs in the same style, without the "+".
fn dm_header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, head: Head) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(DM_ROW_H)), Sense::hover());
    let color = cx.theme.colors.text_muted.to_color32();
    let title = match head {
        Head::Favorites => "Favorites",
        Head::Pinned => "Pinned",
        Head::Dms => "Direct messages",
    };
    let g = one_line(ui, title, super::super::semibold(cx.theme.font.size - 2.0), color, row.width() - 2.0 * PAD - 24.0);
    let text_y = row.bottom() - g.size().y - 6.0;
    let center_y = text_y + g.size().y / 2.0;
    ui.painter().galley(pos2(row.left() + PAD + 2.0, text_y), g, color);
    if head != Head::Dms {
        return;
    }
    let pal = Pal::new(cx.theme);
    let r = Rect::from_center_size(pos2(row.right() - PAD - 4.0, center_y), Vec2::splat(24.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
    if icon_button(&mut child, &pal, "+", "Create DM", 24.0, false, pal.text).clicked() {
        super::super::friends::open_group_dm(cx);
    }
}

/// A DM's picture in `rect`: the other user's avatar, or a group DM's icon (or its initial).
/// Returns the other user's presence (1:1 DMs).
pub(in crate::ui) fn dm_avatar_at(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, rect: Rect) -> Option<Presence> {
    let ch = cx.state.channels.get(&id)?;
    let group = ch.kind == ct::GROUP_DM;
    let first = ch.recipient_ids.first().and_then(|u| cx.state.users.get(u));
    let (url, who) = match (group, first) {
        (true, _) => (ch.icon.as_deref().map(|h| cdn::group_dm_icon_url(id, h, 64)), (id, cx.state.channel_name(id))),
        (false, Some(u)) => (Some(super::super::images::user_avatar_url(None, u, None, 64, false)), (u.id, u.display_name().to_owned())),
        (false, None) => (None, (id, cx.state.channel_name(id))),
    };
    let presence = ch.recipient_ids.first().filter(|_| !group).map(|&u| user_presence(cx.state, u));
    let dark = ui.visuals().dark_mode;
    match &url {
        Some(url) => user_avatar_at(ui, cx.images, url, rect, false, 1.0, (who.0, &who.1)),
        None => paint_initial(ui.painter(), rect, rect.width() / 2.0, who.0.0, &who.1, dark),
    }
    // Placeholders under 20 px are bare dots; the 16 px title-bar icon still shows the letter.
    let px = (rect.width() * ui.ctx().pixels_per_point()).ceil() as u32;
    if rect.height() < 20.0 && url.is_none_or(|u| cx.images.get(ui.ctx(), &u, px, false).is_none()) {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial(&who.1), bold(9.0), initial_colors(who.0.0, dark).1);
    }
    presence
}

/// Paints `name` (in `color`) at x `left_center.x`, centred on its y; with a status line (the
/// meta role, muted, lifted to 4.5:1 on `bg`, the opaque colour under it) under it, the pair is
/// centred instead. `max_w` bounds the status line.
/// Returns the name's rect (guild tag chips go after it) and the right end of the text.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn name_and_status(ui: &egui::Ui, cx: &mut UiCx<'_>, name: Arc<egui::Galley>, color: Color32, bg: Color32, status: Option<&StatusText>, left_center: egui::Pos2, max_w: f32) -> (Rect, f32) {
    let (x, cy) = (left_center.x, left_center.y);
    let Some(st) = status else {
        let at = Rect::from_min_size(pos2(x, cy - name.size().y / 2.0), name.size());
        ui.painter().galley(at.min, name, color);
        return (at, at.right());
    };
    let font = FontId::proportional(cx.theme.font.size - 3.0);
    let sub_h = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let (name_h, muted) = (name.size().y, crate::theme::readable_on(cx.theme.colors.text_muted.to_color32(), bg));
    let top = cy - (name_h + sub_h) / 2.0;
    let at = Rect::from_min_size(pos2(x, top), name.size());
    ui.painter().galley(at.min, name, color);
    let sub = paint_status_text(ui, cx.images, pos2(x, top + name_h), st, egui::TextFormat::simple(font, muted), 16.0, max_w, 1);
    (at, at.right().max(sub.right()))
}

fn dm_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, list: &mut Plate) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(DM_ROW_H)), Sense::hover());
    let Some(ch) = cx.state.channels.get(&id) else { return };
    let group = ch.kind == ct::GROUP_DM;
    let name = cx.state.channel_name(id);
    let members = ch.recipient_ids.len() + 1;
    let other = ch.recipient_ids.first().copied().filter(|_| !group);
    let selected = cx.state.selected_channel == Some(id);
    let muted = cx.state.is_channel_muted(id);
    let unread = !muted && !selected && cx.state.is_unread(id);
    let mentions = cx.state.mention_count(id);

    let bg_slot = ui.painter().add(Shape::Noop);
    let wash_slot = ui.painter().add(Shape::Noop);
    // Also while the pointer is on the close button (a widget on top of the row).
    let hot = ui.rect_contains_pointer(row);
    // 1:1 DMs: the other user's cosmetics (ui/cosmetics.rs), the nameplate under the row.
    let peer = other.and_then(|u| cx.state.users.get(&u));
    let (fx, tag) = peer.map(|u| (crate::overrides::effective_for(u, None), super::super::cosmetics::guild_tag(u, None).cloned())).unwrap_or_default();
    let fx_anim = super::super::cosmetics::animates(cx, hot);
    // Filled once the text's extent is known (light themes fade the art in after it).
    let plate = ui.painter().add(Shape::Noop);
    let avatar = Rect::from_min_size(pos2(row.left() + ROW_INSET + 8.0, row.center().y - 16.0), Vec2::splat(32.0));
    dm_avatar_at(ui, cx, id, avatar);
    super::super::images::decoration_at(ui, cx.images, avatar, fx.decoration.as_ref(), fx_anim, 1.0);
    // Registered after the avatar widget so the whole row stays clickable.
    let resp = ui.interact(row, ui.make_persistent_id(("dm", id)), Sense::click());
    if selected {
        list.select(row);
    }
    let fill = row_chrome(ui, cx, bg_slot, row, resp.id, hot, unread, list);
    // Selected or hovered: the other person's aura washes in from the left (ui/aura.rs).
    let h = super::super::motion::trail(ui.ctx(), resp.id.with("trail"), hot && !selected);
    let aura = other.filter(|_| selected || h > 0.0).and_then(|u| cx.state.users.get(&u).cloned()).and_then(|u| super::super::aura::of(ui.ctx(), cx, &u, None));

    let c = &cx.theme.colors;
    let size = cx.theme.font.size;
    // The opaque colour under the row's text: the fill with the person's wash blended in.
    let mut ring = fill;
    if let Some(a) = aura {
        let alpha = super::super::aura::alpha(cx.settings.people_colors, cx.theme.tokens().mode) * if selected { 1.0 } else { 0.75 * h };
        let radius = cx.theme.layout.corner_radius as u8;
        ui.painter().set(wash_slot, super::super::aura::row_wash(ui.ctx(), row.shrink2(vec2(ROW_INSET, 0.0)), radius, a, alpha, 0.75));
        ring = ring.blend(a.gamma_multiply(alpha * 0.85));
    }
    if let Some(u) = other {
        user_dot(ui.painter(), avatar, cx.state, u, c, ring);
    }
    let color = row_text_color(c, muted, selected || unread || hot);
    let chip_under = fill;
    let mut right = row.right() - ROW_INSET - 8.0;
    let mut close = false;
    if hot {
        let x_rect = Rect::from_min_max(pos2(right - 20.0, row.center().y - 10.0), pos2(right, row.center().y + 10.0));
        let x = ui.interact(x_rect, ui.make_persistent_id(("dm_close", id)), Sense::click());
        let x_color = if x.hovered() { c.text.to_color32() } else { c.text_muted.to_color32().gamma_multiply(0.8) };
        icons::paint(ui.painter(), Icon::Close, Rect::from_center_size(x_rect.center(), Vec2::splat(16.0)), x_color, chip_under);
        x.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close DM"));
        close = x.on_hover_text("Close DM").clicked();
        right -= 24.0;
    } else if mentions > 0 {
        right -= badge(ui, c, pos2(right, row.center().y), mentions, None) + 8.0;
    }
    // The other user's activity picture (`members::art_slot`); the close button takes its place.
    if let Some(a) = other.filter(|_| !hot).and_then(|u| crate::activity::activity_of(cx.state, u)).map(std::borrow::Cow::into_owned) {
        let art = super::super::members::ART;
        let r = Rect::from_min_size(pos2(right - art, row.center().y - art / 2.0), Vec2::splat(art));
        super::super::members::art_slot(ui, cx, &a, r, chip_under);
        right -= art + 8.0;
    }
    right -= super::super::dm_call::row_mark(ui, cx, id, pos2(right, row.center().y));
    right -= crate::plugins::sidebar::typing_dots(ui, cx.state, id, pos2(right, row.center().y));
    let text_left = avatar.right() + 12.0;
    let font = if unread { bold(size) } else { FontId::proportional(size) };
    let chip_w = tag.as_ref().map_or(0.0, |pg| super::super::cosmetics::tag_chip_width(ui, pg, size) + 4.0);
    let style = fx.name_style.as_ref().filter(|_| !muted);
    // Plain names in Sakura / Jellybean are a little fainter (Discord's boldFontOpacity); an effect replaces that.
    let nfx = if hot { super::super::cosmetics::NameFx::Loop } else if selected { super::super::cosmetics::NameFx::Once } else { super::super::cosmetics::NameFx::Plain };
    let faint = nfx == super::super::cosmetics::NameFx::Plain && matches!(style.and_then(|s| s.font_id), Some(3 | 4));
    let title = super::super::cosmetics::name_galley(ui, name.as_str(), font, style, if faint { color.gamma_multiply(0.9) } else { color }, right - text_left - chip_w);
    let title = super::super::cosmetics::styled(ui, title, style, nfx);
    // Group: its size; 1:1: the other user's custom status or activity.
    let sub = if group { Some((None, format!("{members} members"))) } else { other.and_then(|u| user_status_text(cx.state, u)) };
    let (name_rect, text_end) = name_and_status(ui, cx, title, color, ring, sub.as_ref(), pos2(text_left, row.center().y), right - text_left);
    if let Some(np) = &fx.nameplate {
        let (radius, plate_rect, end) = (cx.theme.layout.corner_radius.round() as u8, row.shrink2(vec2(ROW_INSET, 0.0)), text_end.max(name_rect.right() + chip_w));
        let shape = super::super::cosmetics::nameplate(ui, cx.images, plate_rect, np, fx_anim, muted, radius, end);
        // A scrim keeps the name and status line off the plate: the art's bright spots (dark
        // themes), the palette tint under coloured names (light themes).
        let scrim = (!muted).then(|| super::super::cosmetics::plate_scrim(plate_rect, radius, chip_under, end, crate::theme::is_high_contrast(&cx.theme.colors)));
        ui.painter().set(plate, Shape::Vec(std::iter::once(shape).chain(scrim).collect()));
    }
    if let Some(pg) = &tag {
        let at = pos2(name_rect.right() + 4.0, name_rect.center().y);
        match fx.nameplate {
            // Opaque over the nameplate art.
            Some(_) => super::super::cosmetics::tag_chip_on(ui, cx.images, pg, at, size, color, chip_under),
            None => super::super::cosmetics::tag_chip(ui, cx.images, pg, at, size, color),
        };
    }

    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &name));
    resp.context_menu(|ui| super::dark::menu(ui, cx, |ui, cx| dm_menu(ui, cx, id, pos2(row.right() + 8.0, row.top()))));
    if close {
        close_dm(cx, id);
    } else if resp.clicked() {
        cx.state.select_channel(id);
        cx.view.settings_open = false;
    } else if resp.middle_clicked() {
        super::super::tabs::open(ui.ctx(), cx, id);
    }
}

/// Closes a DM here only: it comes back with its next message.
fn close_dm(cx: &mut UiCx<'_>, id: Id) {
    let last = cx.state.channels.get(&id).and_then(|c| c.last_message_id);
    cx.view.hidden_dms.insert(id, last);
    if cx.state.selected_channel == Some(id) {
        cx.state.selected_channel = None;
        cx.state.dirty = true;
    }
}

/// DM menu: mark read, the other user's profile, close (1:1 DMs), and their id (a group's
/// channel id).
pub(super) fn dm_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, anchor: egui::Pos2) {
    menu_setup(ui);
    let text = cx.theme.colors.text.to_color32();
    let user = cx.state.channels.get(&id).filter(|c| c.kind == ct::DM).and_then(|c| c.recipient_ids.first().copied());
    if ui.add_enabled_ui(cx.state.is_unread(id), |ui| menu_item(ui, "Mark as read", MenuIcon::Glyph("✔"), text)).inner {
        mark_read(cx, [id]);
    }
    ui.separator();
    super::super::tabs::menu_items(ui, cx, id);
    if let Some(u) = user
        && menu_item(ui, "Profile", MenuIcon::Glyph("👤"), text)
    {
        cx.view.open_profile(u, None, anchor);
    }
    // Groups have Leave Group instead (friends.rs): one way out each.
    if user.is_some() && menu_item(ui, "Close DM", MenuIcon::Glyph("✖"), text) {
        close_dm(cx, id);
    }
    // A favourite DM sits under Favorites, not Pinned: pinning it would show nothing.
    if !cx.settings.favorites.contains(&id) {
        crate::plugins::sidebar::pin_item(ui, cx, id, &mut |ui, label, glyph| menu_item(ui, label, MenuIcon::Glyph(glyph), text));
    }
    server_menu::favorite_item(ui, cx, id);
    server_menu::sounds_item(ui, cx, id);
    server_menu::dm_mute_items(ui, cx, id);
    super::super::friends::dm_menu_items(ui, cx, id);
    let dev = cx.state.account.settings.developer_mode();
    if dev {
        ui.separator();
    }
    let (label, copy) = match user {
        Some(u) => ("Copy user ID", u),
        None => ("Copy channel ID", id),
    };
    if dev && menu_item(ui, label, MenuIcon::Glyph("🆔"), text) {
        ui.ctx().copy_text(copy.0.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_dms_return_with_new_messages() {
        let mut s = AppState::default();
        let dm = crate::model::Channel { id: Id(5), kind: ct::DM, last_message_id: Some(Id(10)), ..Default::default() };
        s.channels.insert(dm.id, dm);
        let mut hidden = HashMap::new();
        assert!(dm_listed(&s, &hidden, Id(5)));
        hidden.insert(Id(5), Some(Id(10)));
        assert!(!dm_listed(&s, &hidden, Id(5)));
        s.channels.get_mut(&Id(5)).unwrap().last_message_id = Some(Id(11));
        assert!(dm_listed(&s, &hidden, Id(5)));
    }
}
