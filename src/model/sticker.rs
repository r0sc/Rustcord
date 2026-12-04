//! Stickers of the picker: a server's own (GUILD_CREATE `stickers`, GUILD_STICKERS_UPDATE) and
//! the standard packs (`GET /sticker-packs`), what each needs to be sent, and the picker search.
//! The stickers already in messages stay `StickerItem`.

use super::{null_default, Id};
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}

/// One sticker. Server stickers carry `guild_id` and `available`; standard ones `pack_id`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sticker {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// Comma-separated words that find it (a standard sticker's are its related emoji names).
    #[serde(deserialize_with = "null_default")]
    pub tags: String,
    pub description: Option<String>,
    /// 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    #[serde(deserialize_with = "null_default")]
    pub format_type: u8,
    /// False once a server lost the boost level that held the sticker.
    #[serde(default = "yes")]
    pub available: bool,
    pub guild_id: Option<Id>,
    pub pack_id: Option<Id>,
}

/// A standard pack (`GET /sticker-packs`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct StickerPack {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub stickers: Vec<Sticker>,
    pub cover_sticker_id: Option<Id>,
}

/// The answer of `GET /sticker-packs`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct StickerPacks {
    #[serde(deserialize_with = "null_default")]
    pub sticker_packs: Vec<StickerPack>,
}

/// Whether a sticker can be sent in the channel, and if not, why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerUse {
    Ok,
    /// Another server's sticker without Nitro.
    NeedsNitro,
    /// Another server's sticker where the channel lacks Use External Stickers.
    NeedsPermission,
    /// Its server lost the boost level that held it.
    Unavailable,
    /// Not allowed, but FakeNitro sends its picture link instead (`plugins/fake_nitro.rs`).
    Link,
}

impl StickerUse {
    /// The line under a greyed sticker.
    pub fn hint(self) -> Option<&'static str> {
        match self {
            StickerUse::Ok | StickerUse::Link => None,
            StickerUse::NeedsNitro => Some("Stickers from other servers need Nitro"),
            StickerUse::NeedsPermission => Some("You can't use stickers from other servers in this channel"),
            StickerUse::Unavailable => Some("This server needs more boosts to keep this sticker"),
        }
    }
}

impl Sticker {
    /// `here` = the channel's server (None in a DM), `nitro` = the account's real `premium_type`
    /// is not 0, `external` = Use External Stickers here (always in a DM). Standard stickers are
    /// free; the server still has the last word, a refusal shows as an error.
    pub fn usable(&self, here: Option<Id>, nitro: bool, external: bool) -> StickerUse {
        match self.guild_id {
            None => StickerUse::Ok,
            Some(_) if !self.available => StickerUse::Unavailable,
            Some(g) if Some(g) == here => StickerUse::Ok,
            Some(_) if !nitro => StickerUse::NeedsNitro,
            Some(_) if !external => StickerUse::NeedsPermission,
            Some(_) => StickerUse::Ok,
        }
    }

    /// The search words (lowercase, trimmed) match the name or one of the tags: every word must
    /// be a part of one of them.
    pub fn matches(&self, query: &str) -> bool {
        let name = self.name.to_lowercase();
        let tags: Vec<String> = self.tags.split(',').map(|t| t.trim().to_lowercase()).collect();
        query.split_whitespace().all(|w| {
            let w = w.to_lowercase();
            name.contains(&w) || tags.iter().any(|t| t.contains(&w))
        })
    }

    /// Lottie stickers have no image Rustcord can draw (no renderer): the picker shows a card.
    pub fn is_lottie(&self) -> bool {
        self.format_type == 3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guild_sticker(guild: u64, available: bool) -> Sticker {
        Sticker { id: Id(1), name: "Wave".into(), tags: "hello, hi".into(), guild_id: Some(Id(guild)), available, format_type: 1, ..Default::default() }
    }

    #[test]
    fn other_servers_need_nitro_and_the_permission() {
        let s = guild_sticker(5, true);
        assert_eq!(s.usable(Some(Id(5)), false, false), StickerUse::Ok, "its own server needs neither");
        assert_eq!(s.usable(Some(Id(6)), false, true), StickerUse::NeedsNitro);
        assert_eq!(s.usable(Some(Id(6)), true, false), StickerUse::NeedsPermission);
        assert_eq!(s.usable(Some(Id(6)), true, true), StickerUse::Ok);
        assert_eq!(s.usable(None, false, true), StickerUse::NeedsNitro, "a DM is nobody's server");
        assert_eq!(s.usable(None, true, true), StickerUse::Ok);
        assert_eq!(guild_sticker(5, false).usable(Some(Id(5)), true, true), StickerUse::Unavailable);
        let standard = Sticker { id: Id(2), pack_id: Some(Id(9)), ..Default::default() };
        assert_eq!(standard.usable(None, false, true), StickerUse::Ok);
        assert!(StickerUse::NeedsNitro.hint().is_some() && StickerUse::Ok.hint().is_none());
    }

    #[test]
    fn search_reads_name_and_tags() {
        let s = guild_sticker(5, true);
        assert!(s.matches("wav") && s.matches("HELLO") && s.matches("hi wave") && s.matches(""));
        assert!(!s.matches("goodbye") && !s.matches("wave bye"));
    }

    #[test]
    fn packs_and_guild_stickers_parse() {
        let packs: StickerPacks = serde_json::from_str(
            r#"{"sticker_packs":[{"id":"1","name":"Wumpus","cover_sticker_id":"11","stickers":[{"id":"11","name":"Hi","tags":"wave","type":1,"format_type":3,"pack_id":"1"}]}]}"#,
        )
        .unwrap();
        let s = &packs.sticker_packs[0].stickers[0];
        assert_eq!((s.id, s.format_type, s.available, s.is_lottie(), s.guild_id), (Id(11), 3, true, true, None));
        let g: Sticker = serde_json::from_str(r#"{"id":"3","name":null,"tags":null,"format_type":4,"available":false,"guild_id":"7"}"#).unwrap();
        assert_eq!((g.name.as_str(), g.available, g.guild_id), ("", false, Some(Id(7))));
    }
}
