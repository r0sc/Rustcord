//! Keyboard message mode. With nothing focused, Up/Down pick a message of the open chat (the
//! newest first, or Tab onto the list); then R replies, E edits (own), Q quotes, P pins, Backspace deletes (after the
//! usual confirmation), Alt+Enter marks it unread, Ctrl+C copies its text, Esc or a click leaves.
//! The decisions (`step`, `action`) are pure and tested; `handle` reads the keys and acts.

use super::*;

/// What a key does to the focused message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Reply,
    Edit,
    Quote,
    Pin,
    Delete,
    MarkUnread,
}

/// What may be done to the focused message (the menu's own conditions).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Facts {
    pub reply: bool,
    pub edit: bool,
    pub quote: bool,
    pub pin: bool,
    pub delete: bool,
}

/// The action of a key press, if the message allows it.
pub(super) fn action(key: egui::Key, mods: egui::Modifiers, f: Facts) -> Option<Act> {
    use egui::Key::{Backspace, Delete, E, Enter, P, Q, R};
    let plain = !mods.any();
    match key {
        R if plain && f.reply => Some(Act::Reply),
        E if plain && f.edit => Some(Act::Edit),
        Q if plain && f.quote => Some(Act::Quote),
        P if plain && f.pin => Some(Act::Pin),
        Backspace | Delete if plain && f.delete => Some(Act::Delete),
        Enter if mods.alt && !mods.ctrl && !mods.shift => Some(Act::MarkUnread),
        _ => None,
    }
}

/// The message after one step up (towards older) or down from `current` among the focusable
/// `ids` (oldest first). Up from nothing lands on the newest; up at the oldest stays; down from
/// the newest leaves (None).
pub(super) fn step(ids: &[Id], current: Option<Id>, up: bool) -> Option<Id> {
    let at = current.and_then(|c| ids.iter().position(|i| *i == c));
    match (at, up) {
        (None, true) => ids.last().copied(),
        (None, false) => None,
        (Some(i), true) => ids.get(i.saturating_sub(1)).copied(),
        (Some(i), false) => ids.get(i + 1).copied(),
    }
}

/// Which list owns the keys while the mode is on (`false` = the open chat, `true` = the thread panel).
fn owner_id() -> egui::Id {
    egui::Id::unique("rc_msg_kbd_owner")
}

/// The list's Tab stop: focused, the list walks messages (Tab from the composer lands on it).
pub(super) fn stop_id(panel: bool) -> egui::Id {
    egui::Id::unique("rc_msg_kbd_stop").with(panel)
}

pub(super) fn is_stop(id: egui::Id) -> bool {
    id == stop_id(false) || id == stop_id(true)
}

/// Whether Up/Down and the letters may be taken: nothing has focus but the list's own Tab stop
/// (not the composer, not a button), no popup, modal, confirmation, inline edit or lightbox is up.
fn free(ctx: &egui::Context, cx: &UiCx<'_>, memo: &Memo) -> bool {
    ctx.memory(|m| m.focused().is_none_or(is_stop) && m.top_modal_layer().is_none()) && !egui::Popup::is_any_open(ctx)
        && memo.menu.is_none()
        && memo.picker.is_none()
        && cx.view.editing.is_none()
        && cx.view.confirm_delete.is_none()
        && cx.view.media_ui.items.is_empty()
        && !ctx.input(|i| i.pointer.any_down())
}

/// The messages the mode can land on: shown rows, not folded (blocked, hidden words).
fn focusable(cx: &UiCx<'_>, lc: &Lcx, memo: &Memo) -> Vec<Id> {
    shown(cx.state, lc.ch)
        .iter()
        .filter(|m| !crate::plugins::chat::hide_message(cx.state, m))
        .filter(|m| rows::folded(cx.state, m, &memo.unhidden).is_none())
        .filter(|m| !(hidden_word(cx, m) && !memo.unhidden.contains(&m.id)))
        .map(|m| m.id)
        .collect()
}

/// Reads this pass's keys for the list `lc` and acts. Returns true when the focused message
/// moved (the list scrolls it into view).
pub(super) fn handle(ui: &egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, memo: &mut Memo, pointer_over: bool) -> bool {
    let ctx = ui.ctx();
    demo(ctx, cx, lc, memo);
    // The Tab stop: a widget with no look (the focused message is the mark) that Tab reaches.
    let stop = stop_id(lc.panel);
    ui.interact(ui.clip_rect(), stop, egui::Sense::focusable_noninteractive());
    let tabbed = ctx.memory(|m| m.has_focus(stop));
    let owner = ctx.data(|d| d.get_temp::<bool>(owner_id()));
    if memo.kbd.is_some() && owner != Some(lc.panel) {
        // The other list took the keys.
        memo.kbd = None;
    }
    // A click leaves; so does a message that is gone or a mode that cannot run now.
    let gone = memo.kbd.is_some_and(|k| !shown(cx.state, lc.ch).iter().any(|m| m.id == k));
    if memo.kbd.is_some() && (gone || ctx.input(|i| i.pointer.any_pressed()) || !free(ctx, cx, memo)) {
        memo.kbd = None;
        release(ctx, lc);
        ctx.request_repaint();
    }
    // The main chat takes the keys unless the pointer is over the thread panel's list.
    let mut moved = false;
    let mine = match owner {
        _ if tabbed => true,
        Some(o) => o == lc.panel,
        None => pointer_over || !lc.panel,
    };
    if !mine || !free(ctx, cx, memo) || cx.state.selected_channel.is_none() {
        return false;
    }
    if tabbed && memo.kbd.is_none() {
        memo.kbd = focusable(cx, lc, memo).last().copied();
        ctx.data_mut(|d| d.insert_temp(owner_id(), lc.panel));
        ctx.request_repaint();
        moved = memo.kbd.is_some();
    }
    let events = ctx.input(|i| i.events.clone());
    let mut acted = false;
    for e in &events {
        match e {
            egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } if memo.kbd.is_some() => {
                memo.kbd = None;
                composer::focus_box(ctx, lc.ch);
                ctx.request_repaint();
            }
            egui::Event::Key { key: key @ (egui::Key::ArrowUp | egui::Key::ArrowDown), pressed: true, modifiers, .. } if !modifiers.any() => {
                let next = step(&focusable(cx, lc, memo), memo.kbd, *key == egui::Key::ArrowUp);
                if next != memo.kbd {
                    moved = next.is_some();
                    memo.kbd = next;
                    ctx.request_repaint();
                }
                if next.is_some() {
                    ctx.data_mut(|d| d.insert_temp(owner_id(), lc.panel));
                } else {
                    ctx.data_mut(|d| d.remove_temp::<bool>(owner_id()));
                }
            }
            egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } if memo.kbd.is_some() => {
                if let Some(id) = memo.kbd {
                    acted |= act_on(ctx, cx, lc, memo, id, Some((*key, *modifiers)));
                }
            }
            // A character that is no action starts a message: the composer gets it (it runs before this
            // list, so the character goes through the hand-off) and the focus.
            egui::Event::Text(t) if memo.kbd.is_some() && !acted && !t.trim().is_empty() => {
                memo.kbd = None;
                composer::queue_text(ctx, lc.ch, t);
                ctx.request_repaint();
            }
            egui::Event::Copy => {
                if let Some(id) = memo.kbd {
                    acted |= act_on(ctx, cx, lc, memo, id, None);
                }
            }
            _ => {}
        }
    }
    if memo.kbd.is_none() {
        release(ctx, lc);
    }
    moved
}

/// The mode is over: the Tab stop gives the focus up (the composer or the action takes it).
fn release(ctx: &egui::Context, lc: &Lcx) {
    ctx.memory_mut(|m| m.surrender_focus(stop_id(lc.panel)));
}

/// `RUSTCORD_MSG_DEMO=kbd`: once, the second newest message is the focused one.
fn demo(ctx: &egui::Context, cx: &UiCx<'_>, lc: &Lcx, memo: &mut Memo) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !lc.panel && super::demo("kbd") && memo.kbd.is_none() && !DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let ids = focusable(cx, lc, memo);
        memo.kbd = ids.len().checked_sub(2).map(|i| ids[i]);
        ctx.data_mut(|d| d.insert_temp(owner_id(), false));
        // The composer holds the focus after opening; the mode needs it free.
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
}

/// `key` None is Ctrl+C (copy). Each action is what the menu entry does; false when the key is none.
fn act_on(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx, memo: &mut Memo, id: Id, key: Option<(egui::Key, egui::Modifiers)>) -> bool {
    let Some(msg) = shown(cx.state, lc.ch).iter().find(|m| m.id == id).cloned() else { return false };
    let system = !normal_kind(msg.kind);
    let own = lc.me == Some(msg.author.id);
    let moderator = lc.guild_id.is_some() && cx.state.channel_permissions(lc.ch) & perm::MANAGE_MESSAGES != 0;
    let facts = Facts {
        reply: lc.can_send && !system,
        edit: own && !system && msg.can_edit(),
        quote: lc.can_send && !system && !msg.content.trim().is_empty(),
        pin: lc.can_pin && !system,
        // The menu's rule: mine, or anyone's with Manage Messages; not calls, renames or the starter.
        delete: (own || moderator) && !matches!(msg.kind, 1..=5 | 21),
    };
    let Some((key, mods)) = key else {
        if !msg.content.is_empty() {
            ctx.copy_text(msg.content.clone());
            cx.view.toast("Copied", false);
        }
        return true;
    };
    let Some(act) = action(key, mods, facts) else { return false };
    match act {
        Act::Reply => cx.view.reply_to = Some((lc.ch, id, crate::plugins::chat::reply_ping(cx.state, lc.ch, id))),
        Act::Edit => {
            cx.view.edit_text = msg.content.clone();
            cx.view.editing = Some((lc.ch, id));
        }
        Act::Quote => composer::queue_quote(ctx, lc.ch, &msg.content),
        Act::Pin => {
            let (channel_id, message_id) = (lc.ch, id);
            let cmd = if msg.pinned { ChatCommand::UnpinMessage { channel_id, message_id } } else { ChatCommand::PinMessage { channel_id, message_id } };
            cx.cmd.send(Command::Chat(cmd));
        }
        Act::Delete => cx.view.confirm_delete = Some((lc.ch, id)),
        Act::MarkUnread => {
            // As the menu's "Mark unread": my read position moves to just before the message and
            // automatic acks pause until I leave or send.
            if let Some((target, mention_count)) = cx.state.mark_unread(lc.ch, id) {
                cx.view.pending_acks.remove(&lc.ch);
                cx.state.unread_marker = Some((lc.ch, target));
                if cx.settings.send_read_acks {
                    cx.cmd.send(Command::Chat(ChatCommand::MarkUnread { channel_id: lc.ch, message_id: target, mention_count }));
                }
                memo.bar_closed = false;
            }
        }
    }
    // The composer or the inline box takes over the keys; the mode ends with the action (not on Pin).
    if !matches!(act, Act::Pin | Act::MarkUnread) {
        memo.kbd = None;
    }
    ctx.request_repaint();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers as M};

    const ALL: Facts = Facts { reply: true, edit: true, quote: true, pin: true, delete: true };

    #[test]
    fn keys_map_to_actions_the_message_allows() {
        assert_eq!(action(Key::R, M::NONE, ALL), Some(Act::Reply));
        assert_eq!(action(Key::E, M::NONE, ALL), Some(Act::Edit));
        assert_eq!(action(Key::Q, M::NONE, ALL), Some(Act::Quote));
        assert_eq!(action(Key::P, M::NONE, ALL), Some(Act::Pin));
        assert_eq!(action(Key::Backspace, M::NONE, ALL), Some(Act::Delete));
        assert_eq!(action(Key::Delete, M::NONE, ALL), Some(Act::Delete));
        assert_eq!(action(Key::Enter, M::ALT, ALL), Some(Act::MarkUnread));
        // Not allowed, or with a modifier (Ctrl+R reloads, Ctrl+E is search in some themes): nothing.
        assert_eq!(action(Key::E, M::NONE, Facts { edit: false, ..ALL }), None, "not my message");
        assert_eq!(action(Key::R, M::NONE, Facts::default()), None);
        assert_eq!(action(Key::R, M::CTRL, ALL), None);
        assert_eq!(action(Key::Enter, M::NONE, ALL), None);
        assert_eq!(action(Key::Enter, M::ALT | M::SHIFT, ALL), None);
    }

    #[test]
    fn up_and_down_walk_the_messages() {
        let ids = [Id(1), Id(2), Id(3)];
        assert_eq!(step(&ids, None, true), Some(Id(3)), "up from nothing: the newest");
        assert_eq!(step(&ids, None, false), None, "down from nothing: nothing");
        assert_eq!(step(&ids, Some(Id(3)), true), Some(Id(2)));
        assert_eq!(step(&ids, Some(Id(1)), true), Some(Id(1)), "the oldest stays");
        assert_eq!(step(&ids, Some(Id(2)), false), Some(Id(3)));
        assert_eq!(step(&ids, Some(Id(3)), false), None, "down from the newest leaves");
        assert_eq!(step(&ids, Some(Id(9)), true), Some(Id(3)), "a vanished message starts over");
        assert_eq!(step(&[], None, true), None);
    }
}
