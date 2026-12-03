//! Server settings > Community: turning Community on, its overview, and turning it off.
//!
//! A server that is not a Community server shows Enable Community: a short walk-through in
//! Discord's order (the safety levels Community needs, the rules channel and the Community
//! updates channel, picked or created, then a review) that sends one PATCH on the Finish click.
//! A Community server shows its overview (rules channel, Community updates channel, safety
//! notifications channel, default notifications, description, primary language) with the page's
//! Save bar (one PATCH per Save) and Disable Community, which asks first and sends one PATCH.
//! Only an Administrator may turn Community on or off, Manage Server edits the overview. The
//! settings are read when the page opens (`CommunityCommand::CommunityGet`); the bodies are
//! live-only (api/community/enable.rs).
//!
//! The pages that only a Community server has (Onboarding, Welcome screen, Web presence) stay
//! under this nav group, below it.

use super::*;
use crate::api::community::{CommunityChange, CommunityEdit, CommunityInfo, FILTER_ALL, MAX_COMMUNITY_DESCRIPTION, VERIFICATION_LOW, community_problem};
use crate::backend::{CommunityCommand, CommunitySlot, Fetch, Reply};

/// Discord's languages with their own names.
const LOCALES: &[(&str, &str)] = &[
    ("id", "Bahasa Indonesia"), ("da", "Dansk"), ("de", "Deutsch"), ("en-GB", "English, UK"), ("en-US", "English, US"), ("es-ES", "Español"), ("es-419", "Español, LATAM"),
    ("fr", "Français"), ("hr", "Hrvatski"), ("it", "Italiano"), ("lt", "Lietuviškai"), ("hu", "Magyar"), ("nl", "Nederlands"), ("no", "Norsk"),
    ("pl", "Polski"), ("pt-BR", "Português do Brasil"), ("ro", "Română"), ("fi", "Suomi"), ("sv-SE", "Svenska"), ("vi", "Tiếng Việt"),
    ("tr", "Türkçe"), ("cs", "Čeština"), ("el", "Ελληνικά"), ("bg", "български"), ("ru", "Русский"), ("uk", "Українська"), ("hi", "हिन्दी"),
    ("th", "ไทย"), ("zh-CN", "中文"), ("ja", "日本語"), ("zh-TW", "繁體中文"), ("ko", "한국어"),
];

/// Discord's Community Guidelines (a link only; the tick is the user's).
const GUIDELINES: &str = "https://discord.com/guidelines";

/// The enable walk-through: which step, the picks.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Walk {
    step: u8,
    rules: Option<Id>,
    updates: Option<Id>,
    mentions_only: bool,
    /// The "I agree and understand" tick of Discord's Community Guidelines; Finish needs it.
    agreed: bool,
}

/// A channel being made for a pick: the channels known when it was asked for.
#[derive(Debug, Clone)]
struct Creating {
    rules: bool,
    known: Vec<Id>,
    /// The request's answer: a failure frees the pick again.
    reply: Reply,
}

#[derive(Debug, Default)]
pub(super) struct State {
    slot: Option<CommunitySlot>,
    /// The overview's edits (None = as saved) and the save on its way.
    edit: CommunityEdit,
    save: Option<Reply>,
    walk: Option<Walk>,
    creating: Option<Creating>,
    /// The Disable Community the question was asked for.
    disable: Option<Reply>,
}

/// The progress entry the page's bar watches.
fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// May I look at the page (Manage Server)?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::CommunityGet { guild_id, slot: CommunitySlot::default() }.check(state)
}

/// May I turn Community on or off (Administrator)?
fn may_toggle(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::CommunitySave { guild_id, now: Box::default(), change: Box::new(CommunityChange::Disable), reply: Reply::default() }.check(state)
}

/// Offline sample: what the cached server says, with `RUSTCORD_COMMUNITY_DEMO=off|walk` taking Community off.
fn demo(state: &AppState, guild_id: Id) -> CommunityInfo {
    let hook = std::env::var("RUSTCORD_COMMUNITY_DEMO").unwrap_or_default();
    let mut features: Vec<String> = state.guild(guild_id).map(|g| g.features.clone()).unwrap_or_default();
    features.retain(|f| f != "COMMUNITY");
    if !matches!(hook.as_str(), "off" | "walk" | "walk2" | "walk3") {
        features.push("COMMUNITY".into());
    }
    let channel = |name: &str| state.channels.values().find(|c| c.guild_id == Some(guild_id) && c.name.as_deref() == Some(name)).map(|c| c.id);
    CommunityInfo {
        features,
        verification_level: 0,
        explicit_content_filter: 1,
        rules_channel_id: state.guild(guild_id).and_then(|g| g.rules_channel_id).or_else(|| channel("rules")),
        updates_channel_id: channel("announcements"),
        alerts_channel_id: None,
        default_notifications: 1,
        description: "A workshop for people who write Rust.".into(),
        locale: "en-US".into(),
    }
}

/// Asks for the settings; offline a sample takes their place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = CommunitySlot::default();
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo(cx.state, guild_id));
        let hook = std::env::var("RUSTCORD_COMMUNITY_DEMO").unwrap_or_default();
        if let Some(step) = hook.strip_prefix("walk") {
            let step = step.parse::<u8>().map_or(0, |n| n - 1);
            let ch = text_channels(cx.state, guild_id);
            let (rules, updates) = (ch.first().map(|c| c.0), ch.get(1).map(|c| c.0));
            cx.view.server_settings_ui.community.walk = Some(Walk { step, rules: rules.filter(|_| step > 0), updates: updates.filter(|_| step > 0), mentions_only: true, agreed: false });
        }
    } else {
        cx.cmd.send(Command::Community(CommunityCommand::CommunityGet { guild_id, slot: slot.clone() }));
    }
    cx.view.server_settings_ui.community.slot = Some(slot);
}

/// Offline: what the sample looks like after `change`.
fn apply_local(info: &mut CommunityInfo, change: &CommunityChange) {
    match change {
        CommunityChange::Enable { rules, updates, mentions_only } => {
            info.features.push("COMMUNITY".into());
            (info.rules_channel_id, info.updates_channel_id) = (Some(*rules), Some(*updates));
            (info.verification_level, info.explicit_content_filter) = (info.verification_level.max(VERIFICATION_LOW), FILTER_ALL);
            if *mentions_only {
                info.default_notifications = 1;
            }
        }
        CommunityChange::Disable => info.features.retain(|f| f != "COMMUNITY"),
        CommunityChange::Edit(e) => {
            info.rules_channel_id = e.rules.or(info.rules_channel_id);
            info.updates_channel_id = e.updates.or(info.updates_channel_id);
            info.alerts_channel_id = e.alerts.unwrap_or(info.alerts_channel_id);
            info.default_notifications = e.notifications.unwrap_or(info.default_notifications);
            info.description = e.description.clone().unwrap_or_else(|| std::mem::take(&mut info.description));
            info.locale = e.locale.clone().unwrap_or_else(|| std::mem::take(&mut info.locale));
        }
    }
}

/// The text channels a rules or updates pick can be (text and announcement), by position.
fn text_channels(state: &AppState, guild_id: Id) -> Vec<(Id, String)> {
    let mut v: Vec<_> = state.channels.values().filter(|c| c.guild_id == Some(guild_id) && matches!(c.kind, ct::GUILD_TEXT | ct::GUILD_ANNOUNCEMENT)).collect();
    v.sort_by_key(|c| (c.position, c.id));
    v.into_iter().map(|c| (c.id, state.channel_name(c.id))).collect()
}

/// The channel a pick shows: "# name" or the empty text.
fn channel_label(state: &AppState, id: Option<Id>, none: &str) -> String {
    id.map_or_else(|| none.to_owned(), |c| if state.channels.contains_key(&c) { format!("# {}", state.channel_name(c)) } else { "Deleted channel".into() })
}

/// What a channel pick asked for.
enum Pick {
    Channel(Option<Id>),
    /// "Create #name for me" (one click, one new channel).
    Create,
}

/// A channel menu button. `extra` = (the name offered for a new channel, the entry
/// that clears the pick, also its label while nothing is picked).
fn channel_pick(ui: &mut egui::Ui, pal: &Pal, state: &AppState, guild_id: Id, current: Option<Id>, extra: (Option<&str>, Option<&str>), enabled: bool) -> Option<Pick> {
    let (create, none) = extra;
    let mut out = None;
    let label = channel_label(state, current, none.unwrap_or("Pick a channel"));
    let b = button(ui, pal, Btn::Secondary, &label, enabled);
    egui::Popup::menu(&b).show(|ui| {
        menu_setup(ui);
        if let Some(name) = create
            && menu_item(ui, &format!("Create # {name} for me"), MenuIcon::Icon(Icon::Plus), pal.text)
        {
            out = Some(Pick::Create);
        }
        if let Some(none) = none
            && menu_item(ui, none, MenuIcon::Glyph(""), pal.muted)
        {
            out = Some(Pick::Channel(None));
        }
        for (id, name) in text_channels(state, guild_id) {
            if menu_item(ui, &format!("# {name}"), MenuIcon::Glyph(""), pal.text) {
                out = Some(Pick::Channel(Some(id)));
            }
        }
    });
    out
}

/// One request, one click: the change goes out, its progress shows in the page's bar.
fn send(cx: &mut UiCx<'_>, guild_id: Id, change: CommunityChange) {
    let op = op(guild_id);
    if cx.state.account.begin(op) {
        cx.view.server_settings_ui.op = Some(op);
        if crate::config::offline_mode() {
            // No backend offline: the sample takes the change.
            if let Some(slot) = &cx.view.server_settings_ui.community.slot
                && let Fetch::Ready(info) = &mut *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            {
                apply_local(info, &change);
            }
            cx.state.account.ops.insert(op, OpState::Done(None));
        } else {
            let reply = Reply::default();
            let now = cx.view.server_settings_ui.community.slot.as_ref().and_then(|s| match &*s.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
                Fetch::Ready(i) => Some(i.clone()),
                _ => None,
            });
            cx.view.server_settings_ui.community.save = Some(reply.clone());
            cx.cmd.send(Command::Community(CommunityCommand::CommunitySave { guild_id, now: Box::new(now.unwrap_or_default()), change: Box::new(change), reply }));
        }
    }
}

/// The text under a safety row: what Community needs and what the server has.
fn safety_rows(info: &CommunityInfo) -> [(bool, &'static str, &'static str); 2] {
    [
        (info.verification_level >= VERIFICATION_LOW, "Verification level of at least Low", "Members need a verified email before they can send messages. Enabling Community raises it to Low if it is lower."),
        (info.explicit_content_filter >= FILTER_ALL, "Explicit media content filter for all members", "Images and videos from every member are scanned. Enabling Community turns it on for all members."),
    ]
}

pub(super) fn community(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    // The answers of the requests that came back.
    let answer = |r: &mut Option<Reply>| {
        let a = r.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        if a.is_some() {
            *r = None;
        }
        a
    };
    let (saved, disabled) = {
        let s = &mut cx.view.server_settings_ui.community;
        (answer(&mut s.save), answer(&mut s.disable))
    };
    if let Some(r) = saved.or(disabled) {
        cx.view.server_settings_ui.op = Some(op(guild_id));
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        let s = &mut cx.view.server_settings_ui.community;
        (s.edit, s.walk) = (CommunityEdit::default(), None);
        fetch(cx, guild_id);
    }
    // A channel made for a pick shows up through the gateway: pick it once it is there. A refused one frees the pick.
    if cx.view.server_settings_ui.community.creating.as_ref().is_some_and(|c| matches!(*c.reply.lock().unwrap_or_else(std::sync::PoisonError::into_inner), Some(Err(_)))) {
        cx.view.server_settings_ui.community.creating = None;
    }
    if let Some(c) = cx.view.server_settings_ui.community.creating.clone() {
        let name = if c.rules { "rules" } else { "moderator-only" };
        let new = text_channels(cx.state, guild_id).into_iter().find(|(id, n)| n == name && !c.known.contains(id));
        if let Some((id, _)) = new {
            let s = &mut cx.view.server_settings_ui.community;
            s.creating = None;
            match s.walk.as_mut() {
                Some(w) if c.rules => w.rules = Some(id),
                Some(w) => w.updates = Some(id),
                None => {}
            }
        }
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let toggle = may_toggle(cx.state, guild_id);
    let loaded = cx.view.server_settings_ui.community.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let (mut retry, mut dirty) = (false, false);
    let mut create = None;
    let mut sends: Vec<CommunityChange> = Vec::new();
    page_title(ui, theme, "Community");
    hint(ui, theme, "Community servers get tools to run a bigger server: rules, a Community updates channel, onboarding, a welcome screen and discovery.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    match &loaded {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if check.is_ok() { "Loading…" } else { "Community is only shown to people who can manage the server." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(info)) if !info.is_community() => {
            let state = &*cx.state;
            let s = &mut cx.view.server_settings_ui.community;
            match s.walk.clone() {
                None => {
                    ui.add_space(12.0);
                    ui.add(egui::Label::new(RichText::new("Enable Community").font(FontId::new(pal.heading(), crate::theme::medium_family())).color(pal.text)));
                    hint(ui, theme, "Turn this server into a Community server in three steps: check the safety levels, choose a rules channel and a Community updates channel, then finish.");
                    ui.add_space(8.0);
                    let mut b = button(ui, &pal, Btn::Primary, "Get started", toggle.is_ok());
                    if let Err(why) = toggle {
                        b = b.on_disabled_hover_text(why);
                    }
                    if b.clicked() {
                        s.walk = Some(Walk { mentions_only: true, ..Walk::default() });
                    }
                }
                Some(mut w) => {
                    let steps = ["Safety", "Channels", "Finish"];
                    ui.add_space(12.0);
                    ui.label(RichText::new(format!("Step {} of 3: {}", w.step + 1, steps[usize::from(w.step)])).font(FontId::new(pal.heading(), crate::theme::medium_family())).color(pal.text));
                    match w.step {
                        0 => {
                            hint(ui, theme, "Community servers need these two safety settings. Anything below that is not met is changed when you finish.");
                            for (ok, title, tip) in safety_rows(info) {
                                ui.add_space(6.0);
                                ui.label(RichText::new(format!("{} {title}", if ok { "Met:" } else { "Will be set:" })).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(if ok { pal.text } else { pal.muted }));
                                hint(ui, theme, tip);
                                hairline(ui, &pal);
                            }
                        }
                        1 => {
                            hint(ui, theme, "Members read the rules in the rules channel before they join in. Community updates are where Discord sends news about Community features, and where moderators read them.");
                            for (title, rules, cur) in [("Rules channel", true, w.rules), ("Community updates channel", false, w.updates)] {
                                field_label(ui, theme, title);
                                let name = if rules { "rules" } else { "moderator-only" };
                                let busy = s.creating.as_ref().is_some_and(|c| c.rules == rules);
                                match channel_pick(ui, &pal, state, guild_id, cur, ((!busy).then_some(name), None), toggle.is_ok() && !busy) {
                                    Some(Pick::Channel(c)) => {
                                        if rules { w.rules = c } else { w.updates = c }
                                    }
                                    Some(Pick::Create) => create = Some(rules),
                                    None => {}
                                }
                                if busy {
                                    hint(ui, theme, "Creating the channel…");
                                }
                            }
                            ui.add_space(8.0);
                            if let Some(v) = switch_row(ui, &pal, "Default to mentions only", "New members get notifications only when someone mentions them. Recommended for bigger servers.", w.mentions_only, true) {
                                w.mentions_only = v;
                            }
                        }
                        _ => {
                            hint(ui, theme, "This is what turning on Community does:");
                            let list = [
                                {
                                    let now = ["None", "Low", "Medium", "High", "Highest"][usize::from(info.verification_level.min(4))];
                                    if info.verification_level >= VERIFICATION_LOW { format!("Verification level stays at {now}.") } else { format!("Verification level is raised from {now} to Low.") }
                                },
                                "The explicit media content filter scans all members.".to_owned(),
                                format!("Rules: {}", channel_label(state, w.rules, "no channel")),
                                format!("Community updates: {}", channel_label(state, w.updates, "no channel")),
                                format!("Default notifications: {}", if w.mentions_only { "Only @mentions" } else { "stay as they are" }),
                            ];
                            for line in list {
                                ui.label(RichText::new(format!("•  {line}")).color(pal.text));
                            }
                            ui.add_space(8.0);
                            crate::ui::server_menu::check_row(ui, &pal, "I agree and understand Discord's Community Guidelines", &mut w.agreed, toggle.is_ok());
                            ui.add(egui::Hyperlink::from_label_and_url(RichText::new("Read the Community Guidelines").size(pal.meta()), GUIDELINES).open_in_new_tab(true)).on_hover_text("Opens Discord's own page");
                        }
                    }
                    ui.add_space(12.0);
                    let change = w.rules.zip(w.updates).map(|(rules, updates)| CommunityChange::Enable { rules, updates, mentions_only: w.mentions_only });
                    let problem = match &change {
                        Some(c) => community_problem(c).map(str::to_owned).or_else(|| (w.step >= 2 && !w.agreed).then(|| "Agree to the Community Guidelines to finish.".to_owned())),
                        None => (w.step >= 1).then(|| "Pick a rules channel and a Community updates channel.".to_owned()),
                    };
                    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
                    let pending = matches!(status, Some(OpState::Pending));
                    if let Some(OpState::Failed(e)) = &status {
                        error_text(ui, theme, e);
                    }
                    let (mut back, mut next, mut finish, mut cancel) = (false, false, false, false);
                    ui.horizontal(|ui| {
                        back = w.step > 0 && button(ui, &pal, Btn::Secondary, "Back", !pending).clicked();
                        if w.step < 2 {
                            let can_next = w.step == 0 || (w.rules.is_some() && w.updates.is_some());
                            next = button(ui, &pal, Btn::Primary, "Next", can_next && toggle.is_ok()).clicked();
                        } else {
                            let mut b = button(ui, &pal, Btn::Primary, if pending { "Enabling…" } else { "Finish" }, !pending && problem.is_none() && change.is_some() && toggle.is_ok());
                            if let Some(p) = &problem {
                                b = b.on_disabled_hover_text(p);
                            }
                            finish = b.clicked();
                        }
                        cancel = button(ui, &pal, Btn::Ghost, "Cancel", !pending).clicked();
                    });
                    if let Some(p) = problem.as_deref().filter(|_| w.step == 1) {
                        hint(ui, theme, p);
                    }
                    let s = &mut cx.view.server_settings_ui.community;
                    if back {
                        w.step -= 1;
                    }
                    if next {
                        w.step += 1;
                    }
                    s.walk = if cancel { None } else { Some(w) };
                    if cancel {
                        s.creating = None;
                    }
                    if finish && let Some(c) = change {
                        sends.push(c);
                    }
                }
            }
        }
        Some(Fetch::Ready(info)) => {
            let state = &*cx.state;
            let can = check.is_ok();
            let s = &mut cx.view.server_settings_ui.community;
            let e = &mut s.edit;
            ui.add_space(8.0);
            let channel_row = |ui: &mut egui::Ui, title: &str, tip: &str, saved: Option<Id>, draft: &mut Option<Id>, none: Option<&str>| -> Option<Pick> {
                field_label(ui, theme, title);
                hint(ui, theme, tip);
                let pick = channel_pick(ui, &pal, state, guild_id, draft.or(saved), (None, none), can);
                if let Some(Pick::Channel(c)) = &pick {
                    *draft = c.filter(|c| Some(*c) != saved);
                }
                pick
            };
            let mut rules = e.rules;
            channel_row(ui, "Rules channel", "Where the rules of the server are written.", info.rules_channel_id, &mut rules, None);
            e.rules = rules;
            let mut updates = e.updates;
            channel_row(ui, "Community updates channel", "Where Discord sends news about Community features.", info.updates_channel_id, &mut updates, None);
            e.updates = updates;
            field_label(ui, theme, "Safety notifications channel");
            hint(ui, theme, "Where raid and DM spam alerts go.");
            let alerts = e.alerts.unwrap_or(info.alerts_channel_id);
            if let Some(Pick::Channel(c)) = channel_pick(ui, &pal, state, guild_id, alerts, (None, Some("No channel")), can) {
                e.alerts = (c != info.alerts_channel_id).then_some(c);
            }
            field_label(ui, theme, "Default notification settings");
            hint(ui, theme, "What new members get until they choose for themselves.");
            let cur = e.notifications.unwrap_or(info.default_notifications);
            for (v, label) in [(0u8, "All messages"), (1, "Only @mentions")] {
                if radio_row(ui, &pal, label, cur == v, can).clicked() {
                    set(&mut e.notifications, info.default_notifications, v);
                }
            }
            field_label(ui, theme, "Description");
            hint(ui, theme, "Shown when people find the server.");
            text_field(ui, &mut e.description, &info.description, MAX_COMMUNITY_DESCRIPTION, 3, can);
            field_label(ui, theme, "Primary language");
            let cur = e.locale.clone().unwrap_or_else(|| info.locale.clone());
            let shown = LOCALES.iter().find(|(c, _)| *c == cur).map_or(cur.as_str(), |l| l.1).to_owned();
            egui::ComboBox::from_id_salt("community_locale").selected_text(shown).width(ui.available_width().min(400.0)).icon(super::super::user_settings::combo_icon).show_ui(ui, |ui| {
                for (code, name) in LOCALES {
                    if ui.add_enabled(can, egui::Button::selectable(cur == *code, *name)).clicked() {
                        set(&mut e.locale, info.locale.clone(), (*code).to_owned());
                    }
                }
            });
            dirty = !e.is_empty();
            // Disable Community: asks first.
            section(ui, theme, "Disable Community");
            hint(ui, theme, "Takes away the Community tools: discovery, onboarding, the welcome screen and the rules and updates channels' special role. Your channels and members stay.");
            let mut b = danger_button(ui, &pal, "Disable Community", toggle.is_ok());
            if let Err(why) = toggle {
                b = b.on_disabled_hover_text(why);
            }
            if b.clicked() {
                let reply = Reply::default();
                s.disable = Some(reply.clone());
                cx.view.confirm("Disable Community?", "This server stops being a Community server. Discovery, onboarding, the welcome screen and the other Community tools stop working until you turn Community on again.", "Disable Community", Command::Community(CommunityCommand::CommunitySave { guild_id, now: Box::new(info.clone()), change: Box::new(CommunityChange::Disable), reply }));
            }
            ui.add_space(24.0);
        }
    }
    if let Some(rules) = create {
        let known: Vec<Id> = text_channels(cx.state, guild_id).into_iter().map(|(id, _)| id).collect();
        let reply = Reply::default();
        cx.view.server_settings_ui.community.creating = Some(Creating { rules, known, reply: reply.clone() });
        let name = if rules { "rules" } else { "moderator-only" };
        if crate::config::offline_mode() {
            let id = Id(guild_id.0 + 900 + u64::from(rules));
            cx.state.channels.insert(id, crate::model::Channel { id, kind: ct::GUILD_TEXT, guild_id: Some(guild_id), name: Some(name.into()), ..Default::default() });
        } else {
            cx.cmd.send(Command::Community(CommunityCommand::CreateChannel { guild_id, name: name.into(), kind: ct::GUILD_TEXT, parent_id: None, private: !rules, reply: Some(reply) }));
        }
    }
    for change in sends {
        send(cx, guild_id, change);
    }
    // The overview's bar: one PATCH with the changed fields.
    let edit = cx.view.server_settings_ui.community.edit.clone();
    // Rules and updates must differ after the save, not only among the changed fields.
    let same = match &loaded {
        Some(Fetch::Ready(i)) if edit.rules.is_some() || edit.updates.is_some() => {
            let (r, u) = (edit.rules.or(i.rules_channel_id), edit.updates.or(i.updates_channel_id));
            r.is_some() && r == u
        }
        _ => false,
    };
    let why = community_problem(&CommunityChange::Edit(edit.clone())).or(same.then_some("The rules and the Community updates need two different channels."));
    let bar = if cx.view.server_settings_ui.community.walk.is_none() { save_bar(ui, cx, dirty, why) } else { None };
    match bar {
        Some(true) => send(cx, guild_id, CommunityChange::Edit(edit)),
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.community.edit = CommunityEdit::default();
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
    fn the_page_is_for_managers_and_the_switch_for_administrators() {
        let none = AppState::default();
        assert!(allowed(&none, Id(1)).is_err() && may_toggle(&none, Id(1)).is_err());
    }

    #[test]
    fn the_sample_follows_what_a_change_would_do() {
        let mut i = CommunityInfo { verification_level: 0, explicit_content_filter: 0, ..Default::default() };
        apply_local(&mut i, &CommunityChange::Enable { rules: Id(1), updates: Id(2), mentions_only: true });
        assert!(i.is_community());
        assert_eq!((i.verification_level, i.explicit_content_filter, i.default_notifications), (1, 2, 1));
        assert_eq!((i.rules_channel_id, i.updates_channel_id), (Some(Id(1)), Some(Id(2))));
        apply_local(&mut i, &CommunityChange::Edit(CommunityEdit { alerts: Some(Some(Id(5))), description: Some("x".into()), ..Default::default() }));
        assert_eq!((i.alerts_channel_id, i.description.as_str(), i.locale.as_str()), (Some(Id(5)), "x", ""));
        apply_local(&mut i, &CommunityChange::Disable);
        assert!(!i.is_community());
    }

    #[test]
    fn the_safety_rows_say_what_is_met() {
        let met = |level, filter| safety_rows(&CommunityInfo { verification_level: level, explicit_content_filter: filter, ..Default::default() }).map(|r| r.0);
        assert_eq!(met(0, 0), [false, false]);
        assert_eq!(met(1, 2), [true, true]);
        assert_eq!(met(4, 1), [true, false]);
    }

    #[test]
    fn the_list_has_every_language_discord_offers() {
        // Discord's 32 locales (docs.discord.com, Locales).
        let discord = ["id", "da", "de", "en-GB", "en-US", "es-ES", "es-419", "fr", "hr", "it", "lt", "hu", "nl", "no", "pl", "pt-BR", "ro", "fi", "sv-SE", "vi", "tr", "cs", "el", "bg", "ru", "uk", "hi", "th", "zh-CN", "ja", "zh-TW", "ko"];
        for code in discord {
            assert!(LOCALES.iter().any(|l| l.0 == code), "{code} is missing");
        }
        assert_eq!(LOCALES.len(), discord.len());
    }

    #[test]
    fn every_language_has_a_code_and_a_name_once() {
        for (i, (code, name)) in LOCALES.iter().enumerate() {
            assert!(!code.is_empty() && !name.is_empty());
            assert!(!LOCALES[i + 1..].iter().any(|l| l.0 == *code), "{code} twice");
        }
    }
}
