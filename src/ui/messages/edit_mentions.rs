//! Mentions in the inline edit box: `<@id>`, `<@!id>`, `<@&id>` and `<#id>` of the message being
//! edited read as `@name`, `@role` and `#channel` while editing, and go back to the ids the
//! message had when it is saved (`autocomplete::expand`, as the composer does for what is typed).
//! A mention whose name is unknown, a second one that would read the same as another, or one
//! glued to a word stays as it is, so nothing is ever sent as a different mention.
//!
//! OWNERSHIP: messages engineer.

use crate::model::Id;
use crate::ui::autocomplete::code_spans;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mention {
    User(Id),
    Role(Id),
    Channel(Id),
}

/// The mention a token at the start of `s` is, and its length in bytes.
fn token(s: &str) -> Option<(Mention, usize)> {
    let t = s.strip_prefix('<')?;
    let (build, rest): (fn(Id) -> Mention, &str) = if let Some(r) = t.strip_prefix("@&") {
        (Mention::Role, r)
    } else if let Some(r) = t.strip_prefix("@!").or_else(|| t.strip_prefix('@')) {
        (Mention::User, r)
    } else {
        (Mention::Channel, t.strip_prefix('#')?)
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    // The same digits the renderer reads; an id nobody knows stays as it is anyway.
    if !(1..=20).contains(&digits) || !rest[digits..].starts_with('>') {
        return None;
    }
    let id = rest[..digits].parse().ok().map(Id)?;
    Some((build(id), s.len() - rest.len() + digits + 1))
}

/// `text` with its known mentions as readable names, and the (readable, original) pairs that put
/// them back.
pub(super) fn collapse(text: &str, name_of: &dyn Fn(Mention) -> Option<String>) -> (String, Vec<(String, String)>) {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let spans = code_spans(text);
    let mut map: Vec<(String, String)> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if let Some(code) = spans.iter().find(|s| s.contains(&i)) {
            out.push_str(&text[i..code.end]);
            i = code.end;
            continue;
        }
        if let Some((m, len)) = token(&text[i..]) {
            let original = &text[i..i + len];
            let readable = name_of(m).filter(|n| !n.is_empty() && !n.contains(['\n', '<', '>'])).map(|n| if matches!(m, Mention::Channel(_)) { format!("#{n}") } else { format!("@{n}") });
            let glued = text[..i].chars().next_back().is_some_and(word) || text[i + len..].chars().next().is_some_and(word);
            let clash = |r: &str| map.iter().any(|(k, w)| k == r && w != original);
            // A name that already stands in the text literally would come back as a mention.
            if let Some(r) = readable.filter(|r| !glued && !clash(r) && !text.contains(r.as_str())) {
                if !map.iter().any(|(k, _)| *k == r) {
                    map.push((r.clone(), original.to_owned()));
                }
                out.push_str(&r);
                i += len;
                continue;
            }
        }
        let c = text[i..].chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8().max(1);
    }
    (out, map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::autocomplete::expand;

    const A: &str = "<@111111111111111111>";
    const B: &str = "<@!222222222222222222>";

    fn names(m: Mention) -> Option<String> {
        match m {
            Mention::User(Id(111111111111111111)) => Some("Alice".into()),
            Mention::User(Id(222222222222222222)) => Some("Alice".into()),
            Mention::User(Id(333333333333333333)) => Some("Bob Smith".into()),
            Mention::Role(Id(444444444444444444)) => Some("mods".into()),
            Mention::Channel(Id(555555555555555555)) => Some("general".into()),
            _ => None,
        }
    }

    #[test]
    fn mentions_read_as_names_and_come_back_exactly() {
        let text = "hi <@333333333333333333>, ask <@&444444444444444444> in <#555555555555555555>!";
        let (shown, map) = collapse(text, &names);
        assert_eq!(shown, "hi @Bob Smith, ask @mods in #general!");
        assert_eq!(expand(&shown, &map), text);
        let (shown, map) = collapse("<@!333333333333333333> hello", &names);
        assert_eq!(expand(&shown, &map), "<@!333333333333333333> hello", "the nickname form comes back as it was");
    }

    #[test]
    fn unknown_clashing_glued_and_code_mentions_stay() {
        let (shown, _) = collapse("<@999999999999999999> and <#999999999999999999>", &names);
        assert_eq!(shown, "<@999999999999999999> and <#999999999999999999>", "unknown ids");
        let (shown, map) = collapse(&format!("{A} and {B}"), &names);
        assert_eq!(shown, format!("@Alice and {B}"), "two people who read the same: the second stays");
        assert_eq!(expand(&shown, &map), format!("{A} and {B}"));
        assert_eq!(collapse(&format!("x{A}"), &names).0, format!("x{A}"), "glued to a word");
        assert_eq!(collapse(&format!("{A}x"), &names).0, format!("{A}x"));
        assert_eq!(collapse(&format!("see `{A}` and {A}"), &names).0, format!("see `{A}` and @Alice"), "code stays code");
        for odd in ["<@12>", "<@>", "<#abc>", "<@&>", "<@111111111111111111", "<< >>"] {
            assert_eq!(collapse(odd, &names).0, odd, "{odd}");
        }
        let lit = format!("hi @Alice and {A}");
        assert_eq!(collapse(&lit, &names).0, lit, "literal @Alice stays literal");
        assert_eq!(collapse("héllo <@111111111111111111> ünï", &names).0, "héllo @Alice ünï");
    }
}
