//! The standard sticker packs the picker shows: asked for once, when its Stickers tab first
//! opens (never on a timer), kept for the session. A failure shows its text with a Retry that
//! the user clicks.

use crate::model::{Id, Sticker, StickerPack};
use crate::state::AppState;

#[derive(Debug, Default)]
pub enum StickerPacksState {
    #[default]
    NotAsked,
    Loading,
    Loaded(Vec<StickerPack>),
    Failed(String),
}

impl StickerPacksState {
    /// True once, when the packs have not been asked for yet or the user chose Retry: the
    /// caller sends `ChatCommand::StickerPacks` then.
    pub fn take_request(&mut self, retry: bool) -> bool {
        if matches!(self, Self::NotAsked) || (retry && matches!(self, Self::Failed(_))) {
            *self = Self::Loading;
            return true;
        }
        false
    }

    pub fn answer(&mut self, result: Result<Vec<StickerPack>, String>) {
        *self = match result {
            Ok(packs) => Self::Loaded(packs),
            Err(e) => Self::Failed(e),
        };
    }

    pub fn packs(&self) -> &[StickerPack] {
        match self {
            Self::Loaded(p) => p,
            _ => &[],
        }
    }
}

impl AppState {
    /// GUILD_STICKERS_UPDATE: the server's whole list.
    pub(in crate::state) fn set_guild_stickers(&mut self, guild_id: Id, stickers: Vec<Sticker>) {
        if let Some(g) = self.guild_mut(guild_id) {
            g.stickers = stickers;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packs_are_asked_for_once_and_retried_only_by_a_click() {
        let mut s = StickerPacksState::default();
        assert!(s.take_request(false));
        assert!(!s.take_request(false) && !s.take_request(true), "loading: no second request");
        s.answer(Err("offline".into()));
        assert!(!s.take_request(false), "a failure waits for the user");
        assert!(s.take_request(true));
        s.answer(Ok(vec![StickerPack::default()]));
        assert_eq!(s.packs().len(), 1);
        assert!(!s.take_request(true), "loaded packs stay for the session");
    }

    #[test]
    fn a_stickers_update_replaces_the_servers_list() {
        let mut s = AppState::default();
        s.guilds.push(crate::model::Guild { id: Id(1), ..Default::default() });
        let one = Sticker { id: Id(5), ..Default::default() };
        s.set_guild_stickers(Id(1), vec![one.clone(), one]);
        s.set_guild_stickers(Id(2), vec![Sticker::default()]);
        assert_eq!(s.guilds[0].stickers.len(), 2);
        s.set_guild_stickers(Id(1), Vec::new());
        assert!(s.guilds[0].stickers.is_empty(), "the last sticker deleted empties it");
    }
}
