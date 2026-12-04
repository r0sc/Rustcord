//! The soundboard picker (voice-003): the button in the call bar and in the voice panel opens a
//! popover with a search field and the sounds in groups: Favorites (starred on this device), this
//! server's, Discord's default sounds, and with Nitro (or FakeNitro) every other server's (a group
//! per server, its sounds fetched when it is opened). A click on a sound plays it for everyone in
//! the call (`Command::PlaySound`, one request per click; without Nitro FakeNitro plays another
//! server's through my microphone instead, `Command::MicSound`); Ctrl+Shift+B (a Keybinds entry)
//! toggles the picker while connected. A sound I may not play now is dimmed with the reason in its
//! tooltip, and a click shows the reason (`soundboard::route`: muted, no Use Soundboard / Use
//! External Sounds permission, no Nitro for another server's sound, self-muted for one through the
//! microphone); a played sound waits out its cooldown (`soundboard::COOLDOWN`).
//! Enter or Space on a focused sound plays it, F stars it, a right-click offers the star too.
//! Nothing here is sent except by a click or key press of the user.

use crate::backend::Command;
use crate::model::Id;
use crate::ui::icons::{self, Icon};
use crate::ui::messages::{Pal, menu_setup};
use crate::ui::user_settings::{Bind, shortcut};
use crate::ui::{UiCx, one_line, semibold};
use crate::voice::soundboard::{self, Blocked, Place, Route, Sound, Source, Store};
use egui::{Align2, Color32, CursorIcon, FontId, Key, Margin, Rect, Role, Sense, TextEdit, Vec2, WidgetInfo, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

const WIDTH: f32 = 340.0;
const LIST_H: f32 = 340.0;
const ROW_H: f32 = 36.0;
const GAP: f32 = 6.0;

/// The picker's state (`CallUi::sounds`): what the search says, which servers' groups are open,
/// and when each sound was last played (its cooldown).
#[derive(Default)]
pub(in crate::ui) struct Ui {
    query: String,
    opened: HashSet<Id>,
    played: HashMap<Id, Instant>,
    /// The popover open in the last pass (the call bar's or the panel's); the search field takes
    /// focus in the first pass of an opening.
    open_in: Option<egui::Id>,
    /// Test hook: open the picker on the next pass.
    pub(super) demo_open: bool,
    /// Test hook: every server's group open, the list scrolled to its end.
    pub(super) demo_end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Favorites,
    Here,
    Defaults,
    Server(Id),
}

struct Group {
    kind: Kind,
    title: String,
    sounds: Vec<Sound>,
    /// The sounds of this group are known (else they are on their way, or not asked for yet).
    loaded: bool,
    /// What its sounds are fetched with (Favorites have no request of their own).
    source: Option<Source>,
}

/// The groups to show: Favorites (the starred sounds that are known, in the order they were
/// starred), `here` (the call's server), Discord's defaults, then one group per other server.
/// A search keeps the sounds whose name contains it (any case) and drops the groups left empty.
fn groups(store: &Store, favorites: &[u64], here: Option<(Id, &str)>, others: &[(Id, String)], query: &str) -> Vec<Group> {
    let q = query.trim().to_lowercase();
    let keep = |list: &[Sound]| -> Vec<Sound> { list.iter().filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q)).cloned().collect() };
    let known = |id: u64| {
        let id = Id(id);
        store.defaults.iter().chain(store.guilds.values().flatten()).find(|s| s.id == id)
    };
    let mut out = Vec::new();
    let stars: Vec<Sound> = favorites.iter().filter_map(|&f| known(f).cloned()).collect();
    out.push(Group { kind: Kind::Favorites, title: "Favorites".into(), sounds: keep(&stars), loaded: true, source: None });
    if let Some((g, name)) = here {
        out.push(Group { kind: Kind::Here, title: name.to_owned(), sounds: keep(store.guilds.get(&g).map_or(&[][..], Vec::as_slice)), loaded: store.guilds.contains_key(&g), source: Some(Source::Guild(g)) });
    }
    out.push(Group { kind: Kind::Defaults, title: "Default sounds".into(), sounds: keep(&store.defaults), loaded: !store.defaults.is_empty(), source: Some(Source::Defaults) });
    for (g, name) in others {
        out.push(Group { kind: Kind::Server(*g), title: name.clone(), sounds: keep(store.guilds.get(g).map_or(&[][..], Vec::as_slice)), loaded: store.guilds.contains_key(g), source: Some(Source::Guild(*g)) });
    }
    if !q.is_empty() {
        out.retain(|g| !g.sounds.is_empty());
    }
    out
}

/// Stars `id` (newest first, at most `MAX_FAVORITE_SOUNDS`), or takes the star off.
fn toggle_favorite(list: &mut Vec<u64>, id: Id) {
    match list.iter().position(|&f| f == id.0) {
        Some(i) => _ = list.remove(i),
        None => {
            list.insert(0, id.0);
            list.truncate(crate::config::MAX_FAVORITE_SOUNDS);
        }
    }
}

/// What the picker needs to know about the call, read once per pass.
struct Info {
    channel: Id,
    guild: Option<Id>,
    place: Place,
    /// FakeNitro may play other servers' sounds through the microphone.
    fake: bool,
}

fn info(cx: &UiCx<'_>) -> Option<Info> {
    let channel = cx.state.voice.channel_id?;
    let guild = cx.state.channels.get(&channel).and_then(|c| c.guild_id);
    let me = cx.state.me.as_ref()?;
    // Discord refuses a sound to a deafened user and one a moderator muted or suppressed; a self-mute is fine.
    let held = cx.state.voice_states.get(&channel).and_then(|m| m.get(&me.id)).is_some_and(|v| v.deaf || v.mute || v.suppress);
    let silenced = cx.view.self_deaf || held;
    let place = Place { guild_id: guild, permissions: cx.state.channel_permissions(channel), premium_type: me.premium_type, silenced, self_muted: cx.view.self_mute };
    Some(Info { channel, guild, place, fake: crate::plugins::enabled(crate::plugins::Plugin::FakeNitro) })
}

/// Test hook (`RUSTCORD_CALL_DEMO=soundboard`, offline only): fixture sounds in the store (Discord's
/// six defaults, three of the call's server with one unavailable, one each in two other servers), two
/// of them starred, the roles may use the soundboard (the fixture's do not), and the picker opens. `soundboard-nitro` also makes me a Nitro account for it,
/// `soundboard-search:<text>` (a Nitro account too) has the search filled in, and `soundboard-end`
/// opens the other servers' groups and scrolls to them (FakeNitro's sounds without Nitro).
pub(in crate::ui) fn demo_open(cx: &mut UiCx<'_>, nitro: bool, query: &str) {
    let Some(ch) = cx.state.voice.channel_id else { return };
    let here = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let make = |id: u64, name: &str, emoji: &str, guild: Option<Id>, available: bool| Sound {
        id: Id(id),
        name: name.into(),
        volume: 1.0,
        emoji: Some(soundboard::SoundEmoji { id: None, name: Some(emoji.into()) }),
        guild_id: guild,
        available,
    };
    let others: Vec<Id> = cx.state.guilds.iter().map(|g| g.id).filter(|g| Some(*g) != here).take(2).collect();
    soundboard::store(|s| {
        s.defaults = vec![
            make(1, "Quack", "\u{1f986}", None, true),
            make(2, "Airhorn", "\u{1f4e2}", None, true),
            make(3, "Cricket", "\u{1f997}", None, true),
            make(4, "Golf clap", "\u{1f44f}", None, true),
            make(5, "Sad horn", "\u{1f4ef}", None, true),
            make(6, "Da bum diss", "\u{1f941}", None, true),
        ];
        if let Some(g) = here {
            s.guilds.insert(g, vec![make(11, "Rimshot", "\u{1f941}", Some(g), true), make(12, "Crab rave", "\u{1f980}", Some(g), true), make(13, "Old jingle", "\u{1f3b5}", Some(g), false)]);
        }
        for (i, g) in others.iter().enumerate() {
            s.guilds.insert(*g, vec![make(21 + i as u64, if i == 0 { "Gong" } else { "Sparkle" }, "\u{2728}", Some(*g), true)]);
        }
    });
    cx.settings.favorite_sounds = vec![2, 12];
    // The fixture's roles lack the soundboard permissions: the demo shows the playable state.
    if let Some(g) = here.and_then(|g| cx.state.guilds.iter_mut().find(|x| x.id == g)) {
        for r in &mut g.roles {
            r.permissions.0 |= crate::model::perm::SPEAK | crate::model::perm::USE_SOUNDBOARD | crate::model::perm::USE_EXTERNAL_SOUNDS;
        }
    }
    if let (true, Some(me)) = (nitro, cx.state.me.as_mut()) {
        me.premium_type = 2;
    }
    cx.view.call_ui.sounds.demo_open = true;
    cx.view.call_ui.sounds.query = query.to_owned();
}

/// The tooltip of the call bar's and the voice panel's button.
pub(in crate::ui) fn tip(cx: &UiCx<'_>, ctx: &egui::Context) -> String {
    match shortcut(cx.settings, Bind::Soundboard) {
        Some(k) => format!("Soundboard ({})", ctx.format_shortcut(&k)),
        None => "Soundboard".into(),
    }
}

/// The popover of the soundboard button `resp` (the call bar's when `bar`, else the voice
/// panel's), and the shortcut that toggles it: the call bar's button owns it while the call view is
/// open, the panel's otherwise. Call it every pass the button is drawn.
pub(in crate::ui) fn attach(ui: &mut egui::Ui, cx: &mut UiCx<'_>, resp: &egui::Response, bar: bool) {
    let ctx = ui.ctx().clone();
    let id = egui::Popup::default_response_id(resp);
    let usable = cx.state.voice.connected && cx.view.modal.is_none() && !cx.view.settings_open;
    if usable
        && bar == super::is_open(cx.state)
        && (std::mem::take(&mut cx.view.call_ui.sounds.demo_open) || shortcut(cx.settings, Bind::Soundboard).is_some_and(|k| ctx.input_mut(|i| i.consume_shortcut(&k))))
    {
        egui::Popup::toggle_id(&ctx, id);
    }
    let mut st = std::mem::take(&mut cx.view.call_ui.sounds);
    let align = if bar { egui::RectAlign::TOP } else { egui::RectAlign::RIGHT_END };
    let first = st.open_in != Some(id);
    let shown = egui::Popup::menu(resp).align(align).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_setup(ui);
        ui.set_width(WIDTH);
        ui.set_max_width(WIDTH);
        contents(ui, cx, &mut st, first);
    });
    if shown.is_some() {
        st.open_in = Some(id);
    } else if st.open_in == Some(id) {
        // This one just closed: the next opening starts with an empty search.
        (st.open_in, st.query) = (None, String::new());
    }
    cx.view.call_ui.sounds = st;
}

fn contents(ui: &mut egui::Ui, cx: &mut UiCx<'_>, st: &mut Ui, first: bool) {
    let pal = Pal::new(cx.theme);
    let Some(call) = info(cx) else { return };
    let now = Instant::now();
    st.played.retain(|_, t| soundboard::cooldown_left(*t, now).is_some());
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    let search = ui.add(
        TextEdit::singleline(&mut st.query).hint_text("Search sounds").desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)).background_color(pal.bg).id_salt("soundboard_search"),
    );
    if first {
        search.request_focus();
    }
    // Lists to fetch: Discord's defaults, and the call's server. Once each (`Store::want`).
    let (want_defaults, want_here) = soundboard::store(|s| (s.want(Source::Defaults), call.guild.is_some_and(|g| s.want(Source::Guild(g)))));
    if want_defaults {
        cx.cmd.send(Command::LoadSounds(Source::Defaults));
    }
    if let (true, Some(g)) = (want_here, call.guild) {
        cx.cmd.send(Command::LoadSounds(Source::Guild(g)));
    }
    let every_server = call.place.premium_type == soundboard::NITRO || call.fake;
    let here_name = call.guild.and_then(|g| cx.state.guild(g)).map(|g| g.name.clone());
    let others: Vec<(Id, String)> = if every_server { cx.state.guilds.iter().filter(|g| Some(g.id) != call.guild).map(|g| (g.id, g.name.clone())).collect() } else { Vec::new() };
    let list = soundboard::store(|s| groups(s, &cx.settings.favorite_sounds, call.guild.zip(here_name.as_deref()), &others, &st.query));
    let searching = !st.query.trim().is_empty();
    let mut play = None;
    let mut star = None;
    let mut refused = None;
    let mut shown = 0;
    egui::ScrollArea::vertical().max_height(LIST_H).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_width(WIDTH - 8.0);
        for (n, g) in list.iter().enumerate() {
            match g.kind {
                // Collapsed headers of the other servers: a click opens one and fetches its sounds.
                Kind::Server(gid) => {
                    let open = st.opened.contains(&gid) || searching || st.demo_end;
                    if header_row(ui, &pal, &g.title, open) && !searching && !st.opened.remove(&gid) {
                        st.opened.insert(gid);
                    }
                    if open {
                        if soundboard::store(|s| s.want(Source::Guild(gid))) {
                            cx.cmd.send(Command::LoadSounds(Source::Guild(gid)));
                        }
                        shown += sounds(ui, cx, &pal, &call, (n, &g.sounds, g.loaded, g.source), &st.played, (&mut play, &mut star, &mut refused));
                    }
                }
                _ => {
                    label(ui, &pal, &g.title);
                    if g.kind == Kind::Favorites && g.sounds.is_empty() {
                        note(ui, &pal, "Star a sound to keep it here.");
                    } else {
                        shown += sounds(ui, cx, &pal, &call, (n, &g.sounds, g.loaded, g.source), &st.played, (&mut play, &mut star, &mut refused));
                    }
                }
            }
        }
        if !every_server && !searching {
            label(ui, &pal, "Other servers");
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                icons::paint(ui.painter(), Icon::Lock, r, pal.muted, ui.visuals().window_fill);
                note(ui, &pal, "Sounds from other servers need Nitro.");
            });
        }
        if searching && shown == 0 {
            note(ui, &pal, "No sounds match your search.");
        }
        if st.demo_end {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
    });
    if let Some(sound) = star {
        toggle_favorite(&mut cx.settings.favorite_sounds, sound.id);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
    if let Some(b) = refused {
        cx.view.toast(b.text(), false);
    }
    if let Some((sound, route)) = play {
        // The sound's server, when it is not the call's (the endpoint needs it for those).
        let source = sound.guild_id.filter(|g| Some(*g) != call.guild);
        cx.cmd.send(match route {
            Route::Api => Command::PlaySound { channel_id: call.channel, sound_id: sound.id, source_guild_id: source },
            Route::Mic => Command::MicSound { channel_id: call.channel, sound_id: sound.id, volume: sound.volume },
        });
        st.played.insert(sound.id, now);
    }
    // The cooldown fills run down on their own: a frame while one does, none at rest.
    if let Some(left) = st.played.values().filter_map(|t| soundboard::cooldown_left(*t, now)).min() {
        ui.ctx().request_repaint_after(left.min(std::time::Duration::from_millis(100)));
    }
}

fn label(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(text).font(semibold(pal.meta())).color(pal.muted));
}

fn note(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.label(egui::RichText::new(text).size(pal.meta()).color(pal.muted));
}

/// A server's header: its name and a chevron. True when clicked.
fn header_row(ui: &mut egui::Ui, pal: &Pal, title: &str, open: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    if hot {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.hover);
    }
    let chev = Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(14.0));
    icons::paint(ui.painter(), if open { Icon::ChevronDown } else { Icon::ChevronRight }, chev, pal.muted, pal.tk.hover);
    let g = one_line(ui, title, semibold(pal.label()), pal.text, rect.width() - 36.0);
    ui.painter().galley(pos2(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, open, title));
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// What a click in a group picked: a sound to play and how, one to star, or the reason one can't play.
type Picks<'a> = (&'a mut Option<(Sound, Route)>, &'a mut Option<Sound>, &'a mut Option<Blocked>);

/// The rows of one group, two to a line. Returns how many were drawn.
fn sounds(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, call: &Info, (group, list, loaded, source): (usize, &[Sound], bool, Option<Source>), played: &HashMap<Id, Instant>, (play, star, refused): Picks<'_>) -> usize {
    if list.is_empty() {
        let error = source.and_then(|src| soundboard::store(|s| s.errors.get(&src).cloned()));
        match (loaded, error, source) {
            (true, ..) => note(ui, pal, "No sounds here yet."),
            (false, Some(e), Some(src)) => {
                note(ui, pal, &format!("Could not load sounds: {e}"));
                // Taking it out of "asked" and "failed" makes the next pass send the request again.
                if ui.link("Try again").clicked() {
                    soundboard::store(|s| (s.errors.remove(&src), s.requested.remove(&src)));
                }
            }
            _ => note(ui, pal, "Loading sounds…"),
        }
        return 0;
    }
    let col = (ui.available_width() - GAP) / 2.0;
    let now = Instant::now();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for s in list {
            let (rect, _) = ui.allocate_exact_size(vec2(col, ROW_H), Sense::hover());
            let route = soundboard::route(s, call.place, call.fake);
            let wait = played.get(&s.id).and_then(|t| soundboard::cooldown_left(*t, now));
            let fav = cx.settings.favorite_sounds.contains(&s.id.0);
            match (row(ui, cx, pal, (group, s), rect, route, wait, fav), route) {
                (Pick::Play, Ok(r)) => *play = Some((s.clone(), r)),
                (Pick::Play, Err(b)) => *refused = Some(b),
                (Pick::Star, _) => *star = Some(s.clone()),
                (Pick::None, _) => {}
            }
        }
    });
    list.len()
}

enum Pick {
    None,
    Play,
    Star,
}

/// One sound: its emoji (or a speaker), its name, a star while hovered, focused or starred, a
/// lock when Nitro would unlock it, and the cooldown running down behind it. A click on a sound
/// that can't play now is a `Play` too: the caller shows why.
#[allow(clippy::too_many_arguments, reason = "everything one row shows")]
fn row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, (group, s): (usize, &Sound), rect: Rect, route: Result<Route, Blocked>, wait: Option<std::time::Duration>, fav: bool) -> Pick {
    let blocked = route.err();
    // A sound can be in two groups (Favorites and its own): the group is part of the id.
    let id = ui.make_persistent_id(("sound", group, s.id.0));
    let resp = ui.interact(rect, id, Sense::click());
    let rect = crate::ui::motion::pressed(&resp, rect);
    let can = blocked.is_none() && wait.is_none();
    let hot = resp.hovered() || resp.has_focus();
    let p = ui.painter();
    // A resting tint over the popover, the stronger one under the pointer or focus.
    p.rect_filled(rect, pal.radius, pal.tk.hover);
    if hot && can {
        // On top of the resting tint: in Lilac `selected` alone is hardly stronger than `hover`.
        p.rect_filled(rect, pal.radius, pal.tk.selected);
    }
    if let Some(left) = wait {
        let t = left.as_secs_f32() / soundboard::COOLDOWN.as_secs_f32();
        p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * t, rect.height())), pal.radius, pal.accent.gamma_multiply(0.22));
    }
    if resp.has_focus() {
        p.rect_stroke(rect, pal.radius, egui::Stroke::new(2.0, pal.tk.focus), egui::StrokeKind::Inside);
    }
    let dim = if blocked.is_some() { 0.45 } else { 1.0 };
    let icon = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(20.0));
    emoji(ui, cx, pal, s, icon, dim);
    let right = 8.0 + if blocked == Some(Blocked::NeedsNitro) { 20.0 } else { 0.0 } + if hot || fav { 24.0 } else { 0.0 };
    let g = one_line(ui, &s.name, FontId::proportional(pal.label()), pal.text.gamma_multiply(dim), rect.width() - 36.0 - right);
    ui.painter().galley(pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    let mut x = rect.right() - 8.0;
    let mut starred = false;
    if hot || fav {
        let r = Rect::from_center_size(pos2(x - 10.0, rect.center().y), Vec2::splat(24.0));
        let sr = ui.interact(r, id.with("star"), Sense::click());
        let lit = fav || sr.hovered();
        let color = if lit { pal.tk.attention } else { pal.muted };
        icons::paint(ui.painter(), Icon::Star, Rect::from_center_size(r.center(), Vec2::splat(14.0)), color, pal.tk.hover);
        let tip = if fav { "Remove from favorites" } else { "Add to favorites" };
        sr.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
        starred = sr.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked();
        x -= 24.0;
    }
    if blocked == Some(Blocked::NeedsNitro) {
        icons::paint(ui.painter(), Icon::Lock, Rect::from_center_size(pos2(x - 10.0, rect.center().y), Vec2::splat(14.0)), pal.muted, pal.tk.hover);
    }
    let name = &s.name;
    let reason = blocked.map(Blocked::text);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, can, reason.map_or_else(|| name.clone(), |r| format!("{name}, {r}"))));
    let key_star = resp.has_focus() && ui.input(|i| i.key_pressed(Key::F) && i.modifiers.is_none());
    let menu_star = {
        let mut chosen = false;
        resp.context_menu(|ui| {
            menu_setup(ui);
            if crate::ui::messages::menu_item(ui, if fav { "Remove from favorites" } else { "Add to favorites" }, crate::ui::messages::MenuIcon::Icon(Icon::Star), pal.text) {
                chosen = true;
                ui.close();
            }
        });
        chosen
    };
    let clicked = resp.clicked() && !starred;
    let resp = resp.on_hover_ui(|ui| {
        ui.label(egui::RichText::new(name).font(semibold(pal.label())));
        let line = match (reason, wait) {
            (Some(r), _) => r.to_owned(),
            (None, Some(w)) => format!("Wait {} s to play it again.", w.as_secs() + 1),
            (None, None) if route == Ok(Route::Mic) => "Click to play it through your microphone.".to_owned(),
            (None, None) => "Click to play it for everyone in the call.".to_owned(),
        };
        ui.label(egui::RichText::new(line).size(pal.meta()).color(pal.muted));
    });
    let _ = resp.on_hover_cursor(if can { CursorIcon::PointingHand } else { CursorIcon::NotAllowed });
    if starred || key_star || menu_star {
        Pick::Star
    } else if clicked && wait.is_none() {
        Pick::Play
    } else {
        Pick::None
    }
}

/// A sound's emoji: a unicode one as text, a custom one as its image, else a speaker.
fn emoji(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, s: &Sound, rect: Rect, dim: f32) {
    let tint = Color32::WHITE.gamma_multiply(dim);
    match s.emoji.as_ref() {
        Some(e) if e.id.is_some() => {
            let side = (rect.width() * ui.ctx().pixels_per_point()).ceil().max(32.0) as u32;
            let url = crate::api::cdn::emoji_url(e.id.unwrap_or_default(), false, 48);
            match cx.images.get(ui.ctx(), &url, side, false) {
                Some(t) => egui::Image::from_texture(t).tint(tint).paint_at(ui, rect),
                None => icons::paint(ui.painter(), Icon::Voice, rect.shrink(2.0), pal.muted, pal.tk.raised),
            }
        }
        Some(e) if e.name.is_some() => {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, e.name.as_deref().unwrap_or_default(), FontId::proportional(18.0), pal.text.gamma_multiply(dim));
        }
        _ => icons::paint(ui.painter(), Icon::Voice, rect.shrink(2.0), pal.muted.gamma_multiply(dim), pal.tk.hover),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(id: u64, name: &str, guild: Option<u64>) -> Sound {
        Sound { id: Id(id), name: name.into(), volume: 1.0, emoji: None, guild_id: guild.map(Id), available: true }
    }

    fn store() -> Store {
        let mut s = Store { defaults: vec![sound(1, "Quack", None), sound(2, "Airhorn", None)], ..Default::default() };
        s.guilds.insert(Id(10), vec![sound(3, "Rimshot", Some(10)), sound(4, "Quacking duck", Some(10))]);
        s.guilds.insert(Id(20), vec![sound(5, "Gong", Some(20))]);
        s
    }

    fn names(g: &Group) -> Vec<&str> {
        g.sounds.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn groups_come_in_order_and_favorites_follow_the_stars() {
        let others = [(Id(20), "Other".to_owned()), (Id(30), "Unfetched".to_owned())];
        let g = groups(&store(), &[5, 1, 99], Some((Id(10), "Home")), &others, "");
        let kinds: Vec<Kind> = g.iter().map(|g| g.kind).collect();
        assert_eq!(kinds, [Kind::Favorites, Kind::Here, Kind::Defaults, Kind::Server(Id(20)), Kind::Server(Id(30))]);
        assert_eq!(names(&g[0]), ["Gong", "Quack"], "starred order; an unknown id is skipped");
        assert_eq!(names(&g[1]), ["Rimshot", "Quacking duck"]);
        assert!(g[1].loaded && g[3].loaded && !g[4].loaded, "a server never fetched is not loaded");
        assert_eq!(g[1].title, "Home");
    }

    #[test]
    fn a_dm_call_has_no_server_group_and_a_search_keeps_matching_groups_only() {
        let g = groups(&store(), &[], None, &[], "");
        assert!(g.iter().all(|g| g.kind != Kind::Here));
        let g = groups(&store(), &[1], Some((Id(10), "Home")), &[(Id(20), "Other".into())], "  QUACK ");
        let found: Vec<(Kind, Vec<&str>)> = g.iter().map(|g| (g.kind, names(g))).collect();
        assert_eq!(found, [(Kind::Favorites, vec!["Quack"]), (Kind::Here, vec!["Quacking duck"]), (Kind::Defaults, vec!["Quack"])]);
        assert!(groups(&store(), &[], None, &[], "nothing like it").is_empty());
    }

    #[test]
    fn stars_are_newest_first_toggle_and_stay_bounded() {
        let mut list = Vec::new();
        toggle_favorite(&mut list, Id(1));
        toggle_favorite(&mut list, Id(2));
        assert_eq!(list, [2, 1]);
        toggle_favorite(&mut list, Id(2));
        assert_eq!(list, [1]);
        for i in 10..10 + 2 * crate::config::MAX_FAVORITE_SOUNDS as u64 {
            toggle_favorite(&mut list, Id(i));
        }
        assert_eq!(list.len(), crate::config::MAX_FAVORITE_SOUNDS);
        assert_eq!(list[0], 10 + 2 * crate::config::MAX_FAVORITE_SOUNDS as u64 - 1);
    }
}
