//! Under an occupied voice channel's name: its status line (set in the call view) and, while
//! people are in it, how long it has been active (from the start time Discord sends). The timer
//! repaints once a second, only while its row is on screen.
//! Test hook `RUSTCORD_NAV_DEMO=voice-info` (with `voice-busy`): every voice channel gets a
//! status, the first one also a start time an hour back, and its first person streams with two
//! viewers (`RUSTCORD_POINTER` on that row shows the stream card) and an Activity ("Sky Racers")
//! with three people in it.

use super::*;
use crate::model::{GatewayEvent, VoiceInfoEvent};
use std::time::Duration;

/// Height of the status and timer rows at Default density (`theme::row_h` scales it with the Density setting).
const INFO_ROW_H: f32 = 20.0;

pub(super) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The wait to the next wall-clock second: every channel's timer asks for the same moment, so the
/// repaints merge into one a second however many are listed. The 30 ms slack keeps a wake that lands
/// just before the boundary from scheduling a 1 ms follow-up (two frames in a second).
fn to_next_second(now_ms: i64) -> Duration {
    Duration::from_millis((1000 - now_ms.rem_euclid(1000)) as u64 + 30)
}

/// The text of the timer row.
fn active_text(secs: u64) -> String {
    format!("Active {}", crate::model::clock(secs * 1000))
}

/// The status row, then the timer row, as far as there is something to say.
pub(super) fn rows(ui: &mut egui::Ui, cx: &mut UiCx<'_>, channel_id: Id) {
    demo(cx.state);
    let muted = cx.theme.colors.text_muted.to_color32();
    let font = FontId::proportional(cx.theme.font.size - 2.0);
    // My own connected channel with the permission: the row opens the status editor (also when empty).
    let can = cx.state.voice.channel_id == Some(channel_id) && crate::ui::call::status::can_set(cx.state, channel_id);
    let status = cx.state.voice_status(channel_id).map(str::to_owned);
    if status.is_some() || can {
        let row = info_row(ui);
        if in_view(ui, row) {
            let id = ui.make_persistent_id(("voice_status", channel_id));
            let resp = ui.interact(row, id, if can { Sense::click() } else { Sense::hover() });
            let color = if can && (resp.hovered() || resp.has_focus()) { cx.theme.colors.text.to_color32() } else { muted };
            let g = one_line(ui, status.as_deref().unwrap_or(crate::ui::call::status::SET_PROMPT), font.clone(), color, row.width() - 36.0 - ROW_INSET - 8.0);
            ui.painter().galley(pos2(row.left() + 36.0, row.center().y - g.size().y / 2.0), g, color);
            let label = status.as_ref().map_or_else(|| crate::ui::call::status::SET_PROMPT.to_owned(), |s| format!("Channel status: {s}"));
            resp.widget_info(|| WidgetInfo::labeled(if can { Role::Button } else { Role::Label }, true, &label));
            if can && resp.clicked() {
                let draft = status.clone().unwrap_or_default();
                ui.data_mut(|d| d.insert_temp(crate::ui::call::status::draft_id(channel_id), draft));
            }
            let resp = if can { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
            if can {
                crate::ui::call::status::editor(cx, channel_id, &resp);
            }
            if let Some(s) = status {
                resp.on_hover_text(s);
            }
        }
    }
    if let Some(secs) = cx.state.voice_active_secs(channel_id, now_ms()) {
        let row = info_row(ui);
        if in_view(ui, row) {
            let text = active_text(secs);
            let g = one_line(ui, text.as_str(), font.clone(), muted, row.width() - 36.0 - ROW_INSET - 8.0);
            ui.painter().galley(pos2(row.left() + 36.0, row.center().y - g.size().y / 2.0), g, muted);
            ui.interact(row, ui.make_persistent_id(("voice_active", channel_id)), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Channel {}", text.to_lowercase())));
            ui.ctx().request_repaint_after(to_next_second(now_ms()));
        }
    }
    // Running Activities, read-only: the app and how many are in it, the people on hover.
    let guild_id = cx.state.channels.get(&channel_id).and_then(|c| c.guild_id);
    for a in cx.state.voice_activities(channel_id) {
        let row = info_row(ui);
        if in_view(ui, row) {
            let label = crate::ui::call::activity::text(&crate::ui::call::activity::name(cx, a.app), a.users.len());
            let g = one_line(ui, label.as_str(), font.clone(), muted, row.width() - 36.0 - ROW_INSET - 8.0);
            ui.painter().galley(pos2(row.left() + 36.0, row.center().y - g.size().y / 2.0), g, muted);
            let tip = ui.interact(row, ui.make_persistent_id(("voice_activity", channel_id, a.app.0)), Sense::hover());
            tip.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Running Activity: {label}")));
            tip.on_hover_text(format!("In it: {}", crate::ui::call::activity::who(cx, guild_id, &a)));
        }
    }
}

/// Thumbnail card of a streamer's stream. Shown by egui once the pointer has rested on the row
/// (its tooltip delay); the fetch is asked for here, once per stream per minute.
pub(super) fn stream_card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, key: String, name: &str) {
    if cx.state.want_stream_preview(&key, std::time::Instant::now()) {
        cx.cmd.send(crate::backend::Command::LoadStreamPreview { stream_key: key.clone() });
    }
    let (w, h) = (240.0, 135.0);
    ui.set_max_width(w);
    ui.label(egui::RichText::new(format!("{name} is live")).strong());
    let (url, failed) = cx.state.stream_preview(&key);
    match url.map(str::to_owned) {
        Some(url) => {
            crate::ui::images::fit_image(ui, cx.images, &url, vec2(w, h), None, false);
        }
        None => {
            let text = if failed { "No preview available" } else { "Loading the preview…" };
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            ui.painter().rect_filled(r, 6, cx.theme.colors.sidebar.to_color32());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(cx.theme.font.size - 1.0), cx.theme.colors.text_muted.to_color32());
        }
    }
    if let Some(info) = cx.state.stream_info(&key) {
        let watching = if info.viewers.is_empty() { String::new() } else { format!("{} watching", info.viewers.len()) };
        let line = [watching.as_str(), if info.paused { "Paused" } else { "" }].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        if !line.is_empty() {
            ui.label(egui::RichText::new(line).weak());
        }
    }
}

fn info_row(ui: &mut egui::Ui) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(INFO_ROW_H)), Sense::hover()).0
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
            // Its first person runs an Activity with two others in it.
            if i == 0 && state.voice_states.get(&id).is_some_and(|m| m.len() > 2) {
                let mut users: Vec<Id> = state.voice_states[&id].keys().copied().collect();
                users.sort();
                let ev = VoiceInfoEvent::Activity { channel_id: id, app: Id(77), instance: "demo".into(), users: users[..3].to_vec() };
                state.apply_gateway(GatewayEvent::VoiceInfo(ev), None);
                state.rpc.apply(crate::rpc::RpcEvent::AppName(Id(77), Some("Sky Racers".into())));
            }
            // The first channel: its first person streams; everyone has viewers (the second one's
            // stream is paused), for the call view's tiles too.
            let mut users: Vec<Id> = state.voice_states.get(&id).map(|m| m.keys().copied().collect()).unwrap_or_default();
            users.sort();
            if i == 0 && users.len() > 2 {
                let guild_id = state.channels.get(&id).and_then(|c| c.guild_id);
                if let Some(v) = state.voice_states.get_mut(&id).and_then(|m| m.get_mut(&users[0])) {
                    v.self_stream = true;
                }
                for (n, &user) in users.iter().enumerate() {
                    let key = crate::voice::video::stream::stream_key(guild_id, id, user);
                    let viewers = users.iter().copied().filter(|u| *u != user).take(if n == 1 { 5 } else { 2 }).collect();
                    state.apply_gateway(GatewayEvent::VoiceInfo(VoiceInfoEvent::Stream { key, viewers, paused: n == 1 }), None);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_timer_row_reads_active_and_the_clock() {
        assert_eq!(super::to_next_second(5_250), std::time::Duration::from_millis(780));
        assert_eq!(super::to_next_second(5_000), std::time::Duration::from_millis(1030));
        assert_eq!(super::active_text(65), "Active 1:05");
        assert_eq!(super::active_text(3725), "Active 1:02:05");
    }
}
