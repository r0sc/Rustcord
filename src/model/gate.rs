//! A server's verification level: what my account still needs before it may send there.
//! Levels (`Guild::verification_level`): 1 verified email, 2 and an account older than 5
//! minutes, 3 and a member of the server for 10 minutes, 4 and a verified phone number.
//! Members with a role, and those who run the server, are exempt (the caller says so).

use super::{Member, User, perm};

const ACCOUNT_AGE_MS: u64 = 5 * 60_000;
const MEMBER_FOR_MS: u64 = 10 * 60_000;

/// The first thing still missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Email,
    /// The account's age falls short: milliseconds until it is old enough.
    AccountAge(u64),
    /// Joined the server too recently: milliseconds to go.
    MemberFor(u64),
    Phone,
}

impl Need {
    /// Milliseconds until a time gate opens by itself.
    pub fn wait_ms(self) -> Option<u64> {
        match self {
            Need::AccountAge(ms) | Need::MemberFor(ms) => Some(ms),
            Need::Email | Need::Phone => None,
        }
    }
}

/// Rights that run a server: the verification level does not apply to them.
const RUNS_SERVER: u64 = perm::ADMINISTRATOR | perm::MANAGE_GUILD | perm::MANAGE_CHANNELS | perm::MANAGE_ROLES | perm::MANAGE_MESSAGES | perm::KICK_MEMBERS | perm::BAN_MEMBERS;

/// Whether the level does not apply to me: I own the server, hold a role, or my rights (`perms`)
/// run it.
pub fn exempt(owner: bool, member: &Member, perms: u64) -> bool {
    owner || !member.roles.is_empty() || perms & RUNS_SERVER != 0
}

/// `level` is the server's; `exempt` = I own it, hold a role or manage it. Nothing is gated while
/// the account's own data has not arrived (`verified` unknown) or when a time is unknown.
pub fn need(level: u8, exempt: bool, me: &User, member: Option<&Member>, now_ms: u64) -> Option<Need> {
    let verified = me.verified?;
    if level == 0 || exempt {
        return None;
    }
    if !verified {
        return Some(Need::Email);
    }
    let left = |since: u64, span: u64| Some((since + span).saturating_sub(now_ms)).filter(|l| *l > 0);
    if level >= 2 && !me.id.is_zero() && let Some(l) = left(me.id.timestamp_ms(), ACCOUNT_AGE_MS) {
        return Some(Need::AccountAge(l));
    }
    if level >= 3 {
        let joined = member.and_then(|m| m.joined_at.as_deref()).and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        if let Some(l) = joined.and_then(|j| left(u64::try_from(j.timestamp_millis()).unwrap_or(0), MEMBER_FOR_MS)) {
            return Some(Need::MemberFor(l));
        }
    }
    (level >= 4 && me.phone.is_none()).then_some(Need::Phone)
}

impl Need {
    /// The line in the composer; a countdown as `m:ss`.
    pub fn line(self) -> String {
        match self {
            Need::Email => "Verify your email to send messages here".into(),
            Need::Phone => "Verify your phone number to send messages here".into(),
            Need::AccountAge(ms) => format!("Your account is too new to send messages here. Try again in {}", clock(ms)),
            Need::MemberFor(ms) => format!("New members can send messages here in {}", clock(ms)),
        }
    }

    /// The tooltip: the server's rule.
    pub fn rule(self) -> &'static str {
        match self {
            Need::Email => "This server requires members to have a verified email address on their account.",
            Need::Phone => "This server requires members to have a verified phone number on their account.",
            Need::AccountAge(_) => "This server requires accounts to be registered for more than 5 minutes.",
            Need::MemberFor(_) => "This server requires members to wait more than 10 minutes after joining before they can send messages.",
        }
    }
}

/// Minutes and seconds, rounded up so the clock never shows 0:00 while still blocked.
fn clock(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Id;

    const NOW: u64 = 1_700_000_000_000;

    fn me(verified: Option<bool>, age_ms: u64, phone: bool) -> User {
        User { id: Id::from_timestamp_ms(NOW - age_ms), verified, phone: phone.then(|| Box::new("+49".to_owned())), ..Default::default() }
    }

    fn joined(ago_ms: u64) -> Member {
        let t = chrono::DateTime::from_timestamp_millis(i64::try_from(NOW - ago_ms).unwrap()).unwrap();
        Member { joined_at: Some(t.to_rfc3339()), ..Default::default() }
    }

    #[test]
    fn each_level_asks_for_its_next_thing() {
        let old = 3_600_000;
        assert_eq!(need(0, false, &me(Some(false), 0, false), None, NOW), None);
        assert_eq!(need(1, false, &me(Some(false), old, false), None, NOW), Some(Need::Email));
        assert_eq!(need(1, false, &me(Some(true), 0, false), None, NOW), None);
        assert_eq!(need(2, false, &me(Some(true), 60_000, false), None, NOW), Some(Need::AccountAge(240_000)));
        assert_eq!(need(2, false, &me(Some(true), 300_001, false), None, NOW), None);
        let m = joined(120_000);
        assert_eq!(need(3, false, &me(Some(true), old, false), Some(&m), NOW), Some(Need::MemberFor(480_000)));
        assert_eq!(need(3, false, &me(Some(true), old, false), Some(&joined(600_001)), NOW), None);
        assert_eq!(need(4, false, &me(Some(true), old, false), Some(&joined(old)), NOW), Some(Need::Phone));
        assert_eq!(need(4, false, &me(Some(true), old, true), Some(&joined(old)), NOW), None);
    }

    #[test]
    fn exempt_or_unknown_is_never_blocked() {
        assert_eq!(need(4, true, &me(Some(false), 0, false), None, NOW), None);
        assert_eq!(need(4, false, &me(None, 0, false), None, NOW), None, "own data not in yet");
        assert_eq!(need(3, false, &me(Some(true), 3_600_000, false), None, NOW), None, "no join time known");
    }

    #[test]
    fn owners_roles_and_rights_are_exempt() {
        let bare = Member::default();
        let with_role = Member { roles: vec![Id(5)], ..Default::default() };
        assert!(!exempt(false, &bare, 0));
        assert!(!exempt(false, &bare, perm::SEND_MESSAGES));
        assert!(exempt(true, &bare, 0));
        assert!(exempt(false, &with_role, 0));
        assert!(exempt(false, &bare, perm::MANAGE_MESSAGES));
        assert!(exempt(false, &bare, perm::ADMINISTRATOR));
    }

    #[test]
    fn the_clock_rounds_up() {
        assert_eq!(clock(272_100), "4:33");
        assert_eq!(clock(1), "0:01");
        assert_eq!(Need::MemberFor(61_000).line(), "New members can send messages here in 1:01");
    }
}
