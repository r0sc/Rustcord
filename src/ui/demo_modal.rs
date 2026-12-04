//! Test hook `RUSTCORD_OPEN=modal:<name>`: a modal opened over the demo state (moved out of mod.rs).

use super::Modal;
use crate::state::AppState;

/// Test hook `RUSTCORD_OPEN=modal:<name>`: create-thread / new-post (the open channel), profile
/// (the lowest cached user id other than me and the open guild's owner), group-dm, create-channel / create-category / invite (the open
/// guild / channel), join-server, kick / ban (that user in the open guild), custom-status, privacy
/// (the open guild's Privacy Settings), apply / apply-rules (the join form for the open guild with
/// sample questions / only its rules), new-space, edit-spaces (with `RUSTCORD_DEMO_SPACES=1`), cleanup (with `RUSTCORD_DEMO_LAST_OPENED=1`).
pub(super) fn demo_modal(state: &AppState, name: &str) -> Option<Modal> {
    let (ch, g) = (state.selected_channel, state.selected_guild);
    let me = state.me.as_ref().map(|u| u.id);
    let owner = state.guilds.iter().find(|x| Some(x.id) == g).map(|x| x.owner_id);
    let user = || state.users.keys().filter(|&&u| Some(u) != me && Some(u) != owner).min().copied();
    Some(match name {
        "create-thread" => Modal::CreateThread { channel_id: ch?, from_message: None },
        "create-poll" => Modal::CreatePoll { channel_id: ch? },
        "new-post" => Modal::NewForumPost { forum_id: ch? },
        "profile" => Modal::Profile { user_id: user()?, guild_id: g },
        "group-dm" => Modal::GroupDm { channel_id: None },
        "create-channel" | "create-category" => Modal::CreateChannel { guild_id: g?, parent_id: None, category: name == "create-category" },
        "invite" => Modal::Invite { guild_id: g?, channel_id: ch? },
        "join-server" => Modal::JoinServer,
        "new-space" => Modal::NewSpace,
        "edit-spaces" => Modal::EditSpaces,
        "cleanup" => Modal::Cleanup,
        "kick" | "ban" => Modal::Moderate { guild_id: g?, user_id: user()?, ban: name == "ban" },
        "custom-status" => Modal::CustomStatus,
        // The newest message of the open channel.
        "remind" => Modal::Remind { channel_id: ch?, message_id: state.messages.get(&ch?)?.msgs.last()?.id },
        "forward" => Modal::Forward { channel_id: ch?, message_id: state.messages.get(&ch?)?.msgs.last()?.id },
        "privacy" => Modal::PrivacySettings { guild_id: g? },
        // Sample questions instead of a fetch (`server_menu::demo_verification`).
        "apply" | "apply-rules" => Modal::JoinApplication { guild_id: g? },
        _ => return None,
    })
}
