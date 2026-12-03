//! The Welcome screen a join answer carried (`AccountEvent::Joined`), kept until the UI opens the
//! server just joined. At most a few: a screen nobody asked for is dropped by the next ones.

use crate::api::community::WelcomeScreen;
use crate::model::Id;

const KEPT: usize = 8;

impl super::AccountState {
    pub(super) fn keep_join_screen(&mut self, guild_id: Id, screen: WelcomeScreen) {
        self.join_screens.retain(|(g, _)| *g != guild_id);
        self.join_screens.push((guild_id, screen));
        if self.join_screens.len() > KEPT {
            self.join_screens.remove(0);
        }
    }

    /// The screen kept for a server just joined (once).
    pub fn take_join_screen(&mut self, guild_id: Id) -> Option<WelcomeScreen> {
        self.join_screens.iter().position(|(g, _)| *g == guild_id).map(|i| self.join_screens.remove(i).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::AccountEvent;
    use crate::state::AppState;

    fn screen(d: &str) -> WelcomeScreen {
        WelcomeScreen { description: d.into(), ..Default::default() }
    }

    #[test]
    fn a_join_screen_is_taken_once_and_the_oldest_of_many_goes() {
        let mut s = AppState::default();
        s.apply_account(AccountEvent::Joined { guild_id: Id(1), welcome: Box::new(screen("a")) });
        s.apply_account(AccountEvent::Joined { guild_id: Id(1), welcome: Box::new(screen("b")) });
        assert_eq!(s.account.take_join_screen(Id(1)).map(|w| w.description), Some("b".into()), "a newer answer replaces");
        assert_eq!(s.account.take_join_screen(Id(1)), None, "once");
        for g in 10..10 + KEPT as u64 + 1 {
            s.account.keep_join_screen(Id(g), screen("x"));
        }
        assert_eq!(s.account.take_join_screen(Id(10)), None);
        assert!(s.account.take_join_screen(Id(11)).is_some());
    }
}
