//! The social items of a user's and a DM's menu (member list, voice users, friend rows, DM rows):
//! Message, calls, Edit name, the relationship items and a group owner's items.

use super::*;

/// Social items of a user's menu (member list, voice users, friend rows): Message, then the
/// relationship items.
pub fn user_menu_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    if cx.state.me.as_ref().is_some_and(|m| m.id == user) {
        return;
    }
    if menu_item(ui, "Message", MenuIcon::Glyph("💬"), cx.theme.colors.text.to_color32()) {
        message_user(cx, user);
    }
    call_items(ui, cx, user);
    invite_submenu(ui, cx, user);
    note_row(ui, cx, user);
    name_submenu(ui, cx, user);
    apps_submenu(ui, cx, user);
    relationship_items(ui, cx, user, ContextLocation::ContextMenu);
    group_owner_items(ui, cx, user);
}

/// Add note / Edit note: the popout card of that person with the Note box focused. Not inside
/// their full profile, which has the box in view.
fn note_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    if matches!(cx.view.modal, Some(Modal::Profile { user_id, .. }) if user_id == user) {
        return;
    }
    let guild = cx.state.selected_guild;
    let has = cx.state.profile(user, guild).and_then(|e| e.result.as_ref()?.as_ref().ok()?.note.clone()).is_some_and(|n| !n.is_empty());
    if menu_item(ui, if has { "Edit note" } else { "Add note" }, MenuIcon::Icon(Icon::Edit), cx.theme.colors.text.to_color32()) {
        let at = ui.ctx().input(|i| i.pointer.latest_pos()).unwrap_or(ui.min_rect().left_top());
        super::super::profile::open_for_note(cx, ui.ctx(), user, guild, at);
    }
}

/// The open group DM, when I own it and `user` is one of its other members.
pub fn owned_group_with(state: &AppState, user: Id) -> Option<Id> {
    let (me, ch) = (state.me.as_ref()?.id, state.channels.get(&state.selected_channel?)?);
    (ch.kind == channel_type::GROUP_DM && ch.owner_id == Some(me) && user != me && ch.recipient_ids.contains(&user)).then_some(ch.id)
}

/// In a group I own: hand it to this member, or remove them (both ask first).
fn group_owner_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    let Some(channel) = owned_group_with(cx.state, user) else { return };
    let (text, danger) = (cx.theme.colors.text.to_color32(), cx.theme.colors.danger.to_color32());
    if menu_item(ui, "Make group owner", MenuIcon::Icon(Icon::Crown), text) {
        open_ask(cx, Ask::MakeOwner { channel, user });
    }
    if menu_item(ui, "Remove from group", MenuIcon::Icon(Icon::PersonRemove), danger) {
        open_ask(cx, Ask::RemoveMember { channel, user });
    }
}

/// Start (or Join) Voice / Video Call: opens our DM with `user` and calls there, like its header
/// buttons (one click, one ring). Only with that DM cached (a new DM would need a second
/// step after `ChannelOpened`) and while I'm not in its call.
pub(super) fn call_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    let Some(dm) = cx.state.dm_with(user).filter(|dm| cx.state.voice.channel_id != Some(*dm)) else { return };
    let verb = if cx.state.call_in(dm) { "Join" } else { "Start" };
    let text = cx.theme.colors.text.to_color32();
    for (video, what, icon) in [(false, "voice", Icon::Phone), (true, "video", Icon::Camera)] {
        // Linux / macOS: no camera yet, so no video call (disabled with the reason).
        let item = ui.add_enabled_ui(!video || crate::voice::video::capture::SUPPORTED, |ui| menu_item(ui, &format!("{verb} {what} call"), MenuIcon::Icon(icon), text));
        let _ = item.response.on_disabled_hover_text(crate::voice::video::capture::NO_VIDEO_CALL);
        if item.inner {
            super::super::dm_call::open_and_join(cx, dm, video);
        }
    }
}

/// Add Friend / Accept / Cancel Request / Remove Friend, then Block / Unblock.
pub(super) fn relationship_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id, location: ContextLocation) {
    use relationship_type::*;
    if cx.state.me.as_ref().is_some_and(|m| m.id == user) {
        return;
    }
    let (text, danger) = (cx.theme.colors.text.to_color32(), cx.theme.colors.danger.to_color32());
    let kind = cx.state.social.relationships.get(&user).map(|r| r.kind);
    match kind {
        Some(FRIEND) => {
            if menu_item(ui, "Remove friend", MenuIcon::Glyph("➖"), danger) {
                ask_remove(cx, user, location);
            }
        }
        Some(INCOMING) => {
            if menu_item(ui, "Accept friend request", MenuIcon::Glyph("✔"), text) {
                add_friend(cx, user, location);
            }
        }
        Some(OUTGOING) => {
            if menu_item(ui, "Cancel friend request", MenuIcon::Glyph("✖"), text) {
                remove(cx, user, location);
            }
        }
        _ if can_add_friend(cx.state, user) && menu_item(ui, "Add friend", MenuIcon::Glyph("➕"), text) => add_friend(cx, user, location),
        _ => {}
    }
    if kind == Some(BLOCKED) {
        if menu_item(ui, "Unblock", MenuIcon::Glyph("🔓"), text) {
            remove(cx, user, location);
        }
    } else {
        let ignored = is_ignored(cx.state, user);
        let (label, icon) = if ignored { ("Unignore", Icon::Eye) } else { ("Ignore", Icon::EyeOff) };
        if menu_item(ui, label, MenuIcon::Icon(icon), text) {
            set_ignored(cx, user, !ignored, location);
        }
        if menu_item(ui, "Block", MenuIcon::Glyph("🚫"), danger) {
            ask_block(cx, user, location);
        }
    }
}

/// Social items of a DM row's menu: a group's Add Friends, Rename and Leave (asks); a 1:1 DM's
/// relationship items for the other user.
pub fn dm_menu_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, channel_id: Id) {
    let Some(ch) = cx.state.channels.get(&channel_id) else { return };
    let (group, other) = (ch.kind == channel_type::GROUP_DM, ch.recipient_ids.first().copied());
    let (text, danger) = (cx.theme.colors.text.to_color32(), cx.theme.colors.danger.to_color32());
    if !group {
        if let Some(u) = other {
            name_submenu(ui, cx, u);
            relationship_items(ui, cx, u, ContextLocation::ContextMenu);
        }
        return;
    }
    if menu_item(ui, "Add friends", MenuIcon::Glyph("➕"), text) {
        open_picker(cx, Some(channel_id));
    }
    if menu_item(ui, "Rename group", MenuIcon::Glyph("✏"), text) {
        cx.view.friends_ui.rename = Some(cx.state.channels.get(&channel_id).and_then(|c| c.name.clone()).unwrap_or_default());
        cx.view.modal = Some(Modal::GroupDm { channel_id: Some(channel_id) });
    }
    if menu_item(ui, "Change icon", MenuIcon::Icon(Icon::Media), text)
        && let Some(path) = rfd::FileDialog::new().set_title("Group icon").add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
    {
        cx.cmd.send(Command::Social(SocialCommand::SetGroupIcon { channel_id, path: Some(path) }));
    }
    if cx.state.channels.get(&channel_id).is_some_and(|c| c.icon.is_some()) && menu_item(ui, "Remove icon", MenuIcon::Icon(Icon::Trash), text) {
        cx.cmd.send(Command::Social(SocialCommand::SetGroupIcon { channel_id, path: None }));
    }
    if menu_item(ui, "Leave group", MenuIcon::Glyph("🚪"), danger) {
        open_ask(cx, Ask::Leave { channel: channel_id, quiet: false });
    }
}

/// The servers I may invite to, each with the channel the invite points to (the open channel of
/// that server, else its first listed one), in the server bar's order.
fn invite_targets(state: &AppState) -> Vec<(Id, Id)> {
    use crate::backend::AccountCommand;
    use crate::state::SidebarItem;
    use crate::state::account::ServerBarItem;
    let ids = state.server_bar().into_iter().flat_map(|i| match i {
        ServerBarItem::Guild(g) => vec![g],
        ServerBarItem::Folder(f) => f.guild_ids,
    });
    ids.filter_map(|g| {
        let open = state.selected_channel.filter(|c| state.channels.get(c).is_some_and(|c| c.guild_id == Some(g) && !c.is_thread()));
        let first = || state.sidebar_channels(g).into_iter().find_map(|i| if let SidebarItem::Channel { id } = i { Some(id) } else { None });
        let channel_id = open.or_else(first)?;
        let allowed = state.account_check(&AccountCommand::CreateInvite { channel_id, max_age: 0, max_uses: 0, temporary: false });
        (state.guild(g).is_some_and(|g| !g.unavailable) && allowed.is_ok()).then_some((g, channel_id))
    })
    .collect()
}

/// Apps ▸: the user commands (type 2) of the apps usable in the open channel, the ones I ran most
/// first, from the command index already fetched. Opening the menu sends nothing; with no index
/// the item offers "Load apps" (one request on the click); with an index and no command it is not
/// shown. Not shown without an open channel (the Friends page): the app answers in a channel. A
/// click runs one command on this person.
fn apps_submenu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    use super::super::composer::commands as cmds;
    let Some(ch) = cx.state.selected_channel else { return };
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let mut hits = cmds::user_commands(cx.state, ch);
    let index = cx.state.channel_commands(ch);
    if hits.is_empty() && !index.ready.is_empty() && !index.loading {
        return;
    }
    cmds::most_run_first(&mut hits, &cx.settings.command_uses);
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let (mut run, mut load) = (None, false);
    egui::containers::menu::SubMenuButton::new(RichText::new("Apps").color(text)).ui(ui, |ui| {
        menu_setup(ui);
        if !hits.is_empty() {
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([true, true]).show(ui, |ui| {
                for h in &hits {
                    if menu_item(ui, &h.menu_label(), MenuIcon::Glyph(""), text) {
                        run = Some(h.clone());
                    }
                }
            });
        } else if index.loading {
            ui.label(RichText::new("Loading apps…").color(muted));
        } else if index.failed.is_some() {
            ui.label(RichText::new("Could not load apps").color(muted));
            load = menu_item(ui, "Try again", MenuIcon::Glyph(""), text);
        } else {
            // Nothing is asked for on hover: the click asks, once.
            load = menu_item(ui, "Load apps", MenuIcon::Glyph(""), text);
        }
    });
    if load {
        cmds::fetch(cx, ch, index.failed.is_some());
    }
    if let Some(h) = run {
        cmds::run_on_user(cx, ch, guild_id, &h, user);
    }
}

/// Invite to server ▸: my servers I may invite to; one click sends one invite message to that
/// person's DM. Not for bots (they have no DM). With no such server the row is off and says why.
fn invite_submenu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user: Id) {
    if cx.state.users.get(&user).is_some_and(|u| u.bot) {
        return;
    }
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let targets = invite_targets(cx.state);
    if targets.is_empty() {
        let row = ui.add_enabled_ui(false, |ui| menu_item(ui, "Invite to server", MenuIcon::Icon(Icon::PersonAdd), muted));
        row.response.on_disabled_hover_text("You can't create invites in any of your servers.");
        return;
    }
    let name = cx.state.friend_name(user);
    let dm = cx.state.dm_with(user);
    let mut send = None;
    egui::containers::menu::SubMenuButton::new(RichText::new("Invite to server").color(text)).ui(ui, |ui| {
        menu_setup(ui);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for &(guild, channel_id) in &targets {
                let label = cx.state.guild(guild).map_or_else(String::new, |g| g.name.clone());
                if menu_item(ui, &label, MenuIcon::Icon(Icon::PersonAdd), text) {
                    send = Some((guild, channel_id));
                }
            }
        });
    });
    if let Some((_, channel_id)) = send {
        cx.cmd.send(Command::Social(SocialCommand::InviteUser { user_id: user, channel_id, dm }));
        cx.view.toast(format!("Sending the invite to {name}"), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Guild, User};

    fn state() -> AppState {
        let mut s = AppState::default();
        s.me = Some(User { id: Id(1), ..Default::default() });
        // Server 10 is mine (the owner may invite), server 20 is someone else's and gives me nothing.
        for (g, owner, ch) in [(10, 1, 11), (20, 2, 21)] {
            s.guilds.push(Guild { id: Id(g), owner_id: Id(owner), ..Default::default() });
            s.channels.insert(Id(ch), Channel { id: Id(ch), guild_id: Some(Id(g)), kind: channel_type::GUILD_TEXT, ..Default::default() });
        }
        s
    }

    #[test]
    fn invites_go_only_to_servers_where_i_may_invite() {
        let mut s = state();
        assert_eq!(invite_targets(&s), vec![(Id(10), Id(11))]);
        s.guilds[0].unavailable = true;
        assert_eq!(invite_targets(&s), vec![], "an unavailable server");
    }

    #[test]
    fn the_open_channel_of_a_server_is_the_invite_channel() {
        let mut s = state();
        s.channels.insert(Id(12), Channel { id: Id(12), guild_id: Some(Id(10)), kind: channel_type::GUILD_TEXT, ..Default::default() });
        s.selected_channel = Some(Id(12));
        assert_eq!(invite_targets(&s), vec![(Id(10), Id(12))]);
    }
}
