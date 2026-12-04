//! Clean up servers: when each server was last opened on this device (`last_opened.toml` next
//! to settings.toml) and the rules for the list of servers not opened lately. Local only: nothing
//! here is sent to Discord. The modal is `ui/cleanup.rs`.

use crate::model::Id;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const DAY: i64 = 86_400;
/// Writes are at least this far apart.
const EVERY: Duration = Duration::from_secs(60);

/// How long a server must have gone unopened to be listed.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Window {
    TwoWeeks,
    #[default]
    Month,
    ThreeMonths,
}

impl Window {
    pub const ALL: [(Window, &'static str); 3] = [(Window::TwoWeeks, "2 weeks"), (Window::Month, "1 month"), (Window::ThreeMonths, "3 months")];

    fn days(self) -> i64 {
        match self {
            Window::TwoWeeks => 14,
            Window::Month => 30,
            Window::ThreeMonths => 90,
        }
    }

    /// For the empty list: "Every server was opened within the last month."
    pub fn phrase(self) -> &'static str {
        match self {
            Window::TwoWeeks => "the last 2 weeks",
            Window::Month => "the last month",
            Window::ThreeMonths => "the last 3 months",
        }
    }
}

/// Unix seconds each server was last opened (selected), and when tracking began: a server not
/// opened since then counts as opened that day.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastOpened {
    tracking_since: i64,
    opened: HashMap<String, i64>,
    #[serde(skip)]
    current: Option<Id>,
    #[serde(skip)]
    saved: Option<Instant>,
    #[serde(skip)]
    dirty: bool,
    /// Test data (`seed`): never written.
    #[serde(skip)]
    frozen: bool,
}

fn file() -> std::path::PathBuf {
    crate::config::paths().config_dir.join("last_opened.toml")
}

impl LastOpened {
    /// The saved times; with no usable file tracking begins `now`.
    pub fn load(now: i64) -> Self {
        crate::config::read_toml::<Self>(&file()).filter(|l| l.tracking_since > 0).unwrap_or(Self { tracking_since: now, dirty: true, ..Default::default() })
    }

    /// Call each frame with the open server. A change of server is noted at once; the file is
    /// written at most once a minute, and the open server's time moves on with it.
    pub fn tick(&mut self, selected: Option<Id>, now: i64) {
        let due = self.saved.is_none_or(|t| t.elapsed() >= EVERY);
        if selected != self.current || due {
            self.current = selected;
            self.touch_current(now);
        }
        if due {
            self.save();
        }
    }

    /// On exit: the open server's time, then the file.
    pub fn flush(&mut self, now: i64) {
        self.touch_current(now);
        self.save();
    }

    fn touch_current(&mut self, now: i64) {
        if let Some(g) = self.current
            && self.opened.insert(g.0.to_string(), now) != Some(now)
        {
            self.dirty = true;
        }
    }

    fn save(&mut self) {
        self.saved = Some(Instant::now());
        if !self.dirty || self.frozen {
            return;
        }
        match crate::config::write_toml(&file(), self) {
            Ok(()) => self.dirty = false,
            Err(e) => eprintln!("rustcord: could not save last_opened.toml: {e}"),
        }
    }

    /// The servers not opened for `window` before `now`, oldest first, each with when it was last
    /// opened (None: not since tracking began).
    pub fn stale(&self, guilds: &[Id], window: Window, now: i64) -> Vec<(Id, Option<i64>)> {
        let mut out: Vec<(Id, Option<i64>)> = guilds.iter().map(|g| (*g, self.opened.get(&g.0.to_string()).copied())).collect();
        let at = |(_, last): &(Id, Option<i64>)| last.unwrap_or(self.tracking_since);
        out.retain(|e| at(e) <= now - window.days() * DAY);
        out.sort_by_key(|e| (at(e), e.0));
        out
    }

    /// A row's second line: "Last opened 7 weeks ago" or "Not opened since 4 Dec".
    pub fn line(&self, last: Option<i64>, now: i64) -> String {
        match last {
            Some(t) => format!("Last opened {}", ago(now - t)),
            None => {
                let day = chrono::DateTime::from_timestamp(self.tracking_since, 0).map(|d| d.with_timezone(&chrono::Local).format("%-d %b").to_string());
                format!("Not opened since {}", day.unwrap_or_default())
            }
        }
    }

    /// Test hook `RUSTCORD_DEMO_LAST_OPENED=1` (offline only, nothing written): tracking began 50
    /// days ago, every seventh server was never opened, the rest were opened 3, 6, 9, ... days ago.
    pub fn seed(&mut self, guilds: &[Id], now: i64) {
        self.tracking_since = now - 50 * DAY;
        self.opened = guilds.iter().enumerate().filter(|(i, _)| i % 7 != 0).map(|(i, g)| (g.0.to_string(), now - (3 + 3 * i as i64) * DAY)).collect();
        self.frozen = true;
    }
}

/// "today", "3 days ago", "7 weeks ago", "4 months ago" for an age in seconds.
pub fn ago(secs: i64) -> String {
    let days = secs.max(0) / DAY;
    let (n, unit) = match days {
        0 => return "today".to_owned(),
        1..=6 => (days, "day"),
        7..=59 => (days / 7, "week"),
        _ => (days / 30, "month"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn opened(days_ago: &[(u64, i64)], since_days_ago: i64) -> LastOpened {
        LastOpened { tracking_since: NOW - since_days_ago * DAY, opened: days_ago.iter().map(|(g, d)| (g.to_string(), NOW - d * DAY)).collect(), ..Default::default() }
    }

    #[test]
    fn ages_read_in_days_weeks_and_months() {
        let days = |d: i64| ago(d * DAY + 5);
        assert_eq!([days(0), days(1), days(6), days(7), days(49), days(59), days(60), days(95)], ["today", "1 day ago", "6 days ago", "1 week ago", "7 weeks ago", "8 weeks ago", "2 months ago", "3 months ago"]);
        assert_eq!(ago(-5), "today");
    }

    #[test]
    fn the_list_is_oldest_first_and_follows_the_window() {
        // Tracking began 100 days ago; 1 never opened, 2 and 3 opened 20 and 50 days ago, 4 yesterday.
        let l = opened(&[(2, 20), (3, 50), (4, 1)], 100);
        let ids = [Id(1), Id(2), Id(3), Id(4)];
        let got = |w| l.stale(&ids, w, NOW).into_iter().map(|(g, _)| g.0).collect::<Vec<_>>();
        assert_eq!(got(Window::TwoWeeks), [1, 3, 2]);
        assert_eq!(got(Window::Month), [1, 3]);
        assert_eq!(got(Window::ThreeMonths), [1], "a server never opened is as old as the tracking");
        assert_eq!(l.stale(&ids, Window::Month, NOW)[1].1, Some(NOW - 50 * DAY));
    }

    #[test]
    fn nothing_is_old_before_the_tracking_is() {
        let l = opened(&[], 3);
        assert!(l.stale(&[Id(1)], Window::TwoWeeks, NOW).is_empty());
    }

    #[test]
    fn the_second_line_says_when() {
        let l = opened(&[], 40);
        assert_eq!(l.line(Some(NOW - 49 * DAY), NOW), "Last opened 7 weeks ago");
        assert!(l.line(None, NOW).starts_with("Not opened since "));
    }

    #[test]
    fn a_change_of_server_is_noted_and_the_file_round_trips() {
        let mut l = opened(&[], 5);
        l.frozen = true;
        l.tick(Some(Id(7)), NOW);
        l.tick(None, NOW + 1);
        assert_eq!(l.opened["7"], NOW, "the server left keeps the time it was open");
        let back: LastOpened = toml::from_str(&toml::to_string_pretty(&l).unwrap()).unwrap();
        assert_eq!((back.tracking_since, back.opened), (l.tracking_since, l.opened));
        assert_eq!(toml::from_str::<LastOpened>("").unwrap().tracking_since, 0, "an empty file is no tracking");
    }
}
