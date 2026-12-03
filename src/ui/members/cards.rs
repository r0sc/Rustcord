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
const MORE_H: f32 = 20.0;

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

/// The line on a card: what the friend is doing, without the elapsed time (a card at rest is not
/// repainted, so a counting "for 47 min" would go stale); the hover tooltip has the time.
fn card_line(a: &crate::model::Activity) -> String {
    if a.is_spotify() { art_tooltip(a, 0) } else { a.label() }
}

/// Who runs each thing, as (line, people) in first-seen order: equal lines share one card, so a track two
/// people hear is one "Listening to ..." card. The Rustcord design draws these; the Discord design a card per person.
fn groups(entries: &[(Id, String)]) -> Vec<(String, Vec<Id>)> {
    let mut out: Vec<(String, Vec<Id>)> = Vec::new();
    for (id, line) in entries {
        match out.iter_mut().find(|(l, _)| l == line) {
            Some((_, ids)) => ids.push(*id),
            None => out.push((line.clone(), vec![*id])),
        }
    }
    out
}

/// "Alice", "Alice and you", "Alice, Bob and you", "Alice, Bob and 2 more"; "You" alone. `me` comes last.
fn who(names: &[String], me: bool) -> String {
    let mut all: Vec<&str> = names.iter().map(String::as_str).collect();
    if me {
        all.push("you");
    }
    let text = match all.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, ..] => format!("{a}, {b} and {} more", all.len() - 2),
    };
    if names.is_empty() && me { "You".to_owned() } else { text }
}

/// The cards (or the "Show" row while they are hidden) above a server's member list. The block
/// folds its height when the cards are hidden or their number changes, and arrives with the list.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, moved: (f32, f32)) {
    let friends = cx.state.member_lists.get(&guild_id).map(|l| friends_in_activity(cx.state, &l.items)).unwrap_or_default();
    let hidden = hidden_flag().load(Ordering::Relaxed);
    if friends.is_empty() {
        return;
    }
    // One entry per person with their line; in the Rustcord design I join them last, and equal lines share a card.
    let rustcord = crate::theme::is_rustcord();
    let me = cx.state.me.as_ref().map(|m| m.id).filter(|_| rustcord);
    let mut entries: Vec<(Id, String)> = friends.iter().filter_map(|&id| Some((id, card_line(crate::activity::activity_of(cx.state, id)?.as_ref())))).collect();
    if let Some(me) = me.filter(|&me| cx.state.presence(me) != Presence::Offline)
        && let Some(a) = crate::activity::activity_of(cx.state, me)
    {
        entries.push((me, card_line(&a)));
    }
    let groups = if rustcord { groups(&entries) } else { entries.into_iter().map(|(id, line)| (line, vec![id])).collect() };
    let more = if groups.len() > MAX_CARDS { MORE_H } else { 0.0 };
    let ctx = ui.ctx().clone();
    let m = super::super::motion::BASE;
    // A changed number of cards slides; the fold eases like every fold: out when opening, back in over half the time.
    let cards_h = super::super::motion::value(&ctx, ui.make_persistent_id("activity_cards_h"), groups.len().min(MAX_CARDS) as f32 * (CARD_H + 6.0) + more, m);
    let fade = super::super::motion::anim(&ctx, ui.make_persistent_id("activity_cards_open"), !hidden, m, m * super::super::motion::OUT);
    let h = HEAD_H + fade * cards_h;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
    inner.set_clip_rect(area.intersect(ui.clip_rect()));
    inner.spacing_mut().item_spacing.y = 0.0;
    super::super::motion::arriving(&mut inner, moved, |ui| {
        header(ui, cx, groups.len(), hidden);
        if !hidden || fade > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(fade);
                body(ui, cx, guild_id, &groups, me);
            });
        }
    });
}

fn header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, count: usize, hidden: bool) {
    let (c, size) = (cx.theme.colors.text_muted.to_color32(), cx.theme.font.size);
    let (head, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::hover());
    let (label, action, tip) = match hidden {
        true => (format!("Activity, {count}"), "Show", "Show activity cards"),
        false => ("Activity".to_owned(), "Hide", "Hide activity cards"),
    };
    resp.widget_info(|| WidgetInfo::labeled(A11yRole::Label, true, label.clone()));
    let act = one_line(ui, action, super::super::semibold(size - 2.0), c, head.width() / 2.0);
    let click = Rect::from_min_size(pos2(head.right() - super::PAD - act.size().x - 6.0, head.top()), vec2(act.size().x + 12.0, HEAD_H));
    let r = ui.interact(click, ui.make_persistent_id("activity_cards_toggle"), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(A11yRole::Button, true, tip));
    if r.has_focus() {
        let pal = super::super::messages::Pal::new(cx.theme);
        super::super::messages::focus_ring(ui, &pal, click.shrink2(vec2(2.0, 4.0)), f32::from(pal.radius));
    }
    let link = if r.hovered() || r.has_focus() { cx.theme.colors.text.to_color32() } else { c };
    ui.painter().galley(pos2(click.left() + 6.0, head.center().y - act.size().y / 2.0), act, link);
    // Like the Online header: the label, a hairline fading out, the count before the Show / Hide link.
    let n = one_line(ui, count.to_string(), egui::FontId::proportional(size - 3.0), c, head.width());
    let n_left = click.left() - 4.0 - n.size().x;
    let g = one_line(ui, "Activity", super::super::semibold(size - 2.0), c, (n_left - 2.0 * super::PAD).max(40.0));
    let base = head.bottom() - 6.0;
    let y = (base - g.size().y / 2.0).round() + 0.5;
    super::hairline(ui, cx, head.left() + super::PAD + g.size().x + 8.0, n_left - 8.0, y);
    ui.painter().galley(pos2(n_left, base - n.size().y), n, c);
    ui.painter().galley(pos2(head.left() + super::PAD, base - g.size().y), g, c);
    if r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        set_hidden(!hidden);
    }
}

fn body(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, groups: &[(String, Vec<Id>)], me: Option<Id>) {
    let (c, size) = (cx.theme.colors.text_muted.to_color32(), cx.theme.font.size);
    let pal = super::super::messages::Pal::new(cx.theme);
    let radius = cx.theme.layout.corner_radius.round() as u8;
    for (line, ids) in groups.iter().take(MAX_CARDS) {
        let id = ids[0];
        let Some(a) = crate::activity::activity_of(cx.state, id).map(std::borrow::Cow::into_owned) else { continue };
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), CARD_H + 6.0), Sense::hover());
        let card = row.shrink2(vec2(8.0, 3.0));
        let resp = ui.interact(card, ui.make_persistent_id(("activity_card", id)), Sense::click());
        let names: Vec<String> = ids.iter().filter(|&&i| Some(i) != me).map(|&i| cx.state.friend_name(i)).collect();
        let name = who(&names, me.is_some_and(|m| ids.contains(&m)));
        let line = line.clone();
        resp.widget_info(|| WidgetInfo::labeled(A11yRole::Button, true, format!("{name}, {line}")));
        // A neutral container like the Active now card: a hairline, the tint on hover.
        let fill = if resp.hovered() { pal.tint() } else { egui::Color32::TRANSPARENT };
        ui.painter().rect(card, radius, fill, egui::Stroke::new(1.0, pal.line()), egui::StrokeKind::Inside);
        if resp.has_focus() {
            super::super::messages::focus_ring(ui, &pal, card, f32::from(radius));
        }
        let art = Rect::from_min_size(pos2(card.left() + 8.0, card.center().y - ART), vec2(ART * 2.0, ART * 2.0));
        art_slot(ui, cx, &a, art, pal.bg);
        let left = art.right() + 10.0;
        let w = card.right() - 8.0 - left;
        let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
        let n = one_line(ui, name.as_str(), egui::FontId::new(size, crate::theme::medium_family()), text, w);
        let l = one_line(ui, line, egui::FontId::proportional(size - 2.0), muted, w);
        let top = card.center().y - (n.size().y + l.size().y) / 2.0;
        let nh = n.size().y;
        ui.painter().galley(pos2(left, top), n, text);
        ui.painter().galley(pos2(left, top + nh), l, muted);
        if resp.hovered() {
            // The full line with the time, computed only while hovered; also shows what a cut line says.
            resp.clone().on_hover_text(format!("{name}\n{}", art_tooltip(&a, super::super::threads::unix_ms())));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            cx.view.open_profile_at(id, Some(guild_id), (pos2(row.left() - 8.0, row.top()), egui::Align2::RIGHT_TOP));
        }
    }
    if groups.len() > MAX_CARDS {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), MORE_H), Sense::hover());
        let g = one_line(ui, format!("+{} more in the list below", groups.len() - MAX_CARDS), egui::FontId::proportional(size - 3.0), c, r.width() - 2.0 * super::PAD);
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

    #[test]
    fn equal_lines_share_a_card_in_first_seen_order() {
        let e = |id, l: &str| (Id(id), l.to_owned());
        let g = groups(&[e(1, "Playing Factorio"), e(2, "Playing Celeste"), e(3, "Playing Factorio"), e(9, "Playing Factorio")]);
        assert_eq!(g, [("Playing Factorio".to_owned(), vec![Id(1), Id(3), Id(9)]), ("Playing Celeste".to_owned(), vec![Id(2)])]);
        assert!(groups(&[]).is_empty());
    }

    #[test]
    fn who_phrases_one_two_and_many() {
        let n = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(who(&n(&["Alice"]), true), "Alice and you");
        assert_eq!(who(&n(&["Alice", "Bob"]), true), "Alice, Bob and you");
        assert_eq!(who(&n(&["Alice", "Bob", "Cy"]), true), "Alice, Bob and 2 more");
        assert_eq!(who(&n(&[]), true), "You");
        assert_eq!(who(&n(&["Alice"]), false), "Alice");
        assert_eq!(who(&n(&["Alice", "Bob"]), false), "Alice and Bob");
        assert_eq!(who(&n(&["A", "B", "C"]), false), "A, B and C");
        assert_eq!(who(&n(&["A", "B", "C", "D"]), false), "A, B and 2 more");
    }

    #[test]
    fn card_line_has_no_elapsed_time() {
        for kind in 0..6 {
            let line = card_line(&super::super::demo_activity(kind));
            assert!(!line.contains(" for "), "{line}");
        }
    }
}
