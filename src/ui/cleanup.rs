//! Clean up servers (`crate::cleanup`): the modal that lists the servers not opened lately, oldest
//! first, with Mute, Move to folder and Leave per row, and the Home tile's menu entry that opens it.
//! Each button is one click on one server through the code the server menu uses; nothing is bulk.

use super::icons::Icon;
use super::login::segmented;
use super::messages::{Btn, MenuIcon, Pal, button, menu_item, menu_setup};
use super::{Modal, UiCx, dialog, dialog_footer, dialog_text, one_line, server_menu, sidebar};
use crate::backend::{AccountCommand, Command, NotificationPatch};
use crate::cleanup::{LastOpened, Window};
use crate::model::Id;
use egui::{Align, CornerRadius, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

const ROW_H: f32 = 48.0;
/// What the three buttons and their gaps take of a row.
const BUTTONS_W: f32 = 300.0;

/// When each server was last opened, and the age the list is cut at.
#[derive(Default)]
pub struct CleanupUi {
    opened: LastOpened,
    window: Window,
}

impl CleanupUi {
    pub fn load() -> Self {
        Self { opened: LastOpened::load(now()), ..Default::default() }
    }

    /// Each frame on the main screen: notes the open server.
    pub fn tick(&mut self, selected: Option<Id>) {
        self.opened.tick(selected, now());
    }

    pub fn flush(&mut self) {
        self.opened.flush(now());
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The Home tile's right-click menu.
pub(super) fn home_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    menu_setup(ui);
    if menu_item(ui, "Clean up servers…", MenuIcon::Icon(Icon::Archive), cx.theme.colors.text.to_color32()) {
        cx.view.modal = Some(Modal::Cleanup);
    }
}

/// `RUSTCORD_DEMO_LAST_OPENED=1` (offline only): made-up times for the servers (`LastOpened::seed`).
fn demo(cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !crate::config::offline_mode() || std::env::var_os("RUSTCORD_DEMO_LAST_OPENED").is_none_or(|v| v == "0") || cx.state.guilds.is_empty() {
        return;
    }
    ONCE.call_once(|| {
        let ids: Vec<Id> = cx.state.guilds.iter().map(|g| g.id).collect();
        cx.view.cleanup_ui.opened.seed(&ids, now());
    });
}

/// `Modal::Cleanup`: the window (2 weeks / 1 month / 3 months) and the servers older than it.
pub fn modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    demo(cx);
    let (pal, theme) = (Pal::new(cx.theme), cx.theme.clone());
    let resp = dialog(ctx, &theme, "rc_cleanup", 640.0, "Clean up servers", |ui| {
        dialog_text(ui, &theme, "Servers you haven't opened lately. Nothing changes until you click.");
        ui.add_space(4.0);
        segmented(ui, &theme, &mut cx.view.cleanup_ui.window, &Window::ALL);
        ui.add_space(8.0);
        let (window, now) = (cx.view.cleanup_ui.window, now());
        let ids: Vec<Id> = cx.state.guilds.iter().map(|g| g.id).collect();
        let rows = cx.view.cleanup_ui.opened.stale(&ids, window, now);
        if rows.is_empty() {
            ui.add_space(16.0);
            ui.label(egui::RichText::new(format!("Every server was opened within {}.", window.phrase())).color(pal.muted));
            ui.add_space(16.0);
        } else {
            egui::ScrollArea::vertical().id_salt("rc_cleanup_rows").max_height(336.0).auto_shrink([false, true]).show(ui, |ui| {
                for (id, last) in rows {
                    ui.push_id(id, |ui| row(ui, cx, &pal, id, last, now));
                }
            });
        }
        ui.add_space(8.0);
        dialog_footer(ui, |ui| button(ui, &pal, Btn::Primary, "Done", true).clicked())
    });
    if resp.inner || resp.should_close() {
        cx.view.modal = None;
    }
}

/// One server: icon, name and when it was last opened, then Mute, Move to folder and Leave.
fn row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, id: Id, last: Option<i64>, now: i64) {
    let Some(index) = cx.state.guilds.iter().position(|g| g.id == id) else { return };
    let name = Some(cx.state.guilds[index].name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Unavailable server".to_owned());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let icon = Rect::from_min_size(pos2(rect.left(), rect.center().y - 16.0), Vec2::splat(32.0));
    sidebar::paint_guild_icon(ui, cx, index, icon, CornerRadius::same(8), 0.0, false);
    let (left, width) = (icon.right() + 12.0, rect.right() - BUTTONS_W - icon.right() - 12.0);
    let title = one_line(ui, name.as_str(), egui::FontId::new(pal.ui(), crate::theme::medium_family()), pal.text, width);
    let line = one_line(ui, cx.view.cleanup_ui.opened.line(last, now), egui::FontId::proportional(pal.meta()), pal.muted, width);
    let top = rect.center().y - (title.size().y + line.size().y) / 2.0;
    ui.painter().galley(pos2(left, top), title.clone(), pal.text);
    ui.painter().galley(pos2(left, top + title.size().y), line, pal.muted);

    let mut right = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 8.0;
    let can_leave = cx.state.account_check(&AccountCommand::LeaveGuild { guild_id: id }).is_ok();
    let leave = button(&mut right, pal, Btn::Danger, "Leave", can_leave);
    if can_leave && leave.clicked() {
        server_menu::ask_leave(cx.view, cx.state, id);
    }
    leave.on_disabled_hover_text("You own this server");

    let move_to = button(&mut right, pal, Btn::Secondary, "Move to folder", cx.state.account.settings.loaded);
    let (targets, text, mut pick) = (server_menu::folder_targets(cx.state, id), cx.theme.colors.text.to_color32(), None);
    egui::Popup::menu(&move_to).show(|ui| {
        menu_setup(ui);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (label, folder) in &targets {
                if menu_item(ui, label, MenuIcon::Glyph(""), text) {
                    pick = Some(Some(*folder));
                }
            }
            if !targets.is_empty() {
                ui.separator();
            }
            if menu_item(ui, "New folder", MenuIcon::Icon(Icon::Plus), text) {
                pick = Some(None);
            }
        });
    });
    if let Some(folder) = pick {
        server_menu::file_guild(cx, id, folder);
    }

    let muted = cx.state.is_guild_muted(id);
    if button(&mut right, pal, Btn::Secondary, if muted { "Unmute" } else { "Mute" }, true).clicked() {
        let patch = NotificationPatch { muted: Some(!muted), ..Default::default() };
        cx.cmd.send(Command::Account(AccountCommand::UpdateGuildNotifications { guild_id: Some(id), patch }));
    }
}
