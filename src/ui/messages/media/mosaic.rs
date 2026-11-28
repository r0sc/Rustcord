//! The media mosaic: several pictures of one message (or of one post that came as several
//! embeds) as a grid, each cell the picture cropped to fill it. The cell layout is pure and
//! tested; `draw` paints the cells, their covers and ALT chips and says which one was clicked.

use super::*;

const GAP: f32 = 4.0;
/// Discord shows at most 10 pictures of a message.
pub(in crate::ui::messages) const MAX_TILES: usize = 10;

/// One picture of a mosaic.
pub(in crate::ui::messages) struct Tile<'a> {
    /// The picture at a size in pixels (width, height); None when it must not be loaded.
    pub url: Box<dyn Fn(u32, u32) -> Option<String> + 'a>,
    pub natural: Option<Vec2>,
    pub gif: bool,
    /// A video: its first frame with a play disc; a click opens the lightbox, which plays it.
    pub video: bool,
    pub spoiler: bool,
    /// What the media filter does with it (`filter.rs`).
    pub veil: super::filter::Level,
    pub alt: Option<&'a str>,
    /// Whether the ALT chip shows ("With image descriptions").
    pub chip: bool,
    /// `revealed_spoilers` key of its cover (message id, number).
    pub key: (Id, usize),
    /// The lightbox item of the picture, for the right-click menu.
    pub item: Box<dyn Fn() -> Option<crate::ui::viewer::MediaItem> + 'a>,
}

/// How many cells each row of an `n`-picture mosaic has (3 is laid out apart: one tall cell
/// and two stacked).
fn rows(n: usize) -> &'static [usize] {
    match n {
        0 | 1 => &[1],
        2 => &[2],
        4 => &[2, 2],
        5 => &[2, 3],
        6 => &[3, 3],
        7 => &[1, 3, 3],
        8 => &[2, 3, 3],
        9 => &[3, 3, 3],
        _ => &[1, 3, 3, 3],
    }
}

/// The cells of an `n`-picture mosaic `width` wide, from (0, 0); the last one ends at the
/// mosaic's height.
pub(in crate::ui::messages) fn cells(n: usize, width: f32) -> Vec<Rect> {
    let n = n.min(MAX_TILES);
    if n == 3 {
        let (w, h) = ((width - GAP) * 0.6, width * 0.72);
        let side = width - GAP - w;
        let half = (h - GAP) / 2.0;
        return vec![Rect::from_min_size(egui::Pos2::ZERO, vec2(w, h)), Rect::from_min_size(pos2(w + GAP, 0.0), vec2(side, half)), Rect::from_min_size(pos2(w + GAP, half + GAP), vec2(side, half))];
    }
    let plan = rows(n);
    let mut out = Vec::with_capacity(n);
    let mut y = 0.0;
    for (r, &cols) in plan.iter().enumerate() {
        let w = (width - GAP * (cols as f32 - 1.0)) / cols as f32;
        // One wide cell is a banner; a lone pair stands tall; the rest are near square.
        let h = match (cols, plan.len()) {
            (1, _) => width * 0.5,
            (2, 1) => w * 1.1,
            (2, _) => w * 0.75,
            _ => w * 0.9,
        };
        for c in 0..cols {
            if out.len() < n {
                out.push(Rect::from_min_size(pos2(c as f32 * (w + GAP), y), vec2(w, h)));
            }
        }
        y += h + if r + 1 < plan.len() { GAP } else { 0.0 };
    }
    out
}

/// The part of a picture of `natural` size that fills a cell of `cell` size (uv, 0..1): centered, cropped.
pub(in crate::ui::messages) fn crop(natural: Option<Vec2>, cell: Vec2) -> Rect {
    let Some(n) = natural.filter(|n| n.x > 0.0 && n.y > 0.0) else { return Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)) };
    let scale = (cell.x / n.x).max(cell.y / n.y);
    Rect::from_center_size(pos2(0.5, 0.5), vec2((cell.x / (n.x * scale)).min(1.0), (cell.y / (n.y * scale)).min(1.0)))
}

/// Draws the mosaic at the cursor, up to `width` wide; returns the clicked tile.
pub(in crate::ui::messages) fn draw(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, tiles: &[Tile<'_>], width: f32) -> Option<usize> {
    let pal = lc.pal;
    let rects = cells(tiles.len(), width);
    let total = rects.last().map_or(0.0, |r| r.bottom());
    let (area, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
    let hidden = hidden_word(cx, msg);
    let ppp = ui.ctx().pixels_per_point();
    let mut clicked = None;
    for (i, (tile, cell)) in tiles.iter().zip(&rects).enumerate() {
        let rect = cell.translate(area.min.to_vec2());
        if !ui.is_rect_visible(rect) {
            continue;
        }
        if ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| super::filter::veiled(ui, cx, &pal, tile.key, rect.size(), tile.veil)).inner {
            continue;
        }
        if covered(tile.spoiler, cx.state.spoilers_open(), hidden, cx.view.revealed_spoilers.contains(&tile.key)) {
            let label = if tile.spoiler { "Spoiler" } else { "Hidden" };
            if ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| cover(ui, &pal, rect.size(), label)).inner {
                cx.view.revealed_spoilers.insert(tile.key);
                ui.ctx().request_repaint();
            }
            continue;
        }
        let resp = ui.interact(rect, ui.make_persistent_id(("rc_mosaic", tile.key, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        targets::note(ui.ctx(), rect, || (tile.item)().map(|i| targets::Target::Media(Box::new(i))));
        // Pixels for the crop: the picture scaled so it fills the cell.
        let want = tile.natural.map_or(rect.size(), |n| n * (rect.width() / n.x).max(rect.height() / n.y)) * ppp;
        let radius = ui.visuals().widgets.noninteractive.corner_radius;
        let animate = tile.gif && (lc.animate_always || resp.hovered());
        match (tile.url)(want.x.ceil() as u32, want.y.ceil() as u32).and_then(|url| cx.images.get(ui.ctx(), &url, want.max_elem().ceil() as u32, animate)) {
            Some(tex) => egui::Image::new(tex).uv(crop(tile.natural, rect.size())).corner_radius(radius).paint_at(ui, rect),
            None => {
                ui.painter().rect_filled(rect, radius, ui.visuals().widgets.inactive.bg_fill);
            }
        }
        if !tile.video {
            super::apps::button(ui, cx, lc, msg, rect, tile.key.1);
        }
        if tile.video {
            let d = Rect::from_center_size(rect.center(), Vec2::splat(44.0f32.min(rect.width().min(rect.height()) - 8.0)));
            ui.painter().circle_filled(d.center(), d.width() / 2.0, pal.tk.media_scrim);
            icons::paint(ui.painter(), Icon::Play, Rect::from_center_size(d.center(), Vec2::splat(d.width() / 2.0)), pal.tk.on_media, Color32::BLACK);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Play video"));
        }
        if let Some(alt) = tile.alt {
            alt_badge(ui, &pal, &resp, alt, tile.chip, (tile.key.0, tile.key.1 + i));
        }
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_count_fills_its_width_without_overlap() {
        for n in 2..=MAX_TILES {
            let c = cells(n, 400.0);
            assert_eq!(c.len(), n, "{n} cells");
            for (i, a) in c.iter().enumerate() {
                assert!(a.min.x >= -0.01 && a.max.x <= 400.01 && a.width() > 20.0 && a.height() > 20.0, "{n}: {a:?}");
                for b in &c[i + 1..] {
                    assert!(!a.shrink(0.5).intersects(*b), "{n}: {a:?} overlaps {b:?}");
                }
            }
            assert!((c.iter().map(|r| r.max.x).fold(0.0, f32::max) - 400.0).abs() < 0.01, "{n} spans the width");
        }
    }

    #[test]
    fn a_trio_is_one_tall_cell_and_two_stacked() {
        let c = cells(3, 400.0);
        assert!(c[0].height() > c[1].height() && (c[1].left() - c[2].left()).abs() < 0.01 && c[2].top() > c[1].bottom());
        assert!((c[0].bottom() - c[2].bottom()).abs() < 0.01, "both columns end together");
    }

    #[test]
    fn more_than_ten_are_not_laid_out() {
        assert_eq!(cells(14, 400.0).len(), MAX_TILES);
    }

    #[test]
    fn crop_fills_the_cell_and_centers() {
        // A wide picture in a square cell: the middle half of its width.
        let uv = crop(Some(vec2(400.0, 200.0)), vec2(100.0, 100.0));
        assert!((uv.width() - 0.5).abs() < 1e-5 && (uv.height() - 1.0).abs() < 1e-5 && (uv.center().x - 0.5).abs() < 1e-5);
        // A tall one in a wide cell: the middle band of its height.
        let uv = crop(Some(vec2(100.0, 400.0)), vec2(200.0, 100.0));
        assert!((uv.height() - 0.125).abs() < 1e-5 && (uv.width() - 1.0).abs() < 1e-5);
        assert_eq!(crop(None, vec2(10.0, 10.0)), Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)));
    }
}
