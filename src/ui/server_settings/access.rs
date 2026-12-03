//! Server settings > Access: how people join (Invite only or Apply to join), the rules new
//! members agree to and, for Apply to join, the questions applicants answer. The form and the
//! server profile's `visibility` (1 public, 2 invite only, 3 apply to join; the mode) are read
//! when the page opens (`VerificationGet`, `ProfileGet`); the edits are a draft that the page's
//! Save sends (`VerificationSave`, Manage Server): the form only when the rules or questions
//! were edited, the mode as its own field only when it changed. Moderators answer the
//! applications on the Applications page. Discoverable is listed but off here: the Discovery page
//! lists a server. The wire format is unconfirmed (api/community/access.rs).

use super::*;
use crate::api::community::{MAX_CHOICES, MAX_QUESTIONS, MAX_RULES, MAX_TEXT, Question, QuestionKind, VerificationForm, parse_verification_form};
use crate::model::GuildProfile;
use crate::backend::{CommunityCommand, Fetch, ProfileSlot, Reply, VerificationSlot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    InviteOnly,
    Apply,
    /// Public in Discovery: shown, not offered here (the Discovery page lists the server).
    Public,
}

/// What the page edits.
#[derive(Debug, Clone, PartialEq)]
struct Edit {
    mode: Mode,
    rules: Vec<String>,
    questions: Vec<Question>,
}

#[derive(Debug, Default)]
pub(super) struct State {
    /// The edits (None = as saved).
    draft: Option<Edit>,
    slot: Option<VerificationSlot>,
    /// The server profile, for the mode (a failed read falls back to what the form says).
    profile: Option<ProfileSlot>,
    /// The save on its way.
    save: Option<Reply>,
}

/// May I edit how people join?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::VerificationGet { guild_id, slot: VerificationSlot::default() }.check(state)
}

fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// Offline sample: two rules and two questions.
fn demo() -> VerificationForm {
    let terms = serde_json::json!({ "field_type": "TERMS", "label": "Read and agree to the server rules", "values": ["Be kind to each other.", "No spam or self-promotion."], "required": true });
    let ask = serde_json::json!({ "field_type": "TEXT_INPUT", "label": "What do you build with Rust?", "placeholder": "A game, a CLI, a chat client", "required": true });
    let find = serde_json::json!({ "field_type": "MULTIPLE_CHOICE", "label": "How did you find us?", "choices": ["A friend", "Somewhere else"], "required": false });
    parse_verification_form(&serde_json::json!({ "version": "2026-11-01T12:00:00+00:00", "description": "A moderator reads every application.", "form_fields": [terms, ask, find] }))
}

/// Asks for the form; offline a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let (slot, profile) = (VerificationSlot::default(), ProfileSlot::default());
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo());
        *profile.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(GuildProfile { visibility: 3, ..GuildProfile::default() });
    } else {
        cx.cmd.send(Command::Community(CommunityCommand::VerificationGet { guild_id, slot: slot.clone() }));
        cx.cmd.send(Command::Community(CommunityCommand::ProfileGet { guild_id, slot: profile.clone() }));
    }
    let s = &mut cx.view.server_settings_ui.access;
    (s.slot, s.profile) = (Some(slot), Some(profile));
}

impl Edit {
    /// The page as saved. The mode is the server profile's `visibility`; when the profile could
    /// not be read it is Apply to join if the server says it reviews applications (its
    /// `MEMBER_VERIFICATION_MANUAL_APPROVAL` feature) or its form asks something.
    fn saved(form: &VerificationForm, reviews: bool, visibility: Option<u8>) -> Edit {
        let mode = match visibility {
            Some(1) => Mode::Public,
            Some(2) => Mode::InviteOnly,
            Some(3) => Mode::Apply,
            _ if reviews || form.has_questions() => Mode::Apply,
            _ => Mode::InviteOnly,
        };
        Edit { mode, rules: form.rules.clone(), questions: form.questions.clone() }
    }

    /// The form with these edits (what a save sends and what the offline sample becomes). The
    /// questions are only editable while applying; otherwise the saved ones stay.
    fn into_form(self, base: &VerificationForm) -> VerificationForm {
        let questions = if self.mode == Mode::Apply { self.questions } else { base.questions.clone() };
        base.with(self.rules, questions)
    }

    /// What a save sends against the page as saved: the form (only when the rules or questions
    /// changed) and the new `visibility` (only when the mode changed).
    fn plan(&self, base: &Edit) -> (bool, Option<u8>) {
        let visibility = match self.mode {
            Mode::Apply if self.mode != base.mode => Some(3),
            Mode::InviteOnly if self.mode != base.mode => Some(2),
            _ => None,
        };
        (self.form_edited(base), visibility)
    }

    /// Were the rules or the (editable) questions changed?
    fn form_edited(&self, base: &Edit) -> bool {
        self.rules != base.rules || (self.mode == Mode::Apply && self.questions != base.questions)
    }
}

/// Offline: a slot takes a value as if the server had answered.
fn put_ready<T>(slot: &Option<std::sync::Arc<std::sync::Mutex<Fetch<T>>>>, v: T) {
    if let Some(slot) = slot {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(v);
    }
}

/// `v[i]` one place up (-1) or down (+1).
fn shift<T>(v: &mut [T], i: usize, by: isize) {
    if let Some(j) = i.checked_add_signed(by).filter(|j| *j < v.len()) {
        v.swap(i, j);
    }
}

/// A line of text with the move and remove buttons after it; `Some(action)` when one was clicked.
fn text_row(ui: &mut egui::Ui, pal: &Pal, text: &mut String, hint_text: &str, (i, n): (usize, usize), can: bool) -> Option<Row> {
    let mut out = None;
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 3.0 * 28.0 - 4.0 * ui.spacing().item_spacing.x).clamp(120.0, 520.0);
        ui.add_enabled(can, TextEdit::singleline(text).hint_text(hint_text).char_limit(MAX_TEXT + 20).desired_width(w));
        ui.add_enabled_ui(can && i > 0, |ui| {
            if vector_button(ui, pal, Icon::ChevronUp, "Move up", 28.0, false, pal.text).clicked() {
                out = Some(Row::Up);
            }
        });
        ui.add_enabled_ui(can && i + 1 < n, |ui| {
            if vector_button(ui, pal, Icon::ChevronDown, "Move down", 28.0, false, pal.text).clicked() {
                out = Some(Row::Down);
            }
        });
        ui.add_enabled_ui(can, |ui| {
            if vector_button(ui, pal, Icon::Trash, "Remove", 28.0, false, pal.danger).clicked() {
                out = Some(Row::Remove);
            }
        });
    });
    out
}

#[derive(Clone, Copy)]
pub(super) enum Row {
    Up,
    Down,
    Remove,
}

/// Does the action on item `i` of a list.
pub(super) fn act<T>(v: &mut Vec<T>, i: usize, row: Row) {
    match row {
        Row::Up => shift(v, i, -1),
        Row::Down => shift(v, i, 1),
        Row::Remove => {
            v.remove(i);
        }
    }
}

/// One question: its kind, text, choices and whether it is required.
fn question_card(ui: &mut egui::Ui, pal: &Pal, q: &mut Question, (i, n): (usize, usize), can: bool) -> Option<Row> {
    let mut out = None;
    egui::Frame::new().stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(560.0));
        ui.horizontal(|ui| {
            ui.add_enabled_ui(can, |ui| {
                egui::ComboBox::from_id_salt(("rc_question_kind", i)).selected_text(q.kind.name()).width(160.0).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                    for k in [QuestionKind::Short, QuestionKind::Paragraph, QuestionKind::Choice] {
                        if ui.selectable_label(q.kind == k, k.name()).clicked() {
                            q.kind = k;
                            if k == QuestionKind::Choice && q.choices.is_empty() {
                                q.choices = vec![String::new(), String::new()];
                            }
                        }
                    }
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(can, |ui| {
                    if vector_button(ui, pal, Icon::Trash, "Remove question", 28.0, false, pal.danger).clicked() {
                        out = Some(Row::Remove);
                    }
                });
                ui.add_enabled_ui(can && i + 1 < n, |ui| {
                    if vector_button(ui, pal, Icon::ChevronDown, "Move question down", 28.0, false, pal.text).clicked() {
                        out = Some(Row::Down);
                    }
                });
                ui.add_enabled_ui(can && i > 0, |ui| {
                    if vector_button(ui, pal, Icon::ChevronUp, "Move question up", 28.0, false, pal.text).clicked() {
                        out = Some(Row::Up);
                    }
                });
            });
        });
        ui.add_space(6.0);
        ui.add_enabled(can, TextEdit::singleline(&mut q.label).hint_text("What do you want to ask?").char_limit(MAX_TEXT + 20).desired_width(f32::INFINITY));
        if q.kind == QuestionKind::Choice {
            ui.add_space(6.0);
            let n = q.choices.len();
            let mut change = None;
            for (c, text) in q.choices.iter_mut().enumerate() {
                if let Some(r) = text_row(ui, pal, text, "Choice", (c, n), can) {
                    change = Some((c, r));
                }
            }
            if let Some((c, r)) = change {
                act(&mut q.choices, c, r);
            }
            if button(ui, pal, Btn::Secondary, "Add choice", can && q.choices.len() < MAX_CHOICES).clicked() {
                q.choices.push(String::new());
            }
        }
        if let Some(v) = switch_row(ui, pal, "Required", "Applicants must answer before they can send the application.", q.required, can) {
            q.required = v;
        }
    });
    out
}

pub(super) fn access(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    // The answer of a save: the page's bar shows it.
    let answer = cx.view.server_settings_ui.access.save.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        cx.view.server_settings_ui.access.save = None;
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        cx.view.server_settings_ui.access.draft = None;
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let can = check.is_ok();
    let (reviews, community) = cx.state.guild(guild_id).map_or((false, false), |g| (g.features.iter().any(|f| f == "MEMBER_VERIFICATION_MANUAL_APPROVAL"), g.features.iter().any(|f| f == "COMMUNITY")));
    // Offline there is no server to say it is a Community: the sample may apply.
    let community = community || crate::config::offline_mode();
    let saved = cx.view.server_settings_ui.access.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let profile = cx.view.server_settings_ui.access.profile.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    // The page waits for the profile too, so the mode does not flip when it arrives.
    let saved = if matches!(profile, Some(Fetch::Loading)) { Some(Fetch::Loading) } else { saved };
    let visibility = match profile {
        Some(Fetch::Ready(p)) => Some(p.visibility).filter(|v| *v != 0),
        _ => None,
    };
    let s = &mut cx.view.server_settings_ui.access;
    let mut retry = false;
    let mut problem = None;
    let mut dirty = false;
    page_title(ui, theme, "Access");
    hint(ui, theme, "Choose how people join your server, what they agree to first and, if they apply, what they are asked.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    match &saved {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if can { "Loading…" } else { "How people join is only shown to members who can manage the server." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(form)) => {
            let base = Edit::saved(form, reviews, visibility);
            let mut cur = s.draft.clone().unwrap_or_else(|| base.clone());
            section(ui, theme, "Who can join");
            ui.add_space(4.0);
            if radio_row(ui, &pal, "Invite only", cur.mode == Mode::InviteOnly, can).clicked() {
                cur.mode = Mode::InviteOnly;
            }
            hint(ui, theme, "People need an invite link to get in.");
            if base.mode == Mode::Public && cur.mode != Mode::Public {
                hint(ui, theme, "Saving takes the server out of Discovery. The Discovery page lists it again.");
            }
            ui.add_space(8.0);
            let apply_ok = can && community;
            let r = radio_row(ui, &pal, "Apply to join", cur.mode == Mode::Apply, apply_ok);
            if r.clicked() {
                cur.mode = Mode::Apply;
            }
            hint(ui, theme, "People with an invite answer your questions, and a moderator approves or declines them on the Applications page.");
            if !community {
                hint(ui, theme, "Apply to join needs a Community server.");
            }
            ui.add_space(8.0);
            radio_row(ui, &pal, "Discoverable", cur.mode == Mode::Public, false).on_disabled_hover_text("Turn Discovery on in the Discovery page.");
            hint(ui, theme, "To list the server in Discover, turn Discovery on in the Discovery page.");

            section_count(ui, theme, "Rules", cur.rules.len());
            hint(ui, theme, "New members read and agree to these before they can talk.");
            if !community {
                hint(ui, theme, "Rules need a Community server.");
            }
            ui.add_space(4.0);
            let can_rules = can && community;
            let n = cur.rules.len();
            let mut change = None;
            for (i, rule) in cur.rules.iter_mut().enumerate() {
                if let Some(r) = text_row(ui, &pal, rule, "Rule", (i, n), can_rules) {
                    change = Some((i, r));
                }
            }
            if let Some((i, r)) = change {
                act(&mut cur.rules, i, r);
            }
            if button(ui, &pal, Btn::Secondary, "Add rule", can_rules && cur.rules.len() < MAX_RULES).clicked() {
                cur.rules.push(String::new());
            }

            if cur.mode == Mode::Apply {
                section_count(ui, theme, "Questions", cur.questions.len());
                hint(ui, theme, "Applicants answer these when they ask to join. Moderators read the answers on the Applications page.");
                ui.add_space(4.0);
                let n = cur.questions.len();
                let mut change = None;
                for (i, q) in cur.questions.iter_mut().enumerate() {
                    if let Some(r) = question_card(ui, &pal, q, (i, n), can) {
                        change = Some((i, r));
                    }
                    ui.add_space(8.0);
                }
                if let Some((i, r)) = change {
                    act(&mut cur.questions, i, r);
                }
                if button(ui, &pal, Btn::Secondary, "Add question", can && cur.questions.len() < MAX_QUESTIONS).clicked() {
                    cur.questions.push(Question::new(QuestionKind::Short));
                }
            } else if !base.questions.is_empty() {
                ui.add_space(12.0);
                hint(ui, theme, "The questions applicants answer stay saved for when you switch back to Apply to join.");
            }
            problem = cur.clone().into_form(form).problem(cur.mode == Mode::Apply);
            dirty = cur != base;
            s.draft = dirty.then_some(cur);
            ui.add_space(24.0);
        }
    }
    match save_bar(ui, cx, dirty, problem) {
        Some(true) => {
            let op = op(guild_id);
            let edit = cx.view.server_settings_ui.access.draft.clone();
            let reviews = cx.state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "MEMBER_VERIFICATION_MANUAL_APPROVAL"));
            let visibility = match cx.view.server_settings_ui.access.profile.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()) {
                Some(Fetch::Ready(p)) => Some(p.visibility).filter(|v| *v != 0),
                _ => None,
            };
            let base = match cx.view.server_settings_ui.access.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()) {
                Some(Fetch::Ready(f)) => Some(f),
                _ => None,
            };
            if let (Some(edit), Some(base)) = (edit, base)
                && cx.state.account.begin(op)
            {
                cx.view.server_settings_ui.op = Some(op);
                let apply = edit.mode == Mode::Apply;
                let (send_form, mode) = edit.plan(&Edit::saved(&base, reviews, visibility));
                let form = edit.into_form(&base);
                if crate::config::offline_mode() {
                    // No backend offline: the sample takes the edits.
                    let s = &cx.view.server_settings_ui.access;
                    put_ready(&s.slot, form);
                    if let Some(v) = mode {
                        put_ready(&s.profile, GuildProfile { visibility: v, ..GuildProfile::default() });
                    }
                    cx.state.account.ops.insert(op, OpState::Done(None));
                } else {
                    let reply = Reply::default();
                    cx.view.server_settings_ui.access.save = Some(reply.clone());
                    cx.cmd.send(Command::Community(CommunityCommand::VerificationSave { guild_id, form: send_form.then(|| Box::new(form)), apply, visibility: mode, undo: send_form.then(|| Box::new((base, reviews))), reply }));
                }
            }
        }
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.access.draft = None;
        }
        None => {}
    }
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_comes_from_the_server_or_its_questions() {
        let with = demo();
        let rules_only = demo().with(demo().rules, Vec::new());
        assert_eq!(Edit::saved(&with, false, None).mode, Mode::Apply, "questions mean applying");
        assert_eq!(Edit::saved(&rules_only, false, None).mode, Mode::InviteOnly);
        assert_eq!(Edit::saved(&rules_only, true, None).mode, Mode::Apply, "the server says it reviews");
        // The profile's visibility wins over both.
        assert_eq!(Edit::saved(&with, true, Some(2)).mode, Mode::InviteOnly);
        assert_eq!(Edit::saved(&rules_only, false, Some(3)).mode, Mode::Apply);
        assert_eq!(Edit::saved(&rules_only, false, Some(1)).mode, Mode::Public);
    }

    #[test]
    fn invite_only_keeps_the_questions_and_sends_only_the_mode() {
        let f = demo();
        let base = Edit::saved(&f, false, Some(3));
        let mut e = base.clone();
        assert_eq!(e.clone().into_form(&f), f, "untouched = the same form");
        assert_eq!(e.plan(&base), (false, None), "nothing changed, nothing sent");
        e.mode = Mode::InviteOnly;
        assert_eq!(e.clone().into_form(&f), f, "the questions stay");
        assert_eq!(e.plan(&base), (false, Some(2)), "only the mode goes out, not the form");
        // Questions edited while hidden do not leak into a save.
        e.questions.clear();
        assert_eq!(e.clone().into_form(&f).questions, f.questions);
        assert_eq!(e.plan(&base), (false, Some(2)));
        // Rules edited: the form goes, with the questions as saved.
        e.rules.push("New".into());
        assert_eq!(e.plan(&base), (true, Some(2)));
        // Back to applying with a new question: both go.
        let mut a = Edit::saved(&f, false, Some(2));
        a.mode = Mode::Apply;
        a.questions.push(Question::new(QuestionKind::Short));
        assert_eq!(a.plan(&Edit::saved(&f, false, Some(2))), (true, Some(3)));
    }

    #[test]
    fn items_move_and_go() {
        let mut v = vec![1, 2, 3];
        shift(&mut v, 0, -1);
        shift(&mut v, 2, 1);
        assert_eq!(v, [1, 2, 3], "the ends stay");
        act(&mut v, 1, Row::Up);
        assert_eq!(v, [2, 1, 3]);
        act(&mut v, 0, Row::Down);
        act(&mut v, 2, Row::Remove);
        assert_eq!(v, [1, 2]);
    }

    #[test]
    fn only_managers_open_the_page() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }
}
