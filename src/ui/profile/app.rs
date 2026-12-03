//! A bot's profile card: what the app is, Add app (opens Discord's page that adds it to a server, on a
//! click only) and Data access (which data it may read, from its application flags). The details come
//! from `Command::AppInfo` once per bot (`GET /applications/public`); until they arrive, or when Discord
//! does not list the app, the card shows nothing of this. Nothing is added from here.
//! Test hook `RUSTCORD_APP_DEMO=1` (offline only): a fixture app answers for every profile, bot or not.

use super::{section, Pal, UiCx};
use crate::api::apps::{data_access, install_url, store_url, PublicApp};
use crate::backend::{AppInfoSlot, Command};
use crate::model::User;
use crate::ui::markdown::link_guard;
use crate::ui::messages::{button, Btn};
use egui::{RichText, Ui};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

/// A failed answer is asked again after this, the next time the card is drawn.
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// The description is cut here.
const DESCRIPTION_MAX: usize = 240;

type Answer = Result<Option<PublicApp>, String>;

/// One bot's request (egui memory, kept for the session).
#[derive(Clone)]
struct Ask {
    slot: AppInfoSlot,
    answer: Option<Arc<Answer>>,
    at: Instant,
}

fn key(user: &User) -> egui::Id {
    egui::Id::unique(("rc_profile_app", user.id.0))
}

/// The bot's app, once Discord has answered (asking on the first call).
fn app_of(ui: &Ui, cx: &mut UiCx<'_>, user: &User) -> Option<Arc<Answer>> {
    let ctx = ui.ctx();
    let mut ask = ctx.data(|d| d.get_temp::<Ask>(key(user))).filter(|a| !matches!(a.answer.as_deref(), Some(Err(_))) || a.at.elapsed() < RETRY_AFTER);
    let ask = ask.get_or_insert_with(|| {
        let slot = AppInfoSlot::default();
        if demo() {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Ok(Some(demo_app(user))));
        } else {
            cx.cmd.send(Command::AppInfo { app: user.id, slot: slot.clone() });
        }
        Ask { slot, answer: None, at: Instant::now() }
    });
    if ask.answer.is_none() {
        ask.answer = ask.slot.lock().unwrap_or_else(PoisonError::into_inner).take().map(Arc::new);
    }
    let answer = ask.answer.clone();
    ctx.data_mut(|d| d.insert_temp(key(user), ask.clone()));
    answer
}

/// The card's app part for a bot (nothing for a person, or while the app is unknown).
pub(in crate::ui) fn show(ui: &mut Ui, cx: &mut UiCx<'_>, pal: &Pal, user: &User) {
    if !(user.bot || demo()) {
        return;
    }
    let Some(answer) = app_of(ui, cx, user) else { return };
    let Ok(Some(app)) = answer.as_ref() else { return };
    if let Some(text) = app.description.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        section(ui, pal, "About this app");
        ui.label(RichText::new(clip(text)).size(pal.ui()).color(pal.text));
    }
    // Add app and Store side by side, each a click that opens something.
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if let Some(url) = install_url(app) {
            // The app's own install page is another host: say so, and ask first like any other outside link.
            let host = url.host_str().unwrap_or_default().to_owned();
            let own = host == "discord.com";
            let tip = if own { "Pick a server for this app and see what it asks for".to_owned() } else { format!("Opens {host}, the app's own page for adding it") };
            if button(ui, pal, Btn::Secondary, "Add app", true).on_hover_text(tip).clicked() {
                if own || link_guard::trusted(&cx.settings.trusted_domains, url.as_str()) {
                    // Discord's own add link opens the authorize screen here; the app's own page opens in the browser.
                    if !(own && crate::ui::app_authorize::open_link(ui.ctx(), url.as_str())) {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url.as_str()));
                    }
                } else {
                    link_guard::ask(ui.ctx(), url.as_str());
                }
            }
        }
        if let Some(url) = store_url(app) {
            // Discord's own page in the browser: the app's store.
            if button(ui, pal, Btn::Secondary, "Store", true).on_hover_text("Opens the app's store on Discord's website").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url.as_str()));
            }
        }
    });
    link_guard::dialog(ui.ctx(), cx);
    if let Some(access) = data_access(app) {
        section(ui, pal, "Data access");
        for line in access.lines() {
            ui.label(RichText::new(line).size(pal.ui()).color(pal.text));
        }
    }
}

/// The description, cut at a word near `DESCRIPTION_MAX` characters.
fn clip(text: &str) -> String {
    if text.chars().count() <= DESCRIPTION_MAX {
        return text.to_owned();
    }
    let cut: String = text.chars().take(DESCRIPTION_MAX).collect();
    let end = cut.rfind(char::is_whitespace).filter(|&i| i > DESCRIPTION_MAX / 2).unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end())
}

fn demo() -> bool {
    std::env::var_os("RUSTCORD_APP_DEMO").is_some() && crate::config::offline_mode()
}

fn demo_app(user: &User) -> PublicApp {
    let json = format!(r#"{{"id":"{}","description":"Keeps the build channel tidy: posts CI results and closes stale threads.","flags":{},"bot_public":true,"is_monetized":true,"install_params":{{"scopes":["bot","applications.commands"],"permissions":"2048"}}}}"#, user.id.0, (1u64 << 18) | (1 << 13));
    serde_json::from_str(&json).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_description_is_cut_at_a_word() {
        assert_eq!(clip("short"), "short");
        let long = "word ".repeat(100);
        let c = clip(&long);
        assert!(c.ends_with("word…") && c.chars().count() <= DESCRIPTION_MAX + 1, "{c}");
        assert_eq!(clip(&"x".repeat(300)).chars().count(), DESCRIPTION_MAX + 1, "no space: cut hard");
    }

    #[test]
    fn the_fixture_app_parses() {
        let app = demo_app(&User { id: crate::model::Id(9), bot: true, ..Default::default() });
        assert_eq!(app.id, crate::model::Id(9));
        assert!(install_url(&app).is_some() && data_access(&app).is_some() && app.description.is_some());
    }
}
