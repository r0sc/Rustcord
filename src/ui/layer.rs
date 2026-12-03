//! The settings layer (user and server settings) and its nav and page helpers, and the fade at
//! the edges of a scrolled column (`scroll_fades`). Moved out of `ui/mod.rs`; the names are
//! re-exported there, so `crate::ui::settings_layer` and the others keep working.

use super::*;

/// Settings panel: widest it gets, and its nav column (208 px in windows narrower than `NARROW_W`).
const PANEL_MAX_W: f32 = 1180.0;
const PANEL_NAV_W: f32 = 248.0;
const PANEL_NAV_W_NARROW: f32 = 208.0;
/// Nav pane of the Rustcord design.
const PANE_NAV_W: f32 = 280.0;
/// Page column of the settings panel.
const LAYER_PAGE_W: f32 = 740.0;
const NARROW_W: f32 = 960.0;

/// Fade at the top and bottom of a scrolled settings column or a long list (member, channel, DM,
/// inbox and thread lists, flat themes), in the pane's own `(top, bottom)` colours (flat, opaque).
/// `x0` / `x1` keep it off rounded corners.
pub(super) fn scroll_fades<R>(ui: &egui::Ui, out: &egui::scroll_area::ScrollAreaOutput<R>, area: egui::Rect, (x0, x1): (f32, f32), (top_color, bottom_color): (egui::Color32, egui::Color32)) {
    use egui::{Rect, pos2};
    let fade = 20.0;
    let top = out.state.clamped_offset().y;
    let below = out.content_size.y - out.inner_rect.height() - top;
    for (t, rect, is_top, color) in [
        (top, Rect::from_min_max(pos2(x0, area.top()), pos2(x1, area.top() + fade)), true, top_color),
        (below, Rect::from_min_max(pos2(x0, area.bottom() - fade), pos2(x1, area.bottom())), false, bottom_color),
    ] {
        if t <= 0.0 {
            continue;
        }
        let mut mesh = egui::Mesh::default();
        mesh.add_colored_rect(rect, color);
        for v in &mut mesh.vertices {
            // Full at the column's edge (once scrolled `fade` px), nothing `fade` px in.
            let edge = (if is_top { rect.bottom() - v.pos.y } else { v.pos.y - rect.top() }) / fade;
            v.color = color.gamma_multiply(((t / fade).min(1.0) * edge).clamp(0.0, 1.0));
        }
        ui.painter().add(mesh);
    }
}

/// Settings layer (user and server settings, FEATURES_NOTES §4.9, DESIGN §7): a floating panel
/// (at most 1180 wide, inset from the window, radius 2.5r, E3) over the frozen picture
/// `main_layout` draws: `nav` in the left column (sidebar colour), `page` in a ≤ 740 px scrolling
/// column, a ghost × at the panel's top right. In the Rustcord design the two are glass panes on
/// the aurora (10 px apart, no picture or outline of their own). True when it should close: the ×, or Esc while no
/// popup, profile card or dialog is above it; a click on the dim does nothing. `salt` keeps the
/// two layers' scroll states apart.
pub fn settings_layer(
    ui: &mut egui::Ui,
    cx: &mut UiCx<'_>,
    salt: &str,
    nav: impl FnOnce(&mut egui::Ui, &mut UiCx<'_>),
    page: impl FnOnce(&mut egui::Ui, &mut UiCx<'_>),
) -> bool {
    use egui::{CornerRadius, Margin, Rect, ScrollArea, Stroke, UiBuilder, pos2, vec2};
    let pal = messages::Pal::new(cx.theme);
    let (sidebar, background) = (cx.theme.colors.sidebar.to_color32(), cx.theme.colors.background.to_color32());
    let full = ui.max_rect();
    let narrow = full.width() < NARROW_W;
    let (side, top) = if narrow { (12.0, 12.0) } else { (24.0, 16.0) };
    let avail = Rect::from_min_max(full.min + vec2(side, top), full.max - vec2(side, side));
    let half = avail.width().min(PANEL_MAX_W) / 2.0;
    let panel = Rect::from_min_max(pos2(avail.center().x - half, avail.top()), pos2(avail.center().x + half, avail.bottom()));
    let rc = crate::theme::is_rustcord();
    let r = if rc { glass::PANE_R } else { pal.modal_radius() };
    let (nav_rect, page_rect, panel) = if rc {
        let pane = full.shrink(glass::gap());
        let nav = Rect::from_min_size(pane.min, vec2(PANE_NAV_W, pane.height()));
        (nav, Rect::from_min_max(pos2(nav.right() + glass::gap(), pane.top()), pane.max), pane)
    } else {
        let nav = Rect::from_min_max(panel.min, pos2(panel.left() + if narrow { PANEL_NAV_W_NARROW } else { PANEL_NAV_W }, panel.bottom()));
        (nav, Rect::from_min_max(pos2(nav.right(), panel.top()), panel.max), panel)
    };
    let p = ui.painter().clone();
    if rc {
        glass::pane_at(ui.ctx(), &p, nav_rect, r, glass::Level::Side);
        glass::pane_at(ui.ctx(), &p, page_rect, r, glass::Level::Chat);
    } else {
        // Softer and shorter than a modal's E3, so the picture behind the panel stays visible.
        let shadow_a = if pal.tk.mode == crate::theme::Mode::Light { 46 } else { 115 };
        p.add(egui::Shadow { offset: [0, 16], blur: 48, spread: 0, color: egui::Color32::from_black_alpha(shadow_a) }.as_shape(panel, r));
        p.rect_filled(nav_rect, CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, sidebar);
        p.rect_filled(page_rect, CornerRadius { ne: r, se: r, nw: 0, sw: 0 }, background);
    }

    let nav_out = ui.scope_builder(UiBuilder::new().max_rect(nav_rect), |ui| {
        // Glass keeps egui's alpha fade at the ends of a scrolled column; the flat panel paints its own.
        if !rc {
            ui.spacing_mut().scroll.fade.strength = 0.0;
        }
        ScrollArea::vertical().id_salt((salt, "nav")).auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 16, bottom: 24 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                nav(ui, cx);
            });
        })
    });
    let (col_w, pad) = if rc {
        ((page_rect.width() - 112.0).clamp(160.0, LAYER_PAGE_W), 56.0)
    } else {
        let col_w = (page_rect.width() - 80.0).clamp(160.0, LAYER_PAGE_W);
        (col_w, ((page_rect.width() - col_w) / 2.0).max(40.0))
    };
    let page_out = ui.scope_builder(UiBuilder::new().max_rect(page_rect), |ui| {
        if !rc {
            ui.spacing_mut().scroll.fade.strength = 0.0;
        }
        ScrollArea::vertical().id_salt((salt, "page")).auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: pad as i8, right: 0, top: 40, bottom: 64 }).show(ui, |ui| {
                ui.set_width(col_w);
                page(ui, cx);
            });
        })
    });
    if !rc {
        let rf = f32::from(r);
        scroll_fades(ui, &nav_out.inner, nav_rect, (nav_rect.left() + rf, nav_rect.right()), (sidebar, sidebar));
        scroll_fades(ui, &page_out.inner, page_rect, (page_rect.left(), page_rect.right() - rf), (background, background));
        // Edges over the content: the outline (heavier in high contrast), the nav / page line, the lit top edge.
        let outline = if crate::theme::is_high_contrast(&cx.theme.colors) { Stroke::new(1.5, pal.muted) } else { Stroke::new(1.0, pal.tk.rule) };
        p.rect_stroke(panel, r, outline, egui::StrokeKind::Inside);
        p.vline(nav_rect.right() - 0.5, panel.y_range(), Stroke::new(1.0, pal.tk.rule));
        messages::sheen(&p, panel, rf, &pal.tk);
    }

    let corner = if rc { pos2(page_rect.right() - 50.0, page_rect.top() + 18.0) } else { pos2(panel.right() - 48.0, panel.top() + 16.0) };
    let x = Rect::from_min_size(corner, vec2(32.0, 32.0));
    let close = messages::vector_button(&mut ui.new_child(UiBuilder::new().id_salt((salt, "close")).max_rect(x)), &pal, icons::Icon::Close, "Close settings (Esc)", 32.0, false, pal.text);
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape))
        && !egui::Popup::is_any_open(ui.ctx())
        && cx.view.profile_card.is_none()
        && !cx.view.dialog_open();
    close.clicked() || esc
}

/// Heading over a group of nav rows ("User settings"): the label role, muted, as written; 16 px
/// above (12 for the `first` one), 4 below.
pub fn nav_heading(ui: &mut egui::Ui, theme: &Theme, text: &str, first: bool) {
    let pal = messages::Pal::new(theme);
    ui.add_space(if first { 12.0 } else { 16.0 } - ui.spacing().item_spacing.y);
    ui.add(egui::Label::new(egui::RichText::new(text).font(semibold(pal.label())).color(pal.muted)).selectable(false).truncate());
    ui.add_space(4.0 - ui.spacing().item_spacing.y);
}

/// One 36 px nav row of a settings layer: an 18 px line icon, the label (selected: the `selected`
/// fill and the icon in `accent_ink`; `danger`: red, e.g. Log out). True when clicked.
pub fn nav_item(ui: &mut egui::Ui, theme: &Theme, icon: icons::Icon, label: &str, selected: bool, danger: bool) -> bool {
    let pal = messages::Pal::new(theme);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let fill = if selected { pal.tk.selected } else if resp.hovered() { pal.tk.hover } else { egui::Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, pal.radius, fill);
    let color = if danger { pal.danger } else if selected || hot { pal.text } else { pal.muted };
    let icon_color = if danger { pal.danger } else if selected { pal.tk.accent_ink } else { color };
    icons::paint(ui.painter(), icon, egui::Rect::from_center_size(egui::pos2(rect.left() + 19.0, rect.center().y), egui::Vec2::splat(18.0)), icon_color, egui::Color32::TRANSPARENT);
    let font = egui::FontId::new(pal.body(), crate::theme::medium_family());
    let g = one_line(ui, label, font, color, rect.width() - 38.0 - 10.0);
    ui.painter().galley(egui::pos2(rect.left() + 38.0, rect.center().y - g.size().y / 2.0), g, color);
    if resp.has_focus() {
        messages::focus_ring(ui, &pal, rect, f32::from(pal.radius));
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Page title at the top of a settings page (the title role).
pub fn page_title(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    let pal = messages::Pal::new(theme);
    let title = pal.title_text(text);
    // Place names are wide in the Rustcord design (place_family is the semibold chain in the other).
    ui.label(if crate::theme::is_rustcord() { title.font(egui::FontId::new(pal.title(), crate::theme::place_family())) } else { title });
    ui.add_space(8.0);
}

/// Section heading inside a settings page: the heading role, 32 px above, no rule.
pub fn section(ui: &mut egui::Ui, theme: &Theme, title: &str) {
    let pal = messages::Pal::new(theme);
    ui.add_space(32.0 - ui.spacing().item_spacing.y);
    ui.label(egui::RichText::new(title).font(semibold(pal.heading())).color(pal.text));
}

/// One muted hint line under a setting (only where the control needs explaining): meta role.
pub fn hint(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    let pal = messages::Pal::new(theme);
    ui.label(egui::RichText::new(text).size(pal.meta()).color(pal.muted));
}
