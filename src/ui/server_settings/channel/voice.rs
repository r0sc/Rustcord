//! Edit Channel > Overview of voice and stage channels: bitrate, user limit, video quality and
//! region override. Drafts live in the page's `ChannelPatch`, saved by the page's one Save (one
//! PATCH).

use super::*;
use crate::model::{Channel, MAX_VOICE_LIMIT, MIN_VOICE_BITRATE, max_voice_bitrate};

/// The 64 kbit/s a channel without a bitrate runs at.
const DEFAULT_BITRATE: u32 = 64_000;
const QUALITY: [(u32, &str); 2] = [(1, "Auto"), (2, "720p")];
/// Region ids Discord's voice servers use: the list until `GET /voice/regions` has answered (a
/// channel on an unlisted region still shows its id).
const REGIONS: [(&str, &str); 14] = [
    ("brazil", "Brazil"),
    ("hongkong", "Hong Kong"),
    ("india", "India"),
    ("japan", "Japan"),
    ("rotterdam", "Rotterdam"),
    ("russia", "Russia"),
    ("singapore", "Singapore"),
    ("southafrica", "South Africa"),
    ("south-korea", "South Korea"),
    ("sydney", "Sydney"),
    ("us-central", "US Central"),
    ("us-east", "US East"),
    ("us-south", "US South"),
    ("us-west", "US West"),
];

/// The regions to offer: Discord's answer, else the fixed list.
fn regions() -> Vec<(String, String)> {
    crate::api::guild_admin::voice_regions_known().unwrap_or_else(|| REGIONS.iter().map(|r| (r.0.to_owned(), r.1.to_owned())).collect())
}

/// A region's name; an id the list lacks is shown as it is.
fn region_name(id: Option<&str>) -> String {
    match id {
        None => "Automatic".to_owned(),
        Some(id) => regions().into_iter().find(|r| r.0 == id).map_or_else(|| id.to_owned(), |r| r.1),
    }
}

/// The bitrate slider's upper end in kbit/s: the boost tier's cap, or the saved value when a
/// lost boost left the channel above it.
fn bitrate_top(tier: u8, saved: u32) -> u32 {
    max_voice_bitrate(tier).max(saved) / 1000
}

pub(super) fn rows(ui: &mut egui::Ui, theme: &crate::theme::Theme, ch: &Channel, tier: u8, s: &mut ServerSettingsUi, can: bool) -> bool {
    // As wide as the dropdowns under it (the value box takes the rest).
    ui.spacing_mut().slider_width = (ui.available_width().min(400.0) - 90.0).max(120.0);
    if ch.kind == ct::GUILD_VOICE {
        let saved = ch.bitrate.unwrap_or(DEFAULT_BITRATE);
        let mut kbps = s.channel.bitrate.unwrap_or(saved) / 1000;
        field_label(ui, theme, "Bitrate");
        let top = bitrate_top(tier, saved);
        let slider = egui::Slider::new(&mut kbps, MIN_VOICE_BITRATE / 1000..=top).suffix(" kbps").integer();
        if ui.add_enabled(can, slider).on_hover_text("Higher sounds better and uses more data").changed() {
            set(&mut s.channel.bitrate, saved, kbps * 1000);
        }
        let more = if tier < 3 { " Server boosts raise the limit." } else { "" };
        hint(ui, theme, &format!("Up to {} kbps for this server.{more}", max_voice_bitrate(tier) / 1000));

        let saved = ch.user_limit.unwrap_or(0);
        let mut limit = s.channel.user_limit.unwrap_or(saved);
        field_label(ui, theme, "User limit");
        let slider = egui::Slider::new(&mut limit, 0..=MAX_VOICE_LIMIT).custom_formatter(|v, _| if v == 0.0 { "No limit".to_owned() } else { format!("{v}") });
        if ui.add_enabled(can, slider).on_hover_text("Moderators can still move people in").changed() {
            set(&mut s.channel.user_limit, saved, limit);
        }
        hint(ui, theme, "How many people can be in the channel at once.");

        field_label(ui, theme, "Video quality");
        let saved = u32::from(ch.video_quality_mode.unwrap_or(1));
        let mut v = s.channel.video_quality_mode.map_or(saved, u32::from);
        if ui.add_enabled_ui(can, |ui| choice(ui, "rc_video_quality", &mut v, &QUALITY)).inner {
            set(&mut s.channel.video_quality_mode, ch.video_quality_mode.unwrap_or(1), v as u8);
        }
        hint(ui, theme, "Auto picks what each person's connection handles. 720p asks everyone for full quality.");
    }
    field_label(ui, theme, "Region override");
    let saved = ch.rtc_region.clone();
    let chosen = s.channel.rtc_region.clone().unwrap_or_else(|| saved.clone());
    let mut pick = None;
    let all = regions();
    let opened = ui.add_enabled_ui(can, |ui| {
        egui::ComboBox::from_id_salt("rc_rtc_region").selected_text(region_name(chosen.as_deref())).width(ui.available_width().min(400.0)).icon(super::super::super::user_settings::combo_icon).show_ui(ui, |ui| {
            let listed = chosen.as_deref().is_some_and(|c| all.iter().all(|r| r.0 != c));
            let others = listed.then(|| chosen.clone());
            for r in std::iter::once(None).chain(others).chain(all.iter().map(|r| Some(r.0.clone()))) {
                if ui.selectable_label(chosen == r, region_name(r.as_deref())).clicked() {
                    pick = Some(r);
                }
            }
        })
        .response
    });
    let opened = opened.inner.clicked();
    if let Some(r) = pick {
        set(&mut s.channel.rtc_region, saved, r);
    }
    hint(ui, theme, "Automatic picks the closest server to whoever joins first.");
    // The list opened: asks Discord for its regions, once per run (a failure keeps the fixed list).
    opened && !ASKED.swap(true, std::sync::atomic::Ordering::Relaxed)
}

static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slider_ends_at_the_tier_cap_or_the_saved_value() {
        assert_eq!(bitrate_top(0, 64_000), 96);
        assert_eq!(bitrate_top(2, 64_000), 256);
        assert_eq!(bitrate_top(1, 256_000), 256, "a lost boost keeps the saved value reachable");
    }

    #[test]
    fn regions_are_named_and_unknown_ids_kept() {
        assert_eq!(region_name(None), "Automatic");
        assert_eq!(region_name(Some("us-west")), "US West");
        assert_eq!(region_name(Some("mars")), "mars");
    }
}
