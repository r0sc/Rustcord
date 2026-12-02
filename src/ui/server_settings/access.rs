//! Server settings > Access: how people join (Invite only or Apply to join), the rules new
//! members agree to and, for Apply to join, the questions applicants answer. The form is read
//! when the page opens (`CommunityCommand::VerificationGet`); the edits are a draft that the
//! page's Save sends as one PATCH (`VerificationSave`, Manage Server). Moderators answer the
//! applications on the Applications page. Discoverable is listed but off: listing a server in
//! Discovery is a later page. The wire format is unconfirmed (api/community/access.rs).

use super::*;
use crate::api::community::{MAX_CHOICES, MAX_QUESTIONS, MAX_RULES, MAX_TEXT, Question, QuestionKind, VerificationForm, parse_verification_form};
use crate::backend::{CommunityCommand, Fetch, Reply, VerificationSlot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    InviteOnly,
    Apply,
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
    let slot = VerificationSlot::default();
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo());
        cx.view.server_settings_ui.access.slot = Some(slot);
        return;
    }
    cx.view.server_settings_ui.access.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::VerificationGet { guild_id, slot }));
}

impl Edit {
    /// The page as saved: Apply to join when the server says it reviews applications (its
    /// `MEMBER_VERIFICATION_MANUAL_APPROVAL` feature) or its form asks something.
    fn saved(form: &VerificationForm, reviews: bool) -> Edit {
        Edit { mode: if reviews || form.has_questions() { Mode::Apply } else { Mode::InviteOnly }, rules: form.rules.clone(), questions: form.questions.clone() }
    }

    /// The form with these edits (what a save sends and what the offline sample becomes).
    fn into_form(self, base: &VerificationForm) -> VerificationForm {
        let questions = if self.mode == Mode::Apply { self.questions } else { Vec::new() };
        base.with(self.rules, questions)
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
enum Row {
    Up,
    Down,
    Remove,
}

/// Does the action on item `i` of a list.
fn act<T>(v: &mut Vec<T>, i: usize, row: Row) {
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
            let base = Edit::saved(form, reviews);
            let mut cur = s.draft.clone().unwrap_or_else(|| base.clone());
            section(ui, theme, "Who can join");
            ui.add_space(4.0);
            if radio_row(ui, &pal, "Invite only", cur.mode == Mode::InviteOnly, can).clicked() {
                cur.mode = Mode::InviteOnly;
            }
            hint(ui, theme, "People need an invite link to get in.");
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
            radio_row(ui, &pal, "Discoverable", false, false).on_disabled_hover_text("Discovery listings aren't available in Rustcord yet.");
            hint(ui, theme, "Listing the server in Discovery isn't available in Rustcord yet.");

            section_count(ui, theme, "Rules", cur.rules.len());
            hint(ui, theme, "New members read and agree to these before they can talk.");
            ui.add_space(4.0);
            let n = cur.rules.len();
            let mut change = None;
            for (i, rule) in cur.rules.iter_mut().enumerate() {
                if let Some(r) = text_row(ui, &pal, rule, "Rule", (i, n), can) {
                    change = Some((i, r));
                }
            }
            if let Some((i, r)) = change {
                act(&mut cur.rules, i, r);
            }
            if button(ui, &pal, Btn::Secondary, "Add rule", can && cur.rules.len() < MAX_RULES).clicked() {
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
                hint(ui, theme, "Saving with Invite only removes the questions applicants answered.");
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
            let base = match cx.view.server_settings_ui.access.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()) {
                Some(Fetch::Ready(f)) => Some(f),
                _ => None,
            };
            if let (Some(edit), Some(base)) = (edit, base)
                && cx.state.account.begin(op)
            {
                cx.view.server_settings_ui.op = Some(op);
                let apply = edit.mode == Mode::Apply;
                let form = edit.into_form(&base);
                if crate::config::offline_mode() {
                    // No backend offline: the sample takes the edits.
                    if let Some(slot) = &cx.view.server_settings_ui.access.slot {
                        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(form);
                    }
                    cx.state.account.ops.insert(op, OpState::Done(None));
                } else {
                    let reply = Reply::default();
                    cx.view.server_settings_ui.access.save = Some(reply.clone());
                    cx.cmd.send(Command::Community(CommunityCommand::VerificationSave { guild_id, form: Box::new(form), apply, reply }));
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
        assert_eq!(Edit::saved(&with, false).mode, Mode::Apply, "questions mean applying");
        assert_eq!(Edit::saved(&rules_only, false).mode, Mode::InviteOnly);
        assert_eq!(Edit::saved(&rules_only, true).mode, Mode::Apply, "the server says it reviews");
    }

    #[test]
    fn invite_only_drops_the_questions_from_the_form() {
        let f = demo();
        let mut e = Edit::saved(&f, false);
        assert_eq!(e.clone().into_form(&f), f, "untouched = the same form");
        e.mode = Mode::InviteOnly;
        let out = e.into_form(&f);
        assert!(out.questions.is_empty() && out.rules == f.rules);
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
