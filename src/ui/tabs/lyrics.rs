//! SpotifyControls' lyrics tab, after the channel tabs while the lyrics are open (in front or
//! behind the chat). Not draggable: it always ends the row.

use super::super::messages::{MenuIcon, Pal, focus_ring, menu_item, menu_setup};
use super::super::{UiCx, motion};
use super::{paint_tab, spotify_lyrics, x_of};
use crate::ui::icons::Icon;
use egui::{Rect, Sense};

/// The tab at `rect` (`front`: the lyrics show). A click brings them to the front; its X, a
/// middle-click, Delete or its menu closes it.
pub(super) fn tab(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, rect: Rect, front: bool) {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(rect, ui.make_persistent_id("rc_tab_lyrics"), Sense::click());
    let hot = ui.rect_contains_pointer(rect);
    let (x_rect, show_x) = (x_of(rect), hot || front);
    let x_resp = show_x.then(|| ui.interact(x_rect, ui.make_persistent_id("rc_tab_lyrics_x"), Sense::CLICK));
    let x_hot = x_resp.as_ref().is_some_and(|r| r.hovered());
    // It fades in and grows as it opens, like a channel tab.
    let grown = motion::anim(&ctx, spotify_lyrics::grow_id(), true, motion::FAST, 0.0);
    ui.with_visual_transform(motion::about(rect.center(), egui::lerp(motion::GROW..=1.0, grown)), |ui| {
        ui.multiply_opacity(grown);
        paint_tab(ui, cx, pal, None, rect, front, hot, x_hot, show_x, x_rect);
    });
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, front, "Lyrics"));
    let mut close = x_resp.is_some_and(|r| r.clicked()) || resp.middle_clicked() || resp.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Delete));
    if resp.clicked() && !close {
        spotify_lyrics::front(&ctx, cx);
    }
    resp.context_menu(|ui| {
        menu_setup(ui);
        close |= menu_item(ui, "Close tab", MenuIcon::Icon(Icon::Close), pal.text);
    });
    if close {
        spotify_lyrics::close(&ctx);
    }
}
