//! Server settings > Widget: switch the server's public widget on or off (a small card other sites
//! can embed that lists who is online) and pick the channel its invite button leads to. The two
//! values are `GET /guilds/{g}/widget` (`AccountState::extras`); edits are a draft saved by the
//! page's bar (`SetWidget`, Manage Server). Once it is on, the server id and the widget's data
//! address are shown to copy.

use super::*;
use crate::api::guild_admin::{Extra, ExtraKind, Widget};
use overview::{channel_combo, channels_of};

/// The page's unsaved edits (None = as saved).
#[derive(Debug, Default, PartialEq)]
pub(super) struct Draft {
    enabled: Option<bool>,
    channel: Option<Option<Id>>,
}

/// What the widget would be with the draft applied.
fn effective(saved: &Widget, d: &Draft) -> Widget {
    Widget { enabled: d.enabled.unwrap_or(saved.enabled), channel_id: d.channel.unwrap_or(saved.channel_id) }
}

/// The widget's data address, as Discord documents it.
fn data_url(guild_id: Id) -> String {
    format!("https://discord.com/api/guilds/{guild_id}/widget.json")
}

/// Asks for the settings; offline a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if cx.state.account_check(&AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Widget }).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        let channel_id = channels_of(cx.state, guild_id, &[ct::GUILD_TEXT]).first().map(|c| c.0);
        cx.state.account.extras.apply(guild_id, ExtraKind::Widget, Ok(Extra::Widget(Widget { enabled: true, channel_id })));
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Widget);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Widget }));
}

/// A line of read-only text with a Copy button after it.
fn copy_row(ui: &mut egui::Ui, theme: &crate::theme::Theme, pal: &Pal, label: &str, value: &str) {
    field_label(ui, theme, label);
    ui.horizontal(|ui| {
        // A `&str` buffer is read-only but selectable.
        let mut shown: &str = value;
        ui.add(TextEdit::singleline(&mut shown).desired_width((ui.available_width() - 100.0).max(120.0)));
        if button(ui, pal, Btn::Secondary, "Copy", true).on_hover_text(format!("Copy {}", label.to_lowercase())).clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
    });
}

pub(super) fn widget(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        cx.view.server_settings_ui.widget = Draft::default();
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    if state.guild(guild_id).is_none() {
        return;
    }
    let check = state.account_check(&AccountCommand::SetWidget { guild_id, enabled: false, channel_id: None });
    let can = check.is_ok();
    let channels = channels_of(state, guild_id, &[ct::GUILD_TEXT, ct::GUILD_ANNOUNCEMENT, ct::GUILD_VOICE, ct::GUILD_STAGE_VOICE]);
    let saved = match &state.account.extras {
        x if x.guild_id == guild_id => x.widget.as_ref(),
        _ => None,
    };
    let s = &mut cx.view.server_settings_ui;
    let mut retry = false;
    page_title(ui, theme, "Widget");
    hint(ui, theme, "A small card for other sites that shows who is online in your server and lets visitors join.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    match saved {
        None => {
            ui.add_space(8.0);
            hint(ui, theme, "Loading…");
        }
        Some(Err(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Ok(saved)) => {
            let now = effective(saved, &s.widget);
            ui.add_space(8.0);
            if let Some(v) = switch_row(ui, &pal, "Enable server widget", "Anyone with the address below can read the online members and the invite channel.", now.enabled, can) {
                set(&mut s.widget.enabled, saved.enabled, v);
            }
            section(ui, theme, "Invite channel");
            hint(ui, theme, "Where visitors land when they press Join from the widget.");
            ui.add_space(4.0);
            if let Some(c) = channel_combo(ui, "rc_widget_channel", now.channel_id, &channels, "No invite", can && now.enabled) {
                set(&mut s.widget.channel, saved.channel_id, c);
            }
            if !now.enabled {
                hint(ui, theme, "Turn the widget on to choose a channel.");
            }
            if saved.enabled {
                section(ui, theme, "For your site");
                copy_row(ui, theme, &pal, "Server ID", &guild_id.to_string());
                copy_row(ui, theme, &pal, "Widget data address", &data_url(guild_id));
            }
        }
    }
    let dirty = s.widget != Draft::default();
    let act = match save_bar(ui, cx, dirty, None) {
        Some(true) => {
            let d = &cx.view.server_settings_ui.widget;
            let base = match &cx.state.account.extras.widget {
                Some(Ok(w)) => w.clone(),
                _ => Widget::default(),
            };
            let w = effective(&base, d);
            Some(Act::Save(AccountCommand::SetWidget { guild_id, enabled: w.enabled, channel_id: w.channel_id }))
        }
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.widget = Draft::default();
            None
        }
        None => None,
    };
    apply(cx, guild_id, act.into_iter().collect());
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draft_shows_over_the_saved_values() {
        let saved = Widget { enabled: true, channel_id: Some(Id(5)) };
        assert_eq!(effective(&saved, &Draft::default()), saved);
        let d = Draft { enabled: Some(false), channel: Some(None) };
        assert_eq!(effective(&saved, &d), Widget::default());
        let d = Draft { channel: Some(Some(Id(9))), ..Draft::default() };
        assert_eq!(effective(&saved, &d), Widget { enabled: true, channel_id: Some(Id(9)) });
    }

    #[test]
    fn the_data_address_names_the_server() {
        assert_eq!(data_url(Id(77)), "https://discord.com/api/guilds/77/widget.json");
    }
}
