//! The title bar's "Jump to…" pill of the Rustcord design: it opens the quick switcher (servers, channels, people,
//! settings); message search stays in the chat header. Narrow windows get a loupe button instead.

use super::*;
use crate::ui::MEMBER_LIST_MIN_WINDOW_W;
use crate::ui::user_settings::{Bind, shortcut};

const PILL_W: f32 = 220.0;
const BUTTON: f32 = 28.0;

/// The room the pill takes left of the inbox button (its width and the 8 px gap before it); 0 in the Discord design.
pub(in crate::ui) fn jump_w(ctx: &egui::Context) -> f32 {
    jump_w_for(crate::theme::is_rustcord(), ctx.content_rect().width())
}

fn jump_w_for(rustcord: bool, window_w: f32) -> f32 {
    match (rustcord, window_w >= MEMBER_LIST_MIN_WINDOW_W) {
        (false, _) => 0.0,
        (true, true) => PILL_W + 8.0,
        (true, false) => BUTTON + 8.0,
    }
}

/// The pill (or loupe) in the title bar row `rect`, right-aligned left of the inbox slot. Rustcord design only.
pub(super) fn pill(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, pal: &Pal) {
    if !crate::theme::is_rustcord() {
        return;
    }
    let ctx = ui.ctx().clone();
    let wide = jump_w(&ctx) > BUTTON + 8.0;
    let (w, h) = if wide { (PILL_W, 24.0) } else { (BUTTON, BUTTON) };
    let right = rect.right() - 8.0 - 28.0 - 8.0;
    let r = Rect::from_min_max(pos2(right - w, rect.center().y - h / 2.0), pos2(right, rect.center().y + h / 2.0));
    // Registered after chrome's window drag, inside the content rect, like the inbox button: it clicks instead of dragging.
    let resp = ui.interact(r, ui.make_persistent_id("rc_title_jump"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Jump to"));
    let key = shortcut(cx.settings, Bind::QuickSwitcher).map(|k| ctx.format_shortcut(&k));
    let hot = super::super::motion::anim(&ctx, resp.id.with("hot"), resp.hovered(), 0.12, 0.06);
    let (muted, text) = (cx.theme.colors.text_muted.to_color32(), cx.theme.colors.text.to_color32());
    let p = ui.painter();
    let glass = if wide { Color32::from_black_alpha(66) } else { Color32::TRANSPARENT };
    p.rect_filled(r, 8, glass.blend(pal.tk.hover.gamma_multiply(hot)));
    if wide {
        p.rect_stroke(r, 8, Stroke::new(1.0, Color32::from_white_alpha(20)), egui::StrokeKind::Inside);
        icons::paint(p, Icon::Search, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)), muted, Color32::TRANSPARENT);
        p.text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, "Jump to…", FontId::proportional(13.0), muted);
        if let Some(key) = &key {
            let g = p.layout_no_wrap(key.clone(), FontId::proportional(11.0), muted);
            let chip = Rect::from_min_max(pos2(r.right() - 4.0 - g.size().x - 12.0, r.center().y - 9.0), pos2(r.right() - 4.0, r.center().y + 9.0));
            p.rect_filled(chip, 5, Color32::from_white_alpha(18));
            p.galley(chip.center() - g.size() / 2.0, g, muted);
        }
    } else {
        let ink = if resp.hovered() || resp.has_focus() { text } else { muted };
        icons::paint(p, Icon::Search, Rect::from_center_size(r.center(), Vec2::splat(20.0)), ink, Color32::TRANSPARENT);
    }
    if resp.has_focus() {
        super::super::messages::focus_ring(ui, pal, r, 8.0);
    }
    let resp = if wide { resp } else { resp.on_hover_text(key.map_or_else(|| "Jump to…".to_owned(), |k| format!("Jump to… ({k})"))) };
    if resp.clicked() {
        super::super::switcher::open(cx.view, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pill_takes_room_only_in_the_rustcord_design() {
        assert_eq!(jump_w_for(false, 1280.0), 0.0);
        assert_eq!(jump_w_for(false, 800.0), 0.0);
        assert_eq!(jump_w_for(true, 1280.0), 228.0);
        assert_eq!(jump_w_for(true, 900.0), 36.0, "a loupe button in narrow windows");
    }
}
