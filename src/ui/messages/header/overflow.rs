//! The Rustcord design's header "More" menu: pins and threads leave the tool row and open from here.

use super::*;

/// The More button, its menu, and the Pins / Threads popouts, which anchor to the button and keep their keys.
pub(super) fn button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, pins_key: bool, threads: bool) {
    let ctx = ui.ctx().clone();
    let menu = egui::Id::unique("rc_header_more");
    let open = [menu, pins::popup_id(), crate::ui::threads::popup_id()].into_iter().any(|id| egui::Popup::is_id_open(&ctx, id));
    let resp = vector_button(ui, pal, Icon::More, "More", 32.0, open, pal.text);
    egui::Popup::menu(&resp).id(menu).align(egui::RectAlign::BOTTOM_END).gap(8.0).show(|ui| {
        menu_setup(ui);
        if menu_item(ui, "Pinned messages", MenuIcon::Icon(Icon::Pin), pal.text) {
            egui::Popup::open_id(&ctx, pins::popup_id());
        }
        if threads && menu_item(ui, "Threads", MenuIcon::Icon(Icon::Thread), pal.text) {
            egui::Popup::open_id(&ctx, crate::ui::threads::popup_id());
        }
    });
    pins::popout(ui, cx, pal, ch, &resp, pins_key);
    if threads {
        crate::ui::threads::popout_at(ui, cx, pal, ch, &resp, false);
    }
}
