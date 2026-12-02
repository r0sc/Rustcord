//! Safety setup, below the verification level and the media filter: Security actions (pause
//! invites, pause direct messages between members, each for a chosen time and ended early with
//! one click) and Activity alerts (when Discord last saw a raid or DM spam). Each button is one
//! request (`CommunityCommand::Incident`, Manage Server); the answer is read back from
//! `GET /guilds/{g}` (`incidents_data`), which also says until when a pause lasts.

use super::*;
use super::overview::{channel_combo, channels_of};
use crate::api::community::{Pause, RAID_ALERTS_OFF};
use crate::backend::{CommunityCommand, Reply};
use crate::model::Incidents;
use chrono::{DateTime, Utc};

/// How long a pause can run: the choices of its menu (Discord takes at most 24 hours).
const DURATIONS: [(u32, &str); 3] = [(3600, "1 hour"), (21_600, "6 hours"), (86_400, "24 hours")];

/// The two things that can be paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Invites,
    Dms,
}

#[derive(Debug, Default)]
pub(super) struct State {
    /// The length picked for each row (index into `DURATIONS`).
    pick: [usize; 2],
    /// The request on its way and what it failed with.
    pending: Option<Reply>,
    failed: Option<String>,
    /// The settings as they stood when an answer landed: on show, controls off, until the re-read lands
    /// (a second click on a stale control would send the same request again).
    stale: Option<Snapshot>,
    /// Offline only: the sample after clicks (no backend answers).
    demo: Option<Incidents>,
    /// Offline only: the raid alerts switch and channel after clicks.
    demo_raid: Option<(bool, Option<Id>)>,
}

/// What the page needs of the server's settings.
#[derive(Debug, Clone)]
struct Snapshot {
    incidents: Incidents,
    features: Vec<String>,
    alerts_channel: Option<Id>,
}

/// The pauses to send when `row` is clicked: it becomes `change` (None = ended), the other row
/// keeps its end while it still runs.
fn pauses(now: DateTime<Utc>, cur: &Incidents, row: Row, change: Option<u32>) -> (Pause, Pause) {
    let keep = |until: &Option<String>| Incidents::running(until.as_deref(), now).map_or(Pause::Off, |t| Pause::Until(t.to_owned()));
    let new = change.map_or(Pause::Off, Pause::For);
    match row {
        Row::Invites => (new, keep(&cur.dms_disabled_until)),
        Row::Dms => (keep(&cur.invites_disabled_until), new),
    }
}

/// Offline: what the sample says after the same click (the pause ends `secs` from `now`).
fn demo_after(now: DateTime<Utc>, cur: &Incidents, row: Row, change: Option<u32>) -> Incidents {
    let end = change.map(|s| (now + chrono::Duration::seconds(i64::from(s))).to_rfc3339());
    let mut next = cur.clone();
    match row {
        Row::Invites => next.invites_disabled_until = end,
        Row::Dms => next.dms_disabled_until = end,
    }
    next
}

/// Offline sample: invites paused for a while and a raid seen a few minutes ago.
fn demo(now: DateTime<Utc>) -> Incidents {
    let ago = |m: i64| (now - chrono::Duration::minutes(m)).to_rfc3339();
    Incidents { invites_disabled_until: Some((now + chrono::Duration::minutes(47)).to_rfc3339()), dms_disabled_until: None, dm_spam_detected_at: Some(ago(190)), raid_detected_at: Some(ago(12)) }
}

/// One row: the name and what it does on the left; on the right "Paused until …" with an end
/// button, or the length menu with the Pause button. Some(Some(secs)) = pause, Some(None) = end.
fn pause_row(ui: &mut egui::Ui, pal: &Pal, row: Row, (label, tip): (&str, &str), until: Option<&str>, pick: &mut usize, (can, busy): (bool, bool)) -> Option<Option<u32>> {
    let mut out = None;
    let why = (!can).then_some("You need the Manage Server permission.");
    let hint_on = |r: egui::Response| if let Some(w) = why { r.on_disabled_hover_text(w) } else { r };
    egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 12)).show(ui, |ui| {
        egui::Sides::new().height(40.0).shrink_left().show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(label).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                    ui.add(egui::Label::new(RichText::new(tip).size(pal.meta()).color(pal.muted)).truncate()).on_hover_text(tip);
                });
            },
            |ui| match until {
                Some(t) => {
                    if hint_on(button(ui, pal, Btn::Secondary, "End pause", can && !busy)).clicked() {
                        out = Some(None);
                    }
                    ui.label(RichText::new(format!("Paused until {}", crate::ui::format_timestamp(t))).size(pal.meta()).color(pal.muted));
                }
                None => {
                    let name = if row == Row::Invites { "Pause invites" } else { "Pause DMs" };
                    if hint_on(button(ui, pal, Btn::Secondary, name, can && !busy)).clicked() {
                        out = Some(Some(DURATIONS[*pick].0));
                    }
                    ui.add_enabled_ui(can && !busy, |ui| {
                        egui::ComboBox::from_id_salt(("rc_pause_len", row == Row::Dms)).selected_text(DURATIONS[*pick].1).width(100.0).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                            for (i, (_, text)) in DURATIONS.iter().enumerate() {
                                if ui.selectable_label(*pick == i, *text).clicked() {
                                    *pick = i;
                                }
                            }
                        });
                    });
                }
            },
        );
    });
    hairline(ui, pal);
    out
}

/// A click on the raid protection rows.
enum Change {
    Raid(bool),
    Channel(Option<Id>),
}

/// Raid alerts are on unless the server lists the feature that turns them off.
fn raid_alerts_on(features: &[String]) -> bool {
    !features.iter().any(|f| f == RAID_ALERTS_OFF)
}

/// One alert line: what Discord saw and when.
fn alert_line(ui: &mut egui::Ui, pal: &Pal, what: &str, at: Option<&str>) {
    let (text, color) = match at {
        Some(t) => (format!("{what}: {}", crate::ui::format_timestamp(t)), pal.text),
        None => (format!("{what}: none seen"), pal.muted),
    };
    ui.label(RichText::new(text).color(color));
}

/// Security actions and Activity alerts, under the page's own rows.
pub(super) fn actions(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let now = Utc::now();
    let offline = crate::config::offline_mode();
    let snapshot = |state: &AppState| match &state.account.guild_config {
        Some((g, Some(Ok(cfg)))) if *g == guild_id => Some(Snapshot { incidents: cfg.incidents_data.clone().unwrap_or_default(), features: cfg.features.clone(), alerts_channel: cfg.safety_alerts_channel_id }),
        _ => None,
    };
    // The answer of the last request: read the settings again, or show what failed.
    let answer = cx.view.server_settings_ui.safety.pending.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        let stale = snapshot(cx.state).filter(|_| r.is_ok());
        let s = &mut cx.view.server_settings_ui.safety;
        s.pending = None;
        s.failed = r.err();
        s.stale = stale;
        if s.stale.is_some() {
            cx.state.account.guild_config = Some((guild_id, None));
        }
        fetch_config(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let can = CommunityCommand::Incident { guild_id, invites: Pause::Off, dms: Pause::Off, reply: Reply::default() }.check(state).is_ok();
    let known = snapshot(state);
    let waiting = matches!(state.account.guild_config, Some((g, None)) if g == guild_id);
    let channels = channels_of(state, guild_id, &[crate::model::channel_type::GUILD_TEXT, crate::model::channel_type::GUILD_ANNOUNCEMENT]);
    let s = &mut cx.view.server_settings_ui.safety;
    if !waiting {
        s.stale = None;
    }
    let snap = if offline {
        let (off, channel) = s.demo_raid.unwrap_or((false, channels.first().map(|c| c.0)));
        let features = if off { vec![RAID_ALERTS_OFF.to_owned()] } else { Vec::new() };
        Some(Snapshot { incidents: s.demo.clone().unwrap_or_else(|| demo(now)), features, alerts_channel: channel })
    } else {
        known.or_else(|| s.stale.clone())
    };
    let Some(Snapshot { incidents: cur, features, alerts_channel }) = snap else { return };
    let busy = s.pending.is_some() || s.stale.is_some();
    let rows = [
        (Row::Invites, "Pause invites", "Nobody can join through an invite while it's paused.", cur.invites_disabled_until.as_deref()),
        (Row::Dms, "Pause direct messages", "Members who aren't friends can't message each other while it's paused.", cur.dms_disabled_until.as_deref()),
    ];
    section(ui, theme, "Security actions");
    hint(ui, theme, "Slow down a raid or a wave of spam. Each pause ends by itself and can be ended early.");
    let mut click = None;
    for (row, label, tip, until) in rows {
        let running = Incidents::running(until, now);
        let slot = usize::from(row == Row::Dms);
        if let Some(change) = pause_row(ui, &pal, row, (label, tip), running, &mut s.pick[slot], (can, busy)) {
            click = Some((row, change));
        }
    }
    if let Some(why) = &s.failed {
        error_text(ui, theme, why);
    }
    section(ui, theme, "Raid protection");
    let raid_on = raid_alerts_on(&features);
    let mut change = None;
    ui.add_enabled_ui(can && !busy, |ui| {
        if let Some(on) = switch_row(ui, &pal, "Raid alerts", "When Discord suspects a join raid, it posts an alert in the channel below.", raid_on, can && !busy) {
            change = Some(Change::Raid(on));
        }
    });
    field_label(ui, theme, "Alerts channel");
    if let Some(c) = channel_combo(ui, "rc_alerts_channel", alerts_channel, &channels, "No channel", can && !busy && raid_on) {
        change = Some(Change::Channel(c));
    }
    if !raid_on {
        hint(ui, theme, "Turn raid alerts on to choose a channel.");
    }
    section(ui, theme, "Activity alerts");
    hint(ui, theme, "Discord tells moderators when it sees a join raid or a burst of DM spam.");
    ui.add_space(4.0);
    alert_line(ui, &pal, "Last raid alert", cur.raid_detected_at.as_deref());
    alert_line(ui, &pal, "Last DM spam alert", cur.dm_spam_detected_at.as_deref());
    ui.add_space(24.0);
    if let Some(change) = change {
        let reply = Reply::default();
        match change {
            Change::Raid(on) if offline => s.demo_raid = Some((!on, alerts_channel)),
            Change::Channel(c) if offline => s.demo_raid = Some((!raid_on, c)),
            Change::Raid(on) => {
                s.pending = Some(reply.clone());
                s.failed = None;
                cx.cmd.send(Command::Community(CommunityCommand::RaidAlerts { guild_id, on, features, reply }));
            }
            Change::Channel(channel_id) => {
                s.pending = Some(reply.clone());
                s.failed = None;
                cx.cmd.send(Command::Community(CommunityCommand::AlertsChannel { guild_id, channel_id, reply }));
            }
        }
    }
    if let Some((row, change)) = click {
        if offline {
            s.demo = Some(demo_after(now, &cur, row, change));
        } else {
            let (invites, dms) = pauses(now, &cur, row, change);
            let reply = Reply::default();
            s.pending = Some(reply.clone());
            s.failed = None;
            cx.cmd.send(Command::Community(CommunityCommand::Incident { guild_id, invites, dms, reply }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn a_click_changes_its_row_and_keeps_the_other_while_it_runs() {
        let now = at("2026-11-30T12:00:00Z");
        let cur = Incidents { dms_disabled_until: Some("2026-11-30T13:00:00Z".into()), invites_disabled_until: Some("2026-11-30T11:00:00Z".into()), ..Incidents::default() };
        assert_eq!(pauses(now, &cur, Row::Invites, Some(3600)), (Pause::For(3600), Pause::Until("2026-11-30T13:00:00Z".into())));
        assert_eq!(pauses(now, &cur, Row::Dms, None), (Pause::Off, Pause::Off), "the invite pause ended an hour ago: not sent back");
    }

    #[test]
    fn the_sample_follows_a_click_without_a_backend() {
        let now = at("2026-11-30T12:00:00Z");
        let cur = demo(now);
        assert!(Incidents::running(cur.invites_disabled_until.as_deref(), now).is_some());
        let next = demo_after(now, &cur, Row::Invites, None);
        assert!(next.invites_disabled_until.is_none() && next.raid_detected_at == cur.raid_detected_at);
        let next = demo_after(now, &next, Row::Dms, Some(3600));
        assert!(Incidents::running(next.dms_disabled_until.as_deref(), now).is_some());
    }

    #[test]
    fn only_managers_may_pause_or_change_the_raid_alerts() {
        let g = Id(1);
        let all = [
            CommunityCommand::Incident { guild_id: g, invites: Pause::Off, dms: Pause::Off, reply: Reply::default() },
            CommunityCommand::RaidAlerts { guild_id: g, on: true, features: Vec::new(), reply: Reply::default() },
            CommunityCommand::AlertsChannel { guild_id: g, channel_id: None, reply: Reply::default() },
        ];
        assert!(all.iter().all(|c| c.check(&AppState::default()).is_err()));
    }

    #[test]
    fn raid_alerts_are_on_until_the_server_lists_the_off_feature() {
        assert!(raid_alerts_on(&["COMMUNITY".to_owned()]));
        assert!(!raid_alerts_on(&["COMMUNITY".to_owned(), RAID_ALERTS_OFF.to_owned()]));
    }
}
