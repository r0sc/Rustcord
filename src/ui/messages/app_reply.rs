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

/// The line under a reply only I see: who can see it, and a link that removes it from my view
/// (nothing is sent; Discord drops such replies by itself after a while).
pub(super) fn ephemeral(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !msg.is_ephemeral() {
        return;
    }
    let pal = lc.pal;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        vector_icon(ui, Icon::Eye, 14.0, pal.muted, Color32::TRANSPARENT);
        ui.label(RichText::new("Only you can see this").size(pal.meta()).color(pal.muted));
        ui.label(RichText::new("·").size(pal.meta()).color(pal.muted));
        let r = ui.add(Label::new(RichText::new("Dismiss message").size(pal.meta()).color(pal.link)).sense(Sense::click()).selectable(false)).on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss message"));
        if r.has_focus() {
            focus_ring(ui, &pal, r.rect.expand(2.0), 2.0);
        }
        if r.clicked() {
            cx.state.dismiss_message(lc.ch, msg.id);
        }
    });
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

/// `RUSTCORD_MSG_DEMO=ephemeral` (offline only): a reply only I see, with a button.
pub(super) fn demo_ephemeral(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
    if !crate::config::offline_mode() || !demo("ephemeral") {
        return;
    }
    let author = super::super::forward::demo_author(cx.state);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let Some(list) = cx.state.messages.get_mut(&ch) else { return };
    let Some(newest) = list.msgs.last().map(|m| (m.id, m.timestamp.clone())) else { return };
    let flags = crate::model::message_flag::EPHEMERAL;
    list.msgs.push(Message { id: Id(newest.0.0 + (1 << 22)), channel_id: ch, guild_id, author, timestamp: newest.1, flags, content: "Your report is saved. Nobody else sees this message.".into(), ..Message::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thinking_line_names_the_app() {
        assert_eq!(thinking_text("Poll Bot"), "Poll Bot is thinking\u{2026}");
    }
}
