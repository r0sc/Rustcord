//! Pure Discord-markdown parser (no egui): text -> blocks of styled inlines.
//!
//! Follows docs/PROTOCOL_NOTES.md part 3 §4–5: at each position the rules are tried in
//! Discord's order and the first match wins. Inline styles may span lines and contain block
//! elements (`*foo\n```x```*`); those are lifted into the block list with the style applied.
//! Inside inline-only containers (spoiler, link label, heading, subtext) blocks are flattened.

use crate::model::Id;

/// Container nesting limit; deeper markup renders literally (keeps recursion bounded).
const MAX_NEST: u8 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// What `<id:...>` points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuildNav {
    Customize,
    Browse,
    Guide,
    LinkedRoles,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::enum_variant_names)] // InlineCode vs CodeBlock reads clearer than Code
pub enum Inline {
    Text(String, Style),
    InlineCode(String),
    /// `idx` = position among the message's spoilers (reveal-state key).
    Spoiler { idx: usize, content: Vec<Inline> },
    /// `masked` = `[label](url)`; otherwise an autolink whose label is the URL itself.
    Link { label: Vec<Inline>, url: String, masked: bool },
    UserMention(Id),
    RoleMention(Id),
    ChannelMention(Id),
    /// `<@$id>`: a game (live-only: the form is the one Discord's reference shows).
    GameMention(Id),
    Everyone,
    Here,
    CustomEmoji { name: String, id: Id, animated: bool },
    /// Unix seconds + style letter (`f` when omitted).
    Timestamp { unix: i64, style: char },
    /// `</name sub:id>` -> "name sub" and the command's id.
    SlashCommand { name: String, id: Id },
    /// `<id:customize>` and its three siblings: a link to a place in the open server.
    GuildNav(GuildNav),
    LineBreak,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::enum_variant_names)]
pub enum Block {
    Paragraph(Vec<Inline>),
    CodeBlock { lang: Option<String>, code: String },
    Quote(Vec<Block>),
    Heading { level: u8, content: Vec<Inline> },
    Subtext(Vec<Inline>),
    /// `ordered` = number shown for `N.` items, None for bullets.
    ListItem { ordered: Option<u32>, depth: u8, content: Vec<Block> },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Only emoji (custom or unicode) and whitespace, 1..=30 of them.
    pub jumbo: bool,
}

pub fn parse(text: &str) -> Doc {
    let text = text.trim();
    let mut p = Parser { work: 0, budget: 64 * text.len() + 4096, spoilers: 0, base: 0, marks: None };
    let mut out = Out::default();
    p.run(text, Ctx { line_start: true, ..Ctx::default() }, &mut out);
    let blocks = out.finish();
    let jumbo = is_jumbo(&blocks);
    Doc { blocks, jumbo }
}

/// What a stretch of the source is, for the composer's styled-while-typing view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
    Code,
    CodeBlock,
    /// A heading's line (its `# ` is the opening marker).
    Heading,
    /// A subtext line (`-# `): muted.
    Subtext,
    Link,
    /// A mention, custom emoji, timestamp, slash command, @everyone or @here.
    Token,
    /// Only a marker: a quote's `> `, a list's `- `.
    Marker,
}

/// A stretch of the source text the parser recognised, in bytes of the text given to `marks`.
/// The first `open` bytes and the last `close` bytes are its markers (`**`), the rest its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
    pub open: usize,
    pub close: usize,
    pub kind: MarkKind,
}

/// Where the same rules as `parse` find formatting in `text`, with positions, markers kept (the
/// composer shows them). Text that is not a finished construct (`**half`) has no mark. Marks of
/// nested constructs overlap; an outer one comes before the ones inside it.
#[allow(dead_code)] // used by the copy of this file in composer/style.rs
pub fn marks(text: &str) -> Vec<Mark> {
    let mut p = Parser { work: 0, budget: 64 * text.len() + 4096, spoilers: 0, base: 0, marks: Some(Vec::new()) };
    p.run(text, Ctx { line_start: true, ..Ctx::default() }, &mut Out::default());
    let mut marks = p.marks.unwrap_or_default();
    marks.sort_by_key(|m| (m.start, std::cmp::Reverse(m.end)));
    marks
}

#[derive(Clone, Copy, Default)]
struct Ctx {
    style: Style,
    line_start: bool,
    /// Char before the current position (word-boundary checks).
    prev: Option<char>,
    in_quote: bool,
    in_link: bool,
    nest: u8,
    list_depth: u8,
}

struct Parser {
    /// Bytes scanned so far; once over `budget` only cheap rules run (worst case stays linear).
    work: usize,
    budget: usize,
    spoilers: usize,
    /// Byte offset of the text being parsed inside the whole input (nested parses slice it).
    base: usize,
    /// Recording the marks of `marks()`; None for a normal parse.
    marks: Option<Vec<Mark>>,
}

type Rule = fn(&mut Parser, &str, usize, Ctx, &mut Out) -> Option<usize>;

/// Discord's rule order (first match wins); plain text is the fallback in `run`.
const RULES: [Rule; 18] = [
    Parser::newline,
    Parser::escape,
    Parser::bold,
    Parser::underline,
    Parser::italic,
    Parser::strike,
    Parser::spoiler,
    Parser::code_block,
    Parser::inline_code,
    Parser::quote,
    Parser::subtext,
    Parser::heading,
    Parser::masked_link,
    Parser::list,
    Parser::token,
    Parser::angle_link,
    Parser::mail_link,
    Parser::autolink,
];

impl Parser {
    fn run(&mut self, s: &str, ctx: Ctx, out: &mut Out) {
        let mut c = ctx;
        let mut i = 0;
        while i < s.len() {
            if i > 0 {
                c.prev = s[..i].chars().next_back();
            }
            let n = RULES.iter().find_map(|r| r(self, s, i, c, out)).unwrap_or_else(|| self.text(s, i, c.style, out));
            i += n;
            c.line_start = s.as_bytes()[i - 1] == b'\n';
        }
    }

    /// Records `s[i..j]` (offsets in the text being parsed) when `marks()` is asking.
    fn mark(&mut self, i: usize, j: usize, open: usize, close: usize, kind: MarkKind) {
        let base = self.base;
        if let Some(m) = &mut self.marks {
            m.push(Mark { start: base + i, end: base + j, open, close, kind });
        }
    }

    /// `run` on `s[a..b]`, remembering where that sits in the whole input.
    fn run_at(&mut self, s: &str, a: usize, b: usize, ctx: Ctx, out: &mut Out) {
        self.base += a;
        self.run(&s[a..b], ctx, out);
        self.base -= a;
    }

    fn exhausted(&self) -> bool {
        self.work > self.budget
    }

    fn deep(&self, c: &Ctx) -> bool {
        c.nest >= MAX_NEST || self.exhausted()
    }

    /// Parse `s[a..b]` as the content of an inline container (inherits line state).
    fn inner(&mut self, s: &str, a: usize, b: usize, c: Ctx, out: &mut Out) {
        let ctx = Ctx { prev: s[..a].chars().next_back(), nest: c.nest + 1, ..c };
        self.run_at(s, a, b, ctx, out);
    }

    /// First `k >= from` where `pat` starts and is not followed by `not_followed`.
    fn find(&mut self, s: &str, from: usize, pat: &[u8], not_followed: Option<u8>) -> Option<usize> {
        let b = s.as_bytes();
        let mut k = from;
        while k + pat.len() <= b.len() {
            self.work += 1;
            if b[k..].starts_with(pat) && (not_followed.is_none() || b.get(k + pat.len()).copied() != not_followed) {
                return Some(k);
            }
            k += 1;
        }
        None
    }

    /// `^D(.+?)D` (s): index of the closing delimiter.
    fn delimited(&mut self, s: &str, i: usize, c: &Ctx, d: &str, not_followed: Option<u8>) -> Option<usize> {
        if self.deep(c) || !s[i..].starts_with(d) {
            return None;
        }
        self.find(s, i + d.len() + 1, d.as_bytes(), not_followed)
    }

    fn newline(&mut self, s: &str, i: usize, _c: Ctx, out: &mut Out) -> Option<usize> {
        (s.as_bytes()[i] == b'\n').then(|| {
            out.inline(Inline::LineBreak);
            1
        })
    }

    fn escape(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if s.as_bytes()[i] != b'\\' {
            return None;
        }
        let ch = s[i + 1..].chars().next()?;
        if ch.is_ascii_alphanumeric() || ch.is_whitespace() {
            return None;
        }
        out.text(&s[i + 1..i + 1 + ch.len_utf8()], c.style);
        Some(1 + ch.len_utf8())
    }

    fn bold(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        let j = self.delimited(s, i, &c, "**", Some(b'*'))?;
        self.mark(i, j + 2, 2, 2, MarkKind::Bold);
        self.inner(s, i + 2, j, Ctx { style: Style { bold: true, ..c.style }, ..c }, out);
        Some(j + 2 - i)
    }

    fn underline(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        let j = self.delimited(s, i, &c, "__", Some(b'_'))?;
        self.mark(i, j + 2, 2, 2, MarkKind::Underline);
        self.inner(s, i + 2, j, Ctx { style: Style { underline: true, ..c.style }, ..c }, out);
        Some(j + 2 - i)
    }

    fn strike(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        let j = self.delimited(s, i, &c, "~~", None)?;
        self.mark(i, j + 2, 2, 2, MarkKind::Strike);
        self.inner(s, i + 2, j, Ctx { style: Style { strike: true, ..c.style }, ..c }, out);
        Some(j + 2 - i)
    }

    fn italic(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if self.deep(&c) {
            return None;
        }
        let j = match s.as_bytes()[i] {
            b'*' => self.star_italic_end(s, i)?,
            b'_' if !c.prev.is_some_and(is_word) => self.underscore_italic_end(s, i)?,
            _ => return None,
        };
        self.mark(i, j + 1, 1, 1, MarkKind::Italic);
        self.inner(s, i + 1, j, Ctx { style: Style { italic: true, ..c.style }, ..c }, out);
        Some(j + 1 - i)
    }

    /// `^\*(?=\S)((?:\\\*|\*\*|\s+(?:[^*\s]|\\\*|\*\*)|[^\s*])+?)(?<!\\)\*(?!\*)`, scanned
    /// deterministically (the alternatives only overlap on backslashes).
    fn star_italic_end(&mut self, s: &str, i: usize) -> Option<usize> {
        let b = s.as_bytes();
        let at = |k: usize| b.get(k).copied();
        let pair = |k: usize| (at(k) == Some(b'\\') || at(k) == Some(b'*')) && at(k + 1) == Some(b'*');
        if s[i + 1..].chars().next()?.is_whitespace() {
            return None;
        }
        let mut k = i + 1;
        let mut first = true;
        loop {
            self.work += 1;
            if !first && at(k) == Some(b'*') && at(k + 1) != Some(b'*') && b[k - 1] != b'\\' {
                return Some(k);
            }
            first = false;
            if pair(k) {
                k += 2;
                continue;
            }
            let ch = s[k..].chars().next()?;
            if ch == '*' {
                return None;
            }
            if !ch.is_whitespace() {
                k += ch.len_utf8();
                continue;
            }
            // Whitespace must be followed by `\*`, `**` or a non-star char (` *` never closes).
            let m = k + ws_len(&s[k..]);
            if pair(m) {
                k = m + 2;
            } else {
                let ch = s[m..].chars().next()?;
                if ch == '*' {
                    return None;
                }
                k = m + ch.len_utf8();
            }
        }
    }

    /// `_((?:__|\\[\s\S]|[^\\_])+?)_\b` (the opening `\b` is checked by the caller).
    fn underscore_italic_end(&mut self, s: &str, i: usize) -> Option<usize> {
        let b = s.as_bytes();
        let mut k = i + 1;
        let mut first = true;
        loop {
            self.work += 1;
            let ch = s[k..].chars().next()?;
            if !first && ch == '_' && !s[k + 1..].chars().next().is_some_and(is_word) {
                return Some(k);
            }
            first = false;
            k += match ch {
                '_' if b.get(k + 1) == Some(&b'_') => 2,
                '_' => return None,
                '\\' => 1 + s[k + 1..].chars().next()?.len_utf8(),
                _ => ch.len_utf8(),
            };
        }
    }

    fn spoiler(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        let j = self.delimited(s, i, &c, "||", None)?;
        self.mark(i, j + 2, 2, 2, MarkKind::Spoiler);
        let idx = self.spoilers;
        self.spoilers += 1;
        let mut sub = Out::default();
        self.inner(s, i + 2, j, c, &mut sub);
        out.inline(Inline::Spoiler { idx, content: flatten(sub.finish()) });
        Some(j + 2 - i)
    }

    fn code_block(&mut self, s: &str, i: usize, _c: Ctx, out: &mut Out) -> Option<usize> {
        if self.exhausted() || !s[i..].starts_with("```") {
            return None;
        }
        let j = self.find(s, i + 4, b"```", None)?;
        let inner = &s[i + 3..j];
        if inner.bytes().all(|b| b == b'\n') {
            return None;
        }
        self.mark(i, j + 3, 3, 3, MarkKind::CodeBlock);
        let (lang, code) = split_lang(inner);
        out.block(Block::CodeBlock { lang, code });
        Some(j + 3 - i)
    }

    /// `^(``?)(.*?)\1` (s); the content must contain a non-backtick char.
    fn inline_code(&mut self, s: &str, i: usize, _c: Ctx, out: &mut Out) -> Option<usize> {
        if self.exhausted() || s.as_bytes()[i] != b'`' {
            return None;
        }
        let d = if s[i..].starts_with("``") { 2 } else { 1 };
        let pat = &b"``"[..d];
        // With "``" and no "``" closer, the single-tick variant closes immediately -> empty.
        let j = self.find(s, i + d, pat, None)?;
        let code = &s[i + d..j];
        if code.bytes().all(|b| b == b'`') {
            return None;
        }
        self.mark(i, j + d, d, d, MarkKind::Code);
        out.inline(Inline::InlineCode(code.to_owned()));
        Some(j + d - i)
    }

    fn quote(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if !c.line_start || c.in_quote || c.in_link || self.deep(&c) {
            return None;
        }
        let rest = &s[i..];
        let sp = leading_spaces(rest);
        let r = &rest[sp..];
        let (a, b) = if let Some(body) = r.strip_prefix(">>> ") {
            // `>>> ` quotes everything that follows.
            if body.is_empty() {
                return None;
            }
            (i + sp + 4, s.len())
        } else {
            let after = r.strip_prefix('>')?;
            if after.starts_with(">>") {
                return None;
            }
            let len = line_len(after.strip_prefix(' ')?);
            if len == 0 {
                return None;
            }
            (i + sp + 2, i + sp + 2 + len)
        };
        let mut sub = Out::default();
        let ctx = Ctx { line_start: true, in_quote: true, prev: None, nest: c.nest + 1, ..c };
        self.mark(i + sp, a, a - i - sp, 0, MarkKind::Marker);
        self.run_at(s, a, b, ctx, &mut sub);
        out.block(Block::Quote(sub.finish()));
        Some(b - i + nl(s, b))
    }

    fn subtext(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if !c.line_start || c.in_link || self.deep(&c) {
            return None;
        }
        let r = s[i..].strip_prefix("-# ")?;
        if r.starts_with("-#") {
            return None;
        }
        let len = line_len(r);
        if len == 0 {
            return None;
        }
        self.mark(i, i + 3 + len, 3, 0, MarkKind::Subtext);
        let content = self.line_inlines(&r[..len], i + 3, c);
        out.block(Block::Subtext(content));
        Some(3 + len + nl(s, i + 3 + len))
    }

    fn heading(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if !c.line_start || c.in_link || self.deep(&c) {
            return None;
        }
        let rest = &s[i..];
        let sp = leading_spaces(rest);
        let level = rest[sp..].bytes().take_while(|&b| b == b'#').count();
        if !(1..=3).contains(&level) {
            return None;
        }
        let r = rest[sp + level..].strip_prefix(' ')?;
        if r.starts_with('#') {
            return None;
        }
        let len = line_len(r);
        if len == 0 {
            return None;
        }
        let end = i + sp + level + 1 + len;
        self.mark(i + sp, end, level + 1, 0, MarkKind::Heading);
        let content = self.line_inlines(&r[..len], i + sp + level + 1, c);
        out.block(Block::Heading { level: level as u8, content });
        Some(end - i + nl(s, end))
    }

    /// Single-line content of a heading/subtext: trimmed, parsed inline.
    /// `at`: where `line` starts in the text being parsed.
    fn line_inlines(&mut self, line: &str, at: usize, c: Ctx) -> Vec<Inline> {
        let mut sub = Out::default();
        let ctx = Ctx { line_start: false, prev: Some(' '), nest: c.nest + 1, ..c };
        self.base += at + (line.len() - line.trim_start().len());
        self.run(line.trim(), ctx, &mut sub);
        self.base -= at + (line.len() - line.trim_start().len());
        flatten(sub.finish())
    }

    fn masked_link(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        let b = s.as_bytes();
        if b[i] != b'[' || c.in_link || self.deep(&c) {
            return None;
        }
        // Label ends at the matching `]` (`\]` is not an escape here).
        let mut depth = 0usize;
        let mut k = i;
        let close = loop {
            self.work += 1;
            match *b.get(k)? {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        break k;
                    }
                }
                _ => {}
            }
            k += 1;
        };
        if b.get(close + 1) != Some(&b'(') {
            return None;
        }
        let (url, end) = self.link_target(s, close + 2)?;
        let label = &s[i + 1..close];
        // Anti-phishing: a URL or code block in the label makes the whole thing plain text.
        if label.trim().is_empty() || !is_web_url(&url) || label.contains("```") || contains_url(label) {
            return None;
        }
        let mut sub = Out::default();
        self.mark(i, end, 1, end - close, MarkKind::Link);
        self.inner(s, i + 1, close, Ctx { in_link: true, ..c }, &mut sub);
        out.inline(Inline::Link { label: flatten(sub.finish()), url, masked: true });
        Some(end - i)
    }

    /// `\s*<?url>?\s*)` starting after `(`: (unescaped url, index after `)`).
    fn link_target(&mut self, s: &str, mut k: usize) -> Option<(String, usize)> {
        k += ws_len(&s[k..]);
        let mut url = String::new();
        if s[k..].starts_with('<') {
            let len = s[k + 1..].find('>')?;
            self.work += len;
            url.push_str(&s[k + 1..k + 1 + len]);
            k += len + 2;
        } else {
            let mut depth = 0u32;
            loop {
                self.work += 1;
                let ch = s[k..].chars().next()?;
                match ch {
                    ')' if depth == 0 => break,
                    _ if ch.is_whitespace() => break,
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    '\\' => {
                        if let Some(e) = s[k + 1..].chars().next().filter(|e| !e.is_ascii_alphanumeric() && !e.is_whitespace()) {
                            url.push(e);
                            k += 1 + e.len_utf8();
                            continue;
                        }
                    }
                    _ => {}
                }
                url.push(ch);
                k += ch.len_utf8();
            }
        }
        k += ws_len(&s[k..]);
        (s.as_bytes().get(k) == Some(&b')')).then_some((url, k + 1))
    }

    /// `^( *)([+*-]|(\d+)\.)( +)([^\n]+(?:\n\1 [^\n]+)*\n?)`
    fn list(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if !c.line_start || c.in_link || self.deep(&c) {
            return None;
        }
        let rest = &s[i..];
        let sp = leading_spaces(rest);
        let r = &rest.as_bytes()[sp..];
        let (number, marker) = match *r.first()? {
            b'-' | b'*' | b'+' => (None, 1),
            b'0'..=b'9' => {
                let d = r.iter().take_while(|b| b.is_ascii_digit()).count();
                if r.get(d) != Some(&b'.') {
                    return None;
                }
                let n = rest[sp..sp + d].parse::<u32>().unwrap_or(u32::MAX).max(1);
                (Some(n), d + 1)
            }
            _ => return None,
        };
        let spaces = r[marker..].iter().take_while(|&&b| b == b' ').count();
        let body_start = sp + marker + spaces;
        let first = line_len(&rest[body_start..]);
        if spaces == 0 || first == 0 {
            return None;
        }
        // Continuation lines are indented one space deeper than the marker.
        let indent = " ".repeat(sp + 1);
        let mut end = body_start + first;
        while let Some(line) = rest[end..].strip_prefix('\n').and_then(|l| l.strip_prefix(indent.as_str())) {
            let len = line_len(line);
            if len == 0 {
                break;
            }
            end += 1 + indent.len() + len;
        }
        self.work += end;
        let ordered = number.map(|n| match (out.para.is_empty(), out.blocks.last()) {
            (true, Some(Block::ListItem { ordered: Some(p), depth, .. })) if *depth == c.list_depth => p.saturating_add(1),
            _ => n,
        });
        let mut sub = Out::default();
        let ctx = Ctx { line_start: true, prev: Some(' '), nest: c.nest + 1, list_depth: c.list_depth + 1, ..c };
        self.mark(i + sp, i + sp + marker, marker, 0, MarkKind::Marker);
        self.base += i;
        self.run_at(rest, body_start, end, ctx, &mut sub);
        self.base -= i;
        out.block(Block::ListItem { ordered, depth: c.list_depth, content: sub.finish() });
        Some(end + nl(rest, end))
    }

    /// Mentions, custom emoji, timestamps, slash commands, @everyone/@here.
    fn token(&mut self, s: &str, i: usize, _c: Ctx, out: &mut Out) -> Option<usize> {
        let r = &s[i..];
        let (inline, len) = if let Some(t) = r.strip_prefix("<@&") {
            let (id, n) = snowflake_gt(t)?;
            (Inline::RoleMention(id), 3 + n)
        } else if let Some(t) = r.strip_prefix("<@$") {
            let (id, n) = snowflake_gt(t)?;
            (Inline::GameMention(id), 3 + n)
        } else if let Some(t) = r.strip_prefix("<@") {
            let bang = usize::from(t.starts_with('!'));
            let (id, n) = snowflake_gt(&t[bang..])?;
            (Inline::UserMention(id), 2 + bang + n)
        } else if let Some(t) = r.strip_prefix("<#") {
            let (id, n) = snowflake_gt(t)?;
            (Inline::ChannelMention(id), 2 + n)
        } else if let Some(t) = r.strip_prefix("<t:") {
            let (inline, n) = timestamp(t)?;
            (inline, 3 + n)
        } else if let Some(t) = r.strip_prefix("</") {
            let (name, id, n) = slash_command(t)?;
            (Inline::SlashCommand { name, id }, 2 + n)
        } else if let Some(t) = r.strip_prefix("<id:") {
            let (nav, n) = [("customize>", GuildNav::Customize), ("browse>", GuildNav::Browse), ("guide>", GuildNav::Guide)]
                .into_iter()
                .find_map(|(name, nav)| t.starts_with(name).then_some((nav, name.len())))
                .or_else(|| {
                    // `<id:linked-roles>` and `<id:linked-roles:123>`
                    let rest = t.strip_prefix("linked-roles")?;
                    let id = rest.strip_prefix(':').map_or(0, |d| 1 + d.bytes().take_while(u8::is_ascii_digit).count());
                    rest[id..].starts_with('>').then_some((GuildNav::LinkedRoles, 12 + id + 1))
                })?;
            (Inline::GuildNav(nav), 4 + n)
        } else if r.starts_with("<:") || r.starts_with("<a:") {
            custom_emoji(r)?
        } else if r.starts_with("@everyone") {
            (Inline::Everyone, 9)
        } else if r.starts_with("@here") {
            (Inline::Here, 5)
        } else {
            return None;
        };
        self.mark(i, i + len, 0, 0, MarkKind::Token);
        out.inline(inline);
        Some(len)
    }

    /// `<scheme:/...>`: a link the unfurler leaves alone.
    fn angle_link(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if self.exhausted() {
            return None;
        }
        let t = s[i..].strip_prefix('<')?;
        let scheme = t.bytes().take(33).take_while(|&b| b != b':' && b != b'>' && !b.is_ascii_whitespace()).count();
        if scheme == 0 || scheme > 32 || !t[scheme..].starts_with(":/") {
            return None;
        }
        let tail = t[scheme + 2..].find(|ch: char| ch == '>' || ch.is_whitespace())?;
        self.work += tail;
        if tail == 0 || !t[scheme + 2 + tail..].starts_with('>') {
            return None;
        }
        let url = &t[..scheme + 2 + tail];
        self.mark(i, i + url.len() + 2, 1, 1, MarkKind::Link);
        out.inline(Inline::Link { label: vec![Inline::Text(url.to_owned(), c.style)], url: url.to_owned(), masked: false });
        Some(url.len() + 2)
    }

    /// `<name@host>`: a mail link.
    fn mail_link(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        let t = s[i..].strip_prefix('<')?;
        let end = t.bytes().take(255).position(|b| b == b'>')?;
        let addr = &t[..end];
        if !is_mail(addr) {
            return None;
        }
        self.mark(i, i + end + 2, 1, 1, MarkKind::Link);
        out.inline(Inline::Link { label: vec![Inline::Text(addr.to_owned(), c.style)], url: format!("mailto:{addr}"), masked: false });
        Some(end + 2)
    }

    fn autolink(&mut self, s: &str, i: usize, c: Ctx, out: &mut Out) -> Option<usize> {
        if s.as_bytes()[i] != b'h' {
            return None;
        }
        let n = url_len(&s[i..])?;
        self.work += n;
        let url = &s[i..i + n];
        self.mark(i, i + n, 0, 0, MarkKind::Link);
        out.inline(Inline::Link { label: vec![Inline::Text(url.to_owned(), c.style)], url: url.to_owned(), masked: false });
        Some(n)
    }

    /// Plain text up to the next char that could start a rule.
    fn text(&mut self, s: &str, i: usize, style: Style, out: &mut Out) -> usize {
        let r = &s[i..];
        let mut n = r.chars().next().map_or(1, char::len_utf8);
        for ch in r[n..].chars() {
            let plain = ch.is_ascii_alphanumeric() || (ch.is_whitespace() && ch != '\n') || ch >= '\u{c0}';
            if !plain || (ch == 'h' && r[n..].starts_with("http")) {
                break;
            }
            n += ch.len_utf8();
        }
        self.work += n;
        out.text(&r[..n], style);
        n
    }
}

/// Output of one container: finished blocks plus the paragraph being built.
#[derive(Default)]
struct Out {
    blocks: Vec<Block>,
    para: Vec<Inline>,
    /// A code block was just emitted: the newline right after it is implied.
    after_code: bool,
}

impl Out {
    fn text(&mut self, t: &str, style: Style) {
        self.after_code = false;
        if let Some(Inline::Text(prev, st)) = self.para.last_mut()
            && *st == style
        {
            prev.push_str(t);
        } else {
            self.para.push(Inline::Text(t.to_owned(), style));
        }
    }

    fn inline(&mut self, x: Inline) {
        let skip = x == Inline::LineBreak && self.para.is_empty() && self.after_code;
        self.after_code = false;
        if !skip {
            self.para.push(x);
        }
    }

    /// Ends the open paragraph (dropping the newline that led into the next block).
    /// Returns whether anything was pending, even just a blank line.
    fn flush(&mut self) -> bool {
        let had = !self.para.is_empty();
        if self.para.last() == Some(&Inline::LineBreak) {
            self.para.pop();
        }
        if !self.para.is_empty() {
            self.blocks.push(Block::Paragraph(std::mem::take(&mut self.para)));
        }
        had
    }

    fn block(&mut self, b: Block) {
        let gap = self.flush();
        self.after_code = matches!(b, Block::CodeBlock { .. });
        let b = match (b, self.blocks.last_mut()) {
            // Consecutive `> ` lines are separate matches; show them as one quote.
            (Block::Quote(new), Some(Block::Quote(prev))) if !gap => {
                merge_quote(prev, new);
                return;
            }
            (b, _) => b,
        };
        self.blocks.push(b);
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        self.blocks
    }
}

fn merge_quote(prev: &mut Vec<Block>, mut new: Vec<Block>) {
    if let (Some(Block::Paragraph(a)), Some(Block::Paragraph(b))) = (prev.last_mut(), new.first_mut()) {
        a.push(Inline::LineBreak);
        a.append(b);
        new.remove(0);
    }
    prev.extend(new);
}

/// Blocks inside an inline-only container become inline content, one line each.
fn flatten(blocks: Vec<Block>) -> Vec<Inline> {
    let mut v = Vec::new();
    for b in blocks {
        if !v.is_empty() {
            v.push(Inline::LineBreak);
        }
        match b {
            Block::Paragraph(x) | Block::Subtext(x) | Block::Heading { content: x, .. } => v.extend(x),
            Block::CodeBlock { code, .. } => v.push(Inline::InlineCode(code)),
            Block::Quote(inner) => v.extend(flatten(inner)),
            Block::ListItem { ordered, content, .. } => {
                let marker = ordered.map_or_else(|| "• ".to_owned(), |n| format!("{n}. "));
                v.push(Inline::Text(marker, Style::default()));
                v.extend(flatten(content));
            }
        }
    }
    v
}

/// Language rule: a first line like `rust` (and more lines after it) names the language.
fn split_lang(inner: &str) -> (Option<String>, String) {
    let inner = inner.trim_end_matches('\n');
    if let Some((first, rest)) = inner.split_once('\n') {
        let f = first.trim_end();
        if f.is_empty() {
            return (None, rest.to_owned());
        }
        if f.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'.')) {
            return (Some(f.to_owned()), rest.to_owned());
        }
    }
    (None, inner.to_owned())
}

/// Length of a bare URL at the start of `s` (`https?://[^\s<]+[^<.,:;"')\]\s]`), keeping a
/// trailing `)` that closes a `(` inside the URL (wiki links).
fn url_len(s: &str) -> Option<usize> {
    let scheme = if s.starts_with("https://") {
        8
    } else if s.starts_with("http://") {
        7
    } else {
        return None;
    };
    let mut end = s[scheme..].find(|ch: char| ch.is_whitespace() || ch == '<').map_or(s.len(), |n| scheme + n);
    let body = &s[scheme..end];
    let opens = body.matches('(').count();
    let mut closes = body.matches(')').count();
    loop {
        let last = s[scheme..end].chars().next_back()?;
        let keep = match last {
            '.' | ',' | ':' | ';' | '"' | '\'' | ']' => false,
            ')' => opens >= closes,
            _ => true,
        };
        if keep {
            break;
        }
        if last == ')' {
            closes -= 1;
        }
        end -= last.len_utf8();
    }
    (s[scheme..end].chars().nth(1).is_some()).then_some(end)
}

fn is_web_url(u: &str) -> bool {
    url_len(u) == Some(u.len())
}

fn contains_url(s: &str) -> bool {
    s.match_indices("http").any(|(p, _)| url_len(&s[p..]).is_some())
}

/// `\d+>` -> (id, bytes incl. `>`).
fn snowflake_gt(t: &str) -> Option<(Id, usize)> {
    let d = t.bytes().take_while(u8::is_ascii_digit).count();
    if d == 0 || t.as_bytes().get(d) != Some(&b'>') {
        return None;
    }
    Some((Id(t[..d].parse().ok()?), d + 1))
}

/// After `<t:`: `-?\d+(:[tTdDfFsSR])?>`.
fn timestamp(t: &str) -> Option<(Inline, usize)> {
    let neg = usize::from(t.starts_with('-'));
    let d = t[neg..].bytes().take_while(u8::is_ascii_digit).count();
    if d == 0 {
        return None;
    }
    let unix: i64 = t[..neg + d].parse().ok()?;
    let mut k = neg + d;
    let mut style = 'f';
    if t[k..].starts_with(':') {
        style = char::from(*t.as_bytes().get(k + 1)?);
        if !"tTdDfFsSR".contains(style) {
            return None;
        }
        k += 2;
    }
    t[k..].starts_with('>').then_some((Inline::Timestamp { unix, style }, k + 1))
}

/// `name@host.tld` made of plain address characters.
fn is_mail(a: &str) -> bool {
    let Some((name, host)) = a.split_once('@') else { return false };
    let word = |s: &str, extra: &[char]| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(&c));
    word(name, &['.', '_', '%', '+', '-']) && host.contains('.') && host.split('.').all(|l| word(l, &['-']) && !l.starts_with('-') && !l.ends_with('-'))
}

/// After `</`: up to three space-separated name parts of 1..=32 chars, then `:id>`.
fn slash_command(t: &str) -> Option<(String, Id, usize)> {
    let mut k = 0;
    for part in 0..3 {
        if part > 0 {
            if !t[k..].starts_with(' ') {
                break;
            }
            k += 1;
        }
        let mut n = 0;
        while let Some(ch) = t[k..].chars().next().filter(|&ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '\'')) {
            n += 1;
            k += ch.len_utf8();
            if n > 32 {
                return None;
            }
        }
        if n == 0 {
            return None;
        }
    }
    let (id, len) = snowflake_gt(t[k..].strip_prefix(':')?)?;
    Some((t[..k].to_owned(), id, k + 1 + len))
}

/// `<(a)?:(\w{2,32}):(\d+)>` at the start of `r`.
fn custom_emoji(r: &str) -> Option<(Inline, usize)> {
    let (animated, t) = match r.strip_prefix("<a:") {
        Some(t) => (true, t),
        None => (false, r.strip_prefix("<:")?),
    };
    let n = t.bytes().take(33).take_while(|&b| b.is_ascii_alphanumeric() || b == b'_').count();
    if !(2..=32).contains(&n) || t.as_bytes().get(n) != Some(&b':') {
        return None;
    }
    let (id, len) = snowflake_gt(&t[n + 1..])?;
    let consumed = r.len() - t.len() + n + 1 + len;
    Some((Inline::CustomEmoji { name: t[..n].to_owned(), id, animated }, consumed))
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn leading_spaces(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ').count()
}

fn ws_len(s: &str) -> usize {
    s.len() - s.trim_start().len()
}

fn line_len(s: &str) -> usize {
    s.find('\n').unwrap_or(s.len())
}

/// 1 if `s[k]` is a newline (consumed together with a line-based block).
fn nl(s: &str, k: usize) -> usize {
    usize::from(s.as_bytes().get(k) == Some(&b'\n'))
}

fn is_jumbo(blocks: &[Block]) -> bool {
    let [Block::Paragraph(items)] = blocks else { return false };
    let mut n = 0;
    for it in items {
        n += match it {
            Inline::CustomEmoji { .. } => 1,
            Inline::LineBreak => 0,
            Inline::Text(t, _) => match count_emoji(t) {
                Some(k) => k,
                None => return false,
            },
            _ => return false,
        };
    }
    (1..=30).contains(&n)
}

/// Number of emoji sequences in `t`, or None if it has anything but emoji and whitespace.
/// shortcut: range-based emoji detection (no Unicode emoji tables); keycaps count as text.
fn count_emoji(t: &str) -> Option<usize> {
    let (mut n, mut joined, mut half_flag) = (0, false, false);
    for ch in t.chars() {
        let cp = ch as u32;
        if ch.is_whitespace() {
            joined = false;
            continue;
        }
        match cp {
            0x200D => joined = true,
            0xFE0F | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F => {}
            // Two regional indicators form one flag.
            0x1F1E6..=0x1F1FF => {
                half_flag = !half_flag;
                n += usize::from(half_flag);
            }
            _ if is_emoji(cp) => {
                n += usize::from(!joined);
                joined = false;
            }
            _ => return None,
        }
    }
    Some(n)
}

fn is_emoji(cp: u32) -> bool {
    matches!(
        cp,
        0x1F000..=0x1FAFF
            | 0x2600..=0x27BF
            | 0x2300..=0x23FF
            | 0x2B00..=0x2BFF
            | 0x2190..=0x21FF
            | 0x25A0..=0x25FF
            | 0x2934
            | 0x2935
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0xA9
            | 0xAE
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x24C2
    )
}

#[cfg(test)]
#[path = "parse/tests.rs"]
mod tests;
