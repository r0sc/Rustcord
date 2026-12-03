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

/// `flags` bits of a message that moved between servers (an announcement channel's followers).
const IS_CROSSPOST: u64 = 1 << 1;
const SOURCE_MESSAGE_DELETED: u64 = 1 << 3;

/// The tag after an author's name and whether it carries a check: "Server" for a crossposted
/// announcement (its author is the source server's webhook), "APP" for an app (checked when verified).
pub(super) fn author_chip(msg: &Message) -> Option<(&'static str, bool)> {
    if msg.flags & IS_CROSSPOST != 0 { Some(("Server", false)) } else { super::chip::app_chip(&msg.author) }
}

/// A crosspost whose source message was deleted; it starts its own group, under that note.
pub(super) fn source_gone(msg: &Message) -> bool {
    msg.flags & (IS_CROSSPOST | SOURCE_MESSAGE_DELETED) == IS_CROSSPOST | SOURCE_MESSAGE_DELETED
}

/// "The original message was deleted" above a crosspost whose source is gone.
pub(super) fn source_deleted_line(ui: &mut egui::Ui, lc: &Lcx, msg: &Message) {
    if !source_gone(msg) {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(lc.gutter());
        ui.add(Label::new(RichText::new("The original message was deleted").size(lc.pal.meta()).italics().color(lc.pal.muted)).selectable(false));
    });
}

/// Two webhook messages in a row do not group when the webhook posted under another name or
/// avatar (one webhook id serves many "people"); a webhook and an account never group either.
pub(super) fn other_webhook_voice(prev: &Message, m: &Message) -> bool {
    prev.webhook_id != m.webhook_id || (m.webhook_id.is_some() && (prev.author.username != m.author.username || prev.author.avatar != m.author.avatar))
}

/// Whose messages a run holds: blocked people, ignored people or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FoldKind {
    Blocked,
    Ignored,
    Mixed,
}

/// Where a message sits in a run of messages from blocked or ignored people.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Fold {
    No,
    /// Draws the row of a folded run: how many messages it covers and whose they are.
    First { count: usize, kind: FoldKind },
    /// Covered by the row above: draws nothing.
    Rest,
    /// The first message of a run that was opened with "Show": a "Hide" row goes above it.
    Open { count: usize, kind: FoldKind },
}

impl Fold {
    /// The message draws nothing of its own (it sits behind a fold row).
    pub(super) fn covers(self) -> bool {
        matches!(self, Fold::First { .. } | Fold::Rest)
    }
}

/// Whether `m`'s author is blocked (`Some(false)`) or ignored (`Some(true)`), opened or not.
pub(super) fn hider(state: &AppState, m: &Message) -> Option<bool> {
    state.social.relationships.get(&m.author.id).filter(|r| r.hides_author()).map(|r| r.kind != 2)
}

/// Whether `m` hides behind a fold: its author is blocked (`Some(false)`) or ignored
/// (`Some(true)`) and its run was not opened with "Show".
pub(super) fn folded(state: &AppState, m: &Message, opened: &HashSet<Id>) -> Option<bool> {
    hider(state, m).filter(|_| !opened.contains(&m.id))
}

fn kind_of(ignored: impl IntoIterator<Item = bool>) -> FoldKind {
    let (mut blocked, mut ignore) = (false, false);
    for i in ignored {
        (blocked, ignore) = (blocked || !i, ignore || i);
    }
    match (blocked, ignore) {
        (true, true) => FoldKind::Mixed,
        (_, true) => FoldKind::Ignored,
        _ => FoldKind::Blocked,
    }
}

/// The fold role of `msgs[i]`: `hider` says whether an author is blocked or ignored (`Some(ignored)`),
/// `opened` which messages were opened with "Show". Every message of such an author is either
/// behind exactly one fold row or drawn, the first one of an opened run under a "Hide" row.
pub(super) fn fold_at(msgs: &[Message], i: usize, hider: impl Fn(&Message) -> Option<bool>, opened: &HashSet<Id>) -> Fold {
    let Some(first) = msgs.get(i).and_then(&hider) else { return Fold::No };
    // A run: consecutive messages of such authors that are all folded, or all opened.
    let open = opened.contains(&msgs[i].id);
    let same = |m: &Message| hider(m).filter(|_| opened.contains(&m.id) == open);
    if i > 0 && same(&msgs[i - 1]).is_some() {
        return if open { Fold::No } else { Fold::Rest };
    }
    let run: Vec<bool> = msgs[i + 1..].iter().map_while(&same).collect();
    let (count, kind) = (run.len() + 1, kind_of(std::iter::once(first).chain(run)));
    if open { Fold::Open { count, kind } } else { Fold::First { count, kind } }
}

/// "1 blocked message", "3 ignored messages", "2 blocked or ignored messages".
pub(super) fn fold_label(count: usize, kind: FoldKind) -> String {
    let who = match kind {
        FoldKind::Blocked => "blocked",
        FoldKind::Ignored => "ignored",
        FoldKind::Mixed => "blocked or ignored",
    };
    format!("{count} {who} message{}", if count == 1 { "" } else { "s" })
}

/// The row of a fold: icon, count, "Show"; `open`: the run is shown and the link says "Hide". A click opens
/// (or closes again) every message of the run (`ids`, the first one names the row).
pub(super) fn fold_row(ui: &mut egui::Ui, pal: &Pal, lc: &Lcx, memo: &mut Memo, ids: &[Id], label: &str, open: bool) {
    let first = ids.first().copied().unwrap_or_default();
    for id in ids.iter().filter(|_| !open) {
        // Folded: the fade of a later "Show" starts from 0.
        super::super::motion::anim(ui.ctx(), egui::Id::unique("rc_unhidden").with(id.0), false, super::super::motion::FAST, 0.0);
    }
    let action = if open { "Hide" } else { "Show" };
    let bg = ui.painter().add(Shape::Noop);
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 16, top: 2, bottom: 2 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover()).0
        })
        .response
        .rect;
    let line = rect.shrink2(vec2(16.0, 2.0));
    let resp = ui.interact(rect, ui.make_persistent_id(("rc_fold_row", first.0)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{action} {label}")));
    let p = ui.painter();
    if resp.hovered() {
        p.set(bg, Shape::rect_filled(rect, 0.0, pal.hover));
    }
    let icon_x = if lc.compact { line.left() + 8.0 } else { line.left() + AVATAR / 2.0 };
    super::icons::paint(p, Icon::EyeOff, Rect::from_center_size(pos2(icon_x, line.center().y), Vec2::splat(16.0)), pal.muted, pal.bg);
    let meta = pal.meta();
    let text = p.layout_no_wrap(label.to_owned(), FontId::proportional(meta), pal.muted);
    let show = p.layout_no_wrap(action.into(), FontId::new(meta, crate::theme::semibold_family()), pal.link);
    let x = line.left() + lc.gutter();
    let end = x + text.size().x + 8.0;
    p.galley(pos2(x, line.center().y - text.size().y / 2.0), text, pal.muted);
    p.galley(pos2(end, line.center().y - show.size().y / 2.0), show, pal.link);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, 0.0);
    }
    if resp.clicked() {
        if open {
            for id in ids {
                memo.unhidden.remove(id);
            }
        } else {
            memo.unhidden.extend(ids.iter().copied());
        }
        ui.ctx().request_repaint();
    }
}

/// `RUSTCORD_MSG_DEMO` rows of this lane (`command`, `call`, `thread`, `blocked`, `webhook`, `crosspost`, `mosaic`, `spoilerlink`): synthetic messages at the end of the open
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
    if demo("webhook") {
        // One webhook posting under two names: they do not merge, and a name click opens nothing.
        let hook = |name: &str| serde_json::json!({"id": "1565443437363200095", "username": name, "bot": true});
        rows.push(serde_json::json!({"content": "Build 412 passed.", "webhook_id": "1565443437363200095", "author": hook("CI")}));
        rows.push(serde_json::json!({"content": "Deploy started.", "webhook_id": "1565443437363200095", "author": hook("Deploy")}));
        rows.push(serde_json::json!({"content": "Deploy finished.", "webhook_id": "1565443437363200095", "author": hook("Deploy")}));
    }
    if demo("crosspost") {
        // A followed announcement, one whose source is gone, and one published (not a crosspost).
        let src = serde_json::json!({"id": "1565443437363200096", "username": "Rust Announcements", "bot": true});
        rows.push(serde_json::json!({"content": "Release 1.99 is out.", "flags": 2, "webhook_id": "1565443437363200096", "author": src}));
        rows.push(serde_json::json!({"content": "Maintenance tonight.", "flags": 2 | 8, "webhook_id": "1565443437363200096", "author": src}));
    }
    if demo("mosaic") {
        // 2, 3, 4 and 5 pictures (the offline cache has one picture, shown in every cell), then a post
        // that came as three embeds with the same url.
        let pic = |n: usize, w: u32, h: u32| serde_json::json!({"id": (7000 + n).to_string(), "filename": format!("p{n}.png"), "url": "https://cdn.discordapp.com/attachments/1/1/demo.png", "content_type": "image/png", "width": w, "height": h, "size": 1000, "description": (n == 1).then_some("A landscape, hills under a sun")});
        for count in [2usize, 3, 4, 5] {
            let atts: Vec<_> = (0..count).map(|n| pic(n, if n % 2 == 0 { 960 } else { 600 }, if n % 2 == 0 { 600 } else { 900 })).collect();
            rows.push(serde_json::json!({"content": format!("{count} pictures"), "attachments": atts}));
        }
        // A picture beside a video: the video is a tile with a play disc.
        let clip = serde_json::json!({"id": "7100", "filename": "clip.mp4", "url": "https://cdn.discordapp.com/attachments/1/1/clip.mp4", "content_type": "video/mp4", "width": 960, "height": 540, "size": 1000});
        rows.push(serde_json::json!({"content": "a picture and a clip", "attachments": [pic(0, 960, 600), clip]}));
        let img = |n: u32| serde_json::json!({"url": format!("https://pbs.example.com/{n}.jpg"), "proxy_url": format!("https://images-ext-1.discordapp.net/external/demo/{n}.jpg"), "width": 800, "height": 600});
        rows.push(serde_json::json!({"content": "https://example.com/post/1", "embeds": [
            {"type": "rich", "url": "https://example.com/post/1", "title": "ann (@ann)", "description": "Three shots from the trip", "image": img(1)},
            {"type": "rich", "url": "https://example.com/post/1", "image": img(2)},
            {"type": "rich", "url": "https://example.com/post/1", "image": img(3)}]}));
    }
    if demo("spoilerlink") {
        // A link inside a spoiler (its preview waits under a cover) and one outside (shown).
        rows.push(serde_json::json!({"content": "the ending: ||https://example.com/ending|| and https://example.com/open", "embeds": [
            {"type": "article", "url": "https://example.com/ending", "title": "The ending explained", "description": "Everything that happens in the last episode."},
            {"type": "article", "url": "https://example.com/open", "title": "An open page", "description": "No spoiler here."}]}));
    }
    if demo("blocked") {
        // Two blocked people (3 messages: 2 + a fold of 1 later) and an ignored one.
        let who = |id: u64, name: &str| serde_json::json!({"id": id.to_string(), "username": name});
        let (troll, pest) = (1565443437363200090u64, 1565443437363200091u64);
        for (id, kind, ignored) in [(troll, 2, false), (pest, 1, true)] {
            cx.state.social.relationships.insert(Id(id), crate::model::Relationship { id: Id(id), kind, user_ignored: ignored, ..Default::default() });
        }
        rows.push(serde_json::json!({"content": "buy my coins", "author": who(troll, "troll")}));
        rows.push(serde_json::json!({"content": "buy my coins!!", "author": who(troll, "troll")}));
        rows.push(serde_json::json!({"content": "A message from someone you can read."}));
        rows.push(serde_json::json!({"content": "well, actually", "author": who(pest, "pest")}));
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

/// Right-click on a message author's name or avatar (`resp`, a clickable widget): the same user
/// menu as the member list's, instead of the message menu. A webhook's author has no menu.
pub(super) fn person_menu(ui: &egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, resp: &egui::Response, user: Id, webhook: bool) {
    if webhook {
        return;
    }
    targets::note(ui.ctx(), resp.rect, || Some(targets::Target::User));
    let at = (resp.rect.right_top() + vec2(8.0, 0.0), Align2::LEFT_TOP);
    crate::ui::sidebar::user_context_menu(resp, cx, user, lc.guild_id, at);
}

/// The highest role with a colour among `mine` (equal positions: the lower id ranks higher), the one a name takes its colour from.
fn top_color(roles: &[crate::model::Role], mine: &[Id]) -> Option<crate::model::Role> {
    roles.iter().filter(|r| r.color != 0 && mine.contains(&r.id)).max_by_key(|r| (r.position, std::cmp::Reverse(r.id))).cloned()
}

/// Accessibility > Role colours > As a dot: a small dot in the top role's colour before an author's name (the name itself stays plain,
/// `config::role_colors` is off then). Takes its 8 px and the row's item spacing; nothing for a person without a coloured role.
pub(super) fn role_dot(ui: &mut egui::Ui, cx: &UiCx<'_>, guild_id: Option<Id>, member: Option<&Member>, row_h: f32) {
    if !crate::config::role_dot() {
        return;
    }
    let Some(role) = guild_id.and_then(|g| cx.state.guild(g)).zip(member).and_then(|(g, m)| top_color(&g.roles, &m.roles)) else { return };
    let (r, resp) = ui.allocate_exact_size(vec2(8.0, row_h), Sense::hover());
    // Readable on the chat like a coloured name is (a dark role on a dark chat would vanish).
    let dot = cx.theme.readable_on_pane(super::rgb(role.color), cx.theme.colors.background.to_color32());
    ui.painter().circle_filled(r.center(), 4.0, dot);
    resp.on_hover_text(role.name);
}

/// The time a message header shows: the clock time alone in the Rustcord design (the day divider carries the date).
pub(super) fn header_time(t: &TimeLabels) -> &str {
    header_time_for(crate::theme::is_rustcord(), t)
}

pub(super) fn header_time_for(rustcord: bool, t: &TimeLabels) -> &str {
    if rustcord { &t.short } else { &t.header }
}

/// The day divider's text: weekday and date in the Rustcord design, the date alone otherwise.
pub(super) fn day_text(ctx: &egui::Context, id: Id) -> String {
    if crate::theme::is_rustcord() { day_text_at(local_at(ctx, id.timestamp_ms() as i64)) } else { day_label(ctx, id) }
}

pub(super) fn day_text_at(t: Option<chrono::DateTime<chrono::FixedOffset>>) -> String {
    t.map(|t| t.format("%A, %-d %B %Y").to_string()).unwrap_or_default()
}

/// A mention row: inset 8 px with rounded corners in the Rustcord design (a card in the glass), the full-width strip otherwise.
pub(super) fn mention_rect(rect: Rect) -> Rect {
    mention_rect_for(crate::theme::is_rustcord(), rect)
}

pub(super) fn mention_rect_for(rustcord: bool, rect: Rect) -> Rect {
    if rustcord { rect.shrink2(vec2(8.0, 0.0)) } else { rect }
}

pub(super) fn mention_r() -> f32 {
    if crate::theme::is_rustcord() { 8.0 } else { 0.0 }
}

/// The mention bar's (width, corner radius).
pub(super) fn mention_bar() -> (f32, f32) {
    if crate::theme::is_rustcord() { (3.0, 2.0) } else { (2.0, 0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Role;

    #[test]
    fn the_dot_takes_the_top_coloured_role() {
        let role = |id, color, position| Role { id: Id(id), color, position, ..Default::default() };
        let roles = [role(1, 0x112233, 1), role(2, 0, 5), role(3, 0x445566, 3), role(4, 0x778899, 3)];
        assert_eq!(top_color(&roles, &[Id(1), Id(2), Id(3), Id(4)]).map(|r| r.id), Some(Id(3)), "uncoloured roles and a higher id lose");
        assert_eq!(top_color(&roles, &[Id(2)]).map(|r| r.id), None);
        assert_eq!(top_color(&roles, &[]).map(|r| r.id), None);
    }

    #[test]
    fn command_wording() {
        assert_eq!(command_text(Some("roll"), 20), "/roll");
        assert_eq!(command_text(Some("Translate Message"), 23), "Translate Message", "a context command has no slash");
        assert_eq!(command_text(None, 20), "a command");
    }

    #[test]
    fn crossposts_say_server_and_original_deleted() {
        let m = |flags: u64, bot: bool| Message { flags, author: User { bot, ..Default::default() }, ..Default::default() };
        assert_eq!(author_chip(&m(IS_CROSSPOST, true)), Some(("Server", false)));
        assert_eq!(author_chip(&m(0, true)), Some(("APP", false)));
        assert_eq!(author_chip(&m(1, false)), None, "a published post of mine is no crosspost");
        assert!(source_gone(&m(IS_CROSSPOST | SOURCE_MESSAGE_DELETED, true)));
        assert!(!source_gone(&m(SOURCE_MESSAGE_DELETED, true)) && !source_gone(&m(IS_CROSSPOST, true)));
    }

    #[test]
    fn webhook_voices_do_not_group() {
        let hook = |name: &str, avatar: Option<&str>| Message { webhook_id: Some(Id(9)), author: User { id: Id(9), username: name.into(), avatar: avatar.map(str::to_owned), ..Default::default() }, ..Default::default() };
        assert!(!other_webhook_voice(&hook("GitHub", Some("a")), &hook("GitHub", Some("a"))));
        assert!(other_webhook_voice(&hook("GitHub", Some("a")), &hook("Jenkins", Some("a"))), "another name");
        assert!(other_webhook_voice(&hook("GitHub", Some("a")), &hook("GitHub", Some("b"))), "another avatar");
        assert!(other_webhook_voice(&hook("ann", None), &Message { author: User { id: Id(9), username: "ann".into(), ..Default::default() }, ..Default::default() }), "an account is no webhook");
        assert!(!other_webhook_voice(&Message::default(), &Message::default()));
    }

    #[test]
    fn blocked_runs_fold_into_one_row() {
        use FoldKind::*;
        let msg = |author: u64| Message { id: Id(author * 10), author: User { id: Id(author), ..Default::default() }, ..Default::default() };
        // Authors 2 and 3 are blocked, 4 is ignored.
        let hider = |m: &Message| match m.author.id.0 {
            2 | 3 => Some(false),
            4 => Some(true),
            _ => None,
        };
        let msgs: Vec<Message> = [1, 2, 3, 1, 4, 4, 1, 2].into_iter().map(msg).collect();
        let none = HashSet::new();
        let at = |i| fold_at(&msgs, i, hider, &none);
        assert_eq!(at(0), Fold::No);
        assert_eq!(at(1), Fold::First { count: 2, kind: Blocked });
        assert_eq!(at(2), Fold::Rest);
        assert_eq!(at(3), Fold::No);
        assert_eq!(at(4), Fold::First { count: 2, kind: Ignored });
        assert_eq!(at(5), Fold::Rest);
        assert_eq!(at(6), Fold::No);
        assert_eq!(at(7), Fold::First { count: 1, kind: Blocked });
        assert_eq!(fold_label(1, Blocked), "1 blocked message");
        assert_eq!(fold_label(3, Ignored), "3 ignored messages");
        assert_eq!(fold_label(2, Mixed), "2 blocked or ignored messages");
    }

    #[test]
    fn a_mixed_run_is_named_for_both_and_never_loses_a_message() {
        let msg = |id: u64, author: u64| Message { id: Id(id), author: User { id: Id(author), ..Default::default() }, ..Default::default() };
        // 2 blocked, 4 ignored: blocked, ignored, ignored, a friend, ignored, blocked.
        let hider = |m: &Message| match m.author.id.0 {
            2 => Some(false),
            4 => Some(true),
            _ => None,
        };
        let msgs: Vec<Message> = [(1, 2), (2, 4), (3, 4), (4, 1), (5, 4), (6, 2)].into_iter().map(|(i, a)| msg(i, a)).collect();
        let at = |i, opened: &HashSet<Id>| fold_at(&msgs, i, hider, opened);
        let none = HashSet::new();
        assert_eq!(at(0, &none), Fold::First { count: 3, kind: FoldKind::Mixed });
        assert_eq!((at(1, &none), at(2, &none)), (Fold::Rest, Fold::Rest));
        assert_eq!(at(4, &none), Fold::First { count: 2, kind: FoldKind::Mixed });
        // "Show" on the first run opens its three messages: Hide above the first, nothing else changes.
        let opened: HashSet<Id> = [Id(1), Id(2), Id(3)].into();
        assert_eq!(at(0, &opened), Fold::Open { count: 3, kind: FoldKind::Mixed });
        assert_eq!((at(1, &opened), at(2, &opened)), (Fold::No, Fold::No));
        assert_eq!(at(4, &opened), Fold::First { count: 2, kind: FoldKind::Mixed }, "the other run stays folded");
        // An ignored message arriving after an opened blocked one starts its own folded run.
        let opened: HashSet<Id> = [Id(1)].into();
        assert_eq!(at(0, &opened), Fold::Open { count: 1, kind: FoldKind::Blocked });
        assert_eq!(at(1, &opened), Fold::First { count: 2, kind: FoldKind::Ignored });
        assert_eq!(at(2, &opened), Fold::Rest);
        // Whatever is open: every message of a hiding author is behind a fold row or drawn.
        for mask in 0u8..64 {
            let opened: HashSet<Id> = (0..6).filter(|b| mask >> b & 1 == 1).map(|b| Id(b + 1)).collect();
            let mut covered = 0;
            for (i, m) in msgs.iter().enumerate() {
                match at(i, &opened) {
                    Fold::First { count, .. } => covered += count,
                    Fold::Rest if hider(m).is_none() => panic!("a plain message is no fold"),
                    _ => {}
                }
            }
            let hidden = msgs.iter().filter(|m| hider(m).is_some() && !opened.contains(&m.id)).count();
            assert_eq!(covered, hidden, "{opened:?}");
        }
    }

    #[test]
    fn only_blocked_or_ignored_authors_fold() {
        let mut s = AppState::default();
        let rel = |kind: u8, ignored: bool| crate::model::Relationship { id: Id(2), kind, user_ignored: ignored, ..Default::default() };
        let m = Message { id: Id(7), author: User { id: Id(2), ..Default::default() }, ..Default::default() };
        let none = HashSet::new();
        assert_eq!(folded(&s, &m, &none), None);
        s.social.relationships.insert(Id(2), rel(1, false));
        assert_eq!(folded(&s, &m, &none), None, "a friend");
        s.social.relationships.insert(Id(2), rel(2, false));
        assert_eq!(folded(&s, &m, &none), Some(false));
        s.social.relationships.insert(Id(2), rel(1, true));
        assert_eq!(folded(&s, &m, &none), Some(true));
        assert_eq!(folded(&s, &m, &HashSet::from([Id(7)])), None, "opened");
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
