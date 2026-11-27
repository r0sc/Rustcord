//! Syntax colours for fenced code blocks: a small tokenizer for the languages people paste into
//! chat (keywords, strings, comments, numbers). No grammar, no dependency: every language is a
//! row of `LANGS`, and text it does not understand stays plain. A `diff` fence colours whole lines.
//! The colours are existing theme tokens (never the accent: purple means you), each moved just far
//! enough to reach 4.5:1 on the block's background (`Colors::new`).

use crate::theme::{Theme, readable_on};
use egui::Color32;

/// What a run of code is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    /// A diff's `+` line.
    Added,
    /// A diff's `-` line.
    Removed,
    /// A diff's `@@` and file header lines.
    Hunk,
}

/// What each kind is drawn in on one theme's code-block background; plain text is the theme's text.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub plain: Color32,
    keyword: Color32,
    string: Color32,
    number: Color32,
    comment: Color32,
    added: Color32,
    removed: Color32,
    hunk: Color32,
}

impl Colors {
    /// Link blue for keywords and hunk lines, green for strings and added lines, amber for
    /// numbers, muted for comments, red for removed lines: the theme's own tokens, each readable
    /// on `bg`.
    pub fn new(theme: &Theme, bg: Color32) -> Self {
        let tk = theme.tokens();
        let on = |c: Color32| readable_on(c, bg);
        Self {
            plain: theme.colors.text.to_color32(),
            keyword: on(theme.colors.link.to_color32()),
            string: on(tk.positive_text),
            number: on(tk.attention),
            comment: on(theme.colors.text_muted.to_color32()),
            added: on(tk.positive_text),
            removed: on(theme.colors.danger.to_color32()),
            hunk: on(theme.colors.link.to_color32()),
        }
    }

    pub fn of(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Plain => self.plain,
            Kind::Keyword => self.keyword,
            Kind::String => self.string,
            Kind::Number => self.number,
            Kind::Comment => self.comment,
            Kind::Added => self.added,
            Kind::Removed => self.removed,
            Kind::Hunk => self.hunk,
        }
    }

    #[cfg(test)]
    fn all(&self) -> [Color32; 8] {
        [self.plain, self.keyword, self.string, self.number, self.comment, self.added, self.removed, self.hunk]
    }
}

/// How one language writes its literals and comments.
struct Lang {
    names: &'static [&'static str],
    keywords: &'static [&'static str],
    /// Keywords match in any case (SQL).
    nocase: bool,
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Characters that open a string ended by the same one on the same line (a backslash escapes).
    quotes: &'static [char],
    /// Strings that may run over lines: Python's triple quotes, JavaScript's and Go's backtick.
    long_quotes: &'static [&'static str],
    /// `'a` is a lifetime, not a string: only `'x'` and `'\n'` are literals.
    char_literals: bool,
}

const C_LIKE_COMMENTS: &[&str] = &["//"];

const LANGS: &[Lang] = &[
    Lang {
        names: &["rust", "rs"],
        keywords: &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
            "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true",
            "type", "unsafe", "use", "where", "while",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"'],
        long_quotes: &[],
        char_literals: true,
    },
    Lang {
        names: &["c", "h", "cpp", "c++", "cc", "hpp", "cxx"],
        keywords: &[
            "auto", "bool", "break", "case", "catch", "char", "class", "const", "constexpr", "continue", "default", "delete", "do", "double", "else",
            "enum", "extern", "false", "float", "for", "goto", "if", "inline", "int", "long", "namespace", "new", "nullptr", "private", "protected",
            "public", "return", "short", "signed", "sizeof", "static", "struct", "switch", "template", "this", "throw", "true", "try", "typedef",
            "typename", "union", "unsigned", "using", "virtual", "void", "volatile", "while",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["cs", "csharp", "c#"],
        keywords: &[
            "abstract", "as", "async", "await", "base", "bool", "break", "case", "catch", "char", "class", "const", "continue", "decimal", "default",
            "do", "double", "else", "enum", "false", "finally", "float", "for", "foreach", "if", "in", "int", "interface", "internal", "is", "lock",
            "long", "namespace", "new", "null", "object", "out", "override", "private", "protected", "public", "readonly", "ref", "return", "sealed",
            "static", "string", "struct", "switch", "this", "throw", "true", "try", "using", "var", "virtual", "void", "while",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["java", "kotlin", "kt", "scala"],
        keywords: &[
            "abstract", "break", "case", "catch", "class", "const", "continue", "default", "do", "else", "enum", "extends", "false", "final",
            "finally", "for", "fun", "if", "implements", "import", "in", "instanceof", "interface", "is", "new", "null", "object", "override",
            "package", "private", "protected", "public", "return", "static", "super", "switch", "this", "throw", "throws", "true", "try", "val",
            "var", "void", "when", "while",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["js", "javascript", "jsx", "ts", "typescript", "tsx", "node", "mjs"],
        keywords: &[
            "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "enum",
            "export", "extends", "false", "finally", "for", "from", "function", "if", "implements", "import", "in", "instanceof", "interface", "let",
            "new", "null", "of", "private", "protected", "public", "readonly", "return", "static", "super", "switch", "this", "throw", "true", "try",
            "type", "typeof", "undefined", "var", "void", "while", "with", "yield",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        long_quotes: &["`"],
        char_literals: false,
    },
    Lang {
        names: &["go", "golang"],
        keywords: &[
            "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "false", "for", "func", "go", "goto", "if",
            "import", "interface", "map", "nil", "package", "range", "return", "select", "struct", "switch", "true", "type", "var",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        long_quotes: &["`"],
        char_literals: false,
    },
    Lang {
        names: &["swift", "dart", "php"],
        keywords: &[
            "as", "break", "case", "catch", "class", "continue", "default", "do", "else", "enum", "extension", "false", "final", "for", "func",
            "function", "guard", "if", "import", "in", "init", "let", "nil", "null", "private", "protocol", "public", "return", "self", "static",
            "struct", "switch", "throw", "true", "try", "var", "while",
        ],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["python", "py", "python3"],
        keywords: &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for",
            "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "True", "try",
            "while", "with", "yield",
        ],
        nocase: false,
        line_comments: &["#"],
        block_comment: None,
        quotes: &['"', '\''],
        long_quotes: &["\"\"\"", "'''"],
        char_literals: false,
    },
    Lang {
        names: &["ruby", "rb"],
        keywords: &[
            "alias", "and", "begin", "break", "case", "class", "def", "do", "else", "elsif", "end", "ensure", "false", "for", "if", "in", "module",
            "next", "nil", "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then", "true", "undef", "unless", "until", "when",
            "while", "yield",
        ],
        nocase: false,
        line_comments: &["#"],
        block_comment: None,
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["bash", "sh", "shell", "zsh", "console", "shellscript"],
        keywords: &[
            "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in", "local", "return", "select", "then", "until",
            "while",
        ],
        nocase: false,
        line_comments: &["#"],
        block_comment: None,
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["json", "jsonc", "json5"],
        keywords: &["true", "false", "null"],
        nocase: false,
        line_comments: C_LIKE_COMMENTS,
        block_comment: Some(("/*", "*/")),
        quotes: &['"'],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["yaml", "yml", "toml", "ini"],
        keywords: &["true", "false", "null", "yes", "no", "on", "off"],
        nocase: false,
        line_comments: &["#"],
        block_comment: None,
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["sql", "mysql", "postgres", "postgresql", "sqlite"],
        keywords: &[
            "add", "all", "alter", "and", "as", "asc", "between", "by", "case", "create", "delete", "desc", "distinct", "drop", "else", "end",
            "exists", "from", "group", "having", "in", "index", "inner", "insert", "into", "is", "join", "left", "like", "limit", "not", "null",
            "on", "or", "order", "outer", "primary", "right", "select", "set", "table", "then", "union", "unique", "update", "values", "when",
            "where",
        ],
        nocase: true,
        line_comments: &["--"],
        block_comment: Some(("/*", "*/")),
        quotes: &['\'', '"'],
        long_quotes: &[],
        char_literals: false,
    },
    Lang {
        names: &["lua"],
        keywords: &[
            "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat",
            "return", "then", "true", "until", "while",
        ],
        nocase: false,
        line_comments: &["--"],
        block_comment: Some(("--[[", "]]")),
        quotes: &['"', '\''],
        long_quotes: &[],
        char_literals: false,
    },
];

/// Longest code that gets coloured: a pasted log is not worth a pass over every character each frame.
const MAX_CHARS: usize = 8000;

/// The language a fence names (`rust`, `Py`, `js title="x"`), or None when it is not one of `LANGS`.
fn lang(name: &str) -> Option<&'static Lang> {
    let name = name.split_whitespace().next()?.to_ascii_lowercase();
    LANGS.iter().find(|l| l.names.contains(&name.as_str()))
}

/// `code` cut into runs that cover it end to end, adjacent runs of one kind merged. An unknown
/// language, or code over `MAX_CHARS`, comes back as one plain run.
pub fn tokenize<'a>(name: &str, code: &'a str) -> Vec<(Kind, &'a str)> {
    if is_diff(name) && code.len() <= MAX_CHARS {
        return diff_runs(code);
    }
    let Some(lang) = lang(name).filter(|_| code.len() <= MAX_CHARS) else {
        return vec![(Kind::Plain, code)];
    };
    let mut out: Vec<(Kind, usize, usize)> = Vec::new();
    let mut push = |kind: Kind, start: usize, end: usize| match out.last_mut() {
        Some((k, _, e)) if *k == kind => *e = end,
        _ => out.push((kind, start, end)),
    };
    let b = code.as_bytes();
    let mut i = 0;
    while i < code.len() {
        let rest = &code[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if let Some(end) = comment_end(lang, rest, code[..i].chars().next_back()) {
            push(Kind::Comment, i, i + end);
            i += end;
        } else if let Some(end) = string_end(lang, rest) {
            push(Kind::String, i, i + end);
            i += end;
        } else if c.is_ascii_digit() && !prev_is_word(b, i) {
            let end = number_end(rest);
            push(Kind::Number, i, i + end);
            i += end;
        } else if c.is_alphabetic() || c == '_' {
            let end = rest.find(|ch: char| !(ch.is_alphanumeric() || ch == '_')).unwrap_or(rest.len());
            let word = &rest[..end];
            let kw = if lang.nocase { lang.keywords.iter().any(|k| k.eq_ignore_ascii_case(word)) } else { lang.keywords.contains(&word) };
            push(if kw { Kind::Keyword } else { Kind::Plain }, i, i + end);
            i += end;
        } else {
            push(Kind::Plain, i, i + c.len_utf8());
            i += c.len_utf8();
        }
    }
    out.into_iter().map(|(k, a, z)| (k, &code[a..z])).collect()
}

fn is_diff(name: &str) -> bool {
    name.split_whitespace().next().is_some_and(|n| n.eq_ignore_ascii_case("diff") || n.eq_ignore_ascii_case("patch"))
}

/// A diff coloured by line: `+` added, `-` removed, `@@` and the `+++` / `---` headers hunk.
fn diff_runs(code: &str) -> Vec<(Kind, &str)> {
    let mut out: Vec<(Kind, usize, usize)> = Vec::new();
    let mut at = 0;
    for line in code.split_inclusive('\n') {
        let kind = if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
            Kind::Hunk
        } else if line.starts_with('+') {
            Kind::Added
        } else if line.starts_with('-') {
            Kind::Removed
        } else {
            Kind::Plain
        };
        match out.last_mut() {
            Some((k, _, end)) if *k == kind => *end = at + line.len(),
            _ => out.push((kind, at, at + line.len())),
        }
        at += line.len();
    }
    out.into_iter().map(|(k, a, z)| (k, &code[a..z])).collect()
}

fn prev_is_word(b: &[u8], i: usize) -> bool {
    i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')
}

/// Length of the comment that starts `rest` (a line one stops before its newline; a block one
/// runs to its end or the end of the code). A `#` starts a comment only at the start of a line or
/// after a space, so `$#`, `${#a[@]}` and `url#frag` stay code.
fn comment_end(lang: &Lang, rest: &str, prev: Option<char>) -> Option<usize> {
    // Lua's `--[[` is a block comment, so blocks are tried before line comments.
    if let Some((open, close)) = lang.block_comment.filter(|(o, _)| rest.starts_with(o)) {
        return Some(rest[open.len()..].find(close).map_or(rest.len(), |p| open.len() + p + close.len()));
    }
    let hash_ok = prev.is_none_or(char::is_whitespace);
    lang.line_comments.iter().any(|p| rest.starts_with(p) && (*p != "#" || hash_ok)).then(|| rest.find('\n').unwrap_or(rest.len()))
}

/// Length of the string literal that starts `rest`.
fn string_end(lang: &Lang, rest: &str) -> Option<usize> {
    if let Some(q) = lang.long_quotes.iter().find(|q| rest.starts_with(**q)) {
        return Some(escaped_end(&rest[q.len()..], q, false).map_or(rest.len(), |e| q.len() + e));
    }
    let c = rest.chars().next()?;
    if !lang.quotes.contains(&c) && !(lang.char_literals && c == '\'') {
        return None;
    }
    if lang.char_literals && c == '\'' {
        // `'a'`, `'\n'`, `'\u{1F600}'`; anything else (`'a`, `'static`) is a lifetime.
        let body = &rest[1..];
        let n = if let Some(esc) = body.strip_prefix('\\') {
            // The escaped character comes first, so `'\''` closes on the second quote.
            let skip = esc.chars().next()?.len_utf8();
            esc[skip..].find('\'').filter(|p| *p <= 8).map(|p| skip + p + 1)
        } else { body.chars().next().map(char::len_utf8).filter(|n| body[*n..].starts_with('\'')) };
        return n.map(|n| n + 2);
    }
    let q = &rest[..c.len_utf8()];
    // A string that never closes on its line ends with the line.
    Some(escaped_end(&rest[q.len()..], q, true).map_or_else(|| q.len() + rest[q.len()..].find('\n').unwrap_or(rest.len() - q.len()), |e| q.len() + e))
}

/// Offset just past the first unescaped `close` in `s`; with `one_line` not past a newline.
fn escaped_end(s: &str, close: &str, one_line: bool) -> Option<usize> {
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with(close) {
            return Some(i + close.len());
        }
        if one_line && rest.starts_with('\n') {
            return None;
        }
        // A backslash takes the next character with it.
        i += if let Some(after) = rest.strip_prefix('\\') { 1 + after.chars().next().map_or(0, char::len_utf8) } else { rest.chars().next().map_or(1, char::len_utf8) };
    }
    None
}

/// `0xFF`, `1_000`, `3.14`, `2e10`, `1e-5`, C++'s `1'000`, `10u8`; a dot belongs to the number only
/// before a digit (`1..5`).
fn number_end(rest: &str) -> usize {
    let b = rest.as_bytes();
    let hex = rest.starts_with("0x") || rest.starts_with("0X");
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1);
        let exponent_sign = !hex && matches!(c, b'e' | b'E') && matches!(next, Some(b'-' | b'+')) && b.get(i + 2).is_some_and(u8::is_ascii_digit);
        if exponent_sign {
            i += 2;
        } else if c.is_ascii_alphanumeric() || c == b'_' || (c == b'.' && next.is_some_and(u8::is_ascii_digit)) || (c == b'\'' && i > 0 && b[i - 1].is_ascii_digit() && next.is_some_and(u8::is_ascii_hexdigit)) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds<'a>(lang: &str, code: &'a str) -> Vec<(Kind, &'a str)> {
        tokenize(lang, code).into_iter().filter(|(k, _)| *k != Kind::Plain).collect()
    }

    #[test]
    fn rust_char_escapes_close_on_the_real_quote() {
        assert_eq!(kinds("rust", r"let q = '\''; let n = 1;"), [(Kind::Keyword, "let"), (Kind::String, r"'\''"), (Kind::Keyword, "let"), (Kind::Number, "1")]);
        assert_eq!(kinds("rust", r"'\n' '\u{1F600}' '\\'"), [(Kind::String, r"'\n'"), (Kind::String, r"'\u{1F600}'"), (Kind::String, r"'\\'")]);
    }

    #[test]
    fn a_hash_comments_only_after_a_space_or_at_the_line_start() {
        assert!(kinds("sh", "echo $# ${#a[@]} url#frag").is_empty());
        assert_eq!(kinds("sh", "echo hi # note\n# top"), [(Kind::Comment, "# note"), (Kind::Comment, "# top")]);
        assert_eq!(kinds("yaml", "a: 1 # c\nb: x#y"), [(Kind::Number, "1"), (Kind::Comment, "# c")]);
    }

    #[test]
    fn exponents_and_digit_separators_stay_in_the_number() {
        assert_eq!(kinds("py", "x = 1e-5 + 2E+3"), [(Kind::Number, "1e-5"), (Kind::Number, "2E+3")]);
        assert_eq!(kinds("cpp", "int n = 1'000'000;"), [(Kind::Keyword, "int"), (Kind::Number, "1'000'000")]);
        // Hex digits are not exponents.
        assert_eq!(kinds("c", "0x1e-5"), [(Kind::Number, "0x1e"), (Kind::Number, "5")]);
    }

    #[test]
    fn a_diff_is_coloured_by_line() {
        let code = "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\n+new\n same\n";
        let runs = tokenize("diff", code);
        assert_eq!(
            runs,
            [(Kind::Hunk, "--- a/f\n+++ b/f\n@@ -1 +1 @@\n"), (Kind::Removed, "-old\n"), (Kind::Added, "+new\n"), (Kind::Plain, " same\n")]
        );
        assert_eq!(tokenize("Patch", "+x").first(), Some(&(Kind::Added, "+x")));
        assert_eq!(runs.iter().map(|(_, s)| *s).collect::<String>(), code);
    }

    /// WCAG contrast of two opaque colours.
    fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
        let lum = |c: egui::Color32| {
            let lin = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn every_built_in_theme_reads_at_4_5_on_its_code_block() {
        for theme in Theme::builtins() {
            let bg = theme.colors.code_background.to_color32();
            let colors = Colors::new(&theme, bg);
            let (accent, ink) = (theme.colors.accent.to_color32(), theme.tokens().accent_ink);
            for c in colors.all() {
                assert!(contrast(c, bg) >= 4.5, "{}: {c:?} on {bg:?} is {:.2}", theme.name, contrast(c, bg));
                assert!(c != accent && c != ink, "{}: purple means you", theme.name);
            }
        }
    }

    #[test]
    fn runs_cover_the_code() {
        let code = "fn main() {\n    let x = 42; // answer\n    println!(\"hi {}\", x);\n}\n";
        let joined: String = tokenize("rust", code).iter().map(|(_, s)| *s).collect();
        assert_eq!(joined, code);
    }

    #[test]
    fn rust_keywords_strings_comments_numbers() {
        assert_eq!(
            kinds("rust", "let s = \"a\\\"b\"; // note\nlet n = 0xFF_u8;"),
            [
                (Kind::Keyword, "let"),
                (Kind::String, "\"a\\\"b\""),
                (Kind::Comment, "// note"),
                (Kind::Keyword, "let"),
                (Kind::Number, "0xFF_u8"),
            ]
        );
    }

    #[test]
    fn rust_lifetimes_are_not_strings_but_chars_are() {
        assert_eq!(kinds("rust", "fn f<'a>(x: &'a str) -> char { 'z' }"), [(Kind::Keyword, "fn"), (Kind::String, "'z'")]);
    }

    #[test]
    fn range_dots_stay_out_of_numbers() {
        assert_eq!(kinds("rust", "for i in 0..10 {}"), [(Kind::Keyword, "for"), (Kind::Keyword, "in"), (Kind::Number, "0"), (Kind::Number, "10")]);
        assert_eq!(kinds("py", "x = 3.14"), [(Kind::Number, "3.14")]);
    }

    #[test]
    fn digits_inside_words_are_plain() {
        assert!(kinds("js", "var x1 = y2;").iter().all(|(k, _)| *k == Kind::Keyword));
    }

    #[test]
    fn block_comments_and_multiline_strings_run_on() {
        assert_eq!(kinds("c", "/* a\nb */ int x;"), [(Kind::Comment, "/* a\nb */"), (Kind::Keyword, "int")]);
        assert_eq!(kinds("python", "s = '''a\nb''' + 1"), [(Kind::String, "'''a\nb'''"), (Kind::Number, "1")]);
        // Never closed: runs to the end instead of panicking.
        assert_eq!(kinds("c", "/* open"), [(Kind::Comment, "/* open")]);
    }

    #[test]
    fn an_open_string_ends_with_its_line() {
        assert_eq!(kinds("js", "let a = 'oops\nlet b"), [(Kind::Keyword, "let"), (Kind::String, "'oops"), (Kind::Keyword, "let")]);
    }

    #[test]
    fn sql_ignores_case_and_hash_is_plain() {
        assert_eq!(kinds("SQL", "Select * FROM t -- all"), [(Kind::Keyword, "Select"), (Kind::Keyword, "FROM"), (Kind::Comment, "-- all")]);
        assert!(kinds("c", "# not a comment").is_empty());
    }

    #[test]
    fn fence_names_and_unknown_languages() {
        assert!(lang("Rust").is_some() && lang("js title=\"x\"").is_some() && lang("c++").is_some());
        assert!(lang("brainfuck").is_none() && lang("").is_none());
        assert_eq!(tokenize("brainfuck", "+-"), [(Kind::Plain, "+-")]);
    }

    #[test]
    fn long_code_stays_plain() {
        let code = "let x = 1;\n".repeat(1000);
        assert_eq!(tokenize("rust", &code).len(), 1);
    }

    #[test]
    fn multibyte_text_does_not_split_a_character() {
        let code = "let s = \"héllo wörld ✓\"; // ünï";
        let joined: String = tokenize("rust", code).iter().map(|(_, s)| *s).collect();
        assert_eq!(joined, code);
        assert_eq!(kinds("rust", code)[1], (Kind::String, "\"héllo wörld ✓\""));
    }
}
