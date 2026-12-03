//! Sending one sticker from the picker's Stickers tab: one POST per click, as a reply when the
//! reply bar is open. The picker has already checked Nitro, Use External Stickers and slowmode;
//! the message arrives as MESSAGE_CREATE, a refusal as a toast.

use super::super::UiCx;
use super::next_nonce;
use crate::backend::{ChatCommand, Command, ReplyTo};
use crate::model::Id;

pub(super) fn send(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, sticker_id: Id) {
    let nonce = next_nonce(super::unix_ms()).to_string();
    let reply = cx
        .view
        .reply_to
        .take_if(|r| r.0 == ch)
        .map(|(_, message_id, mention_author)| ReplyTo { message_id, guild_id, mention_author });
    cx.cmd.send(Command::Chat(ChatCommand::SendSticker { channel_id: ch, sticker_id, nonce, reply }));
    cx.view.scroll_to_bottom = true;
}
