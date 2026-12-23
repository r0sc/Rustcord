//! Joining a server from Rustcord can make Discord's spam check disable the account (issue #5), so
//! every Join asks first: the server's own page in the browser, or the join here after all.

use super::messages::{Btn, Pal, button};
use super::{UiCx, dialog, dialog_footer, dialog_text};
use crate::backend::{AccountCommand, Command};

/// A Join was clicked: `cmd` goes out only on "Join here anyway".
pub fn ask(cx: &mut UiCx<'_>, cmd: AccountCommand) {
    cx.view.join_ask = Some(cmd);
}

/// Discord's page for the same join.
fn page(cmd: &AccountCommand) -> Option<String> {
    match cmd {
        AccountCommand::AcceptInvite { code, .. } => Some(format!("https://discord.com/invite/{code}")),
        AccountCommand::JoinGuild { guild_id } => Some(format!("https://discord.com/servers/{guild_id}")),
        _ => None,
    }
}

/// The question while one waits (drawn by `ui::show_modals`). Esc, x or a click beside it joins nothing.
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(page) = cx.view.join_ask.as_ref().and_then(page) else { return };
    let theme = cx.theme.clone();
    let resp = dialog(ctx, &theme, "rc_join_guard", 440.0, "Join in your browser?", |ui| {
        dialog_text(ui, &theme, "Discord's spam check can disable an account that joins a server from a third-party app like Rustcord. It has happened to a Rustcord user.");
        dialog_text(ui, &theme, "Join on Discord's own page instead. The server then shows up here by itself.");
        let pal = Pal::new(&theme);
        ui.add_space(8.0);
        dialog_footer(ui, |ui| {
            if button(ui, &pal, Btn::Primary, "Open in browser", true).clicked() {
                return Some(false);
            }
            button(ui, &pal, Btn::Ghost, "Join here anyway", true).clicked().then_some(true)
        })
    });
    match resp.inner {
        Some(here) => {
            let Some(cmd) = cx.view.join_ask.take() else { return };
            if !here {
                ctx.open_url(egui::OpenUrl::new_tab(page));
            } else if cx.state.account.begin(cmd.op()) {
                cx.cmd.send(Command::Account(cmd));
            }
        }
        None if resp.should_close() => cx.view.join_ask = None,
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Id;

    #[test]
    fn each_join_has_its_page() {
        let accept = AccountCommand::AcceptInvite { code: "abc".into(), guild_id: None, channel_id: None, channel_type: None };
        assert_eq!(page(&accept).as_deref(), Some("https://discord.com/invite/abc"));
        assert_eq!(page(&AccountCommand::JoinGuild { guild_id: Id(7) }).as_deref(), Some("https://discord.com/servers/7"));
    }
}
