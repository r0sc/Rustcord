//! Stage channels: what a click on the stage page may ask for, and who may ask it.

use super::*;
use crate::model::STAGE_TOPIC_MAX;

pub use crate::api::community::StageVoice;

const MODERATE: &str = "You need the Manage Channels, Mute Members and Move Members permissions to run a stage.";
const NOT_LIVE: &str = "This stage is not live.";
const LIVE: &str = "This stage is already live.";
const HERE: &str = "Join the stage first.";
const REQUEST: &str = "You need the Request to Speak permission to raise your hand here.";
const MUTE_PERM: &str = "You need the Mute Members permission.";
const AUDIENCE: &str = "They are not in the audience.";
const SPEAKER: &str = "They are not on stage.";
const TOPIC: &str = "The stage needs a topic of 1 to 120 characters.";

/// One stage action, each one request on the user's click (Start also joins the speakers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageAction {
    /// Start Stage with a topic; I join the speakers.
    Start { topic: String },
    /// Edit the live stage's topic.
    Topic { topic: String },
    /// End the stage (the channel stays).
    End,
    /// Raise or lower my hand.
    Hand(bool),
    /// A moderator joins the speakers, or invites an audience member (`Some`).
    Speaker(Option<Id>),
    /// Step down (`None`) or move someone to the audience.
    Audience(Option<Id>),
}

/// The topic as the API takes it: trimmed, 1 to 120 characters.
pub fn clean_topic(topic: &str) -> Option<String> {
    let t = topic.trim();
    (!t.is_empty() && t.chars().count() <= STAGE_TOPIC_MAX).then(|| t.to_owned())
}

impl StageAction {
    /// May I ask for this in `channel_id`? `Err` = why not (user-facing).
    pub fn check(&self, s: &AppState, channel_id: Id) -> Result<(), &'static str> {
        let ok = |yes: bool, why| if yes { Ok(()) } else { Err(why) };
        let live = s.stages.get(channel_id).is_some();
        let me = s.me.as_ref().map_or(Id(0), |u| u.id);
        let state_of = |user: Id| s.voice_states.get(&channel_id).and_then(|m| m.get(&user));
        let moderator = s.can_moderate_stage(channel_id);
        let mute = s.channel_permissions(channel_id) & perm::MUTE_MEMBERS != 0;
        match self {
            Self::Start { topic } => {
                ok(moderator, MODERATE)?;
                ok(state_of(me).is_some(), HERE)?;
                ok(!live, LIVE)?;
                ok(clean_topic(topic).is_some(), TOPIC)
            }
            Self::Topic { topic } => {
                ok(moderator, MODERATE)?;
                ok(live, NOT_LIVE)?;
                ok(clean_topic(topic).is_some(), TOPIC)
            }
            Self::End => {
                ok(moderator, MODERATE)?;
                ok(live, NOT_LIVE)
            }
            Self::Hand(up) => {
                ok(state_of(me).is_some() && s.voice.channel_id == Some(channel_id), HERE)?;
                // Lowering a hand is always allowed.
                ok(!*up || live, NOT_LIVE)?;
                ok(!*up || s.can_request_to_speak(channel_id), REQUEST)
            }
            Self::Speaker(None) => {
                ok(state_of(me).is_some_and(|v| v.suppress), AUDIENCE)?;
                ok(moderator, MODERATE)
            }
            Self::Speaker(Some(user)) => {
                ok(mute, MUTE_PERM)?;
                ok(state_of(*user).is_some_and(|v| v.suppress), AUDIENCE)
            }
            Self::Audience(None) => ok(state_of(me).is_some_and(|v| !v.suppress), "You are not on stage."),
            Self::Audience(Some(user)) => {
                ok(mute, MUTE_PERM)?;
                ok(state_of(*user).is_some_and(|v| !v.suppress), SPEAKER)
            }
        }
    }

    /// The toast of a failure: `Could not …: why`.
    fn failure(&self) -> &'static str {
        match self {
            Self::Start { .. } => "Could not start the stage",
            Self::Topic { .. } => "Could not change the topic",
            Self::End => "Could not end the stage",
            Self::Hand(true) => "Could not raise your hand",
            Self::Hand(false) => "Could not lower your hand",
            Self::Speaker(None) => "Could not join the speakers",
            Self::Speaker(Some(_)) => "Could not invite them to speak",
            Self::Audience(None) => "Could not move you to the audience",
            Self::Audience(Some(_)) => "Could not move them to the audience",
        }
    }
}

/// The request of an action.
pub(super) fn run(session: &mut Option<Session>, sink: &EventSink, guild_id: Id, channel_id: Id, action: StageAction) {
    let what = action.failure();
    rest(
        session,
        sink,
        move |api| async move {
            match action {
                StageAction::Start { topic } => api.stage_start(guild_id, channel_id, topic.trim()).await,
                StageAction::Topic { topic } => api.stage_topic(channel_id, topic.trim()).await,
                StageAction::End => api.stage_end(channel_id).await,
                StageAction::Hand(up) => api.stage_voice(guild_id, channel_id, &StageVoice::Hand(up)).await,
                StageAction::Speaker(user) => api.stage_voice(guild_id, channel_id, &StageVoice::Speaker(user)).await,
                StageAction::Audience(user) => api.stage_voice(guild_id, channel_id, &StageVoice::Audience(user)).await,
            }
        },
        failed(what),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    const G: Id = Id(10);
    const CH: Id = Id(5);
    const ME: Id = Id(1);
    const OTHER: Id = Id(2);
    const MODS: u64 = perm::MANAGE_CHANNELS | perm::MUTE_MEMBERS | perm::MOVE_MEMBERS;

    #[allow(clippy::field_reassign_with_default)] // AppState has private fields: no struct update outside state/
    /// A stage where I hold `bits`, with me and OTHER in it (one speaks, the other listens).
    fn state(bits: u64, live: bool, i_am_speaker: bool) -> AppState {
        let mut s = AppState::default();
        s.me = Some(User { id: ME, ..Default::default() });
        s.guilds = vec![Guild { id: G, owner_id: Id(99), roles: vec![Role { id: G, permissions: Perms(perm::VIEW_CHANNEL | bits), ..Default::default() }], ..Default::default() }];
        s.my_members.insert(G, Member::default());
        s.channels.insert(CH, Channel { id: CH, kind: channel_type::GUILD_STAGE_VOICE, guild_id: Some(G), ..Default::default() });
        let st = |user: Id, suppress: bool| (user, VoiceState { channel_id: Some(CH), guild_id: Some(G), user_id: user, suppress, ..Default::default() });
        s.voice_states.insert(CH, [st(ME, !i_am_speaker), st(OTHER, i_am_speaker)].into_iter().collect());
        s.voice.channel_id = Some(CH);
        if live {
            s.stages.upsert(StageInstance { id: CH, guild_id: G, channel_id: CH, topic: "t".into(), privacy_level: 2 });
        }
        s
    }

    #[test]
    fn running_the_stage_needs_the_three_moderator_permissions() {
        let start = StageAction::Start { topic: " Q&A ".into() };
        assert!(start.check(&state(MODS, false, false), CH).is_ok());
        assert_eq!(start.check(&state(perm::MUTE_MEMBERS, false, false), CH), Err(MODERATE));
        assert_eq!(start.check(&state(MODS, true, false), CH), Err(LIVE));
        assert_eq!(StageAction::Start { topic: "  ".into() }.check(&state(MODS, false, false), CH), Err(TOPIC));
        assert_eq!(StageAction::Start { topic: "x".repeat(121) }.check(&state(MODS, false, false), CH), Err(TOPIC));
        let live = state(MODS, true, false);
        assert!(StageAction::End.check(&live, CH).is_ok() && StageAction::Topic { topic: "new".into() }.check(&live, CH).is_ok());
        assert_eq!(StageAction::End.check(&state(MODS, false, false), CH), Err(NOT_LIVE));
    }

    #[test]
    fn a_hand_needs_request_to_speak_in_a_live_stage() {
        let up = StageAction::Hand(true);
        assert!(up.check(&state(perm::REQUEST_TO_SPEAK, true, false), CH).is_ok());
        assert_eq!(up.check(&state(0, true, false), CH), Err(REQUEST));
        assert_eq!(up.check(&state(perm::REQUEST_TO_SPEAK, false, false), CH), Err(NOT_LIVE));
        assert!(StageAction::Hand(false).check(&state(0, false, false), CH).is_ok(), "lowering is always allowed");
        let mut away = state(perm::REQUEST_TO_SPEAK, true, false);
        away.voice.channel_id = None;
        assert_eq!(up.check(&away, CH), Err(HERE));
    }

    #[test]
    fn invites_and_steps_down_follow_who_is_on_stage() {
        // I am in the audience, OTHER speaks.
        let s = state(perm::MUTE_MEMBERS, true, false);
        assert_eq!(StageAction::Speaker(Some(OTHER)).check(&s, CH), Err(AUDIENCE));
        assert!(StageAction::Audience(Some(OTHER)).check(&s, CH).is_ok());
        assert_eq!(StageAction::Audience(None).check(&s, CH), Err("You are not on stage."));
        assert_eq!(StageAction::Speaker(None).check(&s, CH), Err(MODERATE), "joining the speakers is for moderators");
        // I speak, OTHER listens.
        let s = state(MODS, true, true);
        assert!(StageAction::Audience(None).check(&s, CH).is_ok());
        assert!(StageAction::Speaker(Some(OTHER)).check(&s, CH).is_ok());
        assert_eq!(StageAction::Speaker(Some(OTHER)).check(&state(0, true, true), CH), Err(MUTE_PERM));
        assert_eq!(clean_topic(" a "), Some("a".into()));
    }
}
