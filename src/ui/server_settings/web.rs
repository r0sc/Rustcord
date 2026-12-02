//! Server settings > Web presence: the public web page of a discoverable server (a landing
//! page, summaries of public channels, public channel messages in web search). Owner or
//! Administrator. The settings are read when the page opens (`CommunityCommand::WebGet`) and
//! saved by the page's bar, one `WebSave` per click. Discord documents no field for it: the
//! switches show only when the server's answer carries the settings (api/community/web.rs).

use super::*;
use crate::api::community::{WebInfo, WebPresence};
use crate::backend::{CommunityCommand, Fetch, Reply, WebSlot};

#[derive(Debug, Default)]
pub(super) struct State {
    /// The edits (None = as saved).
    draft: Option<WebPresence>,
    slot: Option<WebSlot>,
    /// The save on its way.
    save: Option<Reply>,
}

/// May I change the web presence?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::WebGet { guild_id, slot: WebSlot::default() }.check(state)
}

fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// Offline sample: a discoverable server whose page is on.
fn demo() -> WebInfo {
    WebInfo { discoverable: true, presence: Some(WebPresence { enabled: true, channel_summaries: true, messages_in_search: false }) }
}

/// Asks for the settings; offline a sample takes their place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = WebSlot::default();
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo());
        cx.view.server_settings_ui.web.slot = Some(slot);
        return;
    }
    cx.view.server_settings_ui.web.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::WebGet { guild_id, slot }));
}

/// What the page says instead of the switches: the server is not discoverable, or sent nothing.
fn missing(info: &WebInfo) -> Option<&'static str> {
    if !info.discoverable {
        Some("Web presence is for discoverable servers. This server isn't discoverable.")
    } else if info.presence.is_none() {
        Some("Discord didn't send this server's web presence settings, so they can't be changed here yet.")
    } else {
        None
    }
}

pub(super) fn web(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let answer = cx.view.server_settings_ui.web.save.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        cx.view.server_settings_ui.web.save = None;
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        cx.view.server_settings_ui.web.draft = None;
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let can = check.is_ok();
    let saved = cx.view.server_settings_ui.web.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let s = &mut cx.view.server_settings_ui.web;
    let (mut retry, mut dirty) = (false, false);
    page_title(ui, theme, "Web presence");
    hint(ui, theme, "A public web page for your discoverable server: a landing page, summaries of your public channels and, if you choose, their messages in web search.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    match &saved {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if can { "Loading…" } else { "Web presence is only shown to the owner and administrators." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(info)) => match (missing(info), info.presence) {
            (Some(why), _) => {
                ui.add_space(8.0);
                hint(ui, theme, why);
            }
            (None, Some(saved)) => {
                let mut cur = s.draft.unwrap_or(saved);
                ui.add_space(8.0);
                if let Some(v) = switch_row(ui, &pal, "Public web page", "Anyone can open a page about your server on the web.", cur.enabled, can) {
                    cur.enabled = v;
                }
                if let Some(v) = switch_row(ui, &pal, "Channel summaries", "The page shows a short summary of each public channel.", cur.channel_summaries, can && cur.enabled) {
                    cur.channel_summaries = v;
                }
                if let Some(v) = switch_row(ui, &pal, "Messages in web search", "Messages from public channels can show up in web search results.", cur.messages_in_search, can && cur.enabled) {
                    cur.messages_in_search = v;
                }
                if !cur.enabled {
                    hint(ui, theme, "Turn the public web page on to change the other two.");
                }
                dirty = cur != saved;
                s.draft = dirty.then_some(cur);
                ui.add_space(24.0);
            }
            (None, None) => {}
        },
    }
    match save_bar(ui, cx, dirty, None) {
        Some(true) => {
            let op = op(guild_id);
            if let Some(p) = cx.view.server_settings_ui.web.draft
                && cx.state.account.begin(op)
            {
                cx.view.server_settings_ui.op = Some(op);
                if crate::config::offline_mode() {
                    // No backend offline: the sample takes the edits.
                    if let Some(slot) = &cx.view.server_settings_ui.web.slot {
                        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(WebInfo { presence: Some(p), ..demo() });
                    }
                    cx.state.account.ops.insert(op, OpState::Done(None));
                } else {
                    let reply = Reply::default();
                    cx.view.server_settings_ui.web.save = Some(reply.clone());
                    cx.cmd.send(Command::Community(CommunityCommand::WebSave { guild_id, presence: p, reply }));
                }
            }
        }
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.web.draft = None;
        }
        None => {}
    }
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switches_need_a_discoverable_server_that_sends_them() {
        assert!(missing(&WebInfo::default()).unwrap().contains("discoverable"));
        let quiet = WebInfo { discoverable: true, presence: None };
        assert!(missing(&quiet).unwrap().contains("didn't send"));
        assert_eq!(missing(&demo()), None);
    }

    #[test]
    fn only_the_owner_and_administrators_open_the_page() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }
}
