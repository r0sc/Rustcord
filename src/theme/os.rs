//! Appearance > Sync with computer: the light or dark theme follows the OS setting. The OS tells
//! the window when it changes (winit `ThemeChanged`, which egui keeps in `Context::system_theme`);
//! nothing polls.

use super::Theme;
use crate::config::Settings;

/// Is the OS in dark mode? None when it does not say. Test hook `RUSTCORD_OS_THEME=light|dark`
/// (offline only).
pub fn os_dark(ctx: &egui::Context) -> Option<bool> {
    if crate::config::offline_mode()
        && let Some(v) = std::env::var_os("RUSTCORD_OS_THEME")
    {
        return Some(v != "light");
    }
    ctx.system_theme().map(|t| t == egui::Theme::Dark)
}

/// The theme name the synced setting wears in the given mode.
pub fn slot(s: &Settings, dark: bool) -> &str {
    if dark { &s.theme_dark } else { &s.theme_light }
}

/// What to wear now: Some(name) when the switch is on and the mode differs from the one last
/// acted on (`seen`), so a theme picked meanwhile is not taken back.
fn next(s: &Settings, dark: bool, seen: Option<bool>) -> Option<String> {
    (s.sync_theme && seen != Some(dark)).then(|| slot(s, dark).to_owned())
}

/// Once per frame. Returns true when the theme changed (the caller re-applies it).
pub fn sync(ctx: &egui::Context, theme: &mut Theme, s: &mut Settings) -> bool {
    // The Rustcord design has its own look: light or dark flat themes mean nothing on the aurora.
    if super::is_rustcord() {
        return false;
    }
    let id = egui::Id::unique("rc_theme_sync_seen");
    if !s.sync_theme {
        ctx.data_mut(|d| d.remove_temp::<bool>(id));
        return false;
    }
    // Windows' High Contrast mode has the theme while it is on (`follow_os_contrast`).
    if s.follow_os_contrast && super::os_high_contrast() {
        return false;
    }
    let Some(dark) = os_dark(ctx) else { return false };
    let seen = ctx.data(|d| d.get_temp::<bool>(id));
    let Some(name) = next(s, dark, seen) else { return false };
    ctx.data_mut(|d| d.insert_temp(id, dark));
    if theme.name == name {
        return false;
    }
    *theme = Theme::find(&name);
    s.theme = theme.name.clone();
    if let Err(e) = s.save() {
        eprintln!("rustcord: settings: {e}");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_mode_once_and_only_when_on() {
        let mut s = Settings { theme_light: "Lilac".into(), theme_dark: "Nightshade".into(), ..Default::default() };
        assert_eq!(next(&s, false, None), None, "off: nothing");
        s.sync_theme = true;
        assert_eq!(next(&s, false, None).as_deref(), Some("Lilac"));
        assert_eq!(next(&s, true, Some(false)).as_deref(), Some("Nightshade"));
        assert_eq!(next(&s, true, Some(true)), None, "same mode: a theme picked meanwhile stays");
    }

    #[test]
    fn defaults_are_the_built_in_pair() {
        let s = Settings::default();
        assert!(!s.sync_theme);
        assert_eq!((slot(&s, false), slot(&s, true)), ("Lilac", "Nightshade"));
    }
}
