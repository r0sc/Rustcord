//! Edit thread / Edit post, Pin post and Delete thread / Delete post, from the thread menu (sidebar
//! row, Threads popout, forum card, the panel's "…"). One `PATCH /channels/{thread}` carries the
//! changed fields: name, hide time, slowmode, who may invite (private threads), lock and a post's
//! tags; pinning sends the post's `flags`; delete is `DELETE /channels/{thread}`. What each row
//! may do follows `AppState::thread_rights` (Manage Threads, or the creator for the plain edits).
//! The dialog is drawn by `threads::track` every frame, with the context it was opened from.

use super::*;
use crate::backend::{AccountCommand, ChannelPatch};
use crate::model::ForumTag;
use crate::state::account::OpState;

/// Post flag PINNED; forum flag REQUIRE_TAG.
const PINNED: u64 = 1 << 1;
const REQUIRE_TAG: u64 = 1 << 4;
const MAX_TAGS: usize = 5;
/// Discord's default until a private thread says otherwise.
const INVITABLE_DEFAULT: bool = true;

/// The open Edit dialog's drafts.
#[derive(Debug)]
pub(in crate::ui) struct EditThread {
    thread: Id,
    ctx: egui::Context,
    name: String,
    archive: u32,
    slowmode: u32,
    invitable: bool,
    locked: bool,
    tags: Vec<Id>,
}

impl EditThread {
    fn new(ctx: egui::Context, ch: &Channel) -> Self {
        let meta = ch.thread_metadata.as_ref();
        EditThread {
            thread: ch.id,
            ctx,
            name: ch.name.clone().unwrap_or_default(),
            archive: valid_archive(meta.map_or(0, |m| m.auto_archive_duration), 4320),
            slowmode: ch.rate_limit_per_user,
            invitable: meta.and_then(|m| m.invitable).unwrap_or(INVITABLE_DEFAULT),
            locked: meta.is_some_and(|m| m.locked),
            tags: ch.applied_tags.clone(),
        }
    }

    /// The fields that differ from `ch`; slowmode and lock only when `manage`.
    fn patch(&self, ch: &Channel, manage: bool) -> ChannelPatch {
        let meta = ch.thread_metadata.as_ref();
        let name = self.name.trim();
        let mut tags = self.tags.clone();
        let (mut old, mut new) = (ch.applied_tags.clone(), self.tags.clone());
        old.sort_unstable();
        new.sort_unstable();
        tags.truncate(MAX_TAGS);
        ChannelPatch {
            name: (name != ch.name.as_deref().unwrap_or_default()).then(|| name.to_owned()),
            auto_archive_duration: (self.archive != valid_archive(meta.map_or(0, |m| m.auto_archive_duration), 4320)).then_some(self.archive),
            slowmode: (manage && self.slowmode != ch.rate_limit_per_user).then_some(self.slowmode),
            invitable: (ch.kind == channel_type::PRIVATE_THREAD && self.invitable != meta.and_then(|m| m.invitable).unwrap_or(INVITABLE_DEFAULT)).then_some(self.invitable),
            locked: (manage && self.locked != meta.is_some_and(|m| m.locked)).then_some(self.locked),
            applied_tags: (old != new).then_some(tags),
            ..ChannelPatch::default()
        }
    }
}

/// Picks or drops `tag` in `tags`: at most five, a moderated tag only by a moderator, and a
/// required tag (`require`) can't be dropped as the last one. False = refused.
fn toggle_tag(tags: &mut Vec<Id>, tag: &ForumTag, moderator: bool, require: bool) -> bool {
    if let Some(i) = tags.iter().position(|t| *t == tag.id) {
        if require && tags.len() == 1 {
            return false;
        }
        tags.remove(i);
        return true;
    }
    if tags.len() >= MAX_TAGS || (tag.moderated && !moderator) {
        return false;
    }
    tags.push(tag.id);
    true
}

fn post(state: &AppState, ch: &Channel) -> bool {
    ch.parent_id.and_then(|p| state.channels.get(&p)).is_some_and(|p| matches!(p.kind, channel_type::GUILD_FORUM | channel_type::GUILD_MEDIA))
}

/// `RUSTCORD_THREAD_DEMO=edit` (offline only, with a thread in the sidebar): opens Edit thread for
/// the first thread the sidebar draws, once. Called by `sidebar_rows`.
pub(in crate::ui) fn demo(ui: &egui::Ui, cx: &mut UiCx<'_>, t: Id) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !crate::config::offline_mode() || std::env::var("RUSTCORD_THREAD_DEMO").as_deref() != Ok("edit") || DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Some(ch) = known(cx.state, t) {
        cx.view.threads_ui.edit = Some(EditThread::new(ui.ctx().clone(), ch));
    }
}

/// The menu rows for thread `t`: Edit, Pin / Unpin (posts, moderators), Delete.
pub(in crate::ui) fn menu_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, t: Id) {
    let Some(ch) = known(cx.state, t).cloned() else { return };
    let rights = cx.state.thread_rights(&ch);
    if !rights.edit && !rights.delete {
        return;
    }
    let pal = Pal::new(cx.theme);
    let is_post = post(cx.state, &ch);
    let noun = if is_post { "post" } else { "thread" };
    ui.separator();
    if rights.edit && menu_item(ui, &format!("Edit {noun}"), MenuIcon::Icon(Icon::Edit), pal.text) {
        cx.view.threads_ui.edit = Some(EditThread::new(ui.ctx().clone(), &ch));
    }
    if rights.manage {
        let locked = ch.thread_metadata.as_ref().is_some_and(|m| m.locked);
        let label = format!("{} {noun}", if locked { "Unlock" } else { "Lock" });
        if menu_item(ui, &label, MenuIcon::Icon(if locked { Icon::Unlock } else { Icon::Lock }), pal.text) {
            let patch = ChannelPatch { locked: Some(!locked), ..ChannelPatch::default() };
            cx.cmd.send(Command::Account(AccountCommand::UpdateChannel { channel_id: t, patch }));
        }
    }
    if is_post && rights.manage {
        let pinned = ch.flags & PINNED != 0;
        if menu_item(ui, if pinned { "Unpin post" } else { "Pin post" }, MenuIcon::Icon(Icon::Pin), pal.text) {
            let patch = ChannelPatch { flags: Some(ch.flags ^ PINNED), ..ChannelPatch::default() };
            cx.cmd.send(Command::Account(AccountCommand::UpdateChannel { channel_id: t, patch }));
        }
    }
    if rights.delete && menu_item(ui, &format!("Delete {noun}"), MenuIcon::Icon(Icon::Trash), pal.danger) {
        let name = ch.name.clone().unwrap_or_default();
        let body = format!("This deletes {name} and every message in it for everyone. You can't undo this.");
        cx.view.confirm(format!("Delete {name}?"), body, format!("Delete {noun}"), Command::Account(AccountCommand::DeleteChannel { channel_id: t }));
    }
}

fn toggle_row(ui: &mut egui::Ui, pal: &Pal, label: &str, tip: &str, on: &mut bool, enabled: bool) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width() - 56.0);
            ui.add(Label::new(RichText::new(label).color(if enabled { pal.text } else { pal.muted })).selectable(false));
            ui.add(Label::new(RichText::new(tip).size(pal.meta()).color(pal.muted)).wrap().selectable(false));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r = ui.add_enabled_ui(enabled, |ui| super::super::server_menu::switch(ui, pal, on)).inner;
            if !enabled {
                r.on_hover_text("You need the Manage Threads permission.");
            }
        });
    });
}

/// Draws the open dialog (from `track`, every frame); drops it once saved or closed.
pub(in crate::ui) fn show(cx: &mut UiCx<'_>) {
    let Some(mut e) = cx.view.threads_ui.edit.take() else { return };
    let Some(ch) = known(cx.state, e.thread).cloned() else { return };
    let rights = cx.state.thread_rights(&ch);
    if !rights.edit {
        return;
    }
    let ctx = e.ctx.clone();
    let pal = Pal::new(cx.theme);
    let theme = cx.theme.clone();
    let is_post = post(cx.state, &ch);
    let forum = ch.parent_id.and_then(|p| cx.state.channels.get(&p)).cloned();
    let (tags, require) = forum.as_ref().map_or((Vec::new(), false), |f| (f.available_tags.clone(), f.flags & REQUIRE_TAG != 0));
    let patch = e.patch(&ch, rights.manage);
    let op = AccountCommand::UpdateChannel { channel_id: e.thread, patch: ChannelPatch::default() }.op();
    let status = cx.state.account.ops.get(&op).cloned();
    if matches!(status, Some(OpState::Done(_))) {
        cx.state.account.ops.remove(&op);
        return;
    }
    let busy = status == Some(OpState::Pending);
    let valid = (1..=100).contains(&e.name.trim().chars().count()) && (!require || !is_post || !e.tags.is_empty());
    let changed = patch != ChannelPatch::default();
    let esc = !cx.view.dialog_open() && !busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let title = if is_post { "Edit post" } else { "Edit thread" };
    let mut enter = false;
    let resp = dialog_closable(&ctx, &theme, "rc_edit_thread", 442.0, title, !busy, |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            field_label(ui, &pal, if is_post { "Post title" } else { "Thread name" });
            let edit = ui.add(TextEdit::singleline(&mut e.name).char_limit(100).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            field_label(ui, &pal, "Hide after inactivity");
            super::super::server_menu::choice(ui, "rc_edit_thread_archive", &mut e.archive, &ARCHIVE_AFTER);
            field_label(ui, &pal, "Slowmode");
            ui.add_enabled_ui(rights.manage, |ui| super::super::server_menu::choice(ui, "rc_edit_thread_slowmode", &mut e.slowmode, &super::super::server_settings::SLOWMODE))
                .response
                .on_disabled_hover_text("You need the Manage Threads permission.");
            if ch.kind == channel_type::PRIVATE_THREAD {
                toggle_row(ui, &pal, "Allow members to invite others", "Otherwise only moderators can add people.", &mut e.invitable, true);
            }
            toggle_row(ui, &pal, if is_post { "Lock post" } else { "Lock thread" }, if is_post { "Only moderators can unarchive a locked post." } else { "Only moderators can unarchive a locked thread." }, &mut e.locked, rights.manage);
            if is_post && !tags.is_empty() {
                field_label(ui, &pal, "Tags");
                ui.horizontal_wrapped(|ui| {
                    for t in &tags {
                        let on = e.tags.contains(&t.id);
                        let locked = t.moderated && !rights.manage && !on;
                        let r = ui.add_enabled_ui(!locked, |ui| super::super::forum::tag_pill(ui, &pal, &super::super::forum::tag_label(t), on)).inner;
                        let r = if locked { r.on_hover_text("Only moderators can add this tag.") } else { r };
                        if r.clicked() {
                            toggle_tag(&mut e.tags, t, rights.manage, require);
                        }
                    }
                });
                let hint = if require { "At least one tag, up to five." } else { "Up to five." };
                ui.add(Label::new(RichText::new(hint).size(pal.meta()).color(pal.muted)).selectable(false));
            }
        });
        if let Some(OpState::Failed(msg)) = &status {
            ui.add(Label::new(RichText::new(msg).size(pal.meta()).color(pal.danger)).wrap().selectable(true));
        }
        dialog_buttons(ui, &theme, if busy { "Saving…" } else { "Save" }, false, changed && valid && !busy)
    });
    let go = resp.inner == Some(true) || (enter && changed && valid && !busy);
    if go {
        let cmd = AccountCommand::UpdateChannel { channel_id: e.thread, patch };
        if cx.state.account_check(&cmd).is_ok() && cx.state.account.begin(op) {
            cx.cmd.send(Command::Account(cmd));
        }
    } else if !busy && (esc || resp.inner == Some(false) || resp.should_close()) {
        cx.state.account.ops.remove(&op);
        return;
    }
    cx.view.threads_ui.edit = Some(e);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(kind: u8) -> Channel {
        Channel {
            id: Id(9),
            kind,
            name: Some("plans".into()),
            rate_limit_per_user: 5,
            thread_metadata: Some(crate::model::ThreadMetadata { auto_archive_duration: 1440, invitable: Some(false), ..Default::default() }),
            applied_tags: vec![Id(1), Id(2)],
            ..Default::default()
        }
    }

    #[test]
    fn an_untouched_dialog_changes_nothing() {
        let ch = thread(channel_type::PRIVATE_THREAD);
        let e = EditThread::new(egui::Context::default(), &ch);
        assert_eq!(e.patch(&ch, true), ChannelPatch::default());
        assert_eq!(e.patch(&ch, false), ChannelPatch::default());
    }

    #[test]
    fn a_thread_without_metadata_is_untouched_too() {
        let ch = Channel { thread_metadata: None, ..thread(channel_type::PUBLIC_THREAD) };
        let e = EditThread::new(egui::Context::default(), &ch);
        assert_eq!(e.patch(&ch, true).auto_archive_duration, None);
    }

    #[test]
    fn only_changed_fields_go_out_and_moderator_fields_need_manage() {
        let ch = thread(channel_type::PRIVATE_THREAD);
        let mut e = EditThread::new(egui::Context::default(), &ch);
        (e.name, e.archive, e.slowmode, e.invitable, e.locked, e.tags) = ("  new  ".into(), 10_080, 30, true, true, vec![Id(2), Id(3)]);
        let p = e.patch(&ch, true);
        assert_eq!(p.name.as_deref(), Some("new"));
        assert_eq!((p.auto_archive_duration, p.slowmode, p.invitable, p.locked), (Some(10_080), Some(30), Some(true), Some(true)));
        assert_eq!(p.applied_tags, Some(vec![Id(2), Id(3)]));
        let p = e.patch(&ch, false);
        assert_eq!((p.slowmode, p.locked), (None, None), "the creator can't lock or set slowmode");
        // Tags in another order are the same tags; invitable only exists on private threads.
        e.tags = vec![Id(2), Id(1)];
        assert_eq!(e.patch(&ch, true).applied_tags, None);
        let public = thread(channel_type::PUBLIC_THREAD);
        let mut e = EditThread::new(egui::Context::default(), &public);
        e.invitable = true;
        assert_eq!(e.patch(&public, true).invitable, None);
    }

    #[test]
    fn tags_stop_at_five_keep_a_required_one_and_leave_moderated_ones_to_moderators() {
        let tag = |id: u64, moderated| ForumTag { id: Id(id), moderated, ..Default::default() };
        let mut t = vec![Id(1)];
        assert!(!toggle_tag(&mut t, &tag(1, false), false, true), "the last required tag stays");
        assert!(toggle_tag(&mut t, &tag(1, false), false, false));
        assert!(t.is_empty());
        assert!(!toggle_tag(&mut t, &tag(2, true), false, false), "moderated, not a moderator");
        assert!(toggle_tag(&mut t, &tag(2, true), true, false));
        for id in 3..=6 {
            assert!(toggle_tag(&mut t, &tag(id, false), false, false));
        }
        assert_eq!(t.len(), 5);
        assert!(!toggle_tag(&mut t, &tag(7, false), true, false), "a sixth");
    }
}
