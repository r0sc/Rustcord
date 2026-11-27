//! Right-click menu of a text field (extra-003): Cut, Copy, Paste and Select all, for the field
//! whose `TextEdit` response is `resp` and whose text is `text`. Cut and Copy wait for a
//! selection. `ui::composer` uses it for the box, the tray's name and alt text and the pickers'
//! search fields; any other field takes one line: `text_menu(ui, &resp, &mut text)`.

use super::super::messages::{menu_item, menu_setup, MenuIcon};
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{PointerButton, ViewportCommand};
use std::ops::Range;

/// The chars of `text` in `sel`, and `text` without them.
fn cut_out(text: &str, sel: &Range<usize>) -> (String, String) {
    let byte = |i: usize| text.char_indices().nth(i).map_or(text.len(), |(b, _)| b);
    let (a, b) = (byte(sel.start), byte(sel.end));
    (text[a..b].to_owned(), format!("{}{}", &text[..a], &text[b..]))
}

pub(in crate::ui) fn text_menu(ui: &mut egui::Ui, resp: &egui::Response, text: &mut String) {
    let ctx = ui.ctx().clone();
    let id = resp.id;
    let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
    let kept = id.with("rc_menu_selection");
    // egui's field moves the caret on any press, also a right one; the selection the user
    // sees stays, as in Discord.
    if resp.hovered() && ui.input(|i| i.pointer.button_pressed(PointerButton::Secondary)) {
        if let Some(sel) = ctx.data(|d| d.get_temp::<CCursorRange>(kept)).filter(|r| !r.is_empty()) {
            state.cursor.set_char_range(Some(sel));
            state.clone().store(&ctx, id);
            ctx.request_repaint();
        }
    } else if let Some(sel) = state.cursor.char_range() {
        ctx.data_mut(|d| d.insert_temp(kept, sel));
    }
    let len = text.chars().count();
    let sel = state.cursor.char_range().map(|r| r.as_sorted_char_range()).map(|r| r.start.0.min(len)..r.end.0.min(len)).filter(|r| !r.is_empty());
    resp.context_menu(|ui| {
        menu_setup(ui);
        let text_color = ui.visuals().text_color();
        let (mut cut, mut copy) = (false, false);
        ui.add_enabled_ui(sel.is_some(), |ui| {
            cut = menu_item(ui, "Cut", MenuIcon::Glyph(""), text_color);
            copy = menu_item(ui, "Copy", MenuIcon::Glyph(""), text_color);
        });
        let paste = menu_item(ui, "Paste", MenuIcon::Glyph(""), text_color);
        let all = ui.add_enabled_ui(len > 0, |ui| menu_item(ui, "Select all", MenuIcon::Glyph(""), text_color)).inner;
        if let (true, Some(sel)) = (cut || copy, &sel) {
            let (picked, rest) = cut_out(text, sel);
            ctx.copy_text(picked);
            if cut {
                *text = rest;
                state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(sel.start))));
                state.clone().store(&ctx, id);
            }
        }
        if all {
            state.cursor.set_char_range(Some(CCursorRange::select_all_str(text)));
            state.clone().store(&ctx, id);
        }
        // The system clipboard answers with a paste event for the field that has the focus.
        if paste {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
        }
        if cut || copy || paste || all {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.request_repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_takes_chars_not_bytes() {
        assert_eq!(cut_out("hé€llo", &(1..3)), ("é€".to_owned(), "hllo".to_owned()));
        assert_eq!(cut_out("abc", &(0..3)), ("abc".to_owned(), String::new()));
        assert_eq!(cut_out("abc", &(3..3)), (String::new(), "abc".to_owned()));
    }
}
