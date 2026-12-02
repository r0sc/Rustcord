//! Server settings > Members, the part that asks Discord: the search box, the sort, the role,
//! join-method and safety-signal filters, and the rows' join facts. The page asks when it opens
//! and once the user has stopped changing the search for `DEBOUNCE` seconds; never on a timer,
//! and "Load more" is one request per click. While no answer is there (or Discord refuses) the
//! page shows the gateway's member list as before.

use super::*;
use crate::api::guild_admin::members::{Cursor, JoinSource, MAX_ROLES, MemberHit, MemberQuery, MemberSort, MembersPage, Signal};
use crate::api::guild_admin::{Extra, ExtraKind};

/// A dropdown over (value, label) presets.
fn pick(ui: &mut egui::Ui, salt: &str, value: &mut u32, options: &[(u32, &str)]) -> bool {
    let shown = options.iter().find(|o| o.0 == *value).map_or("", |o| o.1);
    let mut changed = false;
    egui::ComboBox::from_id_salt(salt).selected_text(shown).width(200.0).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
        for (v, label) in options {
            changed |= ui.selectable_value(value, *v, *label).changed();
        }
    });
    changed
}

/// Seconds the query must rest before it goes out.
const DEBOUNCE: f64 = 0.4;

/// The toolbar's state, kept in egui memory per guild (the page's own, nothing global).
#[derive(Clone, Default)]
pub(super) struct Memo {
    /// What the controls show now.
    pub query: MemberQuery,
    /// The search last sent (first page), and whether an answer is still due.
    sent: Option<MemberQuery>,
    waiting: bool,
    /// When the controls last changed (egui time), until it was sent.
    edited: Option<f64>,
    /// The egui pass of the last frame drawn, to tell a reopened page from a redraw (the app only
    /// redraws on events, so a pause is no sign the page was closed).
    last_pass: Option<u64>,
    /// The rows shown when the last Load more was asked and where it started: if it fails, they
    /// stay on show (the failed answer replaces Discord's page in the account state) and Try again
    /// asks the same page again.
    kept: Option<std::sync::Arc<MembersPage>>,
    more_from: Option<Cursor>,
}

fn id(guild_id: Id) -> egui::Id {
    egui::Id::unique(("members-search", guild_id.0))
}

pub(super) fn memo(ctx: &egui::Context, guild_id: Id) -> Memo {
    ctx.data(|d| d.get_temp::<Memo>(id(guild_id))).unwrap_or_default()
}

pub(super) fn store(ctx: &egui::Context, guild_id: Id, m: Memo) {
    ctx.data_mut(|d| d.insert_temp(id(guild_id), m));
}

/// The rows to show: the answer for the controls' search, or the last answer while the new one is
/// on its way. None = no answer to show (fall back to the member list).
pub(super) fn page(state: &AppState, guild_id: Id) -> Option<&MembersPage> {
    let x = &state.account.extras;
    (x.guild_id == guild_id).then_some(())?;
    x.members.as_ref()?.as_ref().ok()
}

pub(super) fn error(state: &AppState, guild_id: Id) -> Option<&str> {
    let x = &state.account.extras;
    (x.guild_id == guild_id).then_some(())?;
    x.members.as_ref()?.as_ref().err().map(String::as_str)
}

/// True when this pass follows the last one this page drew in (every pass or the next one), false
/// on the first draw or after other screens drew in between: the page was closed meanwhile.
fn opened_again(last: Option<u64>, pass: u64) -> bool {
    last.is_some_and(|l| pass <= l + 1)
}

/// Asks for `query` (offline there is no backend: the sample answers).
fn ask(cx: &mut UiCx<'_>, guild_id: Id, query: MemberQuery) {
    cx.state.account.extras.members_want = Some(query.first_page());
    if crate::config::offline_mode() {
        let page = demo_page(&query);
        cx.state.account.extras.apply(guild_id, ExtraKind::Members, Ok(Extra::Members(page)));
        return;
    }
    cx.cmd.send(Command::Account(AccountCommand::SearchMembers { guild_id, query }));
}

/// Sends the search when the page opens and, after the controls rest, when they changed. Returns
/// the memo to keep. Drawing `ui` after this sees the freshest state.
pub(super) fn drive(ui: &egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, mut m: Memo) -> Memo {
    let now = ui.input(|i| i.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let reopened = !opened_again(m.last_pass, pass);
    m.last_pass = Some(pass);
    if reopened {
        m.sent = None;
        m.edited = None;
        m.waiting = false;
        (m.kept, m.more_from) = (None, None);
        cx.state.account.extras.start(guild_id, ExtraKind::Members);
    }
    if let Some(t) = m.edited {
        let left = DEBOUNCE - (now - t);
        if left > 0.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        } else {
            m.edited = None;
        }
    }
    if m.edited.is_none() && m.sent.as_ref() != Some(&m.query) {
        m.sent = Some(m.query.clone());
        m.waiting = true;
        ask(cx, guild_id, m.query.clone());
    }
    // An answer for the search just sent ends the wait.
    let answered = page(cx.state, guild_id).is_some_and(|p| Some(&p.query.first_page()) == m.sent.as_ref()) || error(cx.state, guild_id).is_some();
    if m.waiting && answered {
        m.waiting = false;
    }
    // The page after the kept rows arrived: they are part of Discord's answer again.
    if let (Some(p), Some(k)) = (page(cx.state, guild_id), &m.kept)
        && p.rows.len() > k.rows.len()
    {
        (m.kept, m.more_from) = (None, None);
    }
    m
}

/// The rows to draw and whether they are the kept ones: Discord's answer, or, while a Load more
/// has failed or is on its way again, the rows shown before it.
pub(super) fn rows<'a>(answer: Option<&'a MembersPage>, kept: Option<&'a MembersPage>, failed: bool, waiting: bool) -> (Option<&'a MembersPage>, bool) {
    match (answer, kept) {
        (None, Some(k)) if failed || waiting => (Some(k), true),
        (a, _) => (a, false),
    }
}

impl Memo {
    /// The controls changed at `now` (egui time): the search goes out once they rest.
    pub fn touch(&mut self, now: f64) {
        self.edited = Some(now);
        (self.kept, self.more_from) = (None, None);
    }

    /// The rows kept from before a failed Load more.
    pub fn kept(&self) -> Option<std::sync::Arc<MembersPage>> {
        self.kept.clone()
    }

    /// One more page after the rows so far.
    pub fn more(&mut self, cx: &mut UiCx<'_>, guild_id: Id, cursor: Cursor) {
        self.kept = page(cx.state, guild_id).map(|p| std::sync::Arc::new(p.clone()));
        self.more_from = Some(cursor.clone());
        self.waiting = true;
        ask(cx, guild_id, MemberQuery { after: Some(cursor), ..self.query.clone() });
    }

    /// Asks the failed page again (a click on Try again below the kept rows): one request.
    pub fn retry_more(&mut self, cx: &mut UiCx<'_>, guild_id: Id) {
        let Some(cursor) = self.more_from.clone() else { return };
        // Clears the error; the kept rows are on show until the answer lands.
        cx.state.account.extras.start(guild_id, ExtraKind::Members);
        self.waiting = true;
        ask(cx, guild_id, MemberQuery { after: Some(cursor), ..self.query.clone() });
    }

    /// Ask the first page again (after an error).
    pub fn retry(&mut self) {
        self.sent = None;
        self.edited = None;
        (self.kept, self.more_from) = (None, None);
    }

    pub fn waiting(&self) -> bool {
        self.waiting || self.edited.is_some()
    }
}

/// The controls under the search box. True when something changed.
pub(super) fn toolbar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, m: &mut Memo) -> bool {
    let pal = Pal::new(cx.theme);
    let before = m.query.clone();
    let now = ui.input(|i| i.time);
    ui.add_space(8.0);
    let roles: Vec<(Id, String, u32)> = (cx.state.guild(guild_id))
        .map(|g| sorted_roles(&g.roles).into_iter().filter(|r| r.id != guild_id).map(|r| (r.id, r.name.clone(), r.color)).collect())
        .unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        // A button that does not fit goes to the next line whole, never letter by letter.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let mut sort = MemberSort::ALL.iter().position(|s| *s == m.query.sort).unwrap_or(0) as u32;
        let options: Vec<(u32, &str)> = MemberSort::ALL.iter().enumerate().map(|(i, s)| (i as u32, s.label())).collect();
        if pick(ui, "members-sort", &mut sort, &options) {
            m.query.sort = MemberSort::ALL[sort as usize];
        }
        let mut join = m.query.join.and_then(|j| JoinSource::ALL.iter().position(|s| *s == j)).map_or(0, |i| i as u32 + 1);
        let mut options: Vec<(u32, &str)> = vec![(0, "Any way of joining")];
        options.extend(JoinSource::ALL.iter().enumerate().map(|(i, s)| (i as u32 + 1, s.label())));
        if pick(ui, "members-join", &mut join, &options) {
            m.query.join = join.checked_sub(1).map(|i| JoinSource::ALL[i as usize]);
        }
        let label = if m.query.roles.is_empty() { "Roles".to_owned() } else { format!("Roles: {}", m.query.roles.len()) };
        let roles_btn = button(ui, &pal, Btn::Secondary, &label, !roles.is_empty()).on_hover_text("Show members who hold all the roles you tick");
        egui::Popup::menu(&roles_btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            menu_setup(ui);
            for (rid, name, color) in &roles {
                let has = m.query.roles.contains(rid);
                let c = if *color == 0 { pal.text } else { crate::theme::readable_on(rgb(*color), pal.tk.raised) };
                // At the limit only the ticked ones can be untouched.
                if menu_item(ui, name, MenuIcon::Check(has), c) {
                    if has {
                        m.query.roles.retain(|r| r != rid);
                    } else if m.query.roles.len() < MAX_ROLES {
                        m.query.roles.push(*rid);
                    }
                }
            }
        });
        let label = if m.query.signals.is_empty() { "Safety signals".to_owned() } else { format!("Safety signals: {}", m.query.signals.len()) };
        let sig_btn = button(ui, &pal, Btn::Secondary, &label, true).on_hover_text("Show members with any of the signals you tick");
        egui::Popup::menu(&sig_btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            menu_setup(ui);
            for s in Signal::ALL {
                let has = m.query.signals.contains(&s);
                if menu_item(ui, s.label(), MenuIcon::Check(has), pal.text) {
                    if has {
                        m.query.signals.retain(|x| *x != s);
                    } else {
                        m.query.signals.push(s);
                    }
                }
            }
        });
        let filtered = !m.query.roles.is_empty() || m.query.join.is_some() || !m.query.signals.is_empty();
        if filtered && button(ui, &pal, Btn::Ghost, "Clear filters", true).clicked() {
            (m.query.roles, m.query.join, m.query.signals) = (Vec::new(), None, Vec::new());
        }
    });
    let changed = m.query != before;
    if changed {
        m.edited = Some(now);
    }
    changed
}

/// "Joined 12.11.2026 via invite abc from Ana" for a searched row; empty when Discord said nothing.
pub(super) fn join_line(state: &AppState, hit: &MemberHit, hide_codes: bool) -> String {
    let when = hit.joined_at.as_deref().map(crate::ui::format_timestamp).filter(|w| !w.is_empty());
    let from = hit.inviter_id.map(|i| state.users.get(&i).map_or_else(|| i.to_string(), |u| u.display_name().to_owned()));
    let via = hit.join_source.map(|s| match (s, hit.invite_code.as_deref()) {
        (JoinSource::Invite, Some(code)) => {
            let code = if hide_codes { "•".repeat(code.chars().count().min(10)) } else { code.to_owned() };
            format!("Invite {code}")
        }
        (s, _) => s.label().to_owned(),
    });
    let mut s = String::new();
    if let Some(w) = when {
        s = format!("Joined {w}");
    }
    if let Some(v) = via {
        s += &format!("{}{v}", if s.is_empty() { "" } else { " · " });
    }
    if let (false, Some(f)) = (s.is_empty(), from) {
        s += &format!(" from {f}");
    }
    s
}

// ----- offline sample ----------------------------------------------------------------------

/// Offline sample: six people with different join facts and signals, filtered and sorted the way
/// the query says (so the controls can be tried without Discord).
fn demo_page(q: &MemberQuery) -> MembersPage {
    use crate::model::{Member, User};
    let now = chrono::Utc::now();
    let day = |d: i64| (now - chrono::Duration::days(d)).to_rfc3339();
    let hit = |uid: u64, name: &str, joined: i64, src: Option<JoinSource>, code: Option<&str>, f: &dyn Fn(&mut MemberHit)| {
        let mut h = MemberHit {
            user_id: Id(uid),
            joined_at: Some(day(joined)),
            join_source: src,
            invite_code: code.map(Into::into),
            member: Member { user: Some(User { id: Id(uid), username: name.to_lowercase(), global_name: Some(name.into()), ..Default::default() }), ..Default::default() },
            ..Default::default()
        };
        f(&mut h);
        h
    };
    let timed = |h: &mut MemberHit| h.member.communication_disabled_until = Some((chrono::Utc::now() + chrono::Duration::hours(6)).to_rfc3339());
    let dms = |h: &mut MemberHit| h.unusual_dms_until = Some((chrono::Utc::now() + chrono::Duration::days(2)).to_rfc3339());
    let held = |h: &mut MemberHit| h.member.flags = 1 << 7;
    let mut rows = vec![
        hit(1_100_000_000_000_000_001, "Mira", 3, Some(JoinSource::Invite), Some("k3Zp9x"), &|_| {}),
        hit(1_200_000_000_000_000_002, "Tomas", 9, Some(JoinSource::VanityLink), None, &dms),
        hit(1_300_000_000_000_000_003, "Lena", 40, Some(JoinSource::Discovery), None, &|_| {}),
        hit(1_400_000_000_000_000_004, "Kim", 1, Some(JoinSource::Invite), Some("k3Zp9x"), &|h| {
            timed(h);
            dms(h);
        }),
        hit(1_500_000_000_000_000_005, "Basil", 120, Some(JoinSource::Bot), None, &|_| {}),
        hit(1_600_000_000_000_000_006, "Free_nitro_4u", 0, Some(JoinSource::Invite), Some("q8Lm2a"), &held),
    ];
    let text = q.text.trim().to_lowercase();
    rows.retain(|r| {
        let u = r.member.user.as_ref();
        let name_ok = text.is_empty() || u.is_some_and(|u| u.username.contains(&text) || u.display_name().to_lowercase().contains(&text)) || r.user_id.to_string() == text;
        let sig = r.signals(now);
        name_ok && q.join.is_none_or(|j| r.join_source == Some(j)) && (q.signals.is_empty() || q.signals.iter().any(|s| sig.contains(s)))
    });
    match q.sort {
        MemberSort::SinceNewest => rows.sort_by(|a, b| b.joined_at.cmp(&a.joined_at)),
        MemberSort::SinceOldest => rows.sort_by(|a, b| a.joined_at.cmp(&b.joined_at)),
        MemberSort::AccountNewest => rows.sort_by_key(|r| std::cmp::Reverse(r.user_id)),
        MemberSort::AccountOldest => rows.sort_by_key(|r| r.user_id),
    }
    let total = rows.len() as u64;
    MembersPage { query: q.clone(), rows, total: Some(total), more: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_load_more_keeps_the_rows_shown_before_it() {
        let kept = demo_page(&MemberQuery::default());
        let fresh = MembersPage { rows: kept.rows[..2].to_vec(), ..MembersPage::default() };
        // Discord's answer wins while there is one.
        assert_eq!(rows(Some(&fresh), Some(&kept), false, false), (Some(&fresh), false));
        // The error replaced the page: the kept rows stay, whether it failed or is asked again.
        assert_eq!(rows(None, Some(&kept), true, false), (Some(&kept), true));
        assert_eq!(rows(None, Some(&kept), false, true), (Some(&kept), true));
        // Nothing kept (a first page failed) or nothing going on: the old rules.
        assert_eq!(rows(None, None, true, false), (None, false));
        assert_eq!(rows(None, Some(&kept), false, false), (None, false));
    }

    #[test]
    fn changing_the_controls_forgets_the_kept_rows() {
        let mut m = Memo { kept: Some(std::sync::Arc::new(demo_page(&MemberQuery::default()))), ..Memo::default() };
        m.touch(1.0);
        assert!(m.kept().is_none() && m.more_from.is_none());
    }

    #[test]
    fn the_sample_follows_the_controls() {
        let all = demo_page(&MemberQuery::default());
        assert_eq!(all.rows.len(), 6);
        assert_eq!(all.rows[0].user_id, Id(1_600_000_000_000_000_006), "newest member first");
        let sig = demo_page(&MemberQuery { signals: vec![Signal::TimedOut], ..Default::default() });
        assert_eq!(sig.rows.len(), 1);
        let join = demo_page(&MemberQuery { join: Some(JoinSource::Invite), sort: MemberSort::SinceOldest, ..Default::default() });
        assert_eq!(join.rows.iter().map(|r| r.user_id.0 / 100_000_000_000_000_000).collect::<Vec<_>>(), [11, 14, 16]);
        assert_eq!(demo_page(&MemberQuery { text: "ZZZ".into(), ..Default::default() }).rows.len(), 0);
    }

    #[test]
    fn only_a_gap_in_the_passes_reopens_the_page() {
        assert!(!opened_again(None, 5), "first draw");
        assert!(opened_again(Some(5), 6), "next pass");
        assert!(opened_again(Some(5), 5), "same pass again");
        assert!(!opened_again(Some(5), 40), "other screens drew in between");
    }

    #[test]
    fn the_join_line_names_when_how_and_who() {
        let s = AppState::default();
        let mut h = MemberHit { joined_at: Some("2026-11-12T10:00:00+00:00".into()), join_source: Some(JoinSource::Invite), invite_code: Some("abc".into()), ..Default::default() };
        let l = join_line(&s, &h, false);
        assert!(l.starts_with("Joined ") && l.ends_with(" · Invite abc"), "{l}");
        assert!(join_line(&s, &h, true).ends_with(" · Invite •••"));
        h.joined_at = None;
        assert_eq!(join_line(&s, &h, false), "Invite abc");
        h.join_source = None;
        assert_eq!(join_line(&s, &h, false), "");
    }
}
