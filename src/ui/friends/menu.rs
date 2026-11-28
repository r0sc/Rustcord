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
    name_submenu(ui, cx, user);
    relationship_items(ui, cx, user, ContextLocation::ContextMenu);
    group_owner_items(ui, cx, user);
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
