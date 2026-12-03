//! The member list of a thread: who is in it, one row per person (the guild list shows everyone
//! on the server, which says nothing here). With Manage Threads a row has Remove from thread on
//! hover. The people (once the gateway list exists) come from `GET /channels/{t}/thread-members` through a reply slot the
//! backend fills and wakes the UI for; the list loads when the thread opens and again when its
//! member count changes. `RUSTCORD_NAV_DEMO=thread-members` (offline only) lists the cached users
//! instead of asking Discord.

use super::{PAD, ROW_H, fade_edges, flat_fades, group_row, member_row, skeleton};
use crate::backend::{Command, SocialCommand, ThreadPeopleReply, ThreadPerson};
use crate::model::{Id, User};
use crate::ui::messages::{Pal, icon_button, small_button};
use crate::ui::{UiCx, sidebar};
use egui::{Layout, Rect, pos2, vec2};

/// Where the open thread's list is kept (egui memory: nothing else has to know).
fn state_id() -> egui::Id {
    egui::Id::unique("rc_thread_people")
}

/// The list of one thread: asked for, on its way, or here.
#[derive(Clone)]
struct View {
    thread: Id,
    /// The thread's `member_count` when it was asked for; a change asks again.
    count: Option<u32>,
    reply: ThreadPeopleReply,
    people: Option<Result<Vec<ThreadPerson>, String>>,
}

/// Whether the selected channel is a thread, whose member list is this one.
pub(super) fn is_thread(state: &crate::state::AppState) -> bool {
    state.selected_channel.and_then(|c| state.channels.get(&c)).is_some_and(|c| c.is_thread())
}

/// Only the offline demo shows the panel for now; see below.
pub(super) fn available(_state: &crate::state::AppState) -> bool {
    if crate::config::offline_mode() {
        return sidebar::nav_demo("thread-members");
    }
    // The official client lists a thread's people over the gateway (op 37, THREAD_MEMBER_LIST_UPDATE);
    // the REST list is refused for user accounts, so online the guild list stays until that is built.
    false
}

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, thread: Id) {
    let ctx = ui.ctx().clone();
    let count = cx.state.channels.get(&thread).and_then(|c| c.member_count);
    let mut view = ctx.data(|d| d.get_temp::<View>(state_id())).filter(|v| v.thread == thread);
    // The answer, if it came.
    if let Some(v) = view.as_mut() {
        let done = v.reply.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if done.is_some() {
            v.people = done;
        }
    }
    // Asked again when the count changed (someone joined, left or was removed) and the last
    // answer is in.
    let stale = view.as_ref().is_some_and(|v| v.count != count && matches!(v.people, Some(Ok(_))));
    if view.is_none() || stale {
        view = Some(ask(cx, thread, count));
    }
    let Some(mut v) = view else { return };
    let (manage, me) = (cx.state.channels.get(&thread).is_some_and(|t| can_remove(cx.state, t)), cx.state.me.as_ref().map(|u| u.id));
    let (mut removed, mut retry) = (None, false);
    match &v.people {
        None => skeleton(ui, cx),
        Some(Err(e)) => {
            let pal = Pal::new(cx.theme);
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(PAD);
                ui.label(egui::RichText::new(e).color(pal.danger));
            });
            ui.horizontal(|ui| {
                ui.add_space(PAD);
                if small_button(ui, &pal, "Retry", pal.text).clicked() {
                    retry = true;
                }
            });
        }
        Some(Ok(people)) if people.is_empty() => {
            sidebar::empty_state(ui, cx, 48.0, "Nobody has joined this thread yet.");
        }
        Some(Ok(people)) => {
            let pal = Pal::new(cx.theme);
            let guild = cx.state.channels.get(&thread).and_then(|t| t.guild_id);
            let flat = flat_fades(ui, cx);
            let rows: Vec<(User, bool)> = people.iter().map(|p| (user_of(cx, p), manage && Some(p.user_id) != me)).collect();
            let out = egui::ScrollArea::vertical().id_salt(("thread_members", thread)).auto_shrink(false).show_rows(ui, crate::theme::row_h(ROW_H), rows.len() + 1, |ui, range| {
                for i in range {
                    let Some(i) = i.checked_sub(1) else {
                        group_row(ui, cx, "Thread members", count.map_or(rows.len(), |n| n as usize).max(rows.len()));
                        continue;
                    };
                    let (user, can_remove) = &rows[i];
                    let top = ui.cursor().min;
                    member_row(ui, cx, guild, user, None, None);
                    let row = Rect::from_min_size(top, vec2(ui.min_rect().width().max(ui.available_width()), crate::theme::row_h(ROW_H)));
                    if *can_remove && ui.rect_contains_pointer(row) && remove_button(ui, &pal, row).clicked() {
                        removed = Some(user.id);
                    }
                }
            });
            fade_edges(ui, cx, &out, flat);
        }
    }
    if retry {
        v = ask(cx, thread, count);
    }
    if let (Some(user_id), Some(Ok(people))) = (removed, v.people.as_mut()) {
        // Gone at once; a failure comes back as a toast and the next count change reloads.
        people.retain(|p| p.user_id != user_id);
        cx.cmd.send(Command::Social(SocialCommand::RemoveThreadMember { thread_id: thread, user_id }));
    }
    ctx.data_mut(|d| d.insert_temp(state_id(), v));
}

/// Remove from thread: Manage Threads, or the creator of a private thread (an archived thread
/// takes no changes).
fn can_remove(state: &crate::state::AppState, thread: &crate::model::Channel) -> bool {
    let private = thread.kind == crate::model::channel_type::PRIVATE_THREAD && thread.owner_id.is_some_and(|o| state.is_me(o));
    !thread.is_archived() && (state.thread_rights(thread).manage || private)
}

/// A person's user: the answer's, else the cached one, else a stand-in that names the id.
fn user_of(cx: &UiCx<'_>, p: &ThreadPerson) -> User {
    p.user.clone().or_else(|| cx.state.users.get(&p.user_id).cloned()).unwrap_or_else(|| User { id: p.user_id, username: "Unknown user".into(), ..Default::default() })
}

/// The 24 px Remove from thread button at the row's right end, over the row.
fn remove_button(ui: &mut egui::Ui, pal: &Pal, row: Rect) -> egui::Response {
    let at = Rect::from_center_size(pos2(row.right() - PAD - 12.0, row.center().y), vec2(24.0, 24.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(Layout::top_down(egui::Align::Center)));
    icon_button(&mut child, pal, "×", "Remove from thread", 24.0, false, pal.danger)
}

/// Starts the list: the request, or (the offline demo) the cached users.
fn ask(cx: &mut UiCx<'_>, thread: Id, count: Option<u32>) -> View {
    let reply = ThreadPeopleReply::default();
    let mut v = View { thread, count, reply: reply.clone(), people: None };
    if crate::config::offline_mode() {
        let mut ids: Vec<Id> = cx.state.users.keys().copied().collect();
        ids.sort();
        v.people = Some(Ok(ids.into_iter().map(|user_id| ThreadPerson { user_id, user: None }).collect()));
    } else {
        cx.cmd.send(Command::Social(SocialCommand::FetchThreadMembers { thread_id: thread, reply }));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_is_for_threads_only() {
        use crate::model::{Channel, channel_type};
        let mut s = crate::state::AppState::default();
        let ch = |id, kind| Channel { id: Id(id), kind, ..Default::default() };
        s.channels.insert(Id(1), ch(1, channel_type::GUILD_TEXT));
        s.channels.insert(Id(2), ch(2, channel_type::PUBLIC_THREAD));
        s.selected_channel = Some(Id(1));
        assert!(!is_thread(&s));
        s.selected_channel = Some(Id(2));
        assert!(is_thread(&s));
    }

    #[test]
    fn only_a_private_threads_creator_or_a_moderator_removes_people() {
        use crate::model::{Channel, ThreadMetadata, User, channel_type};
        let mut s = crate::state::AppState::default();
        s.me = Some(User { id: Id(1), ..Default::default() });
        let thread = |kind, owner, archived| Channel {
            kind,
            owner_id: Some(Id(owner)),
            thread_metadata: Some(ThreadMetadata { archived, ..Default::default() }),
            ..Default::default()
        };
        assert!(can_remove(&s, &thread(channel_type::PRIVATE_THREAD, 1, false)), "my private thread");
        assert!(!can_remove(&s, &thread(channel_type::PRIVATE_THREAD, 2, false)), "someone else's");
        assert!(!can_remove(&s, &thread(channel_type::PUBLIC_THREAD, 1, false)), "public: Manage Threads only");
        assert!(!can_remove(&s, &thread(channel_type::PRIVATE_THREAD, 1, true)), "archived");
    }
}
