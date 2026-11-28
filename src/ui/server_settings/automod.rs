//! Server settings > AutoMod: the server's rules by kind (commonly flagged words, custom words,
//! spam, mention spam, member profiles), each with a switch, its responses in one line and an
//! editor (words, responses, exempt roles and channels). The list is
//! `GET /guilds/{g}/auto-moderation/rules` (`AccountState::extras`); every Save is one request
//! (`SaveAutoModRule`), every switch is one request, and each write asks for the list again.
//! Manage Server; the timeout response also needs Moderate Members.

use super::*;
use crate::api::guild_admin::automod::{MAX_EXEMPT_CHANNELS, MAX_EXEMPT_ROLES, MAX_KEYWORDS, MAX_KEYWORD_CHARS, MAX_MENTIONS, MAX_MESSAGE_CHARS, MAX_NAME_CHARS, MAX_REGEX, MAX_REGEX_CHARS, PRESETS, TIMEOUTS};
use crate::api::guild_admin::{Extra, ExtraKind, Rule, RuleForm, RuleKind};
use crate::ui::server_menu::check_row;
use overview::{channel_combo, channels_of};

/// Channels an alert can go to.
const ALERT_KINDS: [u8; 2] = [ct::GUILD_TEXT, ct::GUILD_ANNOUNCEMENT];
/// Channels (and categories) a rule can leave alone.
const EXEMPT_KINDS: [u8; 6] = [ct::GUILD_TEXT, ct::GUILD_ANNOUNCEMENT, ct::GUILD_VOICE, ct::GUILD_FORUM, ct::GUILD_MEDIA, ct::GUILD_CATEGORY];

/// May I see and change AutoMod rules?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if state.guild_permissions(guild_id) & perm::MANAGE_GUILD != 0 { Ok(()) } else { Err("You need the Manage Server permission.") }
}

/// The rule being made or changed, while its editor is open.
#[derive(Debug, Default)]
pub(super) struct Draft {
    form: Option<RuleForm>,
    /// A switch just flipped: drawn at its new value until the re-read lands.
    switched: Option<(Id, bool)>,
}

/// Asks for the list; offline there is no backend, so a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        let alert = channels_of(cx.state, guild_id, &ALERT_KINDS).first().map(|c| c.0);
        let list = demo(alert);
        // `RUSTCORD_AUTOMOD_DEMO=edit|new` (offline only): the editor of the first rule, or of a new custom words rule, is open.
        let want = std::env::var("RUSTCORD_AUTOMOD_DEMO").unwrap_or_default();
        if cx.view.server_settings_ui.automod.form.is_none() {
            cx.view.server_settings_ui.automod.form = match want.as_str() {
                "edit" => RuleForm::from_rule(&list[0]),
                "new" => Some(RuleForm::new(RuleKind::Keyword)),
                _ => None,
            };
        }
        cx.state.account.extras.apply(guild_id, ExtraKind::AutoMod, Ok(Extra::AutoMod(list)));
        return;
    }
    // After a write the shown list stays until the new one lands (no jump to "Loading…").
    if !matches!(&cx.state.account.extras, x if x.guild_id == guild_id && matches!(x.automod, Some(Ok(_)))) {
        cx.state.account.extras.start(guild_id, ExtraKind::AutoMod);
    }
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::AutoMod }));
}

/// Offline sample: a custom words rule with all three responses, the commonly flagged words and a
/// mention limit that is off.
fn demo(alert: Option<Id>) -> Vec<Rule> {
    let wire = |json: String| serde_json::from_str::<Rule>(&json).unwrap_or_default();
    let channel = alert.map_or_else(|| "1".to_owned(), |c| c.to_string());
    vec![
        wire(format!(
            r#"{{"id":"1480000000000000001","name":"No spoilers","trigger_type":1,"event_type":1,"enabled":true,
            "trigger_metadata":{{"keyword_filter":["spoiler*","*leak*","season finale"],"regex_patterns":["^\\d{{3}}$"],"allow_list":["leaky"]}},
            "actions":[{{"type":1,"metadata":{{"custom_message":"Spoilers go in the spoiler channel."}}}},{{"type":2,"metadata":{{"channel_id":"{channel}"}}}},{{"type":3,"metadata":{{"duration_seconds":600}}}}],
            "exempt_roles":[],"exempt_channels":[]}}"#
        )),
        wire(r#"{"id":"1480000000000000002","name":"Commonly flagged words","trigger_type":4,"event_type":1,"enabled":true,
            "trigger_metadata":{"presets":[1,3]},"actions":[{"type":1}],"exempt_roles":[],"exempt_channels":[]}"#
            .to_owned()),
        wire(r#"{"id":"1480000000000000003","name":"Mention spam","trigger_type":5,"event_type":1,"enabled":false,
            "trigger_metadata":{"mention_total_limit":8,"mention_raid_protection_enabled":true},"actions":[{"type":1}],"exempt_roles":[],"exempt_channels":[]}"#
            .to_owned()),
    ]
}

/// The line under a rule: what it does, and who it leaves alone.
fn subtitle(r: &Rule) -> String {
    let mut parts = vec![r.responses()];
    let exempt = r.exempt_roles.len() + r.exempt_channels.len();
    if exempt > 0 {
        parts.push(format!("{exempt} exemption{}", if exempt == 1 { "" } else { "s" }));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

pub(super) fn automod(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        // A flipped switch stays drawn until the re-read shows it.
        let switched = cx.view.server_settings_ui.automod.switched;
        cx.view.server_settings_ui.automod = Draft { switched, ..Draft::default() };
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let check = allowed(state, guild_id);
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    // A delete asked about and cancelled leaves its op pending: only a save locks the editor.
    let busy = matches!(status, Some(OpState::Pending)) && cx.view.server_settings_ui.op.is_some_and(|o| o.kind == OpKind::SaveAutoModRule);
    let list = match &state.account.extras {
        x if x.guild_id == guild_id => x.automod.as_ref(),
        _ => None,
    };
    let s = &mut cx.view.server_settings_ui;
    if matches!(status, Some(OpState::Failed(_))) {
        s.automod.switched = None;
    }
    let (mut acts, mut retry, mut back) = (Vec::new(), false, false);
    page_title(ui, theme, "AutoMod");
    hint(ui, theme, "AutoMod checks messages and member profiles on its own. A rule can block what it finds, tell the moderators and time the member out.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    // The editor takes the page's place.
    if let Some(form) = s.automod.form.as_mut() {
        let timeouts = state.guild_permissions(guild_id) & perm::MODERATE_MEMBERS != 0;
        let alerts = channels_of(state, guild_id, &ALERT_KINDS);
        let channels = channels_of(state, guild_id, &EXEMPT_KINDS);
        let roles: Vec<(Id, String)> = state.guild(guild_id).map_or_else(Vec::new, |g| sorted_roles(&g.roles).into_iter().filter(|r| r.id != guild_id).map(|r| (r.id, r.name.clone())).collect());
        let name = form.name.clone();
        ui.add_space(8.0);
        back = button(ui, &pal, Btn::Ghost, "Back to rules", true).clicked();
        editor(ui, &pal, theme, form, &Lists { timeouts, alerts: &alerts, channels: &channels, roles: &roles }, busy);
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, theme, e);
        }
        let problem = form.problem();
        if let Some(why) = problem.as_deref().filter(|_| !form.name.is_empty()) {
            error_text(ui, theme, why);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = match (busy, form.id.is_some()) {
                (true, _) => "Saving…",
                (_, true) => "Save",
                _ => "Create rule",
            };
            let mut go = button(ui, &pal, Btn::Primary, label, problem.is_none() && !busy && check.is_ok());
            if let Some(why) = &problem {
                go = go.on_disabled_hover_text(why);
            }
            if go.clicked() {
                acts.push(Act::Save(AccountCommand::SaveAutoModRule { guild_id, rule_id: form.id, body: form.body() }));
            }
            back |= button(ui, &pal, Btn::Ghost, "Cancel", true).clicked();
            if let Some(rule_id) = form.id {
                ui.add_space(16.0);
                if button(ui, &pal, Btn::Danger, "Delete rule", !busy).clicked() {
                    let body = "It stops working right away. This can't be undone.".to_owned();
                    acts.push(Act::Ask { title: format!("Delete {}?", name.trim()), body, button: "Delete rule", then: AccountCommand::DeleteAutoModRule { guild_id, rule_id }, danger: true, watch: true });
                }
            }
        });
    } else {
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
            Some(Ok(rules)) => {
                for kind in RuleKind::ALL {
                    let mine: Vec<&Rule> = rules.iter().filter(|r| r.kind() == Some(kind)).collect();
                    section_count(ui, theme, kind.title(), mine.len());
                    hint(ui, theme, kind.description());
                    ui.add_space(4.0);
                    for r in mine.iter().copied() {
                        rule_row(ui, &pal, r, busy, check.is_ok(), guild_id, &mut acts, &mut s.automod);
                    }
                    let room = mine.len() < kind.limit();
                    // The one rule of a single kind is its own row; only a list of rules grows.
                    if !room && kind.limit() == 1 {
                        continue;
                    }
                    let label = if kind == RuleKind::Keyword { "Add rule" } else { "Set up" };
                    ui.add_space(8.0);
                    let mut b = button(ui, &pal, Btn::Secondary, label, check.is_ok() && room && !busy);
                    if let Err(why) = check {
                        b = b.on_disabled_hover_text(why);
                    } else if !room {
                        b = b.on_disabled_hover_text(format!("A server has up to {} of these.", kind.limit()));
                    }
                    if b.clicked() {
                        s.automod.form = Some(RuleForm::new(kind));
                    }
                }
                let others: Vec<&Rule> = rules.iter().filter(|r| r.kind().is_none()).collect();
                if !others.is_empty() {
                    section_count(ui, theme, "Other rules", others.len());
                    hint(ui, theme, "Rules of a kind Rustcord can't edit. You can turn them on or off.");
                    ui.add_space(4.0);
                    for r in others {
                        rule_row(ui, &pal, r, busy, check.is_ok(), guild_id, &mut acts, &mut s.automod);
                    }
                }
            }
        }
    }
    if back {
        s.automod = Draft::default();
        if let Some(op) = s.op.take() {
            cx.state.account.ops.remove(&op);
        }
    }
    apply(cx, guild_id, acts);
    if retry {
        fetch(cx, guild_id);
    }
}

/// One rule of the list: name, what it does, its switch and Edit.
#[allow(clippy::too_many_arguments, reason = "one row of the page, drawn with the page's own pieces")]
fn rule_row(ui: &mut egui::Ui, pal: &Pal, r: &Rule, busy: bool, can: bool, guild_id: Id, acts: &mut Vec<Act>, draft: &mut Draft) {
    let shown = draft.switched.filter(|s| s.0 == r.id).map_or(r.enabled, |s| s.1);
    if draft.switched.is_some_and(|s| s.0 == r.id && s.1 == r.enabled) {
        draft.switched = None;
    }
    let (mut on, mut edit) = (shown, false);
    egui::Sides::new().height(52.0).shrink_left().show(
        ui,
        |ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), egui::Layout::top_down(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(RichText::new(&r.name).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                let line = subtitle(r);
                if !line.is_empty() {
                    ui.add(egui::Label::new(RichText::new(line).size(pal.meta()).color(pal.muted)).truncate());
                }
            });
        },
        |ui| {
            if r.kind().is_some() {
                edit = vector_button(ui, pal, Icon::Edit, "Edit rule", 28.0, false, pal.text).clicked();
            }
            let resp = ui.add_enabled(can && !busy, |ui: &mut egui::Ui| switch(ui, pal, &mut on));
            resp.on_hover_text(if shown { "Turn this rule off" } else { "Turn this rule on" });
        },
    );
    if on != shown {
        draft.switched = Some((r.id, on));
        acts.push(Act::Save(AccountCommand::SaveAutoModRule { guild_id, rule_id: Some(r.id), body: serde_json::json!({ "enabled": on }) }));
    }
    if edit {
        draft.form = RuleForm::from_rule(r);
    }
    hairline(ui, pal);
}

/// What the editor offers to pick from.
struct Lists<'a> {
    /// May I time members out?
    timeouts: bool,
    alerts: &'a [(Id, String)],
    channels: &'a [(Id, String)],
    roles: &'a [(Id, String)],
}

/// The editor of one rule.
fn editor(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, form: &mut RuleForm, lists: &Lists<'_>, busy: bool) {
    let kind = form.kind;
    ui.add_enabled_ui(!busy, |ui| {
        section(ui, theme, if form.id.is_some() { "Edit rule" } else { kind.title() });
        hint(ui, theme, kind.description());
        field_label(ui, theme, "Name");
        ui.add(TextEdit::singleline(&mut form.name).char_limit(MAX_NAME_CHARS).desired_width(f32::INFINITY));
        match kind {
            RuleKind::Keyword | RuleKind::Profile => {
                field_label(ui, theme, "Words and phrases");
                ui.add(TextEdit::multiline(&mut form.words).desired_rows(4).hint_text("One per line, or separated by commas").desired_width(f32::INFINITY));
                let n = form.word_list().len();
                hint(ui, theme, &format!("{n} of {MAX_KEYWORDS}, up to {MAX_KEYWORD_CHARS} characters each. A * at the start or end matches any letters: cat* finds catch, *cat finds wildcat."));
                field_label(ui, theme, "Patterns");
                ui.add(TextEdit::multiline(&mut form.patterns).desired_rows(2).hint_text("One regular expression per line").desired_width(f32::INFINITY));
                hint(ui, theme, &format!("{} of {MAX_REGEX}, up to {MAX_REGEX_CHARS} characters each. Rust regular expressions.", form.pattern_list().len()));
            }
            RuleKind::Preset => {
                field_label(ui, theme, "Lists of words");
                for (id, name, what) in PRESETS {
                    let mut on = form.presets.contains(&id);
                    check_row(ui, pal, name, &mut on, true);
                    hint(ui, theme, what);
                    form.presets.retain(|p| *p != id);
                    if on {
                        form.presets.push(id);
                    }
                }
                form.presets.sort_unstable();
            }
            RuleKind::Mention => {
                field_label(ui, theme, "Mentions allowed in one message");
                ui.add(egui::DragValue::new(&mut form.mentions).range(1..=MAX_MENTIONS));
                hint(ui, theme, "People and roles count once each, however often they are mentioned.");
                if let Some(v) = switch_row(ui, pal, "Mention raid protection", "Also stop a burst of mention spam from many accounts for a while.", form.raid_protection, true) {
                    form.raid_protection = v;
                }
            }
            RuleKind::Spam => {}
        }
        if kind.has_allow_list() {
            field_label(ui, theme, "Allowed words");
            ui.add(TextEdit::multiline(&mut form.allowed).desired_rows(2).hint_text("Words that never trigger the rule").desired_width(f32::INFINITY));
        }
        responses(ui, pal, theme, form, lists);
        exemptions(ui, pal, theme, form, lists);
        ui.add_space(8.0);
        if let Some(v) = switch_row(ui, pal, "Rule is on", "A rule that is off stays saved and does nothing.", form.enabled, true) {
            form.enabled = v;
        }
    });
}

fn responses(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, form: &mut RuleForm, lists: &Lists<'_>) {
    section(ui, theme, "Responses");
    hint(ui, theme, "What happens when the rule finds something.");
    let mut block = form.block.is_some();
    let label = if form.kind.on_messages() { "Block the message" } else { "Block the member from interacting until they change it" };
    check_row(ui, pal, label, &mut block, true);
    if block != form.block.is_some() {
        form.block = block.then(String::new);
    }
    if let (true, Some(message)) = (form.kind.on_messages(), form.block.as_mut()) {
        ui.add(TextEdit::singleline(message).char_limit(MAX_MESSAGE_CHARS).hint_text("Explain why it was blocked (shown to the member)").desired_width(f32::INFINITY));
    }
    check_row(ui, pal, "Send an alert", &mut form.alert_on, true);
    if form.alert_on
        && let Some(c) = channel_combo(ui, "rc_automod_alert", form.alert, lists.alerts, "Choose a channel", true)
    {
        form.alert = c;
    }
    if form.kind.can_timeout() {
        let mut on = form.timeout.is_some();
        let before = on;
        ui.add_enabled_ui(lists.timeouts, |ui| check_row(ui, pal, "Time the member out", &mut on, lists.timeouts)).response.on_disabled_hover_text("You need the Moderate Members permission.");
        if on != before {
            form.timeout = on.then_some(600);
        }
        if let (true, Some(secs)) = (lists.timeouts, form.timeout.as_mut()) {
            choice(ui, "rc_automod_timeout", secs, &TIMEOUTS);
        }
    }
}

fn exemptions(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, form: &mut RuleForm, lists: &Lists<'_>) {
    section(ui, theme, "Exemptions");
    hint(ui, theme, "Members with these roles, and these channels, are not checked.");
    field_label(ui, theme, &format!("Roles ({} of {MAX_EXEMPT_ROLES})", form.exempt_roles.len()));
    pick_list(ui, pal, "rc_automod_roles", lists.roles, &mut form.exempt_roles, MAX_EXEMPT_ROLES, "This server has no roles yet.");
    if form.kind.on_messages() {
        field_label(ui, theme, &format!("Channels ({} of {MAX_EXEMPT_CHANNELS})", form.exempt_channels.len()));
        pick_list(ui, pal, "rc_automod_channels", lists.channels, &mut form.exempt_channels, MAX_EXEMPT_CHANNELS, "This server has no channels yet.");
    }
}

/// A scrolling list of checkboxes; a full pick leaves the unpicked ones off.
fn pick_list(ui: &mut egui::Ui, pal: &Pal, salt: &str, options: &[(Id, String)], picked: &mut Vec<Id>, max: usize, none: &str) {
    if options.is_empty() {
        hint_row(ui, pal, none);
        return;
    }
    egui::ScrollArea::vertical().id_salt(salt).max_height(160.0).show(ui, |ui| {
        for (id, name) in options {
            let mut on = picked.contains(id);
            let before = on;
            let free = before || picked.len() < max;
            check_row(ui, pal, name, &mut on, free);
            if on != before {
                picked.retain(|p| p != id);
                if on {
                    picked.push(*id);
                }
            }
        }
    });
}

fn hint_row(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.label(RichText::new(text).size(pal.meta()).color(pal.muted));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_server_managers_may_look() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }

    #[test]
    fn the_sample_rules_parse_and_open_in_the_editor() {
        let list = demo(Some(Id(5)));
        assert_eq!(list.len(), 3);
        assert!(list.iter().all(|r| RuleForm::from_rule(r).is_some_and(|f| f.problem().is_none())));
        assert_eq!(subtitle(&list[0]), "Block message, Send alert, Time out for 10 minutes");
        assert_eq!(subtitle(&list[1]), "Block message");
    }

    #[test]
    fn a_rule_of_another_kind_is_listed_but_not_edited() {
        let r = Rule { trigger_type: 2, ..Rule::default() };
        assert!(r.kind().is_none() && RuleForm::from_rule(&r).is_none());
    }
}
