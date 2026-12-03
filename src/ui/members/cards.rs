//! Activity cards above the member list: friends who are in an activity right now (a game,
//! music, a stream), from the presences the gateway already delivers. No request, no history,
//! nothing kept: a card is drawn from the live presence and gone with it. Discord's "recent"
//! cards (what a friend did a while ago) need its content-inventory endpoint, which is unconfirmed
//! and not built (live-only). "Hide activity cards" is kept in `activity_cards.toml`.

use super::{ART, UiCx, art_slot, art_tooltip, one_line};
use crate::model::{Id, MemberListItem, Presence, relationship_type};
use crate::state::AppState;
use egui::{Rect, Role as A11yRole, Sense, WidgetInfo, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

/// Cards drawn at once; the header counts the rest.
const MAX_CARDS: usize = 3;
const CARD_H: f32 = 48.0;
const HEAD_H: f32 = 28.0;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    hidden: bool,
}

fn file() -> std::path::PathBuf {
    crate::config::paths().config_dir.join("activity_cards.toml")
}

fn hidden_flag() -> &'static AtomicBool {
    static H: std::sync::OnceLock<AtomicBool> = std::sync::OnceLock::new();
    H.get_or_init(|| AtomicBool::new(crate::config::read_toml::<Saved>(&file()).is_some_and(|s| s.hidden)))
}

fn set_hidden(hidden: bool) {
    hidden_flag().store(hidden, Ordering::Relaxed);
    if let Err(e) = crate::config::write_toml(&file(), &Saved { hidden }) {
        eprintln!("rustcord: could not save activity_cards.toml: {e}");
    }
}

/// The online friends in `items` that are in an activity, in list order.
pub(super) fn friends_in_activity(state: &AppState, items: &[MemberListItem]) -> Vec<Id> {
    let me = state.me.as_ref().map(|m| m.id);
    items
        .iter()
        .filter_map(|it| match it {
            MemberListItem::Member { member, .. } => member.user.as_ref().map(|u| u.id),
            _ => None,
        })
        .filter(|&id| Some(id) != me)
        .filter(|id| state.social.relationships.get(id).is_some_and(|r| r.kind == relationship_type::FRIEND))
        .filter(|&id| state.presence(id) != Presence::Offline && crate::activity::activity_of(state, id).is_some())
        .collect()
}

/// The cards (or the "Show" row while they are hidden) above a server's member list.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let friends = cx.state.member_lists.get(&guild_id).map(|l| friends_in_activity(cx.state, &l.items)).unwrap_or_default();
    if friends.is_empty() {
        return;
    }
    let hidden = hidden_flag().load(Ordering::Relaxed);
    let (c, size) = (cx.theme.colors.text_muted.to_color32(), cx.theme.font.size);
    let (head, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::hover());
    let (label, action, tip) = match hidden {
        true => (format!("Activity, {}", friends.len()), "Show", "Show activity cards"),
        false => ("Activity".to_owned(), "Hide", "Hide activity cards"),
    };
    resp.widget_info(|| WidgetInfo::labeled(A11yRole::Label, true, label.clone()));
    let act = one_line(ui, action, super::super::semibold(size - 2.0), c, head.width() / 2.0);
    let click = Rect::from_min_size(pos2(head.right() - super::PAD - act.size().x - 6.0, head.top()), vec2(act.size().x + 12.0, HEAD_H));
    let r = ui.interact(click, ui.make_persistent_id("activity_cards_toggle"), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(A11yRole::Button, true, tip));
    let link = if r.hovered() || r.has_focus() { cx.theme.colors.text.to_color32() } else { c };
    ui.painter().galley(pos2(click.left() + 6.0, head.center().y - act.size().y / 2.0), act, link);
    let g = one_line(ui, label, super::super::semibold(size - 2.0), c, head.width() - 2.0 * super::PAD - click.width());
    ui.painter().galley(pos2(head.left() + super::PAD, head.center().y - g.size().y / 2.0), g, c);
    if r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        set_hidden(!hidden);
    }
    if hidden {
        return;
    }
    let (fill, radius) = (cx.theme.tokens().chip, cx.theme.layout.corner_radius.round() as u8);
    for &id in friends.iter().take(MAX_CARDS) {
        let Some(a) = crate::activity::activity_of(cx.state, id).map(std::borrow::Cow::into_owned) else { continue };
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), CARD_H + 6.0), Sense::hover());
        let card = row.shrink2(vec2(8.0, 3.0));
        let resp = ui.interact(card, ui.make_persistent_id(("activity_card", id)), Sense::click());
        let name = cx.state.friend_name(id);
        let line = art_tooltip(&a, super::super::threads::unix_ms());
        resp.widget_info(|| WidgetInfo::labeled(A11yRole::Button, true, format!("{name}, {line}")));
        let fill = if resp.hovered() || resp.has_focus() { cx.theme.tokens().hover } else { fill };
        ui.painter().rect_filled(card, radius, fill);
        let art = Rect::from_min_size(pos2(card.left() + 8.0, card.center().y - ART), vec2(ART * 2.0, ART * 2.0));
        art_slot(ui, cx, &a, art, fill);
        let left = art.right() + 10.0;
        let w = card.right() - 8.0 - left;
        let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
        let n = one_line(ui, name, egui::FontId::new(size, crate::theme::medium_family()), text, w);
        let l = one_line(ui, line, egui::FontId::proportional(size - 2.0), muted, w);
        let top = card.center().y - (n.size().y + l.size().y) / 2.0;
        let nh = n.size().y;
        ui.painter().galley(pos2(left, top), n, text);
        ui.painter().galley(pos2(left, top + nh), l, muted);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let user = id;
            cx.view.open_profile_at(user, Some(guild_id), (pos2(row.left() - 8.0, row.top()), egui::Align2::RIGHT_TOP));
        }
    }
    if friends.len() > MAX_CARDS {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let g = one_line(ui, format!("+{} more in the list below", friends.len() - MAX_CARDS), egui::FontId::proportional(size - 3.0), c, r.width() - 2.0 * super::PAD);
        ui.painter().galley(pos2(r.left() + super::PAD, r.center().y - g.size().y / 2.0), g, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Member, Relationship, User, UserPresence};

    fn item(id: u64) -> MemberListItem {
        MemberListItem::Member { member: Member { user: Some(User { id: Id(id), ..Default::default() }), ..Default::default() }, status: Presence::Online }
    }

    #[test]
    fn only_online_friends_in_an_activity_get_a_card() {
        let mut s = AppState::default();
        let playing = UserPresence { status: Presence::Online, activity: Some(super::super::demo_activity(0)), ..Default::default() };
        for (id, kind, p) in [(1, 1, Some(playing.clone())), (2, 1, Some(UserPresence { activity: None, ..playing.clone() })), (3, 3, Some(playing.clone())), (4, 1, None), (5, 1, Some(UserPresence { status: Presence::Offline, ..playing.clone() }))] {
            s.social.relationships.insert(Id(id), Relationship { id: Id(id), kind, ..Default::default() });
            if let Some(p) = p {
                s.chat.presences.insert(Id(id), p);
            }
        }
        let items: Vec<_> = (1..=6).map(item).collect();
        assert_eq!(friends_in_activity(&s, &items), [Id(1)]);
    }
}
