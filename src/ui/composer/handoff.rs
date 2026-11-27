//! What the message list hands to the composer (keyboard mode, messages/keys.rs): a quote of a
//! message as `> ` lines, and the focus when the user starts typing.

use super::*;

fn queue_id() -> egui::Id {
    egui::Id::unique("rc_composer_quote")
}

/// `> ` before every line of `content`, each line ending in a newline; empty for no text.
pub(in crate::ui) fn quoted(content: &str) -> String {
    content.trim().lines().map(|l| format!("> {l}\n")).collect()
}

fn text_id() -> egui::Id {
    egui::Id::unique("rc_composer_typed")
}

/// Keyboard mode ends on a typed character: the box of `ch` gets the focus and this text on its next pass.
pub(in crate::ui) fn queue_text(ctx: &egui::Context, ch: Id, text: &str) {
    ctx.data_mut(|d| d.insert_temp(text_id(), (ch, text.to_owned())));
    focus_box(ctx, ch);
}

/// Puts the quote of `content` into the box of `ch` on its next pass; never sends.
pub(in crate::ui) fn queue_quote(ctx: &egui::Context, ch: Id, content: &str) {
    let text = quoted(content);
    if !text.is_empty() {
        ctx.data_mut(|d| d.insert_temp(queue_id(), (ch, text)));
        ctx.request_repaint();
    }
}

fn box_id() -> egui::Id {
    egui::Id::unique("rc_composer_box_of")
}

/// The composer tells where its box is, every pass (`focus_box` needs it).
pub(super) fn note_box(ctx: &egui::Context, ch: Id, edit_id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(box_id().with(ch.0), edit_id));
}

/// Focuses the box of `ch` (keyboard mode: the user typed a character).
pub(in crate::ui) fn focus_box(ctx: &egui::Context, ch: Id) {
    if let Some(id) = ctx.data(|d| d.get_temp::<egui::Id>(box_id().with(ch.0))) {
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

/// Inserts a queued quote for `ch` at the cursor (on its own line) and focuses the box.
pub(super) fn take_quote(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, edit_id: egui::Id) {
    note_box(ctx, ch, edit_id);
    if let Some((_, text)) = ctx.data_mut(|d| d.remove_temp::<(Id, String)>(text_id()).filter(|q| q.0 == ch)) {
        insert_at_cursor(ctx, edit_id, cx.view.drafts.entry(ch).or_default(), &text);
    }
    if !ctx.data(|d| d.get_temp::<(Id, String)>(queue_id()).is_some_and(|q| q.0 == ch)) {
        return;
    }
    let Some((_, text)) = ctx.data_mut(|d| d.remove_temp::<(Id, String)>(queue_id())) else { return };
    let draft = cx.view.drafts.entry(ch).or_default();
    let lead = if draft.is_empty() || draft.ends_with('\n') { "" } else { "\n" };
    insert_at_cursor(ctx, edit_id, draft, &format!("{lead}{text}"));
}

#[cfg(test)]
mod tests {
    use super::quoted;

    #[test]
    fn every_line_gets_a_quote_mark() {
        assert_eq!(quoted("hello"), "> hello\n");
        assert_eq!(quoted("a\n\nb"), "> a\n> \n> b\n");
        assert_eq!(quoted("  \n "), "");
    }
}
