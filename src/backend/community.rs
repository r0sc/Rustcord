//! Moderation and server-community requests, their local gate and the handler behind
//! `Command::Community`. Every request is the direct result of one user click. Writes show
//! through the gateway (GUILD_MEMBER_UPDATE, VOICE_STATE_UPDATE, CHANNEL_CREATE) and report
//! only failures, as `ActionFailed`. What the UI waits on (the Mod View, a friend invite) is
//! written into a shared slot the UI keeps; the backend then wakes the UI for one pass.

use super::*;
use crate::api::community::{WebPresence, AuditFilter, EventDraft, Onboarding, VerificationForm, ModMember, Pause, ProfilePatch, WelcomeScreen};
use crate::model::{GatewayEvent, GuildProfile, Member, ScheduledEvent, event_status, perm};
use crate::state::AppState;
use std::sync::{Mutex, PoisonError};

mod access;
pub use access::VerificationSlot;
mod web;
pub use web::WebSlot;
mod audit;
pub use audit::AuditSlot;
mod discover;
pub use discover::{CategoriesSlot, ListSlot, PreviewSlot};
mod discovery;
pub use discovery::DiscoverySlot;
mod events;
pub use events::{EventChange, EventsSlot, can_create_events, can_manage_event};
mod applicant;
pub use applicant::JoinStatusSlot;
mod guide;
pub use guide::GuideSlot;
mod group_invite;
pub use group_invite::{GroupInviteMade, GroupInvitesSlot};
mod linked;
pub use linked::LinkedSlot;
mod onboarding;
pub use onboarding::{OnboardingEditSlot, OnboardingSlot};
mod command_perms;
mod enable;
pub use enable::CommunitySlot;
pub use command_perms::CommandPermsSlot;
mod welcome;
pub use welcome::WelcomeSlot;
mod stage;
pub use stage::{StageAction, clean_topic};

/// One change of a member's voice state (`PATCH /guilds/{g}/members/{u}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceChange {
    Mute(bool),
    Deafen(bool),
    /// A voice channel, or None to disconnect.
    Move(Option<Id>),
}

/// How a request the UI waits on ended: None while it runs.
pub type Reply = Arc<Mutex<Option<Result<(), String>>>>;

/// The server profile the editor shows: the backend fills it, the UI reads it every pass.
pub type ProfileSlot = Arc<Mutex<Fetch<GuildProfile>>>;

/// A part of the Mod View that is still loading, arrived, or failed.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Fetch<T> {
    #[default]
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> From<Result<T, String>> for Fetch<T> {
    fn from(r: Result<T, String>) -> Self {
        r.map_or_else(Fetch::Failed, Fetch::Ready)
    }
}

/// A member's messages in the whole server (newest first): the hits and the total.
#[derive(Debug, Clone, Default)]
pub struct ModMessages {
    pub total: u32,
    pub list: Vec<Message>,
}

/// What the Mod View shows; the backend fills it, the UI reads it every pass.
#[derive(Debug, Default)]
pub struct ModView {
    pub member: Fetch<ModMember>,
    pub messages: Fetch<ModMessages>,
}

pub type ModViewSlot = Arc<Mutex<ModView>>;

#[derive(Debug)]
pub enum CommunityCommand {
    /// Time a member out for `secs` (at most 28 days), or lift it (None).
    Timeout { guild_id: Id, user_id: Id, secs: Option<u32>, reason: Option<String> },
    /// Server mute, server deafen, move to a voice channel, disconnect.
    VoiceMember { guild_id: Id, user_id: Id, change: VoiceChange },
    /// A copy of a channel (settings, permission overwrites) under `name`.
    CloneChannel { guild_id: Id, channel_id: Id, name: String },
    /// Create Channel for the kinds the account commands refuse (Media), `private` in one request.
    CreateChannel { guild_id: Id, name: String, kind: u8, parent_id: Option<Id>, private: bool, reply: Option<Reply> },
    /// Send the invite `link` to a friend: their DM (`dm`, or opened first), one message.
    InviteFriend { user_id: Id, dm: Option<Id>, link: String, reply: Reply },
    /// Load a member and their messages for the Mod View.
    ModView { guild_id: Id, user_id: Id, slot: ModViewSlot },
    /// Load a server's scheduled events (the Events entry opening).
    Events { guild_id: Id, slot: EventsSlot },
    /// Interested on or off for one event; `reply` says how it ended.
    Interested { guild_id: Id, event_id: Id, on: bool, reply: Reply },
    /// Create an event (`old` None) or edit `old` from the form.
    SaveEvent { guild_id: Id, old: Option<Box<ScheduledEvent>>, draft: Box<EventDraft>, reply: Reply },
    /// Start, end or cancel an event; it shows through the gateway, a failure as a toast.
    ChangeEvent { guild_id: Id, event_id: Id, change: EventChange },
    /// Load a server's onboarding questions and my answers (a click on Channels & roles, or a
    /// server just joined).
    Onboarding { guild_id: Id, slot: OnboardingSlot },
    /// Send my picked options (`body` from `answers_body`); `reply` says how it ended.
    SaveOnboarding { guild_id: Id, body: serde_json::Value, reply: Reply },
    /// Load the questions and default channels for the editor (Server settings > Onboarding).
    OnboardingLoad { guild_id: Id, slot: OnboardingEditSlot },
    /// Save the edited onboarding (a click on Save changes): Manage Server and Manage Roles.
    OnboardingSave { guild_id: Id, onboarding: Box<Onboarding>, reply: Reply },
    /// Load a server's welcome screen (a join into a server that has one, or the editor opening).
    WelcomeGet { guild_id: Id, slot: WelcomeSlot },
    /// Save the edited welcome screen (a click on Save changes): Manage Server.
    WelcomeSave { guild_id: Id, screen: Box<WelcomeScreen>, reply: Reply },
    /// Load a server's Server guide (a click on its entry).
    Guide { guild_id: Id, slot: GuideSlot },
    /// Where my application to a server stands (a click on Check status on its card).
    JoinStatus { guild_id: Id, slot: JoinStatusSlot },
    /// Take my application back (a click on Withdraw); `reply` says how it ended.
    WithdrawJoin { guild_id: Id, reply: Reply },
    /// Pause or resume invites and DMs between members (a click on a Security actions button);
    /// both pauses go out so the one not clicked keeps its end. `reply` says how it ended.
    Incident { guild_id: Id, invites: Pause, dms: Pause, reply: Reply },
    /// Load the server's own profile for the editor (opening the page).
    ProfileGet { guild_id: Id, slot: ProfileSlot },
    /// Save the changed fields of the server's profile (a click on Save changes).
    ProfileSave { guild_id: Id, patch: Box<ProfilePatch>, reply: Reply },
    /// Raid alerts on or off (a click on the switch): the server's current features are read
    /// right before the write, so only this entry changes.
    RaidAlerts { guild_id: Id, on: bool, reply: Reply },
    /// Where the raid alerts go (a pick in the menu); None = nowhere.
    AlertsChannel { guild_id: Id, channel_id: Option<Id>, reply: Reply },
    /// One page of the audit log (the page opening, a filter changing, Load more): `before` is
    /// the last entry shown. View Audit Log.
    AuditLog { guild_id: Id, filter: AuditFilter, before: Option<Id>, slot: AuditSlot },
    /// Load the rules and applicant questions (the Access page opening). Manage Server.
    VerificationGet { guild_id: Id, slot: VerificationSlot },
    /// Save them (a click on Save changes): `form` only when the rules or questions were edited,
    /// `apply` = the server reviews applications, so the questions go out too; `visibility` only
    /// when the mode changed (2 invite only, 3 apply to join). `reply` says how it ended.
    /// `undo`: the form as it was read and whether applications were reviewed, to put back if the
    /// mode then fails (nothing stays half saved).
    VerificationSave { guild_id: Id, form: Option<Box<VerificationForm>>, apply: bool, visibility: Option<u8>, undo: Option<Box<(VerificationForm, bool)>>, reply: Reply },
    /// Load the web presence settings (the page opening). Owner or Administrator.
    WebGet { guild_id: Id, slot: WebSlot },
    /// Save the three switches (a click on Save changes); `reply` says how it ended.
    WebSave { guild_id: Id, presence: WebPresence, reply: Reply },
    /// Load one linked role's requirements and my standing (a click on the role in Linked roles).
    LinkedRole { guild_id: Id, role_id: Id, slot: LinkedSlot },
    /// Get the linked role (`give`) or give it up (a click on Get role / Remove role).
    ClaimLinkedRole { guild_id: Id, role_id: Id, give: bool, reply: Reply },
    /// One read of an app's verification page for a linked role (a click on Verify); the reply is its https URL.
    AppVerifyUrl { app: Id, reply: crate::backend::LinkReply },
    /// Load a group DM's invite links (the Add friends to DM dialog opening).
    GroupInvites { channel_id: Id, slot: GroupInvitesSlot },
    /// Make a 48 hour link for a group DM (a click on Create link).
    GroupInviteCreate { channel_id: Id, slot: GroupInviteMade },
    /// Revoke a group DM's link (a click on Revoke); the owner only. `reply` says how it ended.
    GroupInviteRevoke { channel_id: Id, code: String, reply: Reply },
    /// Load every command permission of an app in the server (an app opening in Integrations).
    CommandPermsGet { guild_id: Id, app: Id, slot: CommandPermsSlot },
    /// Save one entry (`entry`: a command, or the app itself for the app-wide one) on the click
    /// of its Save; `reply` says how it ended.
    CommandPermsSave { guild_id: Id, app: Id, entry: Id, overrides: Vec<crate::api::apps::permissions::Override>, reply: Reply },
    /// Load the Community page's settings (the page opening). Manage Server.
    CommunityGet { guild_id: Id, slot: CommunitySlot },
    /// One change from the Community page (a click on Finish, Save changes or Disable Community);
    /// `reply` says how it ended.
    CommunitySave { guild_id: Id, now: Box<crate::api::community::CommunityInfo>, change: Box<crate::api::community::CommunityChange>, reply: Reply },
    /// Load the Discovery page's checklist and listing (the page opening, once).
    DiscoveryGet { guild_id: Id, slot: DiscoverySlot },
    /// Save the changed parts of the listing (a click on Save changes); `now` is the listing as read.
    /// Administrator. `reply` says how it ended.
    DiscoverySave { guild_id: Id, now: Box<crate::api::community::DiscoveryListing>, edit: Box<crate::api::community::DiscoveryEdit>, reply: Reply },
    /// Turn Discovery on or off (a click on Enable or Disable): the server's features with that
    /// entry switched, one request. Administrator.
    DiscoveryToggle { guild_id: Id, features: Vec<String>, on: bool, reply: Reply },
    /// Load Discover's categories (the Discover window opening, or Try again).
    DiscoverCategories { slot: CategoriesSlot },
    /// One page of Discover's list or of a search (opening, a category click, Enter in the search
    /// field, Load more): `offset` = cards already shown.
    DiscoverList { query: String, category: Option<u32>, offset: u32, slot: ListSlot },
    /// A server's read-only preview (a click on its card).
    DiscoverPreview { guild_id: Id, slot: PreviewSlot },
    /// One stage action in a stage channel (a click on the stage page or a member's menu).
    Stage { guild_id: Id, channel_id: Id, action: StageAction },
}

/// Writes the answer of a request into the `reply` the UI waits on and wakes it.
fn put<T>(slot: &Mutex<T>, f: impl FnOnce(&mut T)) {
    f(&mut slot.lock().unwrap_or_else(PoisonError::into_inner));
}

impl CommunityCommand {
    /// A copy kept for the 2FA retry of the ones a 2FA-required server answers with 60003.
    fn mfa_retry(&self) -> Option<CommunityCommand> {
        use CommunityCommand as C;
        match self {
            C::Timeout { guild_id, user_id, secs, reason } => Some(C::Timeout { guild_id: *guild_id, user_id: *user_id, secs: *secs, reason: reason.clone() }),
            C::CloneChannel { guild_id, channel_id, name } => Some(C::CloneChannel { guild_id: *guild_id, channel_id: *channel_id, name: name.clone() }),
            C::CreateChannel { guild_id, name, kind, parent_id, private, reply } => {
                Some(C::CreateChannel { guild_id: *guild_id, name: name.clone(), kind: *kind, parent_id: *parent_id, private: *private, reply: reply.clone() })
            }
            C::Incident { guild_id, invites, dms, reply } => Some(C::Incident { guild_id: *guild_id, invites: invites.clone(), dms: dms.clone(), reply: reply.clone() }),
            C::RaidAlerts { guild_id, on, reply } => Some(C::RaidAlerts { guild_id: *guild_id, on: *on, reply: reply.clone() }),
            C::AlertsChannel { guild_id, channel_id, reply } => Some(C::AlertsChannel { guild_id: *guild_id, channel_id: *channel_id, reply: reply.clone() }),
            C::VerificationSave { guild_id, form, apply, visibility, undo, reply } => Some(C::VerificationSave { guild_id: *guild_id, form: form.clone(), apply: *apply, visibility: *visibility, undo: undo.clone(), reply: reply.clone() }),
            C::WebSave { guild_id, presence, reply } => Some(C::WebSave { guild_id: *guild_id, presence: *presence, reply: reply.clone() }),
            C::DiscoverySave { guild_id, now, edit, reply } => Some(C::DiscoverySave { guild_id: *guild_id, now: now.clone(), edit: edit.clone(), reply: reply.clone() }),
            C::DiscoveryToggle { guild_id, features, on, reply } => Some(C::DiscoveryToggle { guild_id: *guild_id, features: features.clone(), on: *on, reply: reply.clone() }),
            C::CommunitySave { guild_id, now, change, reply } => Some(C::CommunitySave { guild_id: *guild_id, now: now.clone(), change: change.clone(), reply: reply.clone() }),
            C::ProfileSave { guild_id, patch, reply } => Some(C::ProfileSave { guild_id: *guild_id, patch: patch.clone(), reply: reply.clone() }),
            C::OnboardingSave { guild_id, onboarding, reply } => Some(C::OnboardingSave { guild_id: *guild_id, onboarding: onboarding.clone(), reply: reply.clone() }),
            C::WelcomeSave { guild_id, screen, reply } => Some(C::WelcomeSave { guild_id: *guild_id, screen: screen.clone(), reply: reply.clone() }),
            _ => None,
        }
    }
}

/// `finish`: this command is the retry of a gated one, after that re-check.
pub(super) fn handle_community(cmd: CommunityCommand, session: &mut Option<Session>, sink: &EventSink, finish: Option<MfaFinish>) {
    if let Some(s) = session.as_mut() {
        // The prompt only needs an op to cancel; these have no progress entry.
        let op = AccountOp { kind: OpKind::FinishMfa, target: None };
        s.gate = cmd.mfa_retry().map(|retry| Gate { op, retry: Retry::Community(retry), finish });
    }
    handle_community_cmd(cmd, session, sink);
    if let Some(s) = session.as_mut() {
        s.gate = None;
    }
}

fn handle_community_cmd(cmd: CommunityCommand, session: &mut Option<Session>, sink: &EventSink) {
    use CommunityCommand as C;
    match cmd {
        C::Timeout { guild_id, user_id, secs, reason } => {
            let what = if secs.is_some() { "Could not time out the member" } else { "Could not remove the timeout" };
            rest(session, sink, move |api| async move { api.timeout_member(guild_id, user_id, secs, reason.as_deref()).await }, failed(what));
        }
        C::VoiceMember { guild_id, user_id, change } => {
            let what = match change {
                VoiceChange::Mute(_) => "Could not change the server mute",
                VoiceChange::Deafen(_) => "Could not change the server deafen",
                VoiceChange::Move(Some(_)) => "Could not move the member",
                VoiceChange::Move(None) => "Could not disconnect the member",
            };
            rest(session, sink, move |api| async move { api.voice_member(guild_id, user_id, change).await }, failed(what));
        }
        C::CloneChannel { guild_id, channel_id, name } => {
            rest(session, sink, move |api| async move { api.clone_channel(guild_id, channel_id, &name).await }, |r| {
                r.err().map(|e| BackendEvent::ActionFailed(format!("Could not clone the channel: {e}")))
            });
        }
        C::CreateChannel { guild_id, name, kind, parent_id, private, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.create_channel_with(guild_id, &name, kind, parent_id, private).await }, move |r| {
                let failed = r.as_ref().err().map(|e| BackendEvent::ActionFailed(format!("Could not create the channel: {e}")));
                if let Some(reply) = &reply {
                    put(reply, |slot| *slot = Some(r.map(drop).map_err(|e| e.to_string())));
                    wake.wake();
                }
                failed
            });
        }
        C::InviteFriend { user_id, dm, link, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.dm_invite(user_id, dm, &link).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::Events { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.scheduled_events(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::Interested { guild_id, event_id, on, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.event_interest(guild_id, event_id, on).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::SaveEvent { guild_id, old, draft, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_event(guild_id, old.as_deref(), &draft).await }, move |r| {
                put(&reply, |slot| *slot = Some(r.as_ref().map(drop).map_err(Clone::clone)));
                wake.wake();
                // The answer carries the event: the list updates without waiting for the gateway.
                r.ok().map(|e| BackendEvent::Gateway(GatewayEvent::ScheduledEventUpsert(Box::new(e))))
            });
        }
        C::ChangeEvent { guild_id, event_id, change } => match change {
            EventChange::Start => rest(session, sink, move |api| async move { api.set_event_status(guild_id, event_id, event_status::ACTIVE).await }, failed("Could not start the event")),
            EventChange::End => rest(session, sink, move |api| async move { api.set_event_status(guild_id, event_id, event_status::COMPLETED).await }, failed("Could not end the event")),
            EventChange::Cancel => rest(session, sink, move |api| async move { api.cancel_event(guild_id, event_id).await }, failed("Could not cancel the event")),
        },
        C::ProfileGet { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.editor_profile(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::ProfileSave { guild_id, patch, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_profile(guild_id, &patch).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::RaidAlerts { guild_id, on, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.raid_alerts(guild_id, on).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::AlertsChannel { guild_id, channel_id, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.alerts_channel(guild_id, channel_id).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::VerificationGet { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.verification_form(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::VerificationSave { guild_id, form, apply, visibility, undo, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_access(guild_id, form.as_deref(), apply, visibility, undo.as_deref().map(|(f, r)| (f, *r))).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::WebGet { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.web_info(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::WebSave { guild_id, presence, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_web_presence(guild_id, presence).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::AuditLog { guild_id, filter, before, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.audit_log(guild_id, filter, before).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::CommunityGet { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.community_info(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::CommunitySave { guild_id, now, change, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_community(guild_id, &now, &change).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::CommandPermsGet { guild_id, app, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.command_permissions(app, guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::CommandPermsSave { guild_id, app, entry, overrides, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.set_command_permissions(app, guild_id, entry, &overrides).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::DiscoveryGet { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.discovery_info(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::DiscoverySave { guild_id, now, edit, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_discovery(guild_id, &now, &edit).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::DiscoveryToggle { guild_id, features, on, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.set_discoverable(guild_id, &features, on).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::DiscoverCategories { slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.discover_categories().await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::DiscoverList { query, category, offset, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.discover_guilds(&query, category, offset).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::DiscoverPreview { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.discover_preview(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::Stage { guild_id, channel_id, action } => stage::run(session, sink, guild_id, channel_id, action),
        C::Incident { guild_id, invites, dms, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.incident_actions(guild_id, &invites, &dms).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::Onboarding { guild_id, slot } => {
            let (questions, wake) = (slot.clone(), sink.clone());
            rest(session, sink, move |api| async move { api.onboarding(guild_id).await }, move |r| {
                put(&questions, |v| v.onboarding = r.into());
                wake.wake();
                None
            });
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.onboarding_answers(guild_id).await }, move |r| {
                put(&slot, |v| v.answers = r.into());
                wake.wake();
                None
            });
        }
        C::OnboardingLoad { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.onboarding(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::OnboardingSave { guild_id, onboarding, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_onboarding(guild_id, &onboarding).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::LinkedRole { guild_id, role_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.linked_role(guild_id, role_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::AppVerifyUrl { app, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.app_verification_url(app).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::ClaimLinkedRole { guild_id, role_id, give, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.claim_linked_role(guild_id, role_id, give).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::GroupInvites { channel_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.group_invites(channel_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::GroupInviteCreate { channel_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.create_group_invite(channel_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::GroupInviteRevoke { code, reply, .. } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.delete_invite(&code).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::WelcomeGet { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.welcome_screen(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::WelcomeSave { guild_id, screen, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_welcome_screen(guild_id, &screen).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::JoinStatus { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.join_request_status(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::WithdrawJoin { guild_id, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.withdraw_join_request(guild_id).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::Guide { guild_id, slot } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.server_guide(guild_id).await }, move |r| {
                put(&slot, |v| *v = r.into());
                wake.wake();
                None
            });
        }
        C::SaveOnboarding { guild_id, body, reply } => {
            let wake = sink.clone();
            rest(session, sink, move |api| async move { api.save_onboarding_answers(guild_id, body).await }, move |r| {
                put(&reply, |slot| *slot = Some(r));
                wake.wake();
                None
            });
        }
        C::ModView { guild_id, user_id, slot } => {
            let (member_slot, wake) = (slot.clone(), sink.clone());
            rest(session, sink, move |api| async move { api.mod_member(guild_id, user_id).await }, move |r| {
                put(&member_slot, |v| v.member = r.into());
                wake.wake();
                None
            });
            let (wake, query) = (sink.clone(), SearchQuery { author_ids: vec![user_id], ..Default::default() });
            rest(session, sink, move |api| async move { api.search(SearchScope::Guild(guild_id), &query).await }, move |r| {
                let result = match r {
                    Ok(SearchOutcome::Page(p)) => Ok(ModMessages { total: p.total_results, list: p.messages }),
                    Ok(SearchOutcome::Indexing { .. }) => Err("Discord is still indexing this server's messages. Try again in a moment.".to_owned()),
                    Ok(SearchOutcome::Failed(e)) | Err(e) => Err(e),
                };
                put(&slot, |v| v.messages = result.into());
                wake.wake();
                None
            });
        }
    }
}

// ---------------------------------------------------------------------------
// The local gate: the UI offers only what this lets through (a refused request would cost a 403
// against the Cloudflare budget). The server stays the authority.
// ---------------------------------------------------------------------------

const TIMEOUT: &str = "You need the Time Out Members permission, a higher role than this member, and they can't be an admin.";
const MUTE: &str = "You need the Mute Members permission in their voice channel.";
const DEAFEN: &str = "You need the Deafen Members permission in their voice channel.";
const MOVE: &str = "You need the Move Members permission in their voice channel.";
const CONNECT: &str = "You can't connect to that channel, so you can't move anyone there.";
const NOT_IN_VOICE: &str = "That member is not in a voice channel.";
const CHANNELS: &str = "You need the Manage Channels permission.";
const MANAGE_SERVER: &str = "You need the Manage Server permission.";
const ADMIN_ONLY: &str = "Only the owner and administrators can change the web presence.";
const AUDIT: &str = "You need the View Audit Log permission.";
const ONBOARDING: &str = "You need the Manage Server and Manage Roles permissions.";

/// May I edit the server's onboarding? Discord asks for Manage Server and Manage Roles.
pub fn can_edit_onboarding(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    let have = s.guild_permissions(guild_id);
    if have & perm::MANAGE_GUILD != 0 && have & perm::MANAGE_ROLES != 0 { Ok(()) } else { Err(ONBOARDING) }
}
const MOD_VIEW: &str = "You need a moderation permission (Kick, Ban, Time Out or Manage Server).";

/// Anyone of these opens the Mod View.
const MOD_BITS: u64 = perm::KICK_MEMBERS | perm::BAN_MEMBERS | perm::MODERATE_MEMBERS | perm::MANAGE_GUILD;

/// A cached member object: the member list's, mine, a member search answer, or the one a voice state carries.
pub fn cached_member(s: &AppState, guild_id: Id, user_id: Id) -> Option<&Member> {
    s.find_member(guild_id, user_id).or_else(|| s.chat.member_search.iter().filter(|r| r.guild_id == guild_id).flat_map(|r| &r.members).find(|m| m.user.as_ref().is_some_and(|u| u.id == user_id))).or_else(|| {
        let g = Some(guild_id);
        s.voice_states.values().filter_map(|m| m.get(&user_id)).filter(|v| v.guild_id == g).find_map(|v| v.member.as_ref())
    })
}

/// The voice channel a member is in, in this server.
pub fn voice_channel_of(s: &AppState, guild_id: Id, user_id: Id) -> Option<Id> {
    s.voice_states.iter().find(|(_, m)| m.get(&user_id).is_some_and(|v| v.guild_id == Some(guild_id))).map(|(c, _)| *c)
}

/// Do the roles hold ADMINISTRATOR (the owner aside)? Admins can't be timed out.
fn has_admin(s: &AppState, guild_id: Id, roles: &[Id]) -> bool {
    s.guild(guild_id).is_some_and(|g| g.roles.iter().any(|r| (r.id == guild_id || roles.contains(&r.id)) && r.permissions.0 & perm::ADMINISTRATOR != 0))
}

/// May I time this member out, given their roles? Admins and anyone not below me can't be.
pub fn timeout_gate(s: &AppState, guild_id: Id, user_id: Id, roles: &[Id]) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & perm::MODERATE_MEMBERS != 0 && s.outranks(guild_id, user_id, roles) && !has_admin(s, guild_id, roles) { Ok(()) } else { Err(TIMEOUT) }
}

/// May I open the Mod View for members of this server?
pub fn can_mod_view(s: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if s.guild_permissions(guild_id) & MOD_BITS != 0 { Ok(()) } else { Err(MOD_VIEW) }
}

impl CommunityCommand {
    /// May I send this? `Err` = why not (user-facing).
    pub fn check(&self, s: &AppState) -> Result<(), &'static str> {
        use CommunityCommand as C;
        let ok = |yes: bool, why| if yes { Ok(()) } else { Err(why) };
        let has = |channel: Id, bit| s.channel_permissions(channel) & bit != 0;
        match self {
            C::Timeout { guild_id, user_id, .. } => {
                let Some(m) = cached_member(s, *guild_id, *user_id) else { return Err(TIMEOUT) };
                timeout_gate(s, *guild_id, *user_id, &m.roles)
            }
            C::VoiceMember { guild_id, user_id, change } => {
                let Some(from) = voice_channel_of(s, *guild_id, *user_id) else { return Err(NOT_IN_VOICE) };
                match *change {
                    VoiceChange::Mute(_) => ok(has(from, perm::MUTE_MEMBERS), MUTE),
                    VoiceChange::Deafen(_) => ok(has(from, perm::DEAFEN_MEMBERS), DEAFEN),
                    VoiceChange::Move(None) => ok(has(from, perm::MOVE_MEMBERS), MOVE),
                    VoiceChange::Move(Some(to)) => {
                        ok(has(from, perm::MOVE_MEMBERS), MOVE)?;
                        ok(to != from && has(to, perm::CONNECT), CONNECT)
                    }
                }
            }
            C::CloneChannel { guild_id, channel_id, .. } => {
                let parent = s.channels.get(channel_id).and_then(|c| c.parent_id);
                let have = parent.map_or_else(|| s.guild_permissions(*guild_id), |p| s.channel_permissions(p));
                ok(have & perm::MANAGE_CHANNELS != 0, CHANNELS)
            }
            C::CreateChannel { guild_id, parent_id, .. } => {
                let have = parent_id.map_or_else(|| s.guild_permissions(*guild_id), |p| s.channel_permissions(p));
                ok(have & perm::MANAGE_CHANNELS != 0, CHANNELS)
            }
            C::ModView { guild_id, .. } => can_mod_view(s, *guild_id),
            C::Incident { guild_id, .. } | C::ProfileGet { guild_id, .. } | C::ProfileSave { guild_id, .. } | C::RaidAlerts { guild_id, .. } | C::AlertsChannel { guild_id, .. } => ok(s.guild_permissions(*guild_id) & perm::MANAGE_GUILD != 0, MANAGE_SERVER),
            C::VerificationGet { guild_id, .. } | C::VerificationSave { guild_id, .. } => ok(s.guild_permissions(*guild_id) & perm::MANAGE_GUILD != 0, MANAGE_SERVER),
            C::WebGet { guild_id, .. } | C::WebSave { guild_id, .. } => ok(s.guild_permissions(*guild_id) & perm::ADMINISTRATOR != 0, ADMIN_ONLY),
            C::AuditLog { guild_id, .. } => ok(s.guild_permissions(*guild_id) & perm::VIEW_AUDIT_LOG != 0, AUDIT),
            C::DiscoveryGet { guild_id, .. } => discovery::check_read(s, *guild_id),
            C::DiscoverySave { guild_id, .. } => discovery::check_read(s, *guild_id),
            C::DiscoveryToggle { guild_id, .. } => discovery::check_write(s, *guild_id),
            C::CommunityGet { guild_id, .. } => ok(s.guild_permissions(*guild_id) & perm::MANAGE_GUILD != 0, MANAGE_SERVER),
            C::CommunitySave { guild_id, change, .. } => enable::check(s, *guild_id, change),
            C::CommandPermsGet { guild_id, .. } => command_perms::check_read(s, *guild_id),
            C::CommandPermsSave { guild_id, .. } => command_perms::check_write(s, *guild_id),
            C::OnboardingSave { guild_id, .. } => can_edit_onboarding(s, *guild_id),
            C::WelcomeSave { guild_id, .. } => ok(s.guild_permissions(*guild_id) & perm::MANAGE_GUILD != 0, MANAGE_SERVER),
            C::SaveEvent { guild_id, old, .. } => events::can_save(s, *guild_id, old.as_ref().map(|e| e.id)),
            C::ChangeEvent { guild_id, event_id, .. } => events::can_save(s, *guild_id, Some(*event_id)),
            C::Stage { channel_id, action, .. } => action.check(s, *channel_id),
            C::GroupInvites { channel_id, .. } => group_invite::check(s, *channel_id, false),
            C::GroupInviteCreate { channel_id, .. } => group_invite::check(s, *channel_id, true),
            C::GroupInviteRevoke { channel_id, .. } => group_invite::check_revoke(s, *channel_id),
            C::InviteFriend { .. } | C::DiscoverCategories { .. } | C::DiscoverList { .. } | C::DiscoverPreview { .. } | C::Events { .. } | C::Interested { .. } | C::Onboarding { .. } | C::OnboardingLoad { .. } | C::WelcomeGet { .. } | C::SaveOnboarding { .. } | C::Guide { .. } | C::JoinStatus { .. } | C::WithdrawJoin { .. } | C::LinkedRole { .. } | C::AppVerifyUrl { .. } | C::ClaimLinkedRole { .. } => Ok(()),
        }
    }
}

/// The text of a timeout length for menus ("1 hour", "60 seconds").
pub const TIMEOUT_PRESETS: [(u32, &str); 6] =
    [(60, "60 seconds"), (300, "5 minutes"), (600, "10 minutes"), (3600, "1 hour"), (86_400, "1 day"), (604_800, "1 week")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    const G: Id = Id(10);
    const ME: Id = Id(1);
    const OWNER: Id = Id(99);
    const MOD: Id = Id(100);
    const LOW: Id = Id(101);
    const ADMIN: Id = Id(102);
    const VC1: Id = Id(20);
    const VC2: Id = Id(21);

    fn state(my_perms: u64) -> AppState {
        let role = |id: Id, position: i32, perms: u64| Role { id, position, permissions: Perms(perms), ..Default::default() };
        let (mut s, me) = (AppState::default(), User { id: ME, ..Default::default() });
        s.me = Some(me);
        s.guilds = vec![Guild {
            id: G,
            owner_id: OWNER,
            roles: vec![
                role(G, 0, perm::VIEW_CHANNEL | perm::CONNECT),
                role(MOD, 5, my_perms),
                role(LOW, 1, 0),
                role(ADMIN, 2, perm::ADMINISTRATOR),
            ],
            ..Default::default()
        }];
        s.my_members.insert(G, Member { roles: vec![MOD], ..Default::default() });
        for c in [VC1, VC2] {
            s.channels.insert(c, Channel { id: c, kind: channel_type::GUILD_VOICE, guild_id: Some(G), ..Default::default() });
        }
        // User 7 (low role) and user 8 (an admin role) sit in the first voice channel.
        for (user, role) in [(7, LOW), (8, ADMIN)] {
            let member = Member { user: Some(User { id: Id(user), ..Default::default() }), roles: vec![role], ..Default::default() };
            let vs = VoiceState { guild_id: Some(G), channel_id: Some(VC1), user_id: Id(user), member: Some(member), ..Default::default() };
            s.voice_states.entry(VC1).or_default().insert(Id(user), vs);
        }
        s
    }

    fn timeout(user: u64) -> CommunityCommand {
        CommunityCommand::Timeout { guild_id: G, user_id: Id(user), secs: Some(60), reason: None }
    }

    #[test]
    fn a_timeout_needs_the_bit_a_higher_role_and_no_admin_target() {
        let s = state(perm::MODERATE_MEMBERS);
        assert_eq!(timeout(7).check(&s), Ok(()));
        assert!(timeout(8).check(&s).is_err(), "an admin can't be timed out");
        assert!(timeout(1).check(&s).is_err(), "not myself");
        assert!(timeout(99).check(&s).is_err(), "not the owner");
        assert!(timeout(55).check(&s).is_err(), "an uncached member has unknown roles");
        assert!(timeout(7).check(&state(perm::KICK_MEMBERS)).is_err(), "kicking is another bit");
    }

    #[test]
    fn voice_moderation_follows_the_channel_permissions() {
        let s = state(perm::MUTE_MEMBERS);
        let vm = |user, change| CommunityCommand::VoiceMember { guild_id: G, user_id: Id(user), change };
        assert_eq!(vm(7, VoiceChange::Mute(true)).check(&s), Ok(()));
        // Hierarchy does not apply to voice: an admin can be muted.
        assert_eq!(vm(8, VoiceChange::Mute(true)).check(&s), Ok(()));
        assert!(vm(7, VoiceChange::Deafen(true)).check(&s).is_err());
        assert!(vm(7, VoiceChange::Move(None)).check(&s).is_err());
        assert_eq!(vm(55, VoiceChange::Mute(true)).check(&s), Err(NOT_IN_VOICE));
        let movers = state(perm::MOVE_MEMBERS);
        assert_eq!(vm(7, VoiceChange::Move(None)).check(&movers), Ok(()));
        assert_eq!(vm(7, VoiceChange::Move(Some(VC2))).check(&movers), Ok(()));
        assert!(vm(7, VoiceChange::Move(Some(VC1))).check(&movers).is_err(), "already there");
        assert_eq!(voice_channel_of(&movers, G, Id(7)), Some(VC1));
    }

    #[test]
    fn a_move_needs_connect_at_the_target() {
        let mut s = state(perm::MOVE_MEMBERS);
        // @everyone can't connect to the second channel.
        s.channels.get_mut(&VC2).unwrap().permission_overwrites.push(Overwrite { id: G, kind: 0, allow: Perms(0), deny: Perms(perm::CONNECT) });
        let mv = CommunityCommand::VoiceMember { guild_id: G, user_id: Id(7), change: VoiceChange::Move(Some(VC2)) };
        // The moderator role carries no Connect of its own, so the overwrite decides.
        assert_eq!(mv.check(&s), Err(CONNECT));
    }

    #[test]
    fn cloning_needs_manage_channels() {
        let clone = CommunityCommand::CloneChannel { guild_id: G, channel_id: VC1, name: "x".into() };
        assert_eq!(clone.check(&state(perm::MANAGE_CHANNELS)), Ok(()));
        assert!(clone.check(&state(perm::MODERATE_MEMBERS)).is_err());
    }

    #[test]
    fn creating_needs_manage_channels() {
        let create = CommunityCommand::CreateChannel { guild_id: G, name: "x".into(), kind: 16, parent_id: None, private: false, reply: None };
        assert_eq!(create.check(&state(perm::ADMINISTRATOR)), Ok(()));
        assert!(create.check(&state(0)).is_err());
    }

    #[test]
    fn the_mod_view_wants_a_moderation_bit() {
        for bit in [perm::KICK_MEMBERS, perm::BAN_MEMBERS, perm::MODERATE_MEMBERS, perm::MANAGE_GUILD] {
            assert_eq!(can_mod_view(&state(bit), G), Ok(()));
        }
        assert_eq!(can_mod_view(&state(perm::MANAGE_MESSAGES), G), Err(MOD_VIEW));
    }

    #[test]
    fn a_member_found_by_search_can_be_timed_out() {
        let mut s = state(perm::MODERATE_MEMBERS);
        let found = Member { user: Some(User { id: Id(55), ..Default::default() }), roles: vec![LOW], ..Default::default() };
        assert!(timeout(55).check(&s).is_err(), "unknown until searched");
        s.chat.member_search.push_back(crate::state::chat::MemberSearch { guild_id: G, query: "x".into(), members: vec![found] });
        assert_eq!(timeout(55).check(&s), Ok(()));
        assert!(cached_member(&s, Id(11), Id(55)).is_none(), "other guild");
        assert_eq!(timeout_gate(&s, G, Id(56), &[LOW]), Ok(()), "roles given by the caller, e.g. a fetched profile");
        assert!(timeout_gate(&s, G, Id(56), &[ADMIN]).is_err());
    }

    #[test]
    fn only_the_three_2fa_gated_requests_keep_a_retry() {
        let clone = CommunityCommand::CloneChannel { guild_id: G, channel_id: VC1, name: "x".into() };
        let create = CommunityCommand::CreateChannel { guild_id: G, name: "x".into(), kind: 16, parent_id: None, private: true, reply: None };
        assert!(timeout(7).mfa_retry().is_some() && clone.mfa_retry().is_some() && create.mfa_retry().is_some());
        let reply: Reply = Default::default();
        let alerts = CommunityCommand::AlertsChannel { guild_id: G, channel_id: None, reply: reply.clone() };
        let raid = CommunityCommand::RaidAlerts { guild_id: G, on: true, reply: reply.clone() };
        let save = CommunityCommand::ProfileSave { guild_id: G, patch: Default::default(), reply };
        assert!(alerts.mfa_retry().is_some() && raid.mfa_retry().is_some() && save.mfa_retry().is_some());
        let mute = CommunityCommand::VoiceMember { guild_id: G, user_id: Id(7), change: VoiceChange::Mute(true) };
        assert!(mute.mfa_retry().is_none());
    }

    #[test]
    fn the_audit_log_needs_view_audit_log() {
        let log = CommunityCommand::AuditLog { guild_id: G, filter: AuditFilter::default(), before: None, slot: AuditSlot::default() };
        assert_eq!(log.check(&state(perm::VIEW_AUDIT_LOG)), Ok(()));
        assert_eq!(log.check(&state(perm::MANAGE_GUILD)), Err(AUDIT), "managing the server is not enough");
        assert!(log.mfa_retry().is_none(), "a read is never retried");
    }

    #[test]
    fn the_access_form_needs_manage_server_and_a_save_is_retried_after_2fa() {
        let get = CommunityCommand::VerificationGet { guild_id: G, slot: VerificationSlot::default() };
        let save = CommunityCommand::VerificationSave { guild_id: G, form: None, apply: false, visibility: None, undo: None, reply: Reply::default() };
        for c in [&get, &save] {
            assert_eq!(c.check(&state(perm::MANAGE_GUILD)), Ok(()));
            assert_eq!(c.check(&state(perm::KICK_MEMBERS)), Err(MANAGE_SERVER));
        }
        assert!(save.mfa_retry().is_some() && get.mfa_retry().is_none());
    }

    #[test]
    fn the_onboarding_editor_needs_manage_server_and_manage_roles() {
        let load = CommunityCommand::OnboardingLoad { guild_id: G, slot: OnboardingEditSlot::default() };
        let save = CommunityCommand::OnboardingSave { guild_id: G, onboarding: Box::default(), reply: Reply::default() };
        assert_eq!(load.check(&state(0)), Ok(()), "members read the questions too");
        assert_eq!(save.check(&state(perm::MANAGE_GUILD | perm::MANAGE_ROLES)), Ok(()));
        assert_eq!(save.check(&state(perm::MANAGE_GUILD)), Err(ONBOARDING));
        assert_eq!(save.check(&state(perm::MANAGE_ROLES)), Err(ONBOARDING));
        assert!(save.mfa_retry().is_some() && load.mfa_retry().is_none());
    }

    #[test]
    fn the_welcome_screen_is_read_by_members_and_saved_with_manage_server() {
        let get = CommunityCommand::WelcomeGet { guild_id: G, slot: WelcomeSlot::default() };
        let save = CommunityCommand::WelcomeSave { guild_id: G, screen: Box::default(), reply: Reply::default() };
        assert_eq!(get.check(&state(0)), Ok(()));
        assert_eq!(save.check(&state(perm::MANAGE_GUILD)), Ok(()));
        assert_eq!(save.check(&state(perm::KICK_MEMBERS)), Err(MANAGE_SERVER));
        assert!(save.mfa_retry().is_some() && get.mfa_retry().is_none());
    }

    #[test]
    fn web_presence_is_for_the_owner_and_administrators() {
        let get = CommunityCommand::WebGet { guild_id: G, slot: WebSlot::default() };
        let save = CommunityCommand::WebSave { guild_id: G, presence: WebPresence::default(), reply: Reply::default() };
        for c in [&get, &save] {
            assert_eq!(c.check(&state(perm::ADMINISTRATOR)), Ok(()));
            assert_eq!(c.check(&state(perm::MANAGE_GUILD)), Err(ADMIN_ONLY), "managing the server is not enough");
        }
        assert!(save.mfa_retry().is_some() && get.mfa_retry().is_none());
    }

    #[test]
    fn community_is_read_with_manage_server_and_turned_on_or_off_by_administrators() {
        use crate::api::community::{CommunityChange as Ch, CommunityEdit};
        let get = CommunityCommand::CommunityGet { guild_id: G, slot: CommunitySlot::default() };
        let save = |change| CommunityCommand::CommunitySave { guild_id: G, now: Box::default(), change: Box::new(change), reply: Reply::default() };
        assert_eq!(get.check(&state(perm::MANAGE_GUILD)), Ok(()));
        assert_eq!(get.check(&state(perm::KICK_MEMBERS)), Err(MANAGE_SERVER));
        let edit = save(Ch::Edit(CommunityEdit::default()));
        assert_eq!(edit.check(&state(perm::MANAGE_GUILD)), Ok(()));
        assert!(edit.check(&state(0)).is_err());
        for c in [save(Ch::Disable), save(Ch::Enable { rules: Id(1), updates: Id(2), mentions_only: false })] {
            assert_eq!(c.check(&state(perm::ADMINISTRATOR)), Ok(()));
            assert!(c.check(&state(perm::MANAGE_GUILD)).is_err(), "managing the server is not enough");
        }
        assert!(edit.mfa_retry().is_some() && get.mfa_retry().is_none());
    }

    #[test]
    fn command_permissions_are_read_with_manage_server_and_saved_with_manage_roles_too() {
        let get = CommunityCommand::CommandPermsGet { guild_id: G, app: Id(5), slot: CommandPermsSlot::default() };
        let save = CommunityCommand::CommandPermsSave { guild_id: G, app: Id(5), entry: Id(6), overrides: vec![], reply: Reply::default() };
        assert_eq!(get.check(&state(perm::MANAGE_GUILD)), Ok(()));
        assert!(get.check(&state(perm::MANAGE_ROLES)).is_err());
        assert_eq!(save.check(&state(perm::MANAGE_GUILD | perm::MANAGE_ROLES)), Ok(()));
        assert!(save.check(&state(perm::MANAGE_GUILD)).is_err());
        assert!(save.check(&state(perm::MANAGE_ROLES)).is_err());
    }

    #[test]
    fn a_fetch_takes_a_result() {
        assert_eq!(Fetch::from(Ok::<_, String>(3)), Fetch::Ready(3));
        assert_eq!(Fetch::<u8>::from(Err("x".into())), Fetch::Failed("x".into()));
        assert_eq!(Fetch::<u8>::default(), Fetch::Loading);
    }
}
