use super::*;

/// Attachments, stickers and embeds, filtered by Settings > Chat.
pub(super) fn media_parts(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let view = &cx.state.account.settings;
    let (links, embeds) = (view.chat_shows(10), view.chat_shows(12));
    attachments(ui, cx, lc, msg);
    stickers(ui, cx, lc, msg);
    if msg.flags & SUPPRESS_EMBEDS == 0 {
        let media = |e: &Embed| matches!(e.kind.as_deref(), Some("image" | "gifv")) || super::super::viewer::plays_inline(e);
        for (i, e) in msg.embeds.iter().enumerate().filter(|(_, e)| if media(e) { links } else { embeds }) {
            embed(ui, cx, lc, msg, e, i);
        }
    }
}

/// The lightbox (viewer.rs) on `msg`'s media at `item`, with the author as the header shows them.
fn open_viewer(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, item: &super::super::viewer::MediaItem) {
    let member = message_member(cx.state, lc.guild_id, msg);
    let author = super::super::viewer::Author {
        id: msg.author.id,
        name: cx.state.member_display_name(lc.guild_id, &msg.author, member.as_ref()),
        avatar: images::user_avatar_url(lc.guild_id, &msg.author, member.as_ref(), 64, false),
        time: format_timestamp(&msg.timestamp),
    };
    super::super::viewer::open(ctx, cx, msg, Some(author), item);
}

fn attachments(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let pal = lc.pal;
    for (i, a) in msg.attachments.iter().enumerate() {
        // Settings > Chat > "When uploaded" off: every upload as a file card.
        if !(a.is_image() || a.is_video()) || !cx.state.account.settings.chat_shows(9) {
            if !crate::plugins::voice_messages::player(ui, msg, a, cx.settings.voice_output.as_deref()) {
                file_chip(ui, &pal, a);
            }
            continue;
        }
        let natural = natural_size(a.width, a.height);
        let max = media_box(ui, MAX_MEDIA);
        let shown = fit_size(natural, max);
        let key = (msg.id, 1000 + i);
        let hidden = hidden_word(cx, msg);
        if covered(a.is_spoiler(), cx.state.spoilers_open(), hidden, cx.view.revealed_spoilers.contains(&key)) {
            if cover(ui, &pal, shown, if a.is_spoiler() { "Spoiler" } else { "Hidden" }) {
                cx.view.revealed_spoilers.insert(key);
                ui.ctx().request_repaint();
            }
            continue;
        }
        // Videos play in place (viewer.rs); Full screen opens the lightbox.
        if a.is_video() {
            let item = super::super::viewer::attachment_item(a);
            if super::super::viewer::video(ui, cx, &item, max) {
                open_viewer(ui.ctx(), cx, lc, msg, &item);
            }
            continue;
        }
        let px = shown * ui.ctx().pixels_per_point();
        let url = cdn::attachment_preview_url(a, px.x.round() as u32, px.y.round() as u32);
        // GIFs move like gifv: always with "Play animated GIFs" on, else while hovered.
        let animate = is_gif(a) && (lc.animate_always || ui.rect_contains_pointer(Rect::from_min_size(ui.cursor().min, shown)));
        let r = images::fit_image(ui, cx.images, &url, max, natural, animate)
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&a.filename);
        // ImageZoom: a held click shows the lens instead of opening the image.
        if crate::plugins::media::image_zoom(ui, cx.images, &r, &url) {
            continue;
        }
        if r.clicked() {
            open_viewer(ui.ctx(), cx, lc, msg, &super::super::viewer::attachment_item(a));
        }
        if let Some(alt) = a.alt() {
            alt_badge(ui, &pal, &r, alt, (msg.id, i));
        }
    }
}

/// The ALT chip at an image's bottom-left corner; a click opens the author's description in a
/// popup. The image's accessible name becomes the description too.
fn alt_badge(ui: &mut egui::Ui, pal: &Pal, image: &egui::Response, alt: &str, salt: (Id, usize)) {
    image.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, alt));
    let g = ui.painter().layout_no_wrap("ALT".into(), FontId::new(pal.badge(), bold_family()), pal.tk.on_media);
    let chip = Rect::from_min_size(image.rect.left_bottom() + vec2(8.0, -8.0 - g.size().y - 6.0), g.size() + vec2(10.0, 6.0));
    let resp = ui.interact(chip, ui.make_persistent_id(("rc_alt_badge", salt)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Show image description"));
    let p = ui.painter();
    p.rect_filled(chip, pal.radius / 2, if resp.hovered() { pal.tk.media_scrim.gamma_multiply(1.2) } else { pal.tk.media_scrim });
    p.galley(chip.center() - g.size() / 2.0, g, pal.tk.on_media);
    let resp = resp.on_hover_text("Image description");
    egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_max_width(320.0);
        ui.add(Label::new(RichText::new("Image description").size(pal.meta()).family(bold_family()).color(pal.muted)).selectable(false));
        ui.add(Label::new(alt).wrap());
    });
}

fn file_chip(ui: &mut egui::Ui, pal: &Pal, a: &Attachment) {
    Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, pal.tk.rule))
        .corner_radius(pal.card_radius())
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(420.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                icons::paint(ui.painter(), Icon::File, r, pal.muted, pal.surface);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let name = RichText::new(&a.filename).color(pal.link);
                    if ui.add(Label::new(name).truncate().sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Open in browser").clicked()
                        && markdown::is_web_scheme(&a.url)
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&a.url));
                    }
                    ui.add(Label::new(RichText::new(human_size(a.size)).size(pal.meta()).color(pal.muted)).selectable(false));
                });
            });
        });
}

fn stickers(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    for s in &msg.sticker_items {
        match cdn::sticker_url(s.id, s.format_type, 320) {
            Some(url) => {
                let size = vec2(160.0, 160.0);
                images::fit_image(ui, cx.images, &url, size, Some(size), true).on_hover_text(&s.name);
            }
            // Lottie stickers are vector animations; show the name.
            None => {
                ui.label(RichText::new(format!("[Sticker: {}]", s.name)).italics().color(lc.pal.muted));
            }
        }
    }
}

fn embed(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, idx: usize) {
    let kind = e.kind.as_deref().unwrap_or("rich");
    // gifv and proxied videos play in place, images open the lightbox (viewer.rs).
    let item = matches!(kind, "image" | "gifv" | "video").then(|| super::super::viewer::embed_item(e)).flatten();
    if item.is_some() || matches!(kind, "image" | "gifv") {
        let max = media_box(ui, MAX_MEDIA);
        let size = e.thumbnail.as_ref().or(e.image.as_ref()).or(e.video.as_ref()).map_or(max, |m| fit_size(natural_size(m.width, m.height), max));
        if embed_covered(ui, cx, lc, msg, size) {
            return;
        }
    }
    match (kind, item) {
        (_, Some(item)) if item.play_url.is_some() => {
            let max = media_box(ui, MAX_MEDIA);
            let open = if item.kind == super::super::viewer::Kind::Gifv { super::super::viewer::gifv(ui, cx, &item, max) } else { super::super::viewer::video(ui, cx, &item, max) };
            if open {
                open_viewer(ui.ctx(), cx, lc, msg, &item);
            }
        }
        ("image" | "gifv", item) => {
            // Media-only embeds keep the picture in `thumbnail`; gifv without a proxied video has its still.
            if let Some(m) = e.thumbnail.as_ref().or(e.image.as_ref()) {
                let (natural, max) = (natural_size(m.width, m.height), media_box(ui, MAX_MEDIA));
                let px = fit_size(natural, max) * ui.ctx().pixels_per_point();
                // Only proxied media is shown; third-party hosts are never contacted directly.
                let Some(url) = cdn::embed_media_url(m, px.x.round() as u32, px.y.round() as u32) else { return };
                let r = images::fit_image(ui, cx.images, &url, max, natural, kind == "gifv").on_hover_cursor(CursorIcon::PointingHand);
                if r.clicked()
                    && let Some(item) = item
                {
                    open_viewer(ui.ctx(), cx, lc, msg, &item);
                }
            }
        }
        ("poll_result", _) => super::super::polls::result_card(ui, cx, &lc.pal, lc.ch, msg, e),
        _ => embed_card(ui, cx, lc, msg, e, kind, idx),
    }
}

fn embed_card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, kind: &str, idx: usize) {
    let pal = lc.pal;
    let small_thumb = e.thumbnail.is_some() && !matches!(kind, "article" | "video");
    let bg = ui.painter().add(Shape::Noop);
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 12, top: 12, bottom: 12 })
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(520.0));
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    if small_thumb {
                        ui.set_max_width((ui.available_width() - 92.0).max(120.0));
                    }
                    embed_text(ui, cx, lc, msg, e, idx, small_thumb);
                });
                if small_thumb && let Some(t) = &e.thumbnail {
                    embed_media(ui, cx, lc, msg, e, t, vec2(80.0, 80.0));
                }
            });
            let big = media_box(ui, vec2(400.0, 300.0));
            if let Some(img) = &e.image {
                embed_media(ui, cx, lc, msg, e, img, big);
            }
            if !small_thumb && let Some(t) = &e.thumbnail {
                embed_media(ui, cx, lc, msg, e, t, big);
            }
            embed_footer(ui, cx, &pal, e);
        })
        .response
        .rect;
    // The card in the embed color, covered by the surface except a 4 px left edge: a
    // border that follows the rounded corners (the control radius, docs/DESIGN.md §10.3).
    let bar = e.color.filter(|&c| c != 0).map(rgb).unwrap_or(pal.muted.gamma_multiply(0.4));
    let r = pal.radius;
    let inner = Rect::from_min_max(pos2(rect.left() + 4.0, rect.top()), rect.max);
    let card = CornerRadius { nw: r.saturating_sub(1), sw: r.saturating_sub(1), ne: r, se: r };
    ui.painter().set(bg, Shape::Vec(vec![Shape::rect_filled(rect, r, pal.bg.blend(bar)), Shape::rect_filled(inner, card, pal.surface)]));
}

#[allow(clippy::too_many_arguments)]
fn embed_text(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, idx: usize, small_thumb: bool) {
    let pal = lc.pal;
    if let Some(name) = e.provider.as_ref().and_then(|p| p.name.as_deref()).filter(|n| !n.is_empty()) {
        ui.label(RichText::new(name).size(pal.meta()).color(pal.muted));
    }
    if let Some(a) = e.author.as_ref().filter(|a| !a.name.is_empty()) {
        ui.horizontal(|ui| {
            if let Some(icon) = &a.proxy_icon_url {
                images::circle_image(ui, cx.images, icon, 20.0, false);
            }
            link_or_label(ui, RichText::new(&a.name).size(pal.meta()).family(bold_family()).color(pal.text), a.url.as_deref());
        });
    }
    if let Some(title) = e.title.as_ref().filter(|t| !t.is_empty()) {
        let color = if e.url.as_deref().is_some_and(markdown::is_web_scheme) { pal.link } else { pal.text };
        link_or_label(ui, RichText::new(title).family(bold_family()).color(color), e.url.as_deref());
    }
    if let Some(d) = e.description.as_ref().filter(|d| !d.is_empty()) {
        let opts = MdOpts { guild_id: lc.guild_id, mentions: &msg.mentions, id_salt: sub_salt(msg.id, idx * 32), color: None, highlight: &[], bg: None };
        markdown::render(ui, cx, d, &opts);
    }
    // Inline fields share a row (up to 3, or 2 next to a thumbnail).
    let per_row = if small_thumb { 2 } else { 3 };
    let fields = &e.fields;
    let mut i = 0;
    while i < fields.len() {
        let n = if fields[i].inline { fields[i..].iter().take(per_row).take_while(|f| f.inline).count() } else { 1 };
        ui.columns(n, |cols| {
            for (k, col) in cols.iter_mut().enumerate() {
                let f = &fields[i + k];
                col.label(RichText::new(&f.name).size(pal.meta()).family(bold_family()).color(pal.text));
                let opts = MdOpts { guild_id: lc.guild_id, mentions: &msg.mentions, id_salt: sub_salt(msg.id, idx * 32 + i + k + 1), color: None, highlight: &[], bg: None };
                markdown::render(col, cx, &f.value, &opts);
            }
        });
        i += n;
    }
}

fn embed_footer(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, e: &Embed) {
    let text = e.footer.as_ref().map(|f| f.text.clone()).filter(|t| !t.is_empty());
    let time = e.timestamp.as_deref().map(|iso| time_labels(ui.ctx(), iso).header.clone()).filter(|t| !t.is_empty());
    let line = [text, time].into_iter().flatten().collect::<Vec<_>>().join(" • ");
    if line.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(icon) = e.footer.as_ref().and_then(|f| f.proxy_icon_url.as_deref()) {
            images::circle_image(ui, cx.images, icon, 16.0, false);
        }
        ui.label(RichText::new(line).size(pal.meta()).color(pal.muted));
    });
}

/// An embed card's image or thumbnail `m`: a click opens it in the lightbox; a video embed's
/// (YouTube, Twitch: no proxied file) opens the video in the browser.
fn embed_media(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, m: &EmbedMedia, max: Vec2) {
    let natural = natural_size(m.width, m.height);
    let px = fit_size(natural, max) * ui.ctx().pixels_per_point();
    // Only proxied media is shown; third-party hosts are never contacted directly.
    let Some(url) = cdn::embed_media_url(m, px.x.round() as u32, px.y.round() as u32) else { return };
    if embed_covered(ui, cx, lc, msg, fit_size(natural, max)) {
        return;
    }
    if !images::fit_image(ui, cx.images, &url, max, natural, false).on_hover_cursor(CursorIcon::PointingHand).clicked() {
        return;
    }
    match super::super::viewer::embed_image_item(e, m).filter(|_| e.kind.as_deref() != Some("video")) {
        Some(item) => open_viewer(ui.ctx(), cx, lc, msg, &item),
        None => {
            let target = e.url.as_deref().unwrap_or(m.url.as_str());
            if markdown::is_web_scheme(target) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(target));
            }
        }
    }
}

/// A hidden-word message's embed pictures sit under one cover (`(msg.id, 2000)`). True while covered.
fn embed_covered(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, size: Vec2) -> bool {
    let key = (msg.id, 2000);
    if !covered(false, true, hidden_word(cx, msg), cx.view.revealed_spoilers.contains(&key)) {
        return false;
    }
    if cover(ui, &lc.pal, size, "Hidden") {
        cx.view.revealed_spoilers.insert(key);
        ui.ctx().request_repaint();
    }
    true
}

fn link_or_label(ui: &mut egui::Ui, text: RichText, url: Option<&str>) {
    match url {
        Some(url) if markdown::is_web_scheme(url) => {
            ui.add(egui::Hyperlink::from_label_and_url(text, url).open_in_new_tab(true));
        }
        _ => {
            ui.label(text);
        }
    }
}

/// Distinct markdown id salt for embed parts of a message.
fn sub_salt(id: Id, n: usize) -> Id {
    Id(id.0 ^ ((n as u64 + 1) << 52))
}

pub(super) fn natural_size(w: Option<u32>, h: Option<u32>) -> Option<Vec2> {
    match (w, h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some(vec2(w as f32, h as f32)),
        _ => None,
    }
}

/// `max` narrowed to the space left in the row, so media never overflows a narrow window.
fn media_box(ui: &egui::Ui, max: Vec2) -> Vec2 {
    vec2(max.x.min(ui.available_width()).max(1.0), max.y)
}

/// Display size like `images::fit_image`: natural size scaled down to fit, else `max`.
pub(super) fn fit_size(natural: Option<Vec2>, max: Vec2) -> Vec2 {
    match natural {
        Some(n) => n * (max.x / n.x).min(max.y / n.y).min(1.0),
        None => max,
    }
}

fn is_gif(a: &Attachment) -> bool {
    a.content_type.as_deref() == Some("image/gif") || a.filename.to_ascii_lowercase().ends_with(".gif")
}
