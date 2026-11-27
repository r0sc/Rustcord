//! Moderation and server-community requests, their local gate and the handler behind
//! `Command::Community`. Every request is the direct result of one user click. Writes show
//! through the gateway (GUILD_MEMBER_UPDATE, VOICE_STATE_UPDATE, CHANNEL_CREATE) and report
//! only failures, as `ActionFailed`. What the UI waits on (the Mod View, a friend invite) is
//! written into a shared slot the UI keeps; the backend then wakes the UI for one pass.

use super::*;
use crate::model::{Member, perm};
use crate::state::AppState;

#[derive(Debug)]
pub enum CommunityCommand {
    /// Time a member out for `secs` (at most 28 days), or lift it (None).
    Timeout { guild_id: Id, user_id: Id, secs: Option<u32>, reason: Option<String> },
}

pub(super) fn handle_community(cmd: CommunityCommand, session: &mut Option<Session>, sink: &EventSink) {
    use CommunityCommand as C;
    match cmd {
        C::Timeout { guild_id, user_id, secs, reason } => {
            let what = if secs.is_some() { "Could not time out the member" } else { "Could not remove the timeout" };
            rest(session, sink, move |api| async move { api.timeout_member(guild_id, user_id, secs, reason.as_deref()).await }, failed(what));
        }
    }
}

// ---------------------------------------------------------------------------
// The local gate: the UI offers only what this lets through (a refused request would cost a 403
// against the Cloudflare budget). The server stays the authority.
// ---------------------------------------------------------------------------

const TIMEOUT: &str = "You need the Time Out Members permission, a higher role than this member, and they can't be an admin.";
/// A cached member object: the member list's, mine, or the one a voice state carries.
pub fn cached_member(s: &AppState, guild_id: Id, user_id: Id) -> Option<&Member> {
    s.find_member(guild_id, user_id).or_else(|| {
        let g = Some(guild_id);
        s.voice_states.values().filter_map(|m| m.get(&user_id)).filter(|v| v.guild_id == g).find_map(|v| v.member.as_ref())
    })
}

/// Do the roles hold ADMINISTRATOR (the owner aside)? Admins can't be timed out.
fn has_admin(s: &AppState, guild_id: Id, roles: &[Id]) -> bool {
    s.guild(guild_id).is_some_and(|g| g.roles.iter().any(|r| (r.id == guild_id || roles.contains(&r.id)) && r.permissions.0 & perm::ADMINISTRATOR != 0))
}

impl CommunityCommand {
    /// May I send this? `Err` = why not (user-facing).
    pub fn check(&self, s: &AppState) -> Result<(), &'static str> {
        use CommunityCommand as C;
        let ok = |yes: bool, why| if yes { Ok(()) } else { Err(why) };
        match self {
            C::Timeout { guild_id, user_id, .. } => {
                let Some(m) = cached_member(s, *guild_id, *user_id) else { return Err(TIMEOUT) };
                ok(s.guild_permissions(*guild_id) & perm::MODERATE_MEMBERS != 0 && s.outranks(*guild_id, *user_id, &m.roles) && !has_admin(s, *guild_id, &m.roles), TIMEOUT)
            }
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

}
