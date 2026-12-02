//! Server settings > Onboarding (Community group): what new members are asked and given. The
//! editor shows the on switch, the default channels everyone sees, and the questions with their
//! answers; each answer lists the roles it gives and the channels it adds. The questions are
//! read when the page opens (`CommunityCommand::OnboardingLoad`, the same `GET .../onboarding`
//! members use) and the page's Save sends the whole page as one `PUT` (`OnboardingSave`, Manage
//! Server and Manage Roles), once per click. Discord's own checks (how many default channels,
//! how many questions) come back from the server and are shown as they are; the PUT body is
//! unconfirmed (api/community/onboarding.rs). Test hook: `RUSTCORD_OPEN=server-settings:onboarding`.

use super::access::{Row, act};
use super::*;
use crate::api::community::{Choice, Onboarding, Prompt};
use crate::backend::{CommunityCommand, Fetch, OnboardingEditSlot, Reply};

#[derive(Debug, Default)]
pub(super) struct State {
    /// The edits (None = as saved).
    draft: Option<Onboarding>,
    slot: Option<OnboardingEditSlot>,
    /// The save on its way.
    save: Option<Reply>,
}

/// May I edit the onboarding?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::OnboardingSave { guild_id, onboarding: Box::default(), reply: Reply::default() }.check(state)
}

fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// Channels a default channel or an answer can point at, in sidebar order.
fn pickable_channels(state: &AppState, guild_id: Id) -> Vec<(Id, String)> {
    let mut v: Vec<_> = state
        .channels
        .values()
        .filter(|c| c.guild_id == Some(guild_id) && matches!(c.kind, ct::GUILD_TEXT | ct::GUILD_ANNOUNCEMENT | ct::GUILD_FORUM | ct::GUILD_MEDIA))
        .map(|c| (c.position, c.id, c.name.clone().unwrap_or_default()))
        .collect();
    v.sort();
    v.into_iter().map(|(_, id, name)| (id, name)).collect()
}

/// Roles an answer can give: everything but @everyone, highest first.
fn pickable_roles(state: &AppState, guild_id: Id) -> Vec<(Id, String)> {
    state.guild(guild_id).map_or_else(Vec::new, |g| sorted_roles(&g.roles).into_iter().filter(|r| r.id != guild_id).map(|r| (r.id, r.name.clone())).collect())
}

/// Offline sample: two questions over the fixture server's own channels and roles.
fn demo(state: &AppState, guild_id: Id) -> Onboarding {
    let channels = pickable_channels(state, guild_id);
    let roles = pickable_roles(state, guild_id);
    let ch = |i: usize| channels.get(i).map(|c| c.0).into_iter().collect::<Vec<_>>();
    let role = |i: usize| roles.get(i).map(|r| r.0).into_iter().collect::<Vec<_>>();
    let option = |id: u64, title: &str, desc: Option<&str>, emoji: &str, channel_ids, role_ids| Choice { id: Id(id), title: title.into(), description: desc.map(str::to_owned), emoji_name: Some(emoji.into()), channel_ids, role_ids, ..Choice::default() };
    Onboarding {
        guild_id,
        enabled: true,
        default_channel_ids: channels.iter().take(3).map(|c| c.0).collect(),
        prompts: vec![
            Prompt {
                id: Id(9_100),
                title: "What do you want to do here?".into(),
                required: true,
                in_onboarding: true,
                options: vec![option(9_101, "Write Rust", Some("Help channels, code review and the weekly challenge."), "🦀", ch(3), role(0)), option(9_102, "Talk about games", None, "🎮", ch(4), Vec::new())],
                ..Prompt::default()
            },
            Prompt { id: Id(9_200), title: "Which pings do you want?".into(), single_select: true, in_onboarding: true, options: vec![option(9_201, "Announcements only", None, "📣", Vec::new(), Vec::new()), option(9_202, "Everything", None, "🔔", Vec::new(), role(1))], ..Prompt::default() },
        ],
        ..Onboarding::default()
    }
}

/// Asks for the questions; offline a sample takes their place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = OnboardingEditSlot::default();
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo(cx.state, guild_id));
        cx.view.server_settings_ui.onboarding.slot = Some(slot);
        return;
    }
    cx.view.server_settings_ui.onboarding.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::OnboardingLoad { guild_id, slot }));
}

/// The move up, move down and remove buttons of item `i` of `n`; the one clicked.
fn row_buttons(ui: &mut egui::Ui, pal: &Pal, (i, n): (usize, usize), what: &str, can: bool) -> Option<Row> {
    let mut out = None;
    ui.add_enabled_ui(can, |ui| {
        ui.add_enabled_ui(i > 0, |ui| {
            if vector_button(ui, pal, Icon::ChevronUp, &format!("Move {what} up"), 28.0, false, pal.text).clicked() {
                out = Some(Row::Up);
            }
        });
        ui.add_enabled_ui(i + 1 < n, |ui| {
            if vector_button(ui, pal, Icon::ChevronDown, &format!("Move {what} down"), 28.0, false, pal.text).clicked() {
                out = Some(Row::Down);
            }
        });
        if vector_button(ui, pal, Icon::Trash, &format!("Remove {what}"), 28.0, false, pal.danger).clicked() {
            out = Some(Row::Remove);
        }
    });
    out
}

/// What an answer can point at: the roles and the channels of the server, as (id, name).
type Lists<'a> = (&'a [(Id, String)], &'a [(Id, String)]);

/// The closed menu's text: nothing, the one name, or a count ("2 roles"), so the card keeps its width.
fn picked_text(none: &str, noun: &str, names: &[String]) -> String {
    match names {
        [] => none.to_owned(),
        [one] => one.clone(),
        many => format!("{} {noun}s", many.len()),
    }
}

/// A menu that takes several of `items` (roles or channels, `noun` in the singular): checked ones
/// are `chosen`.
fn multi_pick(ui: &mut egui::Ui, salt: (&str, usize, usize), (none, noun): (&str, &str), items: &[(Id, String)], chosen: &mut Vec<Id>, can: bool) {
    let name = |id: &Id| items.iter().find(|i| i.0 == *id).map_or_else(|| format!("#{id}"), |i| i.1.clone());
    let shown = picked_text(none, noun, &chosen.iter().map(name).collect::<Vec<_>>());
    ui.add_enabled_ui(can, |ui| {
        egui::ComboBox::from_id_salt(salt).width(190.0).selected_text(shown).icon(crate::ui::user_settings::combo_icon).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
            ui.set_min_width(220.0);
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([true, true]).show(ui, |ui| {
                for (id, label) in items {
                    let on = chosen.contains(id);
                    if ui.selectable_label(on, label).clicked() {
                        if on {
                            chosen.retain(|c| c != id);
                        } else {
                            chosen.push(*id);
                        }
                    }
                }
                if items.is_empty() {
                    ui.label("Nothing to pick from");
                }
            });
        });
    });
}

/// One answer: emoji, title, description, the roles it gives and the channels it adds.
fn answer_card(ui: &mut egui::Ui, pal: &Pal, c: &mut Choice, ids: (usize, usize, usize), lists: Lists<'_>, can: bool) -> Option<Row> {
    let (p, i, n) = ids;
    let mut out = None;
    egui::Frame::new().stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(520.0));
        ui.horizontal(|ui| {
            // A custom emoji keeps its id; the field shows its name and clearing it drops it.
            let (custom, name) = c.emoji();
            let mut emoji = name.unwrap_or_default().to_owned();
            if custom.is_some() {
                ui.add_enabled(false, TextEdit::singleline(&mut emoji).desired_width(56.0)).on_disabled_hover_text("A custom emoji. Clear it to pick another.");
                if vector_button(ui, pal, Icon::Close, "Clear the emoji", 28.0, false, pal.text).clicked() {
                    (c.emoji, c.emoji_id, c.emoji_name) = (None, None, None);
                }
            } else if ui.add_enabled(can, TextEdit::singleline(&mut emoji).hint_text("🙂").char_limit(8).desired_width(56.0)).changed() {
                (c.emoji, c.emoji_name, c.emoji_animated) = (None, Some(emoji.trim().to_owned()).filter(|e| !e.is_empty()), false);
            }
            let w = (ui.available_width() - 3.0 * 28.0 - 4.0 * ui.spacing().item_spacing.x).max(100.0);
            ui.add_enabled(can, TextEdit::singleline(&mut c.title).hint_text("Answer").desired_width(w));
            out = row_buttons(ui, pal, (i, n), "answer", can);
        });
        let mut d = c.description.clone().unwrap_or_default();
        if ui.add_enabled(can, TextEdit::singleline(&mut d).hint_text("Description (optional)").desired_width(f32::INFINITY)).changed() {
            c.description = Some(d).filter(|d| !d.trim().is_empty());
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Gives roles").size(pal.meta()).color(pal.muted));
            multi_pick(ui, ("rc_onb_roles", p, i), ("No roles", "role"), lists.0, &mut c.role_ids, can);
            ui.label(RichText::new("Adds channels").size(pal.meta()).color(pal.muted));
            multi_pick(ui, ("rc_onb_channels", p, i), ("No channels", "channel"), lists.1, &mut c.channel_ids, can);
        });
    });
    out
}

/// One question: title, its three switches and its answers.
fn question_card(ui: &mut egui::Ui, pal: &Pal, q: &mut Prompt, (i, n): (usize, usize), lists: Lists<'_>, can: bool) -> Option<Row> {
    let mut out = None;
    egui::Frame::new().stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(580.0));
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 3.0 * 28.0 - 4.0 * ui.spacing().item_spacing.x).max(120.0);
            ui.add_enabled(can, TextEdit::singleline(&mut q.title).hint_text("What do you want to ask?").desired_width(w));
            out = row_buttons(ui, pal, (i, n), "question", can);
        });
        if let Some(v) = switch_row(ui, pal, "One answer only", "Members pick a single answer instead of several.", q.single_select, can) {
            q.single_select = v;
        }
        if let Some(v) = switch_row(ui, pal, "Required", "Members answer before they finish onboarding.", q.required, can) {
            q.required = v;
        }
        if let Some(v) = switch_row(ui, pal, "Ask when people join", "Off: the question only shows later, under Channels & roles.", q.in_onboarding, can) {
            q.in_onboarding = v;
        }
        ui.add_space(8.0);
        let count = q.options.len();
        let mut change = None;
        for (a, c) in q.options.iter_mut().enumerate() {
            if let Some(r) = answer_card(ui, pal, c, (i, a, count), lists, can) {
                change = Some((a, r));
            }
            ui.add_space(6.0);
        }
        if let Some((a, r)) = change {
            act(&mut q.options, a, r);
        }
        if button(ui, pal, Btn::Secondary, "Add answer", can).clicked() {
            q.options.push(Choice::default());
        }
    });
    out
}

/// Where a click on Save sends the page: the sample takes the edits offline.
fn save(cx: &mut UiCx<'_>, guild_id: Id) {
    let op = op(guild_id);
    let Some(edit) = cx.view.server_settings_ui.onboarding.draft.clone() else { return };
    if !cx.state.account.begin(op) {
        return;
    }
    cx.view.server_settings_ui.op = Some(op);
    if crate::config::offline_mode() {
        if let Some(slot) = &cx.view.server_settings_ui.onboarding.slot {
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(edit);
        }
        cx.state.account.ops.insert(op, OpState::Done(None));
    } else {
        let reply = Reply::default();
        cx.view.server_settings_ui.onboarding.save = Some(reply.clone());
        cx.cmd.send(Command::Community(CommunityCommand::OnboardingSave { guild_id, onboarding: Box::new(edit), reply }));
    }
}

pub(super) fn onboarding(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let answer = cx.view.server_settings_ui.onboarding.save.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        cx.view.server_settings_ui.onboarding.save = None;
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        cx.view.server_settings_ui.onboarding.draft = None;
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let can = check.is_ok();
    let channels = pickable_channels(cx.state, guild_id);
    let roles = pickable_roles(cx.state, guild_id);
    let saved = cx.view.server_settings_ui.onboarding.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let s = &mut cx.view.server_settings_ui.onboarding;
    let (mut retry, mut dirty, mut problem) = (false, false, None);
    page_title(ui, theme, "Onboarding");
    hint(ui, theme, "Ask new members what they are into and give them the roles and channels that fit.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    match &saved {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if can { "Loading…" } else { "Onboarding is only shown to members who can manage the server and its roles." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(base)) => {
            let mut cur = s.draft.clone().unwrap_or_else(|| base.clone());
            ui.add_space(8.0);
            if let Some(v) = switch_row(ui, &pal, "Onboarding", "New members see your questions and default channels when they join.", cur.enabled, can) {
                cur.enabled = v;
            }
            section_count(ui, theme, "Default channels", cur.default_channel_ids.len());
            hint(ui, theme, "Everyone sees these, whatever they answer. Discord checks them when you turn onboarding on.");
            ui.add_space(4.0);
            let n = cur.default_channel_ids.len();
            let mut change = None;
            for (i, id) in cur.default_channel_ids.iter().enumerate() {
                ui.horizontal(|ui| {
                    let name = channels.iter().find(|c| c.0 == *id).map_or_else(|| "Unknown channel".to_owned(), |c| format!("#{}", c.1));
                    let w = (ui.available_width() - 3.0 * 28.0 - 4.0 * ui.spacing().item_spacing.x).max(80.0);
                    ui.allocate_ui_with_layout(vec2(w, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(w);
                        ui.add(egui::Label::new(RichText::new(name).color(pal.text)).truncate())
                    });
                    if let Some(r) = row_buttons(ui, &pal, (i, n), "channel", can) {
                        change = Some((i, r));
                    }
                });
            }
            if let Some((i, r)) = change {
                act(&mut cur.default_channel_ids, i, r);
            }
            let free: Vec<&(Id, String)> = channels.iter().filter(|c| !cur.default_channel_ids.contains(&c.0)).collect();
            ui.add_enabled_ui(can && !free.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("rc_onb_add_channel").width(220.0).selected_text("Add a channel").icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(260.0).auto_shrink([true, true]).show(ui, |ui| {
                        for (id, name) in &free {
                            if ui.selectable_label(false, format!("#{name}")).clicked() {
                                cur.default_channel_ids.push(*id);
                            }
                        }
                    });
                });
            });

            section_count(ui, theme, "Questions", cur.prompts.len());
            hint(ui, theme, "Each answer can give roles and add channels.");
            ui.add_space(4.0);
            let n = cur.prompts.len();
            let mut change = None;
            for (i, q) in cur.prompts.iter_mut().enumerate() {
                if let Some(r) = question_card(ui, &pal, q, (i, n), (&roles, &channels), can) {
                    change = Some((i, r));
                }
                ui.add_space(8.0);
            }
            if let Some((i, r)) = change {
                act(&mut cur.prompts, i, r);
            }
            if button(ui, &pal, Btn::Secondary, "Add question", can).clicked() {
                cur.prompts.push(Prompt { in_onboarding: true, options: vec![Choice::default(), Choice::default()], ..Prompt::default() });
            }
            problem = cur.problem();
            dirty = cur != *base;
            s.draft = dirty.then_some(cur);
            ui.add_space(24.0);
        }
    }
    match save_bar(ui, cx, dirty, problem) {
        Some(true) => save(cx, guild_id),
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.onboarding.draft = None;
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
    fn only_those_who_manage_the_server_and_its_roles_open_the_page() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }

    #[test]
    fn the_sample_is_a_saveable_page() {
        let o = demo(&AppState::default(), Id(1));
        assert_eq!(o.prompts.len(), 2);
        assert_eq!(o.problem(), None);
        assert!(o.prompts[0].required && o.prompts[1].single_select);
    }

    #[test]
    fn a_menu_with_two_or_more_picks_shows_a_count() {
        let n = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(picked_text("No roles", "role", &[]), "No roles");
        assert_eq!(picked_text("No roles", "role", &n(&["Gamer"])), "Gamer");
        assert_eq!(picked_text("No roles", "role", &n(&["Gamer", "Helper"])), "2 roles");
        assert_eq!(picked_text("No channels", "channel", &n(&["#a", "#b", "#c"])), "3 channels");
    }

    #[test]
    fn answers_and_questions_move_and_go() {
        let mut o = demo(&AppState::default(), Id(1));
        act(&mut o.prompts, 0, Row::Down);
        assert_eq!(o.prompts[0].id, Id(9_200));
        act(&mut o.prompts[1].options, 0, Row::Remove);
        assert_eq!(o.prompts[1].options.len(), 1);
        o.default_channel_ids = vec![Id(5)];
        act(&mut o.default_channel_ids, 0, Row::Remove);
        assert!(o.default_channel_ids.is_empty());
    }
}
