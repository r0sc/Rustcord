//! Server settings > Members: `POST /guilds/{g}/members-search`, the call behind Discord's Members
//! page (sort, filters, safety signals, how and through which invite someone joined). The page
//! asks when it opens and when the user changes the search, a sort or a filter (debounced by the
//! page); never on a timer. The answer is kept in `ServerExtras::members`.
// UNCONFIRMED: no payload of the web client was captured. The route and the field names below
// follow what is known of it (`or_query` / `and_query` blocks, `sort`, `limit`, an `after`
// cursor; rows of `member`, `join_source_type`, `source_invite_code`, `inviter_id`). A field this
// file does not know is dropped; a row without one is shown without it. The sort names and the
// safety keys are the least certain: the page offers each control only through this query, so
// a name Discord does not take shows up as the server's own error text, not as a wrong list.

use super::{ApiClient, ApiError, net_err};
use crate::model::{Id, Member, null_default};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Rows the page asks for at once.
pub const PAGE_SIZE: usize = 25;
/// Most roles one search may require together.
pub const MAX_ROLES: usize = 5;

/// How the list is ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum MemberSort {
    /// Joined the server most recently first.
    #[default]
    SinceNewest,
    SinceOldest,
    /// Newest Discord account first (the user id carries its age).
    AccountNewest,
    AccountOldest,
}

impl MemberSort {
    pub const ALL: [MemberSort; 4] = [Self::SinceNewest, Self::SinceOldest, Self::AccountNewest, Self::AccountOldest];

    pub fn label(self) -> &'static str {
        match self {
            Self::SinceNewest => "Joined the server, newest first",
            Self::SinceOldest => "Joined the server, oldest first",
            Self::AccountNewest => "Account created, newest first",
            Self::AccountOldest => "Account created, oldest first",
        }
    }

    fn wire(self) -> &'static str {
        match self {
            Self::SinceNewest => "MEMBER_SINCE_DESC",
            Self::SinceOldest => "MEMBER_SINCE_ASC",
            Self::AccountNewest => "USER_ID_DESC",
            Self::AccountOldest => "USER_ID_ASC",
        }
    }
}

/// How someone came into the server (`join_source_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JoinSource {
    Bot,
    Integration,
    Discovery,
    Invite,
    VanityLink,
    Approval,
}

impl JoinSource {
    pub const ALL: [JoinSource; 6] = [Self::Invite, Self::VanityLink, Self::Discovery, Self::Approval, Self::Bot, Self::Integration];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bot => "Added as a bot",
            Self::Integration => "Integration",
            Self::Discovery => "Server Discovery",
            Self::Invite => "Invite link",
            Self::VanityLink => "Custom invite link",
            Self::Approval => "Approved by a moderator",
        }
    }

    fn wire(self) -> u8 {
        match self {
            Self::Bot => 1,
            Self::Integration => 2,
            Self::Discovery => 3,
            Self::Invite => 5,
            Self::VanityLink => 6,
            Self::Approval => 7,
        }
    }

    /// None for the codes that say nothing (0 unspecified, 4 hub, anything new).
    pub fn from_wire(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.wire() == code)
    }
}

/// A sign Discord raises about an account in this server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signal {
    /// Sent an unusual amount of DMs to members.
    UnusualDms,
    /// Timed out right now.
    TimedOut,
    /// A name or tag AutoMod holds back.
    Quarantined,
}

impl Signal {
    pub const ALL: [Signal; 3] = [Self::UnusualDms, Self::TimedOut, Self::Quarantined];

    pub fn label(self) -> &'static str {
        match self {
            Self::UnusualDms => "Unusual DM activity",
            Self::TimedOut => "Timed out",
            Self::Quarantined => "Name held by AutoMod",
        }
    }
}

/// What one search asks. `Eq` so the page can tell whether an answer is the one it waits for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberQuery {
    /// Name or user id; empty = everyone.
    pub text: String,
    pub sort: MemberSort,
    /// The member holds all of these (at most `MAX_ROLES`).
    pub roles: Vec<Id>,
    pub join: Option<JoinSource>,
    /// The member shows any of these.
    pub signals: Vec<Signal>,
    /// Rows after this one (the last row of the list so far); None = the first page.
    pub after: Option<Cursor>,
}

/// Where the next page starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub joined_at: Option<String>,
    pub user_id: Id,
}

impl MemberQuery {
    /// The same search from its first page (what the answer is compared with).
    pub fn first_page(&self) -> Self {
        Self { after: None, ..self.clone() }
    }

    /// True when nothing narrows the list.
    pub fn is_plain(&self) -> bool {
        self.text.trim().is_empty() && self.roles.is_empty() && self.join.is_none() && self.signals.is_empty()
    }

    /// The request body.
    pub fn body(&self) -> Value {
        let mut and = Map::new();
        if !self.roles.is_empty() {
            let ids: Vec<String> = self.roles.iter().take(MAX_ROLES).map(Id::to_string).collect();
            and.insert("role_ids".into(), json!({ "and_query": ids }));
        }
        if let Some(j) = self.join {
            and.insert("join_source_type".into(), json!({ "or_query": [j.wire()] }));
        }
        let mut body = json!({ "and_query": and, "limit": PAGE_SIZE, "sort": self.sort.wire() });
        let text = self.text.trim();
        if !text.is_empty() {
            // A number is a user id; anything else a name.
            body["or_query"] = if text.bytes().all(|b| b.is_ascii_digit()) {
                json!({ "user_id": { "or_query": [text] } })
            } else {
                json!({ "usernames": { "or_query": [text] } })
            };
        }
        if !self.signals.is_empty() {
            let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let range = json!({ "range": { "gte": now } });
            let mut sig = Map::new();
            for s in &self.signals {
                match s {
                    Signal::UnusualDms => sig.insert("unusual_dm_activity_until".into(), range.clone()),
                    Signal::TimedOut => sig.insert("communication_disabled_until".into(), range.clone()),
                    Signal::Quarantined => sig.insert("automod_quarantined_username_or_guild_tag".into(), json!({ "or_query": [true] })),
                };
            }
            // The signals together are one OR block of the AND query.
            body["and_query"]["safety_signals"] = json!({ "or_query": sig });
        }
        if let Some(c) = &self.after {
            body["after"] = json!({ "guild_joined_at": c.joined_at, "user_id": c.user_id.to_string() });
        }
        body
    }
}

/// One row of an answer: the member and how they joined.
#[derive(Debug, Clone, Default)]
pub struct MemberHit {
    pub member: Member,
    pub user_id: Id,
    /// ISO 8601: when they joined this server.
    pub joined_at: Option<String>,
    pub join_source: Option<JoinSource>,
    pub invite_code: Option<String>,
    pub inviter_id: Option<Id>,
    /// ISO 8601 end of Discord's unusual-DM-activity mark.
    pub unusual_dms_until: Option<String>,
}

// shortcut: `Member` has no PartialEq; two rows are equal when they name the same person and join facts, which is all `Extra`'s PartialEq (tests) needs.
impl PartialEq for MemberHit {
    fn eq(&self, o: &Self) -> bool {
        (self.user_id, &self.joined_at, self.join_source, &self.invite_code) == (o.user_id, &o.joined_at, o.join_source, &o.invite_code)
    }
}

impl MemberHit {
    fn from_wire(w: HitWire) -> Option<Self> {
        let user_id = w.member.user.as_ref()?.id;
        let m = &w.extra;
        let text = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_owned);
        Some(Self {
            joined_at: text("joined_at"),
            unusual_dms_until: text("unusual_dm_activity_until"),
            join_source: w.join_source_type.and_then(JoinSource::from_wire),
            invite_code: w.source_invite_code.filter(|c| !c.is_empty()),
            inviter_id: w.inviter_id,
            member: w.member,
            user_id,
        })
    }

    /// The signals this row shows.
    pub fn signals(&self, now: chrono::DateTime<chrono::Utc>) -> Vec<Signal> {
        let future = |t: Option<&str>| t.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).is_some_and(|t| t > now);
        let mut v = Vec::new();
        if future(self.unusual_dms_until.as_deref()) {
            v.push(Signal::UnusualDms);
        }
        if future(self.member.communication_disabled_until.as_deref()) {
            v.push(Signal::TimedOut);
        }
        // Same bits as `cosmetics::QUARANTINED`: name, guild tag, and the combined flag.
        if self.member.flags & ((1 << 7) | (1 << 8) | (1 << 10)) != 0 {
            v.push(Signal::Quarantined);
        }
        v
    }
}

/// An answer: the rows of one page, and how many the whole search finds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MembersPage {
    /// The search this answers (with its `after`).
    pub query: MemberQuery,
    pub rows: Vec<MemberHit>,
    pub total: Option<u64>,
    /// True while Discord has more after the last row.
    pub more: bool,
}

impl MembersPage {
    /// The list after `next` arrived: a page of the same search with an `after` continues it, any
    /// other answer replaces it.
    pub fn merge(prev: Option<&Self>, mut next: Self) -> Self {
        if let Some(p) = prev.filter(|p| next.query.after.is_some() && p.query.first_page() == next.query.first_page()) {
            let mut rows = p.rows.clone();
            rows.extend(next.rows.into_iter().filter(|r| !p.rows.iter().any(|o| o.user_id == r.user_id)));
            next.rows = rows;
        }
        // Everything the search finds is in: no more, however full the last page was.
        if let Some(t) = next.total {
            next.more &= (next.rows.len() as u64) < t;
        }
        next
    }

    /// Where the page after the last row starts.
    pub fn next_cursor(&self) -> Option<Cursor> {
        let last = self.rows.last()?;
        self.more.then(|| Cursor { joined_at: last.joined_at.clone(), user_id: last.user_id })
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct HitWire {
    #[serde(deserialize_with = "null_default")]
    member: Member,
    /// The same object again, for the fields `Member` does not keep.
    #[serde(skip)]
    extra: Map<String, Value>,
    join_source_type: Option<u8>,
    source_invite_code: Option<String>,
    inviter_id: Option<Id>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PageWire {
    #[serde(deserialize_with = "null_default")]
    members: Vec<Value>,
    total_result_count: Option<u64>,
}

/// Rows of an answer body; a row that does not parse, or has no user, is left out.
pub fn parse_page(query: MemberQuery, body: &[u8]) -> Result<MembersPage, String> {
    let raw: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    // While Discord builds the search index it answers without `members`: not an empty server.
    if raw.get("members").is_none() {
        return Err("Discord is still preparing the member list. Try again in a moment.".into());
    }
    let wire: PageWire = serde_json::from_value(raw).map_err(|e| e.to_string())?;
    let full = wire.members.len() >= PAGE_SIZE;
    let rows: Vec<MemberHit> = wire
        .members
        .into_iter()
        .filter_map(|v| {
            let mut w: HitWire = serde_json::from_value(v.clone()).ok()?;
            w.extra = v.get("member").and_then(Value::as_object).cloned().unwrap_or_default();
            MemberHit::from_wire(w)
        })
        .collect();
    Ok(MembersPage { query, rows, total: wire.total_result_count, more: full })
}

impl ApiClient {
    /// `POST /guilds/{g}/members-search`: one page of the search.
    pub async fn search_members(&self, guild_id: Id, query: MemberQuery) -> Result<MembersPage, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "members-search"]);
        let resp = self.send_admin(Method::POST, url, Some(query.body()), &[]).await?;
        let bytes = resp.bytes().await.map_err(net_err)?;
        parse_page(query, &bytes).map_err(ApiError::Decode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_without_members_is_an_error_not_an_empty_server() {
        assert!(parse_page(MemberQuery::default(), br#"{"code":110000,"retry_after":5}"#).is_err());
        assert!(parse_page(MemberQuery::default(), br#"{"members":[],"total_result_count":0}"#).is_ok());
    }

    const WIRE: &str = r#"{"guild_id":"1","members":[
        {"member":{"user":{"id":"7","username":"ana","global_name":"Ana"},"roles":["5"],"joined_at":"2026-11-01T10:00:00+00:00",
          "premium_since":"2026-11-02T10:00:00+00:00","communication_disabled_until":"2999-01-01T00:00:00+00:00","flags":128,
          "unusual_dm_activity_until":"2999-01-01T00:00:00+00:00"},
         "source_invite_code":"abc","join_source_type":5,"inviter_id":"9"},
        {"member":{"user":{"id":"8","username":"ben"},"joined_at":"2026-10-01T10:00:00+00:00"},"join_source_type":0,"source_invite_code":null},
        {"member":{"roles":[]}}],
        "page_result_count":3,"total_result_count":40}"#;

    #[test]
    fn rows_of_the_wire_parse_and_a_row_without_a_user_is_dropped() {
        let p = parse_page(MemberQuery::default(), WIRE.as_bytes()).unwrap();
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.total, Some(40));
        let a = &p.rows[0];
        assert_eq!((a.user_id, a.join_source, a.invite_code.as_deref(), a.inviter_id), (Id(7), Some(JoinSource::Invite), Some("abc"), Some(Id(9))));
        assert!(a.joined_at.is_some());
        assert_eq!(a.signals(chrono::Utc::now()), [Signal::UnusualDms, Signal::TimedOut, Signal::Quarantined]);
        let b = &p.rows[1];
        assert_eq!((b.join_source, b.invite_code.clone()), (None, None));
        assert!(b.signals(chrono::Utc::now()).is_empty());
        assert!(!p.more, "fewer rows than a page: the end");
    }

    #[test]
    fn a_bad_body_is_an_error_not_an_empty_list() {
        assert!(parse_page(MemberQuery::default(), b"<html>").is_err());
        assert!(parse_page(MemberQuery::default(), b"{}").is_err(), "no members key: the index is not ready");
    }

    #[test]
    fn the_body_carries_sort_filters_and_the_cursor() {
        let q = MemberQuery {
            text: " ana ".into(),
            sort: MemberSort::AccountOldest,
            roles: vec![Id(5), Id(6)],
            join: Some(JoinSource::VanityLink),
            signals: vec![Signal::TimedOut],
            after: Some(Cursor { joined_at: Some("t".into()), user_id: Id(7) }),
        };
        let b = q.body();
        assert_eq!(b["sort"], "USER_ID_ASC");
        assert_eq!(b["limit"], 25);
        assert_eq!(b["or_query"]["usernames"]["or_query"][0], "ana");
        assert_eq!(b["and_query"]["role_ids"]["and_query"], json!(["5", "6"]));
        assert_eq!(b["and_query"]["join_source_type"]["or_query"][0], 6);
        assert!(b["and_query"]["safety_signals"]["or_query"]["communication_disabled_until"]["range"]["gte"].is_string());
        assert_eq!(b["after"]["user_id"], "7");
        let id = MemberQuery { text: "123".into(), ..Default::default() }.body();
        assert_eq!(id["or_query"]["user_id"]["or_query"][0], "123");
        let plain = MemberQuery::default().body();
        assert!(plain.get("or_query").is_none() && plain.get("after").is_none());
        assert!(MemberQuery::default().is_plain());
    }

    #[test]
    fn a_next_page_continues_the_list_and_a_new_search_replaces_it() {
        let hit = |id: u64| MemberHit { user_id: Id(id), joined_at: Some(format!("t{id}")), ..Default::default() };
        let first = MembersPage { rows: vec![hit(1), hit(2)], more: true, ..Default::default() };
        assert_eq!(first.next_cursor(), Some(Cursor { joined_at: Some("t2".into()), user_id: Id(2) }));
        let next = MembersPage { query: MemberQuery { after: first.next_cursor(), ..Default::default() }, rows: vec![hit(2), hit(3)], ..Default::default() };
        let merged = MembersPage::merge(Some(&first), next);
        assert_eq!(merged.rows.iter().map(|r| r.user_id.0).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(merged.next_cursor(), None);
        let other = MembersPage { query: MemberQuery { text: "x".into(), ..Default::default() }, rows: vec![hit(9)], ..Default::default() };
        assert_eq!(MembersPage::merge(Some(&merged), other).rows.len(), 1);
    }

    #[test]
    fn join_codes_map_both_ways() {
        for s in JoinSource::ALL {
            assert_eq!(JoinSource::from_wire(s.wire()), Some(s));
        }
        assert_eq!(JoinSource::from_wire(0), None);
        assert_eq!(JoinSource::from_wire(4), None);
    }
}
