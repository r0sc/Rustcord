use super::*;

// ---------------------------------------------------------------------------
// User panel
// ---------------------------------------------------------------------------

/// Background of the user panel: `surface`, one step up from the panes (E1).
fn user_panel_fill(c: &ThemeColors) -> Color32 {
    c.surface.to_color32()
}

/// Corner radius of the floating user panel: the container tier (1.5r).
fn panel_r(theme: &Theme) -> u8 {
    Pal::new(theme).card_radius()
}

/// Height of the floating user panel: the account row (two text lines grow with the font
/// size), plus the voice section and a hairline while in a call, and the quest video section
/// and its hairline while a quest video plays.
fn user_panel_h(ctx: &egui::Context, cx: &UiCx<'_>) -> f32 {
    user_panel_height(cx.state, cx.view, cx.theme) - voice_target(cx.state) + voice_h(ctx, cx.state) + (MUSIC_H + 1.0) * music(ctx, cx).0
}

/// The "Quest video" section with its hairline, or nothing.
fn quest_h(view: &ViewState) -> f32 {
    if super::super::quests::watching(view) { super::super::quests::PANEL_H + 1.0 } else { 0.0 }
}

/// The music section: how far it is open (0 -> 1, eased) and what it shows (with the picture's
/// generation). The last track stays for the exit fade. Off, unsupported or nothing playing: closed.
fn music(ctx: &egui::Context, cx: &UiCx<'_>) -> (f32, Option<(crate::now_playing::Track, u64)>) {
    use crate::now_playing as np;
    let now = Instant::now();
    let live = if nav_demo("music") || nav_demo_value("music").is_some() {
        static SINCE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let playing = ctx.data_mut(|d| *d.get_temp_mut_or(egui::Id::unique("rc_music_demo_playing"), nav_demo_value("music") != Some("paused")));
        let track = np::Track { title: "Rewriting it in Rust".into(), artist: "Ferris and the Crabs".into(), art: None, can_next: true, playing };
        Some((track, *SINCE.get_or_init(|| now), 0))
    } else if np::SUPPORTED && cx.settings.music_controls {
        np::current(ctx)
    } else {
        None
    };
    let shown = live.filter(|(t, since, _)| np::visible(t, *since, now));
    let last = egui::Id::unique("rc_music_last");
    let t = super::super::motion::anim(ctx, egui::Id::unique("rc_music_row"), shown.is_some(), super::super::motion::BASE, super::super::motion::BASE * super::super::motion::OUT);
    let track = match shown {
        Some((track, since, generation)) => {
            // Paused: one wake when the minute is over.
            if let Some(d) = np::wake_in(&track, since, now) {
                ctx.request_repaint_after(d);
            }
            ctx.data_mut(|d| d.insert_temp(last, (track.clone(), generation)));
            Some((track, generation))
        }
        None if t > 0.0 => ctx.data(|d| d.get_temp(last)),
        None => None,
    };
    (t, track)
}

/// `user_panel_h` without a `UiCx` (startup hooks).
// shortcut: the startup profile hook ignores the music row; pass ctx if RUSTCORD_OPEN=profile is ever combined with music.
pub(in crate::ui) fn user_panel_height(state: &AppState, view: &ViewState, theme: &Theme) -> f32 {
    account_h(theme) + voice_target(state) + quest_h(view)
}

/// The voice section's final height with its hairline: 0 outside a call, the connection row alone
/// while connecting, with the camera / share row once connected.
fn voice_target(state: &AppState) -> f32 {
    let buttons = if state.voice.connected { VOICE_BUTTONS_H } else { 0.0 };
    if state.voice.channel_id.is_some() { VOICE_PANEL_H + buttons + 1.0 } else { 0.0 }
}

/// The voice section's height now (docs/DESIGN.md §7): grows over BASE in a call, shrinks over BASE x OUT
/// after it; the camera row joining it once connected glides the same way.
fn voice_h(ctx: &egui::Context, state: &AppState) -> f32 {
    use super::super::motion::{BASE, OUT};
    super::super::motion::value(ctx, egui::Id::unique("rc_voice_section"), voice_target(state), if state.voice.channel_id.is_some() { BASE } else { BASE * OUT })
}

fn account_h(theme: &Theme) -> f32 {
    ACCOUNT_H.max(3.0 * theme.font.size + 12.0)
}

/// Empty bottom panel that keeps a column's content above the floating user panel.
pub(super) fn user_panel_space(ui: &mut egui::Ui, cx: &UiCx<'_>, salt: &str) {
    egui::Panel::bottom(salt)
        .exact_size(user_panel_h(ui.ctx(), cx) + 2.0 * PANEL_MARGIN)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new())
        .show(ui, |_| ());
}

/// The floating user panel, 8 px from the window's bottom-left corner over the server bar and
/// the channel list (`width` = both): the voice connection while in a call, then my account.
pub fn user_panel(ctx: &egui::Context, cx: &mut UiCx<'_>, width: f32, shift: f32) {
    // Focus mode slides the panel left with the lists (`shift` px); gone once it is out.
    if shift >= width {
        return;
    }
    let c = cx.theme.colors.clone();
    let (open, track) = music(ctx, cx);
    let music_h = (MUSIC_H + 1.0) * open;
    let voice_now = voice_h(ctx, cx.state);
    let h = user_panel_height(cx.state, cx.view, cx.theme) - voice_target(cx.state) + voice_now + music_h;
    let screen = ctx.content_rect();
    let pos = pos2(screen.left() + PANEL_MARGIN - shift, screen.bottom() - PANEL_MARGIN - h);
    egui::Area::new(egui::Id::unique("user_panel")).order(egui::Order::Middle).fixed_pos(pos).fade_in(false).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(width - 2.0 * PANEL_MARGIN, h), Sense::hover());
        ui.painter().rect_filled(rect, panel_r(cx.theme), user_panel_fill(&c));
        // My aura from the left, fading out at 75 % (ui/aura.rs); not with my nameplate: one personal effect per panel.
        let plate = cx.state.me.as_ref().is_some_and(|u| crate::overrides::effective_for(u, None).nameplate.is_some());
        if let Some(a) = cx.state.me.clone().filter(|_| !plate).and_then(|me| super::super::aura::of(ctx, cx, &me, None)) {
            let alpha = super::super::aura::alpha(cx.settings.people_colors, cx.theme.tokens().mode);
            ui.painter().add(super::super::aura::row_wash(ctx, rect, panel_r(cx.theme), a, alpha, 0.75));
        }
        // The music section: laid out at its final size against its bottom edge, clipped to the
        // part that is open, so the panel's rising top edge reveals it.
        let top = rect.top() + music_h;
        if let Some((track, generation)) = track.filter(|_| open > 0.0) {
            ui.scope(|ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(rect.with_max_y(top)));
                ui.multiply_opacity(open);
                music_row(ui, cx, Rect::from_min_size(pos2(rect.left(), top - MUSIC_H - 1.0), vec2(rect.width(), MUSIC_H)), &track, generation);
                ui.painter().hline(rect.x_range(), top - 0.5, line(&c));
            });
        }
        let quest_h = quest_h(cx.view);
        if quest_h > 0.0 {
            super::super::quests::panel(ui, cx, Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), top + quest_h - 1.0)));
            ui.painter().hline(rect.x_range(), top + quest_h - 0.5, line(&c));
        }
        if voice_now > 0.0 {
            let split = top + quest_h + voice_now;
            // Laid out against the account row at its final size and clipped to the part that is
            // open (the rising top edge reveals it); the camera row joining it moves the rest up.
            // Fades only on the first entry and the last exit: a target change (the camera row
            // joining) keeps full opacity.
            ui.scope(|ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(pos2(rect.left(), split - voice_now), pos2(rect.right(), split))));
                ui.multiply_opacity((voice_now / (VOICE_PANEL_H + 1.0)).min(1.0));
                let full = (voice_now - 1.0).max(VOICE_PANEL_H);
                let at = Rect::from_min_max(pos2(rect.left(), split - 1.0 - full), pos2(rect.right(), split - 1.0));
                if voice_target(cx.state) > 0.0 {
                    voice_panel(ui, cx, at);
                } else {
                    voice_ghost(ui, cx, at);
                }
            });
            ui.painter().hline(rect.x_range(), split - 0.5, line(&c));
        }
        account_row(ui, cx, rect.with_min_y(top + quest_h + voice_now), rect.left_top());
        // Last: the outline and the lit top edge stay over the nameplate.
        ui.painter().rect_stroke(rect, panel_r(cx.theme), line(&c), egui::StrokeKind::Inside);
        // The top edge catches the pointer (§6.2).
        ui.painter().add(super::super::light::rim(ctx, rect, f32::from(panel_r(cx.theme)), &cx.theme.tokens()));
    });
}

/// What the computer plays: the picture (or a `Listening` tile), title over artist, Play / Pause
/// and Next (one OS command each). `rect` is the 40 px row; docs/DESIGN.md §10.5.
fn music_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, track: &crate::now_playing::Track, generation: u64) {
    let c = cx.theme.colors.clone();
    let (text, muted, base) = (c.text.to_color32(), c.text_muted.to_color32(), user_panel_fill(&c));
    let ctx = ui.ctx().clone();
    let radius = CornerRadius::from(cx.theme.layout.corner_radius);
    // Next, then Play / Pause, 8 px in and 4 px apart.
    let next = Rect::from_center_size(pos2(rect.right() - 8.0 - 16.0, rect.center().y), Vec2::splat(32.0));
    let play = next.translate(vec2(-36.0, 0.0));
    let button = |ui: &mut egui::Ui, at: Rect, id: &str, icon: Icon, tip: &str, enabled: bool| {
        let resp = ui.interact(at, ui.make_persistent_id(id), if enabled { Sense::click() } else { Sense::hover() });
        let hot = enabled && (resp.hovered() || resp.has_focus());
        let drawn = if enabled { super::super::motion::pressed(&resp, at) } else { at };
        let bg = if hot { base.blend(text.gamma_multiply(0.08)) } else { base };
        if hot {
            ui.painter().rect_filled(drawn, radius, bg);
        }
        let color = if !enabled { muted.gamma_multiply(0.4) } else if hot { text } else { muted };
        icons::paint(ui.painter(), icon, drawn.shrink(6.0), color, bg);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tip));
        resp.on_hover_text(tip).on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).clicked()
    };
    let demo = nav_demo("music") || nav_demo_value("music").is_some();
    if button(ui, play, "music_play", if track.playing { Icon::Pause } else { Icon::Play }, if track.playing { "Pause" } else { "Play" }, true) {
        if demo {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("rc_music_demo_playing"), !track.playing));
        } else {
            crate::now_playing::toggle();
        }
    }
    if button(ui, next, "music_next", Icon::Next, if track.can_next { "Next track" } else { "This player can't skip" }, track.can_next) && !demo {
        crate::now_playing::next();
    }
    // The picture, 24 px at x + 12, rounded like a chip; else a `Listening` tile.
    let art = Rect::from_center_size(pos2(rect.left() + 12.0 + 12.0, rect.center().y), Vec2::splat(24.0));
    let chip = Pal::new(cx.theme).radius / 2;
    let tex = track.art.as_ref().map(|img| {
        let id = egui::Id::unique("rc_music_art");
        match ctx.data(|d| d.get_temp::<(u64, egui::TextureHandle)>(id)) {
            Some((g, tex)) if g == generation => tex,
            _ => {
                let tex = ctx.load_texture("rc_now_playing", (**img).clone(), egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(id, (generation, tex.clone())));
                tex
            }
        }
    });
    match tex {
        Some(tex) => egui::Image::from_texture(&tex).corner_radius(chip).paint_at(ui, art),
        None => {
            ui.painter().rect_filled(art, chip, c.code_background.to_color32());
            icons::paint(ui.painter(), Icon::Listening, Rect::from_center_size(art.center(), Vec2::splat(16.0)), muted, c.code_background.to_color32());
        }
    }
    // Title (label role) over artist (meta); the title alone is centred.
    let size = cx.theme.font.size;
    let (left, max_w) = (rect.left() + 44.0, play.left() - 8.0 - (rect.left() + 44.0));
    let title = one_line(ui, track.title.as_str(), super::super::semibold(size - 2.0), text, max_w);
    let artist = (!track.artist.is_empty()).then(|| one_line(ui, track.artist.as_str(), FontId::proportional(size - 3.0), muted, max_w));
    let block = title.size().y + artist.as_ref().map_or(0.0, |a| a.size().y);
    let top = rect.center().y - block / 2.0;
    let below = top + title.size().y;
    ui.painter().galley(pos2(left, top), title, text);
    if let Some(a) = artist {
        ui.painter().galley(pos2(left, below), a, muted);
    }
    let area = Rect::from_min_max(pos2(left, rect.top()), pos2(left + max_w, rect.bottom()));
    let tip = if track.artist.is_empty() { track.title.clone() } else { format!("{} by {}", track.title, track.artist) };
    let resp = ui.interact(area, ui.make_persistent_id("music_text"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Now playing: {tip}")));
    resp.on_hover_text(tip);
}

/// "Voice connected" (or "Connecting…", "Live" while I share) over "channel / server" (opens the
/// call view), and the disconnect button; once connected, Camera and Screen Share buttons under
/// them (lit while on: a click stops it).
fn voice_panel(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect) {
    let Some(ch) = cx.state.voice.channel_id else { return };
    let c = cx.theme.colors.clone();
    let row = Rect::from_min_size(rect.min + Vec2::splat(12.0), vec2(rect.width() - 24.0, 32.0));
    let sharing = cx.state.voice.video.screen_share.is_some();
    // Connected in green text, connecting in amber (both readable on light panels too).
    let tk = cx.theme.tokens();
    let (word, color) = if cx.state.voice.connected { ("Voice connected", tk.positive_text) } else { ("Connecting…", crate::theme::readable_on(tk.attention, user_panel_fill(&c))) };
    let word = &crate::plugins::sidebar::call_timer(ui.ctx(), cx.state, word);
    let guild = cx.state.channels.get(&ch).and_then(|x| x.guild_id).and_then(|g| cx.state.guild(g)).map(|g| g.name.clone());
    let place = match guild {
        Some(g) => format!("{} / {g}", cx.state.channel_name(ch)),
        None => cx.state.channel_name(ch),
    };
    let button = Rect::from_min_size(pos2(row.right() - 32.0, row.center().y - 16.0), Vec2::splat(32.0));
    let noise = button.translate(vec2(-36.0, 0.0));
    let max_w = noise.left() - 8.0 - row.left();
    let link_rect = Rect::from_min_max(pos2(row.left(), row.center().y), pos2(row.left() + max_w, row.bottom()));
    let link = ui.interact(link_rect, ui.make_persistent_id("voice_place"), Sense::click());
    let link_color = if link.hovered() { c.text } else { c.text_muted }.to_color32();
    // Label role over meta (docs/DESIGN.md §10.5).
    ui.ctx().data_mut(|d| d.insert_temp(voice_info_id(), VoiceInfo { connected: cx.state.voice.connected, word: word.clone(), color, place: place.clone() }));
    let top_g = one_line(ui, word, super::super::semibold(cx.theme.font.size - 2.0), color, max_w - if sharing { 44.0 } else { 0.0 });
    let sub_g = one_line(ui, place.as_str(), FontId::proportional(cx.theme.font.size - 3.0), link_color, max_w);
    let top = row.center().y - (top_g.size().y + sub_g.size().y) / 2.0;
    let sub_y = top + top_g.size().y;
    if sharing {
        super::super::call::live_pill(ui.painter(), pos2(row.left() + top_g.size().x + 6.0, top + top_g.size().y / 2.0), cx.theme.tokens().danger_fill);
    }
    ui.painter().galley(pos2(row.left(), top), top_g, color);
    ui.painter().galley(pos2(row.left(), sub_y), sub_g, link_color);
    link.widget_info(|| WidgetInfo::labeled(Role::Link, true, &place));
    if link.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.state.select_channel(ch);
        cx.view.settings_open = false;
    }

    noise_button(ui, cx, noise);

    let resp = ui.interact(button, ui.make_persistent_id("voice_disconnect"), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let base = user_panel_fill(&c);
    let bg = if hot { base.blend(c.text.to_color32().gamma_multiply(0.08)) } else { base };
    ui.painter().rect_filled(button, CornerRadius::from(cx.theme.layout.corner_radius), bg);
    icons::paint(ui.painter(), Icon::Hangup, button.shrink(6.0), c.danger.to_color32(), bg);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Disconnect"));
    if resp.on_hover_text("Disconnect").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.cmd.send(Command::LeaveVoice);
    }

    if !cx.state.voice.connected {
        return;
    }
    // Two equal buttons, 8 px apart, on a resting tint so they read as buttons.
    let w = (row.width() - 8.0) / 2.0;
    let colors = (base.blend(c.text.to_color32().gamma_multiply(0.06)), c.text.to_color32(), c.danger.to_color32(), (Color32::TRANSPARENT, Color32::TRANSPARENT));
    let cam = cx.state.voice.video.camera_on;
    // Linux / macOS: no camera or screen capture yet (disabled with the reason).
    use crate::voice::video::capture::{NO_CAMERA, NO_SHARE, SUPPORTED};
    let camera = super::super::call::MediaButton { icon: Icon::Camera, tip: if !SUPPORTED { NO_CAMERA } else if cam { "Turn off camera" } else { "Turn on camera" }, on: cam, red: false, slashed: false, enabled: SUPPORTED };
    // Lit from the Go Live click on (still connecting): a click cancels it.
    let share = cx.state.voice.video.sharing();
    let screen = super::super::call::MediaButton { icon: Icon::Screen, tip: if !SUPPORTED { NO_SHARE } else if share { "Stop streaming" } else { "Share your screen" }, on: share, red: false, slashed: false, enabled: SUPPORTED };
    let radius = cx.theme.layout.corner_radius;
    if camera.show(ui, Rect::from_min_size(pos2(row.left(), row.bottom() + 8.0), vec2(w, 32.0)), radius, "voice_camera", colors).clicked() {
        super::super::call::toggle_camera(cx);
    }
    if screen.show(ui, Rect::from_min_size(pos2(row.right() - w, row.bottom() + 8.0), vec2(w, 32.0)), radius, "voice_screen", colors).clicked() {
        super::super::call::toggle_share(cx);
    }
}

/// The voice panel's noise suppression button: a sound wave, crossed out in red while it is off.
/// A click switches it for the running call and saves the choice (the same switch as Voice & video).
fn noise_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect) {
    let c = &cx.theme.colors;
    let on = cx.settings.noise_suppression;
    let tip = if on { "Turn off noise suppression" } else { "Turn on noise suppression" };
    let resp = ui.interact(rect, ui.make_persistent_id("voice_noise"), Sense::click());
    let motion = super::super::motion::FAST;
    let slash = super::super::motion::anim(ui.ctx(), ui.make_persistent_id("rc_noise_slash"), !on, motion, motion * super::super::motion::OUT);
    let rect = super::super::motion::pressed(&resp, rect);
    let hot = resp.hovered() || resp.has_focus();
    let r = CornerRadius::from(cx.theme.layout.corner_radius.clamp(0.0, 16.0));
    // Like the mute button: the pill while hovered or off, the red tint over it while off.
    let pill = if hot { 1.0 } else { slash };
    if pill > 0.0 {
        ui.painter().rect_filled(rect, r, pill_fill(c).gamma_multiply(pill));
    }
    if slash > 0.0 {
        ui.painter().rect_filled(rect, r, c.danger.to_color32().gamma_multiply(0.12 * slash));
    }
    let color = if hot { c.text.to_color32() } else { panel_icon_rest(c) }.lerp_to_gamma(c.danger.to_color32(), slash);
    // Five bars of a sound wave, 2 px wide; the slash draws from its top end.
    let (mid, p) = (rect.center(), ui.painter());
    for (i, h) in [4.0, 9.0, 14.0, 9.0, 4.0].into_iter().enumerate() {
        let x = mid.x + (i as f32 - 2.0) * 4.0;
        p.line_segment([pos2(x, mid.y - h / 2.0), pos2(x, mid.y + h / 2.0)], egui::Stroke::new(2.0, color));
    }
    if slash > 0.0 {
        let (top, bottom) = (rect.right_top() + vec2(-8.0, 8.0), rect.left_bottom() + vec2(8.0, -8.0));
        p.line_segment([top, top.lerp(bottom, slash)], egui::Stroke::new(2.0, color));
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, "Noise suppression"));
    if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.settings.noise_suppression = !on;
        crate::voice::audio::set_noise_suppression(!on);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
}

/// What the voice section last showed, so it keeps its look while it shrinks after leaving.
#[derive(Clone)]
struct VoiceInfo {
    connected: bool,
    word: String,
    color: Color32,
    place: String,
}

fn voice_info_id() -> egui::Id {
    egui::Id::unique("rc_voice_info")
}

/// The voice section after leaving: the last look, without interaction, until it has shrunk away.
fn voice_ghost(ui: &mut egui::Ui, cx: &UiCx<'_>, rect: Rect) {
    let Some(info) = ui.ctx().data(|d| d.get_temp::<VoiceInfo>(voice_info_id())) else { return };
    let c = &cx.theme.colors;
    let row = Rect::from_min_size(rect.min + Vec2::splat(12.0), vec2(rect.width() - 24.0, 32.0));
    let button = Rect::from_min_size(pos2(row.right() - 32.0, row.center().y - 16.0), Vec2::splat(32.0));
    let max_w = button.left() - 8.0 - row.left();
    let top_g = one_line(ui, info.word.as_str(), super::super::semibold(cx.theme.font.size - 2.0), info.color, max_w);
    let sub_g = one_line(ui, info.place.as_str(), FontId::proportional(cx.theme.font.size - 3.0), c.text_muted.to_color32(), max_w);
    let top = row.center().y - (top_g.size().y + sub_g.size().y) / 2.0;
    let sub_y = top + top_g.size().y;
    ui.painter().galley(pos2(row.left(), top), top_g, info.color);
    ui.painter().galley(pos2(row.left(), sub_y), sub_g, c.text_muted.to_color32());
    let base = user_panel_fill(c);
    ui.painter().rect_filled(button, CornerRadius::from(cx.theme.layout.corner_radius), base);
    icons::paint(ui.painter(), Icon::Hangup, button.shrink(6.0), c.danger.to_color32(), base);
    if info.connected {
        let w = (row.width() - 8.0) / 2.0;
        let tint = base.blend(c.text.to_color32().gamma_multiply(0.06));
        for (x, icon) in [(row.left(), Icon::Camera), (row.right() - w, Icon::Screen)] {
            let r = Rect::from_min_size(pos2(x, row.bottom() + 8.0), vec2(w, 32.0));
            ui.painter().rect_filled(r, CornerRadius::from(cx.theme.layout.corner_radius), tint);
            icons::paint(ui.painter(), icon, Rect::from_center_size(r.center(), Vec2::splat(20.0)), c.text.to_color32(), tint);
        }
    }
}

/// Microphone / headphones: the 32 px button and the ∨ of its device menu.
const GROUP_W: f32 = 50.0;

/// Me, like Discord's panel: my nameplate behind the whole row, avatar (decoration, status) over
/// name and a second line (an activity's icon • my custom status, else my status or "Playing X";
/// the connection while not connected; my username while hovered). A click opens the account
/// popout (my card with the status picker, profile.rs) above the panel, whose top-left is
/// `panel`. Then microphone and headphones, each with its device menu, and settings.
fn account_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, panel: egui::Pos2) {
    let c = cx.theme.colors.clone();
    let size = cx.theme.font.size;
    let me = cx.state.me.clone();
    let cy = rect.center().y;
    // From the right, 8 px in and 4 px apart: settings, headphones, microphone.
    let gear = Rect::from_min_size(pos2(rect.right() - 8.0 - 32.0, cy - 16.0), Vec2::splat(32.0));
    let phones = Rect::from_min_size(pos2(gear.left() - 4.0 - GROUP_W, cy - 16.0), vec2(GROUP_W, 32.0));
    let mic = phones.translate(vec2(-GROUP_W - 4.0, 0.0));
    // Plugins: GameActivityToggle's button left of the microphone; AccountPanelServerProfile's
    // server (my server name, avatar and profile there).
    let plug_w = crate::plugins::panel::buttons_width(mic.left() - 4.0 - (rect.left() + 52.0));
    let guild = crate::plugins::panel::profile_guild(cx.state);
    let avatar = Rect::from_min_size(pos2(rect.left() + 12.0, cy - 16.0), Vec2::splat(32.0));
    // Avatar and name: one button with a hover tint.
    let area = Rect::from_min_max(avatar.min - Vec2::splat(4.0), pos2(mic.left() - 4.0 - plug_w, avatar.bottom() + 4.0));
    let hot = me.is_some() && ui.rect_contains_pointer(area);
    let base = user_panel_fill(&c);
    let tint = c.text.to_color32().gamma_multiply(0.08);
    // My cosmetics (real or my local picks; ui/cosmetics.rs): nameplate, decoration, name style.
    let fx = me.as_ref().map(|u| crate::overrides::effective_for(u, None)).unwrap_or_default();
    let fx_anim = super::super::cosmetics::animates(cx, ui.rect_contains_pointer(rect));
    // My nameplate behind the whole row, under everything else here (none in High Contrast).
    let hc = crate::theme::is_high_contrast(&c);
    if let Some(np) = fx.nameplate.as_ref().filter(|_| !hc) {
        // Under the voice section only the lower corners are the panel's.
        let r = panel_r(cx.theme);
        let corners = if rect.top() > panel.y + 0.5 { CornerRadius { sw: r, se: r, ..CornerRadius::ZERO } } else { CornerRadius::same(r) };
        ui.painter().add(super::super::cosmetics::nameplate_cover(ui, cx.images, rect, np, fx_anim, corners, base, avatar.right() + 8.0));
    }
    // Over my nameplate the hover is the buttons' opaque chip, so no see-through box sits on the art.
    let plate = fx.nameplate.is_some() && !hc;
    if hot {
        ui.painter().rect_filled(area, CornerRadius::from(cx.theme.layout.corner_radius), if plate { pill_fill(&c) } else { tint });
    }
    // The dot's ring cuts out what is under it: my aura's wash near its strong end (like member rows,
    // section 17), the plain panel under my nameplate (its veil holds at 88 % / 94 % there).
    let aura = me.as_ref().filter(|_| fx.nameplate.is_none()).and_then(|u| super::super::aura::of(ui.ctx(), cx, u, None));
    let under = aura.map_or(base, |a| base.blend(a.gamma_multiply(super::super::aura::alpha(cx.settings.people_colors, cx.theme.tokens().mode) * 0.85)));
    let fill = match (hot, plate) {
        (true, true) => pill_fill(&c),
        (true, false) => under.blend(tint),
        (false, _) => under,
    };
    match &me {
        Some(me) => {
            let url = super::super::images::user_avatar_url(guild, me, guild.and_then(|g| cx.state.find_member(g, me.id)), 64, false);
            let animate = crate::overrides::my_avatar_animates(me.id, ui.rect_contains_pointer(avatar)).unwrap_or(false);
            user_avatar_at(ui, cx.images, &url, avatar, animate, 1.0, (me.id, me.display_name()));
            super::super::images::decoration_at(ui, cx.images, avatar, fx.decoration.as_ref(), fx_anim, 1.0);
        }
        None => {
            ui.painter().circle_filled(avatar.center(), 16.0, c.surface.to_color32());
        }
    }
    let (line, detail) = my_status_line(ui, cx);
    status_dot(ui.painter(), avatar, my_presence(cx.state), &c, fill);

    let (mute, deaf) = (cx.view.self_mute, cx.view.self_deaf);
    crate::plugins::panel::game_button(ui, cx, mic.translate(vec2(-plug_w, 0.0)).with_max_x(mic.left() - 4.0), base);
    let mic = voice_button(ui, cx, mic, false, if mute || deaf { "Unmute" } else { "Mute" }, mute || deaf);
    let phones = voice_button(ui, cx, phones, true, if deaf { "Undeafen" } else { "Deafen" }, deaf);
    let open = cx.view.settings_open;
    if panel_button(ui, cx.theme, gear, Icon::Gear, "User settings", false, open).clicked() {
        cx.view.settings_open = !open;
    }
    if mic || phones {
        let (m, d) = toggle_voice(mute, deaf, mic);
        (cx.view.self_mute, cx.view.self_deaf) = (m, d);
        if d != deaf {
            cx.cmd.send(Command::SetSelfDeaf(d));
        }
        if m != mute {
            cx.cmd.send(Command::SetSelfMute(m));
        }
    }

    let text_left = avatar.right() + 8.0;
    let max_w = area.right() - 4.0 - text_left;
    let name = me.as_ref().map_or_else(|| "Rustcord".to_owned(), |u| cx.state.member_display_name(guild, u, None));
    let label = format!("{name}, {}", line.1);
    let status = line.clone();
    // My activity (my presence's, or the game I share) once my status is known: its icon in
    // green and its name, then my custom status after a divider (cut first). Hovered: my username.
    // Rustcord's own presence says nothing here (it is always on): the status line stays.
    let activity = me.as_ref().and_then(|u| crate::activity::activity_of(cx.state, u.id)).map(std::borrow::Cow::into_owned).filter(|a| !crate::activity::is_rustcord(a));
    let connecting = matches!(cx.state.conn, ConnState::Connecting | ConnState::Reconnecting { .. }) && !crate::config::offline_mode();
    let shown = activity.as_ref().filter(|_| cx.state.chat.my_status.is_some() && !connecting);
    let username = me.as_ref().filter(|_| hot && !cx.settings.streamer.hides_personal()).map(|u| (None, u.username.clone()));
    let (lead, line) = match (username, shown) {
        (Some(u), _) => (None, Some(u)),
        (None, Some(a)) => (Some(a), status_text(cx.state.chat.my_custom_status.as_ref(), None).filter(|_| max_w >= PANEL_STATUS_MIN_W)),
        (None, None) => (None, Some(line)),
    };
    // Name 14/600 over the meta line (docs/DESIGN.md §10.5).
    let name_g = super::super::cosmetics::name_galley(ui, &name, super::super::semibold(size - 1.0), fx.name_style.as_ref(), c.text.to_color32(), max_w);
    let sub_font = FontId::proportional(size - 3.0);
    let sub_h = ui.fonts_mut(|f| f.row_height(&sub_font));
    // 2 px up: the ink (cap height to the status baseline) centres on the buttons' icons.
    let top = cy - (name_g.size().y + sub_h) / 2.0 - 2.0;
    let name_at = pos2(text_left, top);
    ui.painter().add(super::super::cosmetics::name_underlay(name_at, &name_g, fx.name_style.as_ref(), ui.visuals().dark_mode));
    let sub_y = top + name_g.size().y;
    ui.painter().galley(name_at, name_g, c.text.to_color32());
    let muted = c.text_muted.to_color32();
    let (mut x, end) = (text_left, text_left + max_w);
    if let Some(a) = lead {
        let side = 14.0;
        let full = one_line(ui, a.name.as_str(), sub_font.clone(), muted, f32::INFINITY).size().x;
        // A narrow panel (720 px window) drops the icon only when that shows the whole name (the
        // tooltip still says "Playing …"); otherwise the icon stays and the name is cut after it.
        if !(max_w < PANEL_STATUS_MIN_W && full + side + 4.0 > end - x && full <= end - x) {
            let icon = Rect::from_min_size(pos2(x, sub_y + (sub_h - side) / 2.0), Vec2::splat(side));
            icons::paint(ui.painter(), icons::activity(a.kind), icon, presence_color(Presence::Online, &c), base);
            x = icon.right() + 4.0;
        }
        let g = one_line(ui, a.name.as_str(), sub_font.clone(), muted, end - x);
        let w = g.size().x;
        ui.painter().galley(pos2(x, sub_y), g, muted);
        x += w;
        if line.is_some() && end - x > 24.0 {
            let mid = sub_y + sub_h / 2.0;
            ui.painter().vline(x + 6.0, mid - 5.0..=mid + 5.0, Stroke::new(1.0, c.text.to_color32().gamma_multiply(0.1)));
            x += 13.0;
        } else {
            x = end;
        }
    }
    if let Some(line) = line.as_ref().filter(|_| end - x > 8.0) {
        paint_status_text(ui, cx.images, pos2(x, sub_y), line, egui::TextFormat::simple(sub_font, muted), 16.0, end - x, 1);
    }
    let Some(me) = &me else { return };
    // Registered after the avatar widget so the whole area stays clickable.
    let resp = ui.interact(area, ui.make_persistent_id("my_account"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let playing = activity.map(|a| super::super::members::art_tooltip(&a, threads::unix_ms()));
    let tip = [playing, status_tooltip(ui, &status), detail].into_iter().flatten().collect::<Vec<_>>().join("\n");
    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.view.open_profile_above(me.id, guild, panel - vec2(0.0, 8.0));
    }
}

/// (mute, deaf) after a click on the microphone (`mic`) or on the headphones, like Discord:
/// unmuting while deafened also undeafens; deafening implies mute (shown, and the voice module
/// sends both), and undeafening restores the mute switch as it was.
pub(in crate::ui) fn toggle_voice(mute: bool, deaf: bool, mic: bool) -> (bool, bool) {
    match (mic, deaf) {
        (true, true) => (false, false),
        (true, false) => (!mute, false),
        (false, _) => (mute, !deaf),
    }
}

/// Hover pill of the user panel's buttons: an opaque chip (the panel colour with an 8 % text tint),
/// the same on the plain panel and on a nameplate.
pub(crate) fn pill_fill(c: &ThemeColors) -> Color32 {
    user_panel_fill(c).lerp_to_gamma(c.text.to_color32(), 0.08)
}

/// Resting glyph colour of the user panel's buttons: near the text colour like Discord's, so the
/// icons stay readable on a bright nameplate.
fn panel_icon_rest(c: &ThemeColors) -> Color32 {
    c.text.to_color32().gamma_multiply(0.82)
}

/// 32 px icon button of the user panel: soft glyph on the panel (its nameplate shows through),
/// tinted on hover, pressed while `on`; `slashed` is the danger-colored "off" variant. The
/// tooltip is also the accessible name.
fn panel_button(ui: &mut egui::Ui, theme: &Theme, rect: Rect, icon: Icon, tip: &str, slashed: bool, on: bool) -> egui::Response {
    let c = &theme.colors;
    let resp = ui.interact(rect, ui.make_persistent_id(("panel_button", icon as u8)), Sense::click());
    let rect = super::super::motion::pressed(&resp, rect);
    let hot = on || resp.hovered() || resp.has_focus();
    if hot {
        // As bright as a hovered half of the microphone / headphones pill.
        let r = CornerRadius::from(theme.layout.corner_radius.clamp(0.0, 16.0));
        ui.painter().rect_filled(rect, r, pill_fill(c));
        ui.painter().rect_filled(rect, r, c.text.to_color32().gamma_multiply(0.06));
    }
    let color = if slashed {
        c.danger.to_color32()
    } else if hot {
        c.text.to_color32()
    } else {
        panel_icon_rest(c)
    };
    icons::paint(ui.painter(), if slashed { icon.off() } else { icon }, rect.shrink(7.0), color, user_panel_fill(c));
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on || slashed, tip));
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Microphone or headphones (`output`) in `group`: the 32 px button, then the ∨ of its device
/// menu, one pill on hover of either, the hovered half (the ∨ also while its menu is open)
/// brighter; `slashed` (muted / deafened): the red "off" glyph on a red tint. True when the
/// button was clicked.
fn voice_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, group: Rect, output: bool, tip: &str, slashed: bool) -> bool {
    let c = cx.theme.colors.clone();
    let icon = if output { Icon::Headphones } else { Icon::Mic };
    let (button, chevron) = (group.with_max_x(group.left() + 32.0), group.with_min_x(group.left() + 32.0));
    let resp = ui.interact(button, ui.make_persistent_id(("panel_button", icon as u8)), Sense::click());
    let more = ui.interact(chevron, ui.make_persistent_id(("panel_devices", icon as u8)), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more));
    let slash = super::super::motion::anim(ui.ctx(), ui.make_persistent_id(("rc_slash", output)), slashed, super::super::motion::FAST, super::super::motion::FAST * super::super::motion::OUT);
    let (hot, more_hot) = (resp.hovered() || resp.has_focus(), open || more.hovered() || more.has_focus());
    let r = cx.theme.layout.corner_radius.clamp(0.0, 16.0).round() as u8;
    // Held: the pill at 97 % about its centre, like the gear (motion::pressed); hit rects stay.
    let g = super::super::motion::pressed(&resp, super::super::motion::pressed(&more, group));
    let split = g.left() + 32.0 * g.width() / GROUP_W;
    let (button, chevron) = (g.with_max_x(split), g.with_min_x(split));
    let p = ui.painter();
    // What the icon sits on (the slash's gap).
    let mut under = user_panel_fill(&c);
    // Discord: one pill around icon and chevron while either is hovered, or muted / deafened
    // (fading in with the slash), the red tint over it, then the hovered half brighter.
    let pill = if hot || more_hot { 1.0 } else { slash };
    if pill > 0.0 {
        let f = pill_fill(&c).gamma_multiply(pill);
        p.rect_filled(g, r, f);
        under = under.blend(f);
    }
    if slash > 0.0 {
        let tint = c.danger.to_color32().gamma_multiply(0.12 * slash);
        p.rect_filled(g, r, tint);
        under = under.blend(tint);
    }
    if hot || more_hot {
        let (half, corners) = if hot { (button, CornerRadius { nw: r, sw: r, ..CornerRadius::ZERO }) } else { (chevron, CornerRadius { ne: r, se: r, ..CornerRadius::ZERO }) };
        p.rect_filled(half, corners, c.text.to_color32().gamma_multiply(0.06));
        if hot {
            under = under.blend(c.text.to_color32().gamma_multiply(0.06));
        }
    }
    let color = if hot { c.text.to_color32() } else { panel_icon_rest(&c) }.lerp_to_gamma(c.danger.to_color32(), slash);
    icons::paint_slashed(p, icon, button.shrink(7.0), color, under, slash);
    let k = chevron.center() - vec2(2.0, 0.0);
    let v = if more_hot { c.text.to_color32() } else { panel_icon_rest(&c) };
    p.add(Shape::line(vec![k + vec2(-3.5, -1.75), k + vec2(0.0, 1.75), k + vec2(3.5, -1.75)], Stroke::new(1.5, v)));

    let label = if output { "Output options" } else { "Input options" };
    more.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    if more.clicked() && !open {
        // Local: the voice task lists the audio devices (no request).
        cx.cmd.send(Command::ListVoiceDevices);
    }
    let more = if open { more } else { more.on_hover_text(label) };
    device_menu(cx, &more.on_hover_cursor(egui::CursorIcon::PointingHand), output);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, slashed, tip));
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The ∨ menu of the microphone / headphones (`output`): the devices of the last
/// `ListVoiceDevices`, Default first and the pick ticked (a pick goes to the voice task and is
/// saved, like on the Voice & Video page), then a link to that page.
fn device_menu(cx: &mut UiCx<'_>, chevron: &egui::Response, output: bool) {
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let (list, current) = if output { (&cx.state.voice.outputs, &cx.settings.voice_output) } else { (&cx.state.voice.inputs, &cx.settings.voice_input) };
    let (mut pick, mut page, mut volume) = (None, false, false);
    // Close on a click outside only: a click on the slider must not close the menu, a row closes it by hand.
    egui::Popup::menu(chevron).align(egui::RectAlign::TOP_START).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_setup(ui);
        ui.set_max_width(280.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.label(egui::RichText::new(if output { "Output device" } else { "Input device" }).size(12.0).color(muted));
        for name in std::iter::once(None).chain(list.iter().map(Some)) {
            let glyph = if current.as_ref() == name { "✔" } else { "" };
            if menu_item(ui, name.map_or("Default", String::as_str), MenuIcon::Glyph(glyph), text) {
                pick = Some(name.cloned());
                ui.close();
            }
        }
        ui.separator();
        ui.label(egui::RichText::new(if output { "Output volume" } else { "Input volume" }).size(12.0).color(muted));
        let (value, max) = if output {
            (&mut cx.settings.voice_output_volume, crate::voice::audio::MAX_OUTPUT_VOLUME)
        } else {
            (&mut cx.settings.voice_input_volume, crate::voice::audio::MAX_INPUT_VOLUME)
        };
        // Indented like the row text, the value box ending on the icon column.
        // A fixed value box, so the menu keeps its width from 0 to 200 %.
        let pad = ui.spacing().button_padding.x;
        ui.spacing_mut().interact_size.x = 52.0;
        let sp = ui.spacing();
        let width = ui.available_width() - 2.0 * pad - sp.item_spacing.x - sp.interact_size.x;
        let r = ui
            .horizontal(|ui| {
                ui.add_space(pad);
                ui.spacing_mut().slider_width = width.max(60.0);
                ui.add(egui::Slider::new(value, 0..=max).suffix(" %"))
            })
            .inner;
        if r.changed() {
            if output {
                crate::voice::audio::set_output_volume(*value);
            } else {
                crate::voice::audio::set_input_volume(*value);
            }
        }
        // shortcut: saved when a drag ends or a click/typed value lands (a small toml write), not per drag frame.
        volume = r.drag_stopped() || (r.changed() && !r.dragged());
        ui.separator();
        page = menu_item(ui, "Voice settings", MenuIcon::Glyph("⚙"), text);
        if page {
            ui.close();
        }
    });
    if volume && let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
    if let Some(name) = pick {
        *(if output { &mut cx.settings.voice_output } else { &mut cx.settings.voice_input }) = name;
        cx.cmd.send(Command::SetVoiceDevices { input: cx.settings.voice_input.clone(), output: cx.settings.voice_output.clone() });
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
    if page {
        cx.view.settings_page = super::super::user_settings::Page::VoiceVideo;
        cx.view.settings_open = true;
    }
}

/// Test hook `RUSTCORD_OPEN=status:<online|idle|dnd|invisible>`: my status as the gateway would
/// report it, with a sample custom status, and a game as my member-list presence carries it
/// (not with `RUSTCORD_FAKE_GAME`: then my detected game shows).
pub(in crate::ui) fn demo_status(state: &mut AppState, status: &str) {
    let Some(status) = UserStatus::parse(status) else { return };
    let emoji = crate::model::Emoji { name: Some("🦀".into()), ..Default::default() };
    let custom_status = Some(CustomStatus { text: Some("Rewriting it in Rust".into()), emoji: Some(emoji) });
    state.apply_gateway(crate::model::GatewayEvent::MyStatus { status, custom_status }, None);
    if let Some(me) = state.me.as_ref().map(|u| u.id) {
        let game = std::env::var_os("RUSTCORD_FAKE_GAME").is_none().then(|| super::super::members::demo_activity(0));
        let p = crate::model::UserPresence { status: status.presence(), activity: game, ..Default::default() };
        state.apply_gateway(crate::model::GatewayEvent::PresenceUpdate(vec![(me, p)]), None);
    }
}

/// (status line, connection details for the tooltip unless connected) of the user panel.
fn my_status_line(ui: &egui::Ui, cx: &UiCx<'_>) -> (StatusText, Option<String>) {
    let (conn, offline_mode) = (&cx.state.conn, crate::config::offline_mode());
    let elapsed = cx.view.conn_since.elapsed().as_secs();
    if matches!(conn, ConnState::Reconnecting { .. }) && !offline_mode {
        // Keep the countdown (tooltip) ticking.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let detail = (*conn != ConnState::Connected || offline_mode).then(|| connection_label(conn, elapsed, offline_mode));
    (my_line(cx.state, offline_mode), detail)
}

/// The text of `my_status_line`: while connecting the connection, else my custom status or
/// my status once the gateway reported it.
fn my_line(state: &AppState, offline_mode: bool) -> StatusText {
    let connecting = matches!(state.conn, ConnState::Connecting | ConnState::Reconnecting { .. });
    match state.chat.my_status {
        Some(s) if !connecting => status_text(state.chat.my_custom_status.as_ref(), None).unwrap_or_else(|| (None, status_label(s).into())),
        _ => (None, connection_word(&state.conn, offline_mode).into()),
    }
}

/// My status dot: my chosen status once known, else the connection state (idle while
/// connecting).
pub(in crate::ui) fn my_presence(state: &AppState) -> Presence {
    match (state.chat.my_status, &state.conn, crate::config::offline_mode()) {
        (Some(s), ..) => s.presence(),
        (None, _, true) | (None, ConnState::Offline, _) => Presence::Offline,
        (None, ConnState::Connected, _) => Presence::Online,
        _ => Presence::Idle,
    }
}

/// The one word under my name.
fn connection_word(conn: &ConnState, offline_mode: bool) -> &'static str {
    match (conn, offline_mode) {
        (_, true) | (ConnState::Offline, _) => "Offline",
        (ConnState::Connected, _) => "Online",
        (ConnState::Connecting, _) => "Connecting…",
        (ConnState::Reconnecting { .. }, _) => "Reconnecting…",
    }
}

/// Details of the connection state (tooltip of the user panel's status line).
fn connection_label(conn: &ConnState, elapsed_secs: u64, offline_mode: bool) -> String {
    if offline_mode {
        return "Offline mode".into();
    }
    match conn {
        ConnState::Connected => "Connected".into(),
        ConnState::Connecting => "Connecting…".into(),
        ConnState::Reconnecting { in_secs, .. } => {
            let left = u64::from(*in_secs).saturating_sub(elapsed_secs);
            if left == 0 { "Reconnecting…".into() } else { format!("Reconnecting in {left}s") }
        }
        ConnState::Offline => "Offline".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_labels() {
        assert_eq!(connection_label(&ConnState::Connected, 0, false), "Connected");
        assert_eq!(connection_label(&ConnState::Connected, 0, true), "Offline mode");
        assert_eq!(connection_label(&ConnState::Reconnecting { attempt: 2, in_secs: 5 }, 2, false), "Reconnecting in 3s");
        assert_eq!(connection_label(&ConnState::Reconnecting { attempt: 2, in_secs: 5 }, 9, false), "Reconnecting…");
        assert_eq!(connection_label(&ConnState::Offline, 0, false), "Offline");
    }

    #[test]
    fn connection_words() {
        assert_eq!(connection_word(&ConnState::Connected, false), "Online");
        assert_eq!(connection_word(&ConnState::Connected, true), "Offline");
        assert_eq!(connection_word(&ConnState::Reconnecting { attempt: 1, in_secs: 3 }, false), "Reconnecting…");
        assert_eq!(connection_word(&ConnState::Offline, false), "Offline");
    }

    #[test]
    fn mute_and_deafen_toggles() {
        // Mic: plain toggle; while deafened it undeafens and unmutes.
        assert_eq!(toggle_voice(false, false, true), (true, false));
        assert_eq!(toggle_voice(true, false, true), (false, false));
        assert_eq!(toggle_voice(true, true, true), (false, false));
        assert_eq!(toggle_voice(false, true, true), (false, false));
        // Headphones: toggle deafen, keep the mute switch for when it ends.
        assert_eq!(toggle_voice(false, false, false), (false, true));
        assert_eq!(toggle_voice(false, true, false), (false, false));
        assert_eq!(toggle_voice(true, false, false), (true, true));
        assert_eq!(toggle_voice(true, true, false), (true, false));
    }
}
