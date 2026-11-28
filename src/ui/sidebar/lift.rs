//! Keyboard reordering of the server bar and the channel list: Ctrl+D (Cmd+D) on a focused
//! server or channel lifts it, Up / Down move it one place (a channel crosses into the next
//! category), Enter drops it (one request), Escape puts everything back. The moves show at once;
//! nothing is sent before the drop.

use super::*;
use crate::model::GuildFolder;
use crate::state::account::{GuildDrop, ServerBarItem};
use channels::reorder;
use egui::{EventFilter, Key, Modifiers};

/// What is lifted and how things were before.
#[derive(Clone)]
enum Lifted {
    Server { id: Id, orig: Vec<GuildFolder> },
    Channel { id: Id, orig: Vec<(Id, i32, Option<Id>)> },
}

fn lift_id() -> egui::Id {
    egui::Id::unique("rc_lifted")
}

fn current(ctx: &egui::Context) -> Option<Lifted> {
    ctx.data(|d| d.get_temp(lift_id()))
}

/// The words a screen reader adds to a lifted item's name.
pub(super) fn lifted_hint(ctx: &egui::Context, id: Id) -> &'static str {
    match current(ctx) {
        Some(Lifted::Server { id: l, .. } | Lifted::Channel { id: l, .. }) if l == id => ", lifted. Up and Down move it, Enter drops it, Escape cancels",
        _ => "",
    }
}

/// Whether `id` (a server or a channel) is lifted now.
pub(super) fn is_lifted(ctx: &egui::Context, id: Id) -> bool {
    matches!(current(ctx), Some(Lifted::Server { id: l, .. } | Lifted::Channel { id: l, .. }) if l == id)
}

/// Ctrl+D pressed on the focused widget.
fn lift_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D))
}

enum Press {
    Up,
    Down,
    Drop,
    Cancel,
}

/// The key a lifted item reacts to; the arrows and Escape stay with it (focus does not move).
fn press(ui: &egui::Ui, resp: &egui::Response) -> Option<Press> {
    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, EventFilter { vertical_arrows: true, escape: true, ..Default::default() }));
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            Some(Press::Up)
        } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            Some(Press::Down)
        } else if i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Space) {
            Some(Press::Drop)
        } else if i.consume_key(Modifiers::NONE, Key::Escape) {
            Some(Press::Cancel)
        } else {
            None
        }
    })
}

/// Where a server goes one step up or down the bar, or None at the end. In a folder it moves
/// inside it and leaves it past either end.
pub(super) fn server_step(bar: &[ServerBarItem], id: Id, up: bool) -> Option<GuildDrop> {
    for (i, item) in bar.iter().enumerate() {
        match item {
            ServerBarItem::Guild(g) if *g == id => {
                return if up { i.checked_sub(1).map(GuildDrop::Top) } else { (i + 1 < bar.len()).then_some(GuildDrop::Top(i + 2)) };
            }
            ServerBarItem::Folder(f) => {
                let Some(j) = f.guild_ids.iter().position(|g| *g == id) else { continue };
                let folder = f.id?;
                return Some(match (up, j) {
                    (true, 0) => GuildDrop::Top(i),
                    (true, _) => GuildDrop::Folder { id: folder, index: j - 1 },
                    (false, _) if j + 1 < f.guild_ids.len() => GuildDrop::Folder { id: folder, index: j + 2 },
                    (false, _) => GuildDrop::Top(i + 1),
                });
            }
            ServerBarItem::Guild(_) => {}
        }
    }
    None
}

/// RUSTCORD_NAV_DEMO=lift-server | lift-channel (local state only, nothing is dropped): the second
/// server / the channel "help" gets the focus, is lifted with Ctrl+D and moved one place down, the
/// way the keys would, so a shot shows the lifted look.
fn demo(ctx: &egui::Context, resp: &egui::Response, flag: &str) {
    if !super::nav_demo(flag) {
        return;
    }
    let key = |key, modifiers| ctx.input_mut(|i| i.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }));
    match ctx.cumulative_pass_nr() {
        6 => resp.request_focus(),
        10 => key(Key::D, Modifiers::COMMAND),
        14 => key(Key::ArrowDown, Modifiers::NONE),
        _ => {}
    }
    if ctx.cumulative_pass_nr() < 16 {
        ctx.request_repaint();
    }
}

/// RUSTCORD_NAV_DEMO=lift-channel | channel-drag-owner: I own the open server (local state only), so
/// the permission checks of the moves pass without a real account.
pub(super) fn demo_owner(state: &mut AppState, guild_id: Id) {
    if !crate::config::offline_mode() || !(super::nav_demo("lift-channel") || super::nav_demo("channel-drag-owner")) {
        return;
    }
    let me = state.me.as_ref().map(|m| m.id);
    if let (Some(me), Some(g)) = (me, state.guilds.iter_mut().find(|g| g.id == guild_id)) {
        g.owner_id = me;
    }
}

/// A server tile's keys: Ctrl+D lifts it, then the arrows, Enter and Escape. Call after its
/// response is made (`icon` is its tile).
pub(super) fn server_keys(ui: &mut egui::Ui, cx: &mut UiCx<'_>, resp: &egui::Response, icon: Rect, id: Id) {
    let ctx = ui.ctx().clone();
    if cx.state.guilds.get(1).is_some_and(|g| g.id == id) {
        // The saved folders count as known (the real list would delete folders before that).
        cx.state.account.settings.loaded |= crate::config::offline_mode() && super::nav_demo("lift-server");
        demo(&ctx, resp, "lift-server");
    }
    let loaded = cx.state.account.settings.loaded;
    if !matches!(current(&ctx), Some(Lifted::Server { id: l, .. }) if l == id) {
        if loaded && resp.has_focus() && lift_pressed(&ctx) {
            let orig = whole_list(cx.state);
            ctx.data_mut(|d| d.insert_temp(lift_id(), Lifted::Server { id, orig }));
        } else {
            return;
        }
    }
    let Some(Lifted::Server { orig, .. }) = current(&ctx) else { return };
    let tk = crate::theme::applied_tokens(&ctx);
    ui.painter().rect_stroke(icon.expand(4.0), ICON_R + 4.0, Stroke::new(2.0, tk.accent_ink), egui::StrokeKind::Outside);
    resp.scroll_to_me(None);
    let key = if resp.has_focus() { press(ui, resp) } else { Some(Press::Cancel) };
    match key {
        Some(p @ (Press::Up | Press::Down)) => {
            let bar = cx.state.server_bar();
            if let Some(folders) = server_step(&bar, id, matches!(p, Press::Up)).and_then(|to| cx.state.move_guild(id, to)) {
                cx.state.account.settings.folders = folders;
            }
        }
        Some(Press::Drop) => {
            ctx.data_mut(|d| d.remove::<Lifted>(lift_id()));
            let now = whole_list(cx.state);
            if now != orig {
                cx.state.account.settings.folders = now.clone();
                cx.cmd.send(Command::Account(AccountCommand::SetGuildFolders { folders: now }));
            }
        }
        Some(Press::Cancel) => {
            ctx.data_mut(|d| d.remove::<Lifted>(lift_id()));
            cx.state.account.settings.folders = orig;
        }
        None => {}
    }
}

/// The bar as `SetGuildFolders` takes it (singles without an id).
fn whole_list(s: &AppState) -> Vec<GuildFolder> {
    (s.server_bar().into_iter())
        .map(|i| match i {
            ServerBarItem::Guild(id) => GuildFolder { guild_ids: vec![id], ..Default::default() },
            ServerBarItem::Folder(f) => f,
        })
        .collect()
}

/// A channel row's keys, as `server_keys`; `row` is its rect.
pub(super) fn channel_keys(ui: &mut egui::Ui, cx: &mut UiCx<'_>, resp: &egui::Response, row: Rect, guild_id: Id, id: Id) {
    let ctx = ui.ctx().clone();
    if super::nav_demo("lift-channel") && cx.state.channel_name(id) == "help" {
        demo(&ctx, resp, "lift-channel");
    }
    if !matches!(current(&ctx), Some(Lifted::Channel { id: l, .. }) if l == id) {
        if resp.has_focus() && reorder::can_reorder(cx.state, guild_id) && lift_pressed(&ctx) {
            let orig = reorder::snapshot(cx.state, guild_id);
            ctx.data_mut(|d| d.insert_temp(lift_id(), Lifted::Channel { id, orig }));
        } else {
            return;
        }
    }
    let Some(Lifted::Channel { orig, .. }) = current(&ctx) else { return };
    let tk = crate::theme::applied_tokens(&ctx);
    let ring = row.shrink2(vec2(ROW_INSET, 0.0));
    ui.painter().rect_stroke(ring, f32::from(cx.theme.layout.corner_radius as u8), Stroke::new(2.0, tk.accent_ink), egui::StrokeKind::Inside);
    resp.scroll_to_me(None);
    let key = if resp.has_focus() { press(ui, resp) } else { Some(Press::Cancel) };
    match key {
        Some(p @ (Press::Up | Press::Down)) => {
            if let Some(at) = reorder::step(cx.state, id, matches!(p, Press::Up)) {
                let plan = reorder::plan_move(cx.state, id, at);
                reorder::apply(cx.state, &plan);
            }
        }
        Some(Press::Drop) => {
            ctx.data_mut(|d| d.remove::<Lifted>(lift_id()));
            let positions = reorder::diff(cx.state, &orig);
            let cmd = AccountCommand::ReorderChannels { guild_id, positions };
            let AccountCommand::ReorderChannels { positions, .. } = &cmd else { return };
            if positions.is_empty() {
                return;
            }
            if cx.state.account_check(&cmd).is_ok() {
                reorder::send(cx, &ctx, cmd, orig);
            } else {
                reorder::restore(cx.state, &orig);
            }
        }
        Some(Press::Cancel) => {
            ctx.data_mut(|d| d.remove::<Lifted>(lift_id()));
            reorder::restore(cx.state, &orig);
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: i64, guilds: &[u64]) -> ServerBarItem {
        ServerBarItem::Folder(GuildFolder { id: Some(id), guild_ids: guilds.iter().map(|g| Id(*g)).collect(), ..Default::default() })
    }

    #[test]
    fn a_server_steps_over_one_item_of_the_bar() {
        let bar = [ServerBarItem::Guild(Id(1)), folder(7, &[2, 3]), ServerBarItem::Guild(Id(4))];
        assert_eq!(server_step(&bar, Id(1), true), None);
        assert_eq!(server_step(&bar, Id(1), false), Some(GuildDrop::Top(2)), "after the folder next to it");
        assert_eq!(server_step(&bar, Id(4), true), Some(GuildDrop::Top(1)));
        assert_eq!(server_step(&bar, Id(4), false), None);
        assert_eq!(server_step(&bar, Id(9), true), None, "not on the bar");
    }

    #[test]
    fn a_server_in_a_folder_moves_inside_it_and_leaves_past_its_ends() {
        let bar = [ServerBarItem::Guild(Id(1)), folder(7, &[2, 3, 5])];
        assert_eq!(server_step(&bar, Id(3), true), Some(GuildDrop::Folder { id: 7, index: 0 }));
        assert_eq!(server_step(&bar, Id(3), false), Some(GuildDrop::Folder { id: 7, index: 3 }));
        assert_eq!(server_step(&bar, Id(2), true), Some(GuildDrop::Top(1)), "out above the folder");
        assert_eq!(server_step(&bar, Id(5), false), Some(GuildDrop::Top(2)), "out below it");
    }
}
