//! The Overview rows that need the guild object's own settings (`GuildConfig`, fetched when the
//! page opens): the inactive channel and its timeout, the system messages channel with the four
//! message switches, and the boost progress bar. Drafts are fields of the page's `GuildPatch`.

use super::*;
use crate::model::GuildConfig;

/// Inactive timeout choices (seconds) as Discord lists them.
const AFK_TIMEOUTS: [(u32, &str); 5] = [(60, "1 minute"), (300, "5 minutes"), (900, "15 minutes"), (1800, "30 minutes"), (3600, "1 hour")];
/// What the server uses until a timeout is chosen.
const DEFAULT_AFK_TIMEOUT: u32 = 300;

/// `system_channel_flags`: each set bit turns one kind of message OFF.
pub(super) const NO_WELCOME: u64 = 1 << 0;
pub(super) const NO_BOOSTS: u64 = 1 << 1;
pub(super) const NO_TIPS: u64 = 1 << 2;
pub(super) const NO_WELCOME_STICKER: u64 = 1 << 3;

/// `flags` with the message behind `bit` turned on (bit clear) or off (bit set).
pub(super) fn with_message(flags: u64, bit: u64, on: bool) -> u64 {
    if on { flags & !bit } else { flags | bit }
}

/// The channel picker of one setting: Some(new) when another entry is chosen.
pub(in crate::ui::server_settings) fn channel_combo(ui: &mut egui::Ui, salt: &str, now: Option<Id>, options: &[(Id, String)], none: &str, enabled: bool) -> Option<Option<Id>> {
    let name = |c: Option<Id>| c.map_or_else(|| none.to_owned(), |c| options.iter().find(|o| o.0 == c).map_or_else(|| "Unknown channel".to_owned(), |o| o.1.clone()));
    let mut picked = None;
    ui.add_enabled_ui(enabled, |ui| {
        egui::ComboBox::from_id_salt(salt).selected_text(name(now)).width(ui.available_width().min(400.0)).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
            for c in std::iter::once(None).chain(options.iter().map(|o| Some(o.0))) {
                if ui.selectable_label(now == c, name(c)).clicked() && now != c {
                    picked = Some(c);
                }
            }
        });
    });
    picked
}

/// The channels of `guild_id` of these kinds, in sidebar order, as (id, "# name") options.
pub(in crate::ui::server_settings) fn channels_of(state: &AppState, guild_id: Id, kinds: &[u8]) -> Vec<(Id, String)> {
    let mut v: Vec<_> = state.channels.values().filter(|c| c.guild_id == Some(guild_id) && kinds.contains(&c.kind)).collect();
    v.sort_by_key(|c| (c.position, c.id));
    v.into_iter().map(|c| (c.id, state.channel_name(c.id))).collect()
}

/// Offline runs have no backend to ask: a sample of what `GET /guilds/{g}` answers, from the
/// server's own channels (`RUSTCORD_OFFLINE=1` only, see `fetch_config`).
pub(in crate::ui::server_settings) fn demo_config(state: &AppState, guild_id: Id) -> GuildConfig {
    let banner_demo = std::env::var_os("RUSTCORD_BANNER_DEMO").is_some();
    GuildConfig {
        afk_channel_id: channels_of(state, guild_id, &[ct::GUILD_VOICE]).first().map(|c| c.0),
        afk_timeout: 900,
        system_channel_id: channels_of(state, guild_id, &[ct::GUILD_TEXT]).first().map(|c| c.0),
        system_channel_flags: NO_TIPS,
        premium_progress_bar_enabled: true,
        verification_level: 2,
        explicit_content_filter: 1,
        // `RUSTCORD_VANITY_DEMO` (offline only): a server that may have a custom invite link; `edit` opens its dialog.
        features: ["COMMUNITY", "NEWS"].into_iter().chain(std::env::var_os("RUSTCORD_VANITY_DEMO").map(|_| "VANITY_URL")).chain(banner_demo.then_some("BANNER")).chain(banner_demo.then_some("INVITE_SPLASH")).map(Into::into).collect(),
        // `RUSTCORD_BANNER_DEMO` (offline only): a server that has both images and may change them.
        banner: banner_demo.then(|| "fixture".to_owned()),
        ..GuildConfig::default()
    }
}

/// What stands where the settings would be while they are not in: loading, or, without Manage
/// Server (the read is never made then), that they are not shown.
pub(in crate::ui::server_settings) fn waiting_text(can: bool) -> &'static str {
    if can { "Loading…" } else { "These settings are only shown to members who can manage the server." }
}

/// Draws the rows. True when "Try again" was clicked (the page re-fetches).
pub(super) fn rows(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, state: &AppState, guild_id: Id, s: &mut ServerSettingsUi, can: bool) -> bool {
    let cfg: &GuildConfig = match &state.account.guild_config {
        Some((g, Some(Ok(cfg)))) if *g == guild_id => cfg,
        Some((g, Some(Err(e)))) if *g == guild_id => {
            section(ui, theme, "Inactive channel and system messages");
            error_text(ui, theme, e);
            return button(ui, pal, Btn::Secondary, "Try again", true).clicked();
        }
        _ => {
            section(ui, theme, "Inactive channel and system messages");
            hint(ui, theme, waiting_text(can));
            return false;
        }
    };
    let patch = &mut s.guild;
    section(ui, theme, "Inactive channel");
    let voice = channels_of(state, guild_id, &[ct::GUILD_VOICE]);
    let afk = patch.afk_channel_id.unwrap_or(cfg.afk_channel_id);
    if let Some(v) = channel_combo(ui, "rc_afk_channel", afk, &voice, "No inactive channel", can) {
        set(&mut patch.afk_channel_id, cfg.afk_channel_id, v);
    }
    hint(ui, theme, "Members idle in a voice channel for a while are moved here.");
    field_label(ui, theme, "Inactive timeout");
    let saved = if cfg.afk_timeout == 0 { DEFAULT_AFK_TIMEOUT } else { cfg.afk_timeout };
    let mut t = patch.afk_timeout.unwrap_or(saved);
    if ui.add_enabled_ui(can && afk.is_some(), |ui| choice(ui, "rc_afk_timeout", &mut t, &AFK_TIMEOUTS)).inner {
        set(&mut patch.afk_timeout, saved, t);
    }
    hint(ui, theme, if afk.is_some() { "How long a member is idle before they are moved." } else { "Choose an inactive channel first." });

    section(ui, theme, "System messages");
    let text = channels_of(state, guild_id, &[ct::GUILD_TEXT, ct::GUILD_ANNOUNCEMENT]);
    let system = patch.system_channel_id.unwrap_or(cfg.system_channel_id);
    if let Some(v) = channel_combo(ui, "rc_system_channel", system, &text, "No system messages", can) {
        set(&mut patch.system_channel_id, cfg.system_channel_id, v);
    }
    hint(ui, theme, "Where Discord posts messages about new members and boosts.");
    let flags = patch.system_channel_flags.unwrap_or(cfg.system_channel_flags);
    let on = can && system.is_some();
    let welcome = flags & NO_WELCOME == 0;
    let mut change = None;
    for (bit, label, tip, enabled) in [
        (NO_WELCOME, "Send a random welcome message when someone joins this server", "", on),
        (NO_WELCOME_STICKER, "Prompt members to reply to welcome messages with a sticker", "", on && welcome),
        (NO_BOOSTS, "Send a message when someone boosts this server", "", on),
        (NO_TIPS, "Send helpful tips for server setup", "", on),
    ] {
        if let Some(v) = switch_row(ui, pal, label, tip, flags & bit == 0, enabled) {
            change = Some((bit, v));
        }
    }
    if let Some((bit, v)) = change {
        set(&mut patch.system_channel_flags, cfg.system_channel_flags, with_message(flags, bit, v));
    }
    let bar = patch.premium_progress_bar_enabled.unwrap_or(cfg.premium_progress_bar_enabled);
    if let Some(v) = switch_row(ui, pal, "Show the boost progress bar", "A bar towards the next boost level shows above the channel list.", bar, can) {
        set(&mut patch.premium_progress_bar_enabled, cfg.premium_progress_bar_enabled, v);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_manage_server_the_rows_say_so_instead_of_loading() {
        assert_eq!(waiting_text(true), "Loading…");
        assert!(waiting_text(false).contains("manage the server") && !waiting_text(false).contains("Loading"));
    }

    #[test]
    fn a_message_on_clears_its_bit() {
        assert_eq!(with_message(NO_WELCOME | NO_TIPS, NO_WELCOME, true), NO_TIPS);
        assert_eq!(with_message(NO_TIPS, NO_BOOSTS, false), NO_TIPS | NO_BOOSTS);
        assert_eq!(with_message(1 << 5, NO_TIPS, true), 1 << 5, "bits this page has no row for stay");
    }

    #[test]
    fn the_object_of_a_guild_parses_into_its_settings() {
        let cfg: GuildConfig = serde_json::from_str(
            r#"{"id":"1","name":"x","afk_channel_id":"7","afk_timeout":900,"system_channel_id":null,"system_channel_flags":5,
                "premium_progress_bar_enabled":true,"verification_level":2,"explicit_content_filter":1,"features":["COMMUNITY","NEWS"]}"#,
        )
        .unwrap();
        assert_eq!((cfg.afk_channel_id, cfg.afk_timeout, cfg.system_channel_id, cfg.system_channel_flags), (Some(Id(7)), 900, None, 5));
        assert_eq!((cfg.premium_progress_bar_enabled, cfg.verification_level, cfg.explicit_content_filter), (true, 2, 1));
        assert_eq!(cfg.features, ["COMMUNITY", "NEWS"]);
        assert_eq!(serde_json::from_str::<GuildConfig>(r#"{"afk_timeout":null,"features":null}"#).unwrap(), GuildConfig::default());
    }
}
