//! Server settings > Applications: the join requests of a server that reviews new members. Each
//! card shows who applied, when, and the answers to the server's questions; Approve and Decline
//! (with an optional reason the applicant sees) answer that one application, one request per
//! click. The list is `GET /guilds/{g}/requests` (`AccountState::extras`), asked again after each
//! answer. Kick Members.

use super::*;
use crate::api::guild_admin::requests::{Application, FormAnswer, JoinFilter, MAX_REASON_CHARS, Person, reason_problem};
use crate::api::guild_admin::{Extra, ExtraKind};

/// The page's own state: which applications it lists and the decline reason being typed.
#[derive(Debug, Default)]
pub(in crate::ui::server_settings) struct State {
    filter: JoinFilter,
    /// The application being declined and the reason typed so far.
    declining: Option<(Id, String)>,
    /// The list as it stood when an answer landed, kept on show with its buttons off until the
    /// re-read arrives (a second click would send a second PATCH).
    stale: Option<Vec<Application>>,
}

/// Takes the shown list of `filter` out of the extras: the page keeps it dimmed until the new one lands.
fn take_stale(extras: &mut crate::api::guild_admin::ServerExtras, filter: JoinFilter) -> Option<Vec<Application>> {
    match extras.join_requests.take() {
        Some((f, Ok(list))) if f == filter => Some(list),
        _ => None,
    }
}

const AVATAR_PX: u32 = 64;

/// May I review applications?
pub(in crate::ui::server_settings) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if state.guild_permissions(guild_id) & perm::KICK_MEMBERS != 0 { Ok(()) } else { Err("You need the Kick Members permission.") }
}

/// Texture keys of the open list (dropped when the page closes).
pub(in crate::ui::server_settings) fn avatar_urls(list: &[Application]) -> Vec<String> {
    list.iter().filter_map(|a| a.user.as_ref()).map(|p| cdn::avatar_url(&p.user(), AVATAR_PX, false)).collect()
}

/// Asks for the list of the page's filter; offline there is no backend, so a sample takes its place.
pub(in crate::ui::server_settings) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let filter = cx.view.server_settings_ui.applications.filter;
    if crate::config::offline_mode() {
        cx.state.account.extras.apply(guild_id, ExtraKind::JoinRequests(filter), Ok(Extra::JoinRequests(filter, demo(filter))));
        return;
    }
    // After an answer the shown list stays until the new one lands (no jump to "Loading…").
    let shown = matches!(&cx.state.account.extras, x if x.guild_id == guild_id && matches!(&x.join_requests, Some((f, Ok(_))) if *f == filter));
    if !shown {
        cx.state.account.extras.start(guild_id, ExtraKind::JoinRequests(filter));
    }
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::JoinRequests(filter) }));
}

/// Offline sample: two waiting applications, one approved, one declined.
fn demo(filter: JoinFilter) -> Vec<Application> {
    let answers = |why: &str| {
        vec![
            FormAnswer { field_type: "TERMS".into(), label: "Read and agree to the server rules".into(), response: serde_json::json!(true), ..FormAnswer::default() },
            FormAnswer { field_type: "PARAGRAPH".into(), label: "Why do you want to join?".into(), response: serde_json::json!(why), ..FormAnswer::default() },
        ]
    };
    let person = |id: u64, name: &str| Some(Person { id: Id(id), username: name.to_lowercase(), global_name: Some(name.to_owned()), avatar: None });
    let app = |id: u64, status: &str, who: (u64, &str), why: &str| Application {
        id: Id(id),
        created_at: Some("2026-11-20T10:15:00+00:00".into()),
        application_status: status.into(),
        user_id: Id(who.0),
        user: person(who.0, who.1),
        form_responses: answers(why),
        ..Application::default()
    };
    match filter {
        JoinFilter::Pending => vec![
            app(1_480_000_000_000_000_001, "SUBMITTED", (301, "Mira"), "I write Rust at work and want to learn how others test their async code."),
            app(1_481_000_000_000_000_002, "SUBMITTED", (302, "Tomas"), "A friend sent me the link."),
        ],
        JoinFilter::Approved => {
            let mut a = app(1_470_000_000_000_000_003, "APPROVED", (303, "Lena"), "Looking for people to review my crate.");
            (a.reviewed_at, a.actioned_by_user) = (Some("2026-11-21T08:00:00+00:00".into()), person(7, "Ana"));
            vec![a]
        }
        JoinFilter::Declined => {
            let mut a = app(1_460_000_000_000_000_004, "REJECTED", (304, "Kim"), "free nitro");
            (a.reviewed_at, a.actioned_by_user, a.rejection_reason) = (Some("2026-11-19T19:30:00+00:00".into()), person(7, "Ana"), Some("This server is not for giveaways.".into()));
            vec![a]
        }
    }
}

pub(in crate::ui::server_settings) fn applications(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        let filter = cx.view.server_settings_ui.applications.filter;
        cx.view.server_settings_ui.applications.declining = None;
        cx.view.server_settings_ui.applications.stale = take_stale(&mut cx.state.account.extras, filter);
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let check = allowed(state, guild_id);
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let busy = matches!(status, Some(OpState::Pending));
    let images = &mut *cx.images;
    let s = &mut cx.view.server_settings_ui;
    let filter = s.applications.filter;
    // An answer for another filter (the control just changed) is not this list yet.
    let list = match &state.account.extras {
        x if x.guild_id == guild_id => x.join_requests.as_ref().filter(|(f, _)| *f == filter).map(|(_, l)| l),
        _ => None,
    };
    // The re-read after an answer is still on its way: the old list shows, answers off.
    let stale = if list.is_none() { s.applications.stale.take() } else { s.applications.stale = None; None };
    let busy = busy || stale.is_some();
    let list = match (list, &stale) {
        (Some(r), _) => Some(r.as_ref()),
        (None, Some(l)) => Some(Ok(l)),
        (None, None) => None,
    };
    let (mut acts, mut retry, mut changed) = (Vec::new(), false, false);
    page_title(ui, theme, "Applications");
    hint(ui, theme, "When a server asks new members to apply, their answers wait here until a moderator approves or declines them.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    ui.add_space(8.0);
    let mut pick = filter;
    ui.allocate_ui(vec2(ui.available_width().min(420.0), 36.0), |ui| {
        crate::ui::login::segmented(ui, theme, &mut pick, &[(JoinFilter::Pending, "Pending"), (JoinFilter::Approved, "Approved"), (JoinFilter::Declined, "Declined")]);
    });
    if pick != filter {
        s.applications.filter = pick;
        s.applications.declining = None;
        s.applications.stale = None;
        changed = true;
    }
    if let Some(OpState::Failed(e)) = &status {
        error_text(ui, theme, e);
    }
    match list {
        None => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        Some(Err(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Ok(list)) => {
            section_count(ui, theme, filter_title(filter), list.len());
            ui.add_space(4.0);
            if list.is_empty() {
                empty(ui, &pal, filter_empty(filter));
            }
            for a in list {
                card(ui, &pal, a, filter, guild_id, (busy, check.is_ok()), images, &mut s.applications, &mut acts);
            }
        }
    }
    // Not yet in: keep it for the next pass.
    if list.is_some_and(|l| l.is_ok()) && stale.is_some() {
        cx.view.server_settings_ui.applications.stale = stale;
    }
    apply(cx, guild_id, acts);
    if retry || changed {
        fetch(cx, guild_id);
    }
}

fn filter_title(f: JoinFilter) -> &'static str {
    match f {
        JoinFilter::Pending => "Waiting for review",
        JoinFilter::Approved => "Approved",
        JoinFilter::Declined => "Declined",
    }
}

fn filter_empty(f: JoinFilter) -> &'static str {
    match f {
        JoinFilter::Pending => "No applications are waiting.",
        JoinFilter::Approved => "No applications were approved yet.",
        JoinFilter::Declined => "No applications were declined.",
    }
}

/// "Approved by Ana on 21.11.2026", "Declined by Ana on 19.11.2026: reason".
fn outcome(a: &Application, filter: JoinFilter) -> String {
    let verb = if filter == JoinFilter::Approved { "Approved" } else { "Declined" };
    let mut line = verb.to_owned();
    if let Some(n) = a.actioned_by_user.as_ref().map(Person::name) {
        line += &format!(" by {n}");
    }
    if let Some(d) = a.answered_on().filter(|d| !d.is_empty()) {
        line += &format!(" on {d}");
    }
    match a.rejection_reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(why) if filter == JoinFilter::Declined => format!("{line}: {why}"),
        _ => line,
    }
}

/// One application: the person, the date, the answers, and the buttons while it waits.
/// `(busy, can)`: an answer is on its way / I may answer.
#[allow(clippy::too_many_arguments, reason = "one card of the page, drawn with the page's own pieces")]
fn card(ui: &mut egui::Ui, pal: &Pal, a: &Application, filter: JoinFilter, guild_id: Id, (busy, can): (bool, bool), images: &mut crate::ui::images::ImageCache, st: &mut State, acts: &mut Vec<Act>) {
    let name = a.name();
    let user = a.user.as_ref().map(Person::user).unwrap_or_else(|| crate::model::User { id: a.user_id, ..Default::default() });
    egui::Sides::new().height(52.0).shrink_left().show(
        ui,
        |ui| {
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            crate::ui::sidebar::user_avatar_at(ui, images, &cdn::avatar_url(&user, AVATAR_PX, false), icon, false, 1.0, (a.user_id, &name));
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), egui::Layout::top_down(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(RichText::new(&name).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                let mut sub = format!("Applied on {}", a.sent_on());
                if !user.username.is_empty() {
                    sub = format!("@{} · {sub}", user.username);
                }
                ui.add(egui::Label::new(RichText::new(sub).size(pal.meta()).color(pal.muted)).truncate());
            });
        },
        |ui| {
            if filter != JoinFilter::Pending {
                return;
            }
            let declining = st.declining.as_ref().is_some_and(|d| d.0 == a.id);
            let ok = can && !busy;
            if button(ui, pal, Btn::Secondary, "Decline", ok && !declining).clicked() {
                st.declining = Some((a.id, String::new()));
            }
            let mut approve = button(ui, pal, Btn::Primary, "Approve", ok);
            if !can {
                approve = approve.on_disabled_hover_text("You need the Kick Members permission.");
            }
            if approve.clicked() {
                acts.push(Act::Save(AccountCommand::ActionJoinRequest { guild_id, request_id: a.id, approve: true, reason: None }));
            }
        },
    );
    // The answers, question over answer.
    ui.indent(("rc_application", a.id.0), |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for f in &a.form_responses {
            let text = f.text();
            ui.add(egui::Label::new(RichText::new(&f.label).size(pal.meta()).color(pal.muted)).wrap());
            let (shown, color) = if text.is_empty() { ("No answer", pal.muted) } else { (text.as_str(), pal.text) };
            ui.add(egui::Label::new(RichText::new(shown).color(color)).wrap());
            ui.add_space(6.0);
        }
        if filter != JoinFilter::Pending {
            ui.add(egui::Label::new(RichText::new(outcome(a, filter)).size(pal.meta()).color(pal.muted)).wrap());
        }
    });
    if let Some((_, reason)) = st.declining.as_mut().filter(|d| d.0 == a.id) {
        let problem = reason_problem(reason);
        ui.add_space(4.0);
        ui.add(TextEdit::multiline(reason).desired_rows(2).char_limit(MAX_REASON_CHARS + 40).hint_text("Reason (optional, the applicant sees it)").desired_width(f32::INFINITY));
        if let Some(why) = &problem {
            ui.add(egui::Label::new(RichText::new(why).size(pal.meta()).color(pal.danger)).wrap());
        }
        let (mut go, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            go = button(ui, pal, Btn::Danger, "Decline application", problem.is_none() && !busy && can).clicked();
            cancel = button(ui, pal, Btn::Ghost, "Cancel", !busy).clicked();
        });
        if go {
            let reason = Some(reason.trim().to_owned()).filter(|r| !r.is_empty());
            acts.push(Act::Save(AccountCommand::ActionJoinRequest { guild_id, request_id: a.id, approve: false, reason }));
        }
        if cancel {
            st.declining = None;
        }
    }
    ui.add_space(6.0);
    hairline(ui, pal);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_members_who_can_kick_may_review() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }

    #[test]
    fn each_filter_has_its_own_sample_and_the_outcome_names_who_and_why() {
        let (p, a, d) = (demo(JoinFilter::Pending), demo(JoinFilter::Approved), demo(JoinFilter::Declined));
        assert_eq!((p.len(), a.len(), d.len()), (2, 1, 1));
        assert!(outcome(&a[0], JoinFilter::Approved).starts_with("Approved by Ana on "), "{}", outcome(&a[0], JoinFilter::Approved));
        assert!(outcome(&d[0], JoinFilter::Declined).ends_with(": This server is not for giveaways."));
        assert!(!outcome(&a[0], JoinFilter::Approved).contains(':'), "a reason belongs to a decline");
    }

    #[test]
    fn the_list_on_show_is_kept_for_its_own_filter_until_the_re_read_lands() {
        let mut x = crate::api::guild_admin::ServerExtras::default();
        x.apply(Id(1), ExtraKind::JoinRequests(JoinFilter::Pending), Ok(Extra::JoinRequests(JoinFilter::Pending, demo(JoinFilter::Pending))));
        let stale = take_stale(&mut x, JoinFilter::Pending);
        assert_eq!(stale.map(|l| l.len()), Some(2));
        assert!(x.join_requests.is_none(), "the page waits for the new list");
        x.apply(Id(1), ExtraKind::JoinRequests(JoinFilter::Approved), Ok(Extra::JoinRequests(JoinFilter::Approved, demo(JoinFilter::Approved))));
        assert!(take_stale(&mut x, JoinFilter::Pending).is_none(), "another filter's list isn't this one's");
        x.apply(Id(1), ExtraKind::JoinRequests(JoinFilter::Pending), Err("x".into()));
        assert!(take_stale(&mut x, JoinFilter::Pending).is_none(), "an error is not a list to keep");
    }

    #[test]
    fn the_avatar_textures_are_the_listed_people() {
        assert_eq!(avatar_urls(&demo(JoinFilter::Pending)).len(), 2);
    }
}
