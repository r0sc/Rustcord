//! The picker's Stickers tab (chat-020): the stickers of the servers I am in (this one first) and
//! Discord's standard packs, found by name and tags. A click sends one message with that sticker
//! and closes the picker. Another server's sticker is greyed (with the reason in the footer and a
//! tooltip) and never sent unless the account has Nitro and the channel allows external stickers;
//! without Nitro, FakeNitro sends its picture link instead (`StickerUse::Link`, Lottie excepted).
//! PNG and APNG stickers draw their first frame, GIF stickers animate under the pointer like the
//! GIF tab's, Lottie stickers (no renderer) show a card with their name.

use super::*;
use crate::model::{Guild, Sticker, StickerUse};

/// Sticker cells per row at the full picker width.
const COLS: usize = 4;
const GAP: f32 = 6.0;

/// A titled run of stickers with what each needs to be sent here.
#[derive(Clone)]
pub(super) struct Group {
    title: String,
    items: Vec<(Sticker, StickerUse)>,
}

/// State between passes (cleared on close except nothing: the search is forgotten).
#[derive(Clone, Default)]
pub(super) struct Mem {
    search: String,
    scroll_to: Option<f32>,
    /// The groups and the hash of what they were built from.
    groups: Option<(u64, Arc<Vec<Group>>)>,
    /// The hovered sticker for the footer: (name, where it is from, why it is greyed).
    preview: Option<(String, String, Option<&'static str>)>,
}

impl Mem {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// What a sticker needs in channel `ch`: (its server, Nitro, Use External Stickers).
fn rights(state: &AppState, ch: Id) -> (Option<Id>, bool, bool) {
    let here = state.channels.get(&ch).and_then(|c| c.guild_id);
    let nitro = state.me.as_ref().is_some_and(|u| u.premium_type != 0);
    (here, nitro, here.is_none() || state.channel_permissions(ch) & perm::USE_EXTERNAL_STICKERS != 0)
}

/// The groups for `query`: this server, my other servers, then the standard packs. Empty groups
/// are left out.
fn groups(state: &AppState, ch: Id, query: &str) -> Vec<Group> {
    let (here, nitro, external) = rights(state, ch);
    let links = super::links_here(state, ch);
    let usable = |s: &Sticker| match s.usable(here, nitro, external) {
        StickerUse::Ok => StickerUse::Ok,
        _ if links && !s.is_lottie() => StickerUse::Link,
        u => u,
    };
    let mut guilds: Vec<&Guild> = state.guilds.iter().filter(|g| !g.stickers.is_empty()).collect();
    guilds.sort_by_key(|g| Some(g.id) != here);
    let own = guilds.into_iter().map(|g| {
        let items = g.stickers.iter().map(|s| Sticker { guild_id: Some(g.id), ..s.clone() });
        (g.name.clone(), items.collect::<Vec<_>>())
    });
    let packs = state.chat.sticker_packs.packs().iter().map(|p| (p.name.clone(), p.stickers.clone()));
    own.chain(packs)
        .map(|(title, list)| Group { title, items: list.into_iter().filter(|s| s.matches(query)).map(|s| (usable(&s), s)).map(|(u, s)| (s, u)).collect() })
        .filter(|g| !g.items.is_empty())
        .collect()
}

/// A hash of everything `groups` reads, to rebuild only when it changes.
fn groups_hash(state: &AppState, ch: Id, query: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (ch, query, rights(state, ch), super::links_here(state, ch)).hash(&mut h);
    for g in &state.guilds {
        (g.id, g.stickers.len()).hash(&mut h);
        g.stickers.iter().for_each(|s| (s.id, s.available, &s.name, &s.tags).hash(&mut h));
    }
    let packs = state.chat.sticker_packs.packs();
    (packs.len(), packs.iter().map(|p| p.stickers.len()).sum::<usize>()).hash(&mut h);
    packs.iter().flat_map(|p| &p.stickers).for_each(|s| (s.id, &s.name, &s.tags).hash(&mut h));
    h.finish()
}

fn cached_groups(state: &AppState, mem: &mut Mem, ch: Id) -> Arc<Vec<Group>> {
    let key = groups_hash(state, ch, mem.search.trim());
    match &mem.groups {
        Some((k, g)) if *k == key => g.clone(),
        _ => {
            let g = Arc::new(groups(state, ch, mem.search.trim()));
            mem.groups = Some((key, g.clone()));
            g
        }
    }
}

pub(super) fn tab(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, mem: &mut super::Mem, ch: Id) -> Option<Pick> {
    demo(cx.state, ch);
    let mut enter = false;
    Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 8 }).show(ui, |ui| {
        let w = ui.available_width();
        let resp = search_field(ui, pal, &mut mem.stickers.search, "rc_sticker_search", "Search stickers", w, std::mem::take(&mut mem.focus_search));
        if resp.changed() {
            mem.stickers.scroll_to = Some(0.0);
        }
        enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !mem.stickers.search.trim().is_empty();
    });
    // The standard packs: once, when the tab first opens.
    if cx.state.chat.sticker_packs.take_request(false) {
        cx.cmd.send(Command::Chat(ChatCommand::StickerPacks));
    }
    let all = cached_groups(cx.state, &mut mem.stickers, ch);
    let mut pick = enter.then(|| all.iter().flat_map(|g| &g.items).find_map(|(s, u)| send_pick(s, *u))).flatten();
    let body_h = (ui.available_height() - FOOTER_H).max(CELL);
    let grid_pick = grid(ui, cx, pal, mem, &all, body_h);
    pick = pick.or(grid_pick);
    footer(ui, pal, &mem.stickers);
    pick
}

/// The pick that sends `s`: the sticker, or its picture link (FakeNitro); None when it can't go.
fn send_pick(s: &Sticker, u: StickerUse) -> Option<Pick> {
    match u {
        StickerUse::Ok => Some(Pick::SendSticker(s.id)),
        StickerUse::Link => crate::plugins::fake_nitro::sticker_url(s).map(Pick::SendGif),
        _ => None,
    }
}

/// The standard packs' state under the stickers: a note while they load, or why they did not.
/// True when Retry was clicked.
fn packs_note(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, searching: bool) -> bool {
    use crate::state::chat::StickerPacksState as S;
    let text = match &cx.state.chat.sticker_packs {
        S::Loading | S::NotAsked => "Loading standard stickers…".to_owned(),
        S::Failed(e) => format!("Could not load the standard stickers: {e}"),
        S::Loaded(_) => return false,
    };
    let failed = matches!(cx.state.chat.sticker_packs, S::Failed(_));
    if searching && !failed {
        return false;
    }
    ui.add_space(8.0);
    ui.add(egui::Label::new(egui::RichText::new(text).color(pal.muted)).wrap());
    failed && button(ui, pal, Btn::Secondary, "Retry", true).clicked()
}

fn grid(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, mem: &mut super::Mem, all: &[Group], h: f32) -> Option<Pick> {
    let mut pick = None;
    let mut hovered = None;
    let mut retry = false;
    let searching = !mem.stickers.search.trim().is_empty();
    let mut scroll = ScrollArea::vertical().id_salt("rc_sticker_grid").auto_shrink([false, false]).max_height(h).min_scrolled_height(h);
    if let Some(y) = mem.stickers.scroll_to.take() {
        scroll = scroll.vertical_scroll_offset(y);
    }
    Frame::new().inner_margin(Margin { left: 12, right: 4, top: 0, bottom: 0 }).show(ui, |ui| {
        scroll.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let avail = ui.available_width() - ui.spacing().scroll.bar_width - 8.0;
            let cell_w = ((avail - GAP * (COLS as f32 - 1.0)) / COLS as f32).floor().max(48.0);
            let width = COLS as f32 * cell_w + GAP * (COLS as f32 - 1.0);
            if all.is_empty() && !matches!(cx.state.chat.sticker_packs, crate::state::chat::StickerPacksState::Loading | crate::state::chat::StickerPacksState::NotAsked) {
                ui.add_space(24.0);
                let text = if searching { "No stickers found" } else { "No stickers" };
                ui.vertical_centered(|ui| ui.label(egui::RichText::new(text).color(pal.muted)));
            }
            for (gi, g) in all.iter().enumerate() {
                let (hr, _) = ui.allocate_exact_size(vec2(width, HEADER_H), Sense::hover());
                if ui.is_rect_visible(hr) {
                    let font = FontId::new(pal.label(), crate::theme::semibold_family());
                    let title = super::super::one_line(ui, g.title.as_str(), font, pal.muted, width - 8.0);
                    ui.painter().galley(pos2(hr.left() + 4.0, hr.center().y - title.size().y / 2.0 + 2.0), title, pal.muted);
                }
                for (ri, row) in g.items.chunks(COLS).enumerate() {
                    let (rr, _) = ui.allocate_exact_size(vec2(width, cell_w + GAP), Sense::hover());
                    let visible = ui.is_rect_visible(rr);
                    for (ci, item) in row.iter().enumerate() {
                        let (s, usable) = item;
                        let cell = Rect::from_min_size(pos2(rr.left() + ci as f32 * (cell_w + GAP), rr.top()), Vec2::splat(cell_w));
                        let id = ui.scope_id().with(("rc_sticker_cell", gi, ri * COLS + ci));
                        // Cells out of view still take Tab (the grid is one stop per sticker) and scroll into view when they get it.
                        let resp = ui.interact(cell, id, Sense::click());
                        if !visible {
                            if resp.has_focus() {
                                resp.scroll_to_me(None);
                            }
                            continue;
                        }
                        let ok = usable.hint().is_none();
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ok, &s.name));
                        if resp.hovered() || resp.has_focus() {
                            hovered = Some((s.name.clone(), g.title.clone(), usable.hint()));
                            ui.painter().rect_filled(cell, pal.radius, pal.tint());
                        }
                        if resp.has_focus() {
                            super::super::messages::focus_ring(ui, pal, cell, f32::from(pal.radius));
                        }
                        paint_sticker(ui, cx, mem, pal, item, cell.shrink(8.0), resp.hovered());
                        // No tooltip, as on the Emoji tab: the footer names the sticker (and says why it is greyed).
                        let resp = resp.on_hover_cursor(if ok { CursorIcon::PointingHand } else { CursorIcon::NotAllowed });
                        if resp.clicked() {
                            match (send_pick(s, *usable), usable.hint()) {
                                (Some(p), _) => pick = Some(p),
                                (None, Some(hint)) => cx.view.toast(hint, true),
                                (None, None) => {}
                            }
                        }
                    }
                }
            }
            retry = packs_note(ui, cx, pal, searching);
            ui.add_space(8.0);
        });
    });
    mem.stickers.preview = hovered;
    if retry && cx.state.chat.sticker_packs.take_request(true) {
        cx.cmd.send(Command::Chat(ChatCommand::StickerPacks));
    }
    pick
}

/// One sticker in `rect`: the picture (greyed with a lock when it can't be sent), a card with
/// the name for a Lottie sticker.
fn paint_sticker(ui: &mut egui::Ui, cx: &mut UiCx<'_>, mem: &mut super::Mem, pal: &Pal, item: &(Sticker, StickerUse), rect: Rect, hovered: bool) {
    let (s, usable) = item;
    let ok = usable.hint().is_none();
    let alpha = if ok { 1.0 } else { 0.35 };
    let side = (rect.width() * ui.ctx().pixels_per_point()).ceil().max(64.0) as u32;
    let tex = cdn::sticker_url(s.id, s.format_type, 160).and_then(|url| {
        // GIF stickers animate under the pointer, the others stay on their first frame.
        if hovered && s.format_type == 4 && ok {
            animate(cx, mem, &url);
            if let Some(t) = cx.images.get(ui.ctx(), &url, side, true) {
                return Some(t);
            }
        }
        track(cx, mem, &url);
        cx.images.get(ui.ctx(), &url, side, false)
    });
    match tex {
        Some(t) => Image::from_texture(t).tint(Color32::WHITE.gamma_multiply(alpha)).paint_at(ui, rect),
        None if s.is_lottie() => {
            ui.painter().rect_filled(rect, pal.radius, pal.bg.gamma_multiply(alpha));
            let g = super::super::one_line(ui, s.name.as_str(), FontId::proportional(pal.meta()), pal.muted, rect.width() - 8.0);
            ui.painter().galley(rect.center() - g.size() / 2.0, g, pal.muted);
        }
        None => {
            ui.painter().rect_filled(rect, pal.radius, pal.tint().gamma_multiply(alpha));
        }
    }
    if !ok {
        let lock = Rect::from_center_size(rect.right_bottom() - vec2(10.0, 10.0), Vec2::splat(16.0));
        ui.painter().circle_filled(lock.center(), 11.0, Color32::from_black_alpha(150));
        icons::paint(ui.painter(), Vector::Lock, lock, Color32::WHITE, Color32::TRANSPARENT);
    }
}

/// The hovered sticker's name, where it is from, and why it is greyed.
fn footer(ui: &mut egui::Ui, pal: &Pal, mem: &Mem) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOTER_H), Sense::hover());
    let r = pal.card_radius();
    ui.painter().rect_filled(rect, egui::CornerRadius { nw: 0, ne: 0, sw: r, se: r }, pal.bg.gamma_multiply(0.6));
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, pal.line()));
    let Some((name, from, hint)) = &mem.preview else { return };
    // As the Emoji tab's footer: a lock before the name of one that can't be used, the reason in the muted line.
    let x = rect.left() + 16.0;
    let name_x = if hint.is_some() { x + 20.0 } else { x };
    let w = rect.width() - 32.0;
    let g = super::super::one_line(ui, name.as_str(), super::super::bold(pal.size), pal.text, w - (name_x - x));
    let sub = super::super::one_line(ui, hint.map_or(from.as_str(), |h| h), FontId::proportional(pal.meta()), pal.muted, w);
    let y = rect.center().y - (g.size().y + sub.size().y) / 2.0;
    let below = y + g.size().y;
    if hint.is_some() {
        icons::paint(ui.painter(), Vector::Lock, Rect::from_min_size(pos2(x, y + g.size().y / 2.0 - 8.0), Vec2::splat(16.0)), pal.text, Color32::TRANSPARENT);
    }
    ui.painter().galley(pos2(name_x, y), g, pal.text);
    ui.painter().galley(pos2(x, below), sub, pal.muted);
}

/// `RUSTCORD_OFFLINE=1 RUSTCORD_MSG_DEMO=stickers`: once, fixture stickers of this server, of
/// another one (greyed without Nitro) and two standard packs (one Lottie), as if the gateway and
/// `GET /sticker-packs` had answered. Local state only.
fn demo(state: &mut AppState, ch: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !super::super::messages::demo("stickers") {
        return;
    }
    ONCE.call_once(|| {
        let (here, ..) = rights(state, ch);
        let sticker = |id: u64, name: &str, tags: &str, format_type: u8| Sticker { id: Id(id), name: name.into(), tags: tags.into(), format_type, available: true, ..Default::default() };
        let mut places = state.guilds.iter().map(|g| g.id).filter(|g| Some(*g) != here);
        let other = places.next();
        for (g, stickers) in [
            (here, vec![sticker(9001, "Wave", "hello, hi", 1), sticker(9002, "Party parrot", "party, dance", 4), sticker(9003, "Shrug", "idk", 2)]),
            (other, vec![sticker(9101, "Cool cat", "cat, cool", 1), sticker(9102, "Heart", "love", 1)]),
        ] {
            if let Some(guild) = g.and_then(|g| state.guilds.iter_mut().find(|x| x.id == g)) {
                guild.stickers = stickers;
            }
        }
        state.chat.sticker_packs.take_request(false);
        let pack = |id: u64, name: &str, stickers: Vec<Sticker>| crate::model::StickerPack { id: Id(id), name: name.into(), stickers, cover_sticker_id: None };
        state.chat.sticker_packs.answer(Ok(vec![
            pack(1, "Wumpus Beyond", vec![sticker(9201, "Wumpus wave", "wave", 3), sticker(9202, "Wumpus laugh", "laugh", 3), sticker(9203, "Wumpus sleep", "sleep", 3)]),
            pack(2, "Classic", vec![sticker(9301, "Thumbs up", "thumbsup", 1), sticker(9302, "Clap", "clap", 1)]),
        ]));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, StickerPack};

    fn state() -> AppState {
        let mut s = AppState::default();
        let st = |id: u64, name: &str| Sticker { id: Id(id), name: name.into(), format_type: 1, available: true, ..Default::default() };
        s.guilds.push(Guild { id: Id(1), name: "Home".into(), stickers: vec![st(10, "Wave")], ..Default::default() });
        s.guilds.push(Guild { id: Id(2), name: "Away".into(), stickers: vec![st(20, "Wave away"), st(21, "Cat")], ..Default::default() });
        s.channels.insert(Id(100), Channel { id: Id(100), guild_id: Some(Id(2)), ..Default::default() });
        s.chat.sticker_packs.take_request(false);
        s.chat.sticker_packs.answer(Ok(vec![StickerPack { id: Id(5), name: "Pack".into(), stickers: vec![Sticker { id: Id(50), name: "Hello".into(), pack_id: Some(Id(5)), ..Default::default() }], ..Default::default() }]));
        s
    }

    #[test]
    fn this_server_comes_first_and_other_servers_are_gated() {
        let s = state();
        let g = groups(&s, Id(100), "");
        assert_eq!(g.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Away", "Home", "Pack"]);
        assert!(g[0].items.iter().all(|(_, u)| *u == StickerUse::Ok));
        assert_eq!(g[1].items[0].1, StickerUse::NeedsNitro, "no Nitro on a state without an account");
        assert_eq!(g[2].items[0].1, StickerUse::Ok, "standard stickers are free");
        assert_eq!(g[1].items[0].0.guild_id, Some(Id(1)), "stamped with its server");
    }

    #[test]
    fn without_nitro_fake_nitro_sends_a_link_but_lottie_stays_locked() {
        let mut s = state();
        s.guilds[0].stickers.push(Sticker { id: Id(11), name: "Dance".into(), format_type: 3, available: true, ..Default::default() });
        s.channels.insert(Id(200), Channel { id: Id(200), ..Default::default() });
        s.me = Some(crate::model::User::default());
        let g = groups(&s, Id(200), "");
        assert_eq!(g[0].items.iter().map(|(_, u)| *u).collect::<Vec<_>>(), [StickerUse::Link, StickerUse::NeedsNitro], "a DM: Home's picture links, its Lottie can't");
        assert!(matches!(send_pick(&g[0].items[0].0, g[0].items[0].1), Some(Pick::SendGif(u)) if u == "https://media.discordapp.net/stickers/10.png?size=160"));
        assert!(send_pick(&g[0].items[1].0, g[0].items[1].1).is_none());
        s.me = Some(crate::model::User { premium_type: 2, ..Default::default() });
        assert!(groups(&s, Id(200), "")[0].items.iter().all(|(_, u)| *u == StickerUse::Ok), "Nitro sends real stickers");
    }

    #[test]
    fn a_renamed_or_retagged_sticker_rebuilds_the_cached_groups() {
        let mut s = state();
        let first = groups_hash(&s, Id(100), "");
        s.guilds[0].stickers[0].name = "Wave hello".into();
        let renamed = groups_hash(&s, Id(100), "");
        s.guilds[0].stickers[0].tags = "hi".into();
        let retagged = groups_hash(&s, Id(100), "");
        s.chat.sticker_packs.answer(Ok(vec![StickerPack { id: Id(5), name: "Pack".into(), stickers: vec![Sticker { id: Id(50), name: "Hi".into(), ..Default::default() }], ..Default::default() }]));
        assert!(first != renamed && renamed != retagged && retagged != groups_hash(&s, Id(100), ""), "a name, tags or a pack sticker changes the hash");
    }

    #[test]
    fn search_keeps_the_matching_stickers_and_drops_empty_groups() {
        let s = state();
        let g = groups(&s, Id(100), "wave");
        assert_eq!(g.iter().map(|g| (g.title.as_str(), g.items.len())).collect::<Vec<_>>(), [("Away", 1), ("Home", 1)]);
        assert!(groups(&s, Id(100), "zzz").is_empty());
        assert_ne!(groups_hash(&s, Id(100), "wave"), groups_hash(&s, Id(100), ""), "the cache follows the search");
    }
}
