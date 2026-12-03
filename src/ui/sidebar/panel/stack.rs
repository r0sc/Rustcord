//! The Rustcord design's user panel: the account chip (two rows) and, while in a call, the voice dock above it
//! (a pill with the call's state, camera, screen share and hang up). The chip's drawing is `account_row`'s, laid
//! out by `rows`; the Discord design keeps one row.

use super::super::super::{call, glass, motion, semibold};
use super::*;

/// The dock's height and its gap to the chip.
const DOCK_H: f32 = 56.0;
const DOCK_GAP: f32 = 10.0;
/// The dock and chip buttons' side, and their gap.
const BTN: f32 = 36.0;

/// The chip: 8, the name row (two text lines, at least 48), 4, the button row, 8.
pub(super) fn chip_h(font: f32) -> f32 {
    8.0 + (2.0 * font + 18.0).max(48.0) + 4.0 + BTN + 8.0
}

/// What the dock and its gap add above the chip while in a call.
pub(super) fn dock_h(in_voice: bool) -> f32 {
    if in_voice { DOCK_H + DOCK_GAP } else { 0.0 }
}

/// The whole stack: the chip, with the dock over it while in a call.
pub(super) fn stack_h(font: f32, in_voice: bool) -> f32 {
    chip_h(font) + dock_h(in_voice)
}

/// Where `account_row`'s parts sit in `rect`.
pub(super) struct Rows {
    pub avatar: Rect,
    pub text_x: f32,
    /// The buttons' centre line.
    pub cy: f32,
    /// The buttons' distance from the right edge.
    pub inset: f32,
    /// The second row's text space (two rows only; its right end is cut at the buttons).
    pub activity: Option<Rect>,
}

/// One row (Discord: avatar 32, buttons beside the text) or two (Rustcord: avatar 40 over the name and status,
/// the activity and the buttons under them).
pub(super) fn rows(rect: Rect, two: bool) -> Rows {
    if !two {
        let cy = rect.center().y;
        let avatar = Rect::from_min_size(pos2(rect.left() + 12.0, cy - 16.0), Vec2::splat(32.0));
        return Rows { avatar, text_x: avatar.right() + 8.0, cy, inset: 8.0, activity: None };
    }
    let second = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 8.0 - BTN), pos2(rect.right(), rect.bottom() - 8.0));
    let first_cy = (rect.top() + 8.0 + second.top() - 4.0) / 2.0;
    let avatar = Rect::from_min_size(pos2(rect.left() + 12.0, first_cy - 20.0), Vec2::splat(40.0));
    Rows { avatar, text_x: avatar.right() + 12.0, cy: second.center().y, inset: 12.0, activity: Some(second.shrink2(vec2(12.0, 0.0))) }
}

/// The dock over `chip`, risen to its place: `t` eases 0 -> 1 in 240 ms and back in 120 ms (it rises 12 px and
/// fades), and what is not yet reserved above the chip is clipped away. After the call the last look fades out.
pub(super) fn dock(ui: &mut egui::Ui, cx: &mut UiCx<'_>, chip: Rect, reveal: Rect) {
    let live = cx.state.voice.channel_id.is_some();
    let t = motion::anim(ui.ctx(), egui::Id::unique("rc_voice_dock"), live, 0.24, 0.12);
    if t <= 0.0 {
        return;
    }
    let rect = Rect::from_min_size(pos2(chip.left(), chip.top() - DOCK_GAP - DOCK_H + 12.0 * (1.0 - t)), vec2(chip.width(), DOCK_H));
    ui.scope(|ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(reveal));
        ui.multiply_opacity(t);
        draw(ui, cx, rect, live);
    });
}

fn draw(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, live: bool) {
    let c = cx.theme.colors.clone();
    glass::pane_at(ui.ctx(), ui.painter(), rect, 28, glass::Level::Float);
    let info = match (live, cx.state.voice.channel_id) {
        (true, Some(ch)) => {
            let (word, color, place) = voice_line(ui, cx, ch);
            let info = VoiceInfo { connected: cx.state.voice.connected, word, color, place };
            ui.ctx().data_mut(|d| d.insert_temp(voice_info_id(), info.clone()));
            info
        }
        _ => match ui.ctx().data(|d| d.get_temp::<VoiceInfo>(voice_info_id())) {
            Some(info) => info,
            None => return,
        },
    };
    let (text, base) = (c.text.to_color32(), user_panel_fill(&c));
    let tint = base.blend(text.gamma_multiply(0.06));
    // From the right, 4 px apart: hang up, screen, camera (the last two once connected).
    let at = |i: f32| Rect::from_min_size(pos2(rect.right() - 10.0 - (i + 1.0) * BTN - 4.0 * i, rect.center().y - BTN / 2.0), Vec2::splat(BTN));
    let (hang, screen, camera) = (at(0.0), at(1.0), at(2.0));
    let left = rect.left() + 20.0;
    let max_w = if info.connected { camera.left() } else { hang.left() } - 12.0 - left;
    let size = cx.theme.font.size - 2.0;
    let sharing = live && cx.state.voice.video.screen_share.is_some();
    let link_rect = Rect::from_min_max(pos2(left, rect.center().y), pos2(left + max_w, rect.center().y + size + 2.0));
    let link = ui.interact(link_rect, ui.make_persistent_id("voice_place"), if live { Sense::click() } else { Sense::hover() });
    let link_color = if live && link.hovered() { c.text } else { c.text_muted }.to_color32();
    let top_g = one_line(ui, info.word.as_str(), semibold(size), info.color, max_w - if sharing { 44.0 } else { 0.0 });
    let sub_g = one_line(ui, info.place.as_str(), FontId::proportional(size), link_color, max_w);
    let top = rect.center().y - (top_g.size().y + sub_g.size().y) / 2.0;
    let sub_y = top + top_g.size().y;
    if sharing {
        call::live_pill(ui.painter(), pos2(left + top_g.size().x + 6.0, top + top_g.size().y / 2.0), cx.theme.tokens().danger_fill);
    }
    ui.painter().galley(pos2(left, top), top_g, info.color);
    ui.painter().galley(pos2(left, sub_y), sub_g, link_color);
    let radius = CornerRadius::from(cx.theme.layout.corner_radius);
    if !live {
        // Fading out: the look it had, nothing to press.
        let icons = [(hang, Icon::Hangup, c.danger.to_color32()), (screen, Icon::Screen, text), (camera, Icon::Camera, text)];
        for (r, icon, color) in icons.into_iter().take(if info.connected { 3 } else { 1 }) {
            ui.painter().rect_filled(r, radius, tint);
            icons::paint(ui.painter(), icon, Rect::from_center_size(r.center(), Vec2::splat(20.0)), color, tint);
        }
        return;
    }
    link.widget_info(|| WidgetInfo::labeled(Role::Link, true, &info.place));
    if let Some(ch) = cx.state.voice.channel_id
        && link.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    {
        cx.state.select_channel(ch);
        cx.view.settings_open = false;
    }
    if info.connected {
        details::word(ui, cx, Rect::from_min_max(pos2(left, top), pos2(left + max_w, sub_y)));
    }
    let resp = ui.interact(hang, ui.make_persistent_id("voice_disconnect"), Sense::click());
    let bg = if resp.hovered() || resp.has_focus() { tint.blend(text.gamma_multiply(0.08)) } else { tint };
    ui.painter().rect_filled(hang, radius, bg);
    icons::paint(ui.painter(), Icon::Hangup, Rect::from_center_size(hang.center(), Vec2::splat(20.0)), c.danger.to_color32(), bg);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Disconnect"));
    if resp.on_hover_text("Disconnect").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.cmd.send(Command::LeaveVoice);
    }
    if !info.connected {
        return;
    }
    let (cam, share) = media_buttons(cx.state);
    let colors = (tint, text, c.danger.to_color32(), (Color32::TRANSPARENT, Color32::TRANSPARENT));
    if cam.show(ui, camera, 8.0, "voice_camera", colors).clicked() {
        call::toggle_camera(cx);
    }
    if share.show(ui, screen, 8.0, "voice_screen", colors).clicked() {
        call::toggle_share(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_row_is_todays_row() {
        let rect = Rect::from_min_size(pos2(100.0, 200.0), vec2(300.0, 56.0));
        let r = rows(rect, false);
        assert_eq!((r.avatar.left(), r.avatar.size(), r.cy, r.inset), (112.0, Vec2::splat(32.0), 228.0, 8.0));
        assert_eq!((r.text_x, r.avatar.center().y, rect.right() - r.inset - 32.0), (152.0, 228.0, 360.0));
        assert!(r.activity.is_none());
    }

    #[test]
    fn two_rows_put_the_buttons_under_the_name() {
        let rect = Rect::from_min_size(pos2(10.0, 600.0), vec2(377.0, chip_h(15.0)));
        let r = rows(rect, true);
        assert_eq!(r.cy, rect.bottom() - 8.0 - 18.0);
        assert_eq!((r.avatar.size(), r.avatar.left(), r.text_x), (Vec2::splat(40.0), 22.0, 74.0));
        assert_eq!(r.avatar.center().y, rect.top() + 8.0 + 24.0);
        let a = r.activity.unwrap();
        assert_eq!((a.left(), a.right(), a.center().y), (rect.left() + 12.0, rect.right() - 12.0, r.cy));
    }

    #[test]
    fn the_stack_follows_the_font_and_the_call() {
        assert_eq!(chip_h(15.0), 104.0);
        assert_eq!(chip_h(10.0), 104.0);
        assert_eq!(chip_h(20.0), 8.0 + 58.0 + 4.0 + 36.0 + 8.0);
        assert_eq!(stack_h(15.0, false), 104.0);
        assert_eq!(stack_h(15.0, true), 104.0 + 56.0 + 10.0);
    }
}
