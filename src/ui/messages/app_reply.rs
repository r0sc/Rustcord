//! What marks an app's reply: "<app> is thinking" while a deferred reply waits for its app
//! (message flag LOADING), and "Only you can see this" with "Dismiss message" under a reply
//! only I see (flag EPHEMERAL). Static text; nothing here moves.

use super::*;

/// The line of a deferred reply that has nothing else to show yet.
pub(super) fn thinking(ui: &mut egui::Ui, pal: &Pal, msg: &Message) {
    if msg.is_loading() && msg.content.is_empty() && msg.attachments.is_empty() && msg.embeds.is_empty() {
        ui.label(RichText::new(thinking_text(msg.author.display_name())).italics().color(pal.muted));
    }
}

fn thinking_text(app: &str) -> String {
    format!("{app} is thinking\u{2026}")
}

/// `RUSTCORD_MSG_DEMO=thinking` (offline only): a deferred reply that has not been answered.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
    if !crate::config::offline_mode() || !demo("thinking") {
        return;
    }
    let author = super::super::forward::demo_author(cx.state);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let Some(list) = cx.state.messages.get_mut(&ch) else { return };
    let Some(newest) = list.msgs.last().map(|m| (m.id, m.timestamp.clone())) else { return };
    list.msgs.push(Message { id: Id(newest.0.0 + (1 << 22)), channel_id: ch, guild_id, author, timestamp: newest.1, flags: crate::model::message_flag::LOADING, ..Message::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thinking_line_names_the_app() {
        assert_eq!(thinking_text("Poll Bot"), "Poll Bot is thinking\u{2026}");
    }
}
