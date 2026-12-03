//! My hang status in the call view's header (extra-023): a chip right of the other chips that opens a
//! small picker (the ready-made statuses, my own words, Clear). Only my own click sends it
//! (`activity::hang`); only shown while I am connected.

use super::*;
use crate::activity::hang::{self, Hang, Preset};
use crate::backend::ChatCommand;
use crate::model::UserStatus;

/// The header's chips (channel status, Activity, hang status), left to right.
pub(super) fn chips(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, x: f32, cy: f32, max_right: f32) {
    let x = status::chip(ui, cx, ch, x, cy, max_right);
    let x = activity::chip(ui, cx, ch, x, cy, max_right);
    chip(ui, cx, x, cy, max_right);
}

fn chip(ui: &mut egui::Ui, cx: &mut UiCx<'_>, x: f32, cy: f32, max_right: f32) {
    let Some(my_status) = cx.state.chat.my_status else { return };
    if !cx.state.voice.connected || max_right - x < 56.0 {
        return;
    }
    let mine = hang::current();
    let text = mine.as_ref().map_or("Set a hang status", |h| h.text.as_str());
    let color = if mine.is_some() { FG } else { FG_MUTED };
    let g = one_line(ui, text, FontId::proportional(cx.theme.font.size - 1.0), color, max_right - x - 24.0);
    let rect = Rect::from_min_size(pos2(x, cy - 14.0), vec2(g.size().x + 24.0, 28.0));
    let resp = ui.interact(rect, ui.make_persistent_id("call_hang"), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 8, BUTTON);
    }
    ui.painter().galley(pos2(rect.left() + 12.0, cy - g.size().y / 2.0), g, color);
    let label = match &mine {
        Some(h) => format!("Hang status: {}", h.text),
        None => "Set a hang status".to_owned(),
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let id = ui.make_persistent_id("call_hang_draft");
    if resp.clicked() {
        let draft = mine.as_ref().filter(|h| h.preset.is_none()).map(|h| h.text.clone()).unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(id, draft));
    }
    let resp = resp.on_hover_text("Tell others in the call what you are up to").on_hover_cursor(CursorIcon::PointingHand);
    if let Some(pick) = picker(&resp, id, mine.as_ref()) {
        apply(cx, my_status, pick);
    }
}

/// A pick of the picker goes out (my own click is what sends it).
pub(super) fn apply(cx: &mut UiCx<'_>, my_status: UserStatus, pick: Option<Hang>) {
    match pick {
        Some(h) => hang::set(h),
        None => {
            hang::clear();
        }
    }
    cx.cmd.send(Command::Chat(ChatCommand::SetStatus { status: my_status, afk: false }));
}

/// The popup: Some(Some(h)) a pick, Some(None) Clear, None nothing yet.
fn picker(anchor: &egui::Response, draft_id: egui::Id, mine: Option<&Hang>) -> Option<Option<Hang>> {
    let mut sent = None;
    egui::Popup::menu(anchor).align(egui::RectAlign::BOTTOM_START).gap(4.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        messages::menu_setup(ui);
        sent = picker_body(ui, draft_id, mine);
    });
    sent
}

/// The picker's content: also the ⋯ menu's "Hang status" submenu (the chip hides in a crowded header).
pub(super) fn picker_body(ui: &mut egui::Ui, draft_id: egui::Id, mine: Option<&Hang>) -> Option<Option<Hang>> {
    let mut sent = None;
    {
        ui.set_width(260.0);
        ui.label(egui::RichText::new("Hang status").strong());
        for p in Preset::ALL {
            let on = mine.is_some_and(|h| h.preset == Some(p));
            if ui.selectable_label(on, p.label()).clicked() {
                sent = Some(Some(Hang::preset(p)));
                ui.close();
            }
        }
        ui.separator();
        let mut draft: String = ui.data(|d| d.get_temp(draft_id)).unwrap_or_default();
        let r = ui.add(egui::TextEdit::singleline(&mut draft).hint_text("Or your own words").char_limit(hang::MAX_CHARS).desired_width(f32::INFINITY));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            let save = ui.add_enabled(Hang::custom(&draft).is_some(), egui::Button::new("Save")).clicked() || enter;
            if save && let Some(h) = Hang::custom(&draft) {
                sent = Some(Some(h));
                ui.close();
            }
            if ui.add_enabled(mine.is_some(), egui::Button::new("Clear")).clicked() {
                sent = Some(None);
                ui.close();
            }
        });
        ui.data_mut(|d| d.insert_temp(draft_id, draft));
    }
    sent
}
