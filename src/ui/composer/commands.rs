//! The slash command picker: typing `/` at the start of the box lists the commands usable in
//! this channel (the channel's index plus my own apps), filtered as you type with skipped letters
//! allowed (`/r a` finds `/role add`), a rail of app icons down the left to narrow the list to
//! one app, Up / Down / Tab / Enter / Esc like the other pickers. Commands I may not run (member
//! permissions, where the app allows them, age-restricted outside an age-restricted channel)
//! are left out. Picking one writes `/name ` into the box.
//! OWNERSHIP: composer engineer.

use super::{AC_HEADER_H, AC_ROW_H};
use crate::api::cdn;
use crate::backend::{values, ChatCommand, Command, IndexApp, RunCommand, Slash};
use crate::model::{perm, Id};
use crate::state::chat::{ChosenCommand, CommandRun, RunStatus};
use crate::state::AppState;
use crate::ui::messages::{small_button, Pal};
use crate::ui::{avatar_at, one_line, UiCx};
use egui::text::{CCursor, CCursorRange};
use egui::{pos2, vec2, Align2, FontId, Frame, Margin, Order, Rect, ScrollArea, Sense, Stroke, UiBuilder, Vec2};

/// Rows listed at most; a big server has thousands and nobody scrolls that far.
const MAX_HITS: usize = 80;
/// The width of the app rail.
const RAIL_W: f32 = 44.0;
const APP_ICON: f32 = 28.0;
/// An app's heading in the list.
const APP_HEAD_H: f32 = 24.0;

/// Where the box is, for the rules of what may run there.
#[derive(Debug, Default)]
pub(super) struct Place {
    guild: bool,
    perms: u64,
    nsfw: bool,
    /// "Allow age-restricted app commands in DMs" (a synced setting).
    nsfw_in_dms: bool,
    /// The one other person of a 1:1 DM.
    dm_with: Option<Id>,
}

impl Place {
    pub(super) fn of(state: &AppState, ch: Id) -> Self {
        let Some(c) = state.channels.get(&ch) else { return Self::default() };
        // A thread is as age-restricted as the channel it hangs from.
        let nsfw = c.nsfw || c.parent_id.and_then(|p| state.channels.get(&p)).is_some_and(|p| p.nsfw);
        Self {
            guild: c.guild_id.is_some(),
            perms: state.channel_permissions(ch),
            nsfw,
            nsfw_in_dms: state.account.settings.proto_varint(6, &[23], true) == Some(1),
            dm_with: (c.kind == crate::model::channel_type::DM).then(|| c.recipient_ids.first().copied()).flatten(),
        }
    }

    pub(super) fn allows(&self, c: &Slash, app: Option<&IndexApp>) -> bool {
        if self.guild {
            let in_servers = c.contexts.as_ref().is_none_or(|x| x.contains(&0));
            // Needed permissions; "0" means administrators only (Discord's own meaning).
            let admin = self.perms & perm::ADMINISTRATOR != 0;
            let may = c.needs.is_none_or(|n| admin || (n != 0 && self.perms & n == n));
            in_servers && may && (admin || self.perms & perm::USE_APPLICATION_COMMANDS != 0) && (!c.nsfw || self.nsfw)
        } else {
            let in_dms = match &c.contexts {
                Some(x) => x.contains(&2) || (x.contains(&1) && self.dm_with.is_some_and(|u| app.and_then(|a| a.bot_id).is_none_or(|b| b == u))),
                None => c.dm_permission,
            };
            in_dms && (!c.nsfw || self.nsfw_in_dms || self.nsfw)
        }
    }
}

/// One listed command with its app.
#[derive(Debug, Clone)]
pub(in crate::ui) struct Hit {
    pub slash: Slash,
    pub app: Option<IndexApp>,
}

impl Hit {
    /// "Command (App)" for a menu row: two apps may share a command's name.
    pub(in crate::ui) fn menu_label(&self) -> String {
        match self.app.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty()) {
            Some(app) => format!("{} ({app})", self.slash.shown[0]),
            None => self.slash.shown[0].clone(),
        }
    }
}

/// The text after the `/` while the box holds a command being named: a draft that starts with
/// `/` on one line, nothing but a name (and its subcommands) so far.
pub(super) fn query(draft: &str) -> Option<&str> {
    let q = draft.strip_prefix('/')?;
    (!q.starts_with(char::is_whitespace) && !q.contains('\n') && !q.starts_with('/')).then_some(q)
}

/// 0 equal, 1 prefix, 2+ the letters of `t` appear in order in `cand` (the skipped ones cost).
fn token_score(t: &str, cand: &str) -> Option<u32> {
    let c = cand.to_lowercase();
    if c == t {
        return Some(0);
    }
    if c.starts_with(t) {
        return Some(1);
    }
    let mut rest = c.chars();
    t.chars().all(|ch| rest.any(|x| x == ch)).then(|| 2 + (c.chars().count().saturating_sub(t.chars().count()) as u32).min(30))
}

/// How well `c` fits the typed words (lower is better); None when it does not. Words line up with
/// the command's own words: `r a` is `role add`. A space after the words asks for what comes next.
fn fit(c: &Slash, words: &[String], trailing_space: bool) -> Option<u32> {
    let (n, k) = (c.path.len(), words.len());
    if trailing_space && !(k < n && words.iter().enumerate().all(|(i, w)| token_score(w, &c.shown[i]) == Some(0) || token_score(w, &c.path[i]) == Some(0))) {
        return None;
    }
    if k > n {
        return None;
    }
    let mut total = (n - k) as u32;
    for (i, w) in words.iter().enumerate() {
        total += token_score(w, &c.shown[i]).into_iter().chain(token_score(w, &c.path[i])).min()? * 4;
    }
    Some(total)
}

/// The commands that fit `typed` here, best first and grouped by app (an app's best fit decides
/// where its group goes), plus every app that has a hit (the rail; `only` narrows the list, not
/// the rail).
pub(super) fn hits(state: &AppState, ch: Id, typed: &str, only: Option<Id>) -> (Vec<Hit>, Vec<IndexApp>) {
    let place = Place::of(state, ch);
    let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    let trailing = typed.ends_with(char::is_whitespace);
    let mut found: Vec<(u32, &Slash, Option<&IndexApp>)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let indexes = state.channel_commands(ch).ready;
    for index in &indexes {
        for c in &index.commands {
            let app = index.app(c.app);
            if !place.allows(c, app) || !seen.insert((c.id, &c.path)) {
                continue;
            }
            if let Some(score) = fit(c, &words, trailing) {
                found.push((score, c, app));
            }
        }
    }
    for c in super::builtin::all().iter().filter(|c| super::builtin::listed(place.guild, place.perms, c)) {
        if let Some(score) = fit(c, &words, trailing) {
            found.push((score, c, Some(super::builtin::app())));
        }
    }
    found.sort_by_cached_key(|(score, c, _)| (*score, c.path.len(), c.display()));
    let mut order: Vec<Id> = Vec::new();
    for (_, c, _) in &found {
        if !order.contains(&c.app) {
            order.push(c.app);
        }
    }
    order.sort_by_key(|id| *id == super::builtin::APP); // the built-in group after the apps'
    let rail = order.iter().map(|id| found.iter().find(|(_, c, _)| c.app == *id).and_then(|(_, _, a)| a.cloned()).unwrap_or(IndexApp { id: *id, ..Default::default() })).collect();
    found.retain(|(_, c, _)| only.is_none_or(|a| a == c.app));
    found.sort_by_key(|(_, c, _)| order.iter().position(|id| *id == c.app));
    found.truncate(MAX_HITS);
    let out: Vec<Hit> = found.into_iter().map(|(_, c, a)| Hit { slash: c.clone(), app: a.cloned() }).collect();
    (out, rail)
}

/// The one listed command whose whole path is typed and followed by a space (`/role add `):
/// picked as if clicked, unless a command is already picked here.
pub(super) fn exact(hits: &[Hit], typed: &str, picked: bool) -> Option<usize> {
    if picked || !typed.ends_with(char::is_whitespace) {
        return None;
    }
    let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    let mut at = hits.iter().enumerate().filter(|(_, h)| h.slash.path.len() == words.len() && h.slash.path.iter().zip(&words).all(|(p, w)| p.to_lowercase() == *w));
    let first = at.next()?;
    at.next().is_none().then_some(first.0)
}

/// What the popup says when it has no commands to list.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Status {
    Loading,
    Failed,
    /// Nothing usable in this channel at all (shown for a bare `/` only).
    Empty,
}

/// Why the list is empty, if that is worth a popup: still loading, failed, or (for a bare `/`)
/// genuinely nothing. A typed name that matches nothing says nothing, so `/shrug` keeps working.
pub(super) fn status(state: &AppState, ch: Id, typed: &str) -> Option<Status> {
    if typed.contains(char::is_whitespace) || typed.contains('/') {
        return None;
    }
    let c = state.channel_commands(ch);
    if c.loading {
        Some(Status::Loading)
    } else if c.failed.is_some() {
        Some(Status::Failed)
    } else {
        (typed.is_empty() && !c.ready.is_empty()).then_some(Status::Empty)
    }
}

/// The app the rail narrows the list to (per box; temp memory, gone with the session).
fn filter_id(edit_id: egui::Id) -> egui::Id {
    edit_id.with("slash_app")
}

pub(super) fn app_filter(ctx: &egui::Context, edit_id: egui::Id) -> Option<Id> {
    ctx.data(|d| d.get_temp::<Option<Id>>(filter_id(edit_id))).flatten()
}

/// The box holds `/name ` and the cursor behind it.
pub(super) fn accept(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, edit_id: egui::Id, hit: &Hit) {
    let text = format!("{} ", hit.slash.display());
    let at = text.chars().count();
    *cx.view.drafts.entry(ch).or_default() = text;
    cx.state.choose_command(ch, ChosenCommand::new(hit.slash.clone(), hit.app.clone()));
    let mut state = egui::text_edit::TextEditState::load(ctx, edit_id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, edit_id);
    // A command with options goes on in its first field.
    let first = (!hit.slash.options.is_empty()).then(|| super::options::field_id(ch, 0));
    ctx.memory_mut(|m| m.request_focus(first.unwrap_or(edit_id)));
    ctx.data_mut(|d| d.insert_temp(filter_id(edit_id), None::<Id>));
    ctx.request_repaint();
}

/// What Enter did with a draft that is a command's name but has no command picked.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Typed {
    /// The command was picked, its fields are open.
    Picked,
    /// The channel's commands are still coming: the text must not go out meanwhile.
    Loading,
    /// Two apps have a command of this name: the user picks one from the list.
    Ambiguous,
}

/// The one command whose whole path is `words` (shown or canonical names), among those that may
/// run here; `Err(true)` when several do, `Err(false)` when none does.
fn by_words(indexes: &[std::sync::Arc<crate::backend::CommandIndex>], place: &Place, words: &[String]) -> Result<(Slash, Option<IndexApp>), bool> {
    let mut found: Vec<(Slash, Option<IndexApp>)> = Vec::new();
    for i in indexes {
        for c in i.commands.iter().filter(|c| c.path.len() == words.len() && c.path.iter().zip(&c.shown).zip(words).all(|((p, s), w)| p.to_lowercase() == *w || s.to_lowercase() == *w)) {
            if place.allows(c, i.app(c.app)) && !found.iter().any(|(f, _)| f.id == c.id && f.path == c.path) {
                found.push((c.clone(), i.app(c.app).cloned()));
            }
        }
    }
    for c in super::builtin::all().iter().filter(|c| c.path == words && super::builtin::listed(place.guild, place.perms, c)) {
        found.push((c.clone(), Some(super::builtin::app().clone())));
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        n => Err(n > 1),
    }
}

/// Enter on a draft that is just `/name` (a draft restored after a restart has no picked command,
/// and one typed past the picker has none either): when this channel's commands hold that name,
/// the command is picked instead of its name going out as a message. A name nobody has stays
/// text (`/shrug`), also while the commands could not be loaded. None = send as usual.
pub(super) fn typed_command(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, edit_id: egui::Id) -> Option<Typed> {
    let draft = cx.view.drafts.get(&ch)?;
    let words: Vec<String> = query(draft.trim_end())?.split(' ').map(str::to_lowercase).collect();
    if words.iter().any(String::is_empty) || words.len() > 3 {
        return None;
    }
    // The user's own Enter is what asks for the commands after a restart.
    fetch(cx, ch, false);
    let c = cx.state.channel_commands(ch);
    let place = Place::of(cx.state, ch);
    // The built-in commands need no index: only an app's name waits for it.
    let builtin = super::builtin::all().iter().any(|b| b.path == words && super::builtin::listed(place.guild, place.perms, b));
    if c.ready.is_empty() && !builtin {
        return c.loading.then_some(Typed::Loading);
    }
    match by_words(&c.ready, &place, &words) {
        Ok((slash, app)) => {
            let hit = Hit { slash, app };
            accept(ctx, cx, ch, edit_id, &hit);
            Some(Typed::Picked)
        }
        Err(true) => Some(Typed::Ambiguous),
        // Still loading another scope: wait for it; else the name is not a command here.
        Err(false) => c.loading.then_some(Typed::Loading),
    }
}

/// A click on `</name sub:id>` in a message: the command goes into `ch`'s box as if picked
/// (its fields open), or, when this channel's index does not hold it (still loading, not
/// usable here), `/name ` is typed so the picker takes over. The box takes the focus.
pub(in crate::ui) fn fill(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, name: &str, id: Id) {
    let found = resolve(&cx.state.channel_commands(ch).ready, &Place::of(cx.state, ch), id, name);
    match found {
        Some((slash, app)) => {
            *cx.view.drafts.entry(ch).or_default() = format!("{} ", slash.display());
            cx.state.choose_command(ch, ChosenCommand::new(slash, app));
        }
        None => {
            cx.state.clear_chosen_command(ch);
            *cx.view.drafts.entry(ch).or_default() = format!("/{name} ");
            fetch(cx, ch, false);
        }
    }
    ctx.data_mut(|d| d.insert_temp(fill_key(), ch));
    ctx.request_repaint();
}

/// The command a mention names (`</name sub:id>`) among the indexes, when it may run here.
fn resolve(indexes: &[std::sync::Arc<crate::backend::CommandIndex>], place: &Place, id: Id, name: &str) -> Option<(Slash, Option<IndexApp>)> {
    indexes.iter().find_map(|i| {
        let c = i.commands.iter().find(|c| c.id == id && c.path.join(" ") == name)?;
        place.allows(c, i.app(c.app)).then(|| (c.clone(), i.app(c.app).cloned()))
    })
}

fn fill_key() -> egui::Id {
    egui::Id::unique("rc_slash_fill")
}

/// The box of `ch` takes the focus after a `fill` (once): the first field of the command, or the
/// box with the cursor at the end of the text.
pub(super) fn focus_filled(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, edit_id: egui::Id) -> bool {
    if ctx.data(|d| d.get_temp::<Id>(fill_key())) != Some(ch) {
        return false;
    }
    ctx.data_mut(|d| d.remove::<Id>(fill_key()));
    let first = cx.state.chat.commands.chosen.get(&ch).filter(|c| !c.slash.options.is_empty()).map(|_| super::options::field_id(ch, 0));
    let at = cx.view.drafts.get(&ch).map_or(0, |d| d.chars().count());
    let mut state = egui::text_edit::TextEditState::load(ctx, edit_id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, edit_id);
    ctx.memory_mut(|m| m.request_focus(first.unwrap_or(edit_id)));
    true
}

/// Whether `draft` still starts with the picked command `display` (`/role add`), as a word.
fn applies(draft: &str, display: &str) -> bool {
    draft.strip_prefix(display).is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// The command picked in `ch`'s box while the draft still holds it; once the text no longer
/// starts with it (edited, cleared, sent) the pick is forgotten.
pub(super) fn chosen_here(cx: &mut UiCx<'_>, ch: Id) -> Option<ChosenCommand> {
    let c = cx.state.chat.commands.chosen.get(&ch)?;
    if cx.view.drafts.get(&ch).is_some_and(|d| applies(d, &c.slash.display())) {
        return Some(c.clone());
    }
    cx.state.clear_chosen_command(ch);
    None
}

/// Enter on a picked command: one `POST /interactions` (the backend sends it once, nothing
/// retries) and a row under the messages that shows its progress. An `Err` is what the box
/// says; the draft stays then.
pub(super) fn run(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, c: &ChosenCommand) -> Result<(), String> {
    let mut options = match values(&c.slash.options, &c.entries, &|id| cx.state.channels.get(&id).map(|c| c.kind)) {
        Ok(v) => v,
        Err((i, why)) => {
            if let Some(chosen) = cx.state.chat.commands.chosen.get_mut(&ch) {
                chosen.attempted = true;
            }
            ctx.memory_mut(|m| m.request_focus(super::options::field_id(ch, i)));
            ctx.request_repaint();
            return Err(format!("{}: {why}", c.slash.options[i].shown));
        }
    };
    if c.slash.app == super::builtin::APP {
        return super::builtin::run(cx, ch, guild_id, &c.slash.path[0], &options);
    }
    let session_id = cx.state.rpc.session_id.clone();
    if session_id.is_empty() {
        return Err("Not connected".into());
    }
    let files = super::options::take_files(&mut options, cx.state.upload_limit(ch), |p| std::fs::metadata(p).map(|m| m.len()))?;
    let nonce = crate::ui::composer::new_nonce();
    let run = RunCommand { guild_id, channel_id: ch, session_id, nonce: nonce.clone(), command: c.slash.clone(), options, focused: None, target: None };
    if files.is_empty() {
        cx.cmd.send(Command::Chat(ChatCommand::RunCommand(run)));
    } else {
        // The files go to storage first and are named in the request, like a popup form's.
        cx.cmd.send(Command::Chat(ChatCommand::ModalSubmit { nonce: nonce.clone(), channel_id: ch, body: run.body(), files }));
    }
    // Counts for the launcher's "Most used" and the order of an app's commands.
    cx.settings.note_command_run(c.slash.id);
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
    cx.state.start_run(CommandRun { nonce, channel_id: ch, name: c.slash.display(), app: c.app.clone(), status: RunStatus::Sending, since: std::time::Instant::now() });
    Ok(())
}

/// The picked command above the input: its app, name and the options it asks for, with a ×
/// that drops it (and its text). True when that was clicked.
pub(super) fn chip(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, c: &ChosenCommand) -> bool {
    let mut clear = false;
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 8, top: 4, bottom: 4 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if let Some(app) = &c.app {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    app_icon(ui, cx, pal, app, rect);
                }
                let name = c.slash.display();
                let label = ui.label(egui::RichText::new(&name).size(pal.meta()).family(crate::theme::bold_family()).color(pal.text));
                if !c.slash.required.is_empty() {
                    let hint = c.slash.required.iter().map(|o| format!("<{o}>")).collect::<Vec<_>>().join(" ");
                    ui.label(egui::RichText::new(hint).size(pal.meta()).color(pal.muted));
                }
                if let Some(app) = c.app.as_ref().filter(|a| !a.name.is_empty()) {
                    ui.label(egui::RichText::new(format!("from {}", app.name)).size(pal.meta()).color(pal.muted));
                }
                if !c.slash.description.is_empty() {
                    label.on_hover_text(&c.slash.description);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clear = crate::ui::messages::icon_button(ui, pal, "×", "Clear the command", 24.0, false, pal.text).clicked();
                });
            });
        })
        .response
        .rect;
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, pal.tk.rule));
    clear
}

/// Drops the picked command and its text from the box, keeping what was typed after it.
pub(super) fn clear(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, edit_id: egui::Id) {
    let Some(c) = cx.state.chat.commands.chosen.get(&ch) else { return };
    let display = c.slash.display();
    let draft = cx.view.drafts.entry(ch).or_default();
    if let Some(rest) = draft.strip_prefix(&display) {
        *draft = rest.trim_start().to_owned();
    }
    cx.state.clear_chosen_command(ch);
    ctx.memory_mut(|m| m.request_focus(edit_id));
    ctx.request_repaint();
}

/// What the user did in the popup this pass.
#[derive(Default)]
pub(super) struct Out {
    pub pick: Option<usize>,
    pub retry: bool,
}

/// Everything the popup shows.
pub(super) struct View<'a> {
    pub typed: &'a str,
    pub hits: &'a [Hit],
    pub rail: &'a [IndexApp],
    pub status: Option<Status>,
    pub only: Option<Id>,
    /// The arrow keys moved the selection: scroll it into view.
    pub reveal: bool,
}

/// The popup above the box (`anchor`), as wide as the box: header, the app rail and the list.
#[allow(clippy::too_many_arguments)]
pub(super) fn popup(ctx: &egui::Context, cx: &mut UiCx<'_>, pal: &Pal, id: egui::Id, edit_id: egui::Id, anchor: Rect, max_h: f32, v: &View<'_>, selected: &mut usize) -> Out {
    let frame = Frame::popup(&ctx.global_style()).fill(pal.tk.raised).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::same(8));
    let margin = frame.total_margin().sum();
    let mut out = Out::default();
    let mut only = v.only;
    egui::Area::new(id).order(Order::Foreground).fixed_pos(anchor.left_top() - vec2(0.0, 8.0)).pivot(Align2::LEFT_BOTTOM).fade_in(false).show(ctx, |ui| {
        crate::ui::motion::own(ctx, ui.layer_id());
        frame.show(ui, |ui| {
            let w = anchor.width() - margin.x;
            ui.set_width(w);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let title = if v.typed.is_empty() { "Commands".to_owned() } else { format!("Commands matching /{}", v.typed.trim_end()) };
            let (head, _) = ui.allocate_exact_size(vec2(w, AC_HEADER_H), Sense::hover());
            let font = FontId::new(pal.label(), crate::theme::semibold_family());
            ui.painter().text(pos2(head.left() + 8.0, head.center().y - 2.0), Align2::LEFT_CENTER, title, font, pal.muted);
            if v.hits.is_empty() {
                out.retry = message(ui, pal, w, v.status.as_ref());
                return;
            }
            // Headings and rows, in list order: a heading wherever the app changes.
            let heads = v.hits.iter().enumerate().filter(|(i, h)| *i == 0 || v.hits[i - 1].slash.app != h.slash.app).count();
            let content_h = v.hits.len() as f32 * AC_ROW_H + heads as f32 * APP_HEAD_H;
            let list_h = content_h.min((max_h - margin.y - AC_HEADER_H).max(AC_ROW_H + APP_HEAD_H));
            let (area, _) = ui.allocate_exact_size(vec2(w, list_h), Sense::hover());
            let down = egui::Layout::top_down(egui::Align::Min);
            let mut left = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(area.min, vec2(RAIL_W, list_h))).layout(down));
            rail(&mut left, cx, pal, v.rail, &mut only, list_h);
            let w = w - RAIL_W;
            let mut right = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(area.min + vec2(RAIL_W, 0.0), vec2(w, list_h))).layout(down));
            let ui = &mut right;
            let moving = ui.input(|i| i.pointer.is_moving());
            let hot = ui.visuals().widgets.hovered.weak_bg_fill;
            ScrollArea::vertical().id_salt("rc_slash_list").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for (i, h) in v.hits.iter().enumerate() {
                    if i == 0 || v.hits[i - 1].slash.app != h.slash.app {
                        app_heading(ui, pal, w, h);
                    }
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, AC_ROW_H), Sense::click());
                    let name = h.slash.display();
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == *selected, &name));
                    if resp.hovered() && moving {
                        *selected = i;
                    }
                    if resp.clicked() {
                        out.pick = Some(i);
                    }
                    let on = i == *selected;
                    if on && v.reveal {
                        resp.scroll_to_me(None);
                    }
                    if ui.is_rect_visible(rect) {
                        let fill = if on { hot } else { pal.tk.raised };
                        ui.painter().rect_filled(rect, pal.radius, fill);
                        command_row(ui, pal, h, rect, &name);
                    }
                }
            });
        });
    });
    // A click on the rail or "Try again" took the focus; the popup lives only while the box has it.
    if only != v.only || out.retry {
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }
    if only != v.only {
        ctx.data_mut(|d| d.insert_temp(filter_id(edit_id), only));
        *selected = 0;
        ctx.request_repaint();
    }
    out
}

/// One line of text where the list would be; true when its "Try again" was clicked.
fn message(ui: &mut egui::Ui, pal: &Pal, w: f32, status: Option<&Status>) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(w, AC_ROW_H + 8.0), Sense::hover());
    let text = match status {
        Some(Status::Loading) => "Loading commands…",
        Some(Status::Failed) => "Couldn't load the commands.",
        _ => "No app commands here. Add an app to this server to use its commands.",
    };
    let g = one_line(ui, text, FontId::proportional(pal.size), pal.muted, w - 24.0 - if matches!(status, Some(Status::Failed)) { 96.0 } else { 0.0 });
    let end = rect.left() + 8.0 + g.size().x;
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, pal.muted);
    if matches!(status, Some(Status::Failed)) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(end + 12.0, rect.center().y - 12.0), vec2(90.0, 24.0))));
        return small_button(&mut child, pal, "Try again", pal.text).clicked();
    }
    false
}

/// The rail: one icon per app with hits; a click narrows the list to that app, a second shows all.
fn rail(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, apps: &[IndexApp], only: &mut Option<Id>, height: f32) {
    ScrollArea::vertical().id_salt("rc_slash_rail").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(RAIL_W);
        for app in apps {
            let (rect, resp) = ui.allocate_exact_size(vec2(RAIL_W, APP_ICON + 8.0), Sense::click());
            let name = if app.name.is_empty() { "App" } else { app.name.as_str() };
            let on = *only == Some(app.id);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            let resp = resp.on_hover_text(if on { format!("{name}: show all apps") } else { format!("Only {name}") });
            if resp.clicked() {
                *only = if on { None } else { Some(app.id) };
            }
            let icon = Rect::from_center_size(rect.center(), Vec2::splat(APP_ICON));
            if ui.is_rect_visible(rect) {
                app_icon(ui, cx, pal, app, icon);
                if on || resp.hovered() {
                    let color = if on { pal.tk.focus } else { pal.tk.edge };
                    ui.painter().circle_stroke(icon.center(), APP_ICON / 2.0 + 2.0, Stroke::new(2.0, color));
                }
            }
        }
    });
}

/// The app's picture, or its first letter on a quiet disc.
pub(in crate::ui) fn app_icon(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, app: &IndexApp, rect: Rect) {
    match app.icon.as_deref().and_then(|h| cdn::app_icon_url(app.id, h, 64)) {
        Some(url) => avatar_at(ui, cx.images, &url, rect, false, 1.0),
        None => {
            ui.painter().circle_filled(rect.center(), rect.width() / 2.0, pal.tk.selected);
            let letter = app.name.chars().next().map_or('?', |c| c.to_ascii_uppercase()).to_string();
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, letter, FontId::new(pal.size, crate::theme::semibold_family()), pal.muted);
        }
    }
}

fn app_heading(ui: &mut egui::Ui, pal: &Pal, w: f32, h: &Hit) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, APP_HEAD_H), Sense::hover());
    let name = h.app.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("App");
    let g = one_line(ui, name, FontId::new(pal.meta(), crate::theme::semibold_family()), pal.muted, w - 24.0);
    ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0 + 2.0), g, pal.muted);
}

/// `/name`, the options it needs as `<name>` and the description on the right.
pub(super) fn command_row(ui: &mut egui::Ui, pal: &Pal, h: &Hit, rect: Rect, name: &str) {
    let x = rect.left() + 12.0;
    let semibold = FontId::new(pal.size, crate::theme::semibold_family());
    let max_name = rect.width() * 0.5;
    let g = one_line(ui, name, semibold, pal.text, max_name);
    let mut end = x + g.size().x;
    let at = pos2(x, rect.center().y - g.size().y / 2.0);
    ui.painter().galley(at, g, pal.text);
    if !h.slash.required.is_empty() {
        let hint = h.slash.required.iter().map(|o| format!("<{o}>")).collect::<Vec<_>>().join(" ");
        let g = one_line(ui, hint, FontId::proportional(pal.meta()), pal.muted, (rect.width() * 0.3).max(40.0));
        ui.painter().galley(pos2(end + 8.0, rect.center().y - g.size().y / 2.0), g.clone(), pal.muted);
        end += 8.0 + g.size().x;
    }
    let room = rect.right() - 12.0 - end - 16.0;
    if room > 40.0 && !h.slash.description.is_empty() {
        let g = one_line(ui, h.slash.description.clone(), FontId::proportional(pal.meta()), pal.muted, room);
        ui.painter().galley(pos2(rect.right() - 12.0 - g.size().x, rect.center().y - g.size().y / 2.0), g, pal.muted);
    }
}

/// The index fetches this pass asks for: one request per scope the cache lacks.
pub(in crate::ui) fn fetch(cx: &mut UiCx<'_>, ch: Id, retry: bool) {
    let scopes = if retry { cx.state.retry_command_index(ch) } else { cx.state.want_command_index(ch) };
    for scope in scopes {
        cx.cmd.send(Command::Chat(ChatCommand::FetchCommandIndex { scope }));
    }
}

/// The message commands that may run on a message of `ch`, by app name then command name (the
/// "Edit image with apps" list).
pub(in crate::ui) fn message_commands(state: &AppState, ch: Id) -> Vec<Hit> {
    target_commands(state, ch, |i| &i.messages)
}

/// The user commands that may run from a person's menu in `ch`, by app name then command name
/// (the "Apps" list of a user's menu).
pub(in crate::ui) fn user_commands(state: &AppState, ch: Id) -> Vec<Hit> {
    target_commands(state, ch, |i| &i.users)
}

fn target_commands(state: &AppState, ch: Id, of: fn(&crate::backend::CommandIndex) -> &[Slash]) -> Vec<Hit> {
    let place = Place::of(state, ch);
    let mut out: Vec<Hit> = Vec::new();
    for index in &state.channel_commands(ch).ready {
        for c in of(index) {
            let app = index.app(c.app);
            if place.allows(c, app) && !out.iter().any(|h| h.slash.id == c.id) {
                out.push(Hit { slash: c.clone(), app: app.cloned() });
            }
        }
    }
    let name = |h: &Hit| (h.app.as_ref().map(|a| a.name.to_lowercase()), h.slash.shown[0].to_lowercase());
    out.sort_by_key(name);
    out
}

/// What was run: this device's counts, raised to the account's frecency counts (settings-proto 2, field
/// 7; live-only, see `APP_COMMAND_FRECENCY`) where those are higher. The account's counts are decoded
/// once and again only when the settings proto's bytes change (a hash of them, far cheaper than the
/// decode), not on every pass while a menu or the launcher is open.
pub(in crate::ui) fn uses(ctx: &egui::Context, cx: &UiCx<'_>) -> Vec<crate::config::CommandUse> {
    let bytes = cx.state.account.settings.proto.get(&crate::api::settings_proto::APP_COMMAND_FRECENCY);
    let stamp = bytes.map_or((0, 0), |b| stamp_of(b));
    let id = egui::Id::unique("rc_account_command_uses");
    let counts = match ctx.data(|d| d.get_temp::<((usize, usize), std::sync::Arc<Vec<(u64, u32)>>)>(id)) {
        Some((s, c)) if s == stamp => c,
        _ => {
            let c = std::sync::Arc::new(bytes.map(|b| crate::api::settings_proto::use_counts(b)).unwrap_or_default());
            ctx.data_mut(|d| d.insert_temp(id, (stamp, c.clone())));
            c
        }
    };
    merge_uses(cx.settings.command_uses.clone(), &counts)
}

/// Length and hash of the bytes (the same bytes always give the same pair).
fn stamp_of(bytes: &[u8]) -> (usize, usize) {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    bytes.hash(&mut h);
    (bytes.len(), h.finish() as usize)
}

/// This device's counts, raised to the account's where those are higher.
fn merge_uses(mut out: Vec<crate::config::CommandUse>, account: &[(u64, u32)]) -> Vec<crate::config::CommandUse> {
    for &(id, runs) in account {
        match out.iter_mut().find(|u| u.id.0 == id) {
            Some(u) => u.runs = u.runs.max(runs),
            None => out.push(crate::config::CommandUse { id: Id(id), runs }),
        }
    }
    out
}

/// `hits` with the most-run commands first (`Settings::command_uses`); the order they came in
/// (app, then name) holds among equals.
pub(in crate::ui) fn most_run_first(hits: &mut [Hit], uses: &[crate::config::CommandUse]) {
    hits.sort_by_key(|h| std::cmp::Reverse(uses.iter().find(|u| u.id == h.slash.id).map_or(0, |u| u.runs)));
}

/// A click on a message command: one `POST /interactions` (type 2, command type 3) naming
/// `message`, and a row under the messages that shows its progress. The app's answer is a new
/// message.
pub(in crate::ui) fn run_on_message(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, hit: &Hit, message: Id) {
    run_on(cx, ch, guild_id, hit, message);
}

/// A click on a user command: one `POST /interactions` (type 2, command type 2) naming `user`, and
/// a row under the messages that shows its progress, like a message command's.
pub(in crate::ui) fn run_on_user(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, hit: &Hit, user: Id) {
    run_on(cx, ch, guild_id, hit, user);
}

fn run_on(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, hit: &Hit, target: Id) {
    let session_id = cx.state.rpc.session_id.clone();
    if session_id.is_empty() {
        cx.view.toast("Not connected", true);
        return;
    }
    cx.settings.note_command_run(hit.slash.id);
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
    let nonce = crate::ui::composer::new_nonce();
    let run = RunCommand { guild_id, channel_id: ch, session_id, nonce: nonce.clone(), command: hit.slash.clone(), options: Vec::new(), focused: None, target: Some(target) };
    cx.cmd.send(Command::Chat(ChatCommand::RunCommand(run)));
    cx.state.start_run(CommandRun { nonce, channel_id: ch, name: hit.slash.shown[0].clone(), app: hit.app.clone(), status: RunStatus::Sending, since: std::time::Instant::now() });
}

/// Offline demo: an index with a few apps and commands for the open channel's server (the
/// `slash*` hooks, test-only); `slash-loading` and `slash-failed` leave it unanswered or failed.
pub(in crate::ui) fn demo_index(state: &mut AppState, ch: Id, hook: &str) {
    use crate::backend::{CommandIndex, IndexScope};
    use crate::api::apps::Choice;
    use crate::backend::{option_kind as k, CommandOption};
    let opt = |kind: u8, name: &str, required: bool, description: &str| CommandOption { name: name.into(), shown: name.into(), description: description.into(), kind, required, ..Default::default() };
    let cmd = |id: u64, app: u64, path: &[&str], description: &str, options: Vec<CommandOption>| Slash {
        id: Id(id),
        app: Id(app),
        path: path.iter().map(|s| (*s).to_owned()).collect(),
        shown: path.iter().map(|s| (*s).to_owned()).collect(),
        description: description.into(),
        required: options.iter().filter(|o| o.required).map(|o| o.name.clone()).collect(),
        options,
        dm_permission: true,
        ..Default::default()
    };
    let mode = CommandOption { choices: ["Single", "Multiple"].iter().map(|n| Choice { name: (*n).into(), value: serde_json::json!(n.to_lowercase()) }).collect(), ..opt(k::STRING, "mode", false, "How many answers a vote may pick") };
    let days = CommandOption { min_value: Some(1.0), max_value: Some(10.0), ..opt(k::INTEGER, "days", false, "How long it runs (1 to 10)") };
    let when = CommandOption { autocomplete: true, ..opt(k::STRING, "when", true, "In 10 minutes, tomorrow, …") };
    let message = |id: u64, app: u64, name: &str| Slash { id: Id(id), app: Id(app), path: vec![name.into()], shown: vec![name.into()], dm_permission: true, ..Default::default() };
    let app = |id: u64, name: &str| IndexApp { id: Id(id), name: name.into(), icon: None, bot_id: None };
    let index = CommandIndex {
        commands: vec![
            cmd(1, 10, &["role", "add"], "Give a member a role", vec![opt(k::USER, "member", true, "Who gets the role"), opt(k::ROLE, "role", true, "The role to give")]),
            cmd(2, 10, &["role", "remove"], "Take a role from a member", vec![opt(k::USER, "member", true, ""), opt(k::ROLE, "role", true, "")]),
            cmd(3, 10, &["warn"], "Warn a member and keep the note", vec![opt(k::USER, "member", true, ""), opt(k::STRING, "reason", false, "Why")]),
            cmd(4, 20, &["poll"], "Start a quick poll in this channel", vec![opt(k::STRING, "question", true, "What to ask"), mode, days, opt(k::BOOLEAN, "anonymous", false, "Hide who voted")]),
            cmd(5, 20, &["remind"], "Remind you of something later", vec![when, opt(k::STRING, "what", true, "What to remember")]),
            cmd(6, 30, &["help"], "Show what this app can do", vec![]),
            cmd(11, 30, &["describe"], "Describe a picture", vec![opt(k::ATTACHMENT, "image", true, "The picture to describe"), opt(k::STRING, "style", false, "Short or long")]),
        ],
        apps: vec![app(10, "Guardian"), app(20, "Quickies"), app(30, "Helper")],
        messages: vec![message(7, 20, "Make it sepia"), message(8, 20, "Add a caption"), message(9, 30, "Describe this image")],
        users: vec![Slash { user: true, ..message(12, 20, "Send a wave") }, Slash { user: true, ..message(13, 30, "Show profile card") }],
    };
    if hook == "slash-mention" {
        // The newest message names two commands: a click on one fills it into the box.
        if let Some(m) = state.messages.get_mut(&ch).and_then(|c| c.msgs.last_mut()) {
            m.content = "Try </poll:4> or </role add:1> in here".into();
        }
    }
    if hook == "slash-run" {
        let app = &index.apps[0];
        let run = |nonce: &str, name: &str, status| CommandRun { nonce: nonce.into(), channel_id: ch, name: name.into(), app: Some(app.clone()), status, since: std::time::Instant::now() };
        state.start_run(run("1", "/help", RunStatus::Sending));
        state.start_run(run("2", "/poll", RunStatus::NoResponse));
        state.start_run(run("3", "/warn", RunStatus::Refused("Unknown Integration".into())));
    }
    if hook == "slash-builtin-chosen" {
        let timeout = super::builtin::all().iter().find(|c| c.path[0] == "timeout").expect("built in").clone();
        state.choose_command(ch, ChosenCommand::new(timeout, Some(super::builtin::app().clone())));
    }
    if hook == "slash-file" {
        let mut c = ChosenCommand::new(index.commands[6].clone(), Some(index.apps[2].clone()));
        c.attempted = true;
        state.choose_command(ch, c);
    }
    if hook == "slash-chosen" || hook == "slash-options" || hook == "slash-pick" {
        let (at, app) = match hook {
            "slash-options" => (3, 1),
            "slash-pick" => (2, 0),
            _ => (0, 0),
        };
        let mut c = ChosenCommand::new(index.commands[at].clone(), Some(index.apps[app].clone()));
        if hook == "slash-options" {
            // Half filled, the way a person leaves it: a wrong number, a mode picked, the rest empty.
            c.entries[1] = crate::backend::Entry { text: "Single".into(), picked: Some(serde_json::json!("single")) };
            c.entries[2] = crate::backend::Entry { text: "12".into(), picked: None };
            c.attempted = true;
        }
        if hook == "slash-pick" {
            // The member field has focus with "a" typed: the list of names shows.
            c.entries[0].text = "a".into();
        }
        state.choose_command(ch, c);
    }
    // The fixture's roles predate Use Application Commands: the demo lists what a member sees.
    let guild = state.channels.get(&ch).and_then(|c| c.guild_id);
    if let Some(g) = guild.and_then(|g| state.guilds.iter_mut().find(|x| x.id == g)) {
        for r in &mut g.roles {
            r.permissions.0 |= crate::model::perm::USE_APPLICATION_COMMANDS;
            if hook.starts_with("slash-builtin") {
                r.permissions.0 |= perm::KICK_MEMBERS | perm::BAN_MEMBERS | perm::MODERATE_MEMBERS | perm::MANAGE_NICKNAMES | perm::CREATE_PUBLIC_THREADS;
            }
        }
    }
    for scope in state.command_scopes(ch) {
        match hook {
            "slash-loading" => drop(state.want_command_index(ch)),
            "slash-failed" => state.apply_command_index(scope, Err("offline".into())),
            _ => state.apply_command_index(scope, Ok(std::sync::Arc::new(if scope == IndexScope::User { CommandIndex::default() } else { index.clone() }))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_counts_raise_this_devices_and_add_what_it_never_ran() {
        use crate::config::CommandUse;
        let local = vec![CommandUse { id: Id(1), runs: 5 }, CommandUse { id: Id(2), runs: 1 }];
        let m = merge_uses(local, &[(1, 3), (2, 4), (9, 7)]);
        assert_eq!(m.iter().map(|u| (u.id.0, u.runs)).collect::<Vec<_>>(), [(1, 5), (2, 4), (9, 7)]);
        assert_eq!(stamp_of(b"abc"), stamp_of(b"abc"));
        assert_ne!(stamp_of(b"abc"), stamp_of(b"abd"));
    }

    fn slash(id: u64, app: u64, path: &[&str]) -> Slash {
        let p: Vec<String> = path.iter().map(|s| (*s).to_owned()).collect();
        Slash { id: Id(id), app: Id(app), shown: p.clone(), path: p, dm_permission: true, ..Default::default() }
    }

    #[test]
    fn a_typed_name_finds_its_one_command_in_either_name() {
        use crate::backend::CommandIndex;
        let mut joke = slash(3, 2, &["joke"]);
        joke.shown = vec!["witz".into()];
        let a = std::sync::Arc::new(CommandIndex { commands: vec![slash(1, 1, &["role", "add"]), slash(2, 1, &["help"]), joke], apps: vec![], messages: vec![], users: vec![] });
        let b = std::sync::Arc::new(CommandIndex { commands: vec![slash(9, 5, &["help"])], apps: vec![], messages: vec![], users: vec![] });
        let place = Place { guild: true, perms: perm::USE_APPLICATION_COMMANDS, ..Default::default() };
        let w = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(by_words(std::slice::from_ref(&a), &place, &w("role add")).map(|c| c.0.id), Ok(Id(1)));
        assert_eq!(by_words(std::slice::from_ref(&a), &place, &w("witz")).map(|c| c.0.id), Ok(Id(3)), "the translated name");
        assert_eq!(by_words(std::slice::from_ref(&a), &place, &w("joke")).map(|c| c.0.id), Ok(Id(3)), "and the canonical one");
        assert!(by_words(std::slice::from_ref(&a), &place, &w("role")).is_err(), "only part of a path");
        assert!(by_words(std::slice::from_ref(&a), &place, &w("zzz")).is_err_and(|many| !many), "not a command: text");
        assert!(by_words(std::slice::from_ref(&a), &place, &w("shrug")).is_ok(), "a built-in command, with no app involved");
        assert!(by_words(&[a.clone(), b], &place, &w("help")).is_err_and(|many| many), "two apps: ask");
        assert!(by_words(&[a.clone(), a], &place, &w("help")).is_ok(), "the same command twice is one");
        let muted = Place { guild: true, perms: perm::SEND_MESSAGES, ..Default::default() };
        assert!(by_words(&[std::sync::Arc::new(CommandIndex { commands: vec![slash(2, 1, &["help"])], apps: vec![], messages: vec![], users: vec![] })], &muted, &w("help")).is_err(), "not allowed to use commands here");
    }

    #[test]
    fn a_command_mention_finds_its_command_by_id_and_path_if_it_may_run_here() {
        use crate::backend::CommandIndex;
        let mut ban = slash(7, 1, &["mod", "ban"]);
        ban.needs = Some(perm::BAN_MEMBERS);
        let index = std::sync::Arc::new(CommandIndex { commands: vec![slash(5, 1, &["mod", "kick"]), ban], apps: vec![IndexApp { id: Id(1), name: "Mod".into(), ..Default::default() }], messages: vec![], users: vec![] });
        let member = Place { guild: true, perms: perm::USE_APPLICATION_COMMANDS, ..Default::default() };
        let hit = resolve(std::slice::from_ref(&index), &member, Id(5), "mod kick").unwrap();
        assert_eq!((hit.0.display().as_str(), hit.1.map(|a| a.name)), ("/mod kick", Some("Mod".to_owned())));
        assert!(resolve(std::slice::from_ref(&index), &member, Id(5), "mod ban").is_none(), "same id needed as well as the words");
        assert!(resolve(std::slice::from_ref(&index), &member, Id(7), "mod ban").is_none(), "a command I may not run is not picked");
        let mod_ = Place { perms: perm::USE_APPLICATION_COMMANDS | perm::BAN_MEMBERS, ..member };
        assert!(resolve(&[index], &mod_, Id(7), "mod ban").is_some());
    }

    #[test]
    fn message_commands_are_listed_by_app_and_name_where_they_may_run() {
        use crate::backend::{CommandIndex, IndexScope};
        let mut s = AppState::default();
        s.channels.insert(Id(5), crate::model::Channel { id: Id(5), guild_id: None, ..Default::default() });
        let mut server_only = slash(3, 1, &["Server only"]);
        server_only.contexts = Some(vec![0]);
        let app = |id: u64, name: &str| IndexApp { id: Id(id), name: name.into(), ..Default::default() };
        let index = CommandIndex { messages: vec![slash(1, 2, &["Zoom"]), slash(2, 1, &["Sepia"]), server_only, slash(4, 1, &["blur"])], apps: vec![app(1, "Pix"), app(2, "Alpha")], ..Default::default() };
        s.apply_command_index(IndexScope::Channel(Id(5)), Ok(std::sync::Arc::new(index.clone())));
        s.apply_command_index(IndexScope::User, Ok(std::sync::Arc::new(index)));
        let names: Vec<String> = message_commands(&s, Id(5)).iter().map(|h| h.slash.shown[0].clone()).collect();
        assert_eq!(names, ["Zoom", "blur", "Sepia"], "Alpha's first, then Pix's in name order; the server-only one and the copies are left out");
    }

    #[test]
    fn user_commands_are_listed_apart_from_message_ones_by_the_same_rules() {
        use crate::backend::{CommandIndex, IndexScope};
        let mut s = AppState::default();
        s.channels.insert(Id(5), crate::model::Channel { id: Id(5), guild_id: None, ..Default::default() });
        let user = |id: u64, app: u64, name: &str| Slash { user: true, ..slash(id, app, &[name]) };
        let mut server_only = user(3, 1, "Server only");
        server_only.contexts = Some(vec![0]);
        let index = CommandIndex { users: vec![user(1, 2, "Wave"), user(2, 1, "Report"), server_only], messages: vec![slash(9, 1, &["Sepia"])], apps: vec![IndexApp { id: Id(1), name: "Pix".into(), ..Default::default() }, IndexApp { id: Id(2), name: "Alpha".into(), ..Default::default() }], ..Default::default() };
        s.apply_command_index(IndexScope::Channel(Id(5)), Ok(std::sync::Arc::new(index.clone())));
        s.apply_command_index(IndexScope::User, Ok(std::sync::Arc::new(index)));
        let hits = user_commands(&s, Id(5));
        assert_eq!(hits.iter().map(Hit::menu_label).collect::<Vec<_>>(), ["Wave (Alpha)", "Report (Pix)"], "by app name; the server-only one, the message command and the copies are left out");
        assert_eq!(message_commands(&s, Id(5)).len(), 1);
    }

    #[test]
    fn a_fully_typed_name_and_a_space_picks_that_one_command() {
        let hit = |p: &[&str]| Hit { slash: slash(1, 1, p), app: None };
        let list = [hit(&["role", "add"]), hit(&["role", "remove"]), hit(&["tts"])];
        assert_eq!(exact(&list, "role add ", false), Some(0));
        assert_eq!(exact(&list, "ROLE  Add ", false), Some(0));
        assert_eq!(exact(&list, "role add", false), None, "no space yet");
        assert_eq!(exact(&list, "role ", false), None, "only part of the path");
        assert_eq!(exact(&list, "tts ", true), None, "one is already picked");
        assert_eq!(exact(&[hit(&["tts"]), hit(&["tts"])], "tts ", false), None, "two apps share the name");
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_lowercase).collect()
    }

    #[test]
    fn only_a_command_being_named_opens_the_picker() {
        assert_eq!(query("/"), Some(""));
        assert_eq!(query("/ro"), Some("ro"));
        assert_eq!(query("/role add "), Some("role add "));
        for no in ["", "hi /ro", "/ x", "//x", "/a\nb", " /x"] {
            assert_eq!(query(no), None, "{no:?}");
        }
    }

    #[test]
    fn a_picked_command_lasts_while_the_draft_starts_with_it() {
        assert!(applies("/role add", "/role add") && applies("/role add ", "/role add") && applies("/role add @x", "/role add"));
        for no in ["/role", "/role added", "role add", "", "x /role add"] {
            assert!(!applies(no, "/role add"), "{no:?}");
        }
    }

    #[test]
    fn skipped_letters_and_word_positions_match() {
        let c = slash(1, 1, &["role", "add"]);
        let score = |q: &str| fit(&c, &words(q), q.ends_with(' '));
        assert!(score("").is_some() && score("ro").is_some() && score("r a").is_some() && score("rl ad").is_some());
        assert!(score("add").is_none(), "words line up with the command's words: `add` is not its first word");
        assert!(score("role add x").is_none(), "more words than the command has");
        assert!(score("role ").is_some(), "a space asks for the subcommands");
        assert!(score("role add ").is_none(), "a finished command lists nothing, so the text goes on to its options");
        assert!(score("z").is_none());
        assert!(score("role") < score("rl"), "prefixes beat skipped letters");
        assert!(fit(&slash(2, 1, &["role"]), &words("ro"), false) < score("ro"), "a shorter command first on a tie");
    }

    #[test]
    fn a_translated_name_matches_by_both_names() {
        let mut c = slash(1, 1, &["joke"]);
        c.shown = vec!["witz".into()];
        assert!(fit(&c, &words("wi"), false).is_some() && fit(&c, &words("jo"), false).is_some());
        assert_eq!(c.display(), "/witz");
    }

    #[test]
    fn permissions_contexts_and_age_limits_hide_commands() {
        let admin = Place { guild: true, perms: perm::ADMINISTRATOR, ..Default::default() };
        let member = Place { guild: true, perms: perm::SEND_MESSAGES | perm::USE_APPLICATION_COMMANDS, ..Default::default() };
        let muted = Place { guild: true, perms: perm::SEND_MESSAGES, ..Default::default() };
        let mut c = slash(1, 1, &["ban"]);
        assert!(member.allows(&c, None), "no requirement: everyone");
        assert!(!muted.allows(&c, None), "without Use Application Commands nothing is listed");
        c.needs = Some(perm::BAN_MEMBERS);
        assert!(!member.allows(&c, None) && admin.allows(&c, None));
        assert!(Place { guild: true, perms: perm::BAN_MEMBERS | perm::USE_APPLICATION_COMMANDS, ..Default::default() }.allows(&c, None));
        c.needs = Some(0);
        assert!(!Place { guild: true, perms: perm::ALL & !perm::ADMINISTRATOR, ..Default::default() }.allows(&c, None), "zero is administrators only");
        assert!(admin.allows(&c, None));
        c.needs = None;
        c.contexts = Some(vec![1, 2]);
        assert!(!member.allows(&c, None), "an app that is not for servers");
        c.contexts = None;
        c.nsfw = true;
        assert!(!member.allows(&c, None) && Place { nsfw: true, ..member }.allows(&c, None), "age-restricted: only in an age-restricted channel");

        let dm = Place { dm_with: Some(Id(9)), ..Default::default() };
        let mut d = slash(2, 1, &["hi"]);
        assert!(dm.allows(&d, None));
        d.dm_permission = false;
        assert!(!dm.allows(&d, None), "the older flag");
        d.contexts = Some(vec![1]);
        let bot = IndexApp { id: Id(1), bot_id: Some(Id(9)), ..Default::default() };
        let other = IndexApp { id: Id(1), bot_id: Some(Id(8)), ..Default::default() };
        assert!(dm.allows(&d, Some(&bot)) && !dm.allows(&d, Some(&other)), "context 1 is the DM with that app's bot");
        assert!(!Place::default().allows(&d, Some(&bot)), "and not a group DM");
        d.contexts = Some(vec![2]);
        assert!(Place::default().allows(&d, None), "context 2: any DM");
        d.nsfw = true;
        assert!(!dm.allows(&d, None) && Place { nsfw_in_dms: true, ..dm }.allows(&d, None), "age-restricted in DMs follows the setting");
    }

    #[test]
    fn built_in_commands_are_listed_without_any_app_and_run_by_name() {
        let snapshot = serde_json::from_str(include_str!("../../../tests/fixtures/home/cache/snapshot.json")).unwrap();
        let state = AppState::from_snapshot(snapshot);
        let ch = state.selected_channel.unwrap();
        let (found, rail) = hits(&state, ch, "shr", None);
        assert_eq!(found.iter().map(|h| h.slash.display()).collect::<Vec<_>>(), ["/shrug"]);
        assert_eq!(rail.iter().map(|a| a.id).collect::<Vec<_>>(), [super::super::builtin::APP]);
        assert!(found[0].app.as_ref().is_some_and(|a| a.name == "Built-in"));
        // Among an app's commands (any app index in the fixture), the built-in group comes last.
        let (every, rail) = hits(&state, ch, "", None);
        if rail.len() > 1 {
            assert_eq!(rail.last().map(|a| a.id), Some(super::super::builtin::APP));
            assert!(every.last().is_some_and(|h| h.slash.app == super::super::builtin::APP));
        }
        // A fully typed name with its space is picked as if clicked.
        let (all, _) = hits(&state, ch, "me", None);
        assert_eq!(exact(&all, "me ", false).map(|i| all[i].slash.display()).as_deref(), Some("/me"));
    }
}
