//! Title bar (current location), server icon column (home/DMs button, 40 px squircle guild
//! icons, unread/selection pill, mention badge; `server_bar()` order with folders, drag and drop
//! to reorder / build folders via `move_guild`, saved debounced), the channel/DM list card with
//! voice users, and the floating user panel (voice connection; me, mute / deafen / settings)
//! over both columns.
//! Presence helpers (status icons, phone glyph, custom status / activity lines) live here too.
//! Social / server surfaces are hooks into their modules (docs/SOCIAL_UI_DESIGN.md): the server
//! header and menus (server_menu.rs), thread rows (threads.rs), the Friends row, group-DM "+"
//! and the user / DM menu items (friends.rs).
//! OWNERSHIP: navigation-social engineer (docs/SOCIAL_UI_DESIGN.md).

use super::images::{ImageCache, initial, initial_colors, paint_initial};
use super::icons::{self, Icon};
use super::messages::{MenuIcon, Pal, icon_button, menu_item, menu_setup};
use super::{UiCx, ViewState, bold, one_line, presence_color, rgb, server_menu, threads};
use crate::api::cdn;
use crate::backend::{AccountCommand, Command, ConnState};
use crate::config::AnimateMode;
use crate::model::{Activity, CustomStatus, GuildFolder, Id, Presence, UserStatus, channel_type as ct};
use crate::state::account::{GuildDrop, ServerBarItem};
use crate::state::{AppState, SidebarItem};
use crate::theme::{Theme, ThemeColors};
use egui::{Align2, Color32, CornerRadius, FontId, Rect, Role, Sense, Shape, Stroke, Vec2, WidgetInfo, pos2, vec2};
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ICON: f32 = 40.0;
/// CDN size and decode size of guild icons (40 pt at up to 2x scaling).
pub(super) const ICON_PX: u32 = 80;
/// Server icons are squircles; hover/selection only changes their colours.
const ICON_R: f32 = 12.0;
/// Channel-list header; the chat header (messages.rs) has the same height. Incl. the 1 px border.
const HEADER_H: f32 = 49.0;
/// Account row of the floating user panel, and the voice section above it while in a call.
const ACCOUNT_H: f32 = 56.0;
const VOICE_PANEL_H: f32 = 56.0;
/// The music section at the top of the user panel (and its hairline).
const MUSIC_H: f32 = 40.0;
/// A user panel text column narrower than this shows my activity alone, without the custom
/// status and its divider, so the activity name gets the line. The default window's column is
/// 151 px and keeps both (docs/DESIGN.md §10.5).
const PANEL_STATUS_MIN_W: f32 = 140.0;
/// Camera / screen-share buttons under it once connected: 32 px + 8 px gap.
const VOICE_BUTTONS_H: f32 = 40.0;
/// Gap between the floating user panel and the window's left / bottom edges.
const PANEL_MARGIN: f32 = 8.0;
const ROW_H: f32 = 32.0;
const DM_ROW_H: f32 = 42.0;
const VOICE_ROW_H: f32 = 32.0;
const ROW_INSET: f32 = 8.0;
/// Panel padding: header title, category labels and the user panel start here.
const PAD: f32 = 16.0;

// ---------------------------------------------------------------------------
// Guild bar
// ---------------------------------------------------------------------------

pub fn guild_bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    dark::scope(ui, cx, false, guild_bar_in);
}

fn guild_bar_in(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    rail::demo_dark_sidebar(cx);
    user_panel_space(ui, cx, "guild_bar_panel_space");
    demo_folders(ui, cx.state);
    demo_boost(cx.state);
    demo_ping(ui.ctx(), cx.state);
    save_folders(ui.ctx(), cx);
    egui::ScrollArea::vertical()
        .id_salt("guild_bar")
        .auto_shrink(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            // 40 px icons + 8 = the 48 px pitch.
            ui.spacing_mut().item_spacing.y = 8.0;
            // The pill's content-space origin, and the slot for its light under the tiles.
            let top = ui.max_rect().top();
            // Its clip reaches into the title bar's band (same colour), so the light fades there
            // instead of being cut by the rail's edge.
            let halo = ui.painter().with_clip_rect(ui.clip_rect().expand2(vec2(0.0, 40.0)));
            let light = halo.add(Shape::Noop);
            ui.add_space(4.0);
            home_button(ui, cx);
            rail::demo_dm_unread(cx.state);
            rail::demo_voice_busy(cx.state);
            rail::unread_dm_tiles(ui, cx);
            crate::plugins::sidebar::read_all_button(ui, cx);

            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(32.0, 1.0)), 1, line(&cx.theme.colors).color);

            let badges = cx.state.guild_unreads();
            let mut target = None;
            let mut fold = super::motion::Fold::default();
            for (i, item) in cx.state.server_bar().into_iter().enumerate() {
                match item {
                    ServerBarItem::Guild(id) => {
                        fold.row(ui, None, |ui| guild_button(ui, cx, id, &badges, Slot::Top(i), &mut target));
                    }
                    ServerBarItem::Folder(f) => folder(ui, cx, &f, i, &badges, &mut target, &mut fold),
                }
            }
            fold.row(ui, None, |ui| add_server_button(ui, cx));
            travelling_pill(ui, &halo, light, top, cx.theme);
            ui.add_space(16.0);
            finish_drag(ui, cx, target);
        });
}

/// The guild being dragged in the server bar (drag-and-drop payload).
struct GuildDrag(Id);

/// Where a server-bar row sits: top level at `server_bar()` index, or in a folder.
#[derive(Clone, Copy)]
enum Slot {
    Top(usize),
    Child(i64, usize),
}

/// What dropping the dragged guild here does, and its marker: a line between rows or a ring
/// around the icon it merges with.
struct Target {
    to: GuildDrop,
    line: Option<f32>,
    ring: Option<Rect>,
}

/// The guild being dragged, if any.
fn dragged(ctx: &egui::Context) -> Option<Id> {
    egui::DragAndDrop::payload::<GuildDrag>(ctx).map(|d| d.0)
}

/// Drop target for the pointer over the row of `icon` in `slot`: the 8 px at its top / bottom
/// (and half the gap) insert before / after it; the middle does `merge` (a guild: a new folder
/// with it; a closed folder: into it). In a folder the halves insert before / after.
fn zone(pointer: Option<egui::Pos2>, icon: Rect, slot: Slot, merge: Option<GuildDrop>) -> Option<Target> {
    let y = pointer?.y;
    let (top, bottom) = (icon.top() - 4.0, icon.bottom() + 4.0);
    if !(top..bottom).contains(&y) {
        return None;
    }
    let line = |to, y| Some(Target { to, line: Some(y), ring: None });
    match slot {
        Slot::Top(i) if y < icon.top() + 8.0 => line(GuildDrop::Top(i), top),
        Slot::Top(i) if y > icon.bottom() - 8.0 => line(GuildDrop::Top(i + 1), bottom),
        Slot::Top(_) => merge.map(|to| Target { to, line: None, ring: Some(icon) }),
        Slot::Child(id, j) if y < icon.center().y => line(GuildDrop::Folder { id, index: j }, top),
        Slot::Child(id, j) => line(GuildDrop::Folder { id, index: j + 1 }, bottom),
    }
}

/// End of the bar: draws the drop marker and the dragged icon at the pointer; on release moves
/// the guild there (`move_guild`, shown at once) and schedules the save.
fn finish_drag(ui: &mut egui::Ui, cx: &mut UiCx<'_>, target: Option<Target>) {
    let ctx = ui.ctx().clone();
    let Some(id) = dragged(&ctx) else { return };
    let mark = cx.theme.colors.text.to_color32();
    if let Some(t) = &target {
        if let Some(y) = t.line {
            ui.painter().hline(ui.max_rect().x_range().shrink(12.0), y, Stroke::new(2.0, mark));
        }
        if let Some(r) = t.ring {
            ui.painter().rect_stroke(r.expand(2.0), ICON_R + 2.0, Stroke::new(2.0, mark), egui::StrokeKind::Outside);
        }
    }
    if let (Some(p), Some(index)) = (ctx.pointer_latest_pos(), cx.state.guilds.iter().position(|g| g.id == id)) {
        let ghost = egui::Area::new(egui::Id::unique("rc_guild_drag")).order(egui::Order::Tooltip).interactable(false).fade_in(false);
        ghost.fixed_pos(p - Vec2::splat(ICON / 2.0)).show(&ctx, |ui| {
            super::motion::own(&ctx, ui.layer_id());
            let (r, _) = ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
            ui.multiply_opacity(0.8);
            paint_guild_icon(ui, cx, index, r, tile_corners(1.0), 1.0, false);
        });
    }
    if !ctx.input(|i| i.pointer.any_released()) {
        return;
    }
    egui::DragAndDrop::clear_payload(&ctx);
    let Some(t) = target else { return };
    let before = cx.state.server_bar();
    if let Some(folders) = cx.state.move_guild(id, t.to) {
        cx.state.account.settings.folders = folders;
        if cx.state.server_bar() != before {
            ctx.data_mut(|d| d.insert_temp(save_id(), Instant::now()));
        }
    }
}

fn save_id() -> egui::Id {
    egui::Id::unique("rc_folders_save")
}

/// Sends the dragged server-bar order (`SetGuildFolders`, the whole list) 1.5 s after the last
/// drop, so a few quick drags make one request.
fn save_folders(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    const DEBOUNCE: Duration = Duration::from_millis(1500);
    let Some(at) = ctx.data(|d| d.get_temp::<Instant>(save_id())) else { return };
    let left = DEBOUNCE.saturating_sub(at.elapsed());
    if !left.is_zero() {
        ctx.request_repaint_after(left);
        return;
    }
    ctx.data_mut(|d| d.remove::<Instant>(save_id()));
    let folders = cx.state.account.settings.folders.clone();
    cx.cmd.send(Command::Account(AccountCommand::SetGuildFolders { folders }));
}

/// A server folder: closed, a tile in its colour with up to four mini icons; open, a folder
/// glyph over its servers on a tinted background. A click toggles it (local only).
fn folder(ui: &mut egui::Ui, cx: &mut UiCx<'_>, f: &GuildFolder, index: usize, badges: &HashMap<Id, (bool, u32)>, target: &mut Option<Target>, fold: &mut super::motion::Fold) {
    let c = cx.theme.colors.clone();
    let fid = f.id.unwrap_or_default();
    let open_key = folder_open_id(fid);
    let open = ui.data(|d| d.get_temp::<bool>(open_key)).unwrap_or(false);
    // No colour picked: neutral (purple is the brand's, never a tile's).
    let color = f.color.map(rgb).unwrap_or(c.text_muted.to_color32());
    let name = f.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| {
        let names = f.guild_ids.iter().filter_map(|g| cx.state.guild(*g)).map(|g| g.name.as_str());
        names.collect::<Vec<_>>().join(", ")
    });
    let (unread, mentions) = f.guild_ids.iter().filter_map(|g| badges.get(g)).fold((false, 0), |(u, m), (gu, gm)| (u || *gu, m + gm));
    let selected = cx.state.selected_guild.is_some_and(|g| f.guild_ids.contains(&g));
    let open = crate::plugins::sidebar::force_open(open, selected);
    let k = super::motion::anim(ui.ctx(), open_key.with("fold"), open, super::motion::BASE, super::motion::BASE * super::motion::OUT);
    let bg = ui.painter().add(Shape::Noop);
    let base = fold.shift();
    // The tile folds with everything above it; its servers slide out from under it (`Fold`).
    let icon = fold.row(ui, None, |ui| {
        let (row, icon, resp, morph, h, corner) = icon_slot(ui, ("rc_folder", fid), (selected && !open, unread && !open));
        let corners = tile_corners(corner);
        if open {
            // The folder glyph on a plain tile; the background spans it and its servers.
            let tab = Rect::from_min_size(icon.center() + vec2(-11.0, -9.0), vec2(9.0, 5.0));
            ui.painter().rect_filled(tab, 2, color);
            ui.painter().rect_filled(Rect::from_center_size(icon.center() + vec2(0.0, 2.0), vec2(22.0, 15.0)), 3, color);
        } else {
            ui.painter().rect_filled(icon, corners, color.gamma_multiply(0.25 + 0.15 * morph));
            for (k, g) in f.guild_ids.iter().take(4).enumerate() {
                let at = icon.min + vec2(3.0 + 18.0 * (k % 2) as f32, 3.0 + 18.0 * (k / 2) as f32);
                if let Some(i) = cx.state.guilds.iter().position(|x| x.id == *g) {
                    paint_guild_icon(ui, cx, i, Rect::from_min_size(at, Vec2::splat(16.0)), 5.0, 0.0, false);
                }
            }
        }
        // The folder's total counts the real number (open or shut), so closing it never pops.
        let muted = f.guild_ids.iter().all(|g| cx.state.is_guild_muted(*g));
        let pop = ping(ui.ctx(), resp.id, mentions, muted, &cx.state.conn);
        decorate(ui, &c, (row, icon, &resp), (h, corners), (if open { 0 } else { mentions }, pop));
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, open, format!("Folder {name}")));
        let dragging = dragged(ui.ctx()).is_some();
        if !dragging {
            side_tooltip(&resp, &name, None);
        }
        if resp.clicked() {
            ui.data_mut(|d| d.insert_temp(open_key, !open));
            crate::plugins::sidebar::folder_clicked(ui.ctx(), cx.state, fid, !open);
        }
        resp.context_menu(|ui| dark::menu(ui, cx, |ui, cx| server_menu::folder_menu(ui, cx, fid)));
        if dragging {
            let into = GuildDrop::Folder { id: fid, index: if open { 0 } else { usize::MAX } };
            let t = zone(ui.ctx().pointer_latest_pos(), icon, Slot::Top(index), Some(into));
            // Open: below the glyph's top edge everything goes in, first.
            let t = t.map(|t| if open && !matches!(t.to, GuildDrop::Top(i) if i == index) { Target { to: into, line: Some(icon.bottom() + 4.0), ring: None } } else { t });
            if t.is_some() {
                *target = t;
            }
        }
        icon
    });
    if !open && k <= 0.0 {
        return;
    }
    let mut last = icon;
    let run = egui::Id::unique(("rc_fold", fid));
    for (j, g) in f.guild_ids.iter().enumerate() {
        last = fold.row(ui, Some((run, k)), |ui| guild_button(ui, cx, *g, badges, Slot::Child(fid, j), target));
    }
    fold.end(ui.ctx());
    // The background slot is outside every shifted range: placed in screen terms.
    let back = Rect::from_min_max(icon.min - Vec2::splat(4.0) - vec2(0.0, base), last.max + Vec2::splat(4.0) - vec2(0.0, fold.shift()));
    ui.painter().set(bg, Shape::rect_filled(back, ICON_R + 4.0, color.gamma_multiply(0.15)));
}

/// Memory key of a folder's open state (local, this session).
fn folder_open_id(folder: i64) -> egui::Id {
    egui::Id::unique(("rc_folder_open", folder))
}

/// RUSTCORD_NAV_DEMO=folders | folder-open: saved folders as READY would bring them (the
/// first server alone, the others in a named folder; `folder-open` opens it).
fn demo_folders(ui: &egui::Ui, state: &mut AppState) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !crate::config::offline_mode() || !(nav_demo("folders") || nav_demo("folder-open")) {
        return;
    }
    ONCE.call_once(|| {
        let ids: Vec<Id> = state.guilds.iter().map(|g| g.id).collect();
        let Some((first, rest)) = ids.split_first() else { return };
        let folder = GuildFolder { id: Some(7), name: Some("Hobbies".into()), color: Some(0x3fb950), guild_ids: rest.to_vec() };
        state.account.settings.folders = vec![GuildFolder { guild_ids: vec![*first], ..Default::default() }, folder];
        state.account.settings.loaded = true;
        if nav_demo("folder-open") {
            ui.data_mut(|d| d.insert_temp(folder_open_id(7), true));
        }
    });
}

/// RUSTCORD_NAV_DEMO=ping: once, 3 s after start, a mention arrives in the first text channel of the
/// first server that is not open (local state only); `ping-again` adds a second one 1.5 s later.
fn demo_ping(ctx: &egui::Context, state: &mut AppState) {
    static DONE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let want = if nav_demo("ping-again") { 2 } else if nav_demo("ping") { 1 } else { 0 };
    let done = DONE.load(std::sync::atomic::Ordering::Relaxed);
    if done >= want {
        return;
    }
    let left = 3.0 + 1.5 * f64::from(done) - ctx.input(|i| i.time);
    if left > 0.0 {
        ctx.request_repaint_after(Duration::from_secs_f64(left));
        return;
    }
    let Some(guild) = state.guilds.iter().map(|g| g.id).find(|g| state.selected_guild != Some(*g)) else { return };
    let mut texts: Vec<Id> = state.channels.values().filter(|c| c.guild_id == Some(guild) && c.kind == crate::model::channel_type::GUILD_TEXT).map(|c| c.id).collect();
    texts.sort_unstable();
    if let Some(ch) = texts.first() {
        state.read_states.entry(*ch).or_insert_with(|| crate::model::ReadState { id: *ch, ..Default::default() }).mention_count += 1;
        DONE.store(done + 1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// RUSTCORD_NAV_DEMO=boost: server marks as READY would bring them: the first server boost level
/// 2 with 9 boosts, the second verified, the third partnered (and level 1, 3 boosts).
fn demo_boost(state: &mut AppState) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !nav_demo("boost") {
        return;
    }
    ONCE.call_once(|| {
        let marks: [(&[&str], u8, u32); 3] = [(&[], 2, 9), (&["VERIFIED"], 0, 0), (&["PARTNERED"], 1, 3)];
        for (g, (features, tier, count)) in state.guilds.iter_mut().zip(marks) {
            (g.features, g.premium_tier, g.premium_subscription_count) = (features.iter().map(|f| (*f).to_owned()).collect(), tier, count);
        }
    });
}

/// Test hook `RUSTCORD_NAV_DEMO=<comma list>`: navigation / social states offline mode can't
/// reach, none sends a request. `folders` / `folder-open` (server-bar folders), `mentions`
/// (inbox mentions from cached messages), `recent` (the NotificationLog plugin's Recent tab rows from cached messages, three silenced), `profile` (loaded profiles: bio, pronouns, mutual
/// servers and friends, a note), `tab:<online|all|pending|blocked|add>` (Friends tab), `icons`
/// (every vector icon over the window, `icons::sheet`), `no-tray` (Linux: the settings page as
/// without a tray host, `user_settings/app.rs`), `press:<shortcut>` (that key combination,
/// e.g. `Alt+Down`, pressed once at frame 14 where the focus is; `user_settings::parse` names),
/// `pills` (with `long-list`, `scroll:<px>`: a mention above and an unread below the list's view: the pills), `channel-drag` (the second text channel is held in a drag: marker line and name at the pointer under `RUSTCORD_POINTER`), `channel-drag-owner` (I own the open server, for the move checks), `lift-server` / `lift-channel` (the second server / the channel help lifted with Ctrl+D and moved one place down, nothing dropped), `dark-sidebar` (Lilac with the dark sidebar on, this run only), `voice-busy` (every voice channel holds the cached users: the server tooltip lists them), `dm-unread` (the first three DMs unread, with 1, 3 and 120 mentions: their tiles under Home), `join:<voice channel id>[,leave]` (the call island and the user panel's voice section: join at 2 s, connected at 3 s, muted at 4 s, leave at 6 s), `unread` (3 s after start the open server's last text channel turns unread), `ping-again` (a second `ping` mention 1.5 s later), `long-list` (40 local channels in the open server's first category), `scroll:<px>` (the channel list opens
/// scrolled by that much), `ping` (3 s after start one mention reaches a server that is not open), `collapsed` (the open server's first category folded at start; a click opens it), `music` / `music:paused` (the user panel's music row with a demo track; the real media session is
/// not read; a click on Play / Pause flips it).
pub(super) fn nav_demo(flag: &str) -> bool {
    nav_flags().split(',').any(|f| f.trim() == flag)
}

/// The value of a `key:value` entry of `RUSTCORD_NAV_DEMO`.
pub(super) fn nav_demo_value(key: &str) -> Option<&'static str> {
    nav_flags().split(',').find_map(|f| f.trim().strip_prefix(key)?.strip_prefix(':'))
}

fn nav_flags() -> &'static str {
    static FLAGS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FLAGS.get_or_init(|| std::env::var("RUSTCORD_NAV_DEMO").unwrap_or_default())
}

/// Where the selected tile's row is this pass (y centre, pass number): the rail's one pill travels
/// there (`travelling_pill`).
fn rail_sel_id() -> egui::Id {
    egui::Id::unique("rc_rail_sel")
}

/// One 40x40 icon slot centred in a full-width row. Returns (row, icon rect, click response,
/// morph, pill height, corner): morph eases 0 -> 1 (colours only) while the icon is hovered or
/// `selected`; the pill height eases to 8 unread / 20 hover (the selected 40 is the rail's one
/// pill); corner eases 0 -> 1 as the tile's speech corner tightens (`tile_corners`).
fn icon_slot(ui: &mut egui::Ui, salt: impl egui::AsIdSalt, (selected, unread): (bool, bool)) -> (Rect, Rect, egui::Response, f32, f32, f32) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ICON), Sense::hover());
    let icon = Rect::from_center_size(row.center(), Vec2::splat(ICON));
    let resp = ui.interact(icon, ui.make_persistent_id(salt), Sense::click());
    let target = if selected || resp.hovered() { 1.0 } else { 0.0 };
    let morph = super::motion::value(ui.ctx(), resp.id.with("morph"), target, super::motion::FAST);
    let pill = if selected {
        0.0
    } else if resp.hovered() {
        20.0
    } else if unread {
        8.0
    } else {
        0.0
    };
    let h = super::motion::value(ui.ctx(), resp.id.with("pill"), pill, super::motion::FAST);
    let corner = super::motion::slide(ui.ctx(), resp.id.with("corner"), selected, super::motion::BASE);
    if selected {
        // The first selected tile wins: a shut folder is drawn before the server inside it.
        let pass = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|d| {
            if d.get_temp::<(f32, u64)>(rail_sel_id()).is_none_or(|(_, p)| p != pass) {
                d.insert_temp(rail_sel_id(), (row.center().y, pass));
            }
        });
    }
    (row, super::motion::pressed(&resp, icon), resp, morph, h, corner)
}

/// Whether a server-bar badge going from `before` to `now` mentions pops (DESIGN §7): more than it
/// had (not the tile's first sight), not muted, the connection state held for 2 s (READY's counts
/// at start and on a reconnect stay still), a second since its last pop.
fn pops(before: Option<u32>, now: u32, muted: bool, settled_for: f64, since_pop: f64) -> bool {
    before.is_some_and(|b| now > b) && !muted && settled_for >= 2.0 && since_pop >= 1.0
}

/// Seconds the connection state (not its attempt counter) has held.
fn conn_settled(ctx: &egui::Context, conn: &crate::backend::ConnState) -> f64 {
    let (now, id) = (ctx.input(|i| i.time), egui::Id::unique("rc_conn_since"));
    let kind = std::mem::discriminant(conn);
    let (_, since) = ctx.data_mut(|d| {
        let e = d.get_temp_mut_or(id, (kind, now));
        if e.0 != kind {
            *e = (kind, now);
        }
        *e
    });
    now - since
}

/// The pop scale of the badge on the tile `id` (1 at rest): starts a pop when its mentions rose
/// (`pops`). A tile not drawn for a second (a shut folder's servers) counts as seen again.
fn ping(ctx: &egui::Context, id: egui::Id, mentions: u32, muted: bool, conn: &crate::backend::ConnState) -> (f32, Option<(u32, f32)>) {
    let now = ctx.input(|i| i.time);
    let key = id.with("ping");
    let (before, last_pop) = match ctx.data(|d| d.get_temp::<(u32, f64, f64)>(key)) {
        Some((count, pop, seen)) if now - seen < 1.0 => (Some(count), pop),
        Some((_, pop, _)) => (None, pop),
        None => (None, f64::NEG_INFINITY),
    };
    let pop = pops(before, mentions, muted, conn_settled(ctx, conn), now - last_pop);
    ctx.data_mut(|d| d.insert_temp(key, (mentions, if pop { now } else { last_pop }, now)));
    if pop {
        super::motion::pop(ctx, id.with("pop"));
    }
    // The digits roll when a shown count becomes another shown count.
    if let Some(b) = before.filter(|_| rolls(before, mentions)) {
        super::motion::pop(ctx, id.with("roll"));
        ctx.data_mut(|d| d.insert_temp(id.with("roll_from"), b));
    }
    let roll = super::motion::shot(ctx, id.with("roll"), super::motion::FAST).and_then(|t| Some((ctx.data(|d| d.get_temp::<u32>(id.with("roll_from")))?, super::motion::ease(t))));
    (super::motion::popped(ctx, id.with("pop")), roll)
}

/// Whether a badge going from `before` to `now` rolls its digits: both counts shown (not the first
/// sight, not to or from zero) and different.
fn rolls(before: Option<u32>, now: u32) -> bool {
    before.is_some_and(|b| b != now && b > 0 && now > 0)
}

/// The left-edge pill of height `h`, the mention badge with a cut-out ring in the bar color, and
/// the focus ring (it follows the tile's `corners`).
fn decorate(ui: &egui::Ui, c: &ThemeColors, (row, icon, resp): (Rect, Rect, &egui::Response), (h, corners): (f32, CornerRadius), (mentions, (pop, roll)): (u32, (f32, Option<(u32, f32)>))) {
    let tk = crate::theme::applied_tokens(ui.ctx());
    if h >= 1.0 {
        let pill = Rect::from_min_size(pos2(row.left(), row.center().y - h / 2.0), vec2(4.0, h));
        rail_pill(ui.painter(), pill, c.text.to_color32(), tk.accent);
    }
    if mentions > 0 {
        let at = pos2(icon.right() + 4.0, icon.bottom() - 4.0);
        // Pops about the badge's centre (about its right edge less half the 16 px minimum width).
        super::motion::painted_scaled(ui, at - vec2(8.0, 0.0), pop, || _ = badge_with(ui, c, at, mentions, Some(c.guild_bar.to_color32()), roll));
    }
    if resp.has_focus() {
        let grow = |r: u8| r.saturating_add(2);
        let ring = CornerRadius { nw: grow(corners.nw), ne: grow(corners.ne), se: grow(corners.se), sw: grow(corners.sw) };
        ui.painter().rect_stroke(icon.expand(2.0), ring, Stroke::new(2.0, tk.focus), egui::StrokeKind::Outside);
    }
}

/// The rail pill (docs/DESIGN.md §10.1): `text` up to 20 px tall, then toward `accent` on the way
/// to the selected 40 px. One flat rect in every theme.
fn rail_pill(p: &egui::Painter, pill: Rect, text: Color32, accent: Color32) {
    p.rect_filled(pill, CornerRadius { ne: 4, se: 4, ..Default::default() }, text.lerp_to_gamma(accent, pill_t(pill.height())));
}

/// The rail's one 40 px selection pill (docs/DESIGN.md §10.1): it travels from the old tile to the
/// picked one over BASE (`value` in the rail's content space, so scrolling never moves it) and is
/// painted after the tiles; its light (dark themes) goes into `light`, under them. A trip that
/// starts or ends out of view grows in place instead (`jumps`). Known lag: while a folder above the
/// selected server folds, the pill follows the layout and catches up within BASE after the fold.
fn travelling_pill(ui: &mut egui::Ui, halo: &egui::Painter, light: egui::layers::ShapeIdx, top: f32, theme: &Theme) {
    use super::motion::{BASE, FAST, forget, set_value, value};
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    let sel = ctx.data(|d| d.get_temp::<(f32, u64)>(rail_sel_id())).filter(|(_, p)| *p == pass).map(|(y, _)| y - top);
    let base = egui::Id::unique("rc_rail_pill");
    let (y_id, h_id, to_id) = (base.with("y"), base.with("h"), base.with("to"));
    let last = ctx.data(|d| d.get_temp::<f32>(to_id));
    if let (Some(new), Some(old)) = (sel, last) && new != old {
        // Where the pill is now (no retarget): a trip out of view grows in place.
        let at = value(&ctx, y_id, old, BASE);
        if jumps(ui.clip_rect().y_range(), top + at, top + new) {
            forget(&ctx, y_id);
            set_value(&ctx, h_id, 0.0);
        }
    }
    if let Some(y) = sel {
        ctx.data_mut(|d| d.insert_temp(to_id, y));
    }
    let y = value(&ctx, y_id, sel.or(last).unwrap_or(0.0), BASE);
    let h = value(&ctx, h_id, if sel.is_some() { 40.0 } else { 0.0 }, FAST);
    if h < 1.0 {
        return;
    }
    let tk = theme.tokens();
    let pill = Rect::from_min_size(pos2(ui.max_rect().left(), top + y - h / 2.0), vec2(4.0, h));
    if super::light::lit(&tk) && h >= 21.0 {
        let t = pill_t(h);
        // The mockup's `8px 0 24px 4px` and its Gaussian peak, not the literal numbers.
        let near = Rect::from_min_max(pos2(pill.left() + 4.0, pill.top() - 4.0), pos2(pill.left() + 16.0, pill.bottom() + 4.0));
        let glow = |r: Rect, radius: f32, a: f32, blur: f32| super::light::glow(r, radius, tk.accent.gamma_multiply(a * t).additive(), blur);
        // `set` keeps the calling painter's clip, so it goes through the one that added the slot.
        halo.set(light, Shape::Vec(vec![glow(pill, 4.0, 0.45, 12.0), glow(near, 8.0, 0.15, 24.0)]));
    }
    rail_pill(ui.painter(), pill, theme.colors.text.to_color32(), tk.accent);
}

/// Whether a pill trip between two content y's has an end outside the visible `view` (it then grows
/// in place: sliding past tiles nobody can see says nothing).
fn jumps(view: egui::Rangef, from: f32, to: f32) -> bool {
    !view.contains(from) || !view.contains(to)
}

fn pill_t(h: f32) -> f32 {
    ((h - 20.0) / 20.0).clamp(0.0, 1.0)
}

/// A rail tile's corners: `ICON_R` everywhere, the bottom-left tightening to 2 as the pill turns
/// selected (the speech corner, §10).
fn tile_corners(t: f32) -> CornerRadius {
    let r = ICON_R as u8;
    CornerRadius { nw: r, ne: r, se: r, sw: egui::lerp(ICON_R..=2.0, t).round() as u8 }
}

/// Server-bar tooltip: the name in bold, right of the icon; a server's `mark` (verified,
/// partnered, boost level: `icons::guild_mark`) 16 px before it.
fn side_tooltip(resp: &egui::Response, text: &str, mark: Option<Icon>) {
    side_tooltip_with(resp, text, mark, |_| {});
}

/// `side_tooltip` with more under the name (the server tooltip's voice list).
fn side_tooltip_with(resp: &egui::Response, text: &str, mark: Option<Icon>, more: impl FnOnce(&mut egui::Ui)) {
    let mut tip = egui::Tooltip::for_enabled(resp);
    tip.popup = tip.popup.align(egui::RectAlign::RIGHT).align_alternatives(&[]).gap(12.0);
    tip.show(|ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(icon) = mark {
                super::messages::vector_icon(ui, icon, 16.0, ui.visuals().text_color(), ui.visuals().window_fill());
            }
            ui.label(egui::RichText::new(text).family(crate::theme::bold_family()));
        });
        more(ui);
    });
}

fn home_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let c = cx.theme.colors.clone();
    let tk = cx.theme.tokens();
    let selected = cx.state.selected_guild.is_none();
    let (row, icon, resp, morph, h, corner) = icon_slot(ui, "home", (selected, false));
    let corners = tile_corners(corner);
    // The logo itself: a neutral tile with the purple R; hover and selection turn the tile purple
    // (the one place hover is purple).
    let tile = c.surface.to_color32().lerp_to_gamma(tk.accent, morph);
    logo_mark(ui.painter(), icon, corners, tile, tk.accent_ink.lerp_to_gamma(tk.on_accent, morph));
    // Unread DMs have their own tiles under Home; the badge counts friend requests, as Discord's does.
    let dms = cx.state.pending_count() as u32;
    let pop = ping(ui.ctx(), resp.id, dms, false, &cx.state.conn);
    decorate(ui, &c, (row, icon, &resp), (h, corners), (dms, pop));

    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, "Direct messages"));
    side_tooltip(&resp, "Direct messages", None);
    if resp.clicked() {
        cx.state.select_guild(None);
        cx.view.settings_open = false;
    }
}

/// A server icon in `slot`. Once the saved folders are known it can be dragged: onto a gap to
/// move it, onto a server to make a folder, onto a folder to file it (`target` = the drop
/// spot under the pointer). Returns the icon rect.
fn guild_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, badges: &HashMap<Id, (bool, u32)>, slot: Slot, target: &mut Option<Target>) -> Rect {
    let c = cx.theme.colors.clone();
    let Some(index) = cx.state.guilds.iter().position(|g| g.id == id) else { return Rect::NOTHING };
    let g = &cx.state.guilds[index];
    let unavailable = g.unavailable;
    // Unavailable guilds (outage) may arrive with only their id.
    let name = if g.name.is_empty() { "Unavailable server".to_owned() } else { g.name.clone() };
    let selected = cx.state.selected_guild == Some(id);
    let (unread, mentions) = badges.get(&id).copied().unwrap_or_default();
    let mark = icons::guild_mark(&g.features, g.premium_tier);

    let (row, icon, resp, morph, h, corner) = icon_slot(ui, ("guild", id), (selected, unread));
    let corners = tile_corners(corner);
    let drag = dragged(ui.ctx());
    let resp = if cx.state.account.settings.loaded { resp.interact(Sense::drag()) } else { resp };
    if resp.drag_started() {
        egui::DragAndDrop::set_payload(ui.ctx(), GuildDrag(id));
    }
    // Animated icons play on hover (or always).
    let animate = resp.hovered() || cx.settings.animate_others == AnimateMode::Always;
    paint_guild_icon(ui, cx, index, icon, corners, morph, animate);
    if drag == Some(id) {
        // Its place while it is dragged: faded.
        ui.painter().rect_filled(icon, corners, c.guild_bar.to_color32().gamma_multiply(0.7));
    }
    let pop = ping(ui.ctx(), resp.id, mentions, cx.state.is_guild_muted(id), &cx.state.conn);
    decorate(ui, &c, (row, icon, &resp), (h, corners), (mentions, pop));

    // "Rust Workshop, boost level 2".
    let label = mark.map_or_else(|| name.clone(), |(_, what)| format!("{name}, {}", what.to_lowercase()));
    let label = format!("{label}{}", lift::lifted_hint(ui.ctx(), id));
    let was_lifted = lift::is_lifted(ui.ctx(), id);
    lift::server_keys(ui, cx, &resp, icon, id);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
    if let Some(d) = drag {
        let merge = (d != id && matches!(slot, Slot::Top(_))).then_some(GuildDrop::NewFolder { with: id });
        if let Some(t) = zone(ui.ctx().pointer_latest_pos(), icon, slot, merge) {
            *target = Some(t);
        }
    } else {
        let title = if unavailable { format!("{name} (unavailable)") } else { name.clone() };
        side_tooltip_with(&resp, &title, mark.map(|m| m.0), |ui| rail::voice_list(ui, cx, id));
    }
    if resp.clicked() && !was_lifted {
        cx.state.select_guild(Some(id));
        cx.view.settings_open = false;
    }
    resp.context_menu(|ui| dark::menu(ui, cx, |ui, cx| server_menu::guild_menu(ui, cx, id)));
    icon
}

/// "Add a server" (+) under the servers: opens the join / create dialog (server_menu.rs).
fn add_server_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let c = cx.theme.colors.clone();
    let (_, icon, resp, morph, ..) = icon_slot(ui, "add_server", (false, false));
    let fill = tile_fill(ui, &c, morph);
    ui.painter().rect_filled(icon, ICON_R, fill);
    let fg = c.text_muted.to_color32().lerp_to_gamma(crate::theme::applied_tokens(ui.ctx()).positive, morph);
    icons::paint(ui.painter(), Icon::Plus, Rect::from_center_size(icon.center(), Vec2::splat(20.0)), fg, fill);
    if resp.has_focus() {
        ui.painter().rect_stroke(icon.expand(2.0), ICON_R + 2.0, Stroke::new(2.0, crate::theme::applied_tokens(ui.ctx()).focus), egui::StrokeKind::Outside);
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Add a server"));
    side_tooltip(&resp, "Add a server", None);
    if resp.clicked() {
        server_menu::open(cx, super::Modal::JoinServer);
    }
}

/// Marks channels read here and queues their acks (the shell sends them, debounced, when read
/// receipts are on). Also ends a "Mark Unread" pause of automatic acks.
pub(super) fn mark_read(cx: &mut UiCx<'_>, channels: impl IntoIterator<Item = Id>) {
    for ch in channels {
        if cx.state.chat.ack_paused == Some(ch) {
            cx.state.chat.ack_paused = None;
        }
        if let Some(mid) = cx.state.mark_read(ch)
            && cx.settings.send_read_acks
        {
            cx.view.pending_acks.insert(ch, mid);
        }
    }
}

/// `user_menu` on right-click. A click on its VolumeBooster slider keeps it open, so it closes
/// on its own rows only (a submenu's rows keep theirs, as before).
pub(super) fn user_context_menu(resp: &egui::Response, cx: &mut UiCx<'_>, user: Id, guild_id: Option<Id>, at: (egui::Pos2, Align2)) {
    egui::Popup::context_menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        // Discord's voice rows are in it at the top level: about 570 px for a moderator of a member in
        // voice; more rows (plugins, Developer Mode) scroll instead of leaving the window.
        let max = ui.ctx().content_rect().height() - 28.0; // the menu frame adds its margin
        dark::menu(ui, cx, |ui, cx| {
            // An area's ui is only as tall as last frame's contents, and the scroll area takes its height from
            // it: without this the menu stays about as tall as its first frame was (cut at 400 px) and never grows.
            ui.set_max_height(max);
            egui::ScrollArea::vertical().max_height(max).show(ui, |ui| user_menu(ui, cx, user, guild_id, at));
        });
        let clicked = ui.ctx().data_mut(|d| d.remove_temp::<Option<egui::LayerId>>(super::messages::menu_click_id())).flatten();
        if clicked == Some(ui.layer_id()) {
            ui.close();
        }
    });
}

/// A user's menu (member list, voice channel): profile, mention in the open channel, their DM
/// if one exists, and the id. `at` (corner point, corner) places the profile card.
fn user_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id, guild_id: Option<Id>, at: (egui::Pos2, Align2)) {
    menu_setup(ui);
    let text = cx.theme.colors.text.to_color32();
    if menu_item(ui, "Profile", MenuIcon::Glyph("👤"), text) {
        cx.view.open_profile_at(user, guild_id, at);
    }
    if let Some(ch) = cx.state.selected_channel.filter(|&ch| cx.state.can_send(ch))
        && menu_item(ui, "Mention", MenuIcon::Glyph("@"), text)
    {
        let draft = cx.view.drafts.entry(ch).or_default();
        if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
            draft.push(' ');
        }
        draft.push_str(&format!("<@{}> ", user.0));
    }
    // Their camera is on in my call: only what I see changes, as on their tile.
    if let Some(off) = super::call::video_off(cx, user)
        && menu_item(ui, if off { "Enable video" } else { "Disable video" }, MenuIcon::Icon(if off { Icon::Camera } else { Icon::CameraOff }), text)
    {
        super::call::toggle_video(cx, user);
    }
    levels::user_rows(ui, cx, user);
    verify::menu_row(ui, cx, user);
    // Message, Add Friend (friends.rs); Kick / Ban (server_menu.rs).
    super::friends::user_menu_items(ui, cx, user);
    if let Some(g) = guild_id {
        server_menu::member_menu_items(ui, cx, g, user);
    }
    crate::plugins::menus::user_items(ui, cx, user, guild_id, &mut |ui, label, glyph| menu_item(ui, label, MenuIcon::Glyph(glyph), text));
    // Settings > Advanced > Developer Mode.
    let dev = cx.state.account.settings.developer_mode();
    if dev {
        ui.separator();
    }
    if dev && menu_item(ui, "Copy user ID", MenuIcon::Glyph("🆔"), text) {
        ui.ctx().copy_text(user.0.to_string());
    }
}

/// A neutral rail tile (`surface`) that takes the `selected` fill as `morph` goes to 1 (hover and
/// selection, docs/DESIGN.md §10.1). The tint goes on twice: once over an already raised tile it
/// hardly shows, and on light themes it only sinks the tile to the rail's own colour.
fn tile_fill(ui: &egui::Ui, c: &ThemeColors, morph: f32) -> Color32 {
    let (surface, selected) = (c.surface.to_color32(), crate::theme::applied_tokens(ui.ctx()).selected);
    surface.lerp_to_gamma(surface.blend(selected).blend(selected), morph)
}

/// Server icon `index` in `rect`; without one, its initials in semibold `text` on a neutral tile
/// that lifts as `morph` goes to 1 (unavailable servers muted). An animated icon plays while
/// `animate`, showing the static frame while the animation loads.
pub(super) fn paint_guild_icon(ui: &mut egui::Ui, cx: &mut UiCx<'_>, index: usize, rect: Rect, radius: impl Into<CornerRadius> + Copy, morph: f32, animate: bool) {
    let g = &cx.state.guilds[index];
    let unavailable = g.unavailable;
    let text = initials(&g.name);
    let (static_url, anim_url) = (cdn::guild_icon_url(g, ICON_PX, false), cdn::guild_icon_url(g, ICON_PX, true).filter(|_| animate));
    let ctx = ui.ctx().clone();
    let anim_tex = anim_url.and_then(|u| cx.images.get(&ctx, &u, ICON_PX, true));
    let animated = anim_tex.is_some();
    let tex = anim_tex.or_else(|| static_url.as_ref().and_then(|u| cx.images.get(&ctx, u, ICON_PX, false)));
    // A static icon that arrived late fades in over the initials (an animated one replaces it at once).
    let a = match (&tex, &static_url) {
        (Some(_), Some(u)) if !animated => cx.images.fade(&ctx, u),
        (Some(_), _) => 1.0,
        _ => 0.0,
    };
    let c = &cx.theme.colors;
    if a < 1.0 {
        let (fill, fg) = if unavailable {
            (c.surface.to_color32(), c.text_muted.to_color32())
        } else {
            (tile_fill(ui, c, morph), c.text.to_color32())
        };
        ui.painter().rect_filled(rect, radius, fill);
        let size = rect.height() * if text.chars().count() > 2 { 0.33 } else { 0.4 };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, super::semibold(size), fg);
    }
    if let Some(tex) = tex {
        let tint = if unavailable { Color32::from_gray(110) } else { Color32::WHITE };
        egui::Image::from_texture(tex).corner_radius(radius).tint(tint.gamma_multiply(a)).paint_at(ui, rect);
    }
}

/// Title bar: the current location (server, DM or home) centred as a 16 px icon and its name;
/// the inbox button on the right (FEATURES_NOTES §4.5), except under a settings layer.
/// The island's connect ring: peak-end, once.
const RING: f32 = 0.48;

/// RUSTCORD_NAV_DEMO=join:<voice channel id>[,leave]: I join that channel 2 s after start, am
/// connected at 3 s and muted at 4 s; with `leave` I leave at 6 s (local state only, nothing sent).
fn demo_call(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(id) = nav_demo_value("join").and_then(|v| v.parse::<u64>().ok()).map(Id) else { return };
    let (t, leave) = (ctx.input(|i| i.time), nav_demo("leave"));
    if let Some(next) = [2.0, 3.0, 4.0, 6.0].into_iter().find(|s| *s > t) {
        ctx.request_repaint_after(Duration::from_secs_f64(next - t));
    }
    if t >= 2.0 && !(leave && t >= 6.0) {
        cx.state.voice.channel_id = Some(id);
        cx.state.voice.connected = t >= 3.0;
        cx.view.self_mute |= t >= 4.0;
    } else if leave && t >= 6.0 {
        cx.state.voice.channel_id = None;
        cx.state.voice.connected = false;
    }
}

pub fn title_bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    demo_call(ui.ctx(), cx);
    if nav_demo("icons") {
        icons::sheet(ui.ctx(), cx.theme.colors.text_muted.to_color32(), cx.theme.colors.background.to_color32());
    }
    let rect = ui.max_rect();
    if !cx.view.chat_hidden() {
        let pal = super::messages::Pal::new(cx.theme);
        let slot = Rect::from_center_size(pos2(rect.right() - 8.0 - 14.0, rect.center().y), Vec2::splat(28.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| super::inbox::button(ui, cx, &pal));
    }
    // The island takes the place of the label while I am in a call (cross-fade, §8).
    let island = call_island(ui, cx, rect);
    // The label is gone by mid-way (exits faster than entries): the words never overlap.
    if island >= 0.5 {
        return;
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        if island > 0.0 {
            ui.multiply_opacity((1.0 - 2.0 * island).max(0.0));
        }
        location(ui, cx, rect);
    });
}

/// The current location (server, DM or home), centred in `rect`: a 16 px icon and its name.
fn location(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect) {
    let c = cx.theme.colors.clone();
    let muted = c.text_muted.to_color32();
    let guild = cx.state.selected_guild.and_then(|g| cx.state.guilds.iter().position(|x| x.id == g));
    let dm = cx.state.selected_channel.filter(|_| guild.is_none());
    let name = match (guild, dm) {
        (Some(i), _) => cx.state.guilds[i].name.clone(),
        (None, Some(ch)) => cx.state.channel_name(ch),
        (None, None) => "Direct messages".to_owned(),
    };
    // The ui role, 600 (docs/DESIGN.md §10.6).
    let g = one_line(ui, name, super::semibold(cx.theme.font.size - 1.0), muted, rect.width() - 64.0);
    let icon = Rect::from_min_size(pos2(rect.center().x - (24.0 + g.size().x) / 2.0, rect.center().y - 8.0), Vec2::splat(16.0));
    match (guild, dm) {
        (Some(i), _) => paint_guild_icon(ui, cx, i, icon, 4.0, 0.0, false),
        (None, Some(ch)) => {
            dm_avatar_at(ui, cx, ch, icon);
        }
        (None, None) => logo_mark(ui.painter(), icon, SMALL_MARK, c.accent.to_color32(), c.accent_text.to_color32()),
    }
    // The island grows out of this label (`call_island`).
    ui.data_mut(|d| d.insert_temp(egui::Id::unique("rc_location_w"), 24.0 + g.size().x));
    ui.painter().galley(pos2(icon.right() + 8.0, rect.center().y - g.size().y / 2.0), g, muted);
}

/// What the island shows, kept while it fades out after the call ended.
#[derive(Clone)]
struct IslandInfo {
    connected: bool,
    muted: bool,
    channel: Id,
    place: String,
    server: Option<String>,
}

/// The island's width, gliding over BASE only when what it shows changed within the last BASE
/// (state word, channel, whether the server name fits); a CallTimer tick or a window resize
/// changes it at once.
fn island_width(ctx: &egui::Context, key: egui::Id, look: (bool, Id, bool), width: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| {
        let e = d.get_temp_mut_or(key.with("look"), (look, now));
        if e.0 != look {
            *e = (look, now);
        }
        e.1
    });
    if now - since > f64::from(super::motion::secs(ctx, super::motion::BASE)) {
        super::motion::forget(ctx, key.with("w"));
    }
    super::motion::value(ctx, key.with("w"), width, super::motion::BASE)
}

/// Call island (docs/DESIGN.md §8): a pill centred in the title bar while I am in a voice or DM
/// call, over the location label: state, channel, server, mute and disconnect. Returns its
/// opacity (0 when it is not shown), which the label fades against.
fn call_island(ui: &mut egui::Ui, cx: &mut UiCx<'_>, row: Rect) -> f32 {
    let ctx = ui.ctx().clone();
    let key = egui::Id::unique("rc_call_island");
    let in_call = cx.state.voice.channel_id;
    let t = super::motion::anim(&ctx, key, in_call.is_some(), super::motion::BASE, super::motion::BASE * super::motion::OUT);
    let info = match in_call {
        Some(ch) => {
            let guild = cx.state.channels.get(&ch).and_then(|x| x.guild_id).and_then(|g| cx.state.guild(g)).map(|g| g.name.clone());
            let info = IslandInfo { connected: cx.state.voice.connected, muted: cx.view.self_mute || cx.view.self_deaf || super::call::speak_block(cx.state).is_some(), channel: ch, place: cx.state.channel_name(ch), server: guild };
            ctx.data_mut(|d| d.insert_temp(key, info.clone()));
            info
        }
        None => match ctx.data(|d| d.get_temp::<IslandInfo>(key)).filter(|_| t > 0.0) {
            Some(info) => info,
            None => {
                ctx.data_mut(|d| d.remove::<IslandInfo>(key));
                return 0.0;
            }
        },
    };
    let max_w = 420f32.min(row.width() - 240.0);
    if max_w < 160.0 {
        return 0.0;
    }
    let tk = cx.theme.tokens();
    let c = &cx.theme.colors;
    let (text, muted, danger) = (c.text.to_color32(), c.text_muted.to_color32(), c.danger.to_color32());
    let live = in_call.is_some();
    let (word, word_color) = if info.connected { ("Voice connected", tk.positive_text) } else { ("Connecting…", crate::theme::readable_on(tk.attention, tk.raised)) };
    let word_text = crate::plugins::sidebar::call_timer(&ctx, cx.state, word);
    let word_g = one_line(ui, word_text, super::semibold(13.0), word_color, f32::INFINITY);
    let chan_full = one_line(ui, info.place.clone(), super::semibold(14.0), text, f32::INFINITY);
    let server_full = info.server.as_ref().map(|s| one_line(ui, s.clone(), FontId::proportional(12.0), muted, f32::INFINITY));
    // 12 pad, dot, 8, word, 8, channel [6, server], 10, two 24 px buttons 4 apart, 2 pad.
    let fixed = 12.0 + 8.0 + 8.0 + word_g.size().x + 8.0 + 10.0 + 52.0 + 2.0;
    let room = max_w - fixed;
    let server_w = server_full.as_ref().map_or(0.0, |g| 6.0 + g.size().x);
    let show_server = chan_full.size().x + server_w <= room;
    let chan_w = chan_full.size().x.min(room.max(0.0));
    let width = island_width(&ctx, key, (info.connected, info.channel, show_server), (fixed + chan_w + if show_server { server_w } else { 0.0 }).max(160.0));

    // The island grows out of the location label (§7): `full` is where its parts sit; `pill` is how
    // much of it shows now, from the label's width + 24 to `width`.
    let full = Rect::from_center_size(row.center(), vec2(width, 28.0));
    let label_w = ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("rc_location_w"))).unwrap_or(160.0);
    let pill = Rect::from_center_size(row.center(), vec2(egui::lerp((label_w + 24.0)..=width, t), 28.0));
    let to_gap = full.right() - 2.0 - 52.0;
    let unmute = Rect::from_min_size(pos2(to_gap, full.center().y - 12.0), Vec2::splat(24.0));
    let hang = unmute.translate(vec2(28.0, 0.0));
    let place = Rect::from_min_max(full.min, pos2(unmute.left() - 4.0, full.max.y));
    // Connected: the dot blends to green over FAST and pops once (docs/DESIGN.md §7); the first sight just shows it.
    let dot = super::motion::anim(&ctx, key.with("dot"), info.connected, super::motion::FAST, super::motion::FAST);
    let was = ctx.data(|d| d.get_temp::<bool>(key.with("was")));
    ctx.data_mut(|d| d.insert_temp(key.with("was"), info.connected));
    if was == Some(false) && info.connected {
        super::motion::pop(&ctx, key.with("pop"));
        super::motion::pop(&ctx, key.with("ring"));
    }
    let pop = super::motion::popped(&ctx, key.with("pop"));
    let ring = super::motion::shot(&ctx, key.with("ring"), RING);
    let pal = super::messages::Pal::new(cx.theme);
    let mut action = None;
    // The chrome fades in with the growth, the content from 40 % of it.
    ui.scope(|ui| {
        ui.multiply_opacity(t);
        let p = ui.painter().clone();
        let stroke = if tk.mode == crate::theme::Mode::HighContrast { Stroke::new(1.5, muted) } else { Stroke::new(1.0, tk.rule) };
        p.add(super::messages::contact(pill, CornerRadius::same(14), ctx.global_style().visuals.popup_shadow.color));
        p.rect_filled(pill, 14, tk.raised);
        p.rect_stroke(pill, 14, stroke, egui::StrokeKind::Inside);
        super::messages::sheen(&p, pill, 14.0, &tk);
    });
    ui.scope(|ui| {
        ui.multiply_opacity(((t - 0.4) / 0.6).clamp(0.0, 1.0));
        // While the pill grows, its round ends and edge stroke must not show the content's edges.
        let inset = if t < 1.0 { 4.0 } else { 0.0 };
        let p = ui.painter().with_clip_rect(pill.shrink2(vec2(inset, 0.0)).intersect(ui.painter().clip_rect()));

        // The text part is one button: select the call's channel.
        let go = ui.interact(place, ui.make_persistent_id("call_island_place"), Sense::click());
        if go.hovered() && live {
            p.rect_filled(place.intersect(pill), CornerRadius { nw: 14, sw: 14, ne: 4, se: 4 }, tk.hover);
        }
        let mid = full.center().y;
        // The text is laid out for the final width: cut it at the buttons while the pill catches up.
        let q = p.with_clip_rect(place.intersect(p.clip_rect()));
        let dot_at = pos2(full.left() + 12.0 + 4.0, mid);
        if let Some(lin) = ring {
            // One ring from the dot as it turns connected: r 4 -> 12, 70 % -> 0.
            q.circle_stroke(dot_at, egui::lerp(4.0..=12.0, super::motion::ease(lin)), Stroke::new(1.5, tk.positive.gamma_multiply(0.7 * (1.0 - lin))));
        }
        q.circle_filled(dot_at, 4.0 * pop, tk.attention.lerp_to_gamma(tk.positive, dot));
        let mut x = full.left() + 12.0 + 8.0 + 8.0;
        q.galley(pos2(x, mid - word_g.size().y / 2.0), word_g.clone(), word_color);
        x += word_g.size().x + 8.0;
        let chan = if chan_w < chan_full.size().x { one_line(ui, info.place.clone(), super::semibold(14.0), text, chan_w) } else { chan_full.clone() };
        q.galley(pos2(x, mid - chan.size().y / 2.0), chan.clone(), text);
        if let (true, Some(g)) = (show_server, &server_full) {
            q.galley(pos2(x + chan.size().x + 6.0, mid - g.size().y / 2.0), g.clone(), muted);
        }
        if live {
            let name = match &info.server {
                Some(s) => format!("{}, {}, {s}", word, info.place),
                None => format!("{}, {}", word, info.place),
            };
            go.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if go.has_focus() {
                super::messages::focus_ring(ui, &pal, place, 14.0);
            }
            if go.on_hover_text(format!("Open {}", info.place)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                action = Some(false);
            }
        }

        // Mute and disconnect: 24 px round buttons, 16 px icons.
        let mic = ui.interact(unmute, ui.make_persistent_id("call_island_mute"), Sense::click());
        let r = super::motion::pressed(&mic, unmute);
        // Muting draws the slash from its top end while the danger tint comes in (§7).
        let slash = super::motion::anim(&ctx, key.with("slash"), info.muted, super::motion::FAST, super::motion::FAST * super::motion::OUT);
        let fill = if slash > 0.0 { danger.gamma_multiply(0.12 * slash) } else if mic.hovered() { tk.hover } else { Color32::TRANSPARENT };
        p.circle_filled(r.center(), r.width() / 2.0, fill);
        icons::paint_slashed(&p, Icon::Mic, Rect::from_center_size(r.center(), Vec2::splat(16.0)), text.lerp_to_gamma(danger, slash), tk.raised.blend(fill), slash);
        let tip = if info.muted { "Unmute" } else { "Mute" };
        mic.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
        if mic.has_focus() {
            super::messages::focus_ring(ui, &pal, unmute, 12.0);
        }
        if live && mic.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            action = Some(true);
        }

        let end = ui.interact(hang, ui.make_persistent_id("call_island_end"), Sense::click());
        let r = super::motion::pressed(&end, hang);
        let hot = end.hovered() || end.has_focus();
        let (fill, fg) = if hot { (tk.danger_fill, tk.danger_label) } else { (Color32::TRANSPARENT, danger) };
        p.circle_filled(r.center(), r.width() / 2.0, fill);
        icons::paint(&p, Icon::Hangup, Rect::from_center_size(r.center(), Vec2::splat(16.0)), fg, tk.raised.blend(fill));
        end.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Disconnect"));
        if end.has_focus() {
            super::messages::focus_ring(ui, &pal, hang, 12.0);
        }
        if live && end.on_hover_text("Disconnect").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            cx.cmd.send(Command::LeaveVoice);
        }
    });
    match action {
        Some(false) => {
            cx.state.select_channel(info.channel);
            cx.view.settings_open = false;
        }
        Some(true) => super::call::toggle_mute(cx, true),
        None => {}
    }
    t
}

/// Channel-list card: the sidebar colour with a 12 px top-left corner over the server-bar
/// colour, and a hairline along its top and left edges that follows the corner.
pub fn paint_card(p: &egui::Painter, rect: Rect, c: &ThemeColors) {
    const R: f32 = 12.0;
    p.rect_filled(rect, CornerRadius { nw: R as u8, ..Default::default() }, c.sidebar.to_color32());
    let corner = rect.left_top() + Vec2::splat(R);
    let mut pts = vec![pos2(rect.left() + 0.5, rect.bottom())];
    pts.extend((0..=8).map(|i| corner + (R - 0.5) * Vec2::angled(PI + FRAC_PI_2 * i as f32 / 8.0)));
    pts.push(pos2(rect.right(), rect.top() + 0.5));
    p.add(Shape::line(pts, line(c)));
}

/// The tile corners of the 16 px mark (title bars): 4, and the speech corner 1.
pub(super) const SMALL_MARK: CornerRadius = CornerRadius { nw: 4, ne: 4, se: 4, sw: 1 };

/// Rustcord's mark (assets/logo.svg, §11): `tile` with `corners`, the R in `glyph`, its counter
/// cut in `tile`. Below 32 px the bolder small R (logo-small.svg).
pub(super) fn logo_mark(p: &egui::Painter, rect: Rect, corners: CornerRadius, tile: Color32, glyph: Color32) {
    let k = rect.width() / 512.0;
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * k;
    let area = |(x0, y0, x1, y1): (f32, f32, f32, f32)| Rect::from_min_max(at(x0, y0), at(x1, y1));
    let r = |v: f32| (v * k).round() as u8;
    // Per size: bowl, stem and counter rects, the bowl's and the counter's round-off, the leg.
    let (bowl, stem, counter, (outer, hole), leg) = if rect.width() < 32.0 {
        ((124.0, 104.0, 372.0, 296.0), (124.0, 104.0, 204.0, 408.0), (204.0, 184.0, 292.0, 216.0), (96.0, 16.0), [(187.71, 260.0), (283.71, 260.0), (400.0, 408.0), (304.0, 408.0)])
    } else {
        ((136.0, 112.0, 368.0, 292.0), (136.0, 112.0, 204.0, 400.0), (204.0, 180.0, 300.0, 224.0), (90.0, 22.0), [(200.67, 256.0), (284.67, 256.0), (394.0, 400.0), (310.0, 400.0)])
    };
    p.rect_filled(rect, corners, tile);
    p.rect_filled(area(bowl), CornerRadius { nw: r(48.0), ne: r(outer), se: r(outer), sw: 0 }, glyph);
    p.rect_filled(area(stem), CornerRadius { nw: r(48.0), ..Default::default() }, glyph);
    p.add(Shape::convex_polygon(leg.iter().map(|&(x, y)| at(x, y)).collect(), glyph, Stroke::NONE));
    p.rect_filled(area(counter), CornerRadius { ne: r(hole), se: r(hole), ..Default::default() }, tile);
}

/// Up to three initials for an icon placeholder ("Rust Workshop" -> "RW").
fn initials(name: &str) -> String {
    let s: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(3).collect();
    if s.is_empty() { "?".into() } else { s }
}

/// Count badge (`danger_fill` pill, badge role 11/700) whose right edge is centred vertically on
/// `right_center`. `ring` draws a 4 px outline in the background color so the badge stands out
/// on top of icons. Returns the badge width.
pub(super) fn badge(ui: &egui::Ui, c: &ThemeColors, right_center: egui::Pos2, count: u32, ring: Option<Color32>) -> f32 {
    badge_with(ui, c, right_center, count, ring, None)
}

/// `badge` with its digits rolling from the count `roll.0` at eased `roll.1` (0 -> 1): the old number
/// leaves 6 px up, the new one rises 6 px in, both cut to the pill; the box has the new width at once.
fn badge_with(ui: &egui::Ui, c: &ThemeColors, right_center: egui::Pos2, count: u32, ring: Option<Color32>, roll: Option<(u32, f32)>) -> f32 {
    let tk = crate::theme::Tokens::new(c);
    let text = |n: u32| if n > 99 { "99+".to_owned() } else { n.to_string() };
    let galley = ui.painter().layout_no_wrap(text(count), bold(11.0), tk.danger_label);
    let h = 16.0;
    let w = (galley.size().x + 8.0).max(h);
    let rect = Rect::from_min_max(pos2(right_center.x - w, right_center.y - h / 2.0), pos2(right_center.x, right_center.y + h / 2.0));
    if let Some(ring) = ring {
        ui.painter().rect_filled(rect.expand(4.0), CornerRadius::same(12), ring);
    }
    ui.painter().rect_filled(rect, CornerRadius::same(8), tk.danger_fill);
    match roll {
        Some((from, e)) => {
            let p = ui.painter().with_clip_rect(rect.intersect(ui.painter().clip_rect()));
            let old = ui.painter().layout_no_wrap(text(from), bold(11.0), tk.danger_label);
            p.galley_with_override_text_color(rect.center() - old.size() / 2.0 - vec2(0.0, 6.0 * e), old, tk.danger_label.gamma_multiply(1.0 - e));
            p.galley_with_override_text_color(rect.center() - galley.size() / 2.0 + vec2(0.0, 6.0 * (1.0 - e)), galley, tk.danger_label.gamma_multiply(e));
        }
        None => ui.painter().galley(rect.center() - galley.size() / 2.0, galley, tk.danger_label),
    }
    w
}

/// Hairline between panel areas (the `rule` token; the message view's header border too).
pub(super) fn line(c: &ThemeColors) -> Stroke {
    Stroke::new(1.0, crate::theme::Tokens::new(c).rule)
}

/// One muted meta-size line (empty states), centred near the top of the area.
pub(super) fn empty_state(ui: &mut egui::Ui, cx: &UiCx<'_>, top: f32, text: &str) -> egui::Response {
    ui.add_space(top);
    let size = cx.theme.font.size - 2.0;
    // The muted text of the visuals: `text_muted`, or a themed profile's (cosmetics::theme_visuals).
    ui.vertical_centered(|ui| ui.label(egui::RichText::new(text).size(size).color(ui.visuals().weak_text_color())))
        .inner
}

/// `super::avatar_at` with the colored-initial placeholder for users (`who` = id, name).
pub(super) fn user_avatar_at(ui: &mut egui::Ui, images: &mut ImageCache, url: &str, rect: Rect, animate: bool, opacity: f32, who: (Id, &str)) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.multiply_opacity(opacity);
    super::images::avatar(&mut child, images, url, rect.width(), animate, Some(who));
}

/// (radius, ring, inset) of an avatar's status dot: 10 px on 32 px, 8 px on 24 px, cut out by a
/// 3 px ring; 16 px with a 6 px ring, 4 px in, on the 80 px profile avatar.
fn dot_metrics(avatar: Rect) -> (f32, f32, f32) {
    if avatar.width() >= 80.0 { (8.0, 6.0, 4.0) } else { (avatar.width() / 6.4, 3.0, 0.0) }
}

/// Status icon on the bottom-right of an avatar, cut out of it by a ring in the background
/// color `ring`. Returns the icon's rect (status tooltips).
pub(super) fn status_dot(p: &egui::Painter, avatar: Rect, presence: Presence, c: &ThemeColors, ring: Color32) -> Rect {
    let (center, r) = dot_ring(p, avatar, ring);
    paint_status(p, center, r, presence, c, ring);
    Rect::from_center_size(center, Vec2::splat(2.0 * r))
}

/// The ring that cuts an avatar's status icon out of it; returns the icon's centre and radius.
fn dot_ring(p: &egui::Painter, avatar: Rect, ring: Color32) -> (egui::Pos2, f32) {
    let (r, cut, inset) = dot_metrics(avatar);
    let center = avatar.right_bottom() - Vec2::splat(r + inset);
    p.circle_filled(center, r + cut, ring);
    (center, r)
}

/// Status icon of radius `r` with its cut-outs in `bg`: online a dot, idle a crescent, do not
/// disturb a bar, offline (and invisible) a ring.
pub(super) fn paint_status(p: &egui::Painter, center: egui::Pos2, r: f32, presence: Presence, c: &ThemeColors, bg: Color32) {
    p.circle_filled(center, r, presence_color(presence, c));
    match presence {
        Presence::Online => {}
        Presence::Idle => {
            p.circle_filled(center - Vec2::splat(r / 2.0), r * 0.75, bg);
        }
        Presence::Dnd => {
            p.rect_filled(Rect::from_center_size(center, vec2(r * 1.5, r * 0.5)), r * 0.25, bg);
        }
        Presence::Offline => {
            p.circle_filled(center, r / 2.0, bg);
        }
    }
}

/// `status_dot` of a user (mine: my status); while they stream (`is_streaming`) a `live` dot with
/// a play triangle cut out, else a phone while they are online only on mobile. Returns the
/// icon's rect.
pub(super) fn user_dot(p: &egui::Painter, avatar: Rect, state: &AppState, user: Id, c: &ThemeColors, ring: Color32) -> Rect {
    if is_streaming(state, user) {
        let (center, r) = dot_ring(p, avatar, ring);
        p.circle_filled(center, r, crate::theme::Tokens::new(c).live);
        // Centred on its centroid, like a play button.
        let tri = [vec2(-0.4, -0.55), vec2(0.6, 0.0), vec2(-0.4, 0.55)].map(|v| center + v * r);
        p.add(Shape::convex_polygon(tri.to_vec(), ring, Stroke::NONE));
        return Rect::from_center_size(center, Vec2::splat(2.0 * r));
    }
    let presence = user_presence(state, user);
    if presence != Presence::Online || !state.presence_of(user).is_some_and(|x| x.mobile) {
        return status_dot(p, avatar, presence, c, ring);
    }
    let (r, cut, inset) = dot_metrics(avatar);
    let size = vec2(2.0 * r, 3.0 * r);
    let phone = Rect::from_min_size(avatar.right_bottom() - size - Vec2::splat(inset), size);
    p.rect_filled(phone.expand(cut), r * 0.4 + cut, ring);
    p.rect_filled(phone, r * 0.4, presence_color(presence, c));
    // The screen; the strip left below it is the phone's chin.
    p.rect_filled(Rect::from_min_max(phone.min + vec2(r * 0.4, r * 0.4), phone.max - vec2(r * 0.4, r * 0.8)), 0.0, ring);
    phone
}

/// A user's status: mine from my chosen status and the connection, anyone else's from the
/// gateway's presences (offline when unknown).
pub(super) fn user_presence(state: &AppState, user: Id) -> Presence {
    if state.me.as_ref().is_some_and(|m| m.id == user) { my_presence(state) } else { state.presence(user) }
}

/// "Online", "Idle", "Do not disturb", "Offline".
pub(super) fn presence_label(p: Presence) -> &'static str {
    match p {
        Presence::Online => "Online",
        Presence::Idle => "Idle",
        Presence::Dnd => "Do not disturb",
        Presence::Offline => "Offline",
    }
}

/// Whether a user is live on Twitch / YouTube (their shown activity is a stream, type 1) and not
/// offline: their dot turns `live` and their status word is "Streaming", as in Discord.
pub(super) fn is_streaming(state: &AppState, user: Id) -> bool {
    user_presence(state, user) != Presence::Offline && crate::activity::activity_of(state, user).is_some_and(|a| a.kind == 1)
}

/// `presence_label` of a user's status, or "Streaming" while they stream (status tooltips).
pub(super) fn user_presence_label(state: &AppState, user: Id) -> &'static str {
    if is_streaming(state, user) { "Streaming" } else { presence_label(user_presence(state, user)) }
}

/// A status I can pick, as the status menu names it.
pub(super) fn status_label(s: UserStatus) -> &'static str {
    if s == UserStatus::Invisible { "Invisible" } else { presence_label(s.presence()) }
}

/// A status line: what leads it and text (a unicode emoji leads it).
pub(super) type StatusText = (Option<Lead>, String);

/// The image leading a status line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lead {
    /// A custom emoji, drawn as an image.
    Emoji(Id),
    /// An activity (its type): its icon, and the text after the verb is bold.
    Activity(u8),
}

/// What shows under a name: the custom status, else the activity ("Playing X").
pub(super) fn status_text(custom: Option<&CustomStatus>, activity: Option<&Activity>) -> Option<StatusText> {
    if let Some(cs) = custom {
        let emoji = cs.emoji.as_ref();
        let image = emoji.and_then(|e| e.id);
        let unicode = emoji.filter(|e| e.id.is_none()).and_then(|e| e.name.as_deref());
        let text = [unicode, cs.text.as_deref()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        if image.is_some() || !text.is_empty() {
            return Some((image.map(Lead::Emoji), text));
        }
    }
    activity.map(|a| (Some(Lead::Activity(a.kind)), a.label()))
}

/// The whole status line with `:shortcode:`s for the emoji `paint_status_text` leaves out, when
/// it left one out (the tooltip of the line's row).
pub(super) fn status_tooltip(ui: &egui::Ui, (_, text): &StatusText) -> Option<String> {
    super::messages::missing_emoji(ui, text)?;
    let mut text = text.clone();
    while let Some((range, code)) = super::messages::missing_emoji(ui, &text) {
        text.replace_range(range, &format!(":{code}:"));
    }
    Some(text)
}

/// `status_text` of a user; mine uses my own custom status and game. None while offline.
pub(super) fn user_status_text(state: &AppState, user: Id) -> Option<StatusText> {
    let activity = crate::activity::activity_of(state, user);
    if state.me.as_ref().is_some_and(|m| m.id == user) {
        return status_text(state.chat.my_custom_status.as_ref(), activity.as_deref());
    }
    status_text(state.presence_of(user)?.custom_status.as_ref(), activity.as_deref())
}

/// Paints a status line in `format` with its top-left at `pos`, wrapped to `max_rows` (cut with
/// "…") at `max_w`. Its emoji (a custom one as a static image, or the unicode one leading it) is
/// `emoji_side` px (Discord: 16 in rows, 20 in the profile bubble): at text size the monochrome
/// glyphs blur into dots. It is centred on the first text row and overhangs it evenly. A unicode
/// emoji the fonts can't draw (e.g. 🦀) is left out of these short lines (`status_tooltip` names
/// it). Returns the painted rect.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_status_text(
    ui: &egui::Ui,
    images: &mut ImageCache,
    pos: egui::Pos2,
    (emoji, text): &StatusText,
    format: egui::TextFormat,
    emoji_side: f32,
    max_w: f32,
    max_rows: usize,
) -> Rect {
    let color = format.color;
    let row_h = ui.fonts_mut(|f| f.row_height(&format.font_id));
    // Activity icons at text size: they are line art, not stand-ins for coloured emoji.
    let side = if matches!(emoji, Some(Lead::Activity(_))) { (row_h * 0.85).round() } else { emoji_side };
    let lead = if emoji.is_some() { side + 4.0 } else { 0.0 };
    let mut text = text.clone();
    while let Some((range, _)) = super::messages::missing_emoji(ui, &text) {
        let end = if text[range.end..].starts_with(' ') { range.end + 1 } else { range.end };
        text.replace_range(range.start..end, "");
    }
    let format = egui::TextFormat { valign: egui::Align::Center, ..format };
    let first = text.split(' ').next().unwrap_or_default();
    let uni = if emojis::get(first).is_some() { first.len() } else { 0 };
    let mut job = egui::text::LayoutJob { break_on_newline: false, ..Default::default() };
    if uni > 0 {
        // Body text color, not the muted line color: the emoji stands in for a coloured one.
        let color = ui.visuals().text_color();
        job.append(&text[..uni], lead, egui::TextFormat { font_id: FontId::proportional(emoji_side), color, ..format.clone() });
    }
    let (body, x) = (&text[uni..], if uni == 0 { lead } else { 0.0 });
    match emoji {
        Some(Lead::Activity(kind)) if let Some(name) = body.strip_prefix(Activity::verb(*kind)) => {
            job.append(Activity::verb(*kind), x, format.clone());
            let font_id = FontId::new(format.font_id.size, crate::theme::bold_family());
            job.append(name, 0.0, egui::TextFormat { font_id, ..format });
        }
        _ => job.append(body, x, format),
    }
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(lead + 1.0), max_rows, break_anywhere: max_rows == 1, overflow_character: Some('…') };
    let g = ui.painter().layout_job(job);
    // The first row's centre stays where a plain text row's would be.
    let first_h = g.rows.first().map_or(row_h, |r| r.rect().height());
    let at = pos - vec2(0.0, (first_h - row_h) / 2.0);
    let mut painted = Rect::from_min_size(at, g.size());
    if let Some(lead) = emoji {
        let icon = Rect::from_min_size(at + vec2(0.0, (first_h - side) / 2.0), Vec2::splat(side));
        match lead {
            Lead::Emoji(id) => {
                let px = (side * ui.ctx().pixels_per_point()).ceil() as u32;
                if let Some(tex) = images.get(ui.ctx(), &cdn::emoji_url(*id, false, px), px, false) {
                    egui::Image::from_texture(tex).paint_at(ui, icon);
                }
            }
            Lead::Activity(kind) => icons::paint(ui.painter(), icons::activity(*kind), icon, color, Color32::TRANSPARENT),
        }
        painted = painted.union(icon);
    }
    ui.painter().galley(at, g, color);
    painted
}

// ---------------------------------------------------------------------------

pub(in crate::ui) mod channels;
mod dark;
mod dms;
pub(in crate::ui) mod levels;
mod verify;
mod lift;
mod panel;
mod rail;

/// The channel list card (`channels::channel_list`), in the dark palette of a dark sidebar.
pub fn channel_list(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    dark::scope(ui, cx, true, channels::channel_list);
}

/// The floating user panel (`panel::user_panel`), likewise.
pub fn user_panel(ctx: &egui::Context, cx: &mut UiCx<'_>, width: f32, shift: f32) {
    dark::panel(ctx, cx, |cx| panel::user_panel(ctx, cx, width, shift));
    // A dialog is drawn with the real theme, outside the rail's dark scope.
    verify::show(ctx, cx);
}
pub(crate) use panel::pill_fill;
pub(super) use channels::events::create as create_event;
pub(super) use channels::{folding, listed_channels, open_channel, reveal, row_fills};
pub(super) use dms::{dm_avatar_at, listed_dms, name_and_status};
pub(super) use dark::menu as dark_menu;
pub(super) use panel::{demo_status, my_presence, toggle_voice, user_panel_height};
use channels::{Plate, row_chrome, row_text_color};
use dms::dm_list;
use panel::user_panel_space;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_width_glides_only_for_a_new_look() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique("island_test");
        let at = |t: f64, look: (bool, Id, bool), w: f32| {
            let mut v = 0.0;
            let mut out = ctx.run_ui(egui::RawInput { time: Some(t), ..Default::default() }, |ui| v = island_width(ui.ctx(), key, look, w));
            out.textures_delta.clear();
            v
        };
        let (a, b) = ((false, Id(1), true), (true, Id(1), true));
        assert_eq!(at(0.0, a, 200.0), 200.0);
        assert_eq!(at(1.0, a, 207.0), 207.0, "a timer tick: at once");
        assert_eq!(at(2.0, b, 237.0), 207.0, "a new look starts from where it is");
        let mid = at(2.1, b, 237.0);
        assert!(mid > 207.0 && mid < 237.0);
        assert_eq!(at(2.5, b, 237.0), 237.0);
        assert_eq!(at(3.0, b, 244.0), 244.0, "later changes are at once again");
    }

    #[test]
    fn badges_pop_only_for_new_unmuted_mentions() {
        assert!(pops(Some(1), 2, false, 5.0, 5.0));
        assert!(!pops(None, 2, false, 5.0, 5.0), "first sight");
        assert!(!pops(Some(2), 2, false, 5.0, 5.0), "same count");
        assert!(!pops(Some(3), 2, false, 5.0, 5.0), "going down");
        assert!(!pops(Some(1), 2, true, 5.0, 5.0), "muted");
        assert!(!pops(Some(1), 2, false, 1.0, 5.0), "the connection just changed");
        assert!(!pops(Some(1), 2, false, 5.0, 0.5), "popped a moment ago");
    }

    #[test]
    fn a_trip_out_of_view_grows_in_place() {
        let view = egui::Rangef::new(0.0, 100.0);
        assert!(!jumps(view, 10.0, 90.0));
        assert!(jumps(view, 10.0, 190.0));
        assert!(jumps(view, -20.0, 50.0));
    }

    #[test]
    fn badge_digits_roll_only_between_shown_counts() {
        assert!(rolls(Some(1), 2));
        assert!(!rolls(None, 2), "first sight");
        assert!(!rolls(Some(0), 1), "appearing");
        assert!(!rolls(Some(2), 0), "going away");
        assert!(!rolls(Some(3), 3), "same count");
    }

    #[test]
    fn initials_of_names() {
        assert_eq!(initials("Rust Workshop"), "RW");
        assert_eq!(initials("  egui  fans club  extra "), "efc");
        assert_eq!(initials("Ünïcode"), "Ü");
        assert_eq!(initials("   "), "?");
    }

    #[test]
    fn drop_zones_around_an_icon() {
        let icon = Rect::from_min_size(pos2(16.0, 100.0), Vec2::splat(ICON));
        let at = |y: f32, slot, merge| zone(Some(pos2(30.0, y)), icon, slot, merge).map(|t| (t.to, t.line, t.ring.is_some()));
        let merge = Some(GuildDrop::NewFolder { with: Id(9) });
        // Top-level: edges insert before / after (the line in the gap), the middle merges.
        assert_eq!(at(97.0, Slot::Top(2), merge), Some((GuildDrop::Top(2), Some(96.0), false)));
        assert_eq!(at(138.0, Slot::Top(2), merge), Some((GuildDrop::Top(3), Some(144.0), false)));
        assert_eq!(at(120.0, Slot::Top(2), merge), Some((GuildDrop::NewFolder { with: Id(9) }, None, true)));
        assert_eq!(at(120.0, Slot::Top(2), None), None);
        assert_eq!(at(150.0, Slot::Top(2), merge), None);
        // In a folder: halves.
        assert_eq!(at(110.0, Slot::Child(7, 1), None), Some((GuildDrop::Folder { id: 7, index: 1 }, Some(96.0), false)));
        assert_eq!(at(130.0, Slot::Child(7, 1), None), Some((GuildDrop::Folder { id: 7, index: 2 }, Some(144.0), false)));
        assert_eq!(zone(None, icon, Slot::Top(0), merge).map(|t| t.to), None);
    }

    #[test]
    fn streams_read_as_streaming() {
        use crate::model::{GatewayEvent, UserPresence};
        let mut s = AppState::default();
        let with = |status, kind| UserPresence { status, activity: Some(Activity { kind, name: "Twitch".into(), rich: None }), ..Default::default() };
        let list = vec![(Id(1), with(Presence::Online, 1)), (Id(2), with(Presence::Idle, 1)), (Id(3), with(Presence::Online, 0)), (Id(4), with(Presence::Offline, 1))];
        s.apply_gateway(GatewayEvent::PresenceUpdate(list), None);
        assert_eq!(user_presence_label(&s, Id(1)), "Streaming");
        assert_eq!(user_presence_label(&s, Id(2)), "Streaming");
        assert_eq!(user_presence_label(&s, Id(3)), "Online");
        assert_eq!(user_presence_label(&s, Id(4)), "Offline");
        assert_eq!(user_presence_label(&s, Id(5)), "Offline");
    }
}
