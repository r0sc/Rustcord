//! Components V2: a message made of layout pieces instead of text and an embed. Text displays
//! (markdown), sections (up to three texts with a thumbnail or a button beside them), media
//! galleries, files, separators and containers with an accent bar and an optional spoiler cover;
//! action rows sit among them as in classic messages. Drawn read-only apart from the buttons and
//! menus, which work as everywhere. Nothing here moves at rest.

use super::super::media::{self, filter, mosaic};
use super::*;
use crate::model::{Attachment, EmbedMedia, GalleryItem};

/// Gap between pieces.
const GAP: f32 = 8.0;
/// A section's thumbnail.
const THUMB: f32 = 80.0;
/// Pieces nest this deep at most (a container holds sections; Discord allows no more).
const MAX_DEPTH: usize = 3;
/// Pieces drawn per message (Discord's own limit is 40).
const MAX_PIECES: usize = 40;
/// Widest a container grows.
const CONTAINER_W: f32 = 560.0;

/// `revealed_spoilers` keys: one per piece (by its place in the tree), and one per gallery tile.
const PIECE_KEY: usize = 100_000;
const TILE_KEY: usize = 1_000_000;

/// The layout of `msg`, drawn under its other parts. A classic message has none.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let top = msg.layout();
    if top.is_empty() {
        return;
    }
    let bg = row_bg(cx, &lc.pal, msg);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        for (i, c) in top.iter().take(MAX_PIECES).enumerate() {
            piece(ui, cx, lc, msg, c, bg, place(0, i), 0);
        }
    });
}

/// Where a piece sits: unique per message for the fixed depth and 41 pieces a level.
fn place(parent: usize, index: usize) -> usize {
    parent * (MAX_PIECES + 1) + index + 1
}

/// Hash of what sets the height of the layout (the row cache): how many pieces, how long their
/// texts, what is shown of the pictures.
pub(super) fn key(m: &Message) -> (usize, usize) {
    fn walk(cs: &[Component], depth: usize) -> (usize, usize) {
        cs.iter().fold((0, 0), |(n, len), c| {
            let (cn, clen) = if depth < MAX_DEPTH { walk(&c.components, depth + 1) } else { (0, 0) };
            let (an, alen) = c.accessory.as_deref().map_or((0, 0), |a| walk(std::slice::from_ref(a), depth + 1));
            let own = c.content.as_ref().map_or(0, String::len) + c.items.len() + c.label.as_ref().map_or(0, String::len) + usize::from(c.spoiler) + usize::from(c.divider == Some(false)) + usize::from(c.spacing.unwrap_or(1));
            (n + 1 + cn + an, len + own + clen + alen)
        })
    }
    walk(m.layout(), 0)
}

#[allow(clippy::too_many_arguments)]
fn piece(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, bg: Color32, at: usize, depth: usize) {
    if depth >= MAX_DEPTH {
        return;
    }
    match c.kind {
        ct::ACTION_ROW => {
            if !c.components.is_empty() {
                super::row_of(ui, cx, lc, msg, c);
            }
        }
        ct::TEXT_DISPLAY => text(ui, cx, lc, msg, c, bg, at),
        ct::SECTION => section(ui, cx, lc, msg, c, bg, at),
        ct::THUMBNAIL => thumbnail(ui, cx, lc, msg, c, at),
        ct::MEDIA_GALLERY => gallery(ui, cx, lc, msg, c, at),
        ct::FILE => file(ui, cx, lc, msg, c, at),
        ct::SEPARATOR => separator(ui, &lc.pal, c),
        ct::CONTAINER => container(ui, cx, lc, msg, c, bg, at, depth),
        _ => {}
    }
}

/// A markdown block.
fn text(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, bg: Color32, at: usize) {
    let Some(t) = c.content.as_deref().filter(|t| !t.trim().is_empty()) else { return };
    let opts = MdOpts { guild_id: lc.guild_id, mentions: &msg.mentions, id_salt: Id(msg.id.0 ^ ((at as u64 + 100) << 40)), color: None, highlight: &[], bg: Some(bg) };
    markdown::render(ui, cx, t, &opts);
}

/// The width a section's accessory takes: a thumbnail's square, or a button as wide as its label.
fn accessory_width(ui: &egui::Ui, pal: &Pal, a: &Component) -> f32 {
    match a.kind {
        ct::THUMBNAIL => THUMB,
        ct::BUTTON => {
            let label = a.label.as_deref().unwrap_or_default();
            let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(pal.ui()), pal.text).size().x;
            // Padding, an emoji, the arrow of a link.
            text + 40.0 + if a.emoji.is_some() { 26.0 } else { 0.0 } + if a.url.is_some() || a.style == 6 { 28.0 } else { 0.0 }
        }
        _ => 0.0,
    }
}

/// Texts at the left, the thumbnail or button flush right, level with the top.
fn section(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, bg: Color32, at: usize) {
    let acc = c.accessory.as_deref().filter(|a| matches!(a.kind, ct::THUMBNAIL | ct::BUTTON));
    let width = ui.available_width();
    let beside = acc.map_or(0.0, |a| accessory_width(ui, &lc.pal, a).min(width * 0.5));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, GAP);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.set_width(if beside > 0.0 { (width - beside - 12.0).max(120.0) } else { width });
            for (i, t) in c.components.iter().take(3).enumerate() {
                if t.kind == ct::TEXT_DISPLAY {
                    text(ui, cx, lc, msg, t, bg, place(at, i));
                }
            }
        });
        // Flush with the right edge whatever its width turns out to be (the estimate above only
        // leaves room for it).
        if let Some(a) = acc {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| match a.kind {
                ct::THUMBNAIL => thumbnail(ui, cx, lc, msg, a, place(at, 3)),
                _ => super::button_of(ui, cx, lc, msg, a),
            });
        }
    });
}

/// The `size` square of a picture: cropped to fill it, a click opens the lightbox.
fn thumbnail(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, at: usize) {
    let Some(m) = &c.media else { return };
    picture(ui, cx, lc, msg, m, c.description.as_deref(), c.spoiler, (msg.id, PIECE_KEY + at), Some(Vec2::splat(THUMB)));
}

/// One picture: a square cell (`cell`) cropped to fill, or its natural shape within the usual
/// media box. Covered by its spoiler cover or the media filter until the user clicks it.
#[allow(clippy::too_many_arguments)]
fn picture(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, m: &EmbedMedia, alt: Option<&str>, spoiler: bool, key: (Id, usize), cell: Option<Vec2>) {
    let pal = lc.pal;
    let natural = media::natural_size(m.width, m.height);
    let max = media::media_box(ui, super::super::MAX_MEDIA);
    let size = cell.unwrap_or_else(|| media::fit_size(natural, max));
    let hidden = hidden_word(cx, msg);
    let item = || crate::ui::viewer::component_image_item(m, alt);
    if filter::veiled(ui, cx, &pal, key, size, filter::veil(cx.state, msg, false)) {
        return;
    }
    if covered(spoiler, cx.state.spoilers_open(), hidden, cx.view.revealed_spoilers.contains(&key)) {
        if cover(ui, &pal, size, if spoiler { "Spoiler" } else { "Hidden" }) {
            cx.view.revealed_spoilers.insert(key);
            ui.ctx().request_repaint();
        }
        return;
    }
    // Only proxied media is shown; third-party hosts are never contacted directly.
    let px = size * ui.ctx().pixels_per_point();
    let Some(url) = cdn::embed_media_url(m, px.x.round() as u32, px.y.round() as u32) else { return };
    let resp = match cell {
        Some(cell) => {
            let (rect, resp) = ui.allocate_exact_size(cell, Sense::click());
            let radius = ui.visuals().widgets.noninteractive.corner_radius;
            match cx.images.get(ui.ctx(), &url, (px.max_elem().ceil() as u32).max(1), is_gif(m) && (lc.animate_always || resp.hovered())) {
                Some(tex) => Image::new(tex).uv(mosaic::crop(natural, cell)).corner_radius(radius).paint_at(ui, rect),
                None => {
                    ui.painter().rect_filled(rect, radius, ui.visuals().widgets.inactive.bg_fill);
                }
            }
            resp
        }
        // GIFs move as uploads do: always with "Play animated GIFs" on, else while hovered.
        None => images::fit_image(ui, cx.images, &url, max, natural, is_gif(m) && (lc.animate_always || ui.rect_contains_pointer(Rect::from_min_size(ui.cursor().min, size)))),
    };
    let mut resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if let Some(a) = alt.filter(|a| !a.is_empty()) {
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, a));
        resp = resp.on_hover_text(a);
    }
    targets::note(ui.ctx(), resp.rect, || item().map(|i| targets::Target::Media(Box::new(i))));
    media::apps::button(ui, cx, lc, msg, resp.rect, key.1);
    if resp.clicked()
        && let Some(i) = item()
    {
        media::open_viewer(ui.ctx(), cx, lc, msg, &i);
    }
}

fn is_gif(m: &EmbedMedia) -> bool {
    m.content_type.as_deref() == Some("image/gif") || m.url.split('?').next().is_some_and(|u| u.to_ascii_lowercase().ends_with(".gif"))
}

/// The pictures of a gallery: one at its natural shape, several as the mosaic of uploads. A
/// video among them is a file card (its poster is not on the proxy).
fn gallery(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, at: usize) {
    let is_video = |m: &EmbedMedia| m.content_type.as_deref().is_some_and(|t| t.starts_with("video/"));
    let items: Vec<(&EmbedMedia, &GalleryItem)> = c.items.iter().filter_map(|i| i.media.as_ref().map(|m| (m, i))).take(mosaic::MAX_TILES).collect();
    let (videos, pictures): (Vec<_>, Vec<_>) = items.into_iter().partition(|(m, _)| is_video(m));
    if let [(m, i)] = pictures[..] {
        picture(ui, cx, lc, msg, m, i.description.as_deref(), i.spoiler, (msg.id, TILE_KEY + at * 16), None);
    } else if !pictures.is_empty() {
        let tiles: Vec<mosaic::Tile> = pictures
            .iter()
            .enumerate()
            .map(|(k, (m, i))| mosaic::Tile {
                url: Box::new(move |w, h| cdn::embed_media_url(m, w, h)),
                natural: media::natural_size(m.width, m.height),
                gif: is_gif(m),
                video: false,
                spoiler: i.spoiler,
                veil: filter::veil(cx.state, msg, false),
                alt: i.description.as_deref().filter(|d| !d.is_empty()),
                chip: false,
                key: (msg.id, TILE_KEY + at * 16 + k),
                item: Box::new(move || crate::ui::viewer::component_image_item(m, i.description.as_deref())),
            })
            .collect();
        let width = ui.available_width().min(media::MOSAIC_WIDTH);
        if let Some(k) = mosaic::draw(ui, cx, lc, msg, &tiles, width)
            && let Some(item) = crate::ui::viewer::component_image_item(pictures[k].0, pictures[k].1.description.as_deref())
        {
            media::open_viewer(ui.ctx(), cx, lc, msg, &item);
        }
    }
    for (m, _) in videos {
        file_card(ui, &lc.pal, m, None, None);
    }
}

/// A file card from its media (the same chip as an upload).
fn file_card(ui: &mut egui::Ui, pal: &Pal, m: &EmbedMedia, name: Option<&str>, size: Option<u64>) {
    let filename = name.filter(|n| !n.is_empty()).map_or_else(|| crate::media::net::file_name(&m.url), str::to_owned);
    let a = Attachment { filename, url: m.url.clone(), size: size.unwrap_or(0), ..Default::default() };
    media::file_chip(ui, pal, &a);
}

fn file(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, at: usize) {
    let Some(m) = &c.file else { return };
    let key = (msg.id, PIECE_KEY + at);
    if covered(c.spoiler, cx.state.spoilers_open(), false, cx.view.revealed_spoilers.contains(&key)) {
        if cover(ui, &lc.pal, vec2(ui.available_width().min(280.0), FILE_H), "Spoiler") {
            cx.view.revealed_spoilers.insert(key);
            ui.ctx().request_repaint();
        }
        return;
    }
    file_card(ui, &lc.pal, m, c.name.as_deref(), c.size);
}

/// Padding around a line, small (1) or large (2); no line when the app turned the divider off.
fn separator(ui: &mut egui::Ui, pal: &Pal, c: &Component) {
    let pad = spacing_px(c.spacing);
    ui.add_space((pad - GAP).max(0.0));
    if c.divider != Some(false) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, pal.tk.rule);
    }
    ui.add_space((pad - GAP).max(0.0));
}

/// A file card's height.
const FILE_H: f32 = 66.0;

/// About how tall a piece is drawn, so the cover of a spoiler container is as tall as what it
/// hides and not a fixed strip: a text 22 px a line (about 70 characters), a section its texts or its
/// thumbnail, a gallery 240, a file card, a separator's padding, a row of controls 40, a container
/// its pieces and its 24 px of padding; `GAP` between pieces.
fn estimate_height(c: &Component, depth: usize) -> f32 {
    let inner = |cs: &[Component]| cs.iter().take(MAX_PIECES).map(|p| estimate_height(p, depth + 1)).sum::<f32>() + GAP * cs.len().saturating_sub(1) as f32;
    match c.kind {
        ct::TEXT_DISPLAY => c.content.as_deref().map_or(0.0, |t| t.lines().map(|l| (l.chars().count() as f32 / 70.0).ceil().max(1.0)).sum::<f32>() * 22.0),
        ct::SECTION => inner(&c.components).max(if c.accessory.as_ref().is_some_and(|a| a.kind == ct::THUMBNAIL) { THUMB } else { 0.0 }),
        ct::MEDIA_GALLERY => 240.0,
        ct::FILE => FILE_H,
        ct::SEPARATOR => spacing_px(c.spacing) * 2.0 + 1.0,
        ct::ACTION_ROW => 40.0,
        ct::CONTAINER if depth < MAX_DEPTH => inner(&c.components) + 24.0,
        _ => 0.0,
    }
}

/// The cover of a spoiler container: its estimated height, never a sliver and never a screenful.
fn cover_height(c: &Component) -> f32 {
    estimate_height(c, 0).clamp(56.0, 640.0)
}

/// Discord's two paddings: 8 px small, 16 px large.
fn spacing_px(spacing: Option<u8>) -> f32 {
    if spacing == Some(2) { 16.0 } else { 8.0 }
}

/// A card with its pieces inside and the accent colour as the left edge (as an embed's).
#[allow(clippy::too_many_arguments)]
fn container(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, bg: Color32, at: usize, depth: usize) {
    let pal = lc.pal;
    let key = (msg.id, PIECE_KEY + at);
    if covered(c.spoiler, cx.state.spoilers_open(), false, cx.view.revealed_spoilers.contains(&key)) {
        if cover(ui, &pal, vec2(ui.available_width().min(CONTAINER_W), cover_height(c)), "Spoiler") {
            cx.view.revealed_spoilers.insert(key);
            ui.ctx().request_repaint();
        }
        return;
    }
    let fill = ui.painter().add(Shape::Noop);
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 12, top: 12, bottom: 12 })
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(CONTAINER_W));
            ui.spacing_mut().item_spacing = vec2(6.0, GAP);
            for (i, child) in c.components.iter().take(MAX_PIECES).enumerate() {
                piece(ui, cx, lc, msg, child, bg, place(at, i), depth + 1);
            }
        })
        .response
        .rect;
    let r = pal.radius;
    let shapes = match c.accent_color {
        Some(color) => {
            let inner = Rect::from_min_max(pos2(rect.left() + 4.0, rect.top()), rect.max);
            let card = CornerRadius { nw: r.saturating_sub(1), sw: r.saturating_sub(1), ne: r, se: r };
            // The card's edge is drawn like a plain container's, apart from the accent bar's side.
            vec![Shape::rect_filled(rect, r, rgb(color)), Shape::rect_filled(inner, card, pal.surface), Shape::rect_stroke(inner, card, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside)]
        }
        None => vec![Shape::rect_filled(rect, r, pal.surface), Shape::rect_stroke(rect, r, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside)],
    };
    ui.painter().set(fill, Shape::Vec(shapes));
}

/// `RUSTCORD_MSG_DEMO=components-v2` (offline only): a layout message with every piece.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
    if !demo("components-v2") || !crate::config::offline_mode() {
        return;
    }
    let author = super::super::super::forward::demo_author(cx.state);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let Some(list) = cx.state.messages.get_mut(&ch) else { return };
    let Some(newest) = list.msgs.last().map(|m| (m.id, m.timestamp.clone())) else { return };
    let part = |kind: u8| Component { kind, ..Default::default() };
    let texts = |s: &str| Component { content: Some(s.into()), ..part(ct::TEXT_DISPLAY) };
    let button = |style: u8, label: &str, custom: Option<&str>, url: Option<&str>| Component { style, label: Some(label.into()), custom_id: custom.map(Into::into), url: url.map(Into::into), ..part(ct::BUTTON) };
    let row = |children: Vec<Component>| Component { components: children, ..part(ct::ACTION_ROW) };
    let section = |lines: &[&str], accessory: Component| Component { components: lines.iter().map(|l| texts(l)).collect(), accessory: Some(Box::new(accessory)), ..part(ct::SECTION) };
    // No proxied picture offline: the thumbnails show their placeholder.
    let media = |w: u32, h: u32| Some(EmbedMedia { url: "https://cdn.discordapp.com/attachments/1/2/pic.png".into(), proxy_url: Some("https://media.discordapp.net/attachments/1/2/pic.png".into()), width: Some(w), height: Some(h), content_type: Some("image/png".into()) });
    let thumb = || Component { media: media(256, 256), description: Some("A crab on a keyboard".into()), ..part(ct::THUMBNAIL) };
    let item = |spoiler: bool| GalleryItem { media: media(640, 480), description: Some("A sample picture".into()), spoiler };
    let layout = vec![
        Component {
            accent_color: Some(0xE8_6A_2C),
            components: vec![
                texts("## Release 0.9\nThe **notes** are ready, with `code` and a [link](https://doc.rust-lang.org/book/)."),
                section(&["**Maintainer**", "Ferris, since 2015"], thumb()),
                Component { spacing: Some(2), ..part(ct::SEPARATOR) },
                section(&["Read the changelog before updating."], button(5, "Open the changelog", None, Some("https://doc.rust-lang.org/book/"))),
                Component { divider: Some(false), ..part(ct::SEPARATOR) },
                Component { items: vec![item(false), item(false), item(true)], ..part(ct::MEDIA_GALLERY) },
                Component { file: Some(EmbedMedia { url: "https://cdn.discordapp.com/attachments/1/2/notes.pdf".into(), ..Default::default() }), name: Some("release-notes.pdf".into()), size: Some(48_213), ..part(ct::FILE) },
                row(vec![button(1, "Approve", Some("approve"), None), button(2, "Later", Some("later"), None)]),
            ],
            ..part(ct::CONTAINER)
        },
        Component { components: vec![texts("Spoiler: the build is green.")], spoiler: true, ..part(ct::CONTAINER) },
        texts("Below the cards, a plain text display."),
    ];
    list.msgs.push(Message { id: Id(newest.0.0 + (1 << 22)), channel_id: ch, guild_id, author, timestamp: newest.1, flags: crate::model::message_flag::IS_COMPONENTS_V2, components: layout, ..Message::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2(json: &str) -> Message {
        serde_json::from_str(&format!(r#"{{"id":"5","flags":32768,"components":{json}}}"#)).unwrap()
    }

    #[test]
    fn a_layout_message_parses_every_piece() {
        let m = v2(
            r#"[{"type":17,"accent_color":15231532,"spoiler":false,"components":[
                 {"type":10,"content":"hi"},
                 {"type":9,"components":[{"type":10,"content":"a"}],"accessory":{"type":11,"media":{"url":"https://cdn.discordapp.com/a.png","proxy_url":"https://media.discordapp.net/a.png","width":64,"height":32},"description":"alt"}},
                 {"type":9,"components":[{"type":10,"content":"b"}],"accessory":{"type":2,"style":1,"label":"Go","custom_id":"go"}},
                 {"type":12,"items":[{"media":{"url":"https://x/a.png"},"description":"d","spoiler":true},{"media":"nope"}]},
                 {"type":13,"file":{"url":"https://cdn.discordapp.com/f.pdf"},"name":"f.pdf","size":10,"spoiler":true},
                 {"type":14,"divider":false,"spacing":2},
                 {"type":1,"components":[{"type":2,"style":2,"custom_id":"x"}]}]}]"#,
        );
        let c = &m.layout()[0];
        assert_eq!((c.kind, c.accent_color, c.components.len()), (ct::CONTAINER, Some(15_231_532), 7));
        let sec = &c.components[1];
        assert_eq!(sec.accessory.as_ref().map(|a| (a.kind, a.description.as_deref())), Some((ct::THUMBNAIL, Some("alt"))));
        assert_eq!(sec.accessory.as_ref().and_then(|a| a.media.as_ref()).map(|m| (m.width, m.height)), Some((Some(64), Some(32))));
        assert_eq!(c.components[2].accessory.as_ref().map(|a| a.kind), Some(ct::BUTTON));
        let g = &c.components[3];
        assert_eq!((g.items.len(), g.items[0].spoiler, g.items[1].media.is_none()), (2, true, true), "a wrong item stays but has no picture");
        let f = &c.components[4];
        assert_eq!((f.name.as_deref(), f.size, f.spoiler), (Some("f.pdf"), Some(10), true));
        assert_eq!((c.components[5].divider, c.components[5].spacing), (Some(false), Some(2)));
        assert_eq!(m.component_rows().count(), 0, "the classic row drawing leaves a layout alone");
    }

    #[test]
    fn a_spoiler_cover_is_as_tall_as_what_it_hides() {
        let m = v2(r#"[{"type":17,"spoiler":true,"components":[{"type":10,"content":"one line"},{"type":9,"components":[{"type":10,"content":"a"}],"accessory":{"type":11}},{"type":12,"items":[]},{"type":1,"components":[]}]}]"#);
        let c = &m.layout()[0];
        // 22 + 8 + 80 + 8 + 240 + 8 + 40 + 24 padding, 3 gaps.
        assert_eq!(estimate_height(c, 0), 22.0 + 80.0 + 240.0 + 40.0 + 24.0 + 3.0 * GAP);
        let tiny = v2(r#"[{"type":17,"components":[{"type":10,"content":"x"}]}]"#);
        assert_eq!(cover_height(&tiny.layout()[0]), 56.0, "never a sliver");
        let long = v2(&format!(r#"[{{"type":17,"components":[{{"type":10,"content":"{}"}}]}}]"#, "w".repeat(70 * 60)));
        assert_eq!(cover_height(&long.layout()[0]), 640.0, "never a screenful");
        let lines = v2(r#"[{"type":10,"content":"a\nb\nc"}]"#);
        assert_eq!(estimate_height(&lines.layout()[0], 0), 66.0, "a line each");
    }

    #[test]
    fn a_classic_message_has_no_layout() {
        let m: Message = serde_json::from_str(r#"{"id":"5","flags":0,"components":[{"type":10,"content":"x"}]}"#).unwrap();
        assert!(m.layout().is_empty());
    }

    #[test]
    fn pieces_have_their_own_place_and_the_key_follows_the_tree() {
        assert_ne!(place(0, 0), place(0, 1));
        assert_ne!(place(place(0, 0), 0), place(place(0, 1), 0));
        let a = v2(r#"[{"type":10,"content":"abc"}]"#);
        let b = v2(r#"[{"type":17,"components":[{"type":10,"content":"abc"}]}]"#);
        let c = v2(r#"[{"type":10,"content":"abcd"}]"#);
        assert_ne!(key(&a), key(&b), "a container adds a piece");
        assert_ne!(key(&a), key(&c), "a longer text changes the height");
        assert_eq!(spacing_px(None), 8.0);
        assert_eq!(spacing_px(Some(2)), 16.0);
    }
}
