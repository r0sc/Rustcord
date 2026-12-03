//! Appearance > Design: the two design cards (the first-start chooser, `ui/design_pick.rs`, shows the same), and
//! the Rustcord design's own settings under them: Backdrop swatches, Glass, Reduce transparency, Server list.

use super::{app, choice_row, section, switch_row};
use crate::config::{Backdrop, Design, ServerList, Settings};
use crate::theme::{self, Theme, glass as look};
use crate::ui::messages::Pal;
use crate::ui::{UiCx, glass, hint, light, semibold};
use egui::epaint::RectShape;
use egui::{Align2, Color32, Context, CornerRadius, FontId, Pos2, Rect, RichText, Role, Sense, Slider, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui, WidgetInfo, pos2, vec2};

/// A design card's preview at full size, and the space between the cards.
const CARD: egui::Vec2 = vec2(288.0, 180.0);
const CARD_GAP: f32 = 24.0;
const CARD_R: u8 = 14;
/// What the selection ring leaves free around a card or swatch.
const RING_GAP: f32 = 4.0;

const BACKDROPS: [(Backdrop, &str); 4] = [(Backdrop::Aurora, "Aurora"), (Backdrop::Nightshade, "Nightshade"), (Backdrop::Lagoon, "Lagoon"), (Backdrop::Dusk, "Dusk")];

/// Design, and under it the Rustcord design's rows. True when the settings changed.
pub(super) fn show(ui: &mut Ui, cx: &mut UiCx<'_>) -> bool {
    section(ui, cx.theme, "Design");
    ui.add_space(8.0);
    let current = cx.settings.design.unwrap_or_default();
    let mut changed = false;
    if let Some(d) = cards(ui, cx.theme, cx.settings, current) && Some(d) != cx.settings.design {
        glass::switch_design(ui.ctx(), cx, d);
        changed = true;
    }
    if !theme::is_rustcord() {
        return changed;
    }
    section(ui, cx.theme, "Backdrop");
    ui.add_space(4.0);
    if let Some(b) = backdrops(ui, cx.theme, cx.settings) {
        cx.settings.backdrop = b;
        glass::rewear(cx);
        changed = true;
    }
    section(ui, cx.theme, "Glass");
    ui.spacing_mut().slider_width = 320.0;
    let mut v = cx.settings.glass;
    let pal = Pal::new(cx.theme);
    let r = ui
        .horizontal(|ui| {
            ui.label(RichText::new("Solid").size(pal.meta()).color(pal.muted));
            let r = ui.add(Slider::new(&mut v, 0.0..=1.0).step_by(0.01).show_value(false));
            ui.label(RichText::new("Clear").size(pal.meta()).color(pal.muted));
            r
        })
        .inner;
    if r.changed() {
        // Live while dragging, saved on release.
        cx.settings.glass = v;
        glass::rewear(cx);
    }
    changed |= app::released(&r);
    hint(ui, cx.theme, "Text stays readable at every setting.");
    ui.add_space(16.0);
    if switch_row(ui, cx.theme, "Reduce transparency", Some("Solid panes instead of glass."), &mut cx.settings.reduce_transparency) {
        glass::rewear(cx);
        changed = true;
    }
    let names = Some("Names shows each server's name next to its icon.");
    changed | choice_row(ui, cx.theme, "server_list", "Server list", names, &mut cx.settings.server_list, &[(ServerList::Icons, "Icons"), (ServerList::Names, "Names")])
}

/// The two design cards side by side, `selected` ringed; the pick when a card or its radio was clicked.
pub(in crate::ui) fn cards(ui: &mut Ui, theme: &Theme, s: &Settings, selected: Design) -> Option<Design> {
    let pal = Pal::new(theme);
    let w = ((ui.available_width() - CARD_GAP) / 2.0).clamp(120.0, CARD.x);
    let mut picked = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = CARD_GAP;
        for (d, label, text) in [
            (Design::Rustcord, "Rustcord design", "Glass panes over a still aurora, a server capsule and search in the title bar."),
            (Design::Discord, "Discord design", "The familiar columns in flat colours, with your theme."),
        ] {
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 4.0;
                let on = d == selected;
                let (rect, card) = ui.allocate_exact_size(vec2(w, w * CARD.y / CARD.x), Sense::click());
                preview(ui, rect, d, s);
                let line = if card.hovered() { 60 } else { 26 };
                ui.painter().rect_stroke(rect, CARD_R, Stroke::new(1.0, Color32::from_white_alpha(line)), StrokeKind::Inside);
                if on {
                    ring(ui, &pal, rect, f32::from(CARD_R));
                }
                ui.add_space(8.0);
                let (row, radio) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                let ink = pal.tk.accent_ink;
                let c = pos2(row.left() + 10.0, row.center().y);
                if on {
                    ui.painter().circle_stroke(c, 9.0, Stroke::new(2.0, ink));
                    ui.painter().circle_filled(c, 4.5, ink);
                } else {
                    ui.painter().circle_stroke(c, 9.25, Stroke::new(1.5, pal.tk.edge));
                }
                ui.painter().text(pos2(row.left() + 30.0, row.center().y), Align2::LEFT_CENTER, label, semibold(15.0), pal.text);
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.muted)).wrap());
                for (r, at) in [(&card, rect), (&radio, row)] {
                    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, label));
                    if r.has_focus() {
                        crate::ui::messages::focus_ring(ui, &pal, at, f32::from(CARD_R));
                    }
                }
                if (card | radio).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    picked = Some(d);
                }
            });
        }
    });
    picked
}

/// The selection ring: 2 px `accent_ink`, `RING_GAP` outside `rect`.
fn ring(ui: &Ui, pal: &Pal, rect: Rect, r: f32) {
    ui.painter().rect_stroke(rect.expand(RING_GAP), r + RING_GAP, Stroke::new(2.0, pal.tk.accent_ink), StrokeKind::Outside);
}

/// A 152 x 96 backdrop preview, built once per (backdrop, saturation).
fn thumb(ctx: &Context, preset: Backdrop, saturation: f32) -> TextureHandle {
    let id = egui::Id::unique(("rc_backdrop_thumb", preset as u8, saturation.to_bits()));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let t = ctx.load_texture("rc_backdrop_thumb", look::thumb(preset, saturation), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// The aurora of the window itself while the Rustcord design is painting it, else a small one.
fn aurora(ctx: &Context, s: &Settings) -> TextureId {
    look::frame(ctx).filter(|_| theme::is_rustcord()).and_then(|f| f.tex).unwrap_or_else(|| thumb(ctx, s.backdrop, s.saturation).id())
}

/// Four swatches of 76 x 48 with their names under them; the picked one when clicked.
fn backdrops(ui: &mut Ui, theme: &Theme, s: &Settings) -> Option<Backdrop> {
    let pal = Pal::new(theme);
    let mut picked = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        for (b, name) in BACKDROPS {
            let (all, resp) = ui.allocate_exact_size(vec2(76.0, 48.0 + 6.0 + 16.0), Sense::click());
            let rect = Rect::from_min_size(all.min, vec2(76.0, 48.0));
            let on = s.backdrop == b;
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().add(RectShape::filled(rect, 8, Color32::WHITE).with_texture(thumb(ui.ctx(), b, s.saturation).id(), uv));
            let line = if resp.hovered() { 60 } else { 26 };
            ui.painter().rect_stroke(rect, 8, Stroke::new(1.0, Color32::from_white_alpha(line)), StrokeKind::Inside);
            if on {
                ring(ui, &pal, rect, 8.0);
            }
            let font = if on { semibold(13.0) } else { FontId::new(13.0, crate::theme::medium_family()) };
            ui.painter().text(pos2(rect.center().x, all.bottom()), Align2::CENTER_BOTTOM, name, font, if on { pal.text } else { pal.muted });
            if resp.has_focus() {
                crate::ui::messages::focus_ring(ui, &pal, rect, 8.0);
            }
            resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                picked = Some(b);
            }
        }
    });
    picked
}

/// What a design looks like, painted into `rect` (clipped to it): panes over the aurora, or flat columns.
fn preview(ui: &Ui, rect: Rect, d: Design, s: &Settings) {
    let p = ui.painter_at(rect);
    let at = |x: f32, y: f32| pos2(rect.left() + rect.width() * x, rect.top() + rect.height() * y);
    let col = |x0: f32, x1: f32| Rect::from_min_max(at(x0, 0.0), at(x1, 1.0));
    let bars = |p: &egui::Painter, pane: Rect, a: u8| {
        for (i, k) in [0.8, 0.55, 0.7].into_iter().enumerate() {
            let w = ((pane.width() - 20.0) * k).max(4.0);
            p.rect_filled(Rect::from_min_size(pane.min + vec2(10.0, 12.0 + 9.0 * i as f32), vec2(w, 3.0)), 1.5, Color32::from_white_alpha(a));
        }
    };
    match d {
        Design::Rustcord => {
            let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            p.add(RectShape::filled(rect, CARD_R, Color32::WHITE).with_texture(aurora(ui.ctx(), s), whole));
            let mini = |x: f32, w: f32, h: f32, r: u8| {
                let pane = Rect::from_min_max(at(x, 0.06), at(x + w, 0.06 + h));
                p.rect_filled(pane, r, Color32::from_rgba_unmultiplied(14, 11, 22, 204));
                p.add(light::rim_diagonal(pane, CornerRadius::same(r), &[(0.0, Color32::from_white_alpha(36)), (0.5, Color32::from_white_alpha(0))]));
                pane
            };
            let capsule = mini(0.03, 0.05, 0.45, 7);
            p.circle_filled(capsule.center_top() + vec2(0.0, 14.0), 5.0, Color32::from_rgb(0xd6, 0x8c, 0xff));
            for i in 0..2 {
                p.circle_filled(capsule.center_top() + vec2(0.0, 30.0 + 14.0 * i as f32), 3.0, Color32::from_white_alpha(56));
            }
            for (x, w) in [(0.10, 0.22), (0.34, 0.44), (0.80, 0.17)] {
                bars(&p, mini(x, w, 0.88, 6), 56);
            }
        }
        Design::Discord => {
            let (dark, mid) = (Color32::from_rgb(0x0e, 0x0d, 0x13), Color32::from_rgb(0x12, 0x11, 0x18));
            p.rect_filled(rect, CARD_R, Color32::from_rgb(0x08, 0x07, 0x0b));
            // Flush columns; the outer corners follow the card's.
            let r = CARD_R;
            p.rect_filled(col(0.0, 0.08), CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, dark);
            p.rect_filled(col(0.08, 0.32), 0.0, mid);
            p.rect_filled(col(0.32, 0.80), 0.0, dark);
            p.rect_filled(col(0.80, 1.0), CornerRadius { ne: r, se: r, nw: 0, sw: 0 }, mid);
            for i in 0..3 {
                p.circle_filled(at(0.04, 0.0) + vec2(0.0, 22.0 + 20.0 * i as f32), 6.0, Color32::from_rgb(0x1c, 0x1a, 0x24));
            }
            for (x0, x1) in [(0.08, 0.32), (0.32, 0.80), (0.80, 1.0)] {
                bars(&p, col(x0, x1), 40);
            }
        }
    }
}
