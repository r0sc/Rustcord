//! The Inbox "For you" tab: Discord's notification center (friend accepts and requests, reactions,
//! notices). The list is asked for when the tab opens (not again within 30 s) and on Refresh, never on
//! a timer. Unconfirmed against a live account: the endpoint and the item shapes (`model::Notice`).
//! Accept on a friend request uses the usual one-request path; read marks stay on this device.

use super::super::messages::{Pal, icon_button, small_button};
use super::super::sidebar::empty_state;
use super::super::{UiCx, bold};
use crate::backend::{Command, ContextLocation, SocialCommand};
use crate::model::relationship_type::INCOMING;
use crate::model::{Id, Notice, NoticeKind};
use egui::{Align, Frame, Label, Layout, Margin, RichText, Sense, vec2};

/// What a click on a row asked for, done after the list is drawn.
enum Act {
    Read(String),
    Jump(Id, Id),
    Accept(Id),
}

/// Asks for the list: a request to Discord, or (offline demo) nothing, keeping what is shown.
fn ask(cx: &mut UiCx<'_>) {
    if crate::config::offline_mode() {
        cx.state.social.notices.loading = false;
    } else {
        cx.cmd.send(Command::Social(SocialCommand::FetchNotices));
    }
}

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal) {
    let now = std::time::Instant::now();
    if cx.state.social.notices.open(now) {
        ask(cx);
    }
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.horizontal(|ui| {
        ui.add(Label::new(RichText::new("Friend accepts, reactions and notices").size(pal.meta()).color(pal.muted)).selectable(false));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let wait = cx.state.social.notices.loading;
            let refresh = ui.add_enabled_ui(!wait, |ui| small_button(ui, pal, "Refresh", pal.text).on_hover_text("Ask Discord again")).inner;
            if refresh.clicked() && cx.state.social.notices.refresh(now) {
                ask(cx);
            }
        });
    });
    let v = &cx.state.social.notices;
    if v.items.is_empty() {
        if v.loading {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| ui.spinner());
        } else if v.error.is_none() {
            empty_state(ui, cx, 48.0, "Nothing new for you.");
        }
    }
    let items = std::mem::take(&mut cx.state.social.notices.items);
    let mut acts = Vec::new();
    for (i, n) in items.iter().enumerate() {
        row(ui, cx, pal, n, i, now, &mut acts);
    }
    cx.state.social.notices.items = items;
    if let Some(e) = cx.state.social.notices.error.clone() {
        ui.add(Label::new(RichText::new(format!("Could not load: {e}")).color(pal.danger)).wrap());
    }
    for act in acts {
        match act {
            Act::Read(id) => cx.state.social.notices.mark_read(&id),
            Act::Jump(ch, mid) => {
                cx.view.inbox_open = false;
                super::super::messages::jump_to(ui.ctx(), cx, ch, mid);
            }
            // The Friends tab's accept path; one click is one request (the row shows it pending).
            Act::Accept(user_id) => {
                cx.state.social.notices.accept_started(user_id, now);
                super::super::friends::add_friend(cx, user_id, ContextLocation::Friends);
            }
        }
    }
}

fn row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, n: &Notice, i: usize, now: std::time::Instant, acts: &mut Vec<Act>) {
    let unread = !cx.state.social.notices.is_read(n);
    let name = n.user.as_ref().map(|u| cx.state.friend_name(u.id)).filter(|s| !s.is_empty());
    // Discord's own words carry markdown (**name**): drawn, not shown raw (the first line, up to two rows).
    let styled = (!n.text.is_empty()).then(|| {
        let look = super::super::markdown::oneline::Look { size: pal.size, color: pal.text, link: pal.link, code_bg: pal.tk.selected };
        let mut job = super::super::markdown::oneline::job(ui.ctx(), cx.state, None, &n.text, look);
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = false;
        job
    });
    let line = styled.as_ref().map_or_else(|| n.line(name.as_deref()), |j| j.text.clone());
    let when = n.at_ms.and_then(|ms| super::super::messages::local_at(ui.ctx(), ms)).map(|t| t.format("%d.%m.%Y %H:%M").to_string());
    let jump = n.channel_id.zip(n.message_id);
    let accept = n.user.as_ref().filter(|u| n.kind == NoticeKind::FriendRequest && cx.state.social.relationships.get(&u.id).is_some_and(|r| r.kind == INCOMING)).map(|u| u.id);
    let bg = ui.painter().add(egui::Shape::Noop);
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                match &n.user {
                    Some(u) => {
                        let label = name.as_deref().unwrap_or(&u.username);
                        super::super::images::avatar(ui, cx.images, &super::super::images::user_avatar_url(None, u, None, 64, false), 32.0, false, Some((u.id, label)));
                    }
                    // A notice from Discord itself: the app's own icon, not an empty circle.
                    None => match super::super::login::app_icon(ui.ctx()) {
                        Some(icon) => {
                            ui.add(egui::Image::new(&icon).fit_to_exact_size(vec2(32.0, 32.0)).corner_radius(8));
                        }
                        None => {
                            ui.allocate_space(vec2(32.0, 32.0));
                        }
                    },
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.set_max_width((ui.available_width() - 8.0).max(24.0));
                    if let Some(job) = styled {
                        ui.add(Label::new(job).selectable(false).wrap());
                    } else {
                        let weight = if unread { bold(pal.size) } else { egui::FontId::proportional(pal.size) };
                        ui.add(Label::new(RichText::new(&line).font(weight).color(pal.text)).selectable(false).wrap());
                    }
                    if let Some(w) = &when {
                        ui.add(Label::new(RichText::new(w).size(pal.meta()).color(pal.muted)).selectable(false));
                    }
                });
            });
        })
        .response
        .rect;
    // Registered after the content, so it wins the click anywhere on the row.
    let resp = ui.interact(rect, ui.make_persistent_id(("rc_notice", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = ui.rect_contains_pointer(rect);
    let fill = if hot { pal.surface.blend(pal.tint()) } else { egui::Color32::TRANSPARENT };
    ui.painter().set(bg, egui::Shape::rect_filled(rect, pal.card_radius(), fill));
    if unread {
        ui.painter().circle_filled(egui::pos2(rect.left() + 5.0, rect.top() + 26.0), 3.0, pal.tk.accent_ink);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, line.clone()));
    if hot {
        let bar = egui::Rect::from_min_max(rect.right_top() + vec2(-160.0, 6.0), rect.right_top() + vec2(-6.0, 30.0));
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Min)));
        bar.spacing_mut().item_spacing.x = 4.0;
        if unread && icon_button(&mut bar, pal, "✔", "Mark as read", 24.0, false, pal.text).clicked() {
            acts.push(Act::Read(n.id.clone()));
            return;
        }
        if let Some(user) = accept {
            // One click, one request: while it is out the button says so and does nothing.
            let left = cx.state.social.notices.accepting(user, now);
            if let Some(left) = left {
                ui.ctx().request_repaint_after(left);
            }
            let sent = bar.add_enabled_ui(left.is_none(), |ui| small_button(ui, pal, if left.is_some() { "Accepting…" } else { "Accept" }, pal.text)).inner;
            if left.is_none() && sent.clicked() {
                acts.push(Act::Accept(user));
                acts.push(Act::Read(n.id.clone()));
                return;
            }
        }
        if let Some((ch, mid)) = jump
            && small_button(&mut bar, pal, "Jump", pal.text).clicked()
        {
            acts.push(Act::Jump(ch, mid));
            acts.push(Act::Read(n.id.clone()));
            return;
        }
    }
    if resp.clicked() {
        acts.push(Act::Read(n.id.clone()));
        if let Some((ch, mid)) = jump {
            acts.push(Act::Jump(ch, mid));
        }
    }
}

/// Test hook `RUSTCORD_INBOX_DEMO=foryou` (with `RUSTCORD_OFFLINE`): opens the Inbox on this tab with
/// four made-up items from the cached people and messages. In memory only; sends nothing.
pub(super) fn demo(state: &mut crate::state::AppState, view: &mut super::super::ViewState) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DONE: AtomicBool = AtomicBool::new(false);
    if !crate::config::offline_mode() || std::env::var("RUSTCORD_INBOX_DEMO").as_deref() != Ok("foryou") || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let me = state.me.as_ref().map(|u| u.id);
    let mut people: Vec<_> = state.users.values().filter(|u| Some(u.id) != me).cloned().collect();
    people.sort_by_key(|u| u.id);
    let msg = state.selected_channel.and_then(|c| state.messages.get(&c)).and_then(|m| m.msgs.last()).map(|m| (m.channel_id, m.id));
    let now = chrono::Utc::now().timestamp_millis();
    let mut add = |id: &str, kind, user: Option<usize>, text: &str, ago_min: i64, read: bool, jump: Option<(Id, Id)>| {
        let user = user.and_then(|i| people.get(i).cloned());
        state.social.notices.add(Notice { id: id.into(), kind, user, text: text.into(), at_ms: Some(now - ago_min * 60_000), read, channel_id: jump.map(|j| j.0), message_id: jump.map(|j| j.1) });
    };
    add("1", NoticeKind::FriendAccepted, Some(0), "", 4, false, None);
    add("2", NoticeKind::FriendRequest, Some(1), "", 50, false, None);
    add("3", NoticeKind::Reaction, Some(2), "**Someone** reacted to your message", 190, false, msg);
    add("4", NoticeKind::Other, None, "Your account passed a safety check.", 3000, true, None);
    if let Some(u) = people.get(1) {
        state.social.relationships.insert(u.id, crate::model::Relationship { id: u.id, kind: INCOMING, ..Default::default() });
    }
    (view.inbox_open, view.inbox_ui.tab) = (true, super::Tab::ForYou);
}
