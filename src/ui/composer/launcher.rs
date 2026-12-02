//! The app launcher: a button beside the message box that opens a list of the apps whose commands
//! may run in this channel (the ones I use most first, then the rest by name); a click on an app
//! lists its commands, a click on a command picks it in the box with its fields open, as if it
//! had been typed. The command index is fetched when the launcher is opened (once per server, DM
//! and my own apps), never on hover. Esc or a click outside closes it.
//! Not built: an app's Activity entry point ("Launch"), which needs the Activity launch route.
//! OWNERSHIP: composer engineer.

use super::commands::{self, Hit, Place};
use super::AC_ROW_H;
use crate::backend::IndexApp;
use crate::config::CommandUse;
use crate::model::Id;
use crate::state::AppState;
use crate::ui::messages::{menu_setup, small_button, Pal};
use crate::ui::{one_line, UiCx};
use egui::{pos2, vec2, Color32, FontId, Rect, RectAlign, ScrollArea, Sense, Stroke, Vec2};

const WIDTH: f32 = 340.0;
const MAX_H: f32 = 380.0;
const HEAD_H: f32 = 26.0;
const ICON: f32 = 24.0;
/// Apps listed under "Most used".
const MAX_USED: usize = 5;

/// One app and the commands of it that may run here, most-run first.
#[derive(Debug, Clone)]
pub(super) struct AppRow {
    pub app: IndexApp,
    pub commands: Vec<Hit>,
}

/// What the launcher lists.
#[derive(Debug, Default)]
pub(super) struct Listing {
    /// The apps whose commands I ran most (at most `MAX_USED`).
    pub used: Vec<AppRow>,
    /// Every other app, by name.
    pub rest: Vec<AppRow>,
}

impl Listing {
    fn find(&self, id: Id) -> Option<&AppRow> {
        self.used.iter().chain(&self.rest).find(|r| r.app.id == id)
    }

    fn is_empty(&self) -> bool {
        self.used.is_empty() && self.rest.is_empty()
    }
}

/// The apps with at least one slash command that may run in `ch`; `uses` (most-run first) decides
/// who is under "Most used" and the order of each app's commands.
pub(super) fn listing(state: &AppState, ch: Id, uses: &[CommandUse]) -> Listing {
    let place = Place::of(state, ch);
    let mut rows: Vec<AppRow> = Vec::new();
    // Every command id with its app, slash and message ones, to find the app of a use.
    let mut owner: Vec<(Id, Id)> = Vec::new();
    for index in &state.channel_commands(ch).ready {
        owner.extend(index.commands.iter().chain(&index.messages).chain(&index.users).map(|c| (c.id, c.app)));
        for c in index.commands.iter().filter(|c| place.allows(c, index.app(c.app))) {
            let app = index.app(c.app);
            let at = match rows.iter().position(|r| r.app.id == c.app) {
                Some(at) => at,
                None => {
                    rows.push(AppRow { app: app.cloned().unwrap_or(IndexApp { id: c.app, ..Default::default() }), commands: Vec::new() });
                    rows.len() - 1
                }
            };
            if !rows[at].commands.iter().any(|h| h.slash.id == c.id && h.slash.path == c.path) {
                rows[at].commands.push(Hit { slash: c.clone(), app: app.cloned() });
            }
        }
    }
    rows.sort_by_key(|r| r.app.name.to_lowercase());
    for r in &mut rows {
        r.commands.sort_by_key(|h| h.slash.display().to_lowercase());
        commands::most_run_first(&mut r.commands, uses);
    }
    let mut order: Vec<Id> = Vec::new();
    for u in uses {
        let app = owner.iter().find(|(id, _)| *id == u.id).map(|(_, app)| *app);
        if let Some(app) = app.filter(|a| !order.contains(a) && rows.iter().any(|r| r.app.id == *a)) {
            order.push(app);
        }
        if order.len() == MAX_USED {
            break;
        }
    }
    let used = order.iter().filter_map(|id| rows.iter().position(|r| r.app.id == *id).map(|at| rows.remove(at))).collect();
    Listing { used, rest: rows }
}

/// Four rounded squares, the launcher's icon.
pub(super) fn paint_apps(p: &egui::Painter, r: Rect, color: Color32, _: &Pal) {
    // Outlined like the GIF badge and the smiley beside it; four filled squares read heavier.
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        p.rect_stroke(Rect::from_center_size(r.center() + vec2(dx, dy) * 4.5, Vec2::splat(7.0)), 2, Stroke::new(1.5, color), egui::StrokeKind::Inside);
    }
}

fn page_id(button: egui::Id) -> egui::Id {
    button.with("launcher_app")
}

/// What the user did in the popup this pass.
enum Step {
    /// Opened an app's page.
    Open(Id),
    /// Back to the list of apps.
    Back,
    /// Picked a command.
    Run(Box<Hit>),
    /// "Try again" after a failed load.
    Retry,
}

/// The popup of `button` (the click that opens it also asks for the index, once). `edit_id` is the
/// message box a picked command goes into.
pub(super) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>, pal: &Pal, button: &egui::Response, ch: Id, edit_id: egui::Id, gap: f32) {
    let page = page_id(button.id);
    if button.clicked() {
        // The user's own click is what asks; hovering never does.
        commands::fetch(cx, ch, false);
        ctx.data_mut(|d| d.remove::<Id>(page));
    }
    let open = egui::Popup::menu(button).align(RectAlign::TOP_START).gap(gap).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_setup(ui);
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let list = listing(cx.state, ch, &uses(ctx, cx));
        // Offline demo (`RUSTCORD_MSG_DEMO=slash-launcher-app`): the page of the app with id 20 stands open.
        let demo = (std::env::var_os("RUSTCORD_OFFLINE").is_some() && std::env::var("RUSTCORD_MSG_DEMO").is_ok_and(|v| v.split(',').any(|x| x == "slash-launcher-app"))).then_some(Id(20));
        let open = ctx.data(|d| d.get_temp::<Id>(page)).or(demo).and_then(|id| list.find(id));
        let step = match open {
            Some(row) => app_page(ui, pal, row),
            None => overview(ui, cx, pal, ch, &list),
        };
        match step {
            Some(Step::Open(id)) => ctx.data_mut(|d| {
                d.insert_temp(page, id);
            }),
            Some(Step::Back) => ctx.data_mut(|d| {
                d.remove_temp::<Id>(page);
            }),
            Some(Step::Retry) => commands::fetch(cx, ch, true),
            Some(Step::Run(hit)) => {
                commands::accept(ctx, cx, ch, edit_id, &hit);
                ui.close();
            }
            None => {}
        }
    })
    .is_some();
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
}

fn open_id() -> egui::Id {
    egui::Id::unique("rc_launcher_open")
}

/// The launcher stands open (as of the last pass), for its button's on state.
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(open_id())).unwrap_or(false)
}

fn heading(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, HEAD_H), Sense::hover());
    let g = one_line(ui, text, FontId::new(pal.meta(), crate::theme::semibold_family()), pal.muted, WIDTH - 24.0);
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0 + 2.0), g, pal.muted);
}

fn paint_row(ui: &egui::Ui, pal: &Pal, resp: &egui::Response, rect: Rect) {
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, pal.radius, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, pal.radius, Stroke::new(1.5, pal.tk.focus), egui::StrokeKind::Inside);
    }
}

/// The list of apps, or one line saying why there is none.
fn overview(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, list: &Listing) -> Option<Step> {
    heading(ui, pal, "Apps");
    if list.is_empty() {
        let c = cx.state.channel_commands(ch);
        let (text, retry) = if c.loading {
            ("Loading apps…", false)
        } else if c.failed.is_some() {
            ("Could not load apps", true)
        } else {
            if cx.state.channels.get(&ch).is_some_and(|c| c.guild_id.is_some()) { ("No apps here. Add an app to this server to use its commands.", false) } else { ("No apps here. Apps you add to your account show up in DMs.", false) }
        };
        let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, AC_ROW_H + 8.0), Sense::hover());
        let g = one_line(ui, text, FontId::proportional(pal.size), pal.muted, WIDTH - 24.0 - if retry { 96.0 } else { 0.0 });
        let end = rect.left() + 8.0 + g.size().x;
        ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, pal.muted);
        if retry {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(end + 12.0, rect.center().y - 12.0), vec2(90.0, 24.0))));
            return small_button(&mut child, pal, "Try again", pal.text).clicked().then_some(Step::Retry);
        }
        return None;
    }
    let mut step = None;
    ScrollArea::vertical().id_salt("rc_launcher_apps").max_height(MAX_H).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for (title, rows) in [("Most used", &list.used), ("Installed", &list.rest)].into_iter().filter(|(_, r)| !r.is_empty()) {
            // Without any used app the one list needs no second heading.
            if !list.used.is_empty() {
                heading(ui, pal, title);
            }
            for row in rows {
                let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH, AC_ROW_H), Sense::click());
                let name = if row.app.name.is_empty() { "App" } else { row.app.name.as_str() };
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if resp.clicked() {
                    step = Some(Step::Open(row.app.id));
                }
                paint_row(ui, pal, &resp, rect);
                let icon = Rect::from_center_size(pos2(rect.left() + 8.0 + ICON / 2.0, rect.center().y), Vec2::splat(ICON));
                commands::app_icon(ui, cx, pal, &row.app, icon);
                let x = icon.right() + 10.0;
                let n = row.commands.len();
                let count = ui.painter().layout_no_wrap(format!("{n} command{}", if n == 1 { "" } else { "s" }), FontId::proportional(pal.meta()), pal.muted);
                let g = one_line(ui, name, FontId::new(pal.size, crate::theme::semibold_family()), pal.text, (rect.right() - 20.0 - count.size().x - x).max(40.0));
                ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, pal.text);
                ui.painter().galley(pos2(rect.right() - 8.0 - count.size().x, rect.center().y - count.size().y / 2.0), count, pal.muted);
            }
        }
    });
    step
}

/// One app's commands under a back row with its name.
fn app_page(ui: &mut egui::Ui, pal: &Pal, row: &AppRow) -> Option<Step> {
    let mut step = None;
    let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH, HEAD_H + 8.0), Sense::click());
    let name = if row.app.name.is_empty() { "App" } else { row.app.name.as_str() };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Back to apps from {name}")));
    let resp = resp.on_hover_text("Back to all apps");
    if resp.clicked() {
        step = Some(Step::Back);
    }
    paint_row(ui, pal, &resp, rect);
    let g = one_line(ui, name, FontId::new(pal.size, crate::theme::semibold_family()), pal.text, WIDTH - 48.0);
    let arrow = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0));
    crate::ui::icons::paint(ui.painter(), crate::ui::icons::Icon::ChevronLeft, arrow, pal.text, Color32::TRANSPARENT);
    ui.painter().galley(pos2(rect.left() + 36.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, pal.tk.rule));
    ScrollArea::vertical().id_salt("rc_launcher_cmds").max_height(MAX_H).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for h in &row.commands {
            let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH, AC_ROW_H), Sense::click());
            let name = h.slash.display();
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if resp.clicked() {
                step = Some(Step::Run(Box::new(h.clone())));
            }
            paint_row(ui, pal, &resp, rect);
            commands::command_row(ui, pal, h, rect, &name);
        }
    });
    step
}

/// `commands::uses`, with the account's counts decoded once: the settings proto is read again only when
/// its bytes changed (compared by a hash of them, far cheaper than the decode), not decoded on every pass.
fn uses(ctx: &egui::Context, cx: &UiCx<'_>) -> Vec<CommandUse> {
    let bytes = cx.state.account.settings.proto.get(&crate::api::settings_proto::APP_COMMAND_FRECENCY);
    let stamp = bytes.map_or((0, 0), |b| stamp_of(b));
    let id = egui::Id::unique("rc_launcher_account_uses");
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
fn merge_uses(mut out: Vec<CommandUse>, account: &[(u64, u32)]) -> Vec<CommandUse> {
    for &(id, runs) in account {
        match out.iter_mut().find(|u| u.id.0 == id) {
            Some(u) => u.runs = u.runs.max(runs),
            None => out.push(CommandUse { id: Id(id), runs }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{CommandIndex, IndexScope, Slash};

    #[test]
    fn the_account_counts_raise_this_devices_and_add_what_it_never_ran() {
        let local = vec![CommandUse { id: Id(1), runs: 5 }, CommandUse { id: Id(2), runs: 1 }];
        let m = merge_uses(local, &[(1, 3), (2, 4), (9, 7)]);
        assert_eq!(m.iter().map(|u| (u.id.0, u.runs)).collect::<Vec<_>>(), [(1, 5), (2, 4), (9, 7)]);
        assert_eq!(stamp_of(b"abc"), stamp_of(b"abc"));
        assert_ne!(stamp_of(b"abc"), stamp_of(b"abd"));
    }

    fn slash(id: u64, app: u64, name: &str) -> Slash {
        Slash { id: Id(id), app: Id(app), path: vec![name.into()], shown: vec![name.into()], dm_permission: true, ..Default::default() }
    }

    fn app(id: u64, name: &str) -> IndexApp {
        IndexApp { id: Id(id), name: name.into(), ..Default::default() }
    }

    fn state(index: CommandIndex) -> AppState {
        let mut s = AppState::default();
        s.channels.insert(Id(5), crate::model::Channel { id: Id(5), guild_id: None, ..Default::default() });
        s.apply_command_index(IndexScope::Channel(Id(5)), Ok(std::sync::Arc::new(index)));
        s.apply_command_index(IndexScope::User, Ok(std::sync::Arc::new(CommandIndex::default())));
        s
    }

    fn names(rows: &[AppRow]) -> Vec<&str> {
        rows.iter().map(|r| r.app.name.as_str()).collect()
    }

    #[test]
    fn apps_are_listed_by_name_with_the_most_used_first_and_only_where_a_command_may_run() {
        let mut server_only = slash(9, 4, "solo");
        server_only.contexts = Some(vec![0]);
        let index = CommandIndex {
            commands: vec![slash(1, 1, "zap"), slash(2, 1, "apple"), slash(3, 2, "help"), slash(4, 3, "warn"), server_only],
            apps: vec![app(1, "Zeta"), app(2, "Alpha"), app(3, "Mid"), app(4, "Servers")],
            messages: vec![slash(7, 2, "Sepia")],
            ..Default::default()
        };
        let s = state(index);
        let none = listing(&s, Id(5), &[]);
        assert!(none.used.is_empty());
        assert_eq!(names(&none.rest), ["Alpha", "Mid", "Zeta"], "the app with only a server command is left out of a DM");
        assert_eq!(none.rest[2].commands.iter().map(|h| h.slash.display()).collect::<Vec<_>>(), ["/apple", "/zap"], "by name without runs");
        // The zap command of Zeta and a message command of Alpha were run most.
        let uses = [CommandUse { id: Id(1), runs: 5 }, CommandUse { id: Id(7), runs: 2 }, CommandUse { id: Id(77), runs: 1 }];
        let l = listing(&s, Id(5), &uses);
        assert_eq!(names(&l.used), ["Zeta", "Alpha"], "apps in the order of their most-run command; an unknown id counts for nothing");
        assert_eq!(names(&l.rest), ["Mid"]);
        assert_eq!(l.used[0].commands[0].slash.display(), "/zap", "the most-run command leads its app");
        assert!(l.find(Id(3)).is_some() && l.find(Id(4)).is_none());
    }

    #[test]
    fn at_most_five_apps_are_most_used_and_no_index_lists_nothing() {
        let commands: Vec<Slash> = (1..=7).map(|i| slash(i, i, "c")).collect();
        let apps: Vec<IndexApp> = (1..=7).map(|i| app(i, &format!("App {i}"))).collect();
        let uses: Vec<CommandUse> = (1..=7).map(|i| CommandUse { id: Id(i), runs: 10 - i as u32 }).collect();
        let l = listing(&state(CommandIndex { commands, apps, messages: vec![], users: vec![] }), Id(5), &uses);
        assert_eq!((l.used.len(), l.rest.len()), (MAX_USED, 2));
        assert!(listing(&AppState::default(), Id(5), &uses).is_empty());
    }
}
