//! Server settings > Server boost: the server's boost level, how many boosts it has and what each
//! level unlocks, with the way to the next one. Every member may open it (the channel list's
//! boost bar and the server menu lead here); it reads the server as the gateway gave it, nothing
//! is asked. Boosting itself stays on Discord's page (a link, no payment in Rustcord).
//!
//! The boost bar above the channel list is drawn from `bar_shown` / `progress`: the bar is a
//! per-server switch (`premium_progress_bar_enabled`, Overview), and the gateway guild does not
//! carry it, so it is noted here whenever a page reads the server's settings.

use super::*;
use crate::api::guild_admin::{soundboard_slots, sticker_slots};
use crate::theme::Theme;
use std::sync::{LazyLock, Mutex, PoisonError};

/// Boosts a server needs for level 1, 2 and 3.
pub(in crate::ui) const NEEDED: [u32; 3] = [2, 7, 14];

/// The level after `tier` and the boosts it takes in all; None at the top.
fn next_goal(tier: u8) -> Option<(u8, u32)> {
    NEEDED.get(usize::from(tier)).map(|&n| (tier + 1, n))
}

/// How far the server is to its next level, 0 to 1 (1 at the top), and the words for it.
pub(in crate::ui) fn progress(tier: u8, boosts: u32) -> (f32, String) {
    let tier = tier.min(3);
    match next_goal(tier) {
        None => (1.0, plural(boosts, "boost")),
        Some((level, goal)) => ((boosts as f32 / goal as f32).clamp(0.0, 1.0), format!("{boosts}/{goal} boosts to level {level}")),
    }
}

fn plural(n: u32, noun: &str) -> String {
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}

/// Servers whose boost bar is switched on, as the settings last said.
static BAR: LazyLock<Mutex<std::collections::HashMap<Id, bool>>> = LazyLock::new(Default::default);

/// A page read the server's settings: remember its boost bar switch.
pub(in crate::ui) fn note_bar(guild_id: Id, on: bool) {
    BAR.lock().unwrap_or_else(PoisonError::into_inner).insert(guild_id, on);
}

/// Whether the channel list shows this server's boost bar. Unknown until a page read the
/// settings (the gateway doesn't send it); the offline demo has no settings to read and shows it.
pub(in crate::ui) fn bar_shown(guild_id: Id) -> bool {
    BAR.lock().unwrap_or_else(PoisonError::into_inner).get(&guild_id).copied().unwrap_or_else(crate::config::offline_mode)
}

/// What each level adds, as Discord lists it. Slots come from the same tables the Emoji,
/// Stickers and Soundboard pages count with.
fn perks(level: u8) -> Vec<String> {
    let emoji = [50, 100, 150, 250][usize::from(level.min(3))];
    let slots = |what: &str, n: usize| format!("{n} {what} slots");
    match level {
        1 => vec![
            slots("emoji", emoji),
            slots("sticker", sticker_slots(1, &[])),
            slots("soundboard", soundboard_slots(1, &[])),
            "128 kbps audio quality".into(),
            "Go Live at 60 frames per second".into(),
            "Animated server icon".into(),
            "Server invite background".into(),
        ],
        2 => vec![
            slots("emoji", emoji),
            slots("sticker", sticker_slots(2, &[])),
            slots("soundboard", soundboard_slots(2, &[])),
            "256 kbps audio quality".into(),
            "Go Live in 1080p".into(),
            "Server banner".into(),
            "Role icons".into(),
            "50 MB upload limit".into(),
        ],
        _ => vec![
            slots("emoji", emoji),
            slots("sticker", sticker_slots(3, &[])),
            slots("soundboard", soundboard_slots(3, &[])),
            "384 kbps audio quality".into(),
            "Animated server banner".into(),
            "Custom invite link".into(),
            "100 MB upload limit".into(),
        ],
    }
}

/// Where Discord's own page for boosting this server is: its web app, on this server.
fn boost_link(guild_id: Id) -> String {
    format!("https://discord.com/channels/{guild_id}")
}

const FAQ: &str = "https://support.discord.com/hc/en-us/articles/360028038352-Server-Boosting-FAQ";

/// The summary: the level's mark, the count, the bar and the words under it.
fn summary(ui: &mut egui::Ui, theme: &Theme, tier: u8, boosts: u32) {
    let pal = Pal::new(theme);
    let (frac, words) = progress(tier, boosts);
    let icon = match tier {
        1 => Icon::BoostTier1,
        2 => Icon::BoostTier2,
        3 => Icon::BoostTier3,
        _ => Icon::Boost,
    };
    let title = if tier == 0 { "No level yet".to_owned() } else { format!("Level {tier}") };
    egui::Frame::new().fill(pal.tk.raised).corner_radius(pal.card_radius()).stroke(Stroke::new(1.0, pal.tk.rule)).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            icons::paint(ui.painter(), icon, r, pal.tk.accent_ink, pal.tk.raised);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).font(super::super::semibold(pal.heading())).color(pal.text));
                ui.label(RichText::new(plural(boosts, "boost")).size(pal.meta()).color(pal.muted));
            });
        });
        ui.add_space(12.0);
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        ui.painter().rect_filled(bar, 3.0, pal.tk.edge.gamma_multiply(0.5));
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 3.0, pal.tk.accent);
        ui.add_space(6.0);
        ui.label(RichText::new(if next_goal(tier.min(3)).is_some() { words } else { "This server has reached the highest level.".to_owned() }).size(pal.meta()).color(pal.muted));
    });
}

/// One level: its name and the boosts it takes, then its perks with a check once unlocked.
fn level_card(ui: &mut egui::Ui, pal: &Pal, level: u8, tier: u8) {
    let open = tier >= level;
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Level {level}")).font(super::super::semibold(pal.ui())).color(if open { pal.text } else { pal.muted }));
        ui.label(RichText::new(plural(NEEDED[usize::from(level - 1)], "boost")).size(pal.meta()).color(pal.muted));
    });
    ui.add_space(4.0);
    for text in perks(level) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            if open {
                icons::paint(ui.painter(), Icon::Check, r, pal.tk.positive_text, Color32::TRANSPARENT);
            } else {
                icons::paint(ui.painter(), Icon::Lock, r, pal.muted.gamma_multiply(0.7), Color32::TRANSPARENT);
            }
            ui.label(RichText::new(text).color(if open { pal.text } else { pal.muted }));
        });
    }
}

pub(super) fn boost(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let Some(g) = cx.state.guild(guild_id) else { return };
    let (tier, boosts) = (g.premium_tier.min(3), g.premium_subscription_count);
    page_title(ui, theme, "Server boost");
    hint(ui, theme, "Boosts from members unlock perks for the whole server.");
    ui.add_space(8.0);
    summary(ui, theme, tier, boosts);
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let link = button(ui, &pal, Btn::Primary, "Boost on Discord", true).on_hover_text("Opens Discord's own page: boosting is bought and applied there").clicked();
        if link {
            ui.ctx().open_url(egui::OpenUrl::new_tab(boost_link(guild_id)));
        }
        if button(ui, &pal, Btn::Secondary, "How boosts work", true).on_hover_text("Opens Discord's help article").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(FAQ));
        }
    });
    section(ui, theme, "Perks by level");
    for level in 1..=3 {
        level_card(ui, &pal, level, tier);
    }
    ui.add_space(24.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_runs_to_the_next_level() {
        assert_eq!(next_goal(0), Some((1, 2)));
        assert_eq!(next_goal(2), Some((3, 14)));
        assert_eq!(next_goal(3), None);
        let (f, words) = progress(2, 9);
        assert!((f - 9.0 / 14.0).abs() < 1e-6 && words == "9/14 boosts to level 3", "{f} {words}");
        assert_eq!(progress(3, 20), (1.0, "20 boosts".into()));
        assert_eq!(progress(1, 0).0, 0.0, "a level held by the grace period has no boosts toward the next");
        assert_eq!(progress(0, 5).0, 1.0, "more boosts than the goal fill the bar, not overflow it");
    }

    #[test]
    fn each_level_lists_its_slots_from_the_page_tables() {
        assert_eq!(perks(1)[0], "100 emoji slots");
        assert_eq!(perks(2)[1], "30 sticker slots");
        assert_eq!(perks(3)[2], "48 soundboard slots");
    }

    #[test]
    fn the_bar_follows_what_the_settings_said() {
        let g = Id(9_990_001);
        note_bar(g, true);
        assert!(bar_shown(g));
        note_bar(g, false);
        assert!(!bar_shown(g));
        assert!(!bar_shown(Id(9_990_002)) || crate::config::offline_mode());
    }
}
