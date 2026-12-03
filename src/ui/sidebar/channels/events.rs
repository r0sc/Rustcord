//! Scheduled events: the Events entry at the top of a server's channel list and the dialog it
//! opens (the server's events as cards with their time, place, interested count and an Interested
//! button). The list is fetched when the entry opens (`CommunityCommand::Events`), then kept
//! current by GUILD_SCHEDULED_EVENT_*; nothing polls. Interested is one request per click.

use super::*;
use crate::backend::{CommunityCommand, EventChange, EventsSlot, Fetch, Reply, can_create_events, can_manage_event};
use crate::model::{ScheduledEvent, event_entity, event_status, repeat_text};
use crate::ui::messages::{Btn, button};
use crate::ui::semibold;
use chrono::{DateTime, Datelike, Local, Utc};
use egui::{Label, RichText};

mod editor;

/// The open dialog (egui memory, one at a time).
#[derive(Clone, Default)]
struct Dialog {
    guild_id: Id,
    /// The fetch on its way.
    slot: Option<EventsSlot>,
    /// Why the last fetch failed.
    error: Option<String>,
    /// My Interested clicks on their way: (event, wanted, answer).
    replies: Vec<(Id, bool, Reply)>,
}

fn dialog_id() -> egui::Id {
    egui::Id::unique("rc_events_dialog")
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A line-art calendar, as the other row icons are drawn.
fn calendar(p: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let r = Rect::from_center_size(center, Vec2::splat(size));
    let body = Rect::from_min_max(pos2(r.left(), r.top() + size * 0.14), r.max);
    let line = Stroke::new(1.5, color);
    p.rect_stroke(body, 3.0, line, egui::StrokeKind::Inside);
    p.hline(body.x_range(), body.top() + size * 0.28, line);
    for x in [0.3, 0.7] {
        p.line_segment([pos2(r.left() + size * x, r.top()), pos2(r.left() + size * x, r.top() + size * 0.26)], line);
    }
}

/// The Events row above the categories. Hidden once the list is known to be empty and I can't
/// make an event; before it is fetched the row is there (the count is not known yet).
pub(super) fn entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    demo(ui.ctx(), cx, guild_id);
    let list = cx.state.events.list(guild_id);
    let (count, live) = (list.len(), list.iter().any(ScheduledEvent::is_active));
    if cx.state.events.is_fetched(guild_id) && count == 0 && can_create_events(cx.state, guild_id).is_err() {
        return;
    }
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(ROW_H)), Sense::hover());
    let resp = ui.interact(row, ui.make_persistent_id(("events_entry", guild_id)), Sense::click());
    ui.add_space(6.0);
    if in_view(ui, row) {
        let c = &cx.theme.colors;
        let hovered = resp.hovered() || resp.has_focus();
        let hover = row_fills(ui, c).1.gamma_multiply(crate::ui::motion::trail(ui.ctx(), resp.id.with("trail"), resp.hovered()));
        ui.painter().rect_filled(row.shrink2(vec2(ROW_INSET, 0.0)), CornerRadius::from(cx.theme.layout.corner_radius), hover);
        let color = row_text_color(c, false, hovered);
        calendar(ui.painter(), pos2(row.left() + ROW_INSET + 18.0, row.center().y), 15.0, color);
        let mut right = row.right() - ROW_INSET - 8.0;
        if count > 0 {
            let g = one_line(ui, count.to_string(), FontId::new(cx.theme.font.size - 2.0, crate::theme::medium_family()), c.text_muted.to_color32(), 40.0);
            right -= g.size().x;
            ui.painter().galley(pos2(right, row.center().y - g.size().y / 2.0), g, c.text_muted.to_color32());
            right -= 8.0;
        }
        if live {
            ui.painter().circle_filled(pos2(right - 4.0, row.center().y), 4.0, presence_color(Presence::Online, c));
            right -= 16.0;
        }
        let font = FontId::new(cx.theme.font.size, crate::theme::medium_family());
        let left = row.left() + ROW_INSET + 36.0;
        let g = one_line(ui, "Events", font, color, right - left);
        ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, color);
        if resp.has_focus() {
            row_focus(ui, cx, row);
        }
    }
    let label = match count {
        0 => "Events".to_owned(),
        n => format!("Events, {n}"),
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    if can_create_events(cx.state, guild_id).is_ok() {
        resp.context_menu(|ui| {
            super::super::dark::menu(ui, cx, |ui, cx| {
                menu_setup(ui);
                if menu_item(ui, "Create event", MenuIcon::Icon(Icon::Plus), cx.theme.colors.text.to_color32()) {
                    editor::open(ui.ctx(), guild_id, None);
                    ui.close();
                }
            });
        });
    }
    if resp.clicked() {
        open(ui.ctx(), cx, guild_id);
    }
}

/// Create event from the server header's menu: the empty form, for the open server.
pub(in crate::ui) fn create(ctx: &egui::Context, guild_id: Id) {
    editor::open(ctx, guild_id, None);
}

/// Opens the dialog and asks for the server's events (one request).
pub(super) fn open(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    let slot = EventsSlot::default();
    cx.cmd.send(crate::backend::Command::Community(CommunityCommand::Events { guild_id, slot: slot.clone() }));
    ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog { guild_id, slot: Some(slot), ..Default::default() }));
}

/// Takes the answers that arrived: the fetched list, and my Interested clicks.
fn poll(cx: &mut UiCx<'_>, d: &mut Dialog) {
    if let Some(slot) = d.slot.clone() {
        match std::mem::take(&mut *lock(&slot)) {
            Fetch::Ready(list) => {
                cx.state.events.set_fetched(d.guild_id, list);
                (d.slot, d.error) = (None, None);
            }
            Fetch::Failed(e) => (d.slot, d.error) = (None, Some(e)),
            Fetch::Loading => {}
        }
    }
    let guild_id = d.guild_id;
    d.replies.retain(|(event, on, reply)| match lock(reply).take() {
        None => true,
        Some(Ok(())) => {
            cx.state.events.rsvp(guild_id, *event, true, *on);
            false
        }
        Some(Err(e)) => {
            cx.view.toast(format!("Could not change your interest: {e}"), true);
            false
        }
    });
}

/// The list and the form, whichever is open for the open server.
pub(super) fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    list(ctx, cx);
    editor::show(ctx, cx);
}

fn list(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(mut d) = ctx.data_mut(|m| m.remove_temp::<Dialog>(dialog_id())) else { return };
    if cx.state.selected_guild != Some(d.guild_id) {
        return;
    }
    poll(cx, &mut d);
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let guild_id = d.guild_id;
    let mut again = false;
    let resp = crate::ui::dialog(ctx, &theme, "rc_events", 520.0, "Events", |ui| {
        let events = cx.state.events.list(guild_id).to_vec();
        if can_create_events(cx.state, guild_id).is_ok() {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, &pal, Btn::Primary, "Create event", true).clicked() {
                    editor::open(ui.ctx(), guild_id, None);
                }
            });
        }
        if let Some(e) = &d.error
            && events.is_empty()
        {
            crate::ui::server_menu::error_text(ui, &theme, e);
            again = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        } else if events.is_empty() && d.slot.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Loading events").color(pal.muted));
            });
        } else if events.is_empty() {
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new("No upcoming events").font(semibold(pal.heading())).color(pal.text)).selectable(false));
            crate::ui::dialog_text(ui, &theme, "Events scheduled on this server show up here.");
        }
        let now = Local::now();
        for ev in &events {
            card(ui, cx, &pal, &mut d, ev, now);
        }
    });
    if again {
        open(ctx, cx, guild_id);
    } else if !resp.should_close() {
        ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
    }
}

/// One event: cover, when, name, where, description, and the interested count with the button.
fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, d: &mut Dialog, ev: &ScheduledEvent, now: DateTime<Local>) {
    let radius = pal.card_radius();
    let width = ui.available_width();
    let top = CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 };
    let covered = ev.cover_url(600).and_then(|url| cx.images.get(ui.ctx(), &url, 600, false)).map(|tex| {
        let size = vec2(width, (width * 0.3).round());
        let (w, h) = (tex.size.x.max(1.0), tex.size.y.max(1.0));
        // Centre crop to the card's shape.
        let uv = if w / h > size.x / size.y {
            let keep = (h * size.x / size.y) / w;
            Rect::from_min_max(pos2((1.0 - keep) / 2.0, 0.0), pos2((1.0 + keep) / 2.0, 1.0))
        } else {
            let keep = (w * size.y / size.x) / h;
            Rect::from_min_max(pos2(0.0, (1.0 - keep) / 2.0), pos2(1.0, (1.0 + keep) / 2.0))
        };
        ui.add(egui::Image::from_texture(tex).uv(uv).fit_to_exact_size(size).corner_radius(top));
    });
    let body = CornerRadius { sw: radius, se: radius, nw: if covered.is_some() { 0 } else { radius }, ne: if covered.is_some() { 0 } else { radius } };
    let spacing = ui.spacing().item_spacing.y;
    if covered.is_some() {
        ui.add_space(-spacing);
    }
    egui::Frame::new().fill(pal.surface).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(body).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        let start = ev.start().map(|t| t.with_timezone(&Local));
        let mut when = start.map_or_else(String::new, |s| when_text(ev, s, now));
        if let (Some(rule), Some(s)) = (&ev.recurrence_rule, start) {
            when = format!("{when} · {}", repeat_text(rule, s));
        }
        let live = ev.is_active();
        let when_color = if live { presence_color(Presence::Online, &cx.theme.colors) } else { pal.muted };
        ui.add(Label::new(RichText::new(when).font(semibold(pal.meta())).color(when_color)).selectable(false).wrap());
        ui.add(Label::new(RichText::new(&ev.name).font(semibold(pal.heading())).color(pal.text)).selectable(true).wrap());
        if let Some((icon, place)) = place(cx, ev) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (slot, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                crate::ui::icons::paint(ui.painter(), icon, slot, pal.muted, pal.surface);
                ui.add(Label::new(RichText::new(place).size(pal.meta()).color(pal.muted)).truncate().selectable(false));
            });
        }
        if let Some(text) = ev.description.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            ui.add_space(2.0);
            ui.add(Label::new(RichText::new(clamp_lines(text, 4)).size(pal.ui()).color(pal.text)).wrap().selectable(true));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mine = cx.state.events.interested(ev.id);
            let waiting = d.replies.iter().any(|(e, ..)| *e == ev.id);
            let count = ev.user_count;
            let who = ev.creator.as_ref().map(|u| cx.state.member_display_name(Some(ev.guild_id), u, None));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let n = if count == 1 { "1 interested".to_owned() } else { format!("{count} interested") };
                ui.add(Label::new(RichText::new(n).size(pal.meta()).color(pal.muted)).selectable(false));
                if let Some(who) = who {
                    ui.add(Label::new(RichText::new(format!("By {who}")).size(pal.meta()).color(pal.muted)).truncate().selectable(false));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                {
                    let more = crate::ui::messages::vector_button(ui, pal, crate::ui::icons::Icon::More, "More", 32.0, false, pal.text);
                    egui::Popup::menu(&more).id(egui::Id::unique(("rc_event_menu", ev.id))).show(|ui| manage_menu(ui, cx, ev));
                }
                let kind = if mine { Btn::Primary } else { Btn::Secondary };
                let r = button(ui, pal, kind, "Interested", !waiting);
                r.widget_info(|| WidgetInfo::selected(Role::Button, !waiting, mine, "Interested"));
                let tip = if mine { "You are interested. Click to take it back." } else { "Say you are interested in this event." };
                if r.on_hover_text(tip).clicked() {
                    let reply = Reply::default();
                    let cmd = CommunityCommand::Interested { guild_id: ev.guild_id, event_id: ev.id, on: !mine, reply: reply.clone() };
                    cx.cmd.send(crate::backend::Command::Community(cmd));
                    d.replies.push((ev.id, !mine, reply));
                }
            });
        });
    });
    ui.add_space(4.0);
}

/// Edit, start, end, cancel and the link of an event I may manage.
fn manage_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ev: &ScheduledEvent) {
    use crate::backend::Command;
    menu_setup(ui);
    let (text, danger) = (cx.theme.colors.text.to_color32(), cx.theme.colors.danger.to_color32());
    let change = |cx: &mut UiCx<'_>, change| {
        let cmd = CommunityCommand::ChangeEvent { guild_id: ev.guild_id, event_id: ev.id, change };
        match cmd.check(cx.state) {
            Ok(()) => cx.cmd.send(Command::Community(cmd)),
            Err(why) => cx.view.toast(why, true),
        }
    };
    let manage = can_manage_event(cx.state, ev).is_ok();
    if manage && ev.status == event_status::SCHEDULED && menu_item(ui, "Start event", MenuIcon::Icon(Icon::Play), text) {
        change(cx, EventChange::Start);
    }
    if manage && ev.is_active() && menu_item(ui, "End event", MenuIcon::Icon(Icon::Check), text) {
        change(cx, EventChange::End);
    }
    if manage && menu_item(ui, "Edit event", MenuIcon::Icon(Icon::Edit), text) {
        editor::open(ui.ctx(), ev.guild_id, Some(ev));
    }
    if menu_item(ui, "Copy event link", MenuIcon::Icon(Icon::Link), text) {
        ui.ctx().copy_text(format!("https://discord.com/events/{}/{}", ev.guild_id, ev.id));
    }
    // Discord ends a live event; only one that has not begun is cancelled.
    if manage && ev.status == event_status::SCHEDULED {
        ui.separator();
        if menu_item(ui, "Cancel event", MenuIcon::Icon(Icon::Trash), danger) {
            // The shared dialog's other button says "Cancel", so this one says what happens.
            cx.view.confirm = Some(crate::ui::Confirm {
                title: "Cancel this event?".to_owned(),
                body: format!("\"{}\" is removed for everyone.", ev.name),
                button: "Remove event".to_owned(),
                danger: true,
                then: Command::Community(CommunityCommand::ChangeEvent { guild_id: ev.guild_id, event_id: ev.id, change: EventChange::Cancel }),
            });
        }
    }
}

/// Where the event takes place: a channel (its icon and name) or the place somebody typed.
fn place(cx: &UiCx<'_>, ev: &ScheduledEvent) -> Option<(crate::ui::icons::Icon, String)> {
    use crate::ui::icons::Icon;
    match (ev.entity_type, ev.channel_id) {
        (event_entity::EXTERNAL, _) | (_, None) => ev.location().map(|l| (Icon::Globe, l.to_owned())),
        (kind, Some(id)) => {
            let name = cx.state.channels.get(&id).map_or_else(|| "A channel".to_owned(), |_| cx.state.channel_name(id));
            Some((if kind == event_entity::STAGE { Icon::Stage } else { Icon::Voice }, name))
        }
    }
}

/// "Live now", "Today at 19:30", "Tomorrow at 19:30", "Sat, Dec 5 at 19:30" (with the year when it
/// is not this one). A scheduled event whose time has passed says it was due.
fn when_text(ev: &ScheduledEvent, start: DateTime<Local>, now: DateTime<Local>) -> String {
    if ev.is_active() {
        return match ev.end() {
            Some(end) => format!("Live now, until {}", end.with_timezone(&Local).format("%H:%M")),
            None => "Live now".to_owned(),
        };
    }
    let day = (start.date_naive() - now.date_naive()).num_days();
    let at = start.format("%H:%M");
    let text = match day {
        0 => format!("Today at {at}"),
        1 => format!("Tomorrow at {at}"),
        _ if start.year() == now.year() => format!("{} at {at}", start.format("%a, %b %-d")),
        _ => format!("{} at {at}", start.format("%a, %b %-d, %Y")),
    };
    if ev.status == event_status::SCHEDULED && start < now { format!("Was due {}", lower_first(&text)) } else { text }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

/// The first `rows` lines of a description, ending in an ellipsis when cut.
fn clamp_lines(text: &str, rows: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= rows {
        return text.to_owned();
    }
    format!("{}…", lines[..rows].join("\n").trim_end())
}

/// RUSTCORD_NAV_DEMO=events: once, three events in the open server, the dialog open; `events-empty`:
/// none; `event-editor`: the form for a new event; `event-edit`: the form for the second one
/// (offline screenshots; nothing is sent).
fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !(nav_demo("events") || nav_demo("events-empty") || nav_demo("event-editor") || nav_demo("event-edit")) {
        return;
    }
    ONCE.call_once(|| {
        if nav_demo("events-empty") {
            cx.state.events.set_fetched(guild_id, Vec::new());
            ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog { guild_id, ..Default::default() }));
            return;
        }
        let now = Utc::now();
        let hour = chrono::Duration::hours;
        let channel = cx.state.channels.values().find(|c| c.guild_id == Some(guild_id) && matches!(c.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE)).map(|c| (c.id, c.kind));
        let me = cx.state.me.clone();
        // The demo account manages events (Create event and the card menus show).
        if let Some(g) = cx.state.guilds.iter_mut().find(|g| g.id == guild_id) {
            g.owner_id = me.as_ref().map_or(g.owner_id, |u| u.id);
        }
        let mk = |id: u64, name: &str, from: DateTime<Utc>, status: u8| ScheduledEvent {
            id: Id(id),
            guild_id,
            name: name.to_owned(),
            scheduled_start_time: from.to_rfc3339(),
            status,
            user_count: (id % 10) as u32 * 4 + 3,
            creator: me.clone(),
            creator_id: me.as_ref().map(|u| u.id),
            ..Default::default()
        };
        let mut live = mk(9_100, "Open mic", now - hour(1), event_status::ACTIVE);
        live.scheduled_end_time = Some((now + hour(1)).to_rfc3339());
        live.entity_type = channel.map_or(event_entity::EXTERNAL, |(_, k)| if k == ct::GUILD_STAGE_VOICE { event_entity::STAGE } else { event_entity::VOICE });
        live.channel_id = channel.map(|(id, _)| id);
        let mut game = mk(9_101, "Game night", now + hour(30), event_status::SCHEDULED);
        game.entity_type = event_entity::EXTERNAL;
        game.entity_metadata = Some(crate::model::EventMetadata { location: Some("The usual place".into()) });
        game.description = Some("Bring snacks.\nWe start with a round of quick games and go on from there.".into());
        game.recurrence_rule = crate::model::Repeat::Weekly.rule(Local::now() + chrono::Duration::hours(30));
        let book = ScheduledEvent { description: Some("Chapters four to six.".into()), ..mk(9_102, "Book club", now + hour(24 * 9), event_status::SCHEDULED) };
        cx.state.events.set_fetched(guild_id, vec![game, live, book]);
        cx.state.events.rsvp(guild_id, Id(9_101), true, true);
        let first = cx.state.events.list(guild_id).iter().find(|e| e.id == Id(9_101)).cloned();
        if nav_demo("event-editor") {
            editor::open(ctx, guild_id, None);
        } else if nav_demo("event-edit") {
            editor::open(ctx, guild_id, first.as_ref());
        } else {
            ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog { guild_id, ..Default::default() }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(d: u32, h: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, d, h, 30, 0).unwrap()
    }

    fn ev(status: u8) -> ScheduledEvent {
        ScheduledEvent { status, ..Default::default() }
    }

    #[test]
    fn the_time_reads_as_today_tomorrow_or_the_date() {
        let now = at(5, 10);
        assert_eq!(when_text(&ev(1), at(5, 19), now), "Today at 19:30");
        assert_eq!(when_text(&ev(1), at(6, 9), now), "Tomorrow at 09:30");
        assert_eq!(when_text(&ev(1), at(12, 9), now), "Sat, Dec 12 at 09:30");
        let next_year = Local.with_ymd_and_hms(2027, 1, 2, 9, 30, 0).unwrap();
        assert_eq!(when_text(&ev(1), next_year, now), "Sat, Jan 2, 2027 at 09:30");
    }

    #[test]
    fn a_running_event_says_live_and_a_late_one_says_it_was_due() {
        let now = at(5, 10);
        let live = ScheduledEvent { scheduled_end_time: Some(at(5, 12).with_timezone(&Utc).to_rfc3339()), ..ev(2) };
        assert_eq!(when_text(&live, at(5, 9), now), "Live now, until 12:30");
        assert_eq!(when_text(&ev(2), at(5, 9), now), "Live now");
        assert_eq!(when_text(&ev(1), at(5, 9), now), "Was due today at 09:30");
    }

    #[test]
    fn a_long_description_is_cut_to_its_first_lines() {
        assert_eq!(clamp_lines("a\nb\nc", 4), "a\nb\nc");
        assert_eq!(clamp_lines("a\nb\nc\nd\ne", 3), "a\nb\nc…");
    }
}
