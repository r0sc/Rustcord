//! Under an occupied voice channel's name: its status line (set in the call view) and, while
//! people are in it, how long it has been active (from the start time Discord sends). The timer
//! repaints once a second, only while its row is on screen.
//! Test hook `RUSTCORD_NAV_DEMO=voice-info` (with `voice-busy`): every voice channel gets a
//! status, the first one also a start time an hour back.

use super::*;
use crate::model::{GatewayEvent, VoiceInfoEvent};
use crate::state::calls::info::clock;
use std::time::Duration;

/// Height of the status and timer rows.
const INFO_ROW_H: f32 = 20.0;

pub(super) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The text of the timer row.
fn active_text(secs: u64) -> String {
    format!("Active {}", clock(secs))
}

/// The status row, then the timer row, as far as there is something to say.
pub(super) fn rows(ui: &mut egui::Ui, cx: &mut UiCx<'_>, channel_id: Id) {
    demo(cx.state);
    let muted = cx.theme.colors.text_muted.to_color32();
    let font = FontId::proportional(cx.theme.font.size - 2.0);
    if let Some(status) = cx.state.voice_status(channel_id).map(str::to_owned) {
        let row = info_row(ui);
        if in_view(ui, row) {
            let g = one_line(ui, status.as_str(), font.clone(), muted, row.width() - 36.0 - ROW_INSET - 8.0);
            ui.painter().galley(pos2(row.left() + 36.0, row.center().y - g.size().y / 2.0), g.clone(), muted);
            let tip = ui.interact(row, ui.make_persistent_id(("voice_status", channel_id)), Sense::hover());
            tip.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Channel status: {status}")));
            tip.on_hover_text(status);
        }
    }
    if let Some(secs) = cx.state.voice_active_secs(channel_id, now_ms()) {
        let row = info_row(ui);
        if in_view(ui, row) {
            let text = active_text(secs);
            let g = one_line(ui, text.as_str(), font, muted, row.width() - 36.0 - ROW_INSET - 8.0);
            ui.painter().galley(pos2(row.left() + 36.0, row.center().y - g.size().y / 2.0), g, muted);
            ui.interact(row, ui.make_persistent_id(("voice_active", channel_id)), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Channel {}", text.to_lowercase())));
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
    }
}

fn info_row(ui: &mut egui::Ui) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), INFO_ROW_H), Sense::hover()).0
}

fn demo(state: &mut AppState) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !nav_demo("voice-info") || state.voice_states.is_empty() {
        return;
    }
    ONCE.call_once(|| {
        let mut ids: Vec<Id> = state.voice_states.keys().copied().collect();
        ids.sort();
        for (i, id) in ids.into_iter().enumerate() {
            let start = (i == 0).then(|| now_ms() - 3_725_000);
            let status = Some(Some(if i == 0 { "Movie night: the second half 🍿".to_owned() } else { "Quiet study hour".to_owned() }));
            let ev = VoiceInfoEvent::Channel { id, status, start: start.map(Some) };
            state.apply_gateway(GatewayEvent::VoiceInfo(ev), None);
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_timer_row_reads_active_and_the_clock() {
        assert_eq!(super::active_text(65), "Active 1:05");
        assert_eq!(super::active_text(3725), "Active 1:02:05");
    }
}
