//! New message previews: while the call view has no chat column open, a message that arrives in
//! the call's channel pops up in the top right of the stage for a few seconds (up to three, the
//! newest on top). A click opens the chat. Header menu > Show new message previews turns them off
//! (`Settings::call_message_previews`). Streamer Mode that hides personal information hides the
//! name and text too.

use super::{BUTTON, FG, FG_MUTED};
use crate::model::{Id, Message};
use crate::ui::{UiCx, bold, one_line};
use egui::{Rect, Role, Sense, WidgetInfo, pos2, vec2};

/// How long a preview stays (it stays while the pointer rests on it).
const SHOWN_FOR: f64 = 6.0;
/// The fade-out at the end.
const FADE: f32 = 0.25;
/// The name shown while Streamer Mode hides personal information.
const HIDDEN: &str = "New message";
const MAX_SHOWN: usize = 3;
const W: f32 = 300.0;
const H: f32 = 52.0;
/// A message older than this when it is first seen is history that just loaded, not news.
const NEW_WITHIN_MS: u64 = 10_000;
const TEXT_MAX: usize = 160;

#[derive(Default)]
pub struct State {
    /// The newest message handled so far, and its channel.
    seen: Option<(Id, Id)>,
    list: Vec<Item>,
}

struct Item {
    id: Id,
    user: Id,
    name: String,
    avatar: Option<String>,
    text: String,
    /// Egui time it appeared, and when it goes.
    from: f64,
    until: f64,
}

/// The messages after `seen` that deserve a preview, oldest first: just sent, somebody else's, a
/// plain message or a reply, not from someone I blocked or ignored.
fn fresh(msgs: &[Message], seen: Id, now_ms: u64, me: Option<Id>, hides: impl Fn(Id) -> bool) -> Vec<&Message> {
    let mut out: Vec<&Message> = msgs
        .iter()
        .rev()
        .take_while(|m| m.id > seen)
        .filter(|m| matches!(m.kind, 0 | 19) && Some(m.author.id) != me && !hides(m.author.id) && now_ms.saturating_sub(m.id.timestamp_ms()) < NEW_WITHIN_MS)
        .collect();
    out.reverse();
    out
}

/// One line: `body` (the text with mentions resolved and spoilers masked) with its line breaks as
/// spaces, or what the message carries instead.
fn summary(m: &Message, body: &str) -> String {
    let text: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = match (text.is_empty(), m.attachments.len()) {
        (false, _) => text,
        (true, 0) if !m.embeds.is_empty() => "Sent an embed".to_owned(),
        (true, 0) => String::new(),
        (true, 1) => "Sent an attachment".to_owned(),
        (true, n) => format!("Sent {n} attachments"),
    };
    match text.char_indices().nth(TEXT_MAX) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text,
    }
}

/// Takes in what arrived in `ch` since the last pass. Runs on every pass of the call page, with
/// `show_new` false while the chat is open or the switch is off, so nothing queues up meanwhile.
pub(super) fn sync(cx: &mut UiCx<'_>, ch: Id, now: f64, show_new: bool) {
    let msgs = cx.state.messages.get(&ch).map_or(&[][..], |m| &m.msgs[..]);
    let newest = msgs.last().map_or(Id(0), |m| m.id);
    let seen = match cx.view.call_ui.previews.seen {
        Some((c, id)) if c == ch => id,
        _ => {
            cx.view.call_ui.previews.list.clear();
            newest
        }
    };
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let hide = cx.settings.streamer.hides_personal();
    let me = cx.state.me.as_ref().map(|u| u.id);
    let mut added = Vec::new();
    if show_new {
        for m in fresh(msgs, seen, now_ms, me, |u| cx.state.hides_author(u)) {
            let name = if hide { HIDDEN.to_owned() } else { cx.state.member_display_name(m.guild_id, &m.author, m.member.as_ref()) };
            let body = if m.content.trim().is_empty() { String::new() } else { crate::ui::messages::preview_text(cx.state, m) };
            let (avatar, text) = if hide { (None, String::new()) } else { (Some(crate::ui::images::user_avatar_url(m.guild_id, &m.author, m.member.as_ref(), 64, false)), summary(m, &body)) };
            added.push(Item { id: m.id, user: m.author.id, name, avatar, text, from: now, until: now + SHOWN_FOR });
        }
    }
    let p = &mut cx.view.call_ui.previews;
    p.seen = Some((ch, newest.max(seen)));
    p.list.extend(added);
    // The newest ones only.
    let extra = p.list.len().saturating_sub(MAX_SHOWN);
    p.list.drain(..extra);
    if !show_new {
        p.list.clear();
    }
}

/// The cards, top right of `stage`. A click opens the chat.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, stage: Rect) {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    cx.view.call_ui.previews.list.retain(|i| i.until > now);
    if cx.view.call_ui.previews.list.is_empty() {
        return;
    }
    let mut open_chat = false;
    let mut next = f64::MAX;
    let mut hovered = Vec::new();
    // Reduced motion: no fade, the card is gone at its time.
    let fade = f64::from(crate::ui::motion::secs(&ctx, FADE));
    egui::Area::new(egui::Id::unique("rc_call_previews"))
        .order(egui::Order::Middle)
        .fixed_pos(pos2(stage.right() - 28.0 - W, stage.top() + 12.0))
        .show(&ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for item in cx.view.call_ui.previews.list.iter().rev() {
                let enter = crate::ui::motion::since(&ctx, item.from, crate::ui::motion::BASE);
                let out = if fade > 0.0 { ((item.until - now) / fade).clamp(0.0, 1.0) as f32 } else { 1.0 };
                let (rect, resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let label = if item.name == HIDDEN { HIDDEN.to_owned() } else if item.text.is_empty() { format!("New message from {}", item.name) } else { format!("New message from {}: {}", item.name, item.text) };
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                if resp.hovered() || resp.has_focus() {
                    hovered.push(item.id);
                }
                open_chat |= resp.clicked();
                next = next.min(if now < item.until - fade { item.until - fade } else { now });
                let a = enter * out;
                let rect = rect.translate(vec2(0.0, 8.0 * (1.0 - enter)));
                let card = ui.painter().clone();
                let fill = if resp.hovered() || resp.has_focus() { BUTTON.lerp_to_gamma(egui::Color32::WHITE, 0.06) } else { BUTTON };
                card.rect_filled(rect, 10, fill.gamma_multiply(a));
                let edge = if crate::theme::is_high_contrast(&cx.theme.colors) { FG_MUTED } else { cx.theme.tokens().rule };
                card.rect_stroke(rect, 10, egui::Stroke::new(1.0, edge.gamma_multiply(a)), egui::StrokeKind::Inside);
                if resp.has_focus() {
                    card.rect_stroke(rect, 10, egui::Stroke::new(2.0, cx.theme.tokens().focus.gamma_multiply(a)), egui::StrokeKind::Inside);
                }
                let av = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(32.0, 32.0));
                match &item.avatar {
                    Some(url) => crate::ui::sidebar::user_avatar_at(ui, cx.images, url, av, false, a, (item.user, &item.name)),
                    None => crate::ui::images::paint_initial(&card, av, 16.0, item.user.0, &item.name, true),
                }
                let tx = rect.left() + 54.0;
                let max = W - 54.0 - 12.0;
                let name = one_line(ui, item.name.as_str(), bold(13.0), FG.gamma_multiply(a), max);
                let top = rect.top() + if item.text.is_empty() { (H - name.size().y) / 2.0 } else { 9.0 };
                card.galley(pos2(tx, top), name, FG);
                if !item.text.is_empty() {
                    let body = one_line(ui, item.text.as_str(), egui::FontId::proportional(13.0), FG_MUTED.gamma_multiply(a), max);
                    card.galley(pos2(tx, rect.top() + 28.0), body, FG_MUTED);
                }
            }
        });
    for item in &mut cx.view.call_ui.previews.list {
        if hovered.contains(&item.id) {
            item.until = now + SHOWN_FOR;
        }
    }
    if open_chat {
        cx.view.call_ui.chat = true;
        cx.view.call_ui.previews.list.clear();
    } else if next < f64::MAX {
        // Frames at the start of the fade and all through it; at rest nothing repaints.
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attachment, User};

    fn msg(id: u64, author: u64, kind: u8, content: &str) -> Message {
        Message { id: Id(id), kind, content: content.into(), author: User { id: Id(author), ..Default::default() }, ..Default::default() }
    }

    /// A snowflake for `ms` since the Unix epoch.
    fn flake(ms: u64, n: u64) -> u64 {
        ((ms - Id::DISCORD_EPOCH_MS) << 22) | n
    }

    #[test]
    fn only_new_plain_messages_of_others_show() {
        let now = Id::DISCORD_EPOCH_MS + 1_000_000_000;
        let msgs = vec![
            msg(flake(now - 60_000, 0), 5, 0, "old"),
            msg(flake(now - 3_000, 1), 5, 0, "hello"),
            msg(flake(now - 2_000, 2), 9, 0, "mine"),
            msg(flake(now - 1_500, 3), 6, 0, "blocked"),
            msg(flake(now - 1_000, 4), 5, 7, "joined"),
            msg(flake(now - 500, 5), 5, 19, "a reply"),
        ];
        let shown = fresh(&msgs, Id(0), now, Some(Id(9)), |u| u == Id(6));
        assert_eq!(shown.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["hello", "a reply"], "oldest first");
        let after = fresh(&msgs, msgs[1].id, now, Some(Id(9)), |_| false);
        assert_eq!(after.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["blocked", "a reply"], "only those after the last seen");
    }

    #[test]
    fn a_summary_is_one_line_and_names_what_is_attached() {
        assert_eq!(summary(&msg(1, 1, 0, ""), "a

b   c"), "a b c");
        let mut m = msg(1, 1, 0, "");
        assert_eq!(summary(&m, ""), "");
        m.attachments = vec![Attachment::default()];
        assert_eq!(summary(&m, ""), "Sent an attachment");
        m.attachments = vec![Attachment::default(), Attachment::default()];
        assert_eq!(summary(&m, ""), "Sent 2 attachments");
        let long = summary(&msg(1, 1, 0, ""), &"x".repeat(500));
        assert_eq!(long.chars().count(), TEXT_MAX + 1);
        assert!(long.ends_with('…'));
    }
}
