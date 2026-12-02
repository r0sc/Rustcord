//! The call island (docs/DESIGN.md §8): the pill in the title bar while I am in a voice or DM call.
//! OWNERSHIP: navigation-social engineer (docs/SOCIAL_UI_DESIGN.md).

use super::*;
use crate::ui::{call, messages, motion, semibold};

/// The island's connect ring: peak-end, once.
const RING: f32 = 0.48;

/// What the island shows, kept while it fades out after the call ended.
#[derive(Clone)]
struct IslandInfo {
    connected: bool,
    muted: bool,
    channel: Id,
    place: String,
    server: Option<String>,
}

/// The island's width, gliding over BASE only when what it shows changed within the last BASE
/// (state word, channel, whether the server name fits); a CallTimer tick or a window resize
/// changes it at once.
pub(super) fn island_width(ctx: &egui::Context, key: egui::Id, look: (bool, Id, bool), width: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| {
        let e = d.get_temp_mut_or(key.with("look"), (look, now));
        if e.0 != look {
            *e = (look, now);
        }
        e.1
    });
    if now - since > f64::from(motion::secs(ctx, motion::BASE)) {
        motion::forget(ctx, key.with("w"));
    }
    motion::value(ctx, key.with("w"), width, motion::BASE)
}

/// Call island (docs/DESIGN.md §8): a pill centred in the title bar while I am in a voice or DM
/// call, over the location label: state, channel, server, mute and disconnect. Returns its
/// opacity (0 when it is not shown), which the label fades against.
pub(super) fn call_island(ui: &mut egui::Ui, cx: &mut UiCx<'_>, row: Rect) -> f32 {
    let ctx = ui.ctx().clone();
    let key = egui::Id::unique("rc_call_island");
    let in_call = cx.state.voice.channel_id;
    let t = motion::anim(&ctx, key, in_call.is_some(), motion::BASE, motion::BASE * motion::OUT);
    let info = match in_call {
        Some(ch) => {
            let guild = cx.state.channels.get(&ch).and_then(|x| x.guild_id).and_then(|g| cx.state.guild(g)).map(|g| g.name.clone());
            let info = IslandInfo { connected: cx.state.voice.connected, muted: cx.view.self_mute || cx.view.self_deaf || call::speak_block(cx.state).is_some(), channel: ch, place: cx.state.channel_name(ch), server: guild };
            ctx.data_mut(|d| d.insert_temp(key, info.clone()));
            info
        }
        None => match ctx.data(|d| d.get_temp::<IslandInfo>(key)).filter(|_| t > 0.0) {
            Some(info) => info,
            None => {
                ctx.data_mut(|d| d.remove::<IslandInfo>(key));
                return 0.0;
            }
        },
    };
    let max_w = 420f32.min(row.width() - 240.0);
    if max_w < 160.0 {
        return 0.0;
    }
    let tk = cx.theme.tokens();
    let c = &cx.theme.colors;
    let (text, muted, danger) = (c.text.to_color32(), c.text_muted.to_color32(), c.danger.to_color32());
    let live = in_call.is_some();
    let (word, word_color) = if info.connected { ("Voice connected", tk.positive_text) } else { ("Connecting…", crate::theme::readable_on(tk.attention, tk.raised)) };
    let word_text = crate::plugins::sidebar::call_timer(&ctx, cx.state, word);
    let word_g = one_line(ui, word_text, semibold(13.0), word_color, f32::INFINITY);
    let chan_full = one_line(ui, info.place.clone(), semibold(14.0), text, f32::INFINITY);
    let server_full = info.server.as_ref().map(|s| one_line(ui, s.clone(), FontId::proportional(12.0), muted, f32::INFINITY));
    // 12 pad, dot, 8, word, 8, channel [6, server], 10, two 24 px buttons 4 apart, 2 pad.
    let fixed = 12.0 + 8.0 + 8.0 + word_g.size().x + 8.0 + 10.0 + 52.0 + 2.0;
    let room = max_w - fixed;
    let server_w = server_full.as_ref().map_or(0.0, |g| 6.0 + g.size().x);
    let show_server = chan_full.size().x + server_w <= room;
    let chan_w = chan_full.size().x.min(room.max(0.0));
    let width = island_width(&ctx, key, (info.connected, info.channel, show_server), (fixed + chan_w + if show_server { server_w } else { 0.0 }).max(160.0));

    // The island grows out of the location label (§7): `full` is where its parts sit; `pill` is how
    // much of it shows now, from the label's width + 24 to `width`.
    let full = Rect::from_center_size(row.center(), vec2(width, 28.0));
    let label_w = ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("rc_location_w"))).unwrap_or(160.0);
    let pill = Rect::from_center_size(row.center(), vec2(egui::lerp((label_w + 24.0)..=width, t), 28.0));
    let to_gap = full.right() - 2.0 - 52.0;
    let unmute = Rect::from_min_size(pos2(to_gap, full.center().y - 12.0), Vec2::splat(24.0));
    let hang = unmute.translate(vec2(28.0, 0.0));
    let place = Rect::from_min_max(full.min, pos2(unmute.left() - 4.0, full.max.y));
    // Connected: the dot blends to green over FAST and pops once (docs/DESIGN.md §7); the first sight just shows it.
    let dot = motion::anim(&ctx, key.with("dot"), info.connected, motion::FAST, motion::FAST);
    let was = ctx.data(|d| d.get_temp::<bool>(key.with("was")));
    ctx.data_mut(|d| d.insert_temp(key.with("was"), info.connected));
    if was == Some(false) && info.connected {
        motion::pop(&ctx, key.with("pop"));
        motion::pop(&ctx, key.with("ring"));
    }
    let pop = motion::popped(&ctx, key.with("pop"));
    let ring = motion::shot(&ctx, key.with("ring"), RING);
    let pal = messages::Pal::new(cx.theme);
    let mut action = None;
    // The chrome fades in with the growth, the content from 40 % of it.
    ui.scope(|ui| {
        ui.multiply_opacity(t);
        let p = ui.painter().clone();
        let stroke = if tk.mode == crate::theme::Mode::HighContrast { Stroke::new(1.5, muted) } else { Stroke::new(1.0, tk.rule) };
        p.add(messages::contact(pill, CornerRadius::same(14), ctx.global_style().visuals.popup_shadow.color));
        p.rect_filled(pill, 14, tk.raised);
        p.rect_stroke(pill, 14, stroke, egui::StrokeKind::Inside);
        messages::sheen(&p, pill, 14.0, &tk);
    });
    ui.scope(|ui| {
        ui.multiply_opacity(((t - 0.4) / 0.6).clamp(0.0, 1.0));
        // While the pill grows, its round ends and edge stroke must not show the content's edges.
        let inset = if t < 1.0 { 4.0 } else { 0.0 };
        let p = ui.painter().with_clip_rect(pill.shrink2(vec2(inset, 0.0)).intersect(ui.painter().clip_rect()));

        // The text part is one button: select the call's channel.
        let go = ui.interact(place, ui.make_persistent_id("call_island_place"), Sense::click());
        if go.hovered() && live {
            p.rect_filled(place.intersect(pill), CornerRadius { nw: 14, sw: 14, ne: 4, se: 4 }, tk.hover);
        }
        let mid = full.center().y;
        // The text is laid out for the final width: cut it at the buttons while the pill catches up.
        let q = p.with_clip_rect(place.intersect(p.clip_rect()));
        let dot_at = pos2(full.left() + 12.0 + 4.0, mid);
        if let Some(lin) = ring {
            // One ring from the dot as it turns connected: r 4 -> 12, 70 % -> 0.
            q.circle_stroke(dot_at, egui::lerp(4.0..=12.0, motion::ease(lin)), Stroke::new(1.5, tk.positive.gamma_multiply(0.7 * (1.0 - lin))));
        }
        q.circle_filled(dot_at, 4.0 * pop, tk.attention.lerp_to_gamma(tk.positive, dot));
        let mut x = full.left() + 12.0 + 8.0 + 8.0;
        q.galley(pos2(x, mid - word_g.size().y / 2.0), word_g.clone(), word_color);
        x += word_g.size().x + 8.0;
        let chan = if chan_w < chan_full.size().x { one_line(ui, info.place.clone(), semibold(14.0), text, chan_w) } else { chan_full.clone() };
        q.galley(pos2(x, mid - chan.size().y / 2.0), chan.clone(), text);
        if let (true, Some(g)) = (show_server, &server_full) {
            q.galley(pos2(x + chan.size().x + 6.0, mid - g.size().y / 2.0), g.clone(), muted);
        }
        if live {
            let name = match &info.server {
                Some(s) => format!("{}, {}, {s}", word, info.place),
                None => format!("{}, {}", word, info.place),
            };
            go.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if go.has_focus() {
                messages::focus_ring(ui, &pal, place, 14.0);
            }
            if go.on_hover_text(format!("Open {}", info.place)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                action = Some(false);
            }
        }

        // Mute and disconnect: 24 px round buttons, 16 px icons.
        let mic = ui.interact(unmute, ui.make_persistent_id("call_island_mute"), Sense::click());
        let r = motion::pressed(&mic, unmute);
        // Muting draws the slash from its top end while the danger tint comes in (§7).
        let slash = motion::anim(&ctx, key.with("slash"), info.muted, motion::FAST, motion::FAST * motion::OUT);
        let fill = if slash > 0.0 { danger.gamma_multiply(0.12 * slash) } else if mic.hovered() { tk.hover } else { Color32::TRANSPARENT };
        p.circle_filled(r.center(), r.width() / 2.0, fill);
        icons::paint_slashed(&p, Icon::Mic, Rect::from_center_size(r.center(), Vec2::splat(16.0)), text.lerp_to_gamma(danger, slash), tk.raised.blend(fill), slash);
        let tip = if info.muted { "Unmute" } else { "Mute" };
        mic.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
        if mic.has_focus() {
            messages::focus_ring(ui, &pal, unmute, 12.0);
        }
        if live && mic.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            action = Some(true);
        }

        let end = ui.interact(hang, ui.make_persistent_id("call_island_end"), Sense::click());
        let r = motion::pressed(&end, hang);
        let hot = end.hovered() || end.has_focus();
        let (fill, fg) = if hot { (tk.danger_fill, tk.danger_label) } else { (Color32::TRANSPARENT, danger) };
        p.circle_filled(r.center(), r.width() / 2.0, fill);
        icons::paint(&p, Icon::Hangup, Rect::from_center_size(r.center(), Vec2::splat(16.0)), fg, tk.raised.blend(fill));
        end.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Disconnect"));
        if end.has_focus() {
            messages::focus_ring(ui, &pal, hang, 12.0);
        }
        if live && end.on_hover_text("Disconnect").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            cx.cmd.send(Command::LeaveVoice);
        }
    });
    match action {
        Some(false) => {
            cx.state.select_channel(info.channel);
            cx.view.settings_open = false;
        }
        Some(true) => call::toggle_mute(cx, true),
        None => {}
    }
    t
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_width_glides_only_for_a_new_look() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique("island_test");
        let at = |t: f64, look: (bool, Id, bool), w: f32| {
            let mut v = 0.0;
            let mut out = ctx.run_ui(egui::RawInput { time: Some(t), ..Default::default() }, |ui| v = island_width(ui.ctx(), key, look, w));
            out.textures_delta.clear();
            v
        };
        let (a, b) = ((false, Id(1), true), (true, Id(1), true));
        assert_eq!(at(0.0, a, 200.0), 200.0);
        assert_eq!(at(1.0, a, 207.0), 207.0, "a timer tick: at once");
        assert_eq!(at(2.0, b, 237.0), 207.0, "a new look starts from where it is");
        let mid = at(2.1, b, 237.0);
        assert!(mid > 207.0 && mid < 237.0);
        assert_eq!(at(2.5, b, 237.0), 237.0);
        assert_eq!(at(3.0, b, 244.0), 244.0, "later changes are at once again");
    }
}
