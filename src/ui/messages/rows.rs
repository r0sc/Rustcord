//! Extra lines and cards of a message row: who ran an app's command, how a call went, a
//! thread's card, folded blocked messages. Pure wording and decisions stay testable here; the
//! row code in `messages.rs` only calls in.

use super::*;

/// The line above an app's reply: "<avatar> Ann used /roll". Nothing when the message answers a
/// reply instead (`reply_line` shows that) or carries no command.
pub(super) fn command_line(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let Some((user, command)) = msg.command().filter(|_| !is_reply(msg)) else { return };
    let pal = lc.pal;
    let member = lc.guild_id.and_then(|g| cx.state.find_member(g, user.id).cloned());
    let name = cx.state.member_display_name(lc.guild_id, user, member.as_ref());
    let line = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.set_row_height(18.0);
        let (r, _) = ui.allocate_exact_size(vec2(lc.gutter() - 6.0, 18.0), Sense::hover());
        if !lc.compact {
            let (x, y) = (r.left() + AVATAR / 2.0, r.center().y);
            let points = vec![pos2(x, r.bottom() + 4.0), pos2(x, y + 6.0), pos2(x + 6.0, y), pos2(r.right() - 2.0, y)];
            ui.painter().add(Shape::line(points, Stroke::new(2.0, pal.muted.gamma_multiply(0.35))));
            let url = images::user_avatar_url(lc.guild_id, user, member.as_ref(), 32, false);
            images::avatar(ui, cx.images, &url, 16.0, false, Some((user.id, &name)));
        }
        let color = name_color(cx, lc.guild_id, user.id, member.as_ref(), row_bg(cx, &pal, msg)).unwrap_or(pal.text);
        ui.add(Label::new(RichText::new(name).size(pal.meta()).family(bold_family()).color(color)).selectable(false));
        ui.add(Label::new(RichText::new("used").size(pal.meta()).color(pal.muted)).selectable(false));
        ui.add(Label::new(RichText::new(command_text(command, msg.kind)).size(pal.meta()).family(bold_family()).color(if command.is_some() { pal.link } else { pal.muted })).truncate().selectable(false));
    });
    let resp = ui.interact(line.response.rect, ui.make_persistent_id(("rc_command_line", msg.id.0)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if resp.on_hover_text("View profile").clicked() {
        cx.view.open_profile(user.id, lc.guild_id, line.response.rect.left_bottom() + vec2(16.0, 4.0));
    }
}

/// "/roll" for a slash command, "Translate Message" for a context command; "a command" when the payload names none.
pub(super) fn command_text(name: Option<&str>, kind: u8) -> String {
    name.map_or_else(|| "a command".to_owned(), |n| if kind == 20 { format!("/{n}") } else { n.to_owned() })
}

/// How a call message reads for `me`: the line (author as `AUTHOR_MARK`) and whether it was a
/// call I missed. A call still going says only that it started; the Join button lives in the
/// call panel, not in this line.
pub(super) fn call_text(msg: &Message, me: Option<Id>) -> (String, bool) {
    let a = AUTHOR_MARK;
    let Some(call) = &msg.call else { return (format!("{a} started a call."), false) };
    let Some(ended) = &call.ended_timestamp else { return (format!("{a} started a call."), false) };
    let took_part = me.is_some_and(|m| msg.author.id == m || call.participants.contains(&m));
    let lasted = call_length(&msg.timestamp, ended).map(|d| format!(" that lasted {d}")).unwrap_or_default();
    if took_part {
        (format!("{a} started a call{lasted}."), false)
    } else {
        (format!("You missed a call from {a}{lasted}."), true)
    }
}

/// "a few seconds", "5 minutes", "an hour", "3 hours", "2 days" between two ISO-8601 times.
pub(super) fn call_length(start: &str, end: &str) -> Option<String> {
    let secs = chrono::DateTime::parse_from_rfc3339(end).ok()?.signed_duration_since(chrono::DateTime::parse_from_rfc3339(start).ok()?).num_seconds();
    let (n, unit) = match secs {
        i64::MIN..=59 => return Some("a few seconds".into()),
        60..=3599 => (secs / 60, "minute"),
        3600..=86399 => (secs / 3600, "hour"),
        _ => (secs / 86400, "day"),
    };
    Some(match (n, unit) {
        (1, "hour") => "an hour".into(),
        (1, u) => format!("1 {u}"),
        (n, u) => format!("{n} {u}s"),
    })
}

/// `RUSTCORD_MSG_DEMO` rows of this lane (`command`, `call`, `thread`): synthetic messages at the end of the open
/// channel, parsed from wire-shaped JSON like the gateway's. Local state only.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
    let mut rows: Vec<serde_json::Value> = Vec::new();
    if demo("command") {
        let ann = serde_json::json!({"id": "1565443437363200003", "username": "bobby", "global_name": "Bob"});
        rows.push(serde_json::json!({"type": 20, "content": "You rolled a 17.", "interaction": {"id": "1", "type": 2, "name": "roll", "user": ann}}));
        rows.push(serde_json::json!({"type": 20, "content": "Pong! 38 ms", "interaction_metadata": {"id": "2", "type": 2, "user": ann}}));
    }
    if demo("call") {
        let me = cx.state.me.as_ref().map(|u| u.id.0.to_string()).unwrap_or_default();
        let t = |s: &str| format!("2026-11-10T15:{s}.000000+00:00");
        // The demo timestamp is the newest message's; ends are relative to it through `call_length`.
        let base = cx.state.messages.get(&ch).and_then(|c| c.msgs.last()).map(|m| m.timestamp.clone()).unwrap_or_default();
        let after = |mins: i64| chrono::DateTime::parse_from_rfc3339(&base).map(|d| (d + chrono::Duration::minutes(mins)).to_rfc3339()).unwrap_or_else(|_| t("00:00"));
        rows.push(serde_json::json!({"type": 3, "content": "", "call": {"participants": [me], "ended_timestamp": after(12)}}));
        rows.push(serde_json::json!({"type": 3, "content": "", "call": {"participants": ["1565443437363200002"], "ended_timestamp": after(1)}}));
        rows.push(serde_json::json!({"type": 3, "content": "", "call": {"participants": ["1565443437363200002"], "ended_timestamp": null}}));
    }
    if demo("thread") {
        // Two starters: one thread with traffic (the card carries it), one still empty.
        let ch_id = ch.0;
        let base = cx.state.messages.get(&ch).and_then(|c| c.msgs.last()).map_or(0, |m| m.id.0);
        let (a, b) = (base + (1 << 22), base + (2 << 22));
        rows.push(serde_json::json!({"content": "Who wants to plan the next meetup?", "thread": {"id": a.to_string(), "type": 11, "name": "Meetup plans", "parent_id": ch_id.to_string(), "message_count": 12, "last_message_id": (base + (1 << 22)).to_string()}}));
        rows.push(serde_json::json!({"content": "Release checklist, add what is missing", "thread": {"id": b.to_string(), "type": 11, "name": "Checklist", "parent_id": ch_id.to_string(), "message_count": 0}}));
    }
    push_demo(cx, ch, rows);
}

/// Appends `rows` (message JSON without id, channel or time) after the newest message, by the
/// first cached user that is not me unless the row names an `author`.
fn push_demo(cx: &mut UiCx<'_>, ch: Id, rows: Vec<serde_json::Value>) {
    let author = super::super::forward::demo_author(cx.state);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let Some(list) = cx.state.messages.get_mut(&ch) else { return };
    let Some(newest) = list.msgs.last().map(|m| (m.id, m.timestamp.clone())) else { return };
    for (i, mut row) in rows.into_iter().enumerate() {
        let Some(o) = row.as_object_mut() else { continue };
        o.insert("id".into(), (newest.0.0 + ((i as u64 + 1) << 22)).to_string().into());
        o.insert("channel_id".into(), ch.0.to_string().into());
        o.insert("timestamp".into(), newest.1.clone().into());
        if let Some(g) = guild_id {
            o.insert("guild_id".into(), g.0.to_string().into());
        }
        if !o.contains_key("author") {
            o.insert("author".into(), serde_json::to_value(&author).unwrap_or_default());
        }
        if let Ok(m) = serde_json::from_value::<Message>(row) {
            list.msgs.push(m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_wording() {
        assert_eq!(command_text(Some("roll"), 20), "/roll");
        assert_eq!(command_text(Some("Translate Message"), 23), "Translate Message", "a context command has no slash");
        assert_eq!(command_text(None, 20), "a command");
    }

    #[test]
    fn call_lengths_and_missed_calls() {
        let (t0, at) = ("2026-01-01T00:00:00+00:00", |s: &str| format!("2026-01-01T{s}+00:00"));
        assert_eq!(call_length(t0, &at("00:00:20")).as_deref(), Some("a few seconds"));
        assert_eq!(call_length(t0, &at("00:01:05")).as_deref(), Some("1 minute"));
        assert_eq!(call_length(t0, &at("00:12:00")).as_deref(), Some("12 minutes"));
        assert_eq!(call_length(t0, &at("01:30:00")).as_deref(), Some("an hour"));
        assert_eq!(call_length(t0, &at("05:00:00")).as_deref(), Some("5 hours"));
        assert_eq!(call_length(t0, "nonsense"), None);
        let msg = |participants: Vec<u64>, end: Option<&str>, author: u64| Message {
            author: User { id: Id(author), ..Default::default() },
            timestamp: t0.into(),
            kind: 3,
            call: Some(crate::model::MessageCall { participants: participants.into_iter().map(Id).collect(), ended_timestamp: end.map(str::to_owned) }),
            ..Default::default()
        };
        let me = Some(Id(1));
        let end = at("00:03:00");
        assert_eq!(call_text(&msg(vec![2], Some(&end), 2), me), (format!("You missed a call from {AUTHOR_MARK} that lasted 3 minutes."), true));
        assert!(!call_text(&msg(vec![1, 2], Some(&end), 2), me).1);
        assert!(!call_text(&msg(vec![2], Some(&end), 1), me).1);
        assert_eq!(call_text(&msg(vec![2], None, 2), me), (format!("{AUTHOR_MARK} started a call."), false));
        assert!(!call_text(&Message { kind: 3, ..Default::default() }, me).1);
    }
}
