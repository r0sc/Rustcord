//! The channel status in the call view's header: the line under the channel's name in the list.
//! Whoever has Set Voice Channel Status sees a chip ("Set a channel status", or the status itself) that
//! opens a small editor; Save sends one request, Clear sends none-text. Others see the text only.

use super::*;
use crate::model::perm;

/// What the chip and the channel list's status row say when nothing is set (the same words in both).
pub(crate) const SET_PROMPT: &str = "Set a channel status";

/// Discord's longest status.
pub(super) const MAX_CHARS: usize = 500;

/// Whether I may set the status of this voice channel from the call (connected, server voice
/// channel, Set Voice Channel Status).
pub(in crate::ui) fn can_set(state: &AppState, ch: Id) -> bool {
    state.channels.get(&ch).is_some_and(|c| c.kind == crate::model::channel_type::GUILD_VOICE && c.guild_id.is_some())
        && state.voice.connected
        && state.channel_permissions(ch) & perm::SET_VOICE_CHANNEL_STATUS != 0
}

/// What a Save sends: the trimmed text cut to `MAX_CHARS`; None (clear) for blank.
pub(super) fn to_send(draft: &str) -> Option<String> {
    Some(draft.trim().chars().take(MAX_CHARS).collect::<String>()).filter(|s| !s.is_empty())
}

pub(in crate::ui) fn draft_id(ch: Id) -> egui::Id {
    egui::Id::unique(("rc_voice_status_draft", ch))
}

/// The chip right of the header's name, from `x` up to `max_right`; returns where the next chip starts.
pub(super) fn chip(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, x: f32, cy: f32, max_right: f32) -> f32 {
    let status = cx.state.voice_status(ch).map(str::to_owned);
    let can = can_set(cx.state, ch);
    if status.is_none() && !can || max_right - x < 80.0 {
        return x;
    }
    let text = status.clone().unwrap_or_else(|| SET_PROMPT.to_owned());
    let color = if status.is_some() { FG } else { FG_MUTED };
    let g = one_line(ui, text.as_str(), FontId::proportional(cx.theme.font.size - 1.0), color, max_right - x - 24.0);
    let rect = Rect::from_min_size(pos2(x, cy - 14.0), vec2(g.size().x + 24.0, 28.0));
    let resp = ui.interact(rect, ui.make_persistent_id(("call_status", ch)), if can { Sense::click() } else { Sense::hover() });
    let hot = can && (resp.hovered() || resp.has_focus());
    if hot {
        ui.painter().rect_filled(rect, 8, BUTTON);
    }
    ui.painter().galley(pos2(rect.left() + 12.0, cy - g.size().y / 2.0), g, color);
    let label = match &status {
        Some(s) => format!("Channel status: {s}"),
        None => SET_PROMPT.to_owned(),
    };
    resp.widget_info(|| WidgetInfo::labeled(if can { Role::Button } else { Role::Label }, true, &label));
    if resp.clicked() {
        let draft = status.clone().unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(draft_id(ch), draft));
    }
    let resp = match (can, status.is_some()) {
        (true, true) => resp.on_hover_text(status_tip(&text)).on_hover_cursor(CursorIcon::PointingHand),
        (true, false) => resp.on_hover_cursor(CursorIcon::PointingHand),
        _ => resp.on_hover_text(text),
    };
    if can {
        editor(cx, ch, &resp);
    }
    rect.right() + 8.0
}

/// A long status keeps its full text for the tooltip.
fn status_tip(text: &str) -> String {
    format!("{text}\nClick to change the channel status")
}

pub(in crate::ui) fn editor(cx: &mut UiCx<'_>, ch: Id, anchor: &egui::Response) {
    let mut sent = None;
    egui::Popup::menu(anchor).align(egui::RectAlign::BOTTOM_START).gap(4.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        messages::menu_setup(ui);
        ui.set_width(320.0);
        let mut draft: String = ui.data(|d| d.get_temp(draft_id(ch))).unwrap_or_default();
        ui.label(egui::RichText::new("Channel status").strong());
        let edit = egui::TextEdit::singleline(&mut draft).hint_text("What's happening in this channel?").char_limit(MAX_CHARS).desired_width(f32::INFINITY);
        let r = ui.add(edit);
        r.request_focus();
        let left = MAX_CHARS - draft.chars().count();
        ui.label(egui::RichText::new(format!("{left} characters left")).small().weak());
        ui.horizontal(|ui| {
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Save").clicked() || enter {
                sent = Some(to_send(&draft));
                ui.close();
            }
            if ui.button("Clear").clicked() {
                sent = Some(None);
                ui.close();
            }
        });
        ui.data_mut(|d| d.insert_temp(draft_id(ch), draft));
    });
    if let Some(status) = sent {
        cx.cmd.send(Command::SetVoiceStatus { channel_id: ch, status });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_status_clears_and_a_long_one_is_cut() {
        assert_eq!(to_send("  \n "), None);
        assert_eq!(to_send(" Movie night "), Some("Movie night".into()));
        assert_eq!(to_send(&"é".repeat(600)).unwrap().chars().count(), MAX_CHARS);
    }
}
