//! Server-bar extras: the DMs with unread messages under Home, the server tooltip's voice list.

use super::*;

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
        let (row, icon, resp, _, h, _) = icon_slot(ui, ("rc_dm_tile", id), (selected, true));
        dms::dm_avatar_at(ui, cx, id, icon);
        let pop = ping(ui.ctx(), resp.id, count, false, &cx.state.conn);
        decorate(ui, &c, (row, icon, &resp), (h, CornerRadius::same(ICON as u8 / 2)), (count, pop));
        let name = cx.state.channel_name(id);
        let label = if count == 1 { format!("{name}, 1 unread message") } else { format!("{name}, {count} unread messages") };
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
        side_tooltip(&resp, &name, None);
        if resp.clicked() {
            cx.state.select_channel(id);
            cx.view.settings_open = false;
        }
        resp.context_menu(|ui| dms::dm_menu(ui, cx, id, pos2(row.right() + 8.0, row.top())));
    }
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
}
