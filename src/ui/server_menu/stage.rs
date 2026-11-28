//! The stage items of a member's menu: Invite to speak for someone in a stage's audience, Move to
//! audience for a speaker. Offered only where `StageAction::check` lets the request through; each
//! click sends one request.

use super::*;
use crate::backend::StageAction;

/// What I may do to a member who is in a stage channel of this server.
pub(super) struct StageItems {
    channel: Id,
    invite: bool,
    audience: bool,
}

impl StageItems {
    pub(super) fn any(&self) -> bool {
        self.invite || self.audience
    }
}

/// None when the member is not in a stage channel here.
pub(super) fn items_for(state: &AppState, guild_id: Id, user_id: Id) -> Option<StageItems> {
    let channel = crate::backend::voice_channel_of(state, guild_id, user_id)?;
    if state.channels.get(&channel)?.kind != ct::GUILD_STAGE_VOICE {
        return None;
    }
    let ok = |a: StageAction| a.check(state, channel).is_ok();
    Some(StageItems { channel, invite: ok(StageAction::Speaker(Some(user_id))), audience: ok(StageAction::Audience(Some(user_id))) })
}

pub(super) fn items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, user_id: Id, it: &StageItems) {
    let text = cx.theme.colors.text.to_color32();
    let action = if it.invite && menu_item(ui, "Invite to speak", MenuIcon::Icon(Icon::Stage), text) {
        Some(StageAction::Speaker(Some(user_id)))
    } else if it.audience && menu_item(ui, "Move to audience", MenuIcon::Icon(Icon::Stage), text) {
        Some(StageAction::Audience(Some(user_id)))
    } else {
        None
    };
    if let Some(a) = action {
        super::super::call::stage_page::send(cx, it.channel, a);
    }
}
