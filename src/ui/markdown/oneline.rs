//! A markdown text as one styled line (the channel header's topic): the first line of the text
//! with bold, italics, underline, strikethrough, code and links drawn instead of their markers,
//! mentions as `@name` / `#channel`, custom emoji as `:name:`, spoilers hidden. Plain text in a
//! `LayoutJob`; it has no widgets, so it truncates with an ellipsis like any label.
//!
//! OWNERSHIP: markdown engineer.

use super::parse::{parse, Block, Inline, Style};
use crate::model::Id;
use crate::state::AppState;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Stroke};

/// The look of the line.
#[derive(Clone, Copy)]
pub(in crate::ui) struct Look {
    pub size: f32,
    pub color: Color32,
    pub link: Color32,
    pub code_bg: Color32,
}

/// The first line of `text` as a job. Empty when `text` has no text on its first line.
pub(in crate::ui) fn job(ctx: &egui::Context, state: &AppState, guild_id: Option<Id>, text: &str, look: Look) -> LayoutJob {
    let first = text.lines().next().unwrap_or_default();
    let mut out = LayoutJob::default();
    let doc = parse(first);
    for b in &doc.blocks {
        block(ctx, state, guild_id, b, look, false, &mut out);
        // One line: the first block with text is all there is.
        if !out.text.is_empty() {
            break;
        }
    }
    out.wrap.max_rows = 1;
    out.wrap.break_anywhere = true;
    out
}

fn block(ctx: &egui::Context, state: &AppState, g: Option<Id>, b: &Block, look: Look, bold: bool, out: &mut LayoutJob) {
    match b {
        Block::Paragraph(c) | Block::Subtext(c) => inlines(ctx, state, g, c, look, Style { bold, ..Style::default() }, None, out),
        Block::Heading { content, .. } => inlines(ctx, state, g, content, look, Style { bold: true, ..Style::default() }, None, out),
        Block::CodeBlock { code, .. } => out.append(code.lines().next().unwrap_or_default(), 0.0, code_format(look)),
        Block::Quote(bs) | Block::ListItem { content: bs, .. } => {
            for b in bs {
                block(ctx, state, g, b, look, bold, out);
                if !out.text.is_empty() {
                    break;
                }
            }
        }
    }
}

fn format(look: Look, st: Style, link: bool) -> TextFormat {
    let color = if link { look.link } else { look.color };
    let line = |on: bool| if on || link { Stroke::new(1.0, color) } else { Stroke::NONE };
    let family = if st.bold { crate::theme::bold_family() } else { FontFamily::Proportional };
    TextFormat { font_id: FontId::new(look.size, family), color, italics: st.italic, underline: line(st.underline), strikethrough: if st.strike { Stroke::new(1.0, color) } else { Stroke::NONE }, ..Default::default() }
}

fn code_format(look: Look) -> TextFormat {
    TextFormat { font_id: FontId::monospace(look.size * 0.9), color: look.color, background: look.code_bg, ..Default::default() }
}

/// A mention or an emoji's text: the text colour of a link, no underline.
fn token(look: Look) -> TextFormat {
    TextFormat { font_id: FontId::proportional(look.size), color: look.link, ..Default::default() }
}

#[allow(clippy::too_many_arguments)]
fn inlines(ctx: &egui::Context, state: &AppState, g: Option<Id>, items: &[Inline], look: Look, st: Style, link: Option<()>, out: &mut LayoutJob) {
    for it in items {
        match it {
            Inline::Text(t, s) => {
                let s = Style { bold: s.bold || st.bold, italic: s.italic || st.italic, underline: s.underline || st.underline, strike: s.strike || st.strike };
                out.append(t, 0.0, format(look, s, link.is_some()));
            }
            Inline::InlineCode(t) => out.append(t, 0.0, code_format(look)),
            Inline::Link { label, .. } => inlines(ctx, state, g, label, look, st, Some(()), out),
            Inline::Spoiler { .. } => out.append("▮▮▮", 0.0, token(look)),
            Inline::UserMention(id) => {
                let name = state.users.get(id).map(|u| state.member_display_name(g, u, None)).or_else(|| super::game_name(state, *id)).unwrap_or_else(|| "unknown-user".to_owned());
                out.append(&format!("@{name}"), 0.0, token(look));
            }
            Inline::GameMention(id) => out.append(&format!("@{}", super::game_name(state, *id).unwrap_or_else(|| "unknown-game".to_owned())), 0.0, token(look)),
            Inline::RoleMention(id) => {
                let name = g.and_then(|g| state.guild(g)).and_then(|g| g.roles.iter().find(|r| r.id == *id)).map_or("deleted-role", |r| r.name.trim_start_matches('@'));
                out.append(&format!("@{name}"), 0.0, token(look));
            }
            Inline::ChannelMention(id) => {
                let name = if state.channels.contains_key(id) { state.channel_name(*id) } else { "unknown".to_owned() };
                out.append(&format!("#{name}"), 0.0, token(look));
            }
            Inline::Everyone => out.append("@everyone", 0.0, token(look)),
            Inline::Here => out.append("@here", 0.0, token(look)),
            Inline::SlashCommand { name, .. } => out.append(&format!("/{name}"), 0.0, token(look)),
            Inline::GuildNav(nav) => out.append(super::nav_label(*nav), 0.0, token(look)),
            Inline::CustomEmoji { name, .. } => out.append(&format!(":{name}:"), 0.0, token(look)),
            Inline::Timestamp { unix, style } => {
                let now = chrono::Utc::now().timestamp();
                let local = unix.checked_mul(1000).and_then(|ms| crate::ui::messages::local_at(ctx, ms));
                let text = local.map_or_else(|| format!("<t:{unix}:{style}>"), |t| super::format_timestamp(t, *unix, *style, now).0);
                out.append(&text, 0.0, token(look));
                if *style == 'R' {
                    let age = (now - unix).unsigned_abs();
                    ctx.request_repaint_after(std::time::Duration::from_secs(if age < 60 { 1 } else if age < 3600 { 20 } else { 300 }));
                }
            }
            Inline::LineBreak => out.append(" ", 0.0, format(look, st, false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Look = Look { size: 14.0, color: Color32::GRAY, link: Color32::BLUE, code_bg: Color32::BLACK };

    fn line(text: &str) -> LayoutJob {
        job(&egui::Context::default(), &AppState::default(), None, text, LOOK)
    }

    #[test]
    fn markers_are_gone_and_styles_stay() {
        let j = line("**Welcome!** Talk about _anything_ ~~old~~ `code` and [the book](https://a.example)");
        assert_eq!(j.text, "Welcome! Talk about anything old code and the book");
        let section = |s: &str| j.sections.iter().find(|x| &j.text[x.byte_range.start.0..x.byte_range.end.0] == s).unwrap_or_else(|| panic!("{s}")).format.clone();
        assert_eq!(section("Welcome!").font_id.family, crate::theme::bold_family());
        assert!(section("anything").italics && section("old").strikethrough != Stroke::NONE);
        assert_eq!(section("code").background, Color32::BLACK);
        let book = section("the book");
        assert_eq!((book.color, book.underline != Stroke::NONE), (Color32::BLUE, true), "a link reads as one");
    }

    #[test]
    fn only_the_first_line_and_one_row() {
        let j = line("first line\nsecond line");
        assert_eq!(j.text, "first line");
        assert_eq!(j.wrap.max_rows, 1);
        assert_eq!(line("# Rules").text, "Rules");
        assert_eq!(line("- Questions go in the help channel").text, "Questions go in the help channel");
        assert_eq!(line("").text, "");
    }

    #[test]
    fn tokens_read_as_names() {
        assert_eq!(line("hi @everyone, see :wave: and <:blob:12345> in </poll:9> ||secret||").text, "hi @everyone, see :wave: and :blob: in /poll ▮▮▮");
        let stamp = line("at <t:1618953630:t>").text;
        assert!(stamp.starts_with("at ") && !stamp.contains("<t:") && stamp.len() == 8, "{stamp}");
        assert_eq!(line("ask <@5> in <#7>").text, "ask @unknown-user in #unknown");
    }

    #[test]
    fn a_game_mention_reads_as_the_game_and_a_plain_id_only_when_no_user_has_it() {
        // A darwin entry too: on macOS `from_json` keeps only those.
        let table = crate::activity::Table::from_json(br#"[{"id":"5","name":"Factorio","executables":[{"name":"factorio.exe","os":"win32"},{"name":"factorio.app","os":"darwin"}]}]"#).unwrap();
        let mut state = AppState::default();
        let say = |state: &AppState, text: &str| job(&egui::Context::default(), state, None, text, LOOK).text;
        assert_eq!(say(&state, "play <@$5> or <@$6>"), "play @unknown-game or @unknown-game");
        state.activity.table = Some(std::sync::Arc::new(table));
        assert_eq!(say(&state, "play <@$5> or <@$6> or <@5>"), "play @Factorio or @unknown-game or @Factorio");
        state.users.insert(Id(5), crate::model::User { id: Id(5), username: "five".into(), ..Default::default() });
        assert_eq!(say(&state, "<@5>"), "@five");
    }
}
