//! Keyboard message mode. With nothing focused, Up/Down pick a message of the open chat (the
//! newest first, or Tab onto the list); then R replies, E edits (own), Q quotes, P pins or unpins and
//! Backspace deletes (each after the menu's question; Shift+P skips it), + opens the reaction picker for it, Alt+Enter marks it unread, Ctrl+C copies its text, Esc or a click leaves.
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
    React,
}

/// What may be done to the focused message (the menu's own conditions).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Facts {
    pub reply: bool,
    pub edit: bool,
    pub quote: bool,
    pub pin: bool,
    pub delete: bool,
    pub react: bool,
}

/// The action of a key press, if the message allows it.
pub(super) fn action(key: egui::Key, mods: egui::Modifiers, f: Facts) -> Option<Act> {
    use egui::Key::{Backspace, Delete, E, Enter, P, Plus, Q, R};
    let plain = !mods.any();
    match key {
        R if plain && f.reply => Some(Act::Reply),
        E if plain && f.edit => Some(Act::Edit),
        Q if plain && f.quote => Some(Act::Quote),
        P if (plain || mods == egui::Modifiers::SHIFT) && f.pin => Some(Act::Pin),
        Backspace | Delete if plain && f.delete => Some(Act::Delete),
        // `+` is Shift+= on many layouts, a plain key on others.
        Plus if (plain || mods == egui::Modifiers::SHIFT) && f.react => Some(Act::React),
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
    ctx.memory(|m| m.focused().is_none_or(is_stop)) && calm(ctx, cx, memo)
}

/// `free` without the focus rule: no modal, popup, menu, picker, inline edit, confirmation or lightbox.
fn calm(ctx: &egui::Context, cx: &UiCx<'_>, memo: &Memo) -> bool {
    ctx.memory(|m| m.top_modal_layer().is_none()) && !egui::Popup::is_any_open(ctx)
        && memo.menu.is_none()
        && memo.picker.is_none()
        && cx.view.editing.is_none()
        && cx.view.confirm_delete.is_none()
        && cx.view.media_ui.items.is_empty()
        && !ctx.input(|i| i.pointer.any_down())
}

/// How far Page Up / Page Down scroll: a screen less a few lines, at least 80 points.
fn page_step(view_h: f32) -> f32 {
    (view_h * 0.9).max(80.0)
}

/// Page Up / Page Down scroll the list a page, from the message box too (Discord does); in any other
/// text field the keys stay the field's. Taken before the box sees them.
fn page(ui: &egui::Ui, cx: &UiCx<'_>, lc: &Lcx, memo: &Memo) {
    let ctx = ui.ctx();
    let composer = crate::ui::tabs::composer_id(ctx, lc.ch);
    if !ctx.memory(|m| m.focused().is_none_or(|f| is_stop(f) || Some(f) == composer)) || !calm(ctx, cx, memo) {
        return;
    }
    let (up, down) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp), i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)));
    let step = page_step(if memo.view_h > 0.0 { memo.view_h } else { ui.clip_rect().height() });
    // A positive delta moves the content down: towards older messages.
    match (up, down) {
        (true, false) => ui.scroll_with_delta(egui::vec2(0.0, step)),
        (false, true) => ui.scroll_with_delta(egui::vec2(0.0, -step)),
        _ => {}
    }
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
    if mine && cx.state.selected_channel.is_some() {
        page(ui, cx, lc, memo);
    }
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
    let facts = Facts {
        reply: lc.can_send && !system,
        edit: own && !system && msg.can_edit(),
        quote: lc.can_send && !system && !msg.fallback_text().trim().is_empty(),
        pin: lc.can_pin && !system,
        delete: menu::can_delete(own, menu::is_moderator(cx.state, lc), msg.kind),
        react: lc.can_react && !system,
    };
    let Some((key, mods)) = key else {
        let text = msg.fallback_text();
        if !text.is_empty() {
            ctx.copy_text(text);
            cx.view.toast("Copied", false);
        }
        return true;
    };
    let Some(act) = action(key, mods, facts) else { return false };
    match act {
        Act::Reply => cx.view.reply_to = Some((lc.ch, id, crate::plugins::chat::reply_ping(cx.state, lc.ch, id))),
        Act::Edit => menu::start_edit(cx, lc.ch, id, &msg.content),
        Act::Quote => composer::queue_quote(ctx, lc.ch, &msg.fallback_text()),
        Act::Pin => super::super::pins::toggle_pin(cx, lc.ch, id, msg.pinned, mods.shift),
        Act::Delete => cx.view.confirm_delete = Some((lc.ch, id)),
        Act::MarkUnread => {
            menu::mark_unread(cx, lc.ch, id);
            memo.bar_closed = false;
        }
        // The list opens the picker under the message once it knows where the row is.
        Act::React => memo.react_key = Some(id),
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

    #[test]
    fn a_page_is_most_of_the_screen_and_never_tiny() {
        assert_eq!(page_step(1000.0), 900.0);
        assert_eq!(page_step(40.0), 80.0);
    }

    const ALL: Facts = Facts { reply: true, edit: true, quote: true, pin: true, delete: true, react: true };

    #[test]
    fn keys_map_to_actions_the_message_allows() {
        assert_eq!(action(Key::R, M::NONE, ALL), Some(Act::Reply));
        assert_eq!(action(Key::E, M::NONE, ALL), Some(Act::Edit));
        assert_eq!(action(Key::Q, M::NONE, ALL), Some(Act::Quote));
        assert_eq!(action(Key::P, M::NONE, ALL), Some(Act::Pin));
        assert_eq!(action(Key::Backspace, M::NONE, ALL), Some(Act::Delete));
        assert_eq!(action(Key::Delete, M::NONE, ALL), Some(Act::Delete));
        assert_eq!(action(Key::Enter, M::ALT, ALL), Some(Act::MarkUnread));
        assert_eq!((action(Key::Plus, M::NONE, ALL), action(Key::Plus, M::SHIFT, ALL)), (Some(Act::React), Some(Act::React)));
        assert_eq!(action(Key::Plus, M::NONE, Facts { react: false, ..ALL }), None, "no Add Reactions here");
        assert_eq!(action(Key::Plus, M::CTRL, ALL), None, "Ctrl++ zooms");
        assert_eq!(action(Key::P, M::SHIFT, ALL), Some(Act::Pin), "Shift+P pins without the question");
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
