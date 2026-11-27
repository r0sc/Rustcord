//! Links inside `||spoilers||`: their previews stay under a cover until clicked.
//! shortcut: a plain scan of the text (code skipped, `||` pairs, `http(s)://` runs) instead of the
//! markdown parser's tree, which `ui::markdown` does not expose; swap it in when it does.

/// The text without code blocks and code spans (their `||` and links are not markup).
fn without_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_block = false;
    for (n, part) in text.split("```").enumerate() {
        if n > 0 {
            in_block = !in_block;
        }
        if in_block {
            continue;
        }
        // Inline code: the odd pieces between single backticks.
        for (k, piece) in part.split('`').enumerate() {
            if k % 2 == 0 {
                out.push_str(piece);
            }
        }
        out.push(' ');
    }
    out
}

/// Every `http(s)://` run of `text`, without trailing punctuation or the characters that end a
/// masked link or an angle-bracketed one.
fn urls(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        if tail.starts_with("http://") || tail.starts_with("https://") {
            let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '|' | '<' | '>' | ')' | ']' | '"')).unwrap_or(tail.len());
            let url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
            if url.len() > "https://".len() {
                found.push(url.to_owned());
            }
            rest = &tail[end.max(4)..];
        } else {
            rest = &tail[4..];
        }
    }
    found
}

/// The links of `content` that stand only inside spoilers.
pub(super) fn spoiler_only_links(content: &str) -> Vec<String> {
    if !content.contains("||") {
        return Vec::new();
    }
    let text = without_code(content);
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    let parts: Vec<&str> = text.split("||").collect();
    for (n, part) in parts.iter().enumerate() {
        // Pieces 1, 3, 5 … sit between a pair of `||`; a last unpaired piece is no spoiler.
        let paired = n % 2 == 1 && n + 1 < parts.len();
        urls(part).into_iter().for_each(|u| if paired { inside.push(u) } else { outside.push(u) });
    }
    inside.retain(|u| !outside.contains(u));
    inside.dedup();
    inside
}

/// Whether the embed of link `url` is a spoiler's (`links` from `spoiler_only_links`).
pub(super) fn covers_embed(links: &[String], url: Option<&str>) -> bool {
    let Some(u) = url.map(|u| u.trim_end_matches('/')) else { return false };
    links.iter().any(|l| l.trim_end_matches('/') == u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_only_inside_spoilers_are_found() {
        assert_eq!(spoiler_only_links("look ||https://a.example/x|| and https://b.example/y"), ["https://a.example/x"]);
        assert!(spoiler_only_links("no spoiler https://a.example/x").is_empty());
        assert!(spoiler_only_links("||https://a.example/x|| and again https://a.example/x").is_empty(), "also outside");
        assert_eq!(spoiler_only_links("||one|| ||[label](https://c.example/z).||"), ["https://c.example/z"]);
        assert_eq!(spoiler_only_links("> ||https://q.example, ok||"), ["https://q.example"]);
        assert!(spoiler_only_links("`||https://code.example||`").is_empty(), "inline code");
        assert!(spoiler_only_links("```\n||https://code.example||\n```").is_empty(), "code block");
        assert!(spoiler_only_links("|| https://open.example").is_empty(), "an unpaired || is no spoiler");
    }

    #[test]
    fn an_embed_matches_its_link_with_or_without_a_slash() {
        let links = vec!["https://a.example/x".to_owned()];
        assert!(covers_embed(&links, Some("https://a.example/x/")) && covers_embed(&links, Some("https://a.example/x")));
        assert!(!covers_embed(&links, Some("https://a.example/y")) && !covers_embed(&links, None));
    }
}
