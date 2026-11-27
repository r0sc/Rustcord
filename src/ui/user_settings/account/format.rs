//! The formatting bar over the About me box (social-020): Bold, Italic, Underline, Strikethrough,
//! Spoiler, Code and Link wrap the selection in Discord's markdown; Ctrl+B and Ctrl+U do the same
//! for the first and third. Ctrl+I stays the Inbox key (the chat box takes it only while it has
//! a selection; this box is a settings field).

use crate::ui::icons::Icon;
use crate::ui::messages::{Pal, icon_button, vector_button};
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Key, Modifiers, TextEdit};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
    Code,
    Link,
}

impl Mark {
    const ALL: [Mark; 7] = [Mark::Bold, Mark::Italic, Mark::Underline, Mark::Strike, Mark::Spoiler, Mark::Code, Mark::Link];

    fn tip(self) -> &'static str {
        match self {
            Mark::Bold => "Bold (Ctrl+B)",
            Mark::Italic => "Italic",
            Mark::Underline => "Underline (Ctrl+U)",
            Mark::Strike => "Strikethrough",
            Mark::Spoiler => "Spoiler",
            Mark::Code => "Code",
            Mark::Link => "Link",
        }
    }
}

/// `text` with the chars `sel` marked up, and the chars that stay selected. Nothing selected: an
/// empty pair with the caret in it. A link becomes `[text](https://)` with the address selected.
pub(super) fn apply(text: &str, sel: Range<usize>, mark: Mark) -> (String, Range<usize>) {
    let len = text.chars().count();
    let (a, b) = (sel.start.min(len), sel.end.min(len).max(sel.start.min(len)));
    let byte = |i: usize| text.char_indices().nth(i).map_or(text.len(), |(b, _)| b);
    let (head, mid, tail) = (&text[..byte(a)], &text[byte(a)..byte(b)], &text[byte(b)..]);
    let pair = |m: &str| (format!("{head}{m}{mid}{m}{tail}"), a + m.chars().count()..b + m.chars().count());
    match mark {
        Mark::Bold => pair("**"),
        Mark::Italic => pair("*"),
        Mark::Underline => pair("__"),
        Mark::Strike => pair("~~"),
        Mark::Spoiler => pair("||"),
        Mark::Code => pair("`"),
        Mark::Link => {
            let url = "https://";
            let start = b + 3;
            (format!("{head}[{mid}]({url}){tail}"), start..start + url.chars().count())
        }
    }
}

/// The bar, then the box. `max` chars: a mark that would not fit changes nothing. Returns the box's
/// response. The selection comes from the box's stored state, so a click on a button (which takes
/// the focus) still marks what was selected.
pub(super) fn bio_box(ui: &mut egui::Ui, pal: &Pal, text: &mut String, max: usize) -> egui::Response {
    let id = ui.make_persistent_id("rc_about_me");
    let ctx = ui.ctx().clone();
    let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
    let mut mark = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for m in Mark::ALL {
            let hot = pal.text;
            let clicked = match m {
                Mark::Bold => icon_button(ui, pal, "B", m.tip(), 28.0, false, hot),
                Mark::Italic => icon_button(ui, pal, "I", m.tip(), 28.0, false, hot),
                Mark::Underline => icon_button(ui, pal, "U", m.tip(), 28.0, false, hot),
                Mark::Strike => icon_button(ui, pal, "S", m.tip(), 28.0, false, hot),
                Mark::Spoiler => vector_button(ui, pal, Icon::EyeOff, m.tip(), 28.0, false, hot),
                Mark::Code => vector_button(ui, pal, Icon::Code, m.tip(), 28.0, false, hot),
                Mark::Link => vector_button(ui, pal, Icon::Link, m.tip(), 28.0, false, hot),
            }
            .clicked();
            if clicked {
                mark = Some(m);
            }
        }
    });
    // Ctrl+B / Ctrl+U while the box has the focus.
    if ctx.memory(|m| m.has_focus(id)) {
        ctx.input_mut(|i| {
            for (key, m) in [(Key::B, Mark::Bold), (Key::U, Mark::Underline)] {
                if !i.modifiers.shift && !i.modifiers.alt && i.consume_key(Modifiers::COMMAND, key) {
                    mark = Some(m);
                }
            }
        });
    }
    if let Some(m) = mark {
        let sel = state.cursor.char_range().map_or(0..0, |r| {
            let s = r.as_sorted_char_range();
            s.start.0..s.end.0
        });
        let (out, keep) = apply(text, sel, m);
        if out.chars().count() <= max {
            *text = out;
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(keep.start), CCursor::new(keep.end))));
            state.store(&ctx, id);
            ctx.memory_mut(|mem| mem.request_focus(id));
        }
    }
    ui.add(TextEdit::multiline(text).id(id).char_limit(max).desired_rows(4).desired_width(f32::INFINITY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_wrap_the_selection_and_keep_it_selected() {
        assert_eq!(apply("hello brave world", 6..11, Mark::Bold), ("hello **brave** world".into(), 8..13));
        assert_eq!(apply("hello brave world", 6..11, Mark::Spoiler), ("hello ||brave|| world".into(), 8..13));
        assert_eq!(apply("hello brave world", 6..11, Mark::Strike), ("hello ~~brave~~ world".into(), 8..13));
        assert_eq!(apply("", 0..0, Mark::Italic), ("**".into(), 1..1), "an empty pair, caret inside");
        assert_eq!(apply("héllo", 1..3, Mark::Code), ("h`él`lo".into(), 2..4), "chars, not bytes");
    }

    #[test]
    fn a_link_selects_its_address() {
        let (out, sel) = apply("see docs", 4..8, Mark::Link);
        assert_eq!(out, "see [docs](https://)");
        assert_eq!(out.chars().skip(sel.start).take(sel.end - sel.start).collect::<String>(), "https://");
        assert_eq!(apply("x", 5..9, Mark::Bold).0, "x****", "a selection past the end is clamped");
    }
}
