//! Switched content arriving (DESIGN section 7): which way it came from and how far it has moved.
//! A pure move out of `ui/mod.rs`; the names are unchanged.

use super::*;

/// Which way content came from: `1.0` when both ranks are known and the new one is later (the
/// user went down: it comes up from below), `-1.0` when earlier, else `0.0` (fade only).
pub(super) fn side_of(old: Option<usize>, new: Option<usize>) -> f32 {
    match (old, new) {
        (Some(o), Some(n)) if n > o => 1.0,
        (Some(o), Some(n)) if n < o => -1.0,
        _ => 0.0,
    }
}

/// `(opacity, dy)` of content that replaced other content under `id` when `key` changed: `s` long,
/// `dist` px from the side the user went (`rank` is asked only on a change).
fn moved(ctx: &egui::Context, id: egui::Id, key: u64, rank: impl FnOnce() -> Option<usize>, s: f32, dist: f32) -> (f32, f32) {
    let t = motion::arrive(ctx, id, key, s);
    let seen = ctx.data(|d| d.get_temp::<(u64, Option<usize>, f32)>(id.with("side")));
    let side = match seen {
        Some((k, _, side)) if k == key => side,
        other => {
            let rank = rank();
            let side = other.map_or(0.0, |(_, old, _)| side_of(old, rank));
            ctx.data_mut(|d| d.insert_temp(id.with("side"), (key, rank, side)));
            side
        }
    };
    (t, side * dist * (1.0 - t))
}

/// Where the open server sits on the rail: home 0, then 1 + its place in the bar (folders inline).
fn rail_rank(state: &AppState) -> Option<usize> {
    let Some(g) = state.selected_guild else { return Some(0) };
    let flat = state.server_bar().into_iter().flat_map(|i| match i {
        crate::state::account::ServerBarItem::Guild(id) => vec![id],
        crate::state::account::ServerBarItem::Folder(f) => f.guild_ids,
    });
    flat.into_iter().position(|id| id == g).map(|p| p + 1)
}

/// Where the open channel sits in its list (the server's channels, or home's DMs).
fn list_rank(state: &AppState, view: &ViewState) -> Option<usize> {
    let c = state.selected_channel?;
    match state.selected_guild {
        Some(g) => sidebar::listed_channels(state, view, g, &[]).iter().position(|id| *id == c),
        None => sidebar::listed_dms(state, view).0.iter().position(|id| *id == c),
    }
}

/// Switched content arriving (DESIGN §7), `(opacity, dy)` for `motion::arriving`: the server's lists
/// (channel rows, member list) and the chat over BASE from 12 px after a server switch; the chat
/// over FAST from 6 px after a channel switch. From the side the user went: down the rail or the
/// list, up from below; without an order (none found): fade only. Old content is gone at once.
#[allow(dead_code)] // the sidebar, member and chat lanes read these
pub(super) struct Arrival {
    pub guild: (f32, f32),
    pub chat: (f32, f32),
}

/// Each pane calls this once per pass; the calls in one pass agree (same ids, same keys).
#[allow(dead_code)] // see `Arrival`
pub(super) fn arrival(ctx: &egui::Context, state: &AppState, view: &ViewState) -> Arrival {
    let guild = moved(ctx, egui::Id::unique("rc_arrive_guild"), state.selected_guild.map_or(0, |g| g.0), || rail_rank(state), motion::BASE, 12.0);
    let chat = moved(ctx, egui::Id::unique("rc_arrive_chat"), state.selected_channel.map_or(0, |c| c.0), || list_rank(state, view), motion::FAST, 6.0);
    Arrival { guild, chat: if guild.0 < 1.0 { guild } else { chat } }
}
