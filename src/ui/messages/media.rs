use super::*;

mod audio;
mod gif_star;
pub(in crate::ui) mod filter;
pub(super) mod apps;
pub(super) mod mosaic;
mod spoiler;
pub(super) mod super_react;
mod textfile;

/// Attachments, stickers and embeds, filtered by Settings > Chat.
pub(super) fn media_parts(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let view = &cx.state.account.settings;
    let (links, embeds) = (view.chat_shows(10), view.chat_shows(12));
    attachments(ui, cx, lc, msg);
    demo_invites(ui, cx, lc, msg);
    demo_emoji(ui, cx, lc, msg);
    demo_files(ui, cx, lc, msg);
    demo_audio(ui, cx, lc, msg);
    demo_code(ui, cx, lc, msg);
    demo_role_gradient(ui, cx, lc, msg);
    filter::demo(ui, cx, lc, msg);
    super::automod::demo(ui, cx, lc, msg);
    for code in crate::ui::guild_card::invite::codes(&msg.content) {
        crate::ui::guild_card::invite::card(ui, cx, &lc.pal, &code, lc.me == Some(msg.author.id));
        ui.add_space(4.0);
    }
    stickers(ui, cx, lc, msg);
    if msg.flags & SUPPRESS_EMBEDS == 0 {
        let media = |e: &Embed| matches!(e.kind.as_deref(), Some("image" | "gifv")) || super::super::viewer::plays_inline(e);
        // An AutoMod alert has its own card, whatever the embed settings say.
        for e in msg.embeds.iter().filter(|e| super::automod::is_alert(e)) {
            super::automod::card(ui, cx, lc, msg, e);
        }
        let spoiled = spoiler::spoiler_only_links(&msg.content);
        for (i, e) in msg.embeds.iter().enumerate().filter(|(_, e)| !super::automod::is_alert(e) && if media(e) { links } else { embeds }) {
            if merged_into_lead(&msg.embeds, i) {
                continue;
            }
            // A link inside a spoiler: its preview waits under its own cover (key 3000 + n).
            let key = (msg.id, 3000 + i);
            if spoiler::covers_embed(&spoiled, e.url.as_deref()) && covered(true, cx.state.spoilers_open(), false, cx.view.revealed_spoilers.contains(&key)) {
                let width = ui.available_width().min(MAX_MEDIA.x);
                if cover(ui, &lc.pal, vec2(width, 80.0), "Spoiler") {
                    cx.view.revealed_spoilers.insert(key);
                    ui.ctx().request_repaint();
                }
                continue;
            }
            embed(ui, cx, lc, msg, e, i, &merged_images(&msg.embeds, i));
        }
    }
}

/// `RUSTCORD_MSG_DEMO=invite` (offline only): under the newest message, cards for four invites
/// with canned answers: an open server, one I am in, a dead one and a failed lookup.
fn demo_invites(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !crate::config::offline_mode() || !super::demo("invite") || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let mine = cx.state.guilds.first().map(|g| g.id.0).unwrap_or(1);
    let answer = |guild: u64, name: &str, features: &[&str]| {
        serde_json::from_value::<crate::model::Invite>(serde_json::json!({"code": "x", "type": 0, "guild": {"id": guild.to_string(), "name": name, "features": features}, "channel": {"id": "5", "name": "welcome", "type": 0}, "approximate_member_count": 12345, "approximate_presence_count": 1204}))
            .map_err(|e| e.to_string())
    };
    let list = [
        ("demo-open", answer(990, "Rust Gamers", &["VERIFIED"])),
        ("demo-joined", answer(mine, "Server I am in", &[])),
        ("demo-dead", Err("This invite is invalid or has expired.".to_owned())),
        ("demo-offline", Err("Couldn't reach Discord. Check your connection.".to_owned())),
    ];
    for (code, result) in list {
        if cx.state.invite_preview(code).is_none() {
            cx.state.account.invite_previews.push_back(crate::state::account::InvitePreview { code: code.into(), fetched: std::time::Instant::now(), loading: false, result: Some(result) });
        }
        crate::ui::guild_card::invite::card(ui, cx, &lc.pal, code, false);
    }
}

/// `RUSTCORD_MSG_DEMO=emoji-card` / `emoji-card-other` (offline only): under the newest message a
/// line with two custom emoji, one in my first server and one in a server I am not in (with a
/// canned source answer); the popout of the first / the second opens by itself.
fn demo_emoji(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let which = ["emoji-card", "emoji-card-other"].into_iter().position(super::demo);
    if !crate::config::offline_mode() || which.is_none() || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let (mine, other) = (Id(7_700_000_000_000_001), Id(7_700_000_000_000_002));
    if let Some(g) = cx.state.guilds.first_mut().filter(|g| g.emojis.iter().all(|e| e.id != mine)) {
        g.emojis.push(crate::model::CustomEmoji { id: mine, name: "ferris".into(), animated: false, available: true });
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| markdown::demo_emoji_card(if which == Some(0) { mine } else { other }, other));
    let opts = MdOpts { guild_id: lc.guild_id, mentions: &[], id_salt: Id(msg.id.0 ^ 1), color: None, highlight: &[], bg: None };
    markdown::render(ui, cx, &format!("<:ferris:{}> and <:wave:{}>", mine.0, other.0), &opts);
}

/// `RUSTCORD_MSG_DEMO=rolegradient` (offline only): under the newest message role mentions of a gradient
/// role, a three-colour one and a solid one, in a server that has ENHANCED_ROLE_COLORS.
fn demo_role_gradient(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !crate::config::offline_mode() || !super::demo("rolegradient") || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let Some(g) = lc.guild_id else { return };
    let ids = [Id(7_700_000_000_000_031), Id(7_700_000_000_000_032), Id(7_700_000_000_000_033)];
    if let Some(guild) = cx.state.guilds.iter_mut().find(|x| x.id == g).filter(|x| x.roles.iter().all(|r| r.id != ids[0])) {
        guild.features.push("ENHANCED_ROLE_COLORS".into());
        let role = |id, name: &str, color: u32, second: Option<u32>, third: Option<u32>| crate::model::Role { id, name: name.into(), color, colors: second.map(|s| crate::model::RoleColors { secondary_color: Some(s), tertiary_color: third }), ..Default::default() };
        guild.roles.push(role(ids[0], "Sunset", 0xF0_50_30, Some(0x7A_3C_F0), None));
        guild.roles.push(role(ids[1], "Rainbow", 0xE0_30_30, Some(0x30_C0_60), Some(0x30_60_E0)));
        guild.roles.push(role(ids[2], "Plain", 0x20_80_C0, None, None));
    }
    let opts = MdOpts { guild_id: lc.guild_id, mentions: &[], id_salt: Id(msg.id.0 ^ 6), color: None, highlight: &[], bg: None };
    markdown::render(ui, cx, &format!("<@&{}> <@&{}> <@&{}> mention roles", ids[0].0, ids[1].0, ids[2].0), &opts);
}

/// `RUSTCORD_MSG_DEMO=textfile` (offline only): under the newest message uploads whose bytes the
/// hook writes into the disk cache first: a Rust file, a short text file, a log with 400 lines and
/// a binary one named .txt (stays a chip).
fn demo_files(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !crate::config::offline_mode() || !super::demo("textfile") || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let rust = "use std::fmt;

/// A crab.
struct Crab {
    claws: u8,
}

impl fmt::Display for Crab {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, \"{} claws\", self.claws) // snip
    }
}

fn main() {
    let c = Crab { claws: 2 };
    println!(\"{c}\");
}
";
    let log: String = (1..=400).map(|n| format!("2026-11-28 12:{:02}:{:02} INFO request {n} served in {} ms
", n / 60 % 60, n % 60, n % 37)).collect();
    let files: [(&str, Vec<u8>); 4] = [("crab.rs", rust.into()), ("notes.txt", b"Buy milk
Call Ann
".to_vec()), ("server.log", log.into_bytes()), ("blob.txt", vec![0x4D, 0x5A, 0, 0, 1, 2, 3])];
    let mut synth = Message { id: Id(msg.id.0 ^ 3), author: msg.author.clone(), ..Default::default() };
    for (n, (name, bytes)) in files.into_iter().enumerate() {
        let url = format!("https://cdn.discordapp.com/attachments/1/{}/{name}", 100 + n);
        let _ = crate::config::write_atomic(&crate::media::net::cache_path(&url), &bytes);
        synth.attachments.push(Attachment { id: Id(8000 + n as u64), filename: name.into(), url, size: bytes.len() as u64, ..Default::default() });
    }
    attachments(ui, cx, lc, &synth);
}

/// `RUSTCORD_MSG_DEMO=audio` / `audio-playing` (offline only): under the newest message a 3 s
/// sine wave as .wav, a silent .mp3 and one too large for the player (a chip); the bytes are
/// written into the disk cache first. Nothing plays: Play opens the real speaker, so the demo
/// never clicks it (`audio-playing` only paints the playing state).
fn demo_audio(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !crate::config::offline_mode() || !(super::demo("audio") || super::demo("audio-playing")) || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let sine: Vec<u8> = (0..24_000).flat_map(|i| (((i as f32 * 0.1).sin() * 8000.0) as i16).to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + sine.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00");
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16_000u32.to_le_bytes());
    wav.extend(b"\x02\x00\x10\x00data");
    wav.extend((sine.len() as u32).to_le_bytes());
    wav.extend(sine);
    let mut mp3 = Vec::new();
    for _ in 0..40 {
        mp3.extend([0xFF, 0xFB, 0x90, 0x00]);
        mp3.extend([0u8; 413]);
    }
    let files: [(&str, Vec<u8>, u64); 3] = [("tone.wav", wav, 0), ("silence.mp3", mp3, 0), ("album.flac", Vec::new(), 40 << 20)];
    let mut synth = Message { id: Id(msg.id.0 ^ 4), author: msg.author.clone(), ..Default::default() };
    for (n, (name, bytes, size)) in files.into_iter().enumerate() {
        let url = format!("https://cdn.discordapp.com/attachments/1/{}/{name}", 200 + n);
        if !bytes.is_empty() {
            let _ = crate::config::write_atomic(&crate::media::net::cache_path(&url), &bytes);
        }
        let size = if size > 0 { size } else { bytes.len() as u64 };
        synth.attachments.push(Attachment { id: Id(8100 + n as u64), filename: name.into(), url, size, ..Default::default() });
    }
    attachments(ui, cx, lc, &synth);
}

/// `RUSTCORD_MSG_DEMO=code` (offline only): under the newest message one fence each of Rust, css,
/// html and ansi.
fn demo_code(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !crate::config::offline_mode() || !super::demo("code") || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let text = "```rust\nfn main() { let n = 42; println!(\"hi\"); } // keywords are not link blue\n```\n```css\na:hover > .x { color: #fff; margin: 0 -4px; content: \"q\" !important; } /* done */\n```\n```html\n<!-- page --><a href=\"/x\" class='b'>text</a><br/>\n```\n```ansi\n\u{1b}[30mgray \u{1b}[31mred \u{1b}[32mgreen \u{1b}[33myellow \u{1b}[34mblue \u{1b}[35mpink \u{1b}[36mcyan \u{1b}[37mwhite\u{1b}[0m\n\u{1b}[40m fd \u{1b}[41m orange \u{1b}[42m marble \u{1b}[43m turquoise \u{1b}[44m gray \u{1b}[45m indigo \u{1b}[46m light \u{1b}[47m white \u{1b}[0m \u{1b}[1;4;31mbold underline\u{1b}[0m\n```";
    let opts = MdOpts { guild_id: lc.guild_id, mentions: &[], id_salt: Id(msg.id.0 ^ 5), color: None, highlight: &[], bg: None };
    markdown::render(ui, cx, text, &opts);
}

/// The lightbox (viewer.rs) on `msg`'s media at `item`, with the author as the header shows them.
pub(super) fn open_viewer(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, item: &super::super::viewer::MediaItem) {
    let member = message_member(cx.state, lc.guild_id, msg);
    let author = super::super::viewer::Author {
        id: msg.author.id,
        name: cx.state.member_display_name(lc.guild_id, &msg.author, member.as_ref()),
        avatar: images::user_avatar_url(lc.guild_id, &msg.author, member.as_ref(), 64, false),
        time: format_timestamp(&msg.timestamp),
    };
    super::super::viewer::open(ctx, cx, msg, Some(author), item);
}

/// The pictures and videos of an upload shown as one mosaic: two or more, never files.
fn mosaic_indices(msg: &Message, uploads_shown: bool) -> Vec<usize> {
    let all: Vec<usize> = msg.attachments.iter().enumerate().filter(|(_, a)| a.is_image() || a.is_video()).map(|(i, _)| i).take(mosaic::MAX_TILES).collect();
    if uploads_shown && all.len() >= 2 { all } else { Vec::new() }
}

fn attachments(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    // A Components V2 message shows its uploads only where its layout places them (components/v2.rs).
    if msg.flags & IS_COMPONENTS_V2 != 0 {
        return;
    }
    let pal = lc.pal;
    let grid = mosaic_indices(msg, cx.state.account.settings.chat_shows(9));
    // Settings > Chat > "With image descriptions" (6.7, off by default): the ALT chip; the name stays.
    let chip = cx.state.account.settings.proto_varint(6, &[7], false).is_some_and(|v| v != 0);
    if !grid.is_empty() {
        let tiles: Vec<mosaic::Tile> = grid
            .iter()
            .map(|&i| {
                let a = &msg.attachments[i];
                mosaic::Tile { url: Box::new(move |w, h| Some(cdn::attachment_preview_url(a, w, h))), natural: natural_size(a.width, a.height), gif: is_gif(a), video: a.is_video(), spoiler: a.is_spoiler(), veil: filter::veil(cx.state, msg, a.explicit()), alt: a.alt(), chip, key: (msg.id, 1000 + i), item: Box::new(move || Some(super::super::viewer::attachment_item(a))) }
            })
            .collect();
        let width = ui.available_width().min(MOSAIC_WIDTH);
        if let Some(k) = mosaic::draw(ui, cx, lc, msg, &tiles, width) {
            open_viewer(ui.ctx(), cx, lc, msg, &super::super::viewer::attachment_item(&msg.attachments[grid[k]]));
        }
    }
    for (i, a) in msg.attachments.iter().enumerate() {
        if grid.contains(&i) {
            continue;
        }
        // Settings > Chat > "When uploaded" off: every upload as a file card.
        if !(a.is_image() || a.is_video()) || !cx.state.account.settings.chat_shows(9) {
            if !crate::plugins::voice_messages::player(ui, msg, a, cx.settings.voice_output.as_deref())
                && !(cx.state.account.settings.chat_shows(9) && (audio::card(ui, cx, lc, msg, i, a) || textfile::card(ui, cx, lc, msg, i, a)))
            {
                file_chip(ui, &pal, a);
            }
            continue;
        }
        let natural = natural_size(a.width, a.height);
        let max = media_box(ui, MAX_MEDIA);
        let shown = fit_size(natural, max);
        let key = (msg.id, 1000 + i);
        let hidden = hidden_word(cx, msg);
        if filter::veiled(ui, cx, &pal, key, shown, filter::veil(cx.state, msg, a.explicit())) {
            continue;
        }
        if covered(a.is_spoiler(), cx.state.spoilers_open(), hidden, cx.view.revealed_spoilers.contains(&key)) {
            if cover(ui, &pal, shown, if a.is_spoiler() { "Spoiler" } else { "Hidden" }) {
                cx.view.revealed_spoilers.insert(key);
                ui.ctx().request_repaint();
            }
            continue;
        }
        // Videos play in place (viewer.rs); Full screen opens the lightbox.
        if a.is_video() {
            let mut item = super::super::viewer::attachment_item(a);
            item.hide_save = super::super::viewer::no_download(cx.state, msg.channel_id);
            let top = ui.cursor().min;
            if super::super::viewer::video(ui, cx, &item, max) {
                open_viewer(ui.ctx(), cx, lc, msg, &item);
            }
            targets::note(ui.ctx(), Rect::from_min_max(top, pos2(top.x + max.x, ui.cursor().min.y)), || Some(targets::Target::Media(Box::new(item))));
            continue;
        }
        let px = shown * ui.ctx().pixels_per_point();
        let url = cdn::attachment_preview_url(a, px.x.round() as u32, px.y.round() as u32);
        // GIFs move like gifv: always with "Play animated GIFs" on, else while hovered.
        let animate = is_gif(a) && lc.anim.plays(ui.rect_contains_pointer(Rect::from_min_size(ui.cursor().min, shown)));
        let r = images::fit_image(ui, cx.images, &url, max, natural, animate)
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&a.filename);
        let mut item = super::super::viewer::attachment_item(a);
        item.hide_save = super::super::viewer::no_download(cx.state, msg.channel_id);
        targets::note(ui.ctx(), r.rect, || Some(targets::Target::Media(Box::new(item.clone()))));
        apps::button(ui, cx, lc, msg, r.rect, i);
        // ImageZoom: a held click shows the lens instead of opening the image.
        if crate::plugins::media::image_zoom(ui, cx.images, &r, &url) {
            continue;
        }
        if r.clicked() {
            open_viewer(ui.ctx(), cx, lc, msg, &item);
        }
        if let Some(alt) = a.alt() {
            alt_badge(ui, &pal, &r, alt, chip, (msg.id, i));
        }
    }
}

/// The ALT chip at an image's bottom-left corner; a click opens the author's description in a
/// popup. The image's accessible name becomes the description too.
fn alt_badge(ui: &mut egui::Ui, pal: &Pal, image: &egui::Response, alt: &str, badge: bool, salt: (Id, usize)) {
    image.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, alt));
    if !badge {
        return;
    }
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

pub(super) fn file_chip(ui: &mut egui::Ui, pal: &Pal, a: &Attachment) {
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
                let animate = lc.anim.plays(ui.rect_contains_pointer(Rect::from_min_size(ui.cursor().min, size)));
                images::fit_image(ui, cx.images, &url, size, Some(size), animate).on_hover_text(&s.name);
            }
            // Lottie stickers are vector animations; show the name.
            None => {
                ui.label(RichText::new(format!("[Sticker: {}]", s.name)).italics().color(lc.pal.muted));
            }
        }
    }
}

/// Widest a mosaic grows (an image alone stays at `MAX_MEDIA`).
pub(super) const MOSAIC_WIDTH: f32 = 520.0;

/// A post that came as several embeds (X, Bluesky, Mastodon: one `url`, the first with the text
/// and its first picture, the others only another picture) is drawn as one card with a mosaic.
/// Whether embed `i` is such a bare follower of an earlier embed.
fn merged_into_lead(embeds: &[Embed], i: usize) -> bool {
    let e = &embeds[i];
    let bare = e.title.is_none() && e.description.is_none() && e.author.is_none() && e.footer.is_none() && e.fields.is_empty() && e.provider.is_none();
    let Some(url) = e.url.as_deref().filter(|_| bare && e.image.is_some()) else { return false };
    embeds[..i].iter().any(|l| l.url.as_deref() == Some(url) && l.image.is_some() && (l.title.is_some() || l.description.is_some() || l.author.is_some()))
}

/// The pictures of the bare followers of `embeds[i]` (empty when it leads none).
fn merged_images(embeds: &[Embed], i: usize) -> Vec<&EmbedMedia> {
    let lead = &embeds[i];
    if merged_into_lead(embeds, i) || lead.url.is_none() {
        return Vec::new();
    }
    let bare_followers = embeds.iter().enumerate().skip(i + 1).filter(|(j, e)| e.url == lead.url && merged_into_lead(embeds, *j));
    bare_followers.filter_map(|(_, e)| e.image.as_ref()).take(mosaic::MAX_TILES - 1).collect()
}

fn embed(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, idx: usize, extras: &[&EmbedMedia]) {
    let kind = e.kind.as_deref().unwrap_or("rich");
    // gifv and proxied videos play in place, images open the lightbox (viewer.rs).
    let mut item = matches!(kind, "image" | "gifv" | "video").then(|| super::super::viewer::embed_item(e)).flatten();
    if let Some(it) = item.as_mut() {
        it.hide_save = super::super::viewer::no_download(cx.state, msg.channel_id);
    }
    if item.is_some() || matches!(kind, "image" | "gifv") {
        let max = media_box(ui, MAX_MEDIA);
        let size = e.thumbnail.as_ref().or(e.image.as_ref()).or(e.video.as_ref()).map_or(max, |m| fit_size(natural_size(m.width, m.height), max));
        if filter::veiled(ui, cx, &lc.pal, (msg.id, 4000 + idx), size, filter::veil(cx.state, msg, e.explicit())) {
            return;
        }
        if embed_covered(ui, cx, lc, msg, size) {
            return;
        }
    }
    match (kind, item) {
        (_, Some(item)) if item.play_url.is_some() => {
            let max = media_box(ui, MAX_MEDIA);
            let top = ui.cursor().min;
            let open = if item.kind == super::super::viewer::Kind::Gifv { super::super::viewer::gifv(ui, cx, &item, max) } else { super::super::viewer::video(ui, cx, &item, max) };
            if open {
                open_viewer(ui.ctx(), cx, lc, msg, &item);
            }
            let shown = Rect::from_min_max(top, pos2(top.x + max.x, ui.cursor().min.y));
            gif_star::show(ui, cx, shown, e, (msg.id, idx));
            targets::note(ui.ctx(), shown, || Some(targets::Target::Media(Box::new(item))));
        }
        ("image" | "gifv", item) => {
            // Media-only embeds keep the picture in `thumbnail`; gifv without a proxied video has its still.
            if let Some(m) = e.thumbnail.as_ref().or(e.image.as_ref()) {
                let (natural, max) = (natural_size(m.width, m.height), media_box(ui, MAX_MEDIA));
                let px = fit_size(natural, max) * ui.ctx().pixels_per_point();
                // Only proxied media is shown; third-party hosts are never contacted directly.
                let Some(url) = cdn::embed_media_url(m, px.x.round() as u32, px.y.round() as u32) else { return };
                let r = images::fit_image(ui, cx.images, &url, max, natural, kind == "gifv").on_hover_cursor(CursorIcon::PointingHand);
                gif_star::show(ui, cx, r.rect, e, (msg.id, idx));
                targets::note(ui.ctx(), r.rect, || item.clone().map(|i| targets::Target::Media(Box::new(i))));
                if r.clicked()
                    && let Some(item) = item
                {
                    open_viewer(ui.ctx(), cx, lc, msg, &item);
                }
            }
        }
        ("poll_result", _) => super::super::polls::result_card(ui, cx, &lc.pal, lc.ch, msg, e),
        _ => embed_card(ui, cx, lc, msg, e, kind, idx, extras),
    }
}

#[allow(clippy::too_many_arguments)]
fn embed_card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, kind: &str, idx: usize, extras: &[&EmbedMedia]) {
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
            if let (Some(img), false) = (&e.image, extras.is_empty()) {
                embed_mosaic(ui, cx, lc, msg, e, img, extras, big.x);
            } else if let Some(img) = &e.image {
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
    if filter::veiled(ui, cx, &lc.pal, (msg.id, 4000), fit_size(natural, max), filter::veil(cx.state, msg, e.explicit())) {
        return;
    }
    if embed_covered(ui, cx, lc, msg, fit_size(natural, max)) {
        return;
    }
    let r = images::fit_image(ui, cx.images, &url, max, natural, false).on_hover_cursor(CursorIcon::PointingHand);
    if e.kind.as_deref() != Some("video") {
        targets::note(ui.ctx(), r.rect, || super::super::viewer::embed_image_item(e, m).map(|i| targets::Target::Media(Box::new(i))));
    }
    if !r.clicked() {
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

/// The lead embed's picture and its followers' as one mosaic; a click opens the lightbox on it.
#[allow(clippy::too_many_arguments)]
fn embed_mosaic(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed, first: &EmbedMedia, extras: &[&EmbedMedia], width: f32) {
    let all: Vec<&EmbedMedia> = std::iter::once(first).chain(extras.iter().copied()).collect();
    // Followers share the lead's url; one flagged picture veils the whole group, as the lightbox checks each.
    let flagged = e.explicit() || msg.embeds.iter().any(|f| f.url == e.url && f.explicit());
    let tiles: Vec<mosaic::Tile> = all
        .iter()
        .enumerate()
        .map(|(k, m)| mosaic::Tile { url: Box::new(move |w, h| cdn::embed_media_url(m, w, h)), natural: natural_size(m.width, m.height), gif: false, video: false, spoiler: false, veil: filter::veil(cx.state, msg, flagged), alt: None, chip: false, key: (msg.id, 2000 + k), item: Box::new(move || super::super::viewer::embed_image_item(e, m)) })
        .collect();
    if let Some(k) = mosaic::draw(ui, cx, lc, msg, &tiles, width.min(MOSAIC_WIDTH))
        && let Some(item) = super::super::viewer::embed_image_item(e, all[k])
    {
        open_viewer(ui.ctx(), cx, lc, msg, &item);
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
            let r = ui.add(egui::Hyperlink::from_label_and_url(text, url).open_in_new_tab(true));
            targets::note(ui.ctx(), r.rect, || Some(targets::Target::Link(url.to_owned())));
        }
        _ => {
            ui.label(text);
        }
    }
}

/// Distinct markdown id salt for embed parts of a message.
pub(super) fn sub_salt(id: Id, n: usize) -> Id {
    Id(id.0 ^ ((n as u64 + 1) << 52))
}

pub(super) fn natural_size(w: Option<u32>, h: Option<u32>) -> Option<Vec2> {
    match (w, h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some(vec2(w as f32, h as f32)),
        _ => None,
    }
}

/// `max` narrowed to the space left in the row, so media never overflows a narrow window.
pub(super) fn media_box(ui: &egui::Ui, max: Vec2) -> Vec2 {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn embed(url: &str, title: Option<&str>, image: bool) -> Embed {
        let img = EmbedMedia { url: "https://p/x.jpg".into(), proxy_url: Some("https://images-ext-1.discordapp.net/x.jpg".into()), ..Default::default() };
        Embed { url: Some(url.into()), title: title.map(str::to_owned), image: image.then_some(img), ..Default::default() }
    }

    #[test]
    fn bare_embeds_of_one_post_merge_into_its_first() {
        let embeds = [embed("u1", Some("ann"), true), embed("u1", None, true), embed("u1", None, true), embed("u2", None, true), embed("u2", Some("other"), true)];
        assert!(!merged_into_lead(&embeds, 0));
        assert!(merged_into_lead(&embeds, 1) && merged_into_lead(&embeds, 2));
        assert_eq!(merged_images(&embeds, 0).len(), 2);
        assert!(merged_images(&embeds, 1).is_empty(), "a follower leads nothing");
        assert!(!merged_into_lead(&embeds, 3), "no lead with that url before it");
        assert!(merged_images(&embeds, 4).is_empty());
    }

    #[test]
    fn only_two_or_more_pictures_make_a_mosaic() {
        let png = |n: &str| Attachment { filename: n.into(), content_type: Some("image/png".into()), ..Default::default() };
        let mp4 = Attachment { filename: "v.mp4".into(), content_type: Some("video/mp4".into()), ..Default::default() };
        let msg = |a: Vec<Attachment>| Message { attachments: a, ..Default::default() };
        assert!(mosaic_indices(&msg(vec![png("a.png")]), true).is_empty());
        assert_eq!(mosaic_indices(&msg(vec![png("a.png"), mp4.clone(), png("b.png")]), true), [0, 1, 2], "videos join the grid");
        assert!(mosaic_indices(&msg(vec![mp4.clone()]), true).is_empty(), "one video keeps its player");
        assert!(mosaic_indices(&msg(vec![png("a.png"), png("b.png")]), false).is_empty(), "uploads off: file cards");
    }
}
