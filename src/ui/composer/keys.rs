//! The box's keys (chat-001, app-017): Ctrl+B / I / U wrap the selection in `**`, `*`, `__`;
//! Ctrl+E and Ctrl+G toggle the emoji and GIF pickers, Ctrl+Shift+U opens the file dialog. They act
//! on the box that has the focus (Ctrl+E and Ctrl+G also while the picker's own field has it).
//! Ctrl+I is Inbox's default key: while the box has a selection, an input hook takes the press
//! before the title bar's inbox button can see it.
//! Shift+PageUp jumps to the oldest unread message of the open channel and Ctrl+Shift+E marks the
//! top Inbox unread read (`chat_keys`, from `user_settings/app.rs` `global_keys`, before any field).
//! Test hook: `RUSTCORD_MSG_DEMO=select` fills the box and selects "brave".

use super::super::pickers::Tab;
use super::super::UiCx;
use crate::model::Id;
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Event, Key, Modifiers};
use std::ops::Range;

/// What a key asked of the box besides editing its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Picker(Tab),
    Upload,
}

/// `text` with `marker` around the chars `sel`, and the chars that stay selected (the wrapped
/// text, so a second key wraps it again). Nothing selected: an empty pair with the caret in it.
pub(super) fn wrap(text: &str, sel: Range<usize>, marker: &str) -> (String, Range<usize>) {
    let len = text.chars().count();
    let (a, b) = (sel.start.min(len), sel.end.min(len).max(sel.start.min(len)));
    let byte = |i: usize| text.char_indices().nth(i).map_or(text.len(), |(b, _)| b);
    let n = marker.chars().count();
    let out = format!("{}{marker}{}{marker}{}", &text[..byte(a)], &text[byte(a)..byte(b)], &text[byte(b)..]);
    (out, a + n..b + n)
}

fn marker(key: Key) -> Option<&'static str> {
    match key {
        Key::B => Some("**"),
        Key::I => Some("*"),
        Key::U => Some("__"),
        _ => None,
    }
}

/// Plain Ctrl+`key` (no Shift or Alt: Ctrl+Shift+U is another key).
fn chord(i: &mut egui::InputState, key: Key) -> bool {
    !i.modifiers.shift && !i.modifiers.alt && i.consume_key(Modifiers::COMMAND, key)
}

/// Memory keys: the box that has a selection (set by `note_selection`), and a Ctrl+I press the
/// input hook took for it.
fn selected_id() -> egui::Id {
    egui::Id::unique("rc_composer_selected")
}

fn italic_id() -> egui::Id {
    egui::Id::unique("rc_composer_italic")
}

/// Takes Ctrl+I out of the raw input while the focused box has a selection, so it italicises
/// instead of toggling the inbox.
struct ItalicHook;

impl egui::Plugin for ItalicHook {
    fn debug_name(&self) -> &'static str {
        "rc_composer_italic"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some(id) = ctx.data(|d| d.get_temp::<egui::Id>(selected_id())) else { return };
        if ctx.memory(|m| m.focused()) != Some(id) {
            return;
        }
        let n = input.events.len();
        input.events.retain(|e| !matches!(e, Event::Key { key: Key::I, modifiers, .. } if modifiers.command && !modifiers.shift && !modifiers.alt));
        if input.events.len() != n {
            ctx.data_mut(|d| d.insert_temp(italic_id(), id));
        }
    }
}

/// Tells the hook whether the box `edit_id` has the focus and a selection (call once per pass).
/// Also the About me box's (user_settings/account/format.rs), with `took_italic`.
pub(in crate::ui) fn note_selection(ctx: &egui::Context, edit_id: egui::Id) {
    ctx.add_plugin(ItalicHook);
    let selected = ctx.memory(|m| m.focused()) == Some(edit_id) && TextEditState::load(ctx, edit_id).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
    ctx.data_mut(|d| {
        if selected {
            d.insert_temp(selected_id(), edit_id);
        } else if d.get_temp::<egui::Id>(selected_id()) == Some(edit_id) {
            d.remove::<egui::Id>(selected_id());
        }
    });
}

/// Whether the hook took a Ctrl+I for the box `edit_id` this pass (then it italicises its selection).
pub(in crate::ui) fn took_italic(ctx: &egui::Context, edit_id: egui::Id) -> bool {
    ctx.data_mut(|d| {
        let hit = d.get_temp::<egui::Id>(italic_id());
        d.remove::<egui::Id>(italic_id());
        hit
    }) == Some(edit_id)
}

/// The keys of this pass for the box `edit_id` whose text is `draft`: wraps the selection, and
/// returns what needs the picker or the file dialog. `focused`: the box has the focus;
/// `picker`: its picker is open (its search field has the focus then).
pub(super) fn take(ctx: &egui::Context, edit_id: egui::Id, draft: &mut String, focused: bool, picker: bool, can_attach: bool) -> Option<Action> {
    if !focused && !picker {
        return None;
    }
    let (emoji, gif, sticker, upload, wrap_key) = ctx.input_mut(|i| {
        let upload = focused && can_attach && !i.modifiers.alt && i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::U);
        let wrapped = [Key::B, Key::I, Key::U].into_iter().find(|k| focused && !upload && chord(i, *k));
        (chord(i, Key::E), chord(i, Key::G), chord(i, Key::S), upload, wrapped)
    });
    let italic = took_italic(ctx, edit_id);
    if let Some(m) = wrap_key.and_then(marker).or(italic.then_some("*")) {
        let mut st = TextEditState::load(ctx, edit_id).unwrap_or_default();
        let len = draft.chars().count();
        let sel = st.cursor.char_range().map_or(len..len, |r| {
            let s = r.as_sorted_char_range();
            s.start.0..s.end.0
        });
        let (text, keep) = wrap(draft, sel, m);
        *draft = text;
        let caret = |i| CCursor::new(i);
        st.cursor.set_char_range(Some(CCursorRange::two(caret(keep.start), caret(keep.end))));
        st.store(ctx, edit_id);
    }
    match (emoji, gif, sticker, upload) {
        (true, ..) => Some(Action::Picker(Tab::Emoji)),
        (_, true, ..) => Some(Action::Picker(Tab::Gif)),
        (_, _, true, _) => Some(Action::Picker(Tab::Sticker)),
        (.., true) => Some(Action::Upload),
        _ => None,
    }
}

/// The first of `ids` (oldest first) after `read`, the last-read message itself when none is
/// loaded (a jump there loads the history around it).
fn oldest_unread(read: Id, ids: impl IntoIterator<Item = Id>) -> Id {
    ids.into_iter().find(|id| *id > read).unwrap_or(read)
}

/// Shift+PageUp: the oldest unread message of the open channel. Ctrl+Shift+E: the channel on top
/// of the Inbox's Unreads read. Taken from the input before any text field sees the key.
pub(in crate::ui) fn chat_keys(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    // Settings and other screens keep the keys (Shift+PageUp selects in their text fields).
    if cx.view.settings_open || cx.view.screen != super::super::Screen::Main {
        return;
    }
    let (oldest, top) = ctx.input_mut(|i| (i.consume_key(Modifiers::SHIFT, Key::PageUp), i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::E)));
    if oldest && let Some(ch) = cx.state.selected_channel {
        match cx.state.unread_marker.filter(|(c, _)| *c == ch) {
            Some((_, read)) => {
                let first = oldest_unread(read, cx.state.messages.get(&ch).into_iter().flat_map(|c| c.msgs.iter().map(|m| m.id)));
                super::super::messages::jump_to(ctx, cx, ch, first);
            }
            None => cx.view.toast("No unread messages here", false),
        }
    }
    if top {
        match cx.state.unread_channels().first().copied() {
            Some(ch) => {
                let hash = if cx.state.channels.get(&ch).is_some_and(|c| c.guild_id.is_some()) { "#" } else { "" };
                let name = format!("{hash}{}", cx.state.channel_name(ch));
                super::super::sidebar::mark_read(cx, [ch]);
                cx.view.toast(format!("Marked {name} as read"), false);
            }
            None => cx.view.toast("Your Inbox has no unread channels", false),
        }
    }
}

/// `RUSTCORD_MSG_DEMO=select`: "brave" selected in the box, once.
pub(super) fn demo_select(ctx: &egui::Context, edit_id: egui::Id, draft: &mut String) {
    if !super::demo("select") || ctx.cumulative_frame_nr() != 10 {
        return;
    }
    "hello brave new world".clone_into(draft);
    let mut st = TextEditState::load(ctx, edit_id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(6), CCursor::new(11))));
    st.store(ctx, edit_id);
    ctx.memory_mut(|m| m.request_focus(edit_id));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One pass; the texture changes nobody uploads are dropped.
    fn run(ctx: &egui::Context, raw: egui::RawInput, f: impl FnMut(&mut egui::Ui)) {
        ctx.run_ui(raw, f).textures_delta.clear();
    }

    fn press(ctx: &egui::Context, key: Key, modifiers: Modifiers, f: impl FnOnce(&egui::Context)) {
        let mut raw = egui::RawInput::default();
        raw.events.push(Event::ModifiersChanged(modifiers));
        raw.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        let mut f = Some(f);
        run(ctx, raw, |ui| f.take().map_or((), |f| f(ui.ctx())));
    }

    #[test]
    fn the_oldest_unread_follows_the_read_mark() {
        let ids = [Id(5), Id(7), Id(9)];
        assert_eq!(oldest_unread(Id(5), ids), Id(7));
        assert_eq!(oldest_unread(Id(1), ids), Id(5));
        assert_eq!(oldest_unread(Id(9), ids), Id(9), "none loaded after it: the read mark itself");
        assert_eq!(oldest_unread(Id(3), []), Id(3));
    }

    #[test]
    fn wrapping_keeps_the_selection_on_the_text() {
        assert_eq!(wrap("hello brave world", 6..11, "**"), ("hello **brave** world".into(), 8..13));
        // The wrapped text stays selected, so a second key nests.
        assert_eq!(wrap("a **b** c", 4..5, "*"), ("a ***b*** c".into(), 5..6));
        // Nothing selected: an empty pair, the caret inside; ends and multibyte text.
        assert_eq!(wrap("ab", 1..1, "__"), ("a____b".into(), 3..3));
        assert_eq!(wrap("", 0..0, "*"), ("**".into(), 1..1));
        assert_eq!(wrap("äö€", 1..3, "*"), ("ä*ö€*".into(), 2..4));
        assert_eq!(wrap("ab", 5..9, "*"), ("ab**".into(), 3..3), "out of range clamps");
    }

    #[test]
    fn keys_wrap_and_ask_for_pickers() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("box");
        let mut draft = "hello brave world".to_owned();
        let mut st = TextEditState::default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(6), CCursor::new(11))));
        st.store(&ctx, id);
        // Not focused, no picker: nothing is taken.
        press(&ctx, Key::B, Modifiers::COMMAND, |c| assert_eq!(take(c, id, &mut draft, false, false, true), None));
        assert_eq!(draft, "hello brave world");
        press(&ctx, Key::B, Modifiers::COMMAND, |c| assert_eq!(take(c, id, &mut draft, true, false, true), None));
        assert_eq!(draft, "hello **brave** world");
        press(&ctx, Key::U, Modifiers::COMMAND, |c| _ = take(c, id, &mut draft, true, false, true));
        assert_eq!(draft, "hello **__brave__** world");
        press(&ctx, Key::E, Modifiers::COMMAND, |c| assert_eq!(take(c, id, &mut draft, true, false, true), Some(Action::Picker(Tab::Emoji))));
        // The picker's own field has the focus: its keys still work, text keys do not.
        press(&ctx, Key::G, Modifiers::COMMAND, |c| assert_eq!(take(c, id, &mut draft, false, true, true), Some(Action::Picker(Tab::Gif))));
        press(&ctx, Key::S, Modifiers::COMMAND, |c| assert_eq!(take(c, id, &mut draft, false, true, true), Some(Action::Picker(Tab::Sticker))));
        press(&ctx, Key::B, Modifiers::COMMAND, |c| assert_eq!(take(c, id, &mut draft, false, true, true), None));
        assert_eq!(draft, "hello **__brave__** world");
        let upload = Modifiers::COMMAND | Modifiers::SHIFT;
        press(&ctx, Key::U, upload, |c| assert_eq!(take(c, id, &mut draft, true, false, true), Some(Action::Upload)));
        press(&ctx, Key::U, upload, |c| assert_eq!(take(c, id, &mut draft, true, false, false), None, "no ATTACH_FILES: no dialog"));
        assert_eq!(draft, "hello **__brave__** world", "Ctrl+Shift+U is not underline");
    }

    #[test]
    fn ctrl_i_goes_to_the_box_with_a_selection_not_to_the_inbox() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("box");
        let mut draft = "hi there".to_owned();
        // A focused text field with "hi" selected.
        run(&ctx, egui::RawInput::default(), |ui| {
            ui.add(egui::TextEdit::multiline(&mut draft).id(id)).request_focus();
        });
        let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(2))));
        st.store(&ctx, id);
        run(&ctx, egui::RawInput::default(), |ui| {
            ui.add(egui::TextEdit::multiline(&mut draft).id(id));
            note_selection(ui.ctx(), id);
        });
        let key = |ctrl: bool| egui::RawInput {
            events: vec![Event::Key { key: Key::I, physical_key: None, pressed: true, repeat: false, modifiers: if ctrl { Modifiers::COMMAND } else { Modifiers::NONE } }],
            ..Default::default()
        };
        let mut hook = ItalicHook;
        let mut plain = key(false);
        egui::Plugin::input_hook(&mut hook, &ctx, &mut plain);
        assert_eq!(plain.events.len(), 1, "a bare I is left alone");
        let mut ctrl = key(true);
        egui::Plugin::input_hook(&mut hook, &ctx, &mut ctrl);
        assert!(ctrl.events.is_empty(), "Ctrl+I is taken for the box");
        run(&ctx, egui::RawInput::default(), |ui| {
            ui.add(egui::TextEdit::multiline(&mut draft).id(id));
            assert_eq!(take(ui.ctx(), id, &mut draft, true, false, true), None);
        });
        assert_eq!(draft, "*hi* there");
        // Without a selection the hook leaves the press to the inbox.
        ctx.data_mut(|d| d.remove::<egui::Id>(selected_id()));
        let mut ctrl = key(true);
        egui::Plugin::input_hook(&mut hook, &ctx, &mut ctrl);
        assert_eq!(ctrl.events.len(), 1);
    }
}
