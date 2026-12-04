//! FakeNitro (on by default): an account without Nitro can still pick the server emoji and
//! stickers Discord refuses it, and they go out as picture links that Discord shows as images.
//! The picker offers them (`ui/pickers.rs`, `pickers/stickers.rs`), the composer's Enter path
//! rewrites the emoji with `emoji_links`, a sticker goes as its `sticker_url`. Another server's
//! soundboard sound plays through my microphone instead of Discord's soundboard request
//! (`voice::soundboard::route`, the call picker), within the call's permissions. Reactions,
//! Lottie stickers (no picture to link) and accounts with Nitro stay as they are. Vencord has a
//! plugin of the same name; this one copies its behaviour, not its code.

use crate::model::{Id, Sticker};

/// The picture of a custom emoji at the size a message draws it.
pub fn emoji_url(id: Id, name: &str, animated: bool) -> String {
    let anim = if animated { "&animated=true" } else { "" };
    format!("https://cdn.discordapp.com/emojis/{id}.webp?size=48&quality=lossless&name={name}{anim}")
}

/// The picture of a sticker; None for a Lottie sticker, which has none.
pub fn sticker_url(s: &Sticker) -> Option<String> {
    let ext = match s.format_type {
        3 => return None,
        4 => "gif",
        _ => "png",
    };
    Some(format!("https://media.discordapp.net/stickers/{}.{ext}?size=160", s.id))
}

/// `text` with every `<:name:id>` / `<a:name:id>` that `locked` says I can't use here replaced
/// by its picture link, a space between the link and any word it touches. Err when the links
/// push the message over `max` characters; text without such an emoji comes back unchanged.
/// shortcut: emoji in code blocks are rewritten too, skip code spans if anyone writes them there.
pub fn emoji_links(text: &str, max: usize, locked: impl Fn(Id) -> bool) -> Result<String, String> {
    let (mut out, mut rest, mut changed) = (String::with_capacity(text.len()), text, false);
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match parse(tail).filter(|e| locked(e.id)) {
            Some(e) => {
                if out.ends_with(|c: char| !c.is_whitespace()) {
                    out.push(' ');
                }
                out.push_str(&emoji_url(e.id, e.name, e.animated));
                rest = &tail[e.len..];
                if rest.starts_with(|c: char| !c.is_whitespace()) {
                    out.push(' ');
                }
                changed = true;
            }
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    if changed && out.trim().chars().count() > max {
        return Err(format!("With the emoji as links this message is over {max} characters"));
    }
    Ok(out)
}

struct Wire<'a> {
    animated: bool,
    name: &'a str,
    id: Id,
    /// Bytes from `<` to `>`.
    len: usize,
}

/// The custom emoji `<:name:id>` or `<a:name:id>` that `s` starts with.
fn parse(s: &str) -> Option<Wire<'_>> {
    let end = s.find('>')?;
    let mut parts = s[1..end].split(':');
    let animated = match parts.next()? {
        "" => false,
        "a" => true,
        _ => return None,
    };
    let name = parts.next().filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))?;
    let id = Id(parts.next()?.parse().ok()?);
    parts.next().is_none().then_some(Wire { animated, name, id, len: end + 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEKW: &str = "https://cdn.discordapp.com/emojis/11.webp?size=48&quality=lossless&name=kekw";

    fn locked(id: Id) -> bool {
        id != Id(99)
    }

    #[test]
    fn a_locked_emoji_becomes_its_picture_link() {
        assert_eq!(emoji_links("<:kekw:11>", 2000, locked).unwrap(), KEKW);
        assert_eq!(emoji_links("lol<:kekw:11>!", 2000, locked).unwrap(), format!("lol {KEKW} !"), "spaced off from words");
        assert_eq!(emoji_links("<:mine:99> <@5> a < b", 2000, locked).unwrap(), "<:mine:99> <@5> a < b", "usable emoji and other <…> stay");
    }

    #[test]
    fn an_animated_emoji_keeps_moving() {
        assert_eq!(
            emoji_links("<a:party:12>", 2000, locked).unwrap(),
            "https://cdn.discordapp.com/emojis/12.webp?size=48&quality=lossless&name=party&animated=true"
        );
    }

    #[test]
    fn a_message_with_several_emoji_links_only_the_locked_ones() {
        let out = emoji_links("hi <:kekw:11><:mine:99> 😀 <a:party:12>", 2000, locked).unwrap();
        assert_eq!(out, format!("hi {KEKW} <:mine:99> 😀 https://cdn.discordapp.com/emojis/12.webp?size=48&quality=lossless&name=party&animated=true"));
    }

    #[test]
    fn links_over_the_limit_are_refused_and_text_without_any_is_left_alone() {
        let fits = format!("{}<:kekw:11>", "a".repeat(2000 - KEKW.len() - 1));
        assert_eq!(emoji_links(&fits, 2000, locked).unwrap().chars().count(), 2000);
        let over = format!("a{fits}");
        assert!(emoji_links(&over, 2000, locked).unwrap_err().contains("2000"));
        assert!(emoji_links(&over, 4000, locked).is_ok(), "Nitro's limit is the caller's max");
        let long = "a".repeat(2500);
        assert_eq!(emoji_links(&long, 2000, locked).unwrap(), long, "the usual length check handles plain text");
    }

    #[test]
    fn stickers_link_their_picture_and_lottie_has_none() {
        let s = |format_type| Sticker { id: Id(7), format_type, ..Default::default() };
        assert_eq!(sticker_url(&s(1)).unwrap(), "https://media.discordapp.net/stickers/7.png?size=160");
        assert_eq!(sticker_url(&s(2)).unwrap(), "https://media.discordapp.net/stickers/7.png?size=160", "APNG");
        assert_eq!(sticker_url(&s(4)).unwrap(), "https://media.discordapp.net/stickers/7.gif?size=160");
        assert_eq!(sticker_url(&s(3)), None);
    }
}
