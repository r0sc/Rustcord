//! Server name menu > App directory (apps-019): browse apps by collection, category or search, open
//! an app's page (what it does, pictures, popular commands, what it asks for, links, similar apps)
//! and add it through Rustcord's own authorize screen (`app_authorize`). Every request is one click:
//! opening the directory, Enter or Search, a category, an app, Load more; nothing is asked on a
//! timer or ahead. The Store tab of an app is a plain link that opens Discord's page in the browser.
//! The routes are unconfirmed (`api/apps/directory.rs`): the screens say so when a read fails.
//! The state lives in egui memory and the dialog is drawn from the server header (`server_header`),
//! so it needs nothing in the shared modal list; it closes when the open server changes.
//! Test hook `RUSTCORD_DIRECTORY_DEMO=home|search:<words>|category:<name>|app:<n>|app-store`
//! (offline only): the dialog opens once on that screen, answered by `fixture.rs`.

mod fixture;

use super::{Btn, Pal, UiCx, button};
use crate::api::apps::directory::{AppPage, Category, DirAnswer, DirApp, DirReq, DirSlot, Home, Tag, PAGE};
use crate::api::apps::{install_url, parse_link, store_url, PublicApp};
use crate::backend::Command;
use crate::model::Id;
use crate::theme::Mode;
use crate::ui::icons::{self, Icon};
use crate::ui::images::{circle_image, fit_image, paint_initial};
use crate::ui::messages::{callout, Callout, MenuIcon, menu_item};
use crate::ui::{dialog_closable, semibold};
use egui::{pos2, vec2, Color32, Label, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder, Vec2};
use std::sync::PoisonError;

const WIDTH: f32 = 760.0;
const COLUMNS: usize = 3;
const GAP: f32 = 12.0;
const CARD_H: f32 = 116.0;
const ICON: f32 = 40.0;
/// Apps of a collection shown on the home page.
const SHOWN: usize = 6;
const SUMMARY_MAX: usize = 72;
const DESCRIPTION_MAX: usize = 1200;
const SHOT: Vec2 = vec2(232.0, 130.0);

/// A screen: what was asked, where the answer comes, the answer.
#[derive(Clone)]
struct Page {
    req: DirReq,
    slot: Option<DirSlot>,
    answer: Option<Result<DirAnswer, String>>,
    /// Load more in flight.
    more: Option<DirSlot>,
    /// The last page of a search came back short or empty: no more to load.
    done: bool,
    /// A failed Load more.
    note: Option<String>,
    copied: bool,
    /// Not drawn yet: the first pass scrolls to the top, so a screen never opens at the last one's offset.
    fresh: bool,
}

/// The open directory (egui memory, one per window).
#[derive(Clone)]
struct Dir {
    guild: Id,
    query: String,
    /// Home first; the shown screen last.
    stack: Vec<Page>,
    categories: Vec<Category>,
}

fn key() -> egui::Id {
    egui::Id::unique("rc_app_directory")
}

fn get(ctx: &egui::Context) -> Option<Dir> {
    ctx.data(|d| d.get_temp::<Option<Dir>>(key())).flatten()
}

fn put(ctx: &egui::Context, dir: Option<Dir>) {
    ctx.data_mut(|d| d.insert_temp::<Option<Dir>>(key(), dir));
}

/// The header menu's entry.
pub(super) fn menu_entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, text: Color32) {
    if menu_item(ui, "App directory", MenuIcon::Icon(Icon::Puzzle), text) {
        open(ui.ctx(), cx, guild_id);
    }
}

/// The id in a link to an app's page in the directory (what Copy link gives).
fn link_id(url: &str) -> Option<Id> {
    let rest = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let tail = ["discord.com/application-directory/", "discordapp.com/application-directory/"].iter().find_map(|p| rest.strip_prefix(p))?;
    let digits = &tail[..tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len())];
    digits.parse().ok().filter(|&n: &u64| n != 0).map(Id)
}

/// Whether `url` is an app's directory page (the link then opens it here).
pub fn is_link(url: &str) -> bool {
    link_id(url).is_some()
}

/// A directory link in chat opens that app's page here, on the open server (the dialog is drawn
/// from its header); false without an open server, and the link goes to the browser.
pub fn open_link(ctx: &egui::Context, cx: &mut UiCx<'_>, url: &str) -> bool {
    let (Some(id), Some(guild)) = (link_id(url), cx.state.selected_guild) else { return false };
    let page = ask(cx, guild, DirReq::App(id));
    put(ctx, Some(Dir { guild, query: String::new(), stack: vec![page], categories: Vec::new() }));
    ctx.request_repaint();
    true
}

fn open(ctx: &egui::Context, cx: &mut UiCx<'_>, guild: Id) {
    let home = ask(cx, guild, DirReq::Home);
    put(ctx, Some(Dir { guild, query: String::new(), stack: vec![home], categories: Vec::new() }));
    ctx.request_repaint();
}

/// A screen for `req`, asking for it now (the offline demo answers from the fixture instead).
fn ask(cx: &mut UiCx<'_>, guild: Id, req: DirReq) -> Page {
    let mut page = Page { req: req.clone(), slot: None, answer: None, more: None, done: false, note: None, copied: false, fresh: true };
    if crate::config::offline_mode() {
        page.answer = Some(fixture::answer(&req));
    } else {
        let slot = DirSlot::default();
        cx.cmd.send(Command::Directory { req, guild: Some(guild), slot: slot.clone() });
        page.slot = Some(slot);
    }
    page
}

fn take(slot: &DirSlot) -> Option<Result<DirAnswer, String>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Adds `new` to `have` without repeats; how many were new.
fn merge(have: &mut Vec<DirApp>, new: Vec<DirApp>) -> usize {
    let before = have.len();
    for a in new {
        if !have.iter().any(|h| h.id == a.id) {
            have.push(a);
        }
    }
    have.len() - before
}

/// Takes the answers that arrived.
fn poll(p: &mut Page) {
    if let Some(r) = p.slot.as_ref().and_then(take) {
        (p.slot, p.answer) = (None, Some(r));
    }
    if let Some(r) = p.more.as_ref().and_then(take) {
        p.more = None;
        match (r, &mut p.answer) {
            (Ok(DirAnswer::Results { apps, page }), Some(Ok(DirAnswer::Results { apps: have, page: at }))) => {
                let (short, added) = (apps.len() < PAGE, merge(have, apps));
                p.done = short || added == 0;
                *at = page;
            }
            (Err(e), _) => p.note = Some(e),
            _ => {}
        }
    }
}

/// Does the shown search page offer Load more: a full last page, nothing in flight.
fn can_load_more(p: &Page) -> bool {
    match &p.answer {
        Some(Ok(DirAnswer::Results { apps, page })) => !p.done && p.more.is_none() && apps.len() >= PAGE * *page as usize,
        _ => false,
    }
}

enum Act {
    Close,
    Back,
    Search(String),
    Category(Category),
    Open(Id),
    Retry,
    More,
    Add(String),
    Copy(Id),
    Link(String),
}

/// The dialog while it is open (called from `server_header`).
pub(super) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    demo_open(ctx, cx, guild_id);
    let Some(mut dir) = get(ctx) else { return };
    if dir.guild != guild_id {
        return put(ctx, None);
    }
    for p in &mut dir.stack {
        poll(p);
    }
    if let (Some(Ok(DirAnswer::Home(h))), true) = (dir.stack[0].answer.as_ref(), dir.categories.is_empty()) {
        dir.categories = h.categories.clone();
    }
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let resp = dialog_closable(ctx, &theme, "rc_app_directory", WIDTH, "App directory", true, |ui| body(ui, cx, &pal, &mut dir));
    match resp.inner {
        Some(Act::Close) => return put(ctx, None),
        Some(Act::Back) => {
            dir.stack.pop();
            if let Some(p) = dir.stack.last_mut() {
                p.fresh = true;
            }
        }
        Some(Act::Search(q)) => {
            dir.query = q.clone();
            let req = DirReq::Search { query: q, category: None, page: 1 };
            replace_or_push(cx, &mut dir, req);
        }
        Some(Act::Category(c)) => {
            dir.query.clear();
            let req = DirReq::Search { query: String::new(), category: Some(c.id), page: 1 };
            replace_or_push(cx, &mut dir, req);
        }
        Some(Act::Open(id)) => {
            let page = ask(cx, guild_id, DirReq::App(id));
            dir.stack.push(page);
        }
        Some(Act::Retry) => {
            let req = dir.stack.last().map(|p| p.req.clone());
            if let Some(req) = req {
                let page = ask(cx, guild_id, req);
                *dir.stack.last_mut().expect("a screen") = page;
            }
        }
        Some(Act::More) => {
            if let Some(p) = dir.stack.last_mut() {
                more(cx, guild_id, p);
            }
        }
        Some(Act::Add(url)) => {
            // An oauth2 link opens the authorize screen with this server picked; any other install page is the app's own site.
            let link = with_guild(&url, guild_id);
            if !crate::ui::app_authorize::open_link(ctx, &link) {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
        }
        Some(Act::Copy(id)) => {
            ctx.copy_text(format!("https://discord.com/application-directory/{id}"));
            if let Some(p) = dir.stack.last_mut() {
                p.copied = true;
            }
        }
        Some(Act::Link(url)) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        None if resp.should_close() => return put(ctx, None),
        None => {}
    }
    put(ctx, Some(dir));
}

/// A new search replaces a search on top (Back goes home), anything else is pushed.
fn replace_or_push(cx: &mut UiCx<'_>, dir: &mut Dir, req: DirReq) {
    let page = ask(cx, dir.guild, req);
    if matches!(dir.stack.last().map(|p| &p.req), Some(DirReq::Search { .. })) {
        *dir.stack.last_mut().expect("a screen") = page;
    } else {
        dir.stack.push(page);
    }
}

/// Load more: the next page of the shown search, one request.
fn more(cx: &mut UiCx<'_>, guild: Id, p: &mut Page) {
    let (DirReq::Search { query, category, .. }, Some(Ok(DirAnswer::Results { page, .. }))) = (&p.req, &p.answer) else { return };
    let req = DirReq::Search { query: query.clone(), category: category.clone(), page: page + 1 };
    p.note = None;
    if crate::config::offline_mode() {
        p.done = true;
        return;
    }
    let slot = DirSlot::default();
    cx.cmd.send(Command::Directory { req, guild: Some(guild), slot: slot.clone() });
    p.more = Some(slot);
}

fn body(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, dir: &mut Dir) -> Option<Act> {
    if dir.stack.last_mut().is_some_and(|p| std::mem::take(&mut p.fresh)) {
        ui.scroll_to_cursor(Some(egui::Align::TOP));
    }
    let mut act = toolbar(ui, pal, dir);
    ui.add_space(4.0);
    let Some(page) = dir.stack.last().cloned() else { return Some(Act::Close) };
    let inner = match &page.answer {
        None => {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(20.0).color(pal.muted)));
            ui.add_space(24.0);
            None
        }
        Some(Err(e)) => failed(ui, pal, e),
        Some(Ok(DirAnswer::Home(h))) => home(ui, cx, pal, h),
        Some(Ok(DirAnswer::Results { apps, .. })) => results(ui, cx, pal, &page, apps, &dir.categories),
        Some(Ok(DirAnswer::App(a))) => app_page(ui, cx, pal, &page, a),
    };
    act = act.or(inner);
    act
}

/// Back, the search box and Search.
fn toolbar(ui: &mut egui::Ui, pal: &Pal, dir: &mut Dir) -> Option<Act> {
    let mut act = None;
    ui.horizontal(|ui| {
        if dir.stack.len() > 1 && button(ui, pal, Btn::Ghost, "Back", true).on_hover_text("Back to the last screen").clicked() {
            act = Some(Act::Back);
        }
        let go = ui.add_sized(vec2((ui.available_width() - 88.0).max(120.0), 32.0), egui::TextEdit::singleline(&mut dir.query).hint_text("Search apps"));
        let enter = go.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let typed = !dir.query.trim().is_empty();
        let clicked = button(ui, pal, Btn::Secondary, "Search", typed).on_hover_text("Search the directory for these words").clicked();
        if (enter || clicked) && typed {
            act = Some(Act::Search(dir.query.trim().to_owned()));
        }
    });
    act
}

fn failed(ui: &mut egui::Ui, pal: &Pal, error: &str) -> Option<Act> {
    let msg = if error.ends_with('.') { error.to_owned() } else { format!("{error}.") };
    callout(ui, pal, Callout::Danger, &format!("The directory could not be loaded. {msg} Discord's routes for it are not confirmed, so this may be the app and not your connection."));
    ui.add_space(4.0);
    button(ui, pal, Btn::Secondary, "Try again", true).clicked().then_some(Act::Retry)
}

fn heading(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).font(semibold(pal.heading())).color(pal.text));
}

fn home(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, h: &Home) -> Option<Act> {
    let mut act = None;
    ui.label(RichText::new("Find apps to add to this server or to your own apps.").size(pal.ui()).color(pal.muted));
    if !h.categories.is_empty() {
        heading(ui, pal, "Categories");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for c in &h.categories {
                if chip_button(ui, pal, &c.name).on_hover_text(format!("Apps in {}", c.name)).clicked() {
                    act = Some(Act::Category(c.clone()));
                }
            }
        });
    }
    for c in &h.collections {
        heading(ui, pal, &c.name);
        if let Some(d) = &c.description {
            ui.label(RichText::new(d).size(pal.meta()).color(pal.muted));
        }
        ui.add_space(4.0);
        act = act.or_else(|| grid(ui, cx, pal, &c.apps[..c.apps.len().min(SHOWN)]).map(Act::Open));
        if c.apps.len() > SHOWN {
            ui.label(RichText::new(format!("{} more: search for them above.", c.apps.len() - SHOWN)).size(pal.meta()).color(pal.muted));
        }
    }
    if h.collections.is_empty() && h.categories.is_empty() {
        ui.add_space(16.0);
        ui.label(RichText::new("Discord listed no apps here.").size(pal.ui()).color(pal.muted));
    }
    act
}

fn results(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, page: &Page, apps: &[DirApp], categories: &[Category]) -> Option<Act> {
    let DirReq::Search { query, category, .. } = &page.req else { return None };
    let named = category.as_deref().and_then(|c| categories.iter().find(|k| k.id == c)).map(|c| c.name.clone());
    let title = match (query.trim(), named) {
        ("", Some(n)) => n,
        ("", None) => "Apps".to_owned(),
        (q, _) => format!("Results for \u{201c}{q}\u{201d}"),
    };
    heading(ui, pal, &title);
    if apps.is_empty() {
        ui.label(RichText::new("No apps matched. Try other words or pick a category on the home page.").size(pal.ui()).color(pal.muted));
        return None;
    }
    ui.add_space(4.0);
    let mut act = grid(ui, cx, pal, apps).map(Act::Open);
    if let Some(n) = &page.note {
        ui.add_space(4.0);
        callout(ui, pal, Callout::Danger, &format!("More apps could not be loaded. {n}"));
    }
    if page.more.is_some() {
        ui.add_space(8.0);
        ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(16.0).color(pal.muted)));
    } else if can_load_more(page) {
        ui.add_space(8.0);
        let r = ui.vertical_centered(|ui| button(ui, pal, Btn::Secondary, "Load more", true)).inner;
        if r.on_hover_text("Loads the next page of results").clicked() {
            act = Some(Act::More);
        }
    }
    act
}

/// Cards in rows of `COLUMNS`; the app clicked.
fn grid(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, apps: &[DirApp]) -> Option<Id> {
    let w = ((ui.available_width() - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32).floor();
    let mut hit = None;
    for row in apps.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for a in row {
                if card(ui, cx, pal, a, w).clicked() {
                    hit = Some(a.id);
                }
            }
        });
    }
    hit
}

fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, a: &DirApp, w: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(w, CARD_H), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &a.name));
    if ui.is_rect_visible(rect) {
        let radius = pal.card_radius();
        // E1 card (DESIGN 6.1): a fill and a hairline edge, the stronger edge in High Contrast.
        let edge = if pal.tk.mode == Mode::HighContrast { pal.tk.edge } else { pal.tk.rule };
        ui.painter().rect(rect, radius, if r.hovered() { pal.tk.hover } else { pal.bg }, Stroke::new(1.0, edge), StrokeKind::Inside);
        if r.has_focus() {
            ui.painter().rect_stroke(rect, radius, Stroke::new(2.0, pal.tk.focus), StrokeKind::Inside);
        }
        let inner = rect.shrink(12.0);
        app_icon(ui, cx, a.id, &a.name, a.icon.as_deref(), Rect::from_min_size(inner.min, Vec2::splat(ICON)));
        let text = Rect::from_min_max(pos2(inner.left() + ICON + 10.0, inner.top()), inner.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(text).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(text.intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing.y = 2.0;
        child.add(Label::new(RichText::new(&a.name).font(semibold(pal.ui())).color(pal.text)).truncate().selectable(false));
        if !a.tags.is_empty() {
            let tags = a.tags.iter().map(|t| Tag::label(*t)).collect::<Vec<_>>().join(" · ");
            child.add(Label::new(RichText::new(tags).size(pal.label()).color(pal.tk.accent_ink)).truncate().selectable(false));
        }
        if let Some(s) = &a.summary {
            child.add(Label::new(RichText::new(clip(s, SUMMARY_MAX)).size(pal.meta()).color(pal.muted)).wrap().selectable(false));
        }
    }
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(a.categories.join(", "))
}

fn app_icon(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, name: &str, icon: Option<&str>, rect: Rect) {
    match icon.and_then(|h| crate::api::cdn::app_icon_url(id, h, 128)) {
        Some(url) => {
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            circle_image(&mut child, cx.images, &url, rect.width(), false);
        }
        None => paint_initial(ui.painter(), rect, rect.width() / 2.0, id.0, name, ui.visuals().dark_mode),
    }
}

fn chip_button(ui: &mut egui::Ui, pal: &Pal, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(pal.ui()), pal.text);
    let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 24.0, 32.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    ui.painter().rect_filled(rect, 16, if r.hovered() { pal.tk.selected } else { pal.tk.chip });
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 16, Stroke::new(2.0, pal.tk.focus), StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, pal.text);
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small label chip (Partner, In-app purchases, a category).
fn tag_chip(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    // One painted box: a framed label inside a wrapping row would break the text one letter per line.
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(pal.label()), pal.text);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12.0, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 4, pal.tk.chip);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, pal.text);
}

/// An oauth2 install link with this server picked (a real query pair: a custom link may have no
/// query yet, or a #fragment); any other install page as it is.
fn with_guild(url: &str, guild_id: Id) -> String {
    match reqwest::Url::parse(url) {
        Ok(mut u) if parse_link(url).is_some() => {
            u.query_pairs_mut().append_pair("guild_id", &guild_id.to_string());
            u.to_string()
        }
        _ => url.to_owned(),
    }
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    let end = cut.rfind(char::is_whitespace).filter(|&i| i > max / 2).unwrap_or(cut.len());
    format!("{}\u{2026}", cut[..end].trim_end())
}

/// The permission bits an app asks, as Discord sends them (a decimal string or a number).
fn asked_bits(app: &PublicApp) -> u64 {
    let v = app.install_params.as_ref().and_then(|p| p.permissions.as_ref());
    v.and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())).unwrap_or(0)
}

/// Names of the permissions in `bits`, in the roles page's order; a bit with no name last.
fn permission_names(bits: u64) -> Vec<String> {
    let mut out: Vec<String> = crate::ui::server_settings::perm_names().filter(|(b, _)| bits >> b & 1 == 1).map(|(_, n)| n.to_owned()).collect();
    let known: Vec<u8> = crate::ui::server_settings::perm_names().map(|(b, _)| b).collect();
    out.extend((0..64u8).filter(|b| bits >> b & 1 == 1 && !known.contains(b)).map(|b| format!("Permission {b}")));
    out
}

fn app_page(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, page: &Page, a: &AppPage) -> Option<Act> {
    let mut act = None;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
        app_icon(ui, cx, a.app.id, &a.app.name, a.app.icon.as_deref(), rect);
        ui.vertical(|ui| {
            ui.label(RichText::new(&a.app.name).font(semibold(pal.title())).color(pal.text));
            if !a.app.tags.is_empty() || !a.app.categories.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for t in &a.app.tags {
                        tag_chip(ui, pal, Tag::label(*t));
                    }
                    for c in &a.app.categories {
                        tag_chip(ui, pal, c);
                    }
                });
            }
        });
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let url = install_url(&a.public).map(|u| u.to_string());
        let own = url.as_deref().is_some_and(|u| parse_link(u).is_some());
        let tip = match (&url, own) {
            (None, _) => "This app is not public: only its owner can add it",
            (_, true) => "Opens Rustcord's Add app screen; nothing is added until you click Authorize there",
            _ => "Opens the app's own install page in your browser",
        };
        if button(ui, pal, Btn::Primary, "Add app", url.is_some()).on_hover_text(tip).clicked() {
            act = url.map(Act::Add);
        }
        let copy = if page.copied { "Copied" } else { "Copy link" };
        if button(ui, pal, Btn::Secondary, copy, true).on_hover_text("Copies the app's link in the directory").clicked() {
            act = Some(Act::Copy(a.app.id));
        }
    });
    ui.add_space(8.0);
    tabs(ui, pal, a, &mut act);
    if let Some(d) = &a.description {
        heading(ui, pal, "About");
        ui.add(Label::new(RichText::new(clip(d, DESCRIPTION_MAX)).size(pal.ui()).color(pal.text)).wrap());
    }
    if !a.screenshots.is_empty() {
        heading(ui, pal, "Pictures");
        egui::ScrollArea::horizontal().id_salt("rc_directory_shots").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                for url in &a.screenshots {
                    fit_image(ui, cx.images, url, SHOT, Some(SHOT), false);
                }
            });
        });
    }
    if !a.commands.is_empty() {
        heading(ui, pal, "Popular commands");
        for (name, what) in &a.commands {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("/{name}")).font(semibold(pal.ui())).color(pal.text));
                if let Some(w) = what {
                    ui.label(RichText::new(w).size(pal.ui()).color(pal.muted));
                }
            });
        }
    }
    let perms = permission_names(asked_bits(&a.public));
    if !perms.is_empty() {
        heading(ui, pal, "Permissions it asks for");
        ui.label(RichText::new("You see these again, and can untick any, before anything is added.").size(pal.meta()).color(pal.muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for p in &perms {
                tag_chip(ui, pal, p);
            }
        });
    }
    if !a.links.is_empty() {
        heading(ui, pal, "Links");
        for (label, url) in &a.links {
            let r = ui.add(Label::new(RichText::new(*label).size(pal.ui()).color(pal.link)).sense(Sense::click()));
            if r.gained_focus() {
                r.scroll_to_me(None);
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("Opens {url} in your browser")).clicked() {
                act = Some(Act::Link(url.clone()));
            }
        }
    }
    if !a.similar.is_empty() {
        heading(ui, pal, "Similar apps");
        ui.add_space(4.0);
        act = act.or_else(|| grid(ui, cx, pal, &a.similar[..a.similar.len().min(SHOWN)]).map(Act::Open));
    }
    act
}

/// Overview (this page) and Store (a link to Discord's page, shown for an app that sells things).
fn tabs(ui: &mut egui::Ui, pal: &Pal, a: &AppPage, act: &mut Option<Act>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let overview = ui.label(RichText::new("Overview").font(semibold(pal.ui())).color(pal.text));
        ui.painter().hline(overview.rect.x_range(), overview.rect.bottom() + 2.0, Stroke::new(2.0, pal.tk.accent_ink));
        if let Some(url) = store_url(&a.public) {
            let r = ui.add(Label::new(RichText::new("Store").size(pal.ui()).color(pal.link)).sense(Sense::click()));
            icons::paint(ui.painter(), Icon::External, Rect::from_center_size(pos2(r.rect.right() + 8.0, r.rect.center().y), Vec2::splat(12.0)), pal.link, pal.tk.raised);
            ui.add_space(12.0);
            if r.gained_focus() {
                r.scroll_to_me(None);
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Opens the app's store on Discord's website in your browser").clicked() {
                *act = Some(Act::Link(url.to_string()));
            }
        }
    });
    ui.add_space(4.0);
}

/// Test hook: opens the demo screen once, on the first pass of the open server.
fn demo_open(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(spec) = std::env::var("RUSTCORD_DIRECTORY_DEMO").ok().filter(|_| crate::config::offline_mode()) else { return };
    ONCE.call_once(|| {
        open(ctx, cx, guild_id);
        let Some(mut dir) = get(ctx) else { return };
        let (name, arg) = spec.split_once(':').unwrap_or((spec.as_str(), ""));
        let req = match name {
            "search" => Some(DirReq::Search { query: arg.to_owned(), category: None, page: 1 }),
            "category" => Some(DirReq::Search { query: String::new(), category: Some(arg.to_lowercase()), page: 1 }),
            "app" | "app-store" => Some(DirReq::App(Id(1_565_443_437_363_200_101 + arg.parse::<u64>().unwrap_or(if name == "app-store" { 1 } else { 0 })))),
            _ => None,
        };
        if let Some(req) = req {
            if let DirReq::Search { query, .. } = &req {
                dir.query = query.clone();
            }
            let page = ask(cx, guild_id, req);
            dir.stack.push(page);
            put(ctx, Some(dir));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: u64) -> DirApp {
        DirApp { id: Id(id), name: format!("a{id}"), ..Default::default() }
    }

    #[test]
    fn merging_drops_repeats_and_says_how_many_were_new() {
        let mut have = vec![app(1), app(2)];
        assert_eq!(merge(&mut have, vec![app(2), app(3)]), 1);
        assert_eq!(have.iter().map(|a| a.id.0).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(merge(&mut have, vec![app(1)]), 0);
    }

    #[test]
    fn load_more_follows_a_full_page_only() {
        let full: Vec<DirApp> = (1..=PAGE as u64).map(app).collect();
        let mut p = Page { req: DirReq::Home, slot: None, answer: Some(Ok(DirAnswer::Results { apps: full, page: 1 })), more: None, done: false, note: None, copied: false, fresh: true };
        assert!(can_load_more(&p));
        p.done = true;
        assert!(!can_load_more(&p));
        p.done = false;
        p.more = Some(DirSlot::default());
        assert!(!can_load_more(&p));
        p.more = None;
        p.answer = Some(Ok(DirAnswer::Results { apps: vec![app(1)], page: 1 }));
        assert!(!can_load_more(&p));
    }

    #[test]
    fn the_next_page_is_merged_and_a_short_page_ends_the_list() {
        let full: Vec<DirApp> = (1..=PAGE as u64).map(app).collect();
        let slot = DirSlot::default();
        let mut p = Page { req: DirReq::Home, slot: None, answer: Some(Ok(DirAnswer::Results { apps: full, page: 1 })), more: Some(slot.clone()), done: false, note: None, copied: false, fresh: true };
        *slot.lock().unwrap() = Some(Ok(DirAnswer::Results { apps: vec![app(100), app(101)], page: 2 }));
        poll(&mut p);
        let Some(Ok(DirAnswer::Results { apps, page })) = &p.answer else { panic!("results") };
        assert_eq!((apps.len(), *page, p.done, p.more.is_none()), (PAGE + 2, 2, true, true));
        let slot = DirSlot::default();
        p.more = Some(slot.clone());
        *slot.lock().unwrap() = Some(Err("Rate limited".into()));
        poll(&mut p);
        assert_eq!(p.note.as_deref(), Some("Rate limited"));
    }

    #[test]
    fn permission_bits_are_named_and_read_from_a_string_or_a_number() {
        let with = |p: serde_json::Value| PublicApp { install_params: Some(crate::api::apps::InstallParams { scopes: None, permissions: Some(p) }), ..Default::default() };
        let a = with("8".into());
        assert_eq!(asked_bits(&a), 8);
        assert_eq!(permission_names(8), ["Administrator"]);
        assert_eq!(asked_bits(&with(serde_json::json!(2048))), 2048);
        assert_eq!(asked_bits(&PublicApp::default()), 0);
        assert_eq!(permission_names(1 << 63).len(), 1);
    }

    #[test]
    fn a_directory_link_names_its_app() {
        assert_eq!(link_id("https://discord.com/application-directory/1565443437363200101"), Some(Id(1_565_443_437_363_200_101)));
        assert_eq!(link_id("http://www.discord.com/application-directory/12?x=1"), Some(Id(12)));
        assert_eq!(link_id("https://discord.com/application-directory/"), None);
        assert_eq!(link_id("https://discord.com/application-directory/abc"), None);
        assert_eq!(link_id("https://example.com/application-directory/12"), None);
    }

    #[test]
    fn add_app_picks_this_server_as_a_query_pair() {
        let g = Id(42);
        let picked = |u: &str| parse_link(&with_guild(u, g)).and_then(|l| l.guild_id);
        assert_eq!(picked("https://discord.com/oauth2/authorize?client_id=7&scope=bot"), Some(g));
        assert_eq!(picked("https://discord.com/oauth2/authorize?client_id=7&scope=bot#top"), Some(g), "before the fragment");
        assert_eq!(with_guild("https://example.com/install#x", g), "https://example.com/install#x", "not an oauth2 link");
    }

    #[test]
    fn long_text_is_cut_at_a_word() {
        assert_eq!(clip("short", 10), "short");
        let c = clip("one two three four five six", 15);
        assert!(c.ends_with('\u{2026}') && c.chars().count() <= 16, "{c}");
        assert!(!c.contains("thr\u{2026}"));
    }
}
