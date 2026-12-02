//! Add friends to DM > Invite links: for a group DM, the links that bring someone in without being
//! a friend. Any member makes one (it lasts 48 hours and dies while the group is full), the
//! group's owner revokes. The group's links load once when the dialog opens
//! (`CommunityCommand::GroupInvites`); Create link and Revoke are one request per click, Copy is
//! local. Streamer Mode masks a link on screen; Copy still copies it. Body unverified, see
//! `api/community/group_invite.rs`.

use super::*;
use crate::backend::{CommunityCommand, Fetch, GroupInviteMade, GroupInvitesSlot, Reply};
use crate::model::Invite;
use crate::ui::messages::{Btn, button};
use std::sync::PoisonError;

/// What the dialog knows about one group's links (reset when it closes).
#[derive(Debug, Default)]
pub(super) struct LinkUi {
    channel: Option<Id>,
    list: Option<GroupInvitesSlot>,
    items: Option<Result<Vec<Invite>, String>>,
    making: Option<GroupInviteMade>,
    revoking: Option<(String, Reply)>,
    note: Option<String>,
}

/// "Expires in 47 hours", "Expires in 12 minutes", "Expired", or "Never expires" without a time.
fn expires_text(expires_at: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> String {
    let Some(at) = expires_at.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) else { return "Never expires".to_owned() };
    let mins = (at.with_timezone(&chrono::Utc) - now).num_minutes();
    match mins {
        m if m <= 0 => "Expired".to_owned(),
        m if m < 60 => format!("Expires in {m} minute{}", if m == 1 { "" } else { "s" }),
        m => format!("Expires in {} hour{}", m / 60, if m / 60 == 1 { "" } else { "s" }),
    }
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The sample the offline demo shows instead of a request.
fn demo_items() -> Vec<Invite> {
    let at = |h: i64| Some((chrono::Utc::now() + chrono::Duration::hours(h)).to_rfc3339());
    vec![Invite { code: "rustaceans48".into(), kind: 1, expires_at: at(47), ..Default::default() }, Invite { code: "oldlink0000".into(), kind: 1, expires_at: at(5), ..Default::default() }]
}

/// The section under the friend list of a group DM.
pub(super) fn section(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, channel_id: Id) {
    let offline = crate::config::offline_mode();
    if cx.view.friends_ui.link.as_ref().is_none_or(|l| l.channel != Some(channel_id)) {
        let mut l = LinkUi { channel: Some(channel_id), ..Default::default() };
        if offline {
            l.items = Some(Ok(demo_items()));
        } else {
            let slot = GroupInvitesSlot::default();
            let cmd = CommunityCommand::GroupInvites { channel_id, slot: slot.clone() };
            if cmd.check(cx.state).is_ok() {
                l.list = Some(slot);
                cx.cmd.send(Command::Community(cmd));
            }
        }
        cx.view.friends_ui.link = Some(l);
    }
    poll(cx);
    let hide = cx.settings.streamer.hides_invites();
    let me = cx.state.me.as_ref().map(|u| u.id);
    let owner = cx.state.channels.get(&channel_id).and_then(|c| c.owner_id).is_some_and(|o| Some(o) == me);
    let room = CommunityCommand::GroupInviteCreate { channel_id, slot: GroupInviteMade::default() }.check(cx.state);
    let now = chrono::Utc::now();
    let Some(l) = cx.view.friends_ui.link.as_ref() else { return };
    let busy = l.making.is_some() || l.revoking.is_some();
    let (mut make, mut revoke, mut copy) = (false, None::<String>, None::<String>);
    ui.add_space(4.0);
    ui.label(RichText::new("Invite links").family(crate::theme::bold_family()).size(pal.ui()).color(pal.text));
    ui.add(egui::Label::new(RichText::new("Anyone with a link can join this group for 48 hours.").size(pal.meta()).color(pal.muted)).wrap());
    match &l.items {
        None if l.list.is_some() => {
            ui.spinner();
        }
        None => {}
        Some(Err(e)) => crate::ui::server_menu::error_text(ui, cx.theme, &format!("Could not load the links: {e}")),
        Some(Ok(items)) if items.is_empty() => {
            ui.label(RichText::new("No links yet.").size(pal.meta()).color(pal.muted));
        }
        Some(Ok(items)) => {
            for i in items {
                ui.horizontal(|ui| {
                    let text = if hide { "discord.gg/••••••••".to_owned() } else { format!("discord.gg/{}", i.code) };
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(text).color(pal.text));
                        ui.label(RichText::new(expires_text(i.expires_at.as_deref(), now)).size(pal.meta()).color(pal.muted));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if owner && button(ui, pal, Btn::Ghost, "Revoke", !busy).on_hover_text("Stop this link from working. People already in the group stay").clicked() {
                            revoke = Some(i.code.clone());
                        }
                        if button(ui, pal, Btn::Secondary, "Copy", true).on_hover_text("Copy the link").clicked() {
                            copy = Some(format!("https://discord.gg/{}", i.code));
                        }
                    });
                });
            }
        }
    }
    if let Some(n) = &l.note {
        crate::ui::server_menu::error_text(ui, cx.theme, n);
    }
    let tip = room.err().unwrap_or("Make a link that works for 48 hours");
    make |= button(ui, pal, Btn::Secondary, if l.making.is_some() { "Creating" } else { "Create link" }, room.is_ok() && !busy).on_hover_text(tip).clicked();
    if let Some(text) = copy {
        ui.ctx().copy_text(text);
        cx.view.toast("Link copied", false);
    }
    if let Some(code) = revoke {
        if offline {
            if let Some(Ok(items)) = cx.view.friends_ui.link.as_mut().and_then(|l| l.items.as_mut()) {
                items.retain(|i| i.code != code);
            }
        } else {
            let reply = Reply::default();
            let cmd = CommunityCommand::GroupInviteRevoke { channel_id, code: code.clone(), reply: reply.clone() };
            if cmd.check(cx.state).is_ok() {
                if let Some(l) = cx.view.friends_ui.link.as_mut() {
                    (l.revoking, l.note) = (Some((code, reply)), None);
                }
                cx.cmd.send(Command::Community(cmd));
            }
        }
    }
    if make && !offline {
        let slot = GroupInviteMade::default();
        if let Some(l) = cx.view.friends_ui.link.as_mut() {
            (l.making, l.note) = (Some(slot.clone()), None);
        }
        cx.cmd.send(Command::Community(CommunityCommand::GroupInviteCreate { channel_id, slot }));
    }
}

/// Takes the answers that arrived.
fn poll(cx: &mut UiCx<'_>) {
    let Some(l) = cx.view.friends_ui.link.as_mut() else { return };
    if let Some(slot) = l.list.clone() {
        match std::mem::take(&mut *lock(&slot)) {
            Fetch::Ready(v) => (l.list, l.items) = (None, Some(Ok(v))),
            Fetch::Failed(e) => (l.list, l.items) = (None, Some(Err(e))),
            Fetch::Loading => {}
        }
    }
    if let Some(slot) = l.making.clone() {
        match std::mem::take(&mut *lock(&slot)) {
            Fetch::Ready(i) => {
                l.making = None;
                if let Some(Ok(items)) = &mut l.items {
                    items.insert(0, i);
                } else {
                    l.items = Some(Ok(vec![i]));
                }
            }
            Fetch::Failed(e) => (l.making, l.note) = (None, Some(format!("Could not create the link: {e}"))),
            Fetch::Loading => {}
        }
    }
    if let Some((code, reply)) = l.revoking.clone()
        && let Some(r) = lock(&reply).take()
    {
        l.revoking = None;
        match r {
            Ok(()) => {
                if let Some(Ok(items)) = &mut l.items {
                    items.retain(|i| i.code != code);
                }
            }
            Err(e) => l.note = Some(format!("Could not revoke the link: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    #[test]
    fn expiry_reads_in_hours_then_minutes() {
        let now = Utc::now();
        let at = |d: Duration| Some((now + d).to_rfc3339());
        assert_eq!(expires_text(at(Duration::hours(47) + Duration::minutes(30)).as_deref(), now), "Expires in 47 hours");
        assert_eq!(expires_text(at(Duration::minutes(61)).as_deref(), now), "Expires in 1 hour");
        assert_eq!(expires_text(at(Duration::minutes(12)).as_deref(), now), "Expires in 12 minutes");
        assert_eq!(expires_text(at(Duration::seconds(-5)).as_deref(), now), "Expired");
        assert_eq!(expires_text(None, now), "Never expires");
        assert_eq!(expires_text(Some("soon"), now), "Never expires");
    }
}
