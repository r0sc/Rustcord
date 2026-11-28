//! Following an announcement channel: a Follow button in its header opens a dialog where the
//! user picks a server and a text channel in it where they manage webhooks; Discord then
//! delivers the channel's published posts there. One `POST /channels/{c}/followers` on the
//! click of Follow, once; Discord's refusal stays in the dialog.

use super::*;
use crate::model::perm;
use crate::state::chat::FollowDraft;
use crate::state::AppState;

/// Width the header button takes (button and gap).
pub(super) const BUTTON_W: f32 = 80.0;

/// Channels in `guild` that can take a followed channel: text channels I may see and manage
/// webhooks in (Discord refuses anything else).
fn targets(state: &AppState, guild: Id) -> Vec<(Id, String)> {
    let need = perm::VIEW_CHANNEL | perm::MANAGE_WEBHOOKS;
    let mut v: Vec<_> = state.channels.values().filter(|c| c.guild_id == Some(guild) && c.kind == channel_type::GUILD_TEXT).collect();
    v.sort_by_key(|c| (c.position, c.id));
    v.into_iter().filter(|c| state.channel_permissions(c.id) & need == need).map(|c| (c.id, state.channel_name(c.id))).collect()
}

/// A server and the channels in it that can take a follow.
type Choice = (Id, String, Vec<(Id, String)>);

/// Servers with at least one such channel, with their channels.
fn choices(state: &AppState) -> Vec<Choice> {
    state.guilds.iter().filter_map(|g| Some((g.id, g.name.clone(), targets(state, g.id))).filter(|(_, _, t)| !t.is_empty())).collect()
}

/// The Follow button of an announcement channel's header (right to left layout, so it goes
/// before the other tools).
pub(super) fn header_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id) {
    if !is_announcement(cx.state, ch) {
        return;
    }
    let r = button(ui, pal, Btn::Secondary, "Follow", true).on_hover_text("Get this channel's announcements in a channel of your own");
    if r.clicked() {
        open(cx.state, ch);
    }
}

pub(super) fn is_announcement(state: &AppState, ch: Id) -> bool {
    state.channels.get(&ch).is_some_and(|c| c.kind == channel_type::GUILD_ANNOUNCEMENT && c.guild_id.is_some())
}

fn open(state: &mut AppState, source: Id) {
    let list = choices(state);
    // Start in the server being read when it qualifies, else the first one.
    let here = state.channels.get(&source).and_then(|c| c.guild_id);
    let guild = list.iter().map(|c| c.0).find(|g| Some(*g) == here).or_else(|| list.first().map(|c| c.0));
    let target = guild.and_then(|g| list.iter().find(|c| c.0 == g)).and_then(|c| c.2.first()).map(|c| c.0);
    state.chat.components.follow = Some(FollowDraft { source, guild, target, ..Default::default() });
}

/// The dialog while it is open; Esc and the × close it (not while the request is out).
pub(super) fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(mut d) = cx.state.chat.components.follow.clone() else { return };
    if cx.state.selected_channel != Some(d.source) {
        cx.state.chat.components.follow = None;
        return;
    }
    let list = choices(cx.state);
    let name = cx.state.channel_name(d.source);
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let mut act = None;
    let resp = super::super::dialog_closable(ctx, &theme, "rc_follow", 440.0, &format!("Follow #{name}"), !d.busy, |ui| {
        ui.label(RichText::new("Its published announcements will be posted in the channel you pick. You need Manage Webhooks there.").color(pal.muted));
        if list.is_empty() {
            ui.add_space(4.0);
            callout(ui, &pal, Callout::Info, "You don't manage webhooks in any text channel yet. Ask a server admin for the Manage Webhooks permission.");
        } else {
            ui.add_space(8.0);
            ui.label(RichText::new("Server").color(pal.muted).size(pal.meta()));
            let shown = list.iter().find(|c| Some(c.0) == d.guild).map(|c| c.1.clone()).unwrap_or_default();
            ui.add_enabled_ui(!d.busy, |ui| {
                egui::ComboBox::from_id_salt("rc_follow_guild").width(ui.available_width()).selected_text(shown).icon(super::super::user_settings::combo_icon).show_ui(ui, |ui| {
                    for (id, gname, targets) in &list {
                        if ui.selectable_label(d.guild == Some(*id), gname).clicked() && d.guild != Some(*id) {
                            d.guild = Some(*id);
                            d.target = targets.first().map(|t| t.0);
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new("Channel").color(pal.muted).size(pal.meta()));
                let channels = list.iter().find(|c| Some(c.0) == d.guild).map_or(&[][..], |c| &c.2[..]);
                let shown = channels.iter().find(|c| Some(c.0) == d.target).map(|c| format!("#{}", c.1)).unwrap_or_default();
                egui::ComboBox::from_id_salt("rc_follow_channel").width(ui.available_width()).selected_text(shown).icon(super::super::user_settings::combo_icon).show_ui(ui, |ui| {
                    for (id, cname) in channels {
                        if ui.selectable_label(d.target == Some(*id), format!("#{cname}")).clicked() {
                            d.target = Some(*id);
                        }
                    }
                });
            });
        }
        if let Some(e) = &d.error {
            ui.add_space(4.0);
            callout(ui, &pal, Callout::Danger, e);
        }
        super::super::dialog_buttons(ui, &theme, if d.busy { "Following…" } else { "Follow" }, false, d.target.is_some() && !d.busy)
    });
    match resp.inner {
        Some(true) => act = Some(true),
        Some(false) => act = Some(false),
        None => {}
    }
    if act == Some(false) || (resp.should_close() && !d.busy) {
        cx.state.chat.components.follow = None;
        ctx.request_repaint();
        return;
    }
    if act == Some(true)
        && let Some(target) = d.target
    {
        d.busy = true;
        d.error = None;
        cx.cmd.send(Command::Chat(ChatCommand::FollowChannel { source: d.source, target }));
    }
    cx.state.chat.components.follow = Some(d);
}

/// `RUSTCORD_MSG_DEMO=follow` (offline only): the dialog opens on the open channel, once, when it
/// is an announcement channel; `follow-pick` first lets @everyone manage webhooks in the demo
/// servers (local only) so there is something to pick. Nothing is sent.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !crate::config::offline_mode() || !(super::demo("follow") || super::demo("follow-pick")) || !is_announcement(cx.state, ch) {
        return;
    }
    ONCE.call_once(|| {
        if super::demo("follow-pick") {
            for g in &mut cx.state.guilds {
                let id = g.id;
                if let Some(r) = g.roles.iter_mut().find(|r| r.id == id) {
                    r.permissions = crate::model::Perms(r.permissions.0 | perm::MANAGE_WEBHOOKS);
                }
            }
        }
        open(cx.state, ch);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Guild, Member, Perms, Role, User};

    const ME: Id = Id(1);

    /// Two servers, each with an announcement channel, a text channel and a voice channel; I hold
    /// `mine` in the first and `theirs` in the second.
    #[allow(clippy::field_reassign_with_default)] // AppState has private fields: no struct update outside state/
    fn state(mine: u64, theirs: u64) -> AppState {
        let mut s = AppState::default();
        s.me = Some(User { id: ME, ..Default::default() });
        for (g, bits) in [(Id(10), mine), (Id(20), theirs)] {
            s.guilds.push(Guild { id: g, name: format!("g{}", g.0), owner_id: Id(99), roles: vec![Role { id: g, permissions: Perms(perm::VIEW_CHANNEL | bits), ..Default::default() }], ..Default::default() });
            s.my_members.insert(g, Member::default());
            for (i, kind) in [channel_type::GUILD_ANNOUNCEMENT, channel_type::GUILD_TEXT, channel_type::GUILD_VOICE].into_iter().enumerate() {
                let id = Id(g.0 * 10 + i as u64);
                s.channels.insert(id, Channel { id, kind, guild_id: Some(g), name: Some(format!("c{}", id.0)), position: i as i32, ..Default::default() });
            }
        }
        s
    }

    #[test]
    fn only_text_channels_where_i_manage_webhooks_can_take_a_follow() {
        let s = state(perm::MANAGE_WEBHOOKS, 0);
        assert_eq!(targets(&s, Id(10)).iter().map(|t| t.0).collect::<Vec<_>>(), vec![Id(101)], "not the announcement or voice channel");
        assert!(targets(&s, Id(20)).is_empty());
        let list = choices(&s);
        assert_eq!(list.len(), 1, "a server without one is not offered");
        assert_eq!(list[0].0, Id(10));
    }

    #[test]
    fn the_dialog_starts_in_the_server_being_read_when_it_qualifies() {
        let mut s = state(perm::MANAGE_WEBHOOKS, perm::MANAGE_WEBHOOKS);
        open(&mut s, Id(200));
        let d = s.chat.components.follow.clone().unwrap();
        assert_eq!((d.source, d.guild, d.target), (Id(200), Some(Id(20)), Some(Id(201))));
        let mut s = state(perm::MANAGE_WEBHOOKS, 0);
        open(&mut s, Id(200));
        assert_eq!(s.chat.components.follow.as_ref().and_then(|d| d.guild), Some(Id(10)), "the first that qualifies");
        let mut s = state(0, 0);
        open(&mut s, Id(100));
        let d = s.chat.components.follow.as_ref().unwrap();
        assert!(d.guild.is_none() && d.target.is_none(), "nothing to pick: the dialog says so");
    }

    #[test]
    fn only_announcement_channels_can_be_followed() {
        let s = state(0, 0);
        assert!(is_announcement(&s, Id(100)));
        assert!(!is_announcement(&s, Id(101)));
        assert!(!is_announcement(&s, Id(999)));
    }
}
