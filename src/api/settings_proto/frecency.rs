//! The second settings proto, `FrecencyUserSettings` (`GET/PATCH /users/@me/settings-proto/2`,
//! USER_SETTINGS_PROTO_UPDATE type 2): favourite GIFs (field 2) and emoji frecency (field 6).
//!
//! Its top-level fields travel through the same paths as type 1's, shifted by `FRECENCY`: a
//! `SetSetting { top: FRECENCY + 2, .. }` saves to proto 2, and the gateway puts field `n` of a
//! type 2 update into `UserSettingsProto::raw` under `FRECENCY + n`. Both fields are a message
//! whose field 1 is a `map<string, message>`; an edit touches one entry and keeps the rest.
//!
//! UNVERIFIED wire format (no live payload could be captured): `FavoriteGIF { 1 format (1 image,
//! 2 video), 2 src, 3 width, 4 height, 5 order }` keyed by the page url, `FrecencyItem { 1
//! total_uses, 2 recent_uses (packed ms), 3 frecency, 4 score }` keyed by the unicode emoji or
//! the custom emoji id. Taken from discord-protos (docs/SETTINGS_NOTES.md).

use super::{Val, key, merged, parse, put_bytes, put_varint, string};
use crate::model::GifItem;

/// Top-level field `n` of proto 2 is `FRECENCY + n` wherever a proto 1 field number is expected.
pub const FRECENCY: u32 = 0x100;
/// `FrecencyUserSettings.favorite_gifs`.
pub const FAVORITE_GIFS: u32 = FRECENCY + 2;
/// `FrecencyUserSettings.emoji_frecency`.
pub const EMOJI_FRECENCY: u32 = FRECENCY + 6;
/// `FrecencyUserSettings.application_command_frecency`: `map<string, FrecencyItem>`. UNVERIFIED: field
/// number from discord-protos and the key (taken as the command id) are live-only; unread until a
/// live payload is compared.
/// Field 9, `application_frecency` (same map keyed by application id), is decoded and kept in `raw`
/// too, with the same live-only caveat; nothing orders by it yet.
pub const APP_COMMAND_FRECENCY: u32 = FRECENCY + 7;
/// Discord keeps the last ten uses of an item.
const RECENT: usize = 10;

/// The last varint field `n` of a parsed message (0 when absent).
fn num(f: &[super::Field<'_>], n: u32) -> u64 {
    f.iter().rev().filter(|x| x.num == n).find_map(|x| if let Val::Varint(v) = x.val { Some(v) } else { None }).unwrap_or(0)
}

/// `(key, value message)` of every entry of the `map<string, message>` in field 1 of `msg`
/// (one top-level field's bytes); later entries of the same key win.
pub fn read_map(msg: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Ok(fields) = parse(msg) else { return Vec::new() };
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for f in fields.iter().filter(|f| f.num == 1) {
        let Some(Ok(e)) = f.bytes().map(parse) else { continue };
        let Ok(Some(k)) = string(&e, 1) else { continue };
        let v = merged(&e, 2).unwrap_or_default();
        match out.iter_mut().find(|(x, _)| *x == k) {
            Some(slot) => slot.1 = v,
            None => out.push((k, v)),
        }
    }
    out
}

/// The favourite GIFs of field 2's bytes, newest first (`order` descending). The still preview
/// is not stored: `src` and `preview` are the stored link when it is a picture, else empty.
pub fn read_favorite_gifs(msg: &[u8]) -> Vec<GifItem> {
    let mut list: Vec<(u64, GifItem)> = read_map(msg)
        .into_iter()
        .filter_map(|(url, v)| {
            let f = parse(&v).ok()?;
            let src = string(&f, 2).ok()?.unwrap_or_default();
            // A video link cannot be shown as a picture here.
            let still = if num(&f, 1) == 2 { String::new() } else { src };
            let size = |n| u32::try_from(num(&f, n)).unwrap_or(0);
            Some((num(&f, 5), GifItem { category: None, url, src: still.clone(), preview: still, width: size(3), height: size(4) }))
        })
        .collect();
    list.sort_by_key(|(order, _)| std::cmp::Reverse(*order));
    list.into_iter().map(|(_, g)| g).collect()
}

/// `FavoriteGIF` for `g` whose media link is `media`, at sort position `order`.
pub fn favorite_gif(g: &GifItem, media: &str, order: u64) -> Vec<u8> {
    let path = media.split('?').next().unwrap_or_default().to_ascii_lowercase();
    let video = [".mp4", ".webm", ".mov"].iter().any(|e| path.ends_with(e));
    let mut m = Vec::new();
    key(&mut m, 1, 0);
    put_varint(&mut m, if video { 2 } else { 1 });
    put_bytes(&mut m, 2, media.as_bytes());
    for (n, v) in [(3, u64::from(g.width)), (4, u64::from(g.height)), (5, order)] {
        if v != 0 {
            key(&mut m, n, 0);
            put_varint(&mut m, v);
        }
    }
    m
}

/// The next `order` for a new favourite: one above the highest stored.
pub fn next_order(msg: &[u8]) -> u64 {
    read_map(msg).iter().filter_map(|(_, v)| parse(v).ok()).map(|f| num(&f, 5)).max().unwrap_or(0) + 1
}

/// `(total_uses, recent_uses)` of one `FrecencyItem` (recent: packed or unpacked).
pub fn read_item(item: &[u8]) -> (u32, Vec<u64>) {
    let Ok(f) = parse(item) else { return (0, Vec::new()) };
    let mut recent = Vec::new();
    for x in &f {
        match (x.num, &x.val) {
            (2, Val::Varint(v)) => recent.push(*v),
            (2, Val::Len(b)) => {
                let mut i = 0;
                while i < b.len() {
                    match super::varint(b, &mut i) {
                        Ok(v) => recent.push(v),
                        Err(_) => break,
                    }
                }
            }
            _ => {}
        }
    }
    (u32::try_from(num(&f, 1)).unwrap_or(u32::MAX), recent)
}

/// `(id, total_uses)` of each entry of a `map<id string, FrecencyItem>` field (7 or 9).
pub fn use_counts(msg: &[u8]) -> Vec<(u64, u32)> {
    read_map(msg).into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, read_item(&v).0))).collect()
}

/// Discord's frecency score: the use count times the average weight of the recent uses (100 up
/// to 3 days old, then 70, 50, 30 and 10 up to 15, 30, 45 and 80 days; older ones count 0).
pub fn score(total: u32, recent: &[u64], now_ms: u64) -> u32 {
    if recent.is_empty() {
        return 0;
    }
    const DAY: u64 = 86_400_000;
    let weight = |t: u64| match now_ms.saturating_sub(t) / DAY {
        0..=2 => 100u64,
        3..=14 => 70,
        15..=29 => 50,
        30..=44 => 30,
        45..=79 => 10,
        _ => 0,
    };
    let sum: u64 = recent.iter().map(|t| weight(*t)).sum();
    u32::try_from(u64::from(total) * sum / recent.len() as u64).unwrap_or(u32::MAX)
}

/// A `FrecencyItem` for one more use at `now_ms`: `old` (the stored item, if any) plus a use;
/// `at_least` (the local count) keeps a count that grew while the account had none.
pub fn bumped_item(old: Option<&[u8]>, at_least: u32, now_ms: u64) -> Vec<u8> {
    let (total, mut recent) = old.map_or((0, Vec::new()), read_item);
    let total = (total + 1).max(at_least);
    recent.push(now_ms);
    let recent = &recent[recent.len().saturating_sub(RECENT)..];
    let s = u64::from(score(total, recent, now_ms));
    let mut m = Vec::new();
    key(&mut m, 1, 0);
    put_varint(&mut m, u64::from(total));
    let mut packed = Vec::new();
    recent.iter().for_each(|t| put_varint(&mut packed, *t));
    put_bytes(&mut m, 2, &packed);
    for n in [3, 4] {
        key(&mut m, n, 0);
        put_varint(&mut m, s);
    }
    m
}

/// The key of an emoji in the frecency map: the unicode text, or a custom emoji's id.
pub fn emoji_key(local: &str) -> Option<String> {
    match local.strip_prefix('<').and_then(|t| t.strip_suffix('>')) {
        Some(inner) => inner.rsplit(':').next().filter(|id| id.parse::<u64>().is_ok()).map(str::to_owned),
        None => Some(local.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::settings_proto::{SettingValue, set_in, with_values};
    use base64::Engine as _;

    fn gif(url: &str) -> GifItem {
        GifItem { url: url.into(), src: "x".into(), preview: "x".into(), width: 320, height: 200, category: None }
    }

    fn put(url: &str, media: &str, order: u64) -> SettingValue {
        SettingValue::StrEntry { key: url.into(), value: Some(favorite_gif(&gif(url), media, order)) }
    }

    #[test]
    fn a_favourite_gif_round_trips_and_keeps_the_others() {
        let mut field = Vec::new();
        for (i, url) in ["https://t/a", "https://t/b"].iter().enumerate() {
            field = set_in(&field, &[1], &put(url, "https://m/x.gif", i as u64 + 1)).unwrap();
        }
        let list = read_favorite_gifs(&field);
        assert_eq!(list.iter().map(|g| g.url.as_str()).collect::<Vec<_>>(), ["https://t/b", "https://t/a"], "newest first");
        assert_eq!((list[0].src.as_str(), list[0].width, list[0].height), ("https://m/x.gif", 320, 200));
        assert_eq!(next_order(&field), 3);
        let removed = set_in(&field, &[1], &SettingValue::StrEntry { key: "https://t/a".into(), value: None }).unwrap();
        assert_eq!(read_favorite_gifs(&removed).len(), 1);
        let again = set_in(&field, &[1], &put("https://t/a", "https://m/y.mp4", 9)).unwrap();
        assert_eq!(read_map(&again).len(), 2, "replaced, not duplicated");
        assert!(read_favorite_gifs(&again)[0].src.is_empty(), "a video link is not a picture");
    }

    #[test]
    fn an_edit_of_proto_2_is_one_top_level_field() {
        let b64 = with_values("", 2, &[(vec![1], put("https://t/a", "https://m/x.gif", 1))]).unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        let top = parse(&bytes).unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].num, 2);
        assert_eq!(read_favorite_gifs(top[0].bytes().unwrap()).len(), 1);
    }

    #[test]
    fn frecency_items_count_and_score() {
        let now = 1_000_000_000_000u64;
        let one = bumped_item(None, 1, now);
        assert_eq!(read_item(&one), (1, vec![now]));
        let two = bumped_item(Some(&one), 1, now + 1000);
        assert_eq!(read_item(&two), (2, vec![now, now + 1000]));
        assert_eq!(read_item(&bumped_item(Some(&one), 7, now)).0, 7, "the local count wins when higher");
        let mut item = Vec::new();
        for i in 0..14 {
            item = bumped_item(Some(&item), 0, now + i);
        }
        assert_eq!((read_item(&item).0, read_item(&item).1.len()), (14, RECENT));
        assert_eq!(score(2, &[now, now - 40 * 86_400_000], now), 2 * (100 + 30) / 2);
        assert_eq!(score(3, &[], now), 0);
    }

    #[test]
    fn command_use_counts_read_by_id() {
        let now = 1_000_000_000_000u64;
        let mut field = Vec::new();
        for (id, n) in [("42", 3u32), ("7", 1)] {
            let mut item = Vec::new();
            for i in 0..n {
                item = bumped_item(Some(&item), 0, now + u64::from(i));
            }
            field = set_in(&field, &[1], &SettingValue::StrEntry { key: id.into(), value: Some(item) }).unwrap();
        }
        field = set_in(&field, &[1], &SettingValue::StrEntry { key: "not-an-id".into(), value: Some(bumped_item(None, 1, now)) }).unwrap();
        let mut counts = use_counts(&field);
        counts.sort();
        assert_eq!(counts, [(7, 1), (42, 3)]);
    }

    #[test]
    fn emoji_keys() {
        assert_eq!(emoji_key("👍").as_deref(), Some("👍"));
        assert_eq!(emoji_key("<:blob:42>").as_deref(), Some("42"));
        assert_eq!(emoji_key("<a:dance:7>").as_deref(), Some("7"));
        assert_eq!(emoji_key("<:bad:x>"), None);
    }
}
