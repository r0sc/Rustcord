//! Guild and channel permission maths of the signed-in user (a pure move out of `state.rs`).

use super::*;

impl AppState {
    /// Guild-level permissions: everything for the owner or ADMINISTRATOR, else
    /// @everyone (role id == guild id) | my roles.
    pub(super) fn base_permissions(&self, guild: &Guild) -> u64 {
        let real = self.real_base_permissions(guild);
        match self.viewed_role(guild.id) {
            Some(role) => real & role_base_permissions(guild, role),
            None => real,
        }
    }

    /// My own guild permissions, whatever role I preview.
    pub(super) fn real_base_permissions(&self, guild: &Guild) -> u64 {
        let Some(me) = self.me.as_ref().map(|u| u.id) else { return 0 };
        if guild.owner_id == me {
            return perm::ALL;
        }
        let my_roles = self.my_roles(guild.id);
        let p = guild
            .roles
            .iter()
            .filter(|r| r.id == guild.id || my_roles.contains(&r.id))
            .fold(0, |p, r| p | r.permissions.0);
        if p & perm::ADMINISTRATOR != 0 { perm::ALL } else { p }
    }

    /// Channel permissions from precomputed guild base permissions (0 without VIEW_CHANNEL).
    pub(super) fn perms_in(&self, guild: &Guild, base: u64, ch: &Channel) -> u64 {
        let me = self.me.as_ref().map_or(Id(0), |u| u.id);
        let timed_out = self.my_members.get(&guild.id).is_some_and(Member::timed_out);
        // Previewing a role (owners and admins only, so my own view is everything): exactly what
        // that role sees, with no member-specific overwrites or timeout.
        match self.viewed_role(guild.id) {
            Some(role) => self.perms_with(guild, base, ch, &[role], Id(0), false),
            None => self.perms_with(guild, base, ch, self.my_roles(guild.id), me, timed_out),
        }
    }

    /// `perms_in` for a given set of roles and member id.
    pub(super) fn perms_with(&self, guild: &Guild, base: u64, ch: &Channel, roles: &[Id], me: Id, timed_out: bool) -> u64 {
        if is_thread(ch.kind) {
            let parent = ch.parent_id.and_then(|p| self.channels.get(&p)).filter(|p| !is_thread(p.kind));
            let Some(parent) = parent else { return 0 };
            let p = self.perms_with(guild, base, parent, roles, me, timed_out);
            // Threads gate sending on SEND_MESSAGES_IN_THREADS instead of SEND_MESSAGES.
            return if p & perm::SEND_MESSAGES_IN_THREADS != 0 { p | perm::SEND_MESSAGES } else { p & !perm::SEND_MESSAGES };
        }
        if base & perm::ADMINISTRATOR != 0 {
            return perm::ALL;
        }
        let mut p = apply_overwrites(base, &ch.permission_overwrites, guild.id, roles, me);
        // Timed out (owner/admins returned above): only viewing and reading history remain.
        if timed_out {
            p &= perm::VIEW_CHANNEL | perm::READ_MESSAGE_HISTORY;
        }
        if p & perm::VIEW_CHANNEL == 0 { 0 } else { p }
    }
}
