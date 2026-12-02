//! Overview > Server banner and Invite background: pick an image for each (boost level 2 and 1),
//! saved with the page's Save in the one `PATCH /guilds/{g}`. The banner shows above the channel
//! list (`ui/sidebar/channels.rs`); both hashes come from `GET /guilds/{g}` (`GuildConfig`).

use super::*;
use crate::api::cdn;
use crate::model::GuildConfig;

/// Why the server cannot have a banner yet: it needs boost level 2 (or the BANNER feature).
pub(in crate::ui::server_settings) fn banner_problem(tier: u8, features: &[String]) -> Option<&'static str> {
    (tier < 2 && !features.iter().any(|f| f == "BANNER")).then_some("A server banner needs boost level 2.")
}

/// Why the server cannot have an invite background yet: boost level 1 (or INVITE_SPLASH).
pub(in crate::ui::server_settings) fn invite_background_problem(tier: u8, features: &[String]) -> Option<&'static str> {
    (tier < 1 && !features.iter().any(|f| f == "INVITE_SPLASH")).then_some("An invite background needs boost level 1.")
}

/// The CDN address of an invite background.
fn splash_url(guild_id: Id, hash: &str, size: u32) -> String {
    format!("{}/splashes/{guild_id}/{hash}.png?size={}", cdn::CDN, cdn::cdn_size(size))
}

/// One image setting: preview, Upload image and Remove. `draft` is the page's pick.
#[allow(clippy::too_many_arguments)]
fn picker(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, images: &mut crate::ui::images::ImageCache, label: &str, tip: &str, problem: Option<&str>, saved: Option<(String, String)>, draft: &mut Option<Option<std::path::PathBuf>>, can: bool) {
    field_label(ui, theme, label);
    hint(ui, theme, tip);
    let unlocked = problem.is_none();
    if let Some(why) = problem {
        hint(ui, theme, &format!("{why} Boost this server to unlock it."));
    }
    let size = vec2(192.0, 108.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, (pal.radius / 2).max(2), pal.tk.hover);
        match (&draft, &saved) {
            (Some(Some(_)), _) => icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(rect.center(), Vec2::splat(28.0)), pal.text, Color32::TRANSPARENT),
            (None, Some((url, _))) => {
                if let Some(t) = images.get(ui.ctx(), url, 480, false) {
                    egui::Image::from_texture(t).corner_radius((pal.radius / 2).max(2)).paint_at(ui, rect);
                }
            }
            _ => {}
        }
        ui.vertical(|ui| {
            let enabled = can && unlocked;
            let mut up = button(ui, pal, Btn::Secondary, "Upload image", enabled);
            if let Some(why) = problem {
                up = up.on_disabled_hover_text(why);
            }
            if up.clicked() && let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file() {
                *draft = Some(Some(path));
            }
            let has = !matches!(draft, Some(None)) && (draft.is_some() || saved.is_some());
            // Removing stays possible when a lost boost locked the upload.
            if has && button(ui, pal, Btn::Ghost, "Remove", can).clicked() {
                *draft = if saved.is_some() { Some(None) } else { None };
            }
            if let Some(Some(p)) = draft {
                hint(ui, theme, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
/// Draws both settings once the server's own settings are in (they hold the hashes and the full
/// feature list).
pub(super) fn rows(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, state: &AppState, images: &mut crate::ui::images::ImageCache, guild_id: Id, s: &mut ServerSettingsUi, can: bool) {
    let Some((_, Some(Ok(cfg)))) = state.account.guild_config.as_ref().filter(|(g, _)| *g == guild_id) else { return };
    let cfg: &GuildConfig = cfg;
    crate::model::remember_banner(guild_id, cfg.banner.clone());
    let tier = state.guild(guild_id).map_or(0, |g| g.premium_tier);
    section(ui, theme, "Server banner and invite background");
    let banner = cfg.banner.as_deref().map(|h| (cdn::user_banner_url(guild_id, h, 480), h.to_owned()));
    picker(ui, pal, theme, images, "Server banner", "Shows above the channel list. 960×540 (16:9) works best.", banner_problem(tier, &cfg.features), banner, &mut s.guild.banner, can);
    let splash = cfg.splash.as_deref().map(|h| (splash_url(guild_id, h, 480), h.to_owned()));
    picker(ui, pal, theme, images, "Invite background", "Shows behind your server's invite page. 1920×1080 (16:9) works best.", invite_background_problem(tier, &cfg.features), splash, &mut s.guild.splash, can);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(f: &[&str]) -> Vec<String> {
        f.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_banner_needs_level_2_or_its_feature() {
        assert!(banner_problem(0, &[]).is_some() && banner_problem(1, &features(&["COMMUNITY"])).is_some());
        assert!(banner_problem(2, &[]).is_none() && banner_problem(3, &[]).is_none());
        assert!(banner_problem(0, &features(&["BANNER"])).is_none(), "a partner's server has it without boosts");
    }

    #[test]
    fn the_invite_background_needs_level_1_or_its_feature() {
        assert!(invite_background_problem(0, &[]).is_some());
        assert!(invite_background_problem(1, &[]).is_none());
        assert!(invite_background_problem(0, &features(&["INVITE_SPLASH"])).is_none());
    }

    #[test]
    fn the_background_address_is_the_splash_path() {
        assert_eq!(splash_url(Id(5), "abc", 480), "https://cdn.discordapp.com/splashes/5/abc.png?size=512");
    }
}
