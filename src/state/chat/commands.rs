//! Slash command indexes (`ChatCommand::FetchCommandIndex`): fetched when the user types `/`,
//! kept for the session, one request per server, DM and my own apps. Also the command a person
//! picked in each channel's box, kept while they look at other channels.
//!
//! OWNERSHIP: apps engineer.

use super::AppState;
use crate::backend::{CommandIndex, Entry, IndexApp, IndexScope, Slash};
use crate::model::Id;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Indexes kept: a server's can hold thousands of commands.
const MAX_INDEXES: usize = 24;
/// Picked commands kept (one per channel with a half-filled command).
const MAX_CHOSEN: usize = 32;

#[derive(Debug, Clone)]
pub enum IndexState {
    Loading,
    Ready(Arc<CommandIndex>),
    /// Fetching failed; the picker offers "Try again", nothing retries by itself.
    Failed(String),
}

/// The command picked in a channel's box (apps-006): its id tells two apps' `/help` apart, which
/// the draft's text cannot.
#[derive(Debug, Clone)]
pub struct ChosenCommand {
    pub slash: Slash,
    pub app: Option<IndexApp>,
    /// What is typed into each option, aligned with `slash.options`.
    pub entries: Vec<Entry>,
    /// Enter was pressed with a field wrong: every field says what is wrong, empty ones too.
    pub attempted: bool,
}

impl ChosenCommand {
    pub fn new(slash: Slash, app: Option<IndexApp>) -> Self {
        let entries = vec![Entry::default(); slash.options.len()];
        Self { slash, app, entries, attempted: false }
    }
}

/// The app's suggestions for the option being typed in (one box per channel).
#[derive(Debug, Clone, Default)]
pub struct Suggestions {
    /// The nonce of the request they answer.
    pub nonce: String,
    pub option: usize,
    /// The text they were asked for.
    pub asked: String,
    /// (name, value); the last answer stays until the next one arrives, so a list does not blink.
    pub choices: Vec<(String, serde_json::Value)>,
    /// When the request still waiting for its answer went out.
    pub sent: Option<Instant>,
}

/// An unanswered request counts as lost after this long, so the next one may go.
pub const SUGGESTIONS_LOST_AFTER: Duration = Duration::from_secs(5);

impl Suggestions {
    /// A request is out and neither answered, refused nor lost yet.
    pub fn in_flight(&self) -> bool {
        self.sent.is_some_and(|t| t.elapsed() < SUGGESTIONS_LOST_AFTER)
    }
}

/// Where a command I ran is: waiting for the app, or over without a reply message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunStatus {
    /// Posted; the app has until `RESPOND_AFTER` to answer.
    Sending,
    /// The app did not answer in time (Discord said so, or nothing came within the window).
    NoResponse,
    /// Discord refused the request: its own words.
    Refused(String),
}

/// One command I ran, shown under the messages until the app answers or I dismiss it.
#[derive(Debug, Clone)]
pub struct CommandRun {
    pub nonce: String,
    pub channel_id: Id,
    /// `/role add`.
    pub name: String,
    pub app: Option<IndexApp>,
    pub status: RunStatus,
    pub since: Instant,
}

/// Discord's window for an app to answer is three seconds; a missing INTERACTION_SUCCESS this
/// long after sending counts as no answer (a slow one still shows its reply when it comes).
pub const RESPOND_AFTER: Duration = Duration::from_secs(8);
/// Runs kept at once.
const MAX_RUNS: usize = 12;

#[derive(Debug, Default)]
pub struct CommandState {
    pub indexes: HashMap<IndexScope, IndexState>,
    pub chosen: HashMap<Id, ChosenCommand>,
    pub runs: Vec<CommandRun>,
    pub suggestions: HashMap<Id, Suggestions>,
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

    pub fn choose_command(&mut self, ch: Id, chosen: ChosenCommand) {
        let map = &mut self.chat.commands.chosen;
        if map.len() >= MAX_CHOSEN && !map.contains_key(&ch) {
            let old = map.keys().next().copied();
            if let Some(k) = old {
                map.remove(&k);
            }
        }
        map.insert(ch, chosen);
    }

    pub fn clear_chosen_command(&mut self, ch: Id) {
        self.chat.commands.chosen.remove(&ch);
        self.chat.commands.suggestions.remove(&ch);
    }

    /// A suggestions request for `option` of `ch`'s command went out with this nonce.
    pub fn asked_suggestions(&mut self, ch: Id, option: usize, asked: String, nonce: String) {
        let s = self.chat.commands.suggestions.entry(ch).or_default();
        // Another option's old list is of no use.
        if s.option != option {
            s.choices.clear();
        }
        (s.option, s.asked, s.nonce) = (option, asked, nonce);
        s.sent = Some(Instant::now());
    }

    /// Whether a request for `option` of `ch` is out.
    pub fn suggestions_in_flight(&self, ch: Id) -> bool {
        self.chat.commands.suggestions.get(&ch).is_some_and(Suggestions::in_flight)
    }

    /// The text the app was last asked about for `option` of `ch`.
    pub fn suggestions_asked(&self, ch: Id, option: usize) -> Option<&str> {
        self.chat.commands.suggestions.get(&ch).filter(|s| s.option == option && !s.nonce.is_empty()).map(|s| s.asked.as_str())
    }

    /// The app answered: kept when the nonce is the latest one of its channel.
    pub fn on_autocomplete(&mut self, nonce: &str, choices: Vec<(String, serde_json::Value)>) {
        if let Some(s) = self.chat.commands.suggestions.values_mut().find(|s| s.nonce == nonce) {
            s.choices = choices;
            s.sent = None;
        }
    }

    /// A command was posted: show it as sending.
    pub fn start_run(&mut self, run: CommandRun) {
        let runs = &mut self.chat.commands.runs;
        if runs.len() >= MAX_RUNS {
            runs.remove(0);
        }
        runs.push(run);
    }

    /// The gateway followed one of my commands: an answer in time ends the row (the reply is a
    /// message), a failure says the app did not respond.
    pub fn on_interaction(&mut self, nonce: &str, stage: crate::model::InteractionStage) {
        use crate::model::InteractionStage as S;
        let runs = &mut self.chat.commands.runs;
        match stage {
            S::Created => {}
            S::Succeeded => runs.retain(|r| r.nonce != nonce),
            S::Failed => {
                if let Some(r) = runs.iter_mut().find(|r| r.nonce == nonce) {
                    r.status = RunStatus::NoResponse;
                }
            }
        }
    }

    /// The answer of `POST /interactions`: only a refusal matters, success waits for the gateway.
    pub fn on_interaction_sent(&mut self, nonce: &str, result: Result<(), String>) {
        if result.is_err()
            && let Some(s) = self.chat.commands.suggestions.values_mut().find(|s| s.nonce == nonce)
        {
            // A refused request for suggestions (a 429 too) is no answer to wait for.
            s.sent = None;
        }
        if let (Err(e), Some(r)) = (result, self.chat.commands.runs.iter_mut().find(|r| r.nonce == nonce)) {
            r.status = RunStatus::Refused(e);
        }
    }

    pub fn dismiss_run(&mut self, nonce: &str) {
        self.chat.commands.runs.retain(|r| r.nonce != nonce);
    }
}

impl CommandRun {
    /// What to show: a send that outlived the window reads as no answer.
    pub fn shown_status(&self) -> RunStatus {
        match &self.status {
            RunStatus::Sending if self.since.elapsed() >= RESPOND_AFTER => RunStatus::NoResponse,
            s => s.clone(),
        }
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
            s.choose_command(Id(g), ChosenCommand::new(Slash::default(), None));
        }
        assert!(s.chat.commands.indexes.len() <= MAX_INDEXES && s.chat.commands.chosen.len() <= MAX_CHOSEN);
        s.clear_chosen_command(Id(59));
        assert!(!s.chat.commands.chosen.contains_key(&Id(59)));
    }
}

#[cfg(test)]
mod chosen_tests {
    use super::*;

    #[test]
    fn a_picked_command_stays_per_channel_with_its_own_id() {
        let mut s = AppState::default();
        let pick = |id, app| ChosenCommand::new(Slash { id: Id(id), app: Id(app), path: vec!["help".into()], shown: vec!["help".into()], ..Default::default() }, None);
        s.choose_command(Id(1), pick(10, 100));
        s.choose_command(Id(2), pick(20, 200));
        s.choose_command(Id(1), pick(11, 101));
        let id = |ch| s.chat.commands.chosen.get(&Id(ch)).map(|c| (c.slash.id, c.slash.app));
        assert_eq!((id(1), id(2), id(3)), (Some((Id(11), Id(101))), Some((Id(20), Id(200))), None), "two apps' /help stay apart, per channel");
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;
    use crate::model::InteractionStage as S;

    fn run(nonce: &str) -> CommandRun {
        CommandRun { nonce: nonce.into(), channel_id: Id(1), name: "/help".into(), app: None, status: RunStatus::Sending, since: Instant::now() }
    }

    #[test]
    fn a_run_ends_on_success_and_says_so_on_failure() {
        let mut s = AppState::default();
        s.start_run(run("a"));
        s.start_run(run("b"));
        s.on_interaction("a", S::Created);
        assert_eq!(s.chat.commands.runs.len(), 2);
        s.on_interaction("a", S::Succeeded);
        s.on_interaction("b", S::Failed);
        assert_eq!(s.chat.commands.runs.len(), 1);
        assert_eq!(s.chat.commands.runs[0].status, RunStatus::NoResponse);
        s.on_interaction("zzz", S::Failed);
        s.dismiss_run("b");
        assert!(s.chat.commands.runs.is_empty());
    }

    #[test]
    fn a_refused_request_keeps_the_servers_words_and_the_list_is_bounded() {
        let mut s = AppState::default();
        s.start_run(run("a"));
        s.on_interaction_sent("a", Ok(()));
        assert_eq!(s.chat.commands.runs[0].status, RunStatus::Sending);
        s.on_interaction_sent("a", Err("Unknown command".into()));
        assert_eq!(s.chat.commands.runs[0].status, RunStatus::Refused("Unknown command".into()));
        for i in 0..40 {
            s.start_run(run(&i.to_string()));
        }
        assert_eq!(s.chat.commands.runs.len(), MAX_RUNS);
    }

    #[test]
    fn a_send_past_the_window_reads_as_no_answer() {
        let mut r = run("a");
        assert_eq!(r.shown_status(), RunStatus::Sending);
        r.since = Instant::now() - RESPOND_AFTER;
        assert_eq!(r.shown_status(), RunStatus::NoResponse);
    }
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_latest_request_of_a_box_takes_an_answer() {
        let mut s = AppState::default();
        s.asked_suggestions(Id(1), 0, "a".into(), "n1".into());
        s.asked_suggestions(Id(1), 0, "ab".into(), "n2".into());
        s.on_autocomplete("n1", vec![("old".into(), json!("o"))]);
        assert!(s.chat.commands.suggestions[&Id(1)].choices.is_empty(), "a late answer to an older request");
        s.on_autocomplete("n2", vec![("Rust".into(), json!("rs"))]);
        assert_eq!(s.chat.commands.suggestions[&Id(1)].choices.len(), 1);
        s.asked_suggestions(Id(1), 0, "abc".into(), "n3".into());
        assert_eq!(s.chat.commands.suggestions[&Id(1)].choices.len(), 1, "the list stays until the next answer");
        s.asked_suggestions(Id(1), 1, "".into(), "n4".into());
        assert!(s.chat.commands.suggestions[&Id(1)].choices.is_empty(), "another option's list is dropped");
        s.on_autocomplete("zzz", vec![("x".into(), json!(1))]);
        s.clear_chosen_command(Id(1));
        assert!(s.chat.commands.suggestions.is_empty());
    }

    #[test]
    fn one_request_is_in_flight_until_answered_refused_or_lost() {
        let mut s = AppState::default();
        assert!(!s.suggestions_in_flight(Id(1)));
        s.asked_suggestions(Id(1), 0, "ru".into(), "n1".into());
        assert!(s.suggestions_in_flight(Id(1)));
        assert_eq!((s.suggestions_asked(Id(1), 0), s.suggestions_asked(Id(1), 1)), (Some("ru"), None));
        s.on_autocomplete("n1", vec![]);
        assert!(!s.suggestions_in_flight(Id(1)), "answered");
        s.asked_suggestions(Id(1), 0, "rus".into(), "n2".into());
        s.on_interaction_sent("n2", Err("429".into()));
        assert!(!s.suggestions_in_flight(Id(1)), "refused");
        s.asked_suggestions(Id(1), 0, "rust".into(), "n3".into());
        s.chat.commands.suggestions.get_mut(&Id(1)).unwrap().sent = Some(Instant::now() - SUGGESTIONS_LOST_AFTER);
        assert!(!s.suggestions_in_flight(Id(1)), "lost");
    }
}
