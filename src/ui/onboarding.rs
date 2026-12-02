//! Community onboarding as a member sees it: the questions a server asks when you join (a
//! dialog over the server you just joined) and Channels & roles, the same questions again from
//! the entry above the channel list, with Browse channels listing what the server shows by
//! default and what each answer adds. Every request is one click or one join: the questions are
//! fetched when the dialog opens (`CommunityCommand::Onboarding`), the answers are sent once,
//! when I press Finish or Save (`SaveOnboarding`); nothing is answered for me. The Server guide
//! (`guide`) lives beside it.
//! Test hook: `RUSTCORD_NAV_DEMO=onboarding` (Channels & roles), `onboarding-join` (the join
//! dialog), `onboarding-browse` (Browse channels): fixture questions in the open server, nothing sent.

mod guide;
mod welcome;

pub use guide::{entry_shown as guide_entry_shown, open_guide, show_guide};

use super::icons::{self, Icon};
use super::images::ImageCache;
use super::messages::{Btn, Pal, button, focus_ring, paint_checkbox, paint_radio};
use super::{UiCx, one_line, semibold};
use crate::api::cdn;
use crate::api::community::{Choice, Onboarding, Prompt, answer_problem, answers_body};
use crate::backend::{Command, CommunityCommand, Fetch, OnboardingSlot, Reply};
use crate::model::Id;
use egui::{Align2, FontId, Rect, Role, Sense, Stroke, Vec2, WidgetInfo, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    /// Just joined: the questions asked while joining, Finish or Skip.
    Joining,
    /// Channels & roles: all questions, Save.
    #[default]
    Settings,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Questions,
    Browse,
}

/// The open dialog (egui memory, one at a time).
#[derive(Clone, Default)]
struct Dialog {
    guild_id: Id,
    mode: Mode,
    page: Page,
    slot: OnboardingSlot,
    onboarding: Option<Onboarding>,
    /// The options I had picked when the dialog loaded; None until they arrive.
    saved: Option<HashSet<Id>>,
    picks: HashSet<Id>,
    load_error: Option<String>,
    answers_error: Option<String>,
    saving: Option<Reply>,
    save_error: Option<String>,
    /// Saved: the dialog goes after this pass.
    done: bool,
}

fn dialog_id() -> egui::Id {
    egui::Id::unique("rc_onboarding_dialog")
}

fn known_id() -> egui::Id {
    egui::Id::unique("rc_onboarding_known")
}

fn seen_id() -> egui::Id {
    egui::Id::unique("rc_onboarding_seen")
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does the server list this feature (GUILD_ONBOARDING, GUILD_SERVER_GUIDE): the cheap check
/// before the first click.
fn has_feature(cx: &UiCx<'_>, guild_id: Id, feature: &str) -> bool {
    cx.state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == feature))
}

/// Does the Channels & roles entry show for this server: a community whose onboarding is not
/// known to be empty (a first click finds out).
pub fn entry_shown(ctx: &egui::Context, cx: &UiCx<'_>, guild_id: Id) -> bool {
    has_feature(cx, guild_id, "GUILD_ONBOARDING") && !known_hidden(ctx, known_id(), guild_id)
}

/// Has a click on this entry found nothing behind it (`keep_known` false) for the server?
fn known_hidden(ctx: &egui::Context, id: egui::Id, guild_id: Id) -> bool {
    ctx.data(|d| d.get_temp::<HashMap<Id, bool>>(id)).is_some_and(|m| m.get(&guild_id) == Some(&false))
}

/// Remembers for the session whether an entry has anything behind it.
fn keep_known(ctx: &egui::Context, id: egui::Id, guild_id: Id, useful: bool) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<HashMap<Id, bool>>(id).insert(guild_id, useful));
}

/// Opens the dialog and asks for the questions and my answers (two requests, one per part).
pub fn open(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    start(ctx, cx, guild_id, Mode::Settings, Page::Questions);
}

/// Same dialog, on the Browse channels tab (`<id:browse>`).
pub fn open_browse(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    start(ctx, cx, guild_id, Mode::Settings, Page::Browse);
}

fn start(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, mode: Mode, page: Page) {
    let slot = OnboardingSlot::default();
    cx.cmd.send(Command::Community(CommunityCommand::Onboarding { guild_id, slot: slot.clone() }));
    let d = Dialog { guild_id, mode, page, slot, onboarding: None, saved: None, picks: HashSet::new(), load_error: None, answers_error: None, saving: None, save_error: None, done: false };
    ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
}

/// The guild ids of the last pass and whether one of them is new now and open: a server I just
/// joined. The first pass (the list still filling) and servers that are not communities never count.
fn joined_now(before: &[Id], now: &[Id], selected: Option<Id>) -> Option<Id> {
    let g = selected?;
    (!before.is_empty() && now.contains(&g) && !before.contains(&g)).then_some(g)
}

/// Every pass: a server that just appeared and is open asks its new member the questions.
fn watch_joins(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let now: Vec<Id> = cx.state.guilds.iter().map(|g| g.id).collect();
    let before = ctx.data_mut(|d| d.get_temp_mut_or_insert_with::<Vec<Id>>(seen_id(), Vec::new).clone());
    if before == now {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(seen_id(), now.clone()));
    if let Some(g) = joined_now(&before, &now, cx.state.selected_guild) {
        if has_feature(cx, g, "GUILD_ONBOARDING") {
            start(ctx, cx, g, Mode::Joining, Page::Questions);
        }
        welcome::on_join(ctx, cx, g);
    }
}

/// What the dialogs of this module draw, once per pass after the page.
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    watch_joins(ctx, cx);
    demo(ctx, cx);
    dialog(ctx, cx);
    // After the join questions: the welcome screen waits while they are open.
    let questions_open = ctx.data(|m| m.get_temp::<Dialog>(dialog_id())).is_some_and(|d| d.mode == Mode::Joining);
    welcome::show_welcome(ctx, cx, questions_open);
    show_guide(ctx, cx);
}

enum Act {
    Primary,
    Close,
    Browse,
    Back,
}

fn poll(ctx: &egui::Context, cx: &mut UiCx<'_>, d: &mut Dialog) {
    let (questions, answers) = {
        let mut v = lock(&d.slot);
        (std::mem::take(&mut v.onboarding), std::mem::take(&mut v.answers))
    };
    match questions {
        Fetch::Ready(o) => {
            keep_known(ctx, known_id(), d.guild_id, o.is_useful());
            d.onboarding = Some(o);
        }
        Fetch::Failed(e) => d.load_error = Some(e),
        Fetch::Loading => {}
    }
    match answers {
        Fetch::Ready(ids) => {
            let set: HashSet<Id> = ids.into_iter().collect();
            d.picks.clone_from(&set);
            d.saved = Some(set);
        }
        Fetch::Failed(e) => d.answers_error = Some(e),
        Fetch::Loading => {}
    }
    if let Some(reply) = d.saving.clone()
        && let Some(r) = lock(&reply).take()
    {
        d.saving = None;
        match r {
            Ok(()) => {
                d.saved = Some(d.picks.clone());
                cx.view.toast(if d.mode == Mode::Joining { "Welcome aboard" } else { "Your channels and roles are saved" }, false);
                d.done = true;
            }
            Err(e) => d.save_error = Some(e),
        }
    }
}

/// The questions the open page asks.
fn asked(o: &Onboarding, mode: Mode) -> Vec<&Prompt> {
    if mode == Mode::Joining { o.joining() } else { o.questions() }
}

/// Do two answer sets differ among the options of these questions?
fn changed(questions: &[&Prompt], saved: &HashSet<Id>, picks: &HashSet<Id>) -> bool {
    questions.iter().flat_map(|p| &p.options).any(|c| saved.contains(&c.id) != picks.contains(&c.id))
}

fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(mut d) = ctx.data_mut(|m| m.remove_temp::<Dialog>(dialog_id())) else { return };
    if cx.state.selected_guild != Some(d.guild_id) {
        return;
    }
    poll(ctx, cx, &mut d);
    if d.done {
        return;
    }
    // The join dialog waits for its questions and stays away from servers that ask nothing.
    if d.mode == Mode::Joining {
        match &d.onboarding {
            None if d.load_error.is_none() => return keep(ctx, d),
            Some(o) if !o.enabled || o.joining().is_empty() => return,
            None => return,
            Some(_) => {}
        }
    }
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let name = cx.state.guild(d.guild_id).map(|g| g.name.clone()).unwrap_or_default();
    let title = match (d.mode, d.page) {
        (Mode::Joining, _) => format!("Welcome to {name}"),
        (_, Page::Questions) => "Channels & roles".to_owned(),
        (_, Page::Browse) => "Browse channels".to_owned(),
    };
    let mut again = false;
    let resp = crate::ui::dialog(ctx, &theme, "rc_onboarding", 520.0, &title, |ui| {
        if let Some(e) = d.load_error.clone() {
            crate::ui::server_menu::error_text(ui, &theme, &e);
            again = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
            return None;
        }
        let Some(o) = d.onboarding.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new("Loading").color(pal.muted));
            });
            return None;
        };
        if !o.is_useful() {
            ui.add_space(8.0);
            ui.add(egui::Label::new(egui::RichText::new("Nothing to set up here").font(semibold(pal.heading())).color(pal.text)).selectable(false));
            crate::ui::dialog_text(ui, &theme, "This server has no onboarding questions or default channels.");
            return None;
        }
        match d.page {
            Page::Questions => questions_page(ui, cx, &pal, &mut d, &o),
            Page::Browse => browse_page(ui, cx, &pal, &d, &o),
        }
    });
    if again {
        start(ctx, cx, d.guild_id, d.mode, d.page);
        return;
    }
    match resp.inner {
        Some(Act::Primary) => {
            if let Some(o) = d.onboarding.clone() {
                let q = asked(&o, d.mode);
                if d.mode == Mode::Joining && !changed(&q, &HashSet::new(), &d.picks) {
                    return;
                }
                let reply = Reply::default();
                let body = answers_body(&q, &d.picks, u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or_default());
                cx.cmd.send(Command::Community(CommunityCommand::SaveOnboarding { guild_id: d.guild_id, body, reply: reply.clone() }));
                d.saving = Some(reply);
                d.save_error = None;
            }
        }
        Some(Act::Browse) => d.page = Page::Browse,
        Some(Act::Back) => d.page = Page::Questions,
        Some(Act::Close) => return,
        None => {}
    }
    if !resp.should_close() {
        keep(ctx, d);
    }
}

fn keep(ctx: &egui::Context, d: Dialog) {
    ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
}

fn questions_page(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, d: &mut Dialog, o: &Onboarding) -> Option<Act> {
    let q = asked(o, d.mode);
    let theme = cx.theme.clone();
    if d.mode == Mode::Joining {
        crate::ui::dialog_text(ui, &theme, "Answer a few questions to set up the channels and roles you see. You can change them later under Channels & roles.");
    } else if q.is_empty() {
        crate::ui::dialog_text(ui, &theme, "This server asks no questions. Browse channels shows what it lists for everyone.");
    }
    // Answers I could not load are not replaced blindly: saving stays off (a new member has none).
    let blind = d.mode == Mode::Settings && d.saved.is_none();
    let loading = blind && d.answers_error.is_none();
    if blind && let Some(e) = &d.answers_error {
        crate::ui::server_menu::error_text(ui, &theme, &format!("Your earlier answers could not be loaded, so saving is off. {e}"));
    }
    for p in &q {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(egui::RichText::new(&p.title).font(semibold(pal.heading())).color(pal.text)).selectable(false));
            if p.required {
                ui.add(egui::Label::new(egui::RichText::new("Required").size(pal.meta()).color(pal.muted)).selectable(false));
            }
        });
        let hint = if p.single_select { "Choose one" } else { "Choose any that fit" };
        ui.add(egui::Label::new(egui::RichText::new(hint).size(pal.meta()).color(pal.muted)).selectable(false));
        ui.add_space(2.0);
        for c in &p.options {
            let on = d.picks.contains(&c.id);
            let tip = effects(cx, d.guild_id, c);
            // Earlier answers still on their way would overwrite a tick: clicks wait for them.
            if option_row(ui, cx.images, pal, c, on, p.single_select, &tip) && !loading {
                if p.single_select {
                    for other in &p.options {
                        d.picks.remove(&other.id);
                    }
                }
                if on && !(p.single_select && p.required) {
                    d.picks.remove(&c.id);
                } else {
                    d.picks.insert(c.id);
                }
            }
        }
    }
    if d.mode == Mode::Settings {
        ui.add_space(12.0);
        if button(ui, pal, Btn::Secondary, "Browse channels", true).clicked() {
            return Some(Act::Browse);
        }
    }
    if let Some(e) = &d.save_error {
        ui.add_space(4.0);
        crate::ui::server_menu::error_text(ui, &theme, e);
    }
    let problem = answer_problem(&q, &d.picks);
    let dirty = match &d.saved {
        Some(saved) => changed(&q, saved, &d.picks),
        None => !d.picks.is_empty(),
    };
    let busy = d.saving.is_some();
    let (action, can) = match d.mode {
        Mode::Joining => ("Finish", problem.is_none() && !busy),
        Mode::Settings => ("Save", problem.is_none() && dirty && !busy && !blind),
    };
    ui.add_space(8.0);
    crate::ui::dialog_footer(ui, |ui| {
        let primary = button(ui, pal, Btn::Primary, if busy { "Saving" } else { action }, can);
        let primary = match (&problem, busy) {
            (Some(why), _) => primary.on_hover_text(why),
            (None, true) => primary.on_hover_text("Sending your answers"),
            _ => primary,
        };
        if primary.clicked() {
            return Some(Act::Primary);
        }
        let close = if d.mode == Mode::Joining { "Skip" } else { "Cancel" };
        button(ui, pal, Btn::Ghost, close, !busy).clicked().then_some(Act::Close)
    })
}

/// "Gives you the role Gamer. Adds #rust, #go." for the hover text of an option.
fn effects(cx: &UiCx<'_>, guild_id: Id, c: &Choice) -> String {
    let roles: Vec<String> = c.role_ids.iter().filter_map(|r| cx.state.guild(guild_id)?.roles.iter().find(|x| x.id == *r).map(|x| x.name.clone())).collect();
    let channels: Vec<String> = c.channel_ids.iter().filter(|ch| cx.state.channels.contains_key(ch)).map(|ch| format!("#{}", cx.state.channel_name(*ch))).collect();
    effect_text(&roles, &channels)
}

fn effect_text(roles: &[String], channels: &[String]) -> String {
    let mut parts = Vec::new();
    if !roles.is_empty() {
        parts.push(format!("Gives you {}", roles.join(", ")));
    }
    if !channels.is_empty() {
        parts.push(format!("Adds {}", channels.join(", ")));
    }
    parts.join(". ")
}

/// An emoji of an option at `c`: the custom image, or the unicode text.
fn paint_emoji(ui: &egui::Ui, images: &mut ImageCache, emoji: (Option<Id>, Option<&str>), c: egui::Pos2, pal: &Pal) {
    match emoji {
        (Some(id), _) => {
            if let Some(tex) = images.get(ui.ctx(), &cdn::emoji_url(id, false, 48), 48, false) {
                egui::Image::from_texture(tex).paint_at(ui, Rect::from_center_size(c, Vec2::splat(24.0)));
            }
        }
        (None, Some(n)) if super::pickers::drawable(ui.ctx(), n) => {
            ui.painter().text(c, Align2::CENTER_CENTER, n, FontId::proportional(20.0), pal.text);
        }
        _ => {}
    }
}

/// One option as a row: box or radio, its emoji, title and description. True when clicked.
fn option_row(ui: &mut egui::Ui, images: &mut ImageCache, pal: &Pal, c: &Choice, on: bool, single: bool, tip: &str) -> bool {
    let has_emoji = c.emoji() != (None, None);
    let left = 16.0 + 20.0 + 12.0 + if has_emoji { 32.0 } else { 0.0 };
    let width = ui.available_width();
    let wrap = (width - left - 16.0).max(40.0);
    let title = ui.painter().layout(c.title.clone(), semibold(pal.ui()), pal.text, wrap);
    let desc = c.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(|d| ui.painter().layout(d.to_owned(), FontId::proportional(pal.meta()), pal.muted, wrap));
    let h = (title.size().y + desc.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 20.0).max(44.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let radius = f32::from(pal.radius);
    let fill = if on { pal.tk.selected } else if resp.hovered() { pal.tk.hover } else { pal.tk.raised };
    ui.painter().rect_filled(rect, radius, fill);
    let edge = if on { Stroke::new(1.5, pal.tk.accent) } else { Stroke::new(1.0, pal.tk.rule) };
    ui.painter().rect_stroke(rect, radius, edge, egui::StrokeKind::Inside);
    let mark = Rect::from_center_size(pos2(rect.left() + 16.0 + 10.0, rect.center().y), Vec2::splat(20.0));
    if single {
        paint_radio(ui.painter(), pal, mark, on);
    } else {
        paint_checkbox(ui.painter(), &pal.tk, mark, on, radius / 2.0);
    }
    if has_emoji {
        paint_emoji(ui, images, c.emoji(), pos2(mark.right() + 12.0 + 12.0, rect.center().y), pal);
    }
    let text_h = title.size().y + desc.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let top = rect.center().y - text_h / 2.0;
    let x = rect.left() + left;
    let below = title.size().y + 2.0;
    ui.painter().galley(pos2(x, top), title, pal.text);
    if let Some(g) = desc {
        ui.painter().galley(pos2(x, top + below), g, pal.muted);
    }
    if resp.has_focus() {
        focus_ring(ui, pal, rect, radius);
    }
    let label = c.title.clone();
    resp.widget_info(|| WidgetInfo::selected(if single { Role::RadioButton } else { Role::CheckBox }, true, on, &label));
    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One channel of Browse channels.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Why<'a> {
    /// Every member sees it.
    Default,
    /// Added by answers I gave.
    Picked(Vec<&'a str>),
    /// Added by answers I have not given.
    Offered(Vec<&'a str>),
}

/// The channels Browse channels lists: the default ones, then those some answer adds, split by
/// whether I gave that answer. Each only once, in the server's order.
fn browse_rows<'a>(o: &'a Onboarding, picks: &HashSet<Id>) -> Vec<(Id, Why<'a>)> {
    let mut rows: Vec<(Id, Why<'a>)> = o.default_channel_ids.iter().map(|c| (*c, Why::Default)).collect();
    for (ch, titles) in o.option_channels() {
        if rows.iter().any(|(id, _)| *id == ch) {
            continue;
        }
        let given: Vec<&str> = o.prompts.iter().flat_map(|p| &p.options).filter(|c| picks.contains(&c.id) && c.channel_ids.contains(&ch)).map(|c| c.title.as_str()).collect();
        rows.push((ch, if given.is_empty() { Why::Offered(titles) } else { Why::Picked(given) }));
    }
    rows
}

fn browse_page(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, d: &Dialog, o: &Onboarding) -> Option<Act> {
    let theme = cx.theme.clone();
    crate::ui::dialog_text(ui, &theme, "The default channels are for everyone. The others come with your answers: change them under Channels & roles.");
    ui.add_space(6.0);
    let rows = browse_rows(o, &d.picks);
    let mut go = None;
    for (heading, filter) in [("Default channels", 0), ("From your answers", 1), ("Add with an answer", 2)] {
        let part: Vec<&(Id, Why)> = rows.iter().filter(|(_, w)| matches!((w, filter), (Why::Default, 0) | (Why::Picked(_), 1) | (Why::Offered(_), 2))).collect();
        if part.is_empty() {
            continue;
        }
        ui.add_space(6.0);
        ui.add(egui::Label::new(egui::RichText::new(heading).font(semibold(pal.heading())).color(pal.text)).selectable(false));
        for (id, why) in part {
            if channel_row(ui, cx, pal, *id, why) {
                go = Some(*id);
            }
        }
    }
    if let Some(id) = go {
        open_chat(cx, id);
        return Some(Act::Close);
    }
    ui.add_space(8.0);
    crate::ui::dialog_footer(ui, |ui| {
        if button(ui, pal, Btn::Primary, "Done", true).clicked() {
            return Some(Act::Close);
        }
        button(ui, pal, Btn::Secondary, "Change answers", true).clicked().then_some(Act::Back)
    })
}

/// A channel row of Browse channels: its icon and name, what adds it on the right. True when
/// clicked (a channel I can see opens).
fn channel_row(ui: &mut egui::Ui, cx: &UiCx<'_>, pal: &Pal, id: Id, why: &Why) -> bool {
    let known = cx.state.channels.get(&id);
    let can = known.is_some() && cx.state.can_view(id);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), if can { Sense::click() } else { Sense::hover() });
    if can && resp.hovered() {
        ui.painter().rect_filled(rect, f32::from(pal.radius), pal.tk.hover);
    }
    let color = if can { pal.text } else { pal.muted };
    let icon = known.map_or(Icon::Text, |ch| icons::of(ch, cx.state).0);
    icons::paint(ui.painter(), icon, Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(18.0)), color, pal.tk.raised);
    let name = if known.is_some() { cx.state.channel_name(id) } else { "A channel you can't see".to_owned() };
    let note = match why {
        Why::Default => String::new(),
        Why::Picked(t) => t.join(", "),
        Why::Offered(t) => t.join(", "),
    };
    let right = if note.is_empty() { 0.0 } else { (rect.width() * 0.4).min(200.0) };
    if !note.is_empty() {
        let g = one_line(ui, note.clone(), FontId::proportional(pal.meta()), pal.muted, right);
        ui.painter().galley(pos2(rect.right() - 12.0 - g.size().x, rect.center().y - g.size().y / 2.0), g, pal.muted);
    }
    let g = one_line(ui, name.clone(), FontId::proportional(pal.ui()), color, rect.width() - 44.0 - right - 12.0);
    ui.painter().galley(pos2(rect.left() + 36.0, rect.center().y - g.size().y / 2.0), g, color);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, can, &name));
    let resp = if can { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_text("You can't see this channel yet.") };
    can && resp.clicked()
}

/// Opens a channel's chat. Never joins a call: a voice or stage row shows its text chat.
pub(super) fn open_chat(cx: &mut UiCx<'_>, id: Id) {
    cx.state.select_channel(id);
    cx.view.settings_open = false;
}

/// Fixture questions for the offline hooks (nothing is sent).
fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let on = |f: &str| super::sidebar::nav_demo(f);
    if !(on("onboarding") || on("onboarding-join") || on("onboarding-browse")) {
        return;
    }
    let Some(guild_id) = cx.state.selected_guild else { return };
    ONCE.call_once(|| {
        let channels: Vec<Id> = cx.state.channels.values().filter(|c| c.guild_id == Some(guild_id) && c.is_text_chat()).map(|c| c.id).collect();
        let roles: Vec<Id> = cx.state.guild(guild_id).map(|g| g.roles.iter().map(|r| r.id).filter(|r| *r != guild_id).take(2).collect()).unwrap_or_default();
        let pick = |i: usize| channels.get(i).copied().into_iter().collect::<Vec<_>>();
        let option = |id: u64, title: &str, desc: Option<&str>, emoji: &str, ch: Vec<Id>, roles: Vec<Id>| Choice {
            id: Id(id),
            title: title.to_owned(),
            description: desc.map(str::to_owned),
            emoji_name: Some(emoji.to_owned()),
            channel_ids: ch,
            role_ids: roles,
            ..Default::default()
        };
        let o = Onboarding {
            guild_id,
            enabled: true,
            default_channel_ids: channels.iter().copied().take(2).collect(),
            prompts: vec![
                Prompt {
                    id: Id(9_100),
                    title: "What do you want to do here?".into(),
                    required: true,
                    in_onboarding: true,
                    options: vec![
                        option(9_101, "Write Rust", Some("Help channels, code review and the weekly challenge."), "🦀", pick(2), roles.iter().copied().take(1).collect()),
                        option(9_102, "Talk about games", None, "🎮", pick(3), Vec::new()),
                        option(9_103, "Just look around", Some("You will see the channels everybody sees."), "👀", Vec::new(), Vec::new()),
                    ],
                    ..Default::default()
                },
                Prompt {
                    id: Id(9_200),
                    title: "Which pings do you want?".into(),
                    single_select: true,
                    in_onboarding: true,
                    options: vec![option(9_201, "Announcements only", None, "📣", pick(4), Vec::new()), option(9_202, "Everything", None, "🔔", pick(5), roles.iter().copied().skip(1).collect())],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        keep_known(ctx, known_id(), guild_id, true);
        // The fixture's server has no onboarding: give it the feature so the entry shows.
        if let Some(g) = cx.state.guilds.iter_mut().find(|g| g.id == guild_id) {
            g.features.push("GUILD_ONBOARDING".into());
        }
        let (mode, page) = if on("onboarding-join") { (Mode::Joining, Page::Questions) } else if on("onboarding-browse") { (Mode::Settings, Page::Browse) } else { (Mode::Settings, Page::Questions) };
        let picks: HashSet<Id> = if mode == Mode::Settings { [Id(9_102)].into() } else { HashSet::new() };
        let d = Dialog { guild_id, mode, page, slot: OnboardingSlot::default(), onboarding: Some(o), saved: Some(picks.clone()), picks, load_error: None, answers_error: None, saving: None, save_error: None, done: false };
        ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn onboarding() -> Onboarding {
        let opt = |id: u64, t: &str, ch: &[u64]| Choice { id: Id(id), title: t.into(), channel_ids: ch.iter().map(|c| Id(*c)).collect(), ..Default::default() };
        Onboarding {
            enabled: true,
            default_channel_ids: vec![Id(1), Id(2)],
            prompts: vec![
                Prompt { id: Id(10), title: "Q1".into(), in_onboarding: true, options: vec![opt(11, "Rust", &[3, 1]), opt(12, "Go", &[4])], ..Default::default() },
                Prompt { id: Id(20), title: "Q2".into(), options: vec![opt(21, "Yes", &[3])], ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn a_new_open_server_is_a_join_and_the_first_pass_is_not() {
        let (a, b) = (Id(1), Id(2));
        assert_eq!(joined_now(&[a], &[a, b], Some(b)), Some(b));
        assert_eq!(joined_now(&[a], &[a, b], Some(a)), None, "I was already in the open one");
        assert_eq!(joined_now(&[a], &[a, b], None), None);
        assert_eq!(joined_now(&[], &[a, b], Some(b)), None, "the list was still filling");
        assert_eq!(joined_now(&[a, b], &[a], Some(b)), None, "a server that went away");
    }

    #[test]
    fn joining_asks_what_is_asked_while_joining_and_settings_everything() {
        let o = onboarding();
        assert_eq!(asked(&o, Mode::Joining).len(), 1);
        assert_eq!(asked(&o, Mode::Settings).len(), 2);
    }

    #[test]
    fn only_an_answer_among_the_questions_counts_as_a_change() {
        let o = onboarding();
        let q = asked(&o, Mode::Settings);
        let set = |ids: &[u64]| ids.iter().map(|i| Id(*i)).collect::<HashSet<_>>();
        assert!(!changed(&q, &set(&[11]), &set(&[11])));
        assert!(changed(&q, &set(&[11]), &set(&[11, 12])));
        assert!(changed(&q, &set(&[]), &set(&[21])));
        assert!(!changed(&q, &set(&[99]), &set(&[])), "an option the page does not know is left alone");
    }

    #[test]
    fn browse_lists_defaults_first_and_splits_the_rest_by_my_answers() {
        let o = onboarding();
        let rows = browse_rows(&o, &[Id(11)].into());
        assert_eq!(rows[0], (Id(1), Why::Default));
        assert_eq!(rows[1], (Id(2), Why::Default));
        assert_eq!(rows[2], (Id(3), Why::Picked(vec!["Rust"])), "channel 3 comes from Rust (and Yes, not given)");
        assert_eq!(rows[3], (Id(4), Why::Offered(vec!["Go"])));
        assert_eq!(rows.len(), 4, "channel 1 is listed once, as a default");
        assert_eq!(browse_rows(&o, &HashSet::new())[2], (Id(3), Why::Offered(vec!["Rust", "Yes"])));
    }

    #[test]
    fn the_effects_text_names_roles_and_channels() {
        assert_eq!(effect_text(&["Gamer".into()], &["#rust".into(), "#go".into()]), "Gives you Gamer. Adds #rust, #go");
        assert_eq!(effect_text(&[], &["#rust".into()]), "Adds #rust");
        assert_eq!(effect_text(&[], &[]), "");
    }
}
