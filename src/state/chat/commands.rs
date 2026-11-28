//! Slash command indexes (`ChatCommand::FetchCommandIndex`): fetched when the user types `/`,
//! kept for the session, one request per server, DM and my own apps.
//!
//! OWNERSHIP: apps engineer.

use super::AppState;
use crate::backend::{CommandIndex, IndexScope};
use crate::model::Id;
use std::collections::HashMap;
use std::sync::Arc;

/// Indexes kept: a server's can hold thousands of commands.
const MAX_INDEXES: usize = 24;

#[derive(Debug, Clone)]
pub enum IndexState {
    Loading,
    Ready(Arc<CommandIndex>),
    /// Fetching failed; the picker offers "Try again", nothing retries by itself.
    Failed(String),
}

#[derive(Debug, Default)]
pub struct CommandState {
    pub indexes: HashMap<IndexScope, IndexState>,
}

/// What the picker of one channel can use right now.
#[derive(Debug, Default)]
pub struct ChannelCommands {
    pub ready: Vec<Arc<CommandIndex>>,
    pub loading: bool,
    pub failed: Option<String>,
}

impl AppState {
    /// The indexes that hold commands for `ch`: its server or DM, then my own apps.
    pub fn command_scopes(&self, ch: Id) -> Vec<IndexScope> {
        match self.channels.get(&ch) {
            Some(c) => vec![c.guild_id.map_or(IndexScope::Channel(ch), IndexScope::Guild), IndexScope::User],
            None => Vec::new(),
        }
    }

    /// Marks what `ch` still lacks as loading and returns it: the caller sends one request each.
    pub fn want_command_index(&mut self, ch: Id) -> Vec<IndexScope> {
        let missing: Vec<_> = self.command_scopes(ch).into_iter().filter(|s| !self.chat.commands.indexes.contains_key(s)).collect();
        for s in &missing {
            self.chat.commands.indexes.insert(*s, IndexState::Loading);
        }
        missing
    }

    /// "Try again" on a failed index (the user's click): the failed ones are asked for again.
    pub fn retry_command_index(&mut self, ch: Id) -> Vec<IndexScope> {
        for s in self.command_scopes(ch) {
            if matches!(self.chat.commands.indexes.get(&s), Some(IndexState::Failed(_))) {
                self.chat.commands.indexes.remove(&s);
            }
        }
        self.want_command_index(ch)
    }

    pub fn channel_commands(&self, ch: Id) -> ChannelCommands {
        let mut out = ChannelCommands::default();
        for s in self.command_scopes(ch) {
            match self.chat.commands.indexes.get(&s) {
                Some(IndexState::Ready(i)) => out.ready.push(i.clone()),
                Some(IndexState::Loading) => out.loading = true,
                Some(IndexState::Failed(e)) => out.failed = Some(e.clone()),
                None => {}
            }
        }
        out
    }

    /// The answer of a fetch.
    pub fn apply_command_index(&mut self, scope: IndexScope, result: Result<Arc<CommandIndex>, String>) {
        let map = &mut self.chat.commands.indexes;
        if map.len() >= MAX_INDEXES && !map.contains_key(&scope) {
            // Drop one finished index (it is fetched again when its channel needs it).
            let old = map.iter().find(|(_, s)| !matches!(s, IndexState::Loading)).map(|(k, _)| *k);
            if let Some(k) = old {
                map.remove(&k);
            }
        }
        map.insert(scope, result.map_or_else(IndexState::Failed, IndexState::Ready));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Channel;

    fn state_with(ch: Id, guild: Option<Id>) -> AppState {
        let mut s = AppState::default();
        s.channels.insert(ch, Channel { id: ch, guild_id: guild, ..Default::default() });
        s
    }

    #[test]
    fn one_request_per_server_dm_and_user_until_a_failure_is_retried() {
        let mut s = state_with(Id(5), Some(Id(1)));
        s.channels.insert(Id(6), Channel { id: Id(6), guild_id: Some(Id(1)), ..Default::default() });
        s.channels.insert(Id(7), Channel { id: Id(7), guild_id: None, ..Default::default() });
        assert_eq!(s.want_command_index(Id(5)), [IndexScope::Guild(Id(1)), IndexScope::User]);
        assert!(s.want_command_index(Id(5)).is_empty(), "loading counts as asked");
        assert!(s.want_command_index(Id(6)).is_empty(), "the same server needs no second request");
        assert_eq!(s.want_command_index(Id(7)), [IndexScope::Channel(Id(7))], "a DM has its own; my apps are known");
        assert!(s.channel_commands(Id(5)).loading);

        s.apply_command_index(IndexScope::Guild(Id(1)), Err("boom".into()));
        s.apply_command_index(IndexScope::User, Ok(Arc::new(CommandIndex::default())));
        let c = s.channel_commands(Id(5));
        assert_eq!((c.ready.len(), c.loading, c.failed.as_deref()), (1, false, Some("boom")));
        assert!(s.want_command_index(Id(5)).is_empty(), "no automatic retry");
        assert_eq!(s.retry_command_index(Id(5)), [IndexScope::Guild(Id(1))], "only the failed one, by the user's click");
        assert!(s.channel_commands(Id(5)).loading);
    }

    #[test]
    fn unknown_channels_ask_for_nothing_and_the_caches_are_bounded() {
        let mut s = AppState::default();
        assert!(s.want_command_index(Id(9)).is_empty());
        for g in 0..60 {
            s.apply_command_index(IndexScope::Guild(Id(g)), Ok(Arc::new(CommandIndex::default())));
        }
        assert!(s.chat.commands.indexes.len() <= MAX_INDEXES);
    }
}
