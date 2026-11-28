//! Scheduled events (`GET /guilds/{g}/scheduled-events`, GUILD_SCHEDULED_EVENT_*): the object, its
//! recurrence rule and the six repeat choices Discord's event dialog offers.

use super::{Id, User, null_default};
use chrono::{DateTime, Datelike, Local, Utc, Weekday};
use serde::{Deserialize, Serialize};

/// `status`: scheduled, running, finished, cancelled (the last two leave the list).
pub mod event_status {
    pub const SCHEDULED: u8 = 1;
    pub const ACTIVE: u8 = 2;
    pub const COMPLETED: u8 = 3;
}

/// `entity_type`: where the event takes place.
pub mod event_entity {
    pub const STAGE: u8 = 1;
    pub const VOICE: u8 = 2;
    pub const EXTERNAL: u8 = 3;
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct EventMetadata {
    pub location: Option<String>,
}

/// My answer to an event (`user_rsvp`, user accounts only).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct EventRsvp {
    pub user_id: Id,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ScheduledEvent {
    pub id: Id,
    pub guild_id: Id,
    /// The stage or voice channel; None for an event somewhere else.
    pub channel_id: Option<Id>,
    pub creator_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub description: Option<String>,
    /// ISO 8601.
    #[serde(deserialize_with = "null_default")]
    pub scheduled_start_time: String,
    pub scheduled_end_time: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub status: u8,
    #[serde(deserialize_with = "null_default")]
    pub entity_type: u8,
    pub entity_metadata: Option<EventMetadata>,
    /// How many are interested (only when asked for with `with_user_count`).
    #[serde(deserialize_with = "null_default")]
    pub user_count: u32,
    /// Cover image hash.
    pub image: Option<String>,
    pub creator: Option<User>,
    pub recurrence_rule: Option<Recurrence>,
    /// Present when I am interested (unverified on the wire; the UI also follows my own clicks).
    pub user_rsvp: Option<EventRsvp>,
}

impl ScheduledEvent {
    pub fn start(&self) -> Option<DateTime<Utc>> {
        parse_time(&self.scheduled_start_time)
    }

    pub fn end(&self) -> Option<DateTime<Utc>> {
        self.scheduled_end_time.as_deref().and_then(parse_time)
    }

    pub fn is_active(&self) -> bool {
        self.status == event_status::ACTIVE
    }

    /// Still on the list: not finished and not cancelled.
    pub fn is_open(&self) -> bool {
        matches!(self.status, event_status::SCHEDULED | event_status::ACTIVE)
    }

    pub fn location(&self) -> Option<&str> {
        self.entity_metadata.as_ref()?.location.as_deref().filter(|l| !l.is_empty())
    }

    /// The cover image on the CDN.
    pub fn cover_url(&self, size: u32) -> Option<String> {
        let hash = self.image.as_deref().filter(|h| !h.is_empty())?;
        Some(format!("https://cdn.discordapp.com/guild-events/{}/{hash}.png?size={size}", self.id))
    }
}

pub fn parse_time(iso: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(iso).ok().map(|t| t.with_timezone(&Utc))
}

/// Open events, running ones first, then by start time.
pub fn sort_events(list: &mut [ScheduledEvent]) {
    list.sort_by_key(|e| (!e.is_active(), e.start(), e.id));
}

/// One `by_n_weekday` entry: the n-th (1..=5) weekday of the month.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct NthWeekday {
    pub n: u8,
    pub day: u8,
}

/// `recurrence_rule`. Frequencies: 0 yearly, 1 monthly, 2 weekly, 3 daily; weekdays count from
/// Monday = 0.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Recurrence {
    #[serde(deserialize_with = "null_default")]
    pub start: String,
    pub end: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub frequency: u8,
    #[serde(deserialize_with = "null_default")]
    pub interval: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_weekday: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_n_weekday: Option<Vec<NthWeekday>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_month: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_month_day: Option<Vec<u8>>,
    pub count: Option<u32>,
}

/// The repeat choices of the event dialog (the only rules Discord accepts).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Never,
    Weekly,
    EveryOtherWeek,
    Monthly,
    Yearly,
    Weekdays,
}

impl Repeat {
    pub const ALL: [Repeat; 6] = [Repeat::Never, Repeat::Weekly, Repeat::EveryOtherWeek, Repeat::Monthly, Repeat::Yearly, Repeat::Weekdays];

    /// "Weekly on Monday" for an event starting at `start`.
    pub fn label(self, start: DateTime<Local>) -> String {
        let day = weekday_name(start.weekday());
        match self {
            Repeat::Never => "Does not repeat".to_owned(),
            Repeat::Weekly => format!("Weekly on {day}"),
            Repeat::EveryOtherWeek => format!("Every other week on {day}"),
            Repeat::Monthly => format!("Monthly on the {} {day}", ordinal(nth_of_month(start.day()))),
            Repeat::Yearly => format!("Annually on {}", start.format("%B %-d")),
            Repeat::Weekdays => "Every weekday (Monday to Friday)".to_owned(),
        }
    }

    /// The rule sent with the event; None = a single event.
    pub fn rule(self, start: DateTime<Local>) -> Option<Recurrence> {
        let weekday = u8::try_from(start.weekday().num_days_from_monday()).unwrap_or(0);
        let base = Recurrence { start: start.with_timezone(&Utc).to_rfc3339_opts(chrono::SecondsFormat::Secs, true), interval: 1, ..Default::default() };
        Some(match self {
            Repeat::Never => return None,
            Repeat::Weekly => Recurrence { frequency: 2, by_weekday: Some(vec![weekday]), ..base },
            Repeat::EveryOtherWeek => Recurrence { frequency: 2, interval: 2, by_weekday: Some(vec![weekday]), ..base },
            Repeat::Monthly => Recurrence { frequency: 1, by_n_weekday: Some(vec![NthWeekday { n: nth_of_month(start.day()), day: weekday }]), ..base },
            Repeat::Yearly => Recurrence {
                frequency: 0,
                by_month: Some(vec![u8::try_from(start.month()).unwrap_or(1)]),
                by_month_day: Some(vec![u8::try_from(start.day()).unwrap_or(1)]),
                ..base
            },
            Repeat::Weekdays => Recurrence { frequency: 3, by_weekday: Some(vec![0, 1, 2, 3, 4]), ..base },
        })
    }

    /// Which choice a rule is (None for a rule this dialog can't make, e.g. one set in the app).
    pub fn of(rule: Option<&Recurrence>) -> Option<Repeat> {
        let Some(r) = rule else { return Some(Repeat::Never) };
        let days = r.by_weekday.as_deref().unwrap_or_default();
        match (r.frequency, r.interval.max(1)) {
            (2, 1) if days.len() == 1 => Some(Repeat::Weekly),
            (2, 2) if days.len() == 1 => Some(Repeat::EveryOtherWeek),
            (1, 1) if r.by_n_weekday.as_ref().is_some_and(|n| n.len() == 1) => Some(Repeat::Monthly),
            (0, 1) => Some(Repeat::Yearly),
            (3, 1) if days == [0, 1, 2, 3, 4] => Some(Repeat::Weekdays),
            _ => None,
        }
    }
}

/// The text of an event's repeat rule ("Weekly on Monday"), or "Repeats" for one the dialog can't make.
pub fn repeat_text(rule: &Recurrence, start: DateTime<Local>) -> String {
    Repeat::of(Some(rule)).map_or_else(|| "Repeats".to_owned(), |r| r.label(start))
}

/// 1..=5: which of its weekday this day of the month is.
fn nth_of_month(day: u32) -> u8 {
    u8::try_from(day.saturating_sub(1) / 7 + 1).unwrap_or(5).min(5)
}

fn ordinal(n: u8) -> &'static str {
    ["first", "second", "third", "fourth", "fifth"][usize::from(n.clamp(1, 5)) - 1]
}

pub fn weekday_name(d: Weekday) -> &'static str {
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][d.num_days_from_monday() as usize]
}

/// A local date and time as an instant (None in the hour a clock change skips).
pub fn local_time(date: chrono::NaiveDate, hour: u32, minute: u32) -> Option<DateTime<Local>> {
    use chrono::TimeZone;
    Local.from_local_datetime(&date.and_hms_opt(hour, minute, 0)?).earliest()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[{"id":"5","guild_id":"1","channel_id":null,"creator_id":"9","name":"Game night","description":null,
        "scheduled_start_time":"2026-12-05T19:30:00.000000+00:00","scheduled_end_time":null,"status":1,"entity_type":3,
        "entity_metadata":{"location":"Town hall"},"user_count":12,"image":"abc",
        "creator":{"id":"9","username":"host"},"recurrence_rule":{"start":"2026-12-05T19:30:00+00:00","end":null,"frequency":2,"interval":1,"by_weekday":[5],"by_n_weekday":null,"by_month":null,"by_month_day":null,"count":null}},
        {"id":"6","guild_id":"1","name":"x","status":null}]"#;

    #[test]
    fn an_event_list_parses_with_missing_and_null_fields() {
        let l: Vec<ScheduledEvent> = serde_json::from_str(LIST).unwrap();
        let e = &l[0];
        assert_eq!((e.id, e.channel_id, e.user_count, e.location()), (Id(5), None, 12, Some("Town hall")));
        assert_eq!(e.start().unwrap().to_rfc3339(), "2026-12-05T19:30:00+00:00");
        assert_eq!(e.cover_url(600).as_deref(), Some("https://cdn.discordapp.com/guild-events/5/abc.png?size=600"));
        assert_eq!(e.creator.as_ref().unwrap().username, "host");
        assert_eq!(Repeat::of(e.recurrence_rule.as_ref()), Some(Repeat::Weekly));
        assert!(!l[1].is_open() && l[1].start().is_none() && l[1].location().is_none());
    }

    #[test]
    fn running_events_sort_first_then_by_start() {
        let ev = |id, status, start: &str| ScheduledEvent { id: Id(id), status, scheduled_start_time: start.into(), ..Default::default() };
        let mut l = vec![ev(1, 1, "2026-12-09T10:00:00Z"), ev(2, 1, "2026-12-07T10:00:00Z"), ev(3, 2, "2026-12-10T10:00:00Z")];
        sort_events(&mut l);
        assert_eq!(l.iter().map(|e| e.id.0).collect::<Vec<_>>(), [3, 2, 1]);
    }

    #[test]
    fn the_repeat_choices_make_the_rules_discord_takes() {
        // Saturday 2026-12-05 (the first Saturday of the month) at 19:30.
        let start = local_time(chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(), 19, 30).unwrap();
        assert!(Repeat::Never.rule(start).is_none());
        let weekly = Repeat::Weekly.rule(start).unwrap();
        assert_eq!((weekly.frequency, weekly.interval, weekly.by_weekday.as_deref()), (2, 1, Some(&[5][..])));
        assert_eq!(Repeat::EveryOtherWeek.rule(start).unwrap().interval, 2);
        let monthly = Repeat::Monthly.rule(start).unwrap();
        assert_eq!(monthly.by_n_weekday, Some(vec![NthWeekday { n: 1, day: 5 }]));
        let yearly = Repeat::Yearly.rule(start).unwrap();
        assert_eq!((yearly.by_month, yearly.by_month_day), (Some(vec![12]), Some(vec![5])));
        assert_eq!(Repeat::Weekdays.rule(start).unwrap().by_weekday, Some(vec![0, 1, 2, 3, 4]));
        for r in Repeat::ALL {
            assert_eq!(Repeat::of(r.rule(start).as_ref()), Some(r), "{r:?} round trip");
        }
        assert_eq!(Repeat::Monthly.label(start), "Monthly on the first Saturday");
        assert_eq!(Repeat::Yearly.label(start), "Annually on December 5");
        assert_eq!(Repeat::Weekly.label(start), "Weekly on Saturday");
        let odd = Recurrence { frequency: 3, interval: 3, ..Default::default() };
        assert_eq!(Repeat::of(Some(&odd)), None);
        assert_eq!(repeat_text(&odd, start), "Repeats");
    }

    #[test]
    fn the_nth_weekday_counts_in_sevens_up_to_five() {
        assert_eq!([1, 7, 8, 14, 15, 28, 29, 31].map(nth_of_month), [1, 1, 2, 2, 3, 4, 5, 5]);
    }

    #[test]
    fn a_rule_leaves_out_the_fields_it_does_not_use() {
        let r = Repeat::Weekdays.rule(local_time(chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(), 8, 0).unwrap()).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!((v["frequency"].as_u64(), v["interval"].as_u64()), (Some(3), Some(1)));
        assert!(v["by_weekday"].is_array() && v.get("by_month").is_none());
    }
}
