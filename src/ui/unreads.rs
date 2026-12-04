//! Unreads page ("Catch up"): the DM home's "Unreads" entry shows every unread channel that is not
//! muted as one block in the chat area (DMs first, then server channels, newest activity first),
//! each with its newest unread messages, "Mark as read" and "Open". Messages come from state; a
//! block near the view fetches its channel's latest page through the chat's own `FetchMessages`
//! (at most `MAX_FETCHES` in flight). Reading the page marks nothing: only the buttons, or opening
//! a channel, do. Test hook: `demo`.
//!
//! OWNERSHIP: navigation-social (docs/SOCIAL_UI_DESIGN.md).

mod block;

use super::friends;
use super::icons::{self, Icon};
use super::messages::Pal;
use super::sidebar::empty_state;
use super::{UiCx, ViewState, motion, one_line};
use crate::backend::{Command, ConnState};
use crate::model::{Channel, GatewayEvent, Id, Message, ReadState, User, channel_type};
use crate::state::AppState;
use egui::{Frame, Margin, RichText, Sense, Stroke, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};

/// Messages a block shows; the rest is behind its "more" link.
const SHOWN: usize = 20;
/// Fetches in flight at once, the chat's own included.
const MAX_FETCHES: usize = 2;
/// The blocks' column is no wider than this, centred.
const COLUMN_W: f32 = 760.0;
/// A block folds away in this many seconds once marked read (closing is faster than opening).
const FOLD: f32 = 0.18;

/// The page's own state (`ViewState::unreads_ui`).
#[derive(Debug, Default)]
pub struct UnreadsUi {
    /// The Unreads entry is selected.
    pub open: bool,
    /// Channels this visit asked messages for: a failed or stale one is asked again only by "Retry".
    asked: HashSet<Id>,
    /// Blocks folding away after "Mark as read": the read marker they were drawn with, so they keep
    /// their messages while they close.
    leaving: HashMap<Id, Id>,
    /// Each block's last drawn height: one far off screen is only spaced, not laid out.
    heights: HashMap<Id, f32>,
}

/// Once per pass: the entry resets (and forgets its blocks) when the DM home is left.
pub fn sync(state: &AppState, view: &mut ViewState) {
    if view.unreads_ui.open && !friends::is_open(state) {
        view.unreads_ui = Default::default();
    }
}

/// The DM list's "Unreads" row and the palette's "Catch up".
pub fn open(cx: &mut UiCx<'_>) {
    friends::open(cx.state);
    cx.view.quests_ui.open = false;
    cx.view.requests_ui.open = false;
    cx.view.settings_open = false;
    cx.view.unreads_ui.open = true;
}

/// The blocks, top to bottom: unread, not muted (the channel, its category or server, a thread's own
/// mute), DMs and group DMs first, then server channels, newest activity first. `keep` are blocks still
/// folding away.
pub fn channels(state: &AppState, keep: impl IntoIterator<Item = Id>) -> Vec<Id> {
    let muted = |c: &Channel| state.is_channel_muted(c.id) || c.guild_id.is_some_and(|g| state.is_guild_muted(g));
    let mut v: Vec<Id> = state.unread_channels().into_iter().chain(keep).filter(|id| state.channels.get(id).is_some_and(|c| !muted(c))).collect();
    let mut seen = HashSet::new();
    v.retain(|id| seen.insert(*id));
    v.sort_by_key(|id| {
        let c = &state.channels[id];
        (!c.is_dm_like(), std::cmp::Reverse(c.last_message_id))
    });
    v
}

/// The number the DM list's row shows.
pub fn count(state: &AppState) -> usize {
    channels(state, []).len()
}

/// The read marker of `ch` (0 when there is none: a mention in a channel never opened).
fn marker(state: &AppState, ch: Id) -> Id {
    state.read_states.get(&ch).and_then(|r| r.last_message_id).unwrap_or(Id(0))
}

/// What a block shows of a channel: the loaded messages after the read marker, the newest `SHOWN`.
#[derive(Debug)]
struct Slice<'a> {
    shown: &'a [Message],
    /// Unread messages loaded but not shown.
    more: usize,
    /// The loaded page does not reach the marker: older unread messages exist.
    partial: bool,
    /// Where "more" opens: the oldest unread message loaded.
    first: Option<Id>,
}

fn slice(msgs: &[Message], has_more_before: bool, read: Id) -> Slice<'_> {
    let from = msgs.partition_point(|m| m.id <= read);
    let unread = &msgs[from..];
    let hidden = unread.len().saturating_sub(SHOWN);
    Slice { shown: &unread[hidden..], more: hidden, partial: from == 0 && has_more_before, first: unread.first().map(|m| m.id) }
}

/// Asks for a channel's latest page when it was never loaded this session (or the loaded one lags
/// behind the channel), once per visit and while fewer than `MAX_FETCHES` run.
fn ensure(cx: &mut UiCx<'_>, ch: Id) {
    if cx.state.conn != ConnState::Connected || cx.view.unreads_ui.asked.contains(&ch) {
        return;
    }
    let newest = cx.state.channels.get(&ch).and_then(|c| c.last_message_id);
    let cm = cx.state.messages.get(&ch);
    let current = cm.is_some_and(|m| m.loaded && m.msgs.last().map(|x| x.id) >= newest);
    let running = cx.state.messages.values().filter(|m| m.loading).count();
    if current || cm.is_some_and(|m| m.loading) || running >= MAX_FETCHES {
        return;
    }
    cx.view.unreads_ui.asked.insert(ch);
    cx.state.messages.entry(ch).or_default().loading = true;
    cx.cmd.send(Command::FetchMessages { channel_id: ch, before: None, limit: super::messages::PAGE_SIZE });
}

/// The page, in place of the chat.
pub fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let pal = Pal::new(cx.theme);
    let ids = channels(cx.state, cx.view.unreads_ui.leaving.keys().copied());
    let n = ids.iter().filter(|id| !cx.view.unreads_ui.leaving.contains_key(id)).count();
    header(ui, &pal, n);
    cx.view.unreads_ui.heights.retain(|id, _| ids.contains(id));
    if ids.is_empty() {
        empty_state(ui, cx, 48.0, "You're all caught up");
        return;
    }
    egui::ScrollArea::vertical().id_salt("rc_unreads").auto_shrink(false).show(ui, |ui| {
        let side = (20.0 + ((ui.available_width() - COLUMN_W) / 2.0).clamp(0.0, 100.0)) as i8;
        Frame::new().inner_margin(Margin { left: side, right: side, top: 16, bottom: 16 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            for id in ids {
                page_block(ui, cx, &pal, id);
            }
        });
    });
}

/// One block with its fold: laid out fully, or only spaced while far off screen.
fn page_block(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, id: Id) {
    let (clip, top, w) = (ui.clip_rect(), ui.cursor().top(), ui.available_width());
    let leaving = cx.view.unreads_ui.leaving.get(&id).copied();
    let known = cx.view.unreads_ui.heights.get(&id).copied();
    if top < clip.bottom() + clip.height() {
        ensure(cx, id);
    }
    if let Some(h) = known.filter(|h| leaving.is_none() && (top + h < clip.top() - 200.0 || top > clip.bottom() + 200.0)) {
        ui.allocate_space(vec2(w, h));
        return;
    }
    let read = leaving.unwrap_or_else(|| marker(cx.state, id));
    let k = motion::anim(ui.ctx(), ui.make_persistent_id(("rc_unread_fold", id)), leaving.is_none(), motion::BASE, FOLD);
    if leaving.is_some() && k <= 0.0 {
        cx.view.unreads_ui.leaving.remove(&id);
        return;
    }
    let act = if leaving.is_some() {
        // Folding: the block at its last height, clipped to the shrinking slot and fading.
        let full = known.unwrap_or(0.0);
        let (slot, _) = ui.allocate_exact_size(vec2(w, full * k), Sense::hover());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(slot.min, vec2(w, full))));
        child.set_clip_rect(slot.intersect(clip));
        child.multiply_opacity(k);
        block::show(&mut child, cx, pal, id, read).0
    } else {
        let (act, h) = block::show(ui, cx, pal, id, read);
        cx.view.unreads_ui.heights.insert(id, h);
        act
    };
    match act {
        block::Act::None => {}
        block::Act::Read => {
            let before = marker(cx.state, id);
            super::sidebar::mark_read(cx, [id]);
            cx.view.unreads_ui.leaving.entry(id).or_insert(before);
        }
        block::Act::Open => open_channel(cx, id),
        block::Act::Jump(mid) => super::messages::jump_to(ui.ctx(), cx, id, mid),
        block::Act::Retry => {
            cx.view.unreads_ui.asked.remove(&id);
            cx.state.messages.entry(id).or_default().error = None;
        }
    }
}

fn open_channel(cx: &mut UiCx<'_>, ch: Id) {
    cx.state.select_channel(ch);
    cx.view.settings_open = false;
}

fn header(ui: &mut egui::Ui, pal: &Pal, n: usize) {
    let header = egui::Panel::top("rc_unreads_header")
        .exact_size(49.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(pal.band()).inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 }))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                icons::paint(ui.painter(), Icon::Inbox, icon, pal.muted, pal.bg);
                ui.label(RichText::new("Unreads").font(super::semibold(pal.heading())).color(pal.text));
                if n > 0 {
                    let (r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, pal.tk.rule));
                    let text = if n == 1 { "1 channel".to_owned() } else { format!("{n} channels") };
                    let g = one_line(ui, text, egui::FontId::proportional(pal.meta()), pal.muted, ui.available_width());
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, pal.muted);
                }
            });
        });
    let r = header.response.rect;
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.tk.rule));
}

// ---------------------------------------------------------------------------
// Test hook
// ---------------------------------------------------------------------------

/// Test hook `RUSTCORD_OPEN=unreads[:empty]`: the page over the fixture's unread channels plus a
/// DM, a group DM and a busy DM (26 unread messages, one with a file) invented for it. `empty`
/// marks everything read first. Sends nothing.
/// False for other tokens.
pub fn demo(state: &mut AppState, view: &mut ViewState, token: &str) -> bool {
    let Some(rest) = token.strip_prefix("unreads") else { return false };
    if !rest.is_empty() && !rest.starts_with(':') {
        return false;
    }
    let what = rest.trim_start_matches(':');
    let now = chrono::Utc::now();
    let base = 9_100_000_000_000_000_000_u64;
    // (name, minutes ago of the newest, unread messages, group)
    let rooms = [("Wren Hollis", 4, 3, false), ("Tomasz Krol", 26, 26, false), ("weekend plans", 95, 2, true)];
    let words = ["Did you see the new release notes?", "**Yes**, the allocator change is in. See `Vec::spare_capacity_mut`.", "ok, pushing the fix now", "@rosc can you review it when you have a minute?", "> the borrow checker\nclassic. I will take a look tonight", "lol", "Here is the log from the failing run.", "sounds good!"];
    for (i, (name, ago, unread, group)) in rooms.into_iter().enumerate() {
        let (user_id, channel_id) = (Id(base + 100 + i as u64), Id(base + 1 + i as u64));
        let user = User { id: user_id, username: name.to_lowercase().replace(' ', "_"), global_name: Some(name.into()), ..Default::default() };
        state.users.insert(user_id, user.clone());
        let kind = if group { channel_type::GROUP_DM } else { channel_type::DM };
        let name = group.then(|| name.to_owned());
        let ms = |back: u64| now.timestamp_millis().unsigned_abs() - (ago + back) * 60_000;
        let msgs: Vec<Message> = (0..unread + 1)
            .map(|k| {
                let at = ms((unread - k) as u64);
                let mut m = Message { id: Id::from_timestamp_ms(at), channel_id, author: user.clone(), content: words[(k + i) % words.len()].into(), ..Default::default() };
                m.timestamp = (now - chrono::Duration::minutes((ago + (unread - k) as u64) as i64)).to_rfc3339();
                if i == 1 && k == unread - 2 {
                    m.attachments = vec![crate::model::Attachment { id: Id(base + 900), filename: "failing-run.log".into(), ..Default::default() }];
                }
                m
            })
            .collect();
        let channel = Channel { id: channel_id, kind, name, recipient_ids: vec![user_id], last_message_id: msgs.last().map(|m| m.id), ..Default::default() };
        state.apply_gateway(GatewayEvent::ChannelCreate(Box::new(channel)), None);
        // The first message is read, the rest is not.
        state.read_states.insert(channel_id, ReadState { id: channel_id, last_message_id: Some(msgs[0].id), mention_count: 0, read_state_type: 0 });
        state.apply_messages_loaded(channel_id, None, Ok(msgs), super::messages::PAGE_SIZE);
    }
    friends::open(state);
    view.quests_ui.open = false;
    view.requests_ui.open = false;
    view.settings_open = false;
    view.unreads_ui = UnreadsUi { open: true, ..Default::default() };
    if what == "empty" {
        for ch in channels(state, []) {
            state.mark_read(ch);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: u64) -> Message {
        Message { id: Id(id), ..Default::default() }
    }

    fn state() -> AppState {
        let mut s = AppState::default();
        let mut v = ViewState::default();
        assert!(demo(&mut s, &mut v, "unreads"));
        s
    }

    #[test]
    fn a_block_shows_the_newest_unread_and_counts_the_rest() {
        let msgs: Vec<Message> = (1..=30).map(msg).collect();
        let s = slice(&msgs, false, Id(4));
        assert_eq!((s.shown.len(), s.more, s.partial, s.first), (SHOWN, 6, false, Some(Id(5))));
        assert_eq!(s.shown[0].id, Id(11), "oldest first, the newest are kept");
        let s = slice(&msgs, true, Id(0));
        assert!(s.partial, "the page starts after the marker and older ones exist");
        let s = slice(&msgs, true, Id(30));
        assert_eq!((s.shown.len(), s.more, s.partial, s.first), (0, 0, false, None));
    }

    #[test]
    fn dms_come_first_then_servers_newest_first_and_muted_ones_are_left_out() {
        let mut s = state();
        let ids = channels(&s, []);
        let kinds: Vec<bool> = ids.iter().map(|id| s.channels[id].is_dm_like()).collect();
        assert!(kinds.windows(2).all(|w| w[0] >= w[1]), "DMs first: {kinds:?}");
        let dms: Vec<Id> = ids.iter().copied().filter(|id| s.channels[id].is_dm_like()).collect();
        assert_eq!(dms.len(), 3);
        assert!(dms.windows(2).all(|w| s.channels[&w[0]].last_message_id >= s.channels[&w[1]].last_message_id), "newest activity first");
        assert_eq!(count(&s), ids.len());
        // Reading one drops it, unless its block is still folding.
        s.mark_read(dms[0]);
        assert!(!channels(&s, []).contains(&dms[0]) && channels(&s, [dms[0]]).contains(&dms[0]));
        // A muted channel has no block.
        s.guild_settings.entry(None).or_default().channel_overrides.push(crate::model::ChannelOverride { channel_id: dms[1], muted: true, ..Default::default() });
        assert!(!channels(&s, []).contains(&dms[1]));
    }

    #[test]
    fn the_hook_fills_the_page_and_other_tokens_are_not_its_own() {
        let mut s = AppState::default();
        let mut v = ViewState::default();
        assert!(!demo(&mut s, &mut v, "unreadsx") && !demo(&mut s, &mut v, "requests"));
        assert!(demo(&mut s, &mut v, "unreads:empty") && v.unreads_ui.open && count(&s) == 0);
    }

    #[test]
    fn the_entry_resets_when_the_dm_home_is_left() {
        let mut s = state();
        let mut v = ViewState::default();
        v.unreads_ui.open = true;
        v.unreads_ui.asked.insert(Id(1));
        sync(&s, &mut v);
        assert!(v.unreads_ui.open, "the DM home keeps it");
        s.select_channel(channels(&s, [])[0]);
        sync(&s, &mut v);
        assert!(!v.unreads_ui.open && v.unreads_ui.asked.is_empty());
    }
}
