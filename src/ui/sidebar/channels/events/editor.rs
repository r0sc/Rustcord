//! The event form: create or edit one event. Where (a voice or stage channel, or somewhere else),
//! topic, start and end (in the user's time zone), how it repeats, description and a cover image.
//! One request on the button (`CommunityCommand::SaveEvent`); the dialog stays up until it is
//! answered, shows the server's reason when it fails, and closes on success (the new or changed
//! event arrives through GUILD_SCHEDULED_EVENT_*).

use super::*;
use crate::api::community::{Cover, EventDraft, check_draft};
use crate::model::{Recurrence, Repeat, local_time};
use chrono::{NaiveDate, Timelike};

/// The open form (egui memory, one at a time).
#[derive(Clone, Default)]
struct Editor {
    guild_id: Id,
    /// The event being edited; None = a new one.
    event_id: Option<Id>,
    /// The event as it was when the form opened: an edit sends only what differs.
    old: Option<ScheduledEvent>,
    kind: u8,
    channel: Option<Id>,
    location: String,
    name: String,
    description: String,
    start_date: String,
    start_time: String,
    end_date: String,
    end_time: String,
    repeat: Repeat,
    /// A rule set elsewhere that this form cannot make: kept as it is unless another repeat is picked.
    custom: Option<Recurrence>,
    cover: Cover,
    /// The event has a cover on Discord now.
    had_cover: bool,
    error: Option<String>,
    /// The save on its way.
    pending: Option<Reply>,
}

fn editor_id() -> egui::Id {
    egui::Id::unique("rc_event_editor")
}

/// "2026-12-05" and "19:30" of an instant, in local time.
fn split(t: DateTime<Local>) -> (String, String) {
    (t.format("%Y-%m-%d").to_string(), t.format("%H:%M").to_string())
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// "19:30", "9:05" or "19.30".
fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once([':', '.'])?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && s.trim().len() <= 5).then_some((h, m))
}

fn parse_local(date: &str, time: &str) -> Option<DateTime<Local>> {
    let (h, m) = parse_clock(time)?;
    local_time(parse_date(date)?, h, m)
}

impl Editor {
    /// A form for a new event (the next full hour, an hour long) or for `event`.
    fn new(guild_id: Id, event: Option<&ScheduledEvent>, now: DateTime<Local>) -> Self {
        let mut e = Self {
            guild_id,
            event_id: None,
            old: None,
            kind: event_entity::VOICE,
            channel: None,
            location: String::new(),
            name: String::new(),
            description: String::new(),
            start_date: String::new(),
            start_time: String::new(),
            end_date: String::new(),
            end_time: String::new(),
            repeat: Repeat::Never,
            custom: None,
            cover: Cover::Keep,
            had_cover: false,
            error: None,
            pending: None,
        };
        let soon = (now + chrono::Duration::hours(1)).with_minute(0).and_then(|t| t.with_second(0)).unwrap_or(now);
        let (start, end) = match event {
            Some(ev) => (ev.start().map_or(soon, |t| t.with_timezone(&Local)), ev.end().map(|t| t.with_timezone(&Local))),
            None => (soon, Some(soon + chrono::Duration::hours(1))),
        };
        (e.start_date, e.start_time) = split(start);
        if let Some(end) = end {
            (e.end_date, e.end_time) = split(end);
        }
        if let Some(ev) = event {
            e.event_id = Some(ev.id);
            e.old = Some(ev.clone());
            e.kind = if ev.entity_type == 0 { event_entity::VOICE } else { ev.entity_type };
            e.channel = ev.channel_id;
            e.location = ev.location().unwrap_or_default().to_owned();
            e.name = ev.name.clone();
            e.description = ev.description.clone().unwrap_or_default();
            e.had_cover = ev.image.is_some();
            match Repeat::of(ev.recurrence_rule.as_ref()) {
                Some(r) => e.repeat = r,
                None => e.custom = ev.recurrence_rule.clone(),
            }
        }
        e
    }

    /// The form as a request, or what is wrong with it.
    fn draft(&self, now: DateTime<Local>) -> Result<EventDraft, String> {
        let start = parse_local(&self.start_date, &self.start_time).ok_or("Enter the start as a date like 2026-12-05 and a time like 19:30.")?;
        let end = match (self.end_date.trim().is_empty(), self.end_time.trim().is_empty()) {
            (true, true) => None,
            _ => Some(parse_local(&self.end_date, &self.end_time).ok_or("Enter the end as a date and a time, or leave both empty.")?),
        };
        let repeat = if self.repeat != Repeat::Never { self.repeat.rule(start) } else { self.custom.clone() };
        let draft = EventDraft {
            name: self.name.clone(),
            description: self.description.clone(),
            kind: self.kind,
            channel_id: self.channel.filter(|_| self.kind != event_entity::EXTERNAL),
            location: self.location.clone(),
            start: start.with_timezone(&Utc),
            end: end.map(|t| t.with_timezone(&Utc)),
            repeat,
            cover: self.cover.clone(),
        };
        // A late event being edited keeps its time; a new one has to start in the future.
        check_draft(&draft, self.event_id.is_none(), now.with_timezone(&Utc))?;
        Ok(draft)
    }
}

/// Opens an empty form (Create event) or one filled from `event` (Edit event).
pub(super) fn open(ctx: &egui::Context, guild_id: Id, event: Option<&ScheduledEvent>) {
    ctx.data_mut(|d| d.insert_temp(editor_id(), Editor::new(guild_id, event, Local::now())));
}

/// Voice or stage channels Discord lets me hold an event in, in the sidebar's order: Connect for a
/// voice channel; Manage Channels, Mute Members and Move Members for a stage.
fn channels_of(cx: &UiCx<'_>, guild_id: Id, kind: u8) -> Vec<(Id, String)> {
    use crate::model::perm;
    let (want, needs) = if kind == event_entity::STAGE {
        (ct::GUILD_STAGE_VOICE, perm::MANAGE_CHANNELS | perm::MUTE_MEMBERS | perm::MOVE_MEMBERS)
    } else {
        (ct::GUILD_VOICE, perm::CONNECT)
    };
    cx.state
        .sidebar_channels(guild_id)
        .into_iter()
        .filter_map(|i| match i {
            SidebarItem::Channel { id } if cx.state.channels.get(&id).is_some_and(|c| c.kind == want) && cx.state.channel_permissions(id) & needs == needs => {
                Some((id, cx.state.channel_name(id)))
            }
            _ => None,
        })
        .collect()
}

/// The form, while one is open for the open server.
pub(super) fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(mut ed) = ctx.data_mut(|d| d.remove_temp::<Editor>(editor_id())) else { return };
    if cx.state.selected_guild != Some(ed.guild_id) {
        return;
    }
    match ed.pending.as_ref().and_then(|r| lock(r).take()) {
        Some(Ok(())) => return,
        Some(Err(e)) => (ed.pending, ed.error) = (None, Some(e)),
        None => {}
    }
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let busy = ed.pending.is_some();
    let channels = channels_of(cx, ed.guild_id, ed.kind);
    let has_stage = ed.kind == event_entity::STAGE || !channels_of(cx, ed.guild_id, event_entity::STAGE).is_empty();
    if ed.channel.is_some_and(|c| !channels.iter().any(|(id, _)| *id == c)) {
        ed.channel = None;
    }
    let title = if ed.event_id.is_some() { "Edit event" } else { "Create event" };
    let mut submit = false;
    let resp = crate::ui::dialog_closable(ctx, &theme, "rc_event_editor", 520.0, title, !busy, |ui| {
        ui.add_enabled_ui(!busy, |ui| fields(ui, &theme, &pal, &mut ed, &channels, has_stage, &mut submit));
        if let Some(e) = &ed.error {
            ui.add_space(4.0);
            crate::ui::server_menu::error_text(ui, &theme, e);
        }
        let label = if ed.event_id.is_some() { "Save changes" } else { "Create event" };
        match crate::ui::dialog_buttons(ui, &theme, label, false, !busy && !ed.name.trim().is_empty()) {
            Some(true) => submit = true,
            Some(false) => return false,
            None => {}
        }
        true
    });
    if !resp.inner || (resp.should_close() && !busy) {
        return;
    }
    if submit && !busy {
        match ed.draft(Local::now()) {
            Err(e) => ed.error = Some(e),
            Ok(draft) => {
                let reply = Reply::default();
                let cmd = CommunityCommand::SaveEvent { guild_id: ed.guild_id, old: ed.old.clone().map(Box::new), draft: Box::new(draft), reply: reply.clone() };
                match cmd.check(cx.state) {
                    Err(why) => ed.error = Some(why.to_owned()),
                    Ok(()) => {
                        cx.cmd.send(crate::backend::Command::Community(cmd));
                        (ed.pending, ed.error) = (Some(reply), None);
                    }
                }
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(editor_id(), ed));
}

fn fields(ui: &mut egui::Ui, theme: &crate::theme::Theme, pal: &Pal, ed: &mut Editor, channels: &[(Id, String)], has_stage: bool, submit: &mut bool) {
    use crate::ui::server_menu::field_label;
    field_label(ui, theme, "Where is your event?");
    let mut kinds = vec![(event_entity::VOICE, "Voice channel")];
    if has_stage {
        kinds.push((event_entity::STAGE, "Stage channel"));
    }
    kinds.push((event_entity::EXTERNAL, "Somewhere else"));
    crate::ui::login::segmented(ui, theme, &mut ed.kind, &kinds);
    if ed.kind == event_entity::EXTERNAL {
        field_label(ui, theme, "Location");
        ui.add(egui::TextEdit::singleline(&mut ed.location).char_limit(100).hint_text("A place, or a link").desired_width(f32::INFINITY));
    } else {
        field_label(ui, theme, "Channel");
        let shown = ed.channel.and_then(|c| channels.iter().find(|(id, _)| *id == c)).map_or("Pick a channel", |(_, n)| n.as_str());
        egui::ComboBox::from_id_salt("rc_event_channel").selected_text(shown).width(ui.available_width().min(400.0)).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
            for (id, name) in channels {
                ui.selectable_value(&mut ed.channel, Some(*id), name);
            }
        });
        if channels.is_empty() {
            crate::ui::dialog_text(ui, theme, "There is no such channel you can use.");
        }
    }
    field_label(ui, theme, "Event topic");
    let name = ui.add(egui::TextEdit::singleline(&mut ed.name).char_limit(100).hint_text("What is happening?").desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused().is_none()) {
        name.request_focus();
    }
    *submit |= name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    when_row(ui, theme, "Starts", &mut ed.start_date, &mut ed.start_time);
    when_row(ui, theme, if ed.kind == event_entity::EXTERNAL { "Ends" } else { "Ends (optional)" }, &mut ed.end_date, &mut ed.end_time);
    ui.label(egui::RichText::new("Times are in your time zone.").size(pal.meta()).color(pal.muted));
    field_label(ui, theme, "Repeat");
    let start = parse_local(&ed.start_date, &ed.start_time).unwrap_or_else(Local::now);
    let shown = if ed.repeat == Repeat::Never && ed.custom.is_some() { "Repeats as set before".to_owned() } else { ed.repeat.label(start) };
    egui::ComboBox::from_id_salt("rc_event_repeat").selected_text(shown).width(ui.available_width().min(400.0)).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
        for r in Repeat::ALL {
            if ui.selectable_label(ed.repeat == r && (r != Repeat::Never || ed.custom.is_none()), r.label(start)).clicked() {
                (ed.repeat, ed.custom) = (r, None);
            }
        }
    });
    field_label(ui, theme, "Description");
    ui.add(egui::TextEdit::multiline(&mut ed.description).char_limit(1000).desired_rows(3).hint_text("Tell people what to expect").desired_width(f32::INFINITY));
    field_label(ui, theme, "Cover image");
    ui.horizontal(|ui| {
        let current = match &ed.cover {
            Cover::Set(p) => Some(p.file_name().map_or_else(|| "A picture".to_owned(), |n| n.to_string_lossy().into_owned())),
            Cover::Keep if ed.had_cover => Some("The current cover".to_owned()),
            _ => None,
        };
        let pick = button(ui, pal, Btn::Secondary, if current.is_some() { "Change image" } else { "Choose image" }, true).clicked();
        if pick && let Some(path) = rfd::FileDialog::new().set_title("Cover image").add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file() {
            ed.cover = Cover::Set(path);
        }
        if let Some(name) = current {
            ui.add(egui::Label::new(egui::RichText::new(name).size(pal.meta()).color(pal.muted)).truncate().selectable(false));
            if button(ui, pal, Btn::Ghost, "Remove", true).clicked() {
                ed.cover = if ed.had_cover { Cover::Remove } else { Cover::Keep };
            }
        }
    });
}

/// "Starts": a date field and a time field.
fn when_row(ui: &mut egui::Ui, theme: &crate::theme::Theme, label: &str, date: &mut String, time: &mut String) {
    crate::ui::server_menu::field_label(ui, theme, label);
    ui.horizontal(|ui| {
        let d = ui.add(egui::TextEdit::singleline(date).char_limit(10).hint_text("YYYY-MM-DD").desired_width(130.0));
        d.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("{label}, date")));
        let t = ui.add(egui::TextEdit::singleline(time).char_limit(5).hint_text("HH:MM").desired_width(84.0));
        t.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("{label}, time")));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 5, 10, 20, 0).unwrap()
    }

    fn filled() -> Editor {
        let mut e = Editor::new(Id(1), None, now());
        e.name = "Game night".into();
        e.channel = Some(Id(20));
        e
    }

    #[test]
    fn a_new_form_starts_at_the_next_full_hour_and_lasts_an_hour() {
        let e = Editor::new(Id(1), None, now());
        assert_eq!((e.start_date.as_str(), e.start_time.as_str(), e.end_time.as_str()), ("2026-12-05", "11:00", "12:00"));
    }

    #[test]
    fn dates_and_times_are_read_leniently() {
        assert_eq!(parse_clock("9:05"), Some((9, 5)));
        assert_eq!(parse_clock(" 19.30 "), Some((19, 30)));
        assert_eq!([parse_clock("24:00"), parse_clock("12:60"), parse_clock("1230"), parse_clock("")], [None; 4]);
        assert!(parse_date("2026-12-05").is_some() && parse_date("05.12.2026").is_none() && parse_date("2026-13-01").is_none());
    }

    #[test]
    fn a_good_form_becomes_a_draft_in_utc() {
        let d = filled().draft(now()).unwrap();
        assert_eq!((d.name.as_str(), d.channel_id, d.kind), ("Game night", Some(Id(20)), event_entity::VOICE));
        assert_eq!(d.start.with_timezone(&Local).format("%H:%M").to_string(), "11:00");
        assert_eq!(d.end.unwrap() - d.start, chrono::Duration::hours(1));
        assert!(d.repeat.is_none() && d.cover == Cover::Keep);
    }

    #[test]
    fn a_bad_form_says_what_is_wrong() {
        let mut e = filled();
        e.start_time = "later".into();
        assert!(e.draft(now()).unwrap_err().contains("start"));
        let mut e = filled();
        e.end_time.clear();
        assert!(e.draft(now()).unwrap_err().contains("end"));
        let mut e = filled();
        e.end_date.clear();
        e.end_time.clear();
        assert!(e.draft(now()).unwrap().end.is_none(), "an end is optional in a channel");
        e.kind = event_entity::EXTERNAL;
        e.location = "Town hall".into();
        assert!(e.draft(now()).unwrap_err().contains("end time"), "but not somewhere else");
        let mut e = filled();
        e.name.clear();
        assert!(e.draft(now()).unwrap_err().contains("name"));
        let mut e = filled();
        (e.start_date, e.end_date) = ("2026-12-04".into(), "2026-12-04".into());
        assert!(e.draft(now()).unwrap_err().contains("future"));
    }

    #[test]
    fn an_edit_keeps_what_the_event_had() {
        let start = Utc.with_ymd_and_hms(2026, 12, 8, 18, 0, 0).unwrap();
        let rule = Recurrence { frequency: 3, interval: 3, ..Default::default() };
        let ev = ScheduledEvent {
            id: Id(5),
            guild_id: Id(1),
            name: "Old".into(),
            scheduled_start_time: start.to_rfc3339(),
            entity_type: event_entity::EXTERNAL,
            entity_metadata: Some(crate::model::EventMetadata { location: Some("Here".into()) }),
            scheduled_end_time: Some((start + chrono::Duration::hours(2)).to_rfc3339()),
            image: Some("h".into()),
            recurrence_rule: Some(rule.clone()),
            ..Default::default()
        };
        let e = Editor::new(Id(1), Some(&ev), now());
        assert_eq!((e.event_id, e.kind, e.location.as_str(), e.had_cover), (Some(Id(5)), event_entity::EXTERNAL, "Here", true));
        let d = e.draft(now()).unwrap();
        assert_eq!((d.start, d.repeat, d.cover), (start.with_timezone(&Utc), Some(rule), Cover::Keep), "a rule the form cannot make is sent back unchanged");
        let mut e = e;
        e.repeat = Repeat::Weekly;
        assert_eq!(e.draft(now()).unwrap().repeat.unwrap().frequency, 2);
    }
}
