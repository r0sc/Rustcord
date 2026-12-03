//! Moving channels in the list: where a drop or a menu choice puts one (`plan_move`: the
//! `ReorderChannels` entries, in Discord's sort order), the drop spot under the pointer
//! (`target`), the drag itself and the "Move to" menu. One drop or click is one request.

use super::*;
use crate::backend::ChannelPosition;
use crate::ui::server_menu as sm;
use egui::{PopupCloseBehavior, containers::menu::{MenuConfig, SubMenuButton}};

/// What a dragged channel row carries.
#[derive(Debug, Clone, Copy)]
pub(in crate::ui) struct ChannelDrag {
    pub guild_id: Id,
    pub id: Id,
}

/// Where a channel goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum At {
    /// Just above that channel, in its category.
    Before(Id),
    /// Just below that channel.
    After(Id),
    /// First of its kind in a category (`None` = no category).
    Start(Option<Id>),
    /// Last of its kind in a category.
    End(Option<Id>),
}

/// Text-like channels list above voice-like ones whatever their positions (`state.rs`).
fn bucket(kind: u8) -> u8 {
    match kind {
        ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE => 2,
        ct::GUILD_TEXT | ct::GUILD_ANNOUNCEMENT | ct::GUILD_FORUM | ct::GUILD_MEDIA => 0,
        k => k,
    }
}

/// The channels of a category (or of no category) in the order the list shows them.
fn children(s: &AppState, guild_id: Id, parent: Option<Id>) -> Vec<(Id, u8)> {
    let mut list: Vec<_> = (s.channels.values())
        .filter(|c| c.guild_id == Some(guild_id) && c.parent_id == parent && c.kind != ct::GUILD_CATEGORY && !c.is_thread())
        .map(|c| (bucket(c.kind), c.position, c.id))
        .collect();
    list.sort_unstable();
    list.into_iter().map(|(b, _, id)| (id, b)).collect()
}

/// Does `ch` have exactly the overwrites of `parent` (a category it is synced with)?
fn synced_with(s: &AppState, ch: Id, parent: Option<Id>) -> bool {
    let key = |c: &crate::model::Channel| {
        let mut v: Vec<_> = c.permission_overwrites.iter().map(|o| (o.id, o.kind, o.allow, o.deny)).collect();
        v.sort_unstable_by_key(|o| (o.0, o.1));
        v
    };
    match (s.channels.get(&ch), parent.and_then(|p| s.channels.get(&p))) {
        (Some(c), Some(p)) => key(c) == key(p),
        _ => false,
    }
}

/// The `ReorderChannels` entries that put `ch` at `at`: its new category's channels of its kind
/// numbered 0.. in display order (only the ones whose number or category changes), the moved one with
/// its new category when that changed. Text-like channels stay above voice-like ones: a spot in
/// the other kind's run becomes the nearest end of their own. Empty when nothing moves.
pub(in crate::ui) fn plan_move(s: &AppState, ch: Id, at: At) -> Vec<ChannelPosition> {
    let Some(moved) = s.channels.get(&ch) else { return Vec::new() };
    let Some(guild_id) = moved.guild_id else { return Vec::new() };
    let parent = match at {
        At::Before(c) | At::After(c) => match s.channels.get(&c) {
            Some(c) if c.kind == ct::GUILD_CATEGORY => return Vec::new(),
            Some(c) => c.parent_id,
            None => return Vec::new(),
        },
        At::Start(p) | At::End(p) => p,
    };
    if matches!(at, At::Before(c) | At::After(c) if c == ch) {
        return Vec::new();
    }
    let mine = bucket(moved.kind);
    let mut list = children(s, guild_id, parent);
    list.retain(|(id, _)| *id != ch);
    // The run of my kind: [lo, hi] are the slots a drop may take.
    let lo = list.iter().position(|(_, b)| *b >= mine).unwrap_or(list.len());
    let hi = list.iter().position(|(_, b)| *b > mine).unwrap_or(list.len());
    let index = match at {
        At::Before(c) => list.iter().position(|(id, _)| *id == c).unwrap_or(hi),
        At::After(c) => list.iter().position(|(id, _)| *id == c).map_or(hi, |i| i + 1),
        At::Start(_) => lo,
        At::End(_) => hi,
    };
    list.insert(index.clamp(lo, hi), (ch, mine));
    let regrouped = moved.parent_id != parent;
    // Only the run of my kind is numbered (0.. in display order): the other kind sorts apart.
    list.iter()
        .filter(|(_, b)| *b == mine)
        .enumerate()
        .filter_map(|(n, (id, _))| {
            let old = s.channels.get(id)?;
            let own_move = *id == ch && regrouped;
            // A channel synced with its old category stays synced (with the new one).
            let lock = own_move && synced_with(s, ch, moved.parent_id);
            (old.position != n as i32 || own_move).then_some(ChannelPosition { id: *id, position: n as i32, parent_id: own_move.then_some(parent), lock_permissions: lock })
        })
        .collect()
}

/// Where a lifted channel goes one step up or down: before / after its neighbour of its kind in
/// its category, or past the end into the neighbouring category with channels (the list's order,
/// uncategorized channels first). None at the ends of the list.
pub(in crate::ui) fn step(s: &AppState, ch: Id, up: bool) -> Option<At> {
    let c = s.channels.get(&ch)?;
    let guild_id = c.guild_id?;
    let mine = bucket(c.kind);
    let run: Vec<Id> = children(s, guild_id, c.parent_id).into_iter().filter(|(_, b)| *b == mine).map(|(id, _)| id).collect();
    let k = run.iter().position(|id| *id == ch)?;
    if up && k > 0 {
        return Some(At::Before(run[k - 1]));
    }
    if !up && k + 1 < run.len() {
        return Some(At::After(run[k + 1]));
    }
    // Next container: no category first, then the categories the list shows.
    let mut cats: Vec<(i32, Id)> = s.channels.values().filter(|c| c.guild_id == Some(guild_id) && c.kind == ct::GUILD_CATEGORY).map(|c| (c.position, c.id)).collect();
    cats.sort_unstable();
    let filled = cats.into_iter().map(|(_, id)| Some(id)).filter(|p| !children(s, guild_id, *p).is_empty());
    let order: Vec<Option<Id>> = std::iter::once(None).chain(filled).collect();
    let here = order.iter().position(|p| *p == c.parent_id).unwrap_or(0);
    if up { here.checked_sub(1).map(|i| At::End(order[i])) } else { order.get(here + 1).map(|p| At::Start(*p)) }
}

/// Every channel's place now: for `restore` and `diff`.
pub(in crate::ui) fn snapshot(s: &AppState, guild_id: Id) -> Vec<(Id, i32, Option<Id>)> {
    s.channels.values().filter(|c| c.guild_id == Some(guild_id)).map(|c| (c.id, c.position, c.parent_id)).collect()
}

/// Puts the channels back where `snapshot` found them.
pub(in crate::ui) fn restore(s: &mut AppState, was: &[(Id, i32, Option<Id>)]) {
    for (id, position, parent) in was {
        if let Some(c) = s.channels.get_mut(id) {
            (c.position, c.parent_id) = (*position, *parent);
        }
    }
    s.dirty = true;
}

/// The `ReorderChannels` entries for what changed since `was`: the new numbers, and the new
/// category of those that changed it.
pub(in crate::ui) fn diff(s: &AppState, was: &[(Id, i32, Option<Id>)]) -> Vec<ChannelPosition> {
    let mut out: Vec<_> = (was.iter())
        .filter_map(|(id, position, parent)| {
            let now = s.channels.get(id)?;
            ((now.position, now.parent_id) != (*position, *parent)).then_some(ChannelPosition {
                id: *id,
                position: now.position,
                parent_id: (now.parent_id != *parent).then_some(now.parent_id),
                lock_permissions: now.parent_id != *parent && synced_with(s, *id, *parent),
            })
        })
        .collect();
    out.sort_by_key(|p| p.id);
    out
}

/// Shows a move at once (the gateway's channel updates confirm it, or an error says it failed).
pub(in crate::ui) fn apply(s: &mut AppState, positions: &[ChannelPosition]) {
    for p in positions {
        if let Some(c) = s.channels.get_mut(&p.id) {
            c.position = p.position;
            if let Some(parent) = p.parent_id {
                c.parent_id = parent;
            }
        }
    }
    s.dirty = true;
}

/// Plans, shows and sends one move; false when nothing moves or it is not allowed.
pub(in crate::ui) fn do_move(cx: &mut UiCx<'_>, ctx: &egui::Context, ch: Id, at: At) -> bool {
    let Some(guild_id) = cx.state.channels.get(&ch).and_then(|c| c.guild_id) else { return false };
    let positions = plan_move(cx.state, ch, at);
    let cmd = AccountCommand::ReorderChannels { guild_id, positions };
    let AccountCommand::ReorderChannels { positions, .. } = &cmd else { return false };
    if positions.is_empty() || cx.state.account_check(&cmd).is_err() {
        return false;
    }
    let was = snapshot(cx.state, guild_id);
    apply(cx.state, positions);
    send(cx, ctx, cmd, was);
    true
}

fn was_key(guild_id: Id) -> egui::Id {
    egui::Id::NULL.with(("rc_move_was", guild_id))
}

/// Sends a move the list already shows and keeps the old places: `settle` puts them back when
/// Discord says no. Two moves in flight share the older snapshot's slot (the newer wins).
pub(in crate::ui) fn send(cx: &mut UiCx<'_>, ctx: &egui::Context, cmd: AccountCommand, was: Vec<(Id, i32, Option<Id>)>) {
    if let AccountCommand::ReorderChannels { guild_id, .. } = &cmd {
        cx.state.account.ops.insert(cmd.op(), crate::state::account::OpState::Pending);
        ctx.data_mut(|d| d.insert_temp(was_key(*guild_id), was));
    }
    cx.cmd.send(Command::Account(cmd));
}

/// Every frame the list draws: a move that failed is undone and says why; one that went
/// through forgets its snapshot.
pub(super) fn settle(cx: &mut UiCx<'_>, ctx: &egui::Context, guild_id: Id) {
    let key = was_key(guild_id);
    let was = ctx.data_mut(|d| d.get_temp::<Vec<(Id, i32, Option<Id>)>>(key));
    if let Some(Some(e)) = settle_op(cx.state, guild_id, was.as_deref()) {
        cx.view.toast(e, true);
    }
    if was.is_some() && !matches!(cx.state.account.ops.get(&move_op(guild_id)), Some(crate::state::account::OpState::Pending)) {
        ctx.data_mut(|d| d.remove_temp::<Vec<(Id, i32, Option<Id>)>>(key));
    }
}

fn move_op(guild_id: Id) -> crate::backend::AccountOp {
    AccountCommand::ReorderChannels { guild_id, positions: Vec::new() }.op()
}

/// The state side of `settle`: `Some(Some(error))` when the move failed (the places are put back
/// from `was`), `Some(None)` when it went through, `None` while it is out.
fn settle_op(s: &mut AppState, guild_id: Id, was: Option<&[(Id, i32, Option<Id>)]>) -> Option<Option<String>> {
    use crate::state::account::OpState;
    let op = move_op(guild_id);
    let out = match s.account.ops.get(&op)? {
        OpState::Failed(e) => {
            let e = e.clone();
            if let Some(was) = was {
                restore(s, was);
            }
            Some(e)
        }
        OpState::Done(_) => None,
        OpState::Pending => return None,
    };
    s.account.ops.remove(&op);
    Some(out)
}

/// May I move this server's channels?
pub(in crate::ui) fn can_reorder(s: &AppState, guild_id: Id) -> bool {
    s.account_check(&AccountCommand::ReorderChannels { guild_id, positions: Vec::new() }).is_ok()
}

/// One row of the list as the drop spot sees it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slot {
    pub id: Id,
    pub top: f32,
    pub category: bool,
}

/// Height of a slot: a category header is 24 px, a channel `ROW_H`.
fn slot_h(s: &Slot) -> f32 {
    if s.category { 24.0 } else { crate::theme::row_h(ROW_H) }
}

/// The spot under the pointer at `y` and the y of its marker line: on a category's header the
/// first place in it; on a channel its upper half is before it, the lower half (and the voice
/// people and threads under it) after it. None above the first row.
pub(super) fn target(slots: &[Slot], y: f32) -> Option<(At, f32)> {
    let s = slots.iter().rev().find(|s| s.top <= y)?;
    let bottom = s.top + slot_h(s);
    Some(match (s.category, y < s.top + slot_h(s) / 2.0) {
        (true, _) => (At::Start(Some(s.id)), bottom),
        (false, true) => (At::Before(s.id), s.top),
        (false, false) => (At::After(s.id), bottom),
    })
}

/// The channel being dragged in this server, if any.
pub(super) fn dragging(ctx: &egui::Context, guild_id: Id) -> Option<Id> {
    egui::DragAndDrop::payload::<ChannelDrag>(ctx).filter(|d| d.guild_id == guild_id).map(|d| d.id)
}

/// While a channel is dragged: the marker line at the drop spot, the name at the pointer, the
/// list scrolling when the pointer is near its edge; on release the move (one request).
pub(super) fn drag_pass(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, slots: &[Slot], view: egui::Rangef) {
    let ctx = ui.ctx().clone();
    let Some(ch) = dragging(&ctx, guild_id) else { return };
    let Some(p) = ctx.pointer_latest_pos() else { return };
    let name = cx.state.channel_name(ch);
    sm::voice_drag_ghost(ui, &Pal::new(cx.theme), &name);
    // A drop over the chat, the rail or the user panel is cancelled, as in Discord.
    let inside = ui.max_rect().x_range().contains(p.x) && view.contains(p.y);
    if !inside && ctx.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(&ctx);
        return;
    }
    if let Some((at, y)) = target(slots, p.y).filter(|_| inside) {
        let line = Stroke::new(2.0, cx.theme.colors.text.to_color32());
        ui.painter().hline(ui.max_rect().x_range().shrink(ROW_INSET + 4.0), y, line);
        if ctx.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(&ctx);
            do_move(cx, &ctx, ch, at);
            return;
        }
    }
    // Near the top or bottom edge the list scrolls under the pointer (only while the user drags).
    let edge = 28.0;
    let dy = if p.y < view.min + edge { edge - (p.y - view.min) } else if p.y > view.max - edge { -(edge - (view.max - p.y)) } else { 0.0 };
    if dy != 0.0 {
        ui.scroll_with_delta(vec2(0.0, dy.clamp(-edge, edge) * 0.4));
        ctx.request_repaint();
    }
}

/// "Move to ▸" in a channel's menu: Top and Bottom of its category, then No category and every
/// category. Only with Manage Channels.
pub(super) fn move_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, ch: Id) {
    if !can_reorder(cx.state, guild_id) {
        return;
    }
    let Some(parent) = cx.state.channels.get(&ch).map(|c| c.parent_id) else { return };
    let text = cx.theme.colors.text.to_color32();
    let mut cats: Vec<(i32, Id, String)> = (cx.state.channels.values())
        .filter(|c| c.guild_id == Some(guild_id) && c.kind == ct::GUILD_CATEGORY && Some(c.id) != parent)
        .map(|c| (c.position, c.id, c.name.clone().unwrap_or_default()))
        .collect();
    cats.sort_unstable();
    let mut pick = None;
    let keep = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClick);
    SubMenuButton::new(egui::RichText::new("Move to").color(text)).config(keep).ui(ui, |ui| {
        menu_setup(ui);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            if menu_item(ui, "Top", MenuIcon::Glyph(""), text) {
                pick = Some(At::Start(parent));
            }
            if menu_item(ui, "Bottom", MenuIcon::Glyph(""), text) {
                pick = Some(At::End(parent));
            }
            if parent.is_some() || !cats.is_empty() {
                ui.separator();
            }
            if parent.is_some() && menu_item(ui, "No category", MenuIcon::Glyph(""), text) {
                pick = Some(At::End(None));
            }
            for (_, id, name) in &cats {
                if menu_item(ui, name, MenuIcon::Glyph(""), text) {
                    pick = Some(At::End(Some(*id)));
                }
            }
        });
    });
    if let Some(at) = pick {
        do_move(cx, &ui.ctx().clone(), ch, at);
    }
}

/// RUSTCORD_NAV_DEMO=channel-drag: the open server's second text channel is held in a drag every
/// frame, so the marker, the name at the pointer and the faded row show under `RUSTCORD_POINTER`.
pub(super) fn demo(ctx: &egui::Context, state: &AppState, guild_id: Id) {
    if !nav_demo("channel-drag") {
        return;
    }
    let mut held = state.sidebar_channels(guild_id).into_iter().filter_map(|i| match i {
        SidebarItem::Channel { id } if state.channels.get(&id).is_some_and(|c| c.kind == ct::GUILD_TEXT) => Some(id),
        _ => None,
    });
    if let Some(id) = held.nth(1) {
        egui::DragAndDrop::set_payload(ctx, ChannelDrag { guild_id, id });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Channel;

    const G: Id = Id(1);

    fn ch(id: u64, kind: u8, parent: Option<u64>, position: i32) -> Channel {
        Channel { id: Id(id), kind, guild_id: Some(G), parent_id: parent.map(Id), position, name: Some(format!("c{id}")), ..Default::default() }
    }

    /// Category 100 holds text 1, 2, 3 (positions 0..2) and voice 4; category 200 holds text 5;
    /// text 6 is on its own.
    fn state() -> AppState {
        let mut s = AppState::default();
        for c in [
            ch(100, ct::GUILD_CATEGORY, None, 0),
            ch(200, ct::GUILD_CATEGORY, None, 1),
            ch(1, ct::GUILD_TEXT, Some(100), 0),
            ch(2, ct::GUILD_TEXT, Some(100), 1),
            ch(3, ct::GUILD_TEXT, Some(100), 2),
            ch(4, ct::GUILD_VOICE, Some(100), 0),
            ch(5, ct::GUILD_TEXT, Some(200), 0),
            ch(6, ct::GUILD_TEXT, None, 0),
        ] {
            s.channels.insert(c.id, c);
        }
        s
    }

    fn order(s: &AppState, parent: Option<u64>) -> Vec<u64> {
        children(s, G, parent.map(Id)).into_iter().map(|(id, _)| id.0).collect()
    }

    fn moved(s: &mut AppState, ch: u64, at: At) -> Vec<ChannelPosition> {
        let plan = plan_move(s, Id(ch), at);
        apply(s, &plan);
        plan
    }

    #[test]
    fn moving_within_a_category_renumbers_only_what_changes() {
        let mut s = state();
        let plan = moved(&mut s, 3, At::Before(Id(1)));
        assert_eq!(order(&s, Some(100)), [3, 1, 2, 4]);
        assert_eq!(plan.iter().map(|p| (p.id.0, p.position)).collect::<Vec<_>>(), [(3, 0), (1, 1), (2, 2)]);
        assert!(plan.iter().all(|p| p.parent_id.is_none() && !p.lock_permissions), "same category: no parent sent");
    }

    #[test]
    fn dropping_it_where_it_is_moves_nothing() {
        let s = state();
        assert!(plan_move(&s, Id(2), At::Before(Id(2))).is_empty());
        assert!(plan_move(&s, Id(2), At::After(Id(1))).is_empty());
        assert!(plan_move(&s, Id(3), At::End(Some(Id(100)))).is_empty());
    }

    #[test]
    fn moving_to_another_category_sends_its_new_parent() {
        let mut s = state();
        let plan = moved(&mut s, 2, At::After(Id(5)));
        assert_eq!(order(&s, Some(200)), [5, 2]);
        let m = plan.iter().find(|p| p.id == Id(2)).unwrap();
        assert_eq!((m.position, m.parent_id), (1, Some(Some(Id(200)))));
        assert_eq!(plan.len(), 1, "the other channels of the new category keep their numbers");
        // Out of every category.
        let plan = moved(&mut s, 5, At::End(None));
        assert_eq!(order(&s, None), [6, 5]);
        assert_eq!(plan.iter().find(|p| p.id == Id(5)).unwrap().parent_id, Some(None));
    }

    #[test]
    fn text_stays_above_voice() {
        let mut s = state();
        // Dropped after the voice channel: still the end of the text run.
        moved(&mut s, 1, At::After(Id(4)));
        assert_eq!(order(&s, Some(100)), [2, 3, 1, 4]);
        // A voice channel dropped before a text one goes to the start of the voice run.
        moved(&mut s, 4, At::Before(Id(2)));
        assert_eq!(order(&s, Some(100)), [2, 3, 1, 4]);
        // Into a category with only text: voice goes last.
        moved(&mut s, 4, At::Start(Some(Id(200))));
        assert_eq!(order(&s, Some(200)), [5, 4]);
    }

    #[test]
    fn start_and_end_of_a_category() {
        let mut s = state();
        moved(&mut s, 5, At::Start(Some(Id(100))));
        assert_eq!(order(&s, Some(100)), [5, 1, 2, 3, 4]);
        moved(&mut s, 1, At::End(Some(Id(100))));
        assert_eq!(order(&s, Some(100)), [5, 2, 3, 1, 4]);
        assert!(plan_move(&s, Id(1), At::Before(Id(100))).is_empty(), "a category is not a spot");
    }

    #[test]
    fn steps_cross_into_the_next_category_and_stop_at_the_ends() {
        let s = state();
        assert_eq!(step(&s, Id(2), true), Some(At::Before(Id(1))));
        assert_eq!(step(&s, Id(2), false), Some(At::After(Id(3))));
        assert_eq!(step(&s, Id(3), false), Some(At::Start(Some(Id(200)))), "last text of the first category: into the next");
        assert_eq!(step(&s, Id(5), false), None, "the last category's last");
        assert_eq!(step(&s, Id(5), true), Some(At::End(Some(Id(100)))));
        assert_eq!(step(&s, Id(1), true), Some(At::End(None)), "first of the first category: out to no category");
        assert_eq!(step(&s, Id(6), true), None);
        assert_eq!(step(&s, Id(4), true), Some(At::End(None)), "voice: only voice neighbours count");
    }

    #[test]
    fn a_channel_synced_with_its_category_stays_synced_in_the_next() {
        use crate::model::Overwrite;
        let ow = Overwrite { id: Id(9), kind: 0, ..Default::default() };
        let mut s = state();
        for id in [100, 1] {
            s.channels.get_mut(&Id(id)).unwrap().permission_overwrites = vec![ow.clone()];
        }
        let lock = |plan: &[ChannelPosition]| plan.iter().find(|p| p.id == Id(1)).map(|p| p.lock_permissions);
        assert_eq!(lock(&plan_move(&s, Id(1), At::End(Some(Id(200))))), Some(true));
        assert_eq!(lock(&plan_move(&s, Id(2), At::End(Some(Id(200))))), None);
        let two = plan_move(&s, Id(2), At::End(Some(Id(200))));
        assert_eq!(two.iter().find(|p| p.id == Id(2)).map(|p| p.lock_permissions), Some(false), "not synced: not locked");
    }

    #[test]
    fn a_failed_move_is_put_back_and_a_pending_one_waits() {
        use crate::state::account::OpState;
        let mut s = state();
        let was = snapshot(&s, G);
        let plan = plan_move(&s, Id(3), At::Before(Id(1)));
        apply(&mut s, &plan);
        let op = move_op(G);
        s.account.ops.insert(op, OpState::Pending);
        assert_eq!(settle_op(&mut s, G, Some(&was)), None);
        assert_eq!(order(&s, Some(100)), [3, 1, 2, 4], "still out: the new order stays");
        s.account.ops.insert(op, OpState::Failed("nope".into()));
        assert_eq!(settle_op(&mut s, G, Some(&was)), Some(Some("nope".into())));
        assert_eq!(order(&s, Some(100)), [1, 2, 3, 4]);
        assert!(!s.account.ops.contains_key(&op));
        s.account.ops.insert(op, OpState::Done(None));
        assert_eq!(settle_op(&mut s, G, None), Some(None));
    }

    #[test]
    fn the_net_move_is_what_diff_reports_and_restore_undoes() {
        let mut s = state();
        let was = snapshot(&s, G);
        moved(&mut s, 1, At::After(Id(2)));
        moved(&mut s, 1, At::Start(Some(Id(200))));
        let d = diff(&s, &was);
        let moved = d.iter().find(|p| p.id == Id(1)).unwrap();
        assert_eq!((moved.position, moved.parent_id), (0, Some(Some(Id(200)))));
        assert!(d.iter().all(|p| p.id == Id(1) || p.parent_id.is_none()));
        restore(&mut s, &was);
        assert!(diff(&s, &was).is_empty());
        assert_eq!(order(&s, Some(100)), [1, 2, 3, 4]);
    }

    #[test]
    fn the_drop_spot_under_the_pointer() {
        let slots = [Slot { id: Id(100), top: 0.0, category: true }, Slot { id: Id(1), top: 30.0, category: false }, Slot { id: Id(2), top: 62.0, category: false }];
        assert_eq!(target(&slots, -5.0), None);
        assert_eq!(target(&slots, 10.0), Some((At::Start(Some(Id(100))), 24.0)));
        assert_eq!(target(&slots, 40.0), Some((At::Before(Id(1)), 30.0)));
        assert_eq!(target(&slots, 55.0), Some((At::After(Id(1)), 62.0)));
        assert_eq!(target(&slots, 200.0), Some((At::After(Id(2)), 94.0)), "below the last row: after it");
    }
}
