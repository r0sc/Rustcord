//! F6 / Shift+F6: the keyboard focus jumps between the main regions of the window, in the order
//! server list, channel list, chat, member list, search. Each region is a rectangle `main_layout`
//! notes while it draws; a jump finds the region holding the focus now and puts the focus on the
//! first focusable widget of the next one that is on screen (the chat's is its composer, the
//! search's its box). The widgets come from egui's record of the last pass, so nothing here draws.

use super::UiCx;
use crate::model::Id;
use egui::{Context, Order, Rect};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    Servers,
    Channels,
    Chat,
    Members,
}

/// Jump order; the search box follows the member list.
const ORDER: [Region; 4] = [Region::Servers, Region::Channels, Region::Chat, Region::Members];

/// One stop of a jump: a region's rectangle, or the search box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stop {
    Region(Region),
    Search,
}

/// Narrower widgets (the channel list's 4 px resize handle) are not jump targets.
const MIN_SIDE: f32 = 12.0;

/// The channel list's header (server name, invite button) is not where a jump lands.
const HEADER_H: f32 = 60.0;

type Noted = Vec<(Region, Rect, u64)>;

fn key() -> egui::Id {
    egui::Id::unique("rc_regions")
}

/// The region's rectangle this pass (`main_layout`, while it draws).
pub fn note(ctx: &Context, region: Region, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Noted>(key());
        list.retain(|(r, ..)| *r != region);
        list.push((region, rect, pass));
    });
}

/// The search box's focus id (`search::search_box`, one box).
fn search_id() -> egui::Id {
    egui::Id::unique("rc_search_text").with("edit")
}

/// The open chat's composer (`tabs::note_composer`).
fn composer(ctx: &Context, chat: Option<Id>) -> Option<egui::Id> {
    ctx.data(|d| d.get_temp(egui::Id::unique(("rc_composer_of", chat?.0))))
}

/// The stop after (or before) `from` among those present; `from` None = no stop has the focus.
fn next_stop(present: &[Stop], from: Option<Stop>, backwards: bool) -> Option<Stop> {
    let all = [Stop::Region(Region::Servers), Stop::Region(Region::Channels), Stop::Region(Region::Chat), Stop::Region(Region::Members), Stop::Search];
    let at = from.and_then(|f| all.iter().position(|s| *s == f));
    let n = all.len();
    (1..=n)
        .map(|step| match (at, backwards) {
            (Some(i), false) => all[(i + step) % n],
            (Some(i), true) => all[(i + n - step) % n],
            (None, false) => all[step - 1],
            (None, true) => all[n - step],
        })
        .find(|s| present.contains(s) && Some(*s) != from)
}

/// Focusable widgets of the last pass in the window's own layers, with their rectangles, top to bottom, left to right.
fn focusable(ctx: &Context) -> Vec<(egui::Id, Rect)> {
    let screen = ctx.viewport_rect();
    let mut found: Vec<(egui::Id, Rect)> = ctx.viewport(|v| {
        v.prev_pass
            .widgets
            .layers()
            .filter(|(layer, _)| matches!(layer.order, Order::Background | Order::Middle))
            .flat_map(|(_, list)| list.iter())
            .filter(|w| w.enabled && w.sense.is_focusable() && w.interact_rect.width() >= MIN_SIDE && w.interact_rect.height() >= MIN_SIDE && screen.intersects(w.interact_rect))
            .map(|w| (w.id, w.interact_rect))
            .collect()
    });
    found.sort_by(|a, b| (a.1.top(), a.1.left()).partial_cmp(&(b.1.top(), b.1.left())).unwrap_or(std::cmp::Ordering::Equal));
    found
}

/// Moves the focus to the next (`backwards`: previous) region that is on screen.
pub fn jump(ctx: &Context, cx: &UiCx<'_>, backwards: bool) {
    let pass = ctx.cumulative_pass_nr();
    let widgets = focusable(ctx);
    let regions: Vec<(Region, Rect)> = ctx.data(|d| d.get_temp::<Noted>(key())).unwrap_or_default().into_iter().filter(|(.., p)| p + 2 >= pass).map(|(r, rect, _)| (r, rect)).collect();
    let in_region = |region: Region, id: egui::Id| regions.iter().any(|(r, rect)| *r == region && widgets.iter().any(|(w, wr)| *w == id && rect.contains(wr.center())));
    let target = |region: Region| -> Option<egui::Id> {
        let rect = regions.iter().find(|(r, _)| *r == region)?.1;
        let first = || widgets.iter().find(|(_, wr)| rect.contains(wr.center())).map(|(id, _)| *id);
        match region {
            Region::Chat => composer(ctx, cx.state.selected_channel).filter(|c| widgets.iter().any(|(w, _)| w == c)).or_else(first),
            // Under the server name's header: the first channel, not the header's menu button.
            Region::Channels => widgets.iter().find(|(_, wr)| rect.contains(wr.center()) && wr.top() >= rect.top() + HEADER_H).map(|(id, _)| *id).or_else(first),
            _ => first(),
        }
    };
    let search = Some(search_id()).filter(|s| widgets.iter().any(|(w, _)| w == s));
    let mut present: Vec<Stop> = ORDER.iter().filter(|r| target(**r).is_some()).map(|r| Stop::Region(*r)).collect();
    present.extend(search.map(|_| Stop::Search));
    let from = ctx.memory(|m| m.focused()).and_then(|f| {
        if Some(f) == search {
            Some(Stop::Search)
        } else {
            ORDER.iter().find(|r| in_region(**r, f)).map(|r| Stop::Region(*r))
        }
    });
    let to = match next_stop(&present, from, backwards) {
        Some(Stop::Region(r)) => target(r),
        Some(Stop::Search) => search,
        None => None,
    };
    if let Some(id) = to {
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Stop = Stop::Region(Region::Servers);
    const CH: Stop = Stop::Region(Region::Channels);
    const CHAT: Stop = Stop::Region(Region::Chat);
    const M: Stop = Stop::Region(Region::Members);

    #[test]
    fn f6_goes_round_the_regions_that_are_on_screen() {
        let all = [S, CH, CHAT, M, Stop::Search];
        assert_eq!(next_stop(&all, Some(S), false), Some(CH));
        assert_eq!(next_stop(&all, Some(Stop::Search), false), Some(S), "wraps");
        assert_eq!(next_stop(&all, Some(S), true), Some(Stop::Search), "Shift+F6 wraps the other way");
        assert_eq!(next_stop(&[S, CHAT], Some(S), false), Some(CHAT), "a region that is not shown is skipped");
        assert_eq!(next_stop(&[S, CHAT], Some(CHAT), true), Some(S));
    }

    #[test]
    fn from_nowhere_f6_starts_at_the_first_and_shift_f6_at_the_last() {
        let all = [S, CH, CHAT, M];
        assert_eq!(next_stop(&all, None, false), Some(S));
        assert_eq!(next_stop(&all, None, true), Some(M));
        assert_eq!(next_stop(&[], None, false), None);
        assert_eq!(next_stop(&[CHAT], Some(CHAT), false), None, "nowhere else to go");
    }
}
