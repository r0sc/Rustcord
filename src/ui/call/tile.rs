//! One participant tile of the call stage: avatar or video, name pill, marks, the Watch button
//! and the tile's menu (a pure move out of `call.rs`).
//! OWNERSHIP: video-ui engineer.

use super::*;

/// Tile number `k` (at most 6 count) arriving (`add` gets how far it has arrived, 0 -> 1) with the stage: 0.96 -> 1 about its centre and fading in
/// over BASE, STAGGER apart (DESIGN §7). Always wrapped, so ids do not change when it ends.
pub(super) fn arrives<R>(ui: &mut egui::Ui, k: usize, rect: Rect, add: impl FnOnce(&mut egui::Ui, f32) -> R) -> R {
    let a = crate::ui::motion::stagger(ui.ctx(), egui::Id::unique("rc_tiles_in"), true, k);
    ui.with_visual_transform(crate::ui::motion::about(rect.center(), egui::lerp(crate::ui::motion::GROW..=1.0, a)), |ui| {
        if a < 1.0 {
            ui.multiply_opacity(a);
        }
        add(ui, a)
    })
    .inner
}

pub(super) fn tile(ui: &mut egui::Ui, cx: &mut UiCx<'_>, t: &Tile, rect: Rect, (glow, arrived): (&mut Vec<Shape>, f32)) {
    // Scrolled away: not painted, so `sync` hides its video.
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 8, t.tint);
    let c = cx.theme.colors.clone();
    // Red marks and the "Live" tag: the danger fill (>= 3:1 on the dark pills too).
    let (green, red) = (presence_color(Presence::Online, &c), crate::theme::Tokens::new(&c).danger_fill);
    let shown = t.video.as_ref().is_some_and(|k| paint_video(&p, &mut cx.view.call_ui, k, rect, t.mine));
    let watch = t.stream.as_ref().filter(|_| !t.mine && !shown);
    // The name pill needs 64 px; smaller tiles (a short stage) show it while hovered.
    let pill_room = rect.height() >= 64.0;
    // A stream not watched shows the button, with the avatar above it when there is room.
    if !shown && (watch.is_none() || rect.height() >= 150.0) {
        let side = (rect.height() * 0.36).clamp(24.0, 96.0);
        let mut c = rect.center() - vec2(0.0, if watch.is_some() { 22.0 } else { 0.0 });
        if pill_room {
            c.y = c.y.min(rect.bottom() - 40.0 - side / 2.0);
        }
        let a = Rect::from_center_size(c, Vec2::splat(side));
        let opacity = if t.stream.is_some() { 0.5 } else if t.ringing || t.absent { 0.4 } else { 1.0 };
        match &t.avatar {
            Some(url) => user_avatar_at(ui, cx.images, url, a, false, opacity, (t.user, &t.name)),
            None => crate::ui::images::paint_initial(&p, a, side / 2.0, t.user.0, &t.name, true),
        }
        if t.ringing {
            // The incoming-call popup's ring, pulsing outward; frames only while someone rings.
            // Reduced motion: a still ring at mid-phase.
            let still = crate::ui::motion::secs(ui.ctx(), 1.0) == 0.0;
            let phase = if still { 0.5 } else { (ui.input(|i| i.time) % PULSE_S / PULSE_S) as f32 };
            p.circle_stroke(c, side / 2.0 + 2.0 + side * 0.18 * phase, Stroke::new(3.0, green.gamma_multiply(1.0 - phase)));
            if !still {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            }
        }
    }
    // High Contrast: every tile outlined, like the rest of that theme. Speaking: the tile, green.
    if crate::theme::is_high_contrast(&c) {
        p.rect_stroke(rect, 8, Stroke::new(1.0, FG_MUTED), StrokeKind::Inside);
    }
    // On at once, off fading over FAST: the ring does not flicker with the voice (principle 18).
    let speak = crate::ui::motion::anim(ui.ctx(), ui.make_persistent_id(("rc_speak", &t.key)), t.speaking, 0.0, crate::ui::motion::FAST);
    if speak > 0.0 {
        p.rect_stroke(rect, 8, Stroke::new(2.0, green.gamma_multiply(speak)), StrokeKind::Inside);
    }
    // Their light: blooms over BASE, holds still while they speak (no frames), fades over FAST (DESIGN §10.8). High Contrast: the ring only.
    let lit = crate::ui::motion::anim(ui.ctx(), ui.make_persistent_id(("rc_light", &t.key)), t.speaking, crate::ui::motion::BASE, crate::ui::motion::FAST);
    if lit > 0.0 && !crate::theme::is_high_contrast(&c) {
        let user = cx.state.users.get(&t.user).or(cx.state.me.as_ref().filter(|u| u.id == t.user));
        let guild_id = cx.state.selected_guild;
        let colour = user.and_then(|u| crate::ui::aura::of(ui.ctx(), cx, u, guild_id)).unwrap_or(green);
        glow.push(crate::ui::light::soft_glow(rect, 8.0, colour.gamma_multiply(0.55 * lit * arrived).additive(), 36.0));
    }
    if let Some(key) = &t.stream {
        live_pill(&p, rect.left_top() + vec2(8.0, 16.0), red);
        super::viewers::paint(ui, cx, &p, rect, key);
    }
    if pill_room || ui.rect_contains_pointer(rect) {
        name_pill(ui, &p, t, rect, red);
    } else if t.muted || t.deaf {
        // No room for the pill: its most severe mark alone, in the corner.
        let c = rect.right_bottom() - Vec2::splat(14.0);
        p.circle_filled(c, 11.0, Color32::from_black_alpha(170));
        let icon = if t.deaf { Icon::Deafened } else { Icon::MicOff };
        icons::paint(&p, icon, Rect::from_center_size(c, Vec2::splat(14.0)), if t.by_server { red } else { FG }, Color32::from_gray(30));
    }

    // Registered after the avatar so the whole tile takes the click; the buttons below win.
    // A watched stream also takes the wheel and drags (`zoom.rs`).
    let zoomable = shown && !t.mine && matches!(&t.video, Some(VideoKey::Stream(_)));
    // Only the expanded tile drags (to pan); in the grid the wheel and a drag belong to the grid's scrolling.
    let focused = cx.view.call_ui.focus.as_ref() == Some(&t.key);
    let resp = ui.interact(rect, ui.make_persistent_id(("call_tile", &t.key)), if zoomable && focused { Sense::click_and_drag() } else { Sense::click() });
    let zoom_resp = zoomable.then(|| resp.clone());
    let what = if t.stream.is_some() {
        format!("{}'s stream", t.name)
    } else if t.ringing {
        format!("{}, ringing", t.name)
    } else if t.absent {
        format!("{}, not in the call", t.name)
    } else {
        t.name.clone()
    };
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, focused, &what));
    // The user menu, as on their voice row (VolumeBooster's slider is one of its entries); the
    // profile card opens over the tile.
    let at = (pos2(rect.center().x, rect.top() + 8.0), egui::Align2::CENTER_TOP);
    if t.mine && t.stream.is_some() {
        super::menus::my_stream_menu(cx, &resp);
    } else if t.stream.is_some() && crate::ui::sidebar::levels::in_my_call(cx.state, t.user) {
        crate::ui::sidebar::levels::stream_context_menu(&resp, cx, t.user, cx.state.selected_guild, at);
    } else {
        crate::ui::sidebar::user_context_menu(&resp, cx, t.user, cx.state.selected_guild, at);
    }
    // A zoomed stream keeps its focus state: a click (or the two of a double-click that resets) must not toggle it.
    let zoomed = t.video.as_ref().is_some_and(|k| cx.view.call_ui.zoom.contains_key(k));
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !zoomed {
        cx.view.call_ui.focus = if focused { None } else { Some(t.key.clone()) };
    }
    if let (Some(r), Some(key)) = (&zoom_resp, &t.video) {
        super::zoom::interact(ui, cx, key, r, rect, focused);
    }
    if let Some(key) = watch {
        let joining = cx.view.call_ui.watching.get(key);
        if let Some(Some(clicked)) = joining {
            // A frame when the click expires (`sync` then forgets it), even in an idle window.
            ui.ctx().request_repaint_after(CONNECT_TIMEOUT.saturating_sub(clicked.elapsed()));
        }
        let joining = joining.is_some();
        let b = Rect::from_center_size(pos2(rect.center().x, if rect.height() >= 150.0 { rect.center().y + 40.0 } else { rect.center().y }), vec2(132.0, 32.0));
        let label = egui::RichText::new(if joining { "Joining…" } else { "Watch stream" }).color(c.accent_text.to_color32());
        let button = egui::Button::new(label).fill(c.accent.to_color32()).corner_radius(8).min_size(b.size());
        let enabled = cx.state.voice.connected;
        let layout = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
        if ui.new_child(UiBuilder::new().max_rect(b).layout(layout)).add_enabled(enabled, button).clicked() {
            cx.view.call_ui.watching.entry(key.clone()).or_insert(Some(Instant::now()));
            cx.cmd.send(video(VideoCommand::WatchStream { stream_key: key.clone() }));
        }
    }
    if t.absent && let Some(ch) = cx.state.voice.channel_id {
        let b = Rect::from_min_size(rect.right_bottom() - vec2(8.0 + 60.0, 8.0 + 24.0), vec2(60.0, 24.0));
        if pill_room || ui.rect_contains_pointer(rect) {
            // Drawn like the name pill beside it: 24 px, 13 px text, 97 % while pressed.
            let sent = cx.view.call_ui.rung.get(&t.user).copied();
            let waiting = ring_waiting(sent, Instant::now());
            if let Some(at) = sent.filter(|_| waiting) {
                ui.ctx().request_repaint_after(RING_WAIT.saturating_sub(at.elapsed()));
            }
            let enabled = cx.state.voice.connected && !waiting;
            let resp = ui.interact(b, ui.make_persistent_id(("call_ring", t.user)), if enabled { Sense::click() } else { Sense::hover() });
            let r = crate::ui::motion::pressed(&resp, b);
            let fill = if resp.hovered() && enabled { c.accent.to_color32().gamma_multiply(0.85) } else { c.accent.to_color32() };
            ui.painter().rect_filled(r, 4, if enabled { fill } else { fill.gamma_multiply(0.5) });
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Ring", FontId::proportional(13.0), c.accent_text.to_color32());
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, format!("Ring {}", t.name)));
            let resp = resp.on_hover_text(format!("Ring {}", t.name));
            let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            // One click, one ring: the gateway's CALL_UPDATE then shows them as ringing.
            if resp.clicked() {
                cx.view.call_ui.rung.insert(t.user, Instant::now());
                cx.cmd.send(Command::RingCall { channel_id: ch, recipients: Some(vec![t.user]), check_ringable: false });
            }
        }
    }
    // Disable video / Enable video (also in their user menu, `video_off`): their camera is on in the call; this changes only what I see.
    if matches!(t.key, TileKey::User(_)) && !t.mine && cx.state.voice.video.remote.contains_key(&VideoKey::User(t.user)) {
        let off = cx.view.call_ui.video_off.contains(&t.user);
        let hot = ui.rect_contains_pointer(rect) || cx.view.call_ui.focus.as_ref() == Some(&t.key);
        let x = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 8.0), Vec2::splat(32.0));
        let id = ui.make_persistent_id(("call_video_off", t.user));
        // Always there while off (it is the way back); otherwise on hover or while the tile has focus.
        // A focused button must take Enter and Space, which egui turns into clicks only for a clickable sense.
        let focused = ui.memory(|m| m.has_focus(id));
        let resp = ui.interact(x, id, if hot || off || focused { Sense::click() } else { Sense::focusable_noninteractive() });
        if hot || off || resp.has_focus() {
            let alpha = if resp.hovered() || resp.has_focus() { 230 } else { 170 };
            ui.painter().circle_filled(x.center(), 16.0, Color32::from_black_alpha(alpha));
            let icon = if off { Icon::Camera } else { Icon::CameraOff };
            icons::paint(ui.painter(), icon, Rect::from_center_size(x.center(), Vec2::splat(16.0)), FG, Color32::TRANSPARENT);
        }
        let tip = if off { format!("Enable {}'s video", t.name) } else { format!("Disable {}'s video", t.name) };
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &tip));
        if resp.on_hover_text(&tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            toggle_video(cx, t.user);
        }
    }
    // My own stream: a button that opens the picker in switch mode (also in the tile's menu).
    if t.mine && t.stream.is_some() && cx.state.voice.video.screen_share.is_some() {
        let hot = ui.rect_contains_pointer(rect) || cx.view.call_ui.focus.as_ref() == Some(&t.key);
        let x = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 8.0), Vec2::splat(32.0));
        let id = ui.make_persistent_id("call_change_stream");
        let focused = ui.memory(|m| m.has_focus(id));
        let resp = ui.interact(x, id, if hot || focused { Sense::click() } else { Sense::focusable_noninteractive() });
        if hot || resp.has_focus() {
            let alpha = if resp.hovered() || resp.has_focus() { 230 } else { 170 };
            ui.painter().circle_filled(x.center(), 16.0, Color32::from_black_alpha(alpha));
            icons::paint(ui.painter(), Icon::Screen, Rect::from_center_size(x.center(), Vec2::splat(16.0)), FG, Color32::TRANSPARENT);
        }
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Change window, screen or quality"));
        if resp.on_hover_text("Change window, screen or quality").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            crate::ui::screen_share::open_switch(cx);
        }
    }
    // Also while joining or before the first frame (a watch that never decodes must be stoppable).
    let call = &cx.view.call_ui;
    let stoppable = |k: &String| call.watching.contains_key(k) || cx.state.voice.video.remote.contains_key(&VideoKey::Stream(k.clone()));
    if let Some(key) = t.stream.as_ref().filter(|k| !t.mine && ui.rect_contains_pointer(rect) && stoppable(k)) {
        // On its own backdrop (the name pill's), legible over a bright shared screen.
        let x = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 8.0), Vec2::splat(32.0));
        let resp = ui.interact(x, ui.make_persistent_id("call_stop_watching"), Sense::click());
        let alpha = if resp.hovered() || resp.has_focus() { 230 } else { 170 };
        ui.painter().circle_filled(x.center(), 16.0, Color32::from_black_alpha(alpha));
        icons::paint(ui.painter(), Icon::Close, Rect::from_center_size(x.center(), Vec2::splat(16.0)), FG, Color32::TRANSPARENT);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Stop watching"));
        if resp.on_hover_text("Stop watching").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            cx.view.call_ui.watching.remove(key);
            cx.view.call_ui.focus = None;
            cx.cmd.send(video(VideoCommand::StopWatching { stream_key: key.clone() }));
        }
    }
}

/// Bottom-left label: mute / deafen marks (red when by a moderator), the name, LIVE or a muted
/// "Ringing…". The name keeps up to 40 px: in a narrow tile LIVE / Ringing… go first (the
/// stream tile / the pulse say it), then all marks but the most severe one (deafened), before
/// the name is elided.
fn name_pill(ui: &egui::Ui, p: &egui::Painter, t: &Tile, rect: Rect, red: Color32) {
    let mut marks: Vec<Icon> = [(t.muted, Icon::MicOff), (t.deaf, Icon::Deafened)].into_iter().filter(|m| m.0).map(|m| m.1).collect();
    let mut live = t.live && t.stream.is_none();
    let font = FontId::proportional(13.0);
    let want = p.layout_no_wrap(t.name.clone(), font.clone(), FG).size().x.min(40.0);
    let ringing = t.ringing.then(|| p.layout_no_wrap("Ringing…".into(), font.clone(), FG_MUTED));
    let ring_w = ringing.as_ref().map_or(0.0, |g| g.size().x + 6.0);
    // The Ring button of an absent member takes the right corner (68 px).
    let room = |marks: usize, live: bool| rect.width() - 32.0 - marks as f32 * 20.0 - if live { 44.0 } else { 0.0 } - if t.absent { 68.0 } else { 0.0 };
    let ringing = ringing.filter(|_| room(0, false) - ring_w >= want);
    let ring_w = if ringing.is_some() { ring_w } else { 0.0 };
    live &= room(marks.len(), live) >= want;
    if room(marks.len(), live) < want {
        marks.drain(..marks.len().saturating_sub(1));
    }
    let g = one_line(ui, t.name.as_str(), font, FG, room(marks.len(), live) - ring_w);
    let w = 16.0 + marks.len() as f32 * 20.0 + g.size().x + if live { 44.0 } else { 0.0 } + ring_w;
    let pill = Rect::from_min_size(pos2(rect.left() + 8.0, rect.bottom() - 32.0), vec2(w, 24.0));
    let bg = Color32::from_black_alpha(170);
    p.rect_filled(pill, 4, bg);
    let mut x = pill.left() + 8.0;
    for icon in marks {
        let color = if t.by_server { red } else { FG };
        icons::paint(p, icon, Rect::from_min_size(pos2(x, pill.center().y - 8.0), Vec2::splat(16.0)), color, Color32::from_gray(30));
        x += 20.0;
    }
    p.galley(pos2(x, pill.center().y - g.size().y / 2.0), g.clone(), FG);
    if live {
        live_pill(p, pos2(x + g.size().x + 6.0, pill.center().y), red);
    }
    if let Some(r) = ringing {
        p.galley(pos2(x + g.size().x + 6.0, pill.center().y - r.size().y / 2.0), r, FG_MUTED);
    }
    hang_pill(ui, p, t, pill, rect);
}

/// The person's hang status in a small pill above their name pill, when the tile is wide enough.
fn hang_pill(ui: &egui::Ui, p: &egui::Painter, t: &Tile, name: Rect, tile: Rect) {
    let text = if t.mine { crate::activity::hang::current().map(|h| h.text) } else { crate::activity::hang::of_user(t.user) };
    let Some(text) = text.filter(|_| t.stream.is_none()) else { return }; // a stream tile has its own button
    let max = tile.width() - 16.0 - 16.0;
    if max < 60.0 || tile.height() < 90.0 {
        return;
    }
    let g = one_line(ui, text.as_str(), FontId::proportional(12.0), FG, max);
    let pill = Rect::from_min_size(pos2(name.left(), name.top() - 26.0), vec2(g.size().x + 16.0, 22.0));
    p.rect_filled(pill, 4, Color32::from_black_alpha(170));
    p.galley(pos2(pill.left() + 8.0, pill.center().y - g.size().y / 2.0), g, FG);
}

