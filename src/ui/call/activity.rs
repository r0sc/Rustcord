//! A running Activity in a voice channel or call, read-only: the call view's header names the app
//! and how many are in it (the people on hover), and the channel list says the same under an
//! occupied voice channel. It comes from EMBEDDED_ACTIVITY_UPDATE(_V2) and CALL_CREATE only (the
//! wire form is unconfirmed, see `gateway/normalize/voice_info.rs`). Joining one needs the official
//! app: the chip says so and has no button.

use super::*;
use crate::state::calls::info::ActivityInfo;

/// The app's name; asked for once (a public lookup, like a game's name), "An Activity" until it is known.
pub(in crate::ui) fn name(cx: &mut UiCx<'_>, app: Id) -> String {
    if cx.state.rpc.name(app).is_none() && cx.state.rpc.ask_name(app) {
        cx.cmd.send(Command::Activity(crate::activity::ActivityCommand::FetchAppName(app)));
    }
    cx.state.rpc.name(app).map_or_else(|| "An Activity".to_owned(), str::to_owned)
}

/// "Sky Racers · 3 in it".
pub(in crate::ui) fn text(name: &str, people: usize) -> String {
    format!("{name} · {people} in it")
}

/// Who is in it, for the tooltip: the names, "Unknown user" for one nobody has told us about.
pub(in crate::ui) fn who(cx: &UiCx<'_>, guild_id: Option<Id>, a: &ActivityInfo) -> String {
    let names: Vec<String> = a.users.iter().map(|id| cx.state.users.get(id).map_or_else(|| "Unknown user".to_owned(), |u| cx.state.member_display_name(guild_id, u, None))).collect();
    names.join(", ")
}

/// The header chip (right of the status chip) for the channel's first Activity, "+n" when there are
/// more. Returns the right edge, or `x` when nothing runs.
pub(super) fn chip(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, x: f32, cy: f32, max_right: f32) -> f32 {
    let list = cx.state.voice_activities(ch).to_vec();
    let Some(first) = list.first() else { return x };
    if max_right - x < 80.0 {
        return x;
    }
    let more = if list.len() > 1 { format!(" +{}", list.len() - 1) } else { String::new() };
    let label = format!("{}{more}", text(&name(cx, first.app), first.users.len()));
    let g = one_line(ui, label.as_str(), FontId::proportional(cx.theme.font.size - 1.0), FG_MUTED, max_right - x - 24.0);
    let rect = Rect::from_min_size(pos2(x, cy - 14.0), vec2(g.size().x + 24.0, 28.0));
    ui.painter().rect_stroke(rect, 8, Stroke::new(1.0, BUTTON), StrokeKind::Inside);
    ui.painter().galley(pos2(rect.left() + 12.0, cy - g.size().y / 2.0), g, FG_MUTED);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let people = who(cx, guild_id, first);
    let resp = ui.interact(rect, ui.make_persistent_id(("call_activity", ch)), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Running Activity: {label}")));
    resp.on_hover_text(format!("In it: {people}\nJoin it in the official Discord app."));
    rect.right() + 8.0
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_chip_says_the_app_and_the_count() {
        assert_eq!(super::text("Sky Racers", 3), "Sky Racers · 3 in it");
    }
}
