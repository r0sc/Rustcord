//! Server-bar extras: the DMs with unread messages under Home, the server tooltip's voice list.

use super::*;

/// The Discover tile under "Add a server": opens the Discover window (discover.rs).
pub(super) fn discover_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    crate::ui::discover::close_on_escape(ui.ctx(), cx);
    if super::utility_tile(ui, cx, "discover", Icon::Globe, "Discover") {
        crate::ui::discover::open(ui.ctx(), cx);
    }
}

/// DMs that want attention, newest first, with the count their badge shows (the mentions; a
/// DM that is only unread counts 1, as Home's own badge does). Not message requests, not DMs
/// closed in the list that nothing has written to since, not the muted ones without a mention.
pub(super) fn unread_dms(s: &AppState, hidden: &HashMap<Id, Option<Id>>) -> Vec<(Id, u32)> {
    s.dm_order
        .iter()
        .copied()
        .filter(|&id| !s.is_message_request(id) && dms::dm_listed(s, hidden, id))
        .filter_map(|id| {
            let mentions = s.mention_count(id);
            (mentions > 0 || (s.is_unread(id) && !s.is_channel_muted(id))).then_some((id, mentions.max(1)))
        })
        .collect()
}

/// One avatar tile per unread DM under Home. A click opens it; the menu is the DM list's.
pub(super) fn unread_dm_tiles(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let c = cx.theme.colors.clone();
    for (id, count) in unread_dms(cx.state, &cx.view.hidden_dms) {
        let selected = cx.state.selected_channel == Some(id);
        // The avatar goes first: its own click widget must sit under the slot's, which takes the input.
        let at = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ICON));
        dms::dm_avatar_at(ui, cx, id, capsule::slot_rects(at).1);
        let (row, icon, resp, _, h, _) = icon_slot(ui, ("rc_dm_tile", id), (selected, true));
        let pop = ping(ui.ctx(), resp.id, count, false, &cx.state.conn);
        decorate(ui, &c, (row, icon, &resp), (h, CornerRadius::same(capsule::tile_px() as u8 / 2)), (count, pop));
        let name = cx.state.channel_name(id);
        capsule::label(ui, cx.theme, (row, icon), &name, true, count);
        let label = if count == 1 { format!("{name}, 1 unread message") } else { format!("{name}, {count} unread messages") };
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
        side_tooltip(&resp, &name, None);
        if resp.clicked() {
            cx.state.select_channel(id);
            cx.view.settings_open = false;
        }
        resp.context_menu(|ui| super::dark::menu(ui, cx, |ui, cx| dms::dm_menu(ui, cx, id, pos2(row.right() + 8.0, row.top()))));
    }
}

/// A server's voice channels with people in them, in channel order: (channel, name, kind, people
/// sorted by id). Threads and stage-less rows aside, this is what the server tooltip lists.
pub(super) fn voice_activity(s: &AppState, guild_id: Id) -> Vec<(Id, String, u8, Vec<Id>)> {
    let mut busy: Vec<_> = s
        .voice_states
        .iter()
        .filter_map(|(ch, users)| {
            let c = s.channels.get(ch).filter(|c| c.guild_id == Some(guild_id))?;
            let mut people: Vec<Id> = users.keys().copied().collect();
            people.sort_unstable();
            Some((c.position, *ch, c.name.clone().unwrap_or_default(), c.kind, people))
        })
        .collect();
    busy.sort_by_key(|b| (b.0, b.1));
    busy.into_iter().map(|(_, id, name, kind, people)| (id, name, kind, people)).collect()
}

/// How many avatars one channel shows in the tooltip before "+n".
const TIP_AVATARS: usize = 7;

/// The voice part of a server's tooltip: each channel in use with its people's avatars.
pub(super) fn voice_list(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let busy = voice_activity(cx.state, guild_id);
    if busy.is_empty() {
        return;
    }
    // The tooltip is a light float on a light theme whatever the rail draws with.
    let muted = ui.visuals().weak_text_color();
    let bg = ui.visuals().window_fill();
    ui.add_space(4.0);
    for (_, name, kind, people) in busy.iter().take(4) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            super::super::messages::vector_icon(ui, icons::channel(*kind, false, false, false).0, 14.0, muted, bg);
            ui.label(egui::RichText::new(name).color(muted));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for &u in people.iter().take(TIP_AVATARS) {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                let user = cx.state.users.get(&u).or(cx.state.me.as_ref().filter(|m| m.id == u));
                let who = user.map_or_else(|| "Unknown user".to_owned(), |x| x.display_name().to_owned());
                match user.map(|x| super::super::images::user_avatar_url(Some(guild_id), x, None, 48, false)) {
                    Some(url) => user_avatar_at(ui, cx.images, &url, rect, false, 1.0, (u, &who)),
                    None => paint_initial(ui.painter(), rect, 10.0, u.0, &who, ui.visuals().dark_mode),
                }
            }
            if people.len() > TIP_AVATARS {
                ui.label(egui::RichText::new(format!("+{}", people.len() - TIP_AVATARS)).color(muted));
            }
        });
    }
    if busy.len() > 4 {
        ui.label(egui::RichText::new(format!("and {} more in voice", busy.len() - 4)).color(muted));
    }
}

/// RUSTCORD_NAV_DEMO=voice-busy: every voice channel of every server holds the cached users
/// (local state only), so a server tile's tooltip lists them.
pub(super) fn demo_voice_busy(state: &mut AppState) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !nav_demo("voice-busy") {
        return;
    }
    ONCE.call_once(|| {
        let users: Vec<Id> = state.users.keys().copied().collect();
        let voice: Vec<(Id, Option<Id>)> = state.channels.values().filter(|c| c.kind == ct::GUILD_VOICE).map(|c| (c.id, c.guild_id)).collect();
        for (ch, guild_id) in voice {
            for &user_id in &users {
                let v = crate::model::VoiceState { guild_id, channel_id: Some(ch), user_id, ..Default::default() };
                state.voice_states.entry(ch).or_default().insert(user_id, v);
            }
        }
    });
}

/// RUSTCORD_NAV_DEMO=dark-sidebar: from the first frame the theme is Lilac with the dark sidebar on (this
/// run only, nothing is saved).
pub(super) fn demo_dark_sidebar(cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !nav_demo("dark-sidebar") {
        return;
    }
    ONCE.call_once(|| {
        *cx.theme = Theme::find("Lilac");
        cx.theme.set_dark_sidebar(true);
        cx.view.theme_dirty = true;
    });
}

/// RUSTCORD_NAV_DEMO=dm-unread: the first three DMs are unread (the second with 3 mentions, the third
/// with 120), local state only.
pub(super) fn demo_dm_unread(state: &mut AppState) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !nav_demo("dm-unread") {
        return;
    }
    ONCE.call_once(|| {
        let read = Id(1_000_000_000_000_000);
        for (id, mentions) in state.dm_order.clone().into_iter().take(3).zip([0, 3, 120]) {
            state.read_states.insert(id, crate::model::ReadState { id, last_message_id: Some(read), mention_count: mentions, ..Default::default() });
            if let Some(c) = state.channels.get_mut(&id) {
                c.last_message_id = Some(Id(read.0 + 1));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, ReadState};

    fn dm(s: &mut AppState, id: u64, last: u64, read: u64, mentions: u32) {
        let ch = Channel { id: Id(id), kind: ct::DM, last_message_id: Some(Id(last)), ..Default::default() };
        s.channels.insert(ch.id, ch);
        s.dm_order.push(Id(id));
        s.read_states.insert(Id(id), ReadState { id: Id(id), last_message_id: Some(Id(read)), mention_count: mentions, ..Default::default() });
    }

    #[test]
    fn unread_dms_list_unread_ones_with_their_count() {
        let mut s = AppState::default();
        dm(&mut s, 1, 10, 10, 0); // read
        dm(&mut s, 2, 12, 10, 0); // unread, no mention
        dm(&mut s, 3, 12, 10, 4); // four mentions
        let mut hidden = HashMap::new();
        assert_eq!(unread_dms(&s, &hidden), vec![(Id(2), 1), (Id(3), 4)]);
        // Closed in the list and nothing newer: not under Home either.
        hidden.insert(Id(2), Some(Id(12)));
        assert_eq!(unread_dms(&s, &hidden), vec![(Id(3), 4)]);
    }

    #[test]
    fn voice_activity_lists_busy_channels_of_that_server_in_order() {
        let mut s = AppState::default();
        let vc = |id, guild, pos| Channel { id: Id(id), kind: ct::GUILD_VOICE, guild_id: Some(Id(guild)), position: pos, name: Some(format!("v{id}")), ..Default::default() };
        for c in [vc(10, 1, 2), vc(11, 1, 1), vc(12, 2, 0), vc(13, 1, 0)] {
            s.channels.insert(c.id, c);
        }
        let put = |s: &mut AppState, ch: u64, user: u64| {
            let v = crate::model::VoiceState { guild_id: Some(Id(1)), channel_id: Some(Id(ch)), user_id: Id(user), ..Default::default() };
            s.voice_states.entry(Id(ch)).or_default().insert(Id(user), v);
        };
        put(&mut s, 10, 7);
        put(&mut s, 10, 5);
        put(&mut s, 11, 6);
        put(&mut s, 12, 9);
        let got = voice_activity(&s, Id(1));
        let ids: Vec<_> = got.iter().map(|g| (g.0, g.3.clone())).collect();
        assert_eq!(ids, vec![(Id(11), vec![Id(6)]), (Id(10), vec![Id(5), Id(7)])], "channel order, people by id, other servers left out");
        assert!(voice_activity(&s, Id(3)).is_empty());
    }
}
