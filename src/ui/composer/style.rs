//! The text of the box while you type: bold, italics, underline, strikethrough, code, spoilers,
//! headings, links and mentions are drawn in their style with the markers (`**`) kept and dimmed,
//! as Discord's box does. It is only a layouter for the plain `TextEdit`: the galley holds the
//! very same characters in the same order, so the caret, selection, IME and undo behave exactly
//! as without it. Nothing here changes the draft or what is sent.
//!
//! The marks come from the message parser (`ui/markdown/parse.rs`), the same rules the chat
//! uses, so what looks bold here is bold when sent. shortcut: that module is private to
//! `markdown`, so it is compiled a second time here by path (dead code allowed) rather than
//! editing `markdown.rs`; make it `pub(in crate::ui)` there and replace this with a `use`.
//! OWNERSHIP: composer engineer.

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../markdown/parse.rs"]
mod parse;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Stroke};
use parse::{marks, Mark, MarkKind};

/// Colours and fonts of the styled box; `line_height` is the plain box's, so rows never jump.
#[derive(Clone)]
pub(super) struct Look {
    pub text: Color32,
    pub dim: Color32,
    pub link: Color32,
    pub code_bg: Color32,
    pub spoiler_bg: Color32,
    pub chip_fg: Color32,
    pub chip_bg: Color32,
    pub font: FontId,
    pub line_height: f32,
}

/// What one stretch of the text looks like (all the marks over it, combined).
#[derive(Clone, Copy, Default, PartialEq)]
struct Fmt {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    mono: bool,
    dim: bool,
    link: bool,
    muted: bool,
    code_bg: bool,
    spoiler_bg: bool,
    chip: bool,
}

impl Fmt {
    /// `m` over a stretch that is (`marker`) one of its markers or its content.
    fn add(&mut self, m: &Mark, marker: bool) {
        use MarkKind as K;
        self.dim |= marker;
        match m.kind {
            K::Bold | K::Heading => self.bold |= !marker,
            K::Italic => self.italic |= !marker,
            K::Underline => self.underline |= !marker,
            K::Strike => self.strike |= !marker,
            K::Code | K::CodeBlock => {
                self.mono |= !marker;
                self.code_bg = true;
            }
            K::Spoiler => self.spoiler_bg = true,
            K::Subtext => self.muted |= !marker,
            K::Link => self.link |= !marker,
            K::Token => self.chip = true,
            K::Marker => self.dim = true,
        }
    }

    fn format(self, look: &Look) -> TextFormat {
        let color = if self.chip {
            look.chip_fg
        } else if self.dim || self.muted {
            look.dim
        } else if self.link {
            look.link
        } else {
            look.text
        };
        let family = if self.mono {
            FontFamily::Monospace
        } else if self.bold {
            crate::theme::bold_family()
        } else {
            FontFamily::Proportional
        };
        // Code is a little smaller in chat; here the size stays, so the row height stays.
        let line = |on: bool| if on { Stroke::new(1.0, color) } else { Stroke::NONE };
        TextFormat {
            font_id: FontId::new(look.font.size, family),
            color,
            background: if self.chip {
                look.chip_bg
            } else if self.code_bg {
                look.code_bg
            } else if self.spoiler_bg {
                look.spoiler_bg
            } else {
                Color32::TRANSPARENT
            },
            italics: self.italic,
            underline: line(self.underline),
            strikethrough: line(self.strike),
            // Code keeps its own line box: pinned to the plain line height it sits higher than the text.
            line_height: if self.mono { None } else { Some(look.line_height) },
            ..Default::default()
        }
    }
}

/// `@name` / `#name` the person picked from a list (kept in the draft as readable text) as marks,
/// outside code.
fn named(text: &str, names: &[(String, String)], found: &[Mark]) -> Vec<Mark> {
    let in_code = |at: usize| found.iter().any(|m| matches!(m.kind, MarkKind::Code | MarkKind::CodeBlock) && (m.start..m.end).contains(&at));
    let mut out = Vec::new();
    for (readable, _) in names.iter().filter(|(r, _)| r.starts_with(['@', '#']) && r.len() > 1) {
        let mut from = 0;
        while let Some(at) = text[from..].find(readable.as_str()).map(|p| p + from) {
            let end = at + readable.len();
            // A whole word: not the start of a longer name ("@Al" inside "@Alice").
            let whole = !text[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
            if whole && !in_code(at) {
                out.push(Mark { start: at, end, open: 0, close: 0, kind: MarkKind::Token });
            }
            from = end;
        }
    }
    out
}

/// The styled text of `text`: one section per stretch with the same look, covering all of it.
pub(super) fn job(text: &str, look: &Look, names: &[(String, String)], wrap: f32) -> LayoutJob {
    let mut found = if text.is_empty() { Vec::new() } else { marks(text) };
    let more = named(text, names, &found);
    found.extend(more);
    let mut cuts = vec![0, text.len()];
    for m in &found {
        cuts.extend([m.start, (m.start + m.open).min(m.end), m.end.saturating_sub(m.close).max(m.start), m.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut job = LayoutJob { wrap: egui::text::TextWrapping::wrap_at_width(wrap), break_on_newline: true, ..Default::default() };
    // Like the plain box: a trailing space still shows (typing "a " moves the caret).
    job.keep_trailing_whitespace = true;
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut fmt = Fmt::default();
        for m in found.iter().filter(|m| m.start <= a && b <= m.end) {
            let marker = a < m.start + m.open || b > m.end - m.close;
            fmt.add(m, marker);
        }
        job.append(&text[a..b], 0.0, fmt.format(look));
    }
    if job.sections.is_empty() {
        job.append("", 0.0, Fmt::default().format(look));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        let c = |n: u8| Color32::from_rgb(n, n, n);
        Look { text: c(1), dim: c(2), link: c(3), code_bg: c(4), spoiler_bg: c(5), chip_fg: c(6), chip_bg: c(7), font: FontId::proportional(15.0), line_height: 20.0 }
    }

    /// (text, colour number, bold, italic, mono) of each section.
    fn parts(text: &str, names: &[(String, String)]) -> Vec<(String, u8, bool, bool, bool)> {
        let j = job(text, &look(), names, 400.0);
        assert_eq!(j.text, text, "the galley holds the draft, character for character");
        let mut end = 0;
        for s in &j.sections {
            assert_eq!(s.byte_range.start.0, end, "sections follow each other without gaps");
            end = s.byte_range.end.0;
        }
        assert_eq!(end, text.len());
        j.sections
            .iter()
            .map(|s| {
                let f = &s.format;
                (j.text[s.byte_range.start.0..s.byte_range.end.0].to_owned(), f.color.r(), f.font_id.family == crate::theme::bold_family(), f.italics, f.font_id.family == FontFamily::Monospace)
            })
            .collect()
    }

    #[test]
    fn markers_are_dim_and_the_content_is_styled() {
        let p = parts("a **b** c", &[]);
        assert_eq!(p, [("a ".into(), 1, false, false, false), ("**".into(), 2, false, false, false), ("b".into(), 1, true, false, false), ("**".into(), 2, false, false, false), (" c".into(), 1, false, false, false)]);
        let p = parts("**a *b***", &[]);
        assert!(p.iter().any(|s| s.0 == "b" && s.2 && s.3), "bold and italic together: {p:?}");
    }

    #[test]
    fn code_is_mono_with_its_ticks_and_links_are_link_coloured() {
        let p = parts("x `c*d*` https://a.example", &[]);
        assert!(p.iter().any(|s| s.0 == "c*d*" && s.4 && !s.3), "no italics inside code: {p:?}");
        assert!(p.iter().any(|s| s.0 == "https://a.example" && s.1 == 3));
    }

    #[test]
    fn picked_names_become_chips_outside_code_and_only_as_whole_words() {
        let names = [("@Alice".to_owned(), "<@1>".to_owned()), ("#general".to_owned(), "<#2>".to_owned()), (":blob:".to_owned(), ":blob:".to_owned())];
        let p = parts("hi @Alice and @Alicette, `@Alice` #general :blob:", &names);
        let chips: Vec<_> = p.iter().filter(|s| s.1 == 6).map(|s| s.0.as_str()).collect();
        assert_eq!(chips, ["@Alice", "#general"], "{p:?}");
    }

    #[test]
    fn every_kind_of_input_keeps_the_text() {
        for s in ["", " ", "\n", "plain", "**half", "# h\n> q\n- l\n-# s", "||sp|| ~~s~~ __u__", "é **ü** ñ `x`", "```rs\nfn x() {}\n```", "<@12> @everyone @here </a b:1>", "[l](https://a.example)"] {
            parts(s, &[]);
        }
        assert_eq!(job("", &look(), &[], 100.0).sections.len(), 1, "an empty box still has a section for the caret's height");
    }

    /// Types, selects, composes with an IME and undoes in a real `TextEdit`, with and without the
    /// styled layouter: the text and the cursor must come out the same after every frame.
    fn drive(styled: bool) -> Vec<(String, Option<(usize, usize)>)> {
        use egui::{Event, ImeEvent, Key, Modifiers};
        let ctx = egui::Context::default();
        let id = egui::Id::unique("styled_box");
        let mut text = String::new();
        let key = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let steps: Vec<Vec<Event>> = vec![
            vec![],
            vec![Event::Text("hello **bo".into())],
            vec![Event::Text("ld** and `c` @Al".into())],
            vec![key(Key::ArrowLeft, Modifiers::NONE), key(Key::ArrowLeft, Modifiers::SHIFT), key(Key::ArrowLeft, Modifiers::SHIFT)],
            vec![key(Key::A, Modifiers::COMMAND)],
            vec![Event::Text("x".into())],
            vec![key(Key::Z, Modifiers::COMMAND)],
            vec![Event::Ime(ImeEvent::Preedit { text: "ni".into(), active_range_chars: None })],
            vec![Event::Ime(ImeEvent::Commit("\u{4f60}".into()))],
            vec![key(Key::Home, Modifiers::NONE), key(Key::ArrowRight, Modifiers::CTRL)],
            vec![key(Key::Backspace, Modifiers::NONE)],
        ];
        let names = [("@Al".to_owned(), "<@1>".to_owned())];
        let mut out = Vec::new();
        for (n, events) in steps.into_iter().enumerate() {
            let raw = egui::RawInput { events, ..Default::default() };
            let mut r = ctx.run_ui(raw, |ui| {
                let l = look();
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| ui.fonts_mut(|f| f.layout_job(job(buf.as_str(), &l, &names, wrap)));
                let edit = egui::TextEdit::multiline(&mut text).id(id);
                let out = if styled { edit.layouter(&mut layouter).show(ui) } else { edit.show(ui) };
                if n == 0 {
                    out.response.request_focus();
                }
            });
            r.textures_delta.clear();
            let cursor = egui::text_edit::TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).map(|r| (r.primary.index.0, r.secondary.index.0));
            out.push((text.clone(), cursor));
        }
        out
    }

    #[test]
    fn typing_selecting_ime_and_undo_work_as_without_styling() {
        let (plain, styled) = (drive(false), drive(true));
        assert_eq!(plain, styled);
        assert!(plain.iter().any(|(t, _)| t.contains("**bold**")), "the keys did type: {plain:?}");
        assert!(plain.iter().any(|(t, _)| t.contains('\u{4f60}')), "the IME commit arrived: {plain:?}");
    }
}
