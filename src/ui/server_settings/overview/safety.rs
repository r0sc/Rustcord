//! Server settings > Safety Setup: the verification level, the explicit media content filter and
//! the two-factor requirement for moderators. The first two are drafts saved by the page's bar
//! (`UpdateGuild`); the requirement is its own confirmed write (`SetGuildMfa`, owner only, behind
//! the two-factor prompt when Discord asks for it).

use super::*;
use crate::model::GuildConfig;

/// Verification levels as Discord words them: (value, name, who may send messages).
const VERIFICATION: [(u8, &str, &str); 5] = [
    (0, "None", "Unrestricted."),
    (1, "Low", "Must have a verified email address on their Discord account."),
    (2, "Medium", "Must also be registered on Discord for longer than 5 minutes."),
    (3, "High", "Must also be a member of this server for longer than 10 minutes."),
    (4, "Highest", "Must have a verified phone number on their Discord account."),
];
const FILTER: [(u8, &str, &str); 3] = [
    (0, "Don't scan any media content", "Media from nobody is checked."),
    (1, "Scan media content from members without a role", "Recommended if you have a dedicated community of trusted members."),
    (2, "Scan media content from all members", "Recommended for servers that want a clean and safe environment."),
];
const COMMUNITY_NEEDS: &str = "Community servers need at least Low verification and the filter on for all members.";

fn is_community(features: &[String]) -> bool {
    features.iter().any(|f| f == "COMMUNITY")
}

/// Why `level` can't be picked, if it can't: Community servers keep at least Low.
fn verification_locked(features: &[String], level: u8) -> Option<&'static str> {
    (level == 0 && is_community(features)).then_some(COMMUNITY_NEEDS)
}

/// Why `filter` can't be picked, if it can't: Community servers scan everyone.
fn filter_locked(features: &[String], filter: u8) -> Option<&'static str> {
    (filter != 2 && is_community(features)).then_some(COMMUNITY_NEEDS)
}

/// A radio with its explanation under the name; true when picked.
fn option_row(ui: &mut egui::Ui, pal: &Pal, label: &str, tip: &str, on: bool, locked: Option<&str>, can: bool) -> bool {
    let enabled = can && locked.is_none();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.hover);
    }
    paint_radio(ui.painter(), pal, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(20.0)), on);
    let (title, body) = if enabled { (pal.text, pal.muted) } else { (pal.muted, pal.muted.gamma_multiply(0.8)) };
    let x = rect.left() + 36.0;
    let t = one_line(ui, label, FontId::new(pal.ui(), crate::theme::medium_family()), title, rect.width() - 44.0);
    let b = one_line(ui, tip, FontId::proportional(pal.meta()), body, rect.width() - 44.0);
    ui.painter().galley(pos2(x, rect.center().y - 17.0), t, title);
    ui.painter().galley(pos2(x, rect.center().y + 3.0), b, body);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, on, label));
    let resp = match locked {
        Some(why) => resp.on_hover_text(why),
        None => resp,
    };
    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on
}

pub(in crate::ui::server_settings) fn safety(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        fetch_config(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let Some(g) = state.guild(guild_id) else { return };
    let check = state.account_check(&AccountCommand::UpdateGuild { guild_id, patch: GuildPatch::default() });
    let can = check.is_ok();
    let mfa_now = g.mfa_level == 1;
    let mfa_on = AccountCommand::SetGuildMfa { guild_id, level: 1 };
    let mfa_check = state.account_check(&if mfa_now { AccountCommand::SetGuildMfa { guild_id, level: 0 } } else { mfa_on });
    let server = g.name.clone();
    page_title(ui, theme, "Safety setup");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    let s = &mut cx.view.server_settings_ui;
    let mut acts = Vec::new();
    let mut retry = false;
    let cfg: Option<&GuildConfig> = match &state.account.guild_config {
        Some((g, Some(Ok(cfg)))) if *g == guild_id => Some(cfg),
        Some((g, Some(Err(e)))) if *g == guild_id => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            if button(ui, &pal, Btn::Secondary, "Try again", true).clicked() {
                retry = true;
            }
            None
        }
        _ => {
            ui.add_space(8.0);
            hint(ui, theme, waiting_text(can));
            None
        }
    };
    if let Some(cfg) = cfg {
        section(ui, theme, "Verification level");
        hint(ui, theme, "Members must meet this before they can send messages or direct message other members. Members with a role are exempt.");
        ui.add_space(4.0);
        let now = s.guild.verification_level.unwrap_or(cfg.verification_level);
        for (v, name, tip) in VERIFICATION {
            if option_row(ui, &pal, name, tip, now == v, verification_locked(&cfg.features, v), can) {
                set(&mut s.guild.verification_level, cfg.verification_level, v);
            }
        }
        section(ui, theme, "Explicit media content filter");
        hint(ui, theme, "Automatically scans and blocks explicit media in channels that aren't age-restricted.");
        ui.add_space(4.0);
        let now = s.guild.explicit_content_filter.unwrap_or(cfg.explicit_content_filter);
        for (v, name, tip) in FILTER {
            if option_row(ui, &pal, name, tip, now == v, filter_locked(&cfg.features, v), can) {
                set(&mut s.guild.explicit_content_filter, cfg.explicit_content_filter, v);
            }
        }
    }
    section(ui, theme, "Moderator permissions");
    let tip = "Members with Manage Server, Manage Roles, Manage Channels, Kick, Ban, Manage Messages and similar permissions need two-factor authentication to use them.";
    ui.add_enabled_ui(mfa_check.is_ok(), |ui| {
        if let Some(v) = switch_row(ui, &pal, "Require 2FA for moderator actions", tip, mfa_now, mfa_check.is_ok()) {
            let level = u8::from(v);
            let (title, body, button) = if v {
                ("Require two-factor authentication?", format!("Moderators of {server} will need two-factor authentication on their accounts to use their permissions."), "Require 2FA")
            } else {
                ("Stop requiring two-factor authentication?", format!("Moderators of {server} will be able to use their permissions without two-factor authentication."), "Turn off")
            };
            acts.push(Act::Ask { title: title.to_owned(), body, button, then: AccountCommand::SetGuildMfa { guild_id, level }, danger: !v, watch: false });
        }
    });
    if let Err(why) = mfa_check {
        hint(ui, theme, why);
    }
    let dirty = s.guild != GuildPatch::default();
    match save_bar(ui, cx, dirty, None) {
        Some(true) => acts.push(Act::Save(AccountCommand::UpdateGuild { guild_id, patch: cx.view.server_settings_ui.guild.clone() })),
        Some(false) => reset(cx),
        None => {}
    }
    apply(cx, guild_id, acts);
    if retry {
        fetch_config(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn community_servers_keep_low_verification_and_scan_everyone() {
        let community = vec!["COMMUNITY".to_owned()];
        assert!(verification_locked(&community, 0).is_some());
        assert!(verification_locked(&community, 1).is_none());
        assert!(filter_locked(&community, 0).is_some() && filter_locked(&community, 1).is_some());
        assert!(filter_locked(&community, 2).is_none());
        assert!(verification_locked(&[], 0).is_none() && filter_locked(&[], 0).is_none());
    }

    #[test]
    fn every_level_has_a_name() {
        assert_eq!(VERIFICATION.map(|v| v.0), [0, 1, 2, 3, 4]);
        assert_eq!(FILTER.map(|v| v.0), [0, 1, 2]);
    }
}
