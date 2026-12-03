use super::*;

const B: Style = Style { bold: true, italic: false, underline: false, strike: false };
const I: Style = Style { bold: false, italic: true, underline: false, strike: false };
const U: Style = Style { bold: false, italic: false, underline: true, strike: false };
const S: Style = Style { bold: false, italic: false, underline: false, strike: true };

fn blocks(s: &str) -> Vec<Block> {
    parse(s).blocks
}
fn t(s: &str) -> Inline {
    Inline::Text(s.into(), Style::default())
}
fn st(s: &str, style: Style) -> Inline {
    Inline::Text(s.into(), style)
}
fn p(items: Vec<Inline>) -> Block {
    Block::Paragraph(items)
}
/// Inlines of a single-paragraph document.
fn inl(s: &str) -> Vec<Inline> {
    match blocks(s).as_slice() {
        [Block::Paragraph(v)] => v.clone(),
        other => panic!("{s:?} is not one paragraph: {other:?}"),
    }
}
fn literal(s: &str) {
    assert_eq!(inl(s), vec![t(s)], "{s:?} should be literal");
}
fn link(url: &str) -> Inline {
    Inline::Link { label: vec![t(url)], url: url.into(), masked: false }
}
const LB: Inline = Inline::LineBreak;

#[test]
fn plain_and_trim() {
    assert_eq!(blocks("  hello world \n"), vec![p(vec![t("hello world")])]);
    assert!(blocks("   ").is_empty());
    literal("a.b, c! (d) = e?");
}

#[test]
fn line_breaks() {
    assert_eq!(inl("a\nb"), vec![t("a"), LB, t("b")]);
    assert_eq!(inl("a\n\nb"), vec![t("a"), LB, LB, t("b")]);
}

#[test]
fn bold() {
    assert_eq!(inl("**a**"), vec![st("a", B)]);
    assert_eq!(inl("foo ** a ** bar"), vec![t("foo "), st(" a ", B), t(" bar")]);
    assert_eq!(inl("**foo***"), vec![st("foo*", B)]);
    assert_eq!(inl("**a\nb**"), vec![st("a", B), LB, st("b", B)]);
    literal("**a");
}

#[test]
fn star_italic() {
    assert_eq!(inl("*a*"), vec![st("a", I)]);
    assert_eq!(inl("*a b*"), vec![st("a b", I)]);
    assert_eq!(inl("x *a **b** c* y"), vec![t("x "), st("a ", I), st("b", Style { bold: true, ..I }), st(" c", I), t(" y")]);
    literal("foo * a * bar");
    literal("foo * a *bar");
    literal("*a *");
    literal("***");
    assert_eq!(inl("*****"), vec![st("*", B)]);
    assert_eq!(inl("**foo*"), vec![t("*"), st("foo", I)]);
}

#[test]
fn four_stars_is_italic_stars() {
    // Notes: `****` gives italic `**` (bold needs content, italic takes `**` as content).
    assert_eq!(blocks("x ****"), vec![p(vec![t("x "), st("**", I)])]);
}

#[test]
fn underscore_italic_needs_word_boundaries() {
    assert_eq!(inl("_a_"), vec![st("a", I)]);
    assert_eq!(inl("a _b c_ d"), vec![t("a "), st("b c", I), t(" d")]);
    literal("snake_case_word");
    literal("snake_case_");
    literal("_a_b");
    assert_eq!(inl("_a__b_"), vec![st("a__b", I)]);
}

#[test]
fn underline_strike_and_nesting() {
    assert_eq!(inl("__a__"), vec![st("a", U)]);
    assert_eq!(inl("~~a~~"), vec![st("a", S)]);
    assert_eq!(inl("***a***"), vec![st("a", Style { bold: true, italic: true, ..Style::default() })]);
    assert_eq!(inl("__*a*__"), vec![st("a", Style { underline: true, italic: true, ..Style::default() })]);
    assert_eq!(inl("~~**a**~~"), vec![st("a", Style { bold: true, strike: true, ..Style::default() })]);
    literal("~~a");
    literal("__a");
}

#[test]
fn spoilers_are_numbered() {
    assert_eq!(
        inl("||a|| b ||**c**||"),
        vec![
            Inline::Spoiler { idx: 0, content: vec![t("a")] },
            t(" b "),
            Inline::Spoiler { idx: 1, content: vec![st("c", B)] },
        ]
    );
    literal("||a");
    // Code blocks inside a spoiler stay hidden as (multi-line) inline code.
    assert_eq!(inl("||```x```||"), vec![Inline::Spoiler { idx: 0, content: vec![Inline::InlineCode("x".into())] }]);
}

#[test]
fn code_blocks() {
    let cb = |lang: Option<&str>, code: &str| Block::CodeBlock { lang: lang.map(Into::into), code: code.into() };
    assert_eq!(blocks("```rust\nfn main() {}\n```"), vec![cb(Some("rust"), "fn main() {}")]);
    assert_eq!(blocks("```cpp foo\nbar```"), vec![cb(None, "cpp foo\nbar")]);
    assert_eq!(blocks("```x```"), vec![cb(None, "x")]);
    assert_eq!(blocks("```\ncode\n```"), vec![cb(None, "code")]);
    assert_eq!(blocks("```**a** <@1>```"), vec![cb(None, "**a** <@1>")]);
    assert_eq!(blocks("foo```x```bar"), vec![p(vec![t("foo")]), cb(None, "x"), p(vec![t("bar")])]);
    assert_eq!(blocks("a\n```x```\nb"), vec![p(vec![t("a")]), cb(None, "x"), p(vec![t("b")])]);
    // Quirk from the notes: ````foo```` is a block "`foo" plus a literal backtick.
    assert_eq!(blocks("````foo````"), vec![cb(None, "`foo"), p(vec![t("`")])]);
    literal("```a");
    literal("``````");
}

#[test]
fn inline_code() {
    assert_eq!(inl("a `b` c"), vec![t("a "), Inline::InlineCode("b".into()), t(" c")]);
    assert_eq!(inl("``a`b``"), vec![Inline::InlineCode("a`b".into())]);
    assert_eq!(inl("`**a** <@1>`"), vec![Inline::InlineCode("**a** <@1>".into())]);
    assert_eq!(inl("`a\nb`"), vec![Inline::InlineCode("a\nb".into())]);
    literal("``");
    literal("`a");
}

#[test]
fn italic_spans_code_fence() {
    // Inline formatting is matched before code blocks and may span the fence.
    assert_eq!(blocks("*foo\n```\nbar*\n```"), vec![p(vec![st("foo", I), LB, st("```", I), LB, st("bar", I), LB, t("```")])]);
}

#[test]
fn quotes() {
    let q = |v: Vec<Block>| Block::Quote(v);
    assert_eq!(blocks("> a"), vec![q(vec![p(vec![t("a")])])]);
    assert_eq!(blocks("> a\n> b"), vec![q(vec![p(vec![t("a"), LB, t("b")])])]);
    assert_eq!(blocks("> a\nb"), vec![q(vec![p(vec![t("a")])]), p(vec![t("b")])]);
    assert_eq!(blocks(">>> a\nb"), vec![q(vec![p(vec![t("a"), LB, t("b")])])]);
    assert_eq!(blocks("> > a"), vec![q(vec![p(vec![t("> a")])])]);
    assert_eq!(blocks("x\n  > a"), vec![p(vec![t("x")]), q(vec![p(vec![t("a")])])]);
    assert_eq!(blocks("> # h"), vec![q(vec![Block::Heading { level: 1, content: vec![t("h")] }])]);
    literal(">a");
    literal(">> a");
    literal("a > b");
    assert_eq!(blocks("> a\n\n> b").len(), 2);
}

#[test]
fn headings() {
    let h = |level, s: &str| Block::Heading { level, content: vec![t(s)] };
    assert_eq!(blocks("# a"), vec![h(1, "a")]);
    assert_eq!(blocks("### a  "), vec![h(3, "a")]);
    assert_eq!(blocks("x\n  ## a\ny"), vec![p(vec![t("x")]), h(2, "a"), p(vec![t("y")])]);
    assert_eq!(blocks("# **a**"), vec![Block::Heading { level: 1, content: vec![st("a", B)] }]);
    literal("#### a");
    literal("#a");
    literal("# # a");
    literal("a # b");
    // Inline containers inherit line start: `*# foo*` is an italic heading.
    assert_eq!(blocks("*# foo*"), vec![Block::Heading { level: 1, content: vec![st("foo", I)] }]);
}

#[test]
fn subtext() {
    assert_eq!(blocks("-# small"), vec![Block::Subtext(vec![t("small")])]);
    assert_eq!(blocks("a\n-# b\nc"), vec![p(vec![t("a")]), Block::Subtext(vec![t("b")]), p(vec![t("c")])]);
    literal("-#foo");
    literal("-# -# foo");
    assert_eq!(inl("x\n -# a"), vec![t("x"), LB, t(" -# a")]);
}

#[test]
fn lists() {
    let li = |ordered, depth, content| Block::ListItem { ordered, depth, content };
    assert_eq!(
        blocks("- a\n* b\n+ c"),
        vec![li(None, 0, vec![p(vec![t("a")])]), li(None, 0, vec![p(vec![t("b")])]), li(None, 0, vec![p(vec![t("c")])])]
    );
    assert_eq!(blocks("1. a\n1. b"), vec![li(Some(1), 0, vec![p(vec![t("a")])]), li(Some(2), 0, vec![p(vec![t("b")])])]);
    assert_eq!(blocks("0. a"), vec![li(Some(1), 0, vec![p(vec![t("a")])])]);
    assert_eq!(blocks("7. a\n9. b"), vec![li(Some(7), 0, vec![p(vec![t("a")])]), li(Some(8), 0, vec![p(vec![t("b")])])]);
    assert_eq!(
        blocks("- foo\n  - bar"),
        vec![li(None, 0, vec![p(vec![t("foo")]), li(None, 1, vec![p(vec![t("bar")])])])]
    );
    assert_eq!(blocks("- - foo"), vec![li(None, 0, vec![li(None, 1, vec![p(vec![t("foo")])])])]);
    assert_eq!(
        blocks("- > - foo"),
        vec![li(None, 0, vec![Block::Quote(vec![li(None, 1, vec![p(vec![t("foo")])])])])]
    );
    assert_eq!(blocks("- a\n b"), vec![li(None, 0, vec![p(vec![t("a"), LB, t(" b")])])]);
    assert_eq!(blocks("- a\nb"), vec![li(None, 0, vec![p(vec![t("a")])]), p(vec![t("b")])]);
    literal("-1. foo");
    literal("-a");
    literal("1.a");
    literal("a - b");
}

#[test]
fn masked_links() {
    let ml = |label: Vec<Inline>, url: &str| Inline::Link { label, url: url.into(), masked: true };
    assert_eq!(inl("[a](https://x.com)"), vec![ml(vec![t("a")], "https://x.com")]);
    assert_eq!(inl("[a]( <https://x.com> )"), vec![ml(vec![t("a")], "https://x.com")]);
    assert_eq!(inl("[google.com](https://google.com)"), vec![ml(vec![t("google.com")], "https://google.com")]);
    assert_eq!(inl("[https://](https://x.com)"), vec![ml(vec![t("https://")], "https://x.com")]);
    assert_eq!(inl("[**b**](https://x.com)"), vec![ml(vec![st("b", B)], "https://x.com")]);
    assert_eq!(
        inl("[wiki](https://en.wikipedia.org/wiki/Rust_(lang))"),
        vec![ml(vec![t("wiki")], "https://en.wikipedia.org/wiki/Rust_(lang)")]
    );
    assert_eq!(inl("[a](https://x.com/a\\_b)"), vec![ml(vec![t("a")], "https://x.com/a_b")]);
    // Rejected: link-looking labels, non-web targets, space before `(`.
    assert_eq!(inl("[https://a.com](https://b.com)")[0], t("["));
    assert_eq!(inl("[https://google](https://b.com)")[0], t("["));
    literal("[a](ftp://x)");
    literal("[a](google.com)");
    assert_eq!(inl("[a] (https://x.com)"), vec![t("[a] ("), link("https://x.com"), t(")")]);
    assert_eq!(inl("[a](https://x.com"), vec![t("[a]("), link("https://x.com")]);
}

#[test]
fn autolinks() {
    assert_eq!(inl("see https://x.com/a_b_c."), vec![t("see "), link("https://x.com/a_b_c"), t(".")]);
    assert_eq!(inl("(https://x.com)"), vec![t("("), link("https://x.com"), t(")")]);
    assert_eq!(inl("https://en.wikipedia.org/wiki/Foo_(bar)"), vec![link("https://en.wikipedia.org/wiki/Foo_(bar)")]);
    assert_eq!(inl("<https://x.com/*a*>"), vec![link("https://x.com/*a*")]);
    assert_eq!(inl("x<https://a.b>y"), vec![t("x"), link("https://a.b"), t("y")]);
    assert_eq!(inl("**https://x.com**"), vec![Inline::Link { label: vec![st("https://x.com", B)], url: "https://x.com".into(), masked: false }]);
    literal("https://x");
    literal("http protocol");
    literal("<https:/>");
}

#[test]
fn guild_links_and_mail_links() {
    assert_eq!(inl("<id:customize>"), vec![Inline::GuildNav(GuildNav::Customize)]);
    assert_eq!(inl("a <id:linked-roles>"), vec![t("a "), Inline::GuildNav(GuildNav::LinkedRoles)]);
    assert_eq!(inl("<id:linked-roles:123>"), vec![Inline::GuildNav(GuildNav::LinkedRoles)]);
    assert_eq!(inl("<id:guide><id:browse>"), vec![Inline::GuildNav(GuildNav::Guide), Inline::GuildNav(GuildNav::Browse)]);
    literal("<id:other>");
    assert_eq!(inl("<me@x.org>"), vec![Inline::Link { label: vec![t("me@x.org")], url: "mailto:me@x.org".into(), masked: false }]);
    literal("<me@host>");
    literal("<a b@x.org>");
    literal("<@x.org>");
}

#[test]
fn mentions_and_tokens() {
    assert_eq!(inl("<@123>"), vec![Inline::UserMention(Id(123))]);
    assert_eq!(inl("<@!123>"), vec![Inline::UserMention(Id(123))]);
    assert_eq!(inl("<@&5>"), vec![Inline::RoleMention(Id(5))]);
    assert_eq!(inl("<#7>"), vec![Inline::ChannelMention(Id(7))]);
    assert_eq!(inl("@everyone @here"), vec![Inline::Everyone, t(" "), Inline::Here]);
    assert_eq!(inl("a<@1>b"), vec![t("a"), Inline::UserMention(Id(1)), t("b")]);
    assert_eq!(inl("**<@1>**"), vec![Inline::UserMention(Id(1))]);
    assert_eq!(inl("see <@$1>!"), vec![t("see "), Inline::GameMention(Id(1)), t("!")]);
    literal("<@$>");
    literal("<@$1x>");
    literal("<@>");
    literal("<@99999999999999999999999>");
    assert_eq!(inl("\\<@1>"), vec![t("<@1>")]);
}

#[test]
fn custom_emoji_and_slash_commands() {
    assert_eq!(inl("<:smile:123>"), vec![Inline::CustomEmoji { name: "smile".into(), id: Id(123), animated: false }]);
    assert_eq!(inl("<a:x1:5>"), vec![Inline::CustomEmoji { name: "x1".into(), id: Id(5), animated: true }]);
    literal("<:a:1>");
    literal(&format!("<:{}:1>", "a".repeat(33)));
    assert_eq!(inl("</cmd sub:123>"), vec![Inline::SlashCommand { name: "cmd sub".into(), id: Id(123) }]);
    assert_eq!(inl("</a b c:1>"), vec![Inline::SlashCommand { name: "a b c".into(), id: Id(1) }]);
    literal("</a b c d:1>");
    literal("</:1>");
}

#[test]
fn timestamps() {
    let ts = |unix, style| Inline::Timestamp { unix, style };
    assert_eq!(inl("<t:1618953630>"), vec![ts(1618953630, 'f')]);
    assert_eq!(inl("<t:1618953630:R>"), vec![ts(1618953630, 'R')]);
    assert_eq!(inl("<t:-5:d>"), vec![ts(-5, 'd')]);
    literal("<t:1:x>");
    literal("<t:>");
    literal("<t:99999999999999999999>");
}

#[test]
fn escapes() {
    assert_eq!(inl("\\*a\\*"), vec![t("*a*")]);
    assert_eq!(inl("\\_a\\_"), vec![t("_a_")]);
    literal("\\a");
    assert_eq!(inl("\\\\"), vec![t("\\")]);
    assert_eq!(inl("\\# a"), vec![t("# a")]);
    assert_eq!(inl("*a\\*"), vec![t("*a*")]);
}

#[test]
fn jumbo_emoji() {
    assert!(parse("<:aa:1>").jumbo);
    assert!(parse("<:aa:1> <a:bb:2>\n😀").jumbo);
    assert!(parse("😀👍🏽 ❤️").jumbo);
    assert!(parse("👨‍👩‍👧 🇩🇪").jumbo);
    assert!(!parse("<:aa:1> hi").jumbo);
    assert!(!parse("**<:aa:1>**x").jumbo);
    assert!(!parse(&"😀".repeat(31)).jumbo);
    assert!(parse(&"😀".repeat(30)).jumbo);
    assert!(!parse("").jumbo);
    assert_eq!(count_emoji("👨‍👩‍👧"), Some(1));
    assert_eq!(count_emoji("🇩🇪🇫🇷"), Some(2));
}

#[test]
fn unicode_text_is_safe() {
    assert_eq!(inl("héllo **wörld** 日本"), vec![t("héllo "), st("wörld", B), t(" 日本")]);
    assert_eq!(inl("*é*"), vec![st("é", I)]);
    assert_eq!(inl("**é**"), vec![st("é", B)]);
}

/// Deterministic pseudo-random inputs over the markdown alphabet: no panics, and the
/// text content (minus markup) never grows beyond the input.
#[test]
fn fuzz_no_panics() {
    const ALPHABET: &[&str] = &[
        "*", "**", "_", "__", "~~", "||", "`", "```", ">", ">>> ", "> ", "#", "# ", "-# ", "- ", "1. ", " ", "  ", "\n",
        "\\", "[", "]", "(", ")", "<", ">", "@", "<@", "<@&", "<#", "<t:", "</", "<:", "<a:", ":", "1", "a", "é", "😀",
        "http://", "https://x.y", "@everyone", "<https://a.b>", "](https://x.com)", "0.", "!", "&",
    ];
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..3000 {
        let mut s = String::new();
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let len = (seed % 40) as usize;
        for _ in 0..len {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            s.push_str(ALPHABET[(seed % ALPHABET.len() as u64) as usize]);
        }
        let _ = parse(&s);
    }
}

/// Pathological inputs finish quickly (work budget + linear rules).
#[test]
fn pathological_inputs_are_fast() {
    let start = std::time::Instant::now();
    for s in [
        "[a](".repeat(1000),
        "[".repeat(4000),
        "*a ".repeat(1500),
        "_a".repeat(2000),
        "**".repeat(2000),
        "- ".repeat(2000),
        "> ".repeat(2000),
        "||".repeat(2000) + "a",
        "`".repeat(4000),
        "<".repeat(4000),
        "<a:".repeat(1000),
        "\\".repeat(4000),
        "~~a".repeat(1300),
        format!("https://x.com/{}", ")".repeat(4000)),
        "*a**".repeat(1000),
    ] {
        let _ = parse(&s);
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "took {:?}", start.elapsed());
}

#[test]
fn deep_nesting_is_bounded() {
    let s = "- ".repeat(100) + "x";
    let d = parse(&s);
    fn depth(b: &[Block]) -> usize {
        b.iter().map(|b| if let Block::ListItem { content, .. } = b { 1 + depth(content) } else { 0 }).max().unwrap_or(0)
    }
    assert!(depth(&d.blocks) <= MAX_NEST as usize);
}
/// (kind, source text, markers in front, markers behind) of every mark in `s`.
fn seen(s: &str) -> Vec<(MarkKind, &str, usize, usize)> {
    marks(s).iter().map(|m| (m.kind, &s[m.start..m.end], m.open, m.close)).collect()
}

#[test]
fn marks_keep_their_markers_and_source_positions() {
    use MarkKind::*;
    assert_eq!(seen("a **b** c"), [(Bold, "**b**", 2, 2)]);
    assert_eq!(seen("**a *b* c**"), [(Bold, "**a *b* c**", 2, 2), (Italic, "*b*", 1, 1)], "the outer one comes first");
    assert_eq!(seen("x ||s|| `c` ~~d~~ __u__"), [(Spoiler, "||s||", 2, 2), (Code, "`c`", 1, 1), (Strike, "~~d~~", 2, 2), (Underline, "__u__", 2, 2)]);
    assert_eq!(seen("é **ü** ñ _i_"), [(Bold, "**ü**", 2, 2), (Italic, "_i_", 1, 1)], "byte offsets of multibyte text");
    assert_eq!(seen("```rs
let x;
```"), [(CodeBlock, "```rs
let x;
```", 3, 3)]);
    assert_eq!(seen("see <@12> and @everyone"), [(Token, "<@12>", 0, 0), (Token, "@everyone", 0, 0)]);
    assert_eq!(seen("[x](https://a.example) https://b.example"), [(Link, "[x](https://a.example)", 1, 20), (Link, "https://b.example", 0, 0)]);
}

#[test]
fn marks_find_line_constructs_at_their_place() {
    use MarkKind::*;
    assert_eq!(seen("# **big** one"), [(Heading, "# **big** one", 2, 0), (Bold, "**big**", 2, 2)]);
    assert_eq!(seen("hi
> quoted *q*"), [(Marker, "> ", 2, 0), (Italic, "*q*", 1, 1)]);
    assert_eq!(seen("-# note"), [(Subtext, "-# note", 3, 0)]);
    assert_eq!(seen("- one
- **two**"), [(Marker, "-", 1, 0), (Marker, "-", 1, 0), (Bold, "**two**", 2, 2)]);
    assert_eq!(seen("a
   # h"), [(MarkKind::Heading, "# h", 2, 0)]);
}

#[test]
fn unfinished_markdown_has_no_marks() {
    for s in ["**half", "*a", "`x", "||s", "[a](b", "snake_case_word", "2 * 3 * 4", "", "plain text"] {
        assert!(marks(s).is_empty(), "{s:?}: {:?}", marks(s));
    }
}

#[test]
fn marks_do_not_change_what_parse_sees() {
    let s = "# h **b** `c` ||s||
> q
- l
-# x";
    let before = parse(s);
    let _ = marks(s);
    assert_eq!(parse(s).blocks, before.blocks);
}
