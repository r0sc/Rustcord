//! Spaces on the server bar (`crate::spaces`): the space tile under Home with its menu, and the
//! filter the bar draws through. The tile shows when a space exists; the modals are `ui/spaces.rs`.

use super::*;
use crate::spaces::{self, Space};

/// The space the bar is filtered by, if one is active.
fn active<'a>(cx: &'a UiCx<'_>) -> Option<&'a Space> {
    spaces::active(&cx.settings.spaces, cx.settings.active_space)
}

/// Whether a space is on: the bar shows only its servers, so dragging them is off (a drop could act on hidden ones).
pub(super) fn on(cx: &UiCx<'_>) -> bool {
    active(cx).is_some()
}

/// The server bar to draw: all of it, or the active space's part. The saved order is not touched.
pub(super) fn bar(cx: &UiCx<'_>) -> Vec<ServerBarItem> {
    let items = cx.state.server_bar();
    match active(cx) {
        Some(s) => spaces::filter_bar(items, s),
        None => items,
    }
}

/// The tile under Home: the active space's initials, or a 2x2 grid for all servers. A click opens
/// the menu; the badge counts the mentions of the servers the space hides.
pub(super) fn tile(ui: &mut egui::Ui, cx: &mut UiCx<'_>, badges: &HashMap<Id, (bool, u32)>) {
    if cx.settings.spaces.is_empty() {
        return;
    }
    let c = cx.theme.colors.clone();
    let name = active(cx).map_or("All servers", |s| s.name.as_str()).to_owned();
    let mentions = active(cx).map_or(0, |s| spaces::outside_mentions(badges, s));
    let (row, icon, resp, morph, h, _) = icon_slot(ui, "space", (false, false));
    let tk = crate::theme::applied_tokens(ui.ctx());
    let mut fill = tile_fill(ui, &c, morph);
    if on(cx) {
        // Purple-tinted, so an active space reads as a mode and not as one more server.
        fill = fill.blend(tk.accent.gamma_multiply(0.22));
    }
    ui.painter().rect_filled(icon, capsule::tile_r(), fill);
    let fg = c.text_muted.to_color32().lerp_to_gamma(c.text.to_color32(), morph);
    if on(cx) {
        let size = icon.height() * if initials(&name).chars().count() > 2 { 0.33 } else { 0.4 };
        ui.painter().text(icon.center(), Align2::CENTER_CENTER, initials(&name), super::super::semibold(size), tk.accent_ink);
    } else {
        // Four rounded squares, 8 px with 4 between.
        for (dx, dy) in [(-6.0, -6.0), (6.0, -6.0), (-6.0, 6.0), (6.0, 6.0)] {
            ui.painter().rect_filled(Rect::from_center_size(icon.center() + vec2(dx, dy), Vec2::splat(8.0)), 2, fg);
        }
    }
    let pop = ping(ui.ctx(), resp.id, mentions, false, &cx.state.conn);
    decorate(ui, &c, (row, icon, &resp), (h, CornerRadius::same(capsule::tile_r() as u8)), (mentions, pop));
    capsule::label(ui, cx.theme, (row, icon), &name, on(cx), mentions);
    let label = if on(cx) { format!("Space {name}") } else { name.clone() };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let popup = egui::Popup::default_response_id(&resp);
    // Test hook: RUSTCORD_NAV_DEMO=spaces-menu opens the menu at start.
    static OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if nav_demo("spaces-menu") && ui.ctx().cumulative_pass_nr() >= 3 && !OPENED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        egui::Popup::open_id(ui.ctx(), popup);
    }
    if !egui::Popup::is_id_open(ui.ctx(), popup) {
        side_tooltip(&resp, &name, None);
    }
    egui::Popup::menu(&resp).id(popup).align(egui::RectAlign::RIGHT_START).gap(12.0).show(|ui| dark::menu(ui, cx, menu));
}

/// "All servers" and each space (a check on the active one), then New space and Edit spaces.
fn menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    menu_setup(ui);
    let text = cx.theme.colors.text.to_color32();
    let current = active(cx).map(|s| s.id);
    let rows: Vec<(Option<u64>, String)> = [(None, "All servers".to_owned())].into_iter().chain(cx.settings.spaces.iter().map(|s| (Some(s.id), s.name.clone()))).collect();
    let mut pick = None;
    for (id, label) in &rows {
        let mark = if *id == current { MenuIcon::Icon(Icon::Check) } else { MenuIcon::Glyph("") };
        if menu_item(ui, label, mark, text) {
            pick = Some(*id);
        }
    }
    ui.separator();
    if menu_item(ui, "New space…", MenuIcon::Icon(Icon::Plus), text) {
        super::super::spaces::open_new(cx, &[]);
    }
    if menu_item(ui, "Edit spaces…", MenuIcon::Icon(Icon::Edit), text) {
        super::super::spaces::open_edit(cx);
    }
    if let Some(id) = pick {
        cx.settings.active_space = id;
        let _ = cx.settings.save();
    }
}

/// RUSTCORD_DEMO_SPACES=1 (offline only): two spaces, "Rust" with Rust Workshop and "Games" with
/// the other servers, and "Rust" active. Nothing is saved.
pub(super) fn demo(cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !crate::config::offline_mode() || std::env::var_os("RUSTCORD_DEMO_SPACES").is_none_or(|v| v == "0") || cx.state.guilds.is_empty() {
        return;
    }
    ONCE.call_once(|| {
        let (rust, games): (Vec<_>, Vec<_>) = cx.state.guilds.iter().partition(|g| g.name == "Rust Workshop");
        let space = |id, name: &str, g: Vec<&crate::model::Guild>| Space { id, name: name.into(), guilds: g.iter().map(|g| g.id).collect(), quiet_others: false };
        cx.settings.spaces = vec![space(1, "Rust", rust), space(2, "Games", games)];
        cx.settings.active_space = Some(1);
    });
}
