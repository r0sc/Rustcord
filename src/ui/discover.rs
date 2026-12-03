//! Discover (the tile at the bottom of the server list): a window to find servers that list
//! themselves. Categories as chips, a search field (Enter or Search), a grid of server cards and
//! Load more; a click on a card opens that server read-only (picture, counts, description,
//! keywords, its emoji) with Join on the existing join path (`guild_card::action`: the captcha
//! Discord asks for is shown for the user, never solved). Every request follows one user action
//! (opening, a chip, Enter, Load more, a card, Try again); nothing is prefetched or timed. The
//! routes are unconfirmed (api/community/discover.rs); offline a fixture answers instead.
//! The window's state lives in egui's memory while it is open (`Discover`), so `ui/mod.rs` needs
//! one call (`show`). Test hook: `RUSTCORD_NAV_DEMO=discover[:search=<text>|category=<id>|
//! more|card=<id>]` opens it offline (once).

use super::guild_card;
use super::icons::Icon;
use super::messages::{Btn, Pal, button, focus_ring, vector_icon};
use super::{UiCx, dialog, one_line, semibold};
use crate::api::cdn;
use crate::api::community::{DISCOVER_PAGE, DiscoverCategory, DiscoverListing, DiscoverPage, DiscoverPreview};
use crate::backend::{CategoriesSlot, Command, CommunityCommand, Fetch, ListSlot, PreviewSlot};
use crate::model::{GuildProfile, Id};
use egui::{Color32, CornerRadius, FontId, Key, Rect, RichText, Sense, TextEdit, Vec2, pos2, vec2};
use std::sync::{Mutex, PoisonError};

const WIDTH: f32 = 960.0;
const GAP: f32 = 12.0;
const CARD_MIN_W: f32 = 270.0;
const CARD_H: f32 = 232.0;
const PIC_H: f32 = 96.0;
const ICON: f32 = 48.0;

/// The window's state, kept in egui's memory under `id()` while it is open.
#[derive(Clone, Default)]
struct Discover {
    categories: Option<CategoriesSlot>,
    cats: Fetch<Vec<DiscoverCategory>>,
    category: Option<u32>,
    /// The search field, and the text the cards below answer.
    text: String,
    applied: String,
    cards: Vec<DiscoverListing>,
    total: u32,
    /// Another page can be asked for.
    more: bool,
    /// The list request on its way, and how the last one failed.
    page: Option<ListSlot>,
    error: Option<String>,
    /// A card opened: its listing and the preview request.
    detail: Option<(DiscoverListing, PreviewSlot)>,
    /// The server I was in when it opened: a join that takes me elsewhere closes it.
    opened_in: Option<Id>,
}

fn id() -> egui::Id {
    egui::Id::unique("rc_discover")
}

/// Is the window open?
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Discover>(id()).is_some())
}

/// Esc closes the window. The server bar draws before the chat, whose own Esc (mark read) would
/// take the key first, so the bar's tile asks here each frame.
pub fn close_on_escape(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if is_open(ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        && let Some(st) = ctx.data_mut(|d| d.remove_temp::<Discover>(id()))
    {
        for url in st.urls() {
            cx.images.remove(&url);
        }
    }
}

/// The Discover tile: opens the window and asks for its categories and the first page.
pub fn open(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if is_open(ctx) {
        return;
    }
    let mut st = Discover { opened_in: cx.state.selected_guild, ..Default::default() };
    let slot = CategoriesSlot::default();
    request_categories(cx, &slot);
    st.categories = Some(slot);
    load(cx, &mut st, 0);
    ctx.data_mut(|d| d.insert_temp(id(), st));
}

fn take<T>(slot: &Mutex<Fetch<T>>) -> Fetch<T> {
    std::mem::replace(&mut *slot.lock().unwrap_or_else(PoisonError::into_inner), Fetch::Loading)
}

fn put<T>(slot: &Mutex<Fetch<T>>, v: Fetch<T>) {
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = v;
}

fn request_categories(cx: &mut UiCx<'_>, slot: &CategoriesSlot) {
    if crate::config::offline_mode() {
        put(slot, Fetch::Ready(fixture::categories()));
    } else {
        cx.cmd.send(Command::Community(CommunityCommand::DiscoverCategories { slot: slot.clone() }));
    }
}

/// Asks for the cards from `offset` on (0 = a fresh list for the chip and text now applied).
fn load(cx: &mut UiCx<'_>, st: &mut Discover, offset: u32) {
    if offset == 0 {
        st.cards.clear();
        (st.total, st.more) = (0, false);
        st.applied = st.text.trim().to_owned();
    }
    st.error = None;
    let slot = ListSlot::default();
    if crate::config::offline_mode() {
        put(&slot, Fetch::Ready(fixture::page(&st.applied, st.category, offset)));
    } else {
        let (query, category) = (st.applied.clone(), st.category);
        cx.cmd.send(Command::Community(CommunityCommand::DiscoverList { query, category, offset, slot: slot.clone() }));
    }
    st.page = Some(slot);
}

fn open_card(cx: &mut UiCx<'_>, st: &mut Discover, listing: DiscoverListing) {
    let slot = PreviewSlot::default();
    if crate::config::offline_mode() {
        put(&slot, Fetch::Ready(fixture::preview(&listing)));
    } else {
        cx.cmd.send(Command::Community(CommunityCommand::DiscoverPreview { guild_id: listing.id, slot: slot.clone() }));
    }
    st.detail = Some((listing, slot));
}

impl Discover {
    /// Takes in what the backend answered since the last pass.
    fn poll(&mut self) {
        if let Some(slot) = &self.categories
            && !matches!(*slot.lock().unwrap_or_else(PoisonError::into_inner), Fetch::Loading)
        {
            self.cats = take(slot);
            self.categories = None;
        }
        let Some(slot) = &self.page else { return };
        match take(slot) {
            Fetch::Loading => {}
            Fetch::Ready(p) => {
                self.more = p.guilds.len() >= DISCOVER_PAGE as usize || p.total as usize > self.cards.len() + p.guilds.len();
                self.total = p.total;
                for g in p.guilds {
                    if !self.cards.iter().any(|c| c.id == g.id) {
                        self.cards.push(g);
                    }
                }
                self.page = None;
            }
            Fetch::Failed(e) => {
                self.error = Some(e);
                self.page = None;
            }
        }
    }

    /// The pictures this window loaded.
    fn urls(&self) -> Vec<String> {
        let cards = self.cards.iter().chain(self.detail.iter().map(|d| &d.0));
        cards.flat_map(|l| [icon_url(l, 96), splash_url(l)]).flatten().collect()
    }
}

fn icon_url(l: &DiscoverListing, size: u32) -> Option<String> {
    cdn::guild_icon_hash_url(l.id, l.icon.as_deref()?, size, false)
}

fn splash_url(l: &DiscoverListing) -> Option<String> {
    cdn::discovery_splash_url(l.id, l.splash.as_deref()?, 600)
}

/// 1284 -> "1,284".
fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn members(n: u32) -> String {
    format!("{} {}", thousands(n), if n == 1 { "member" } else { "members" })
}

/// Cards per row for a window `width` wide.
fn columns(width: f32) -> usize {
    (((width + GAP) / (CARD_MIN_W + GAP)).floor() as usize).clamp(1, 3)
}

/// The window, drawn once per pass after the page (`show_modals`).
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    demo(ctx, cx);
    let Some(mut st) = ctx.data_mut(|d| d.remove_temp::<Discover>(id())) else { return };
    st.poll();
    let theme = cx.theme.clone();
    let title = if st.detail.is_some() { "Server preview" } else { "Discover servers" };
    // A fixed height (the dialog's own cap less its margins and title), so a search or a card does not resize it.
    let height = (ctx.content_rect().height() - 232.0).max(120.0);
    let resp = dialog(ctx, &theme, "rc_discover_dialog", WIDTH, title, |ui| {
        ui.set_min_height(height);
        if st.detail.is_some() {
            detail(ui, cx, &mut st);
        } else {
            browse(ui, cx, &mut st);
        }
    });
    let moved = cx.state.selected_guild.is_some() && cx.state.selected_guild != st.opened_in;
    if resp.should_close() || moved {
        for url in st.urls() {
            cx.images.remove(&url);
        }
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id(), st));
}

fn browse(ui: &mut egui::Ui, cx: &mut UiCx<'_>, st: &mut Discover) {
    let pal = Pal::new(cx.theme);
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    // Search: Enter in the field or the button.
    let mut search = false;
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 88.0).max(120.0);
        let edit = ui.add(TextEdit::singleline(&mut st.text).hint_text("Search for servers").char_limit(100).desired_width(w));
        search = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        search |= button(ui, &pal, Btn::Primary, "Search", true).clicked();
    });
    // Categories.
    ui.horizontal_wrapped(|ui| {
        // A chip moves to the next row whole instead of wrapping its label.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let all = st.category.is_none();
        if button(ui, &pal, if all { Btn::Primary } else { Btn::Secondary }, "All", true).clicked() && !all {
            st.category = None;
            search = true;
        }
        match &st.cats {
            Fetch::Ready(list) => {
                for c in list.iter().filter(|c| c.primary).cloned() {
                    let on = st.category == Some(c.id);
                    if button(ui, &pal, if on { Btn::Primary } else { Btn::Secondary }, &c.name, true).clicked() && !on {
                        st.category = Some(c.id);
                        search = true;
                    }
                }
            }
            Fetch::Loading => {
                ui.label(RichText::new("Loading categories…").size(pal.meta()).color(pal.muted));
            }
            Fetch::Failed(_) => {
                ui.label(RichText::new("The categories aren't available.").size(pal.meta()).color(pal.muted));
            }
        }
    });
    if search {
        load(cx, st, 0);
    }
    ui.add_space(4.0);
    let heading = if st.applied.is_empty() { "Servers".to_owned() } else { format!("Results for “{}”", st.applied) };
    ui.horizontal(|ui| {
        ui.label(RichText::new(heading).font(semibold(pal.heading())).color(pal.text));
        if st.total > 0 {
            ui.label(RichText::new(format!("{} {}", thousands(st.total), if st.total == 1 { "server" } else { "servers" })).size(pal.meta()).color(pal.muted));
        }
    });
    if let Some(e) = st.error.clone() {
        ui.label(RichText::new(format!("Couldn't load the servers. {}", e.trim_end_matches('.'))).size(pal.ui()).color(pal.danger));
        if button(ui, &pal, Btn::Secondary, "Try again", true).clicked() {
            let offset = u32::try_from(st.cards.len()).unwrap_or(0);
            load(cx, st, offset);
        }
    }
    if st.cards.is_empty() && st.error.is_none() {
        let text = if st.page.is_some() { "Loading servers…" } else { "No servers found. Try another search or category." };
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(text).color(pal.muted)));
        ui.add_space(24.0);
    }
    let cols = columns(ui.available_width());
    let w = (ui.available_width() - GAP * (cols as f32 - 1.0)) / cols as f32;
    let mut opened = None;
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    for row in st.cards.chunks(cols) {
        ui.horizontal(|ui| {
            for l in row {
                if card(ui, cx, &pal, l, w) {
                    opened = Some(l.clone());
                }
            }
        });
    }
    if let Some(l) = opened {
        open_card(cx, st, l);
    }
    if !st.cards.is_empty() {
        ui.horizontal(|ui| {
            let shown = st.cards.len();
            let of = if st.total as usize > shown { format!("Showing {shown} of {}", thousands(st.total)) } else { format!("Showing {shown}") };
            ui.label(RichText::new(of).size(pal.meta()).color(pal.muted));
            if st.more && button(ui, &pal, Btn::Secondary, if st.page.is_some() { "Loading…" } else { "Load more" }, st.page.is_none()).clicked() {
                load(cx, st, u32::try_from(shown).unwrap_or(0));
            }
        });
    }
}

/// The picture colour of a card without a splash: the server's own seed colour.
fn fallback(l: &DiscoverListing, dark: bool) -> Color32 {
    super::images::initial_colors(l.id.0, dark).0
}

/// A cover image into `rect` (rounded `r` at the top, and the bottom too when `all`), else `fill`.
fn cover(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, (r, all): (u8, bool), url: Option<String>, fill: Color32) {
    let top = if all { CornerRadius::same(r) } else { CornerRadius { nw: r, ne: r, sw: 0, se: 0 } };
    match url.and_then(|u| cx.images.get(ui.ctx(), &u, 600, false)) {
        Some(tex) => {
            let uv = super::profile::cover_uv(tex.size, rect.size());
            ui.painter().add(egui::epaint::RectShape::filled(rect, top, Color32::WHITE).with_texture(tex.id, uv));
        }
        None => {
            ui.painter().rect_filled(rect, top, fill);
        }
    }
}

/// A server's icon in `rect`: its picture, else its initial.
fn icon(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, rect: Rect, l: &DiscoverListing) {
    match icon_url(l, 96).and_then(|u| cx.images.get(ui.ctx(), &u, 96, false)) {
        Some(tex) => egui::Image::from_texture(tex).corner_radius(f32::from(pal.card_radius()) * 0.75).paint_at(ui, rect),
        None => super::images::paint_initial(ui.painter(), rect, f32::from(pal.card_radius()) * 0.75, l.id.0, &l.name, pal.dark),
    }
}

/// The name's mark (Verified, Partnered) and its tooltip.
fn mark(l: &DiscoverListing) -> Option<(Icon, &'static str)> {
    super::icons::guild_mark(&l.features, 0).filter(|(m, _)| matches!(m, Icon::Verified | Icon::Partnered))
}

/// Online dot and count, then the member count: one meta line from `at`.
fn counts(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, at: egui::Pos2, l: &DiscoverListing, max_w: f32) {
    let online = super::presence_color(crate::model::Presence::Online, &theme.colors);
    let mut x = at.x;
    for (dot, text) in [(online, format!("{} online", thousands(l.online))), (pal.muted, members(l.members))] {
        if text.starts_with("0 online") {
            continue;
        }
        ui.painter().circle_filled(pos2(x + 4.0, at.y), 4.0, dot);
        let g = one_line(ui, text, FontId::proportional(pal.meta()), pal.muted, (at.x + max_w - x - 18.0).max(0.0));
        let width = g.size().x;
        ui.painter().galley(pos2(x + 14.0, at.y - g.size().y / 2.0), g, pal.muted);
        x += 14.0 + width + 12.0;
    }
}

/// One card: the picture, the icon half over it, name with its mark, two lines of description and
/// the counts. True when clicked.
fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, l: &DiscoverListing, w: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, CARD_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {}", l.name, members(l.members))));
    if !ui.is_rect_visible(rect) {
        return resp.clicked();
    }
    let r = pal.card_radius();
    // Opaque: the icon's cut-out and the Verified check sit on this colour.
    let fill = if resp.hovered() || resp.has_focus() { pal.bg.blend(pal.tk.hover) } else { pal.bg };
    ui.painter().rect_filled(rect, r, fill);
    let pic = Rect::from_min_size(rect.min, vec2(w, PIC_H));
    cover(ui, cx, pic, (r, false), splash_url(l), fallback(l, pal.dark));
    // E1 card (DESIGN 6.1), as the App directory's: a hairline edge, the stronger one in High Contrast; over the picture too.
    let edge = if pal.tk.mode == crate::theme::Mode::HighContrast { pal.tk.edge } else { pal.tk.rule };
    ui.painter().rect_stroke(rect, r, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(pos2(rect.left() + 12.0, pic.bottom() - ICON / 2.0), Vec2::splat(ICON));
    ui.painter().rect_filled(icon_rect.expand(4.0), f32::from(r), fill);
    icon(ui, cx, pal, icon_rect, l);
    let left = rect.left() + 12.0;
    let inner = w - 24.0;
    let mut y = icon_rect.bottom() + 10.0;
    let mut x = left;
    if let Some((m, _)) = mark(l) {
        vector_icon(&mut ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, y + 1.0), Vec2::splat(16.0)))), m, 16.0, pal.text, fill);
        x += 22.0;
    }
    let g = one_line(ui, l.name.as_str(), semibold(pal.body()), pal.text, left + inner - x);
    let name_h = g.size().y;
    ui.painter().galley(pos2(x, y), g, pal.text);
    y += name_h + 4.0;
    if !l.description.is_empty() {
        let mut job = egui::text::LayoutJob::single_section(l.description.clone(), egui::TextFormat::simple(FontId::proportional(pal.meta()), pal.muted));
        job.wrap = egui::text::TextWrapping { max_width: inner, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(left, y), g, pal.muted);
    }
    counts(ui, pal, cx.theme, pos2(left, rect.bottom() - 16.0), l, inner);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(r));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One card, open: read only, with Join (or Go to server) on the existing path.
fn detail(ui: &mut egui::Ui, cx: &mut UiCx<'_>, st: &mut Discover) {
    let pal = Pal::new(cx.theme);
    let Some((listing, slot)) = st.detail.clone() else { return };
    // The preview fills in what the card lacked (fresher counts, the emoji).
    let preview = match &*slot.lock().unwrap_or_else(PoisonError::into_inner) {
        Fetch::Ready(p) => Some(p.clone()),
        _ => None,
    };
    let failed = matches!(&*slot.lock().unwrap_or_else(PoisonError::into_inner), Fetch::Failed(_));
    let mut l = listing.clone();
    if let Some(p) = &preview {
        l.members = if p.listing.members > 0 { p.listing.members } else { l.members };
        l.online = if p.listing.online > 0 { p.listing.online } else { l.online };
        if l.description.is_empty() {
            l.description = p.listing.description.clone();
        }
        for f in &p.listing.features {
            if !l.features.contains(f) {
                l.features.push(f.clone());
            }
        }
    }
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    if button(ui, &pal, Btn::Secondary, "Back to results", true).clicked() {
        st.detail = None;
        return;
    }
    let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());
    cover(ui, cx, band, (pal.card_radius(), true), splash_url(&l), fallback(&l, pal.dark));
    let icon_rect = Rect::from_min_size(pos2(band.left() + 16.0, band.bottom() - 36.0), Vec2::splat(72.0));
    ui.painter().rect_filled(icon_rect.expand(4.0), f32::from(pal.card_radius()), pal.tk.raised);
    icon(ui, cx, &pal, icon_rect, &l);
    ui.add_space(44.0);
    ui.horizontal(|ui| {
        if let Some((m, what)) = mark(&l) {
            vector_icon(ui, m, 20.0, pal.text, pal.tk.raised).on_hover_text(what);
        }
        ui.label(RichText::new(&l.name).font(semibold(pal.title())).color(pal.text));
    });
    ui.horizontal(|ui| {
        let at = ui.cursor().min;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        counts(ui, &pal, cx.theme, pos2(at.x, row.center().y), &l, row.width());
    });
    if !l.description.is_empty() {
        ui.add(egui::Label::new(RichText::new(&l.description).size(pal.body()).color(pal.text)).wrap().selectable(true));
    }
    let category = l.category.and_then(|c| match &st.cats {
        Fetch::Ready(list) => list.iter().find(|x| x.id == c).map(|x| x.name.clone()),
        _ => None,
    });
    if category.is_some() || !l.keywords.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for text in category.iter().chain(l.keywords.iter()) {
                egui::Frame::new().fill(pal.tk.chip).corner_radius(pal.radius).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                    ui.label(RichText::new(text).size(pal.meta()).color(pal.text));
                });
            }
        });
    }
    if let Some(p) = &preview
        && !p.emojis.is_empty()
    {
        ui.add_space(4.0);
        ui.label(RichText::new("Emoji").font(semibold(pal.label())).color(pal.muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for e in p.emojis.iter().take(36) {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                if let Some(tex) = cx.images.get(ui.ctx(), &cdn::emoji_url(e.id, false, 56), 56, false) {
                    egui::Image::from_texture(tex).paint_at(ui, r);
                }
                resp.on_hover_text(format!(":{}:", e.name));
            }
        });
    } else if failed {
        ui.label(RichText::new("Couldn't load more about this server.").size(pal.meta()).color(pal.muted));
    }
    // Join (or Go to server): the guild card's action, so a captcha, a failure and the wait
    // behave as they do from a server tag card.
    let profile = GuildProfile { id: l.id, name: l.name.clone(), features: with_discoverable(&l.features), visibility: 1, ..Default::default() };
    let member = cx.state.guild(l.id).is_some();
    ui.add_space(8.0);
    guild_card::action(ui, cx, &pal, l.id, member, Some(&profile));
}

/// The features of a listed server: it is discoverable by being listed.
fn with_discoverable(features: &[String]) -> Vec<String> {
    let mut f = features.to_vec();
    if !f.iter().any(|x| x == "DISCOVERABLE") {
        f.push("DISCOVERABLE".to_owned());
    }
    f
}

/// RUSTCORD_NAV_DEMO=discover[:search=<text>|category=<id>|more|card=<id>]: opens the window
/// once (offline fixture); the part after the colon types a search, picks a chip, asks for the
/// second page or opens a card.
pub(super) fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(arg) = super::sidebar::nav_demo_value("discover").map(str::to_owned).or_else(|| super::sidebar::nav_demo("discover").then(String::new)) else { return };
    if !crate::config::offline_mode() || ONCE.is_completed() {
        return;
    }
    ONCE.call_once(|| {
        open(ctx, cx);
        let Some(mut st) = ctx.data_mut(|d| d.remove_temp::<Discover>(id())) else { return };
        st.poll();
        match arg.split_once('=') {
            Some(("search", text)) => {
                st.text = text.to_owned();
                load(cx, &mut st, 0);
            }
            Some(("category", c)) => {
                st.category = c.parse().ok();
                load(cx, &mut st, 0);
            }
            Some(("card", c)) => {
                st.poll();
                if let Some(l) = st.cards.iter().find(|l| l.id.0.to_string() == c).cloned() {
                    open_card(cx, &mut st, l);
                }
            }
            None if arg == "more" => {
                st.poll();
                let n = u32::try_from(st.cards.len()).unwrap_or(0);
                load(cx, &mut st, n);
            }
            _ => {}
        }
        ctx.data_mut(|d| d.insert_temp(id(), st));
    });
}

/// The offline answers: a small catalogue of made-up servers.
mod fixture {
    use super::*;

    pub fn categories() -> Vec<DiscoverCategory> {
        ["Gaming", "Music", "Education", "Science & Tech", "Entertainment", "Student hubs"].iter().zip(1..).map(|(n, id)| DiscoverCategory { id, name: (*n).to_owned(), primary: true }).collect()
    }

    fn listing(id: u64, name: &str, about: &str, (category, members, online): (u32, u32, u32), features: &[&str], keywords: &[&str]) -> DiscoverListing {
        DiscoverListing {
            id: Id(1_565_000_000_000_000_000 + id),
            name: name.to_owned(),
            icon: None,
            splash: None,
            description: about.to_owned(),
            members,
            online,
            features: features.iter().map(|s| (*s).to_owned()).collect(),
            category: Some(category),
            keywords: keywords.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn all() -> Vec<DiscoverListing> {
        let mut v = vec![
            listing(1, "Crab Club", "Building small, fast tools in Rust. Weekly code reviews and a friendly help channel for anyone learning.", (4, 12_840, 3_120), &["COMMUNITY", "DISCOVERABLE", "VERIFIED"], &["rust", "tools"]),
            listing(2, "Pixel Garden", "A cosy place for pixel artists to share work, swap palettes and host monthly jams.", (5, 48_210, 9_804), &["COMMUNITY", "DISCOVERABLE", "PARTNERED"], &["art", "pixel art"]),
            listing(3, "Night Shift Radio", "Lo-fi, synthwave and ambient sets from members, streamed around the clock.", (2, 8_432, 1_207), &["COMMUNITY", "DISCOVERABLE"], &["music", "lofi"]),
            listing(4, "Study Hall", "Quiet voice rooms, group sessions and a homework help desk for students of every level.", (6, 25_005, 4_411), &["COMMUNITY", "DISCOVERABLE"], &["study", "homework"]),
            listing(5, "Grid Runners", "Co-op raids, ranked ladders and a LFG board for tactical shooters.", (1, 97_330, 21_450), &["COMMUNITY", "DISCOVERABLE", "VERIFIED"], &["fps", "ranked"]),
            listing(6, "Quantum Corner", "Plain-language physics: reading groups, lecture notes and weekly questions.", (3, 5_870, 640), &["COMMUNITY", "DISCOVERABLE"], &["physics", "science"]),
            listing(7, "Cardboard Kingdoms", "Board games, tabletop roleplaying and a calendar of online game nights.", (1, 15_990, 2_760), &["COMMUNITY", "DISCOVERABLE"], &["tabletop", "rpg"]),
            listing(8, "Open Hardware Lab", "Microcontrollers, 3D printing and repair cafes. Show your build, ask for help.", (4, 9_144, 980), &["COMMUNITY", "DISCOVERABLE"], &["hardware", "maker"]),
            listing(9, "Film Club", "Weekly watch parties, spoiler-free channels and a small but loud critics corner.", (5, 31_760, 5_220), &["COMMUNITY", "DISCOVERABLE"], &["movies", "film"]),
            listing(10, "Beat Makers", "Share loops, get mix feedback and trade samples with producers of every genre.", (2, 19_012, 3_330), &["COMMUNITY", "DISCOVERABLE"], &["production", "beats"]),
            listing(11, "Language Exchange", "Practice a language with native speakers in text and voice, with channels for 30 languages.", (3, 63_480, 11_902), &["COMMUNITY", "DISCOVERABLE"], &["languages", "chat"]),
            listing(12, "Indie Dev Den", "Game developers sharing devlogs, playtests and honest feedback.", (1, 22_650, 4_005), &["COMMUNITY", "DISCOVERABLE"], &["gamedev", "indie"]),
        ];
        // More of them, so a second page exists.
        for i in 13..=30u64 {
            let category = u32::try_from(i % 6).unwrap_or(0) + 1;
            v.push(listing(i, &format!("Community {i}"), "A friendly server that is still finding its words.", (category, 1_000 + i as u32 * 37, 100 + i as u32 * 5), &["COMMUNITY", "DISCOVERABLE"], &[]));
        }
        v
    }

    /// The page `query` (a word of the name, description or a keyword) and `category` give.
    pub fn page(query: &str, category: Option<u32>, offset: u32) -> DiscoverPage {
        let q = query.to_lowercase();
        let hits: Vec<DiscoverListing> = all()
            .into_iter()
            .filter(|l| category.is_none_or(|c| l.category == Some(c)))
            .filter(|l| q.is_empty() || l.name.to_lowercase().contains(&q) || l.description.to_lowercase().contains(&q) || l.keywords.iter().any(|k| k.contains(&q)))
            .collect();
        let total = u32::try_from(hits.len()).unwrap_or(0);
        DiscoverPage { guilds: hits.into_iter().skip(offset as usize).take(DISCOVER_PAGE as usize).collect(), total }
    }

    pub fn preview(l: &DiscoverListing) -> DiscoverPreview {
        let emojis = ["crab_dance", "party", "wave", "heart", "thinking", "ok"].iter().zip(1u64..).map(|(n, i)| crate::api::community::PreviewEmoji { id: Id(l.id.0 + i), name: (*n).to_owned(), animated: false }).collect();
        DiscoverPreview { listing: l.clone(), emojis }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_follow_the_width() {
        assert_eq!(columns(912.0), 3);
        assert_eq!(columns(600.0), 2);
        assert_eq!(columns(200.0), 1);
        assert_eq!(columns(5000.0), 3);
    }

    #[test]
    fn counts_read_with_thousands() {
        assert_eq!(thousands(1_284), "1,284");
        assert_eq!(thousands(7), "7");
        assert_eq!(members(1), "1 member");
        assert_eq!(members(12_000), "12,000 members");
    }

    #[test]
    fn the_fixture_pages_filter_and_end() {
        let first = fixture::page("", None, 0);
        assert_eq!((first.guilds.len(), first.total), (24, 30));
        let rest = fixture::page("", None, 24);
        assert_eq!(rest.guilds.len(), 6);
        let music = fixture::page("", Some(2), 0);
        assert!(music.guilds.iter().all(|l| l.category == Some(2)) && music.total > 0);
        let rust = fixture::page("RUST", None, 0);
        assert_eq!(rust.guilds[0].name, "Crab Club");
        assert_eq!(fixture::page("no such thing", None, 0).total, 0);
    }

    #[test]
    fn a_page_answer_appends_without_repeats_and_sets_more() {
        let mut st = Discover::default();
        let slot = ListSlot::default();
        put(&slot, Fetch::Ready(fixture::page("", None, 0)));
        st.page = Some(slot);
        st.poll();
        assert!(st.page.is_none() && st.more);
        assert_eq!(st.cards.len(), 24);
        let slot = ListSlot::default();
        put(&slot, Fetch::Ready(fixture::page("", None, 20)));
        st.page = Some(slot);
        st.poll();
        assert_eq!(st.cards.len(), 30, "the four repeats are dropped");
        assert!(!st.more);
        let slot = ListSlot::default();
        put(&slot, Fetch::Failed("down".into()));
        st.page = Some(slot);
        st.poll();
        assert_eq!(st.error.as_deref(), Some("down"));
    }

    #[test]
    fn a_listed_server_counts_as_discoverable() {
        assert_eq!(with_discoverable(&["COMMUNITY".into()]), ["COMMUNITY", "DISCOVERABLE"]);
        assert_eq!(with_discoverable(&["DISCOVERABLE".into()]), ["DISCOVERABLE"]);
        let cta = guild_card::cta(false, None, None, Some(&GuildProfile { features: with_discoverable(&[]), visibility: 1, ..Default::default() }));
        assert_eq!(cta, guild_card::Cta::Join);
    }
}
