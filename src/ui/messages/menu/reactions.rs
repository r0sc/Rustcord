//! "View reactions": a dialog with one tab per emoji of a message and the people who reacted with
//! it. Your own row has a remove button; with Manage Messages every row has one, and the footer
//! clears the open emoji ("Remove all reactions" is in the message menu). The list rides on `ChatState::reaction_users` (one view at a time, as for WhoReacted's
//! tooltip); which message and tab are open lives in egui memory, so nothing else has to know.

use super::*;
use crate::model::Reaction;
use crate::state::chat::ReactionUsersView;

/// The open dialog: where, and the tab (None = the first emoji).
#[derive(Clone)]
struct Open {
    ch: Id,
    mid: Id,
    emoji: Option<Emoji>,
}

fn state_id() -> egui::Id {
    egui::Id::unique("rc_reactions_dialog")
}

/// Whether the dialog is open (messages.rs `overlay_open`: Esc belongs to it).
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Open>(state_id())).is_some()
}

/// A reaction made only of Super Reactions: its list and its removals use type 1.
fn burst_only(r: &Reaction) -> bool {
    r.count_details.normal == 0 && r.count_details.burst > 0
}

/// "View reactions" on message `mid` of `ch`.
pub(super) fn open(ctx: &egui::Context, ch: Id, mid: Id) {
    ctx.data_mut(|d| d.insert_temp(state_id(), Open { ch, mid, emoji: None }));
    ctx.request_repaint();
}

/// The tab to show: the asked one while the message still carries it, else the first emoji.
fn selected<'a>(reactions: &'a [Reaction], asked: Option<&Emoji>) -> Option<&'a Reaction> {
    asked.and_then(|e| reactions.iter().find(|r| same_emoji(&r.emoji, e))).or_else(|| reactions.first())
}

/// What the shared who-reacted view says about the tab I want.
#[derive(Debug, PartialEq, Eq)]
enum Fetch {
    /// It is the list of this tab (maybe still loading).
    Mine,
    /// Another list is on its way (the tooltip's); wait for it.
    Wait,
    /// Nothing, or a finished list of something else: ask for this tab.
    Ask,
}

fn fetch_state(view: Option<&ReactionUsersView>, ch: Id, mid: Id, emoji: &Emoji) -> Fetch {
    match view {
        Some(v) if v.channel_id == ch && v.message_id == mid && v.emoji == *emoji => Fetch::Mine,
        Some(v) if v.loading => Fetch::Wait,
        _ => Fetch::Ask,
    }
}

fn close(ctx: &egui::Context, cx: &mut UiCx<'_>, o: &Open) {
    ctx.data_mut(|d| d.remove::<Open>(state_id()));
    // Hand the shared list back so hovering a reaction can fill it again.
    if cx.state.chat.reaction_users.as_ref().is_some_and(|v| (v.channel_id, v.message_id) == (o.ch, o.mid)) {
        cx.state.chat.reaction_users = None;
    }
}

/// `RUSTCORD_MSG_DEMO=reactions`: the dialog on the first cached message with reactions, listing
/// the channel's authors as the people who reacted (no request).
fn demo_open(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !demo("reactions") || lc.panel || DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(m) = shown(cx.state, lc.ch).iter().find(|m| !m.reactions.is_empty()) else { return };
    let (mid, emoji) = (m.id, m.reactions[0].emoji.clone());
    let mut users: Vec<User> = Vec::new();
    for m in shown(cx.state, lc.ch) {
        if !users.iter().any(|u| u.id == m.author.id) {
            users.push(m.author.clone());
        }
    }
    cx.state.chat.reaction_users = Some(ReactionUsersView { channel_id: lc.ch, message_id: mid, emoji, users, ..Default::default() });
    open(ctx, lc.ch, mid);
}

/// Once per pass and list, after the other message-list dialogs.
pub(super) fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx) {
    demo_open(ctx, cx, lc);
    let Some(mut o) = ctx.data(|d| d.get_temp::<Open>(state_id())) else { return };
    // Asked by the other list (chat / thread panel); the chat's list drops one left on neither.
    if o.ch != lc.ch && (lc.panel || on_screen(cx, o.ch)) {
        return;
    }
    let reactions: Vec<Reaction> = shown(cx.state, o.ch).iter().find(|m| m.id == o.mid).map(|m| m.reactions.clone()).unwrap_or_default();
    if o.ch != lc.ch || reactions.is_empty() {
        close(ctx, cx, &o);
        return;
    }
    let Some((sel, burst)) = selected(&reactions, o.emoji.as_ref()).map(|r| (r.emoji.clone(), burst_only(r))) else { return };
    match fetch_state(cx.state.chat.reaction_users.as_ref(), o.ch, o.mid, &sel) {
        Fetch::Mine | Fetch::Wait => {}
        Fetch::Ask => {
            cx.state.chat.reaction_users = Some(ReactionUsersView { channel_id: o.ch, message_id: o.mid, emoji: sel.clone(), loading: true, ..Default::default() });
            cx.cmd.send(Command::Chat(ChatCommand::FetchReactionUsers { channel_id: o.ch, message_id: o.mid, emoji: sel.clone(), burst, after: None }));
        }
    }
    let pal = lc.pal;
    let theme = cx.theme.clone();
    let moderator = is_moderator(cx.state, lc);
    let (ch, mid, guild_id, me) = (o.ch, o.mid, lc.guild_id, lc.me);
    let resp = crate::ui::dialog(ctx, &theme, "rc_reactions", 520.0, "Reactions", |ui| {
        let list_h = (ctx.content_rect().height() - 300.0).clamp(120.0, 340.0);
        let mut action = None;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(vec2(168.0, list_h), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical().id_salt("rc_reactions_tabs").max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for r in &reactions {
                        if tab(ui, cx, &pal, r, same_emoji(&r.emoji, &sel)) {
                            o.emoji = Some(r.emoji.clone());
                        }
                    }
                });
            });
            ui.allocate_ui_with_layout(vec2(ui.available_width(), list_h), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical().id_salt("rc_reactions_people").max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    action = people(ui, cx, &pal, (ch, mid), guild_id, &sel, (moderator, me));
                });
            });
        });
        ui.add_space(8.0);
        let footer = crate::ui::dialog_footer(ui, |ui| {
            if moderator && button(ui, &pal, Btn::Danger, "Remove this emoji", true).clicked() {
                return Some(Action::ClearEmoji);
            }
            button(ui, &pal, Btn::Ghost, "Close", true).clicked().then_some(Action::Close)
        });
        action.or(footer)
    });
    ctx.data_mut(|d| d.insert_temp(state_id(), o.clone()));
    match resp.inner {
        Some(Action::Remove(user)) => {
            let me = lc.me == Some(user);
            let cmd = if me && !burst {
                Command::RemoveReaction { channel_id: ch, message_id: mid, emoji: sel.clone() }
            } else {
                Command::Chat(ChatCommand::RemoveUserReaction { channel_id: ch, message_id: mid, emoji: sel.clone(), burst, user_id: (!me).then_some(user) })
            };
            cx.cmd.send(cmd);
            // The gateway's REACTION_REMOVE fixes the count; the row goes at once.
            if let Some(v) = cx.state.chat.reaction_users.as_mut().filter(|v| v.emoji == sel) {
                v.users.retain(|u| u.id != user);
            }
        }
        Some(Action::More) => {
            if let Some(v) = cx.state.chat.reaction_users.as_mut().filter(|v| v.emoji == sel && !v.loading) {
                let after = v.users.last().map(|u| u.id);
                (v.loading, v.error) = (true, None);
                cx.cmd.send(Command::Chat(ChatCommand::FetchReactionUsers { channel_id: ch, message_id: mid, emoji: sel.clone(), burst, after }));
            }
        }
        Some(Action::Retry) => {
            cx.state.chat.reaction_users = None;
        }
        Some(Action::ClearEmoji) => {
            let name = sel.name.clone().unwrap_or_default();
            let shown = if sel.id.is_some() { format!(":{name}:") } else { name };
            close(ctx, cx, &o);
            cx.view.confirm(
                format!("Remove all {shown} reactions"),
                "Everyone's reactions with this emoji are removed from the message. This can't be undone.",
                "Remove",
                Command::Chat(ChatCommand::RemoveEmojiReactions { channel_id: ch, message_id: mid, emoji: sel.clone() }),
            );
        }
        Some(Action::Close) => close(ctx, cx, &o),
        None if resp.should_close() => {
            close(ctx, cx, &o);
            // Esc closes only this: it must not also mark the channel read or cancel a reply.
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        }
        None => {}
    }
}

enum Action {
    Remove(Id),
    More,
    Retry,
    ClearEmoji,
    Close,
}

/// One emoji and its count on the left; true when clicked.
fn tab(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, r: &Reaction, on: bool) -> bool {
    let name = r.emoji.name.clone().unwrap_or_default();
    let label = if r.emoji.id.is_some() { format!(":{name}:") } else { shortcode_label(&name).unwrap_or_else(|| name.clone()) };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, format!("{label}, {}", r.count)));
    if on {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.selected);
    } else if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, pal.radius, pal.tint());
    }
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(20.0));
    match r.emoji.id {
        Some(id) => {
            if let Some(tex) = emoji_texture(ui, cx.images, id, None) {
                Image::from_texture(tex).paint_at(ui, icon);
            }
        }
        None => {
            let glyph = if has_emoji_glyph(ui, &name) { name.as_str() } else { NO_GLYPH };
            ui.painter().text(icon.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(18.0), pal.text);
        }
    }
    let count = ui.painter().layout_no_wrap(r.count.to_string(), FontId::new(pal.meta(), crate::theme::medium_family()), if on { pal.text } else { pal.muted });
    ui.painter().galley(pos2(rect.right() - 10.0 - count.size().x, rect.center().y - count.size().y / 2.0), count.clone(), pal.text);
    let name_w = rect.width() - 40.0 - 20.0 - count.size().x;
    let text = ui.painter().layout(label, FontId::new(pal.size, crate::theme::medium_family()), pal.text, name_w.max(20.0));
    ui.painter().galley(pos2(rect.left() + 38.0, rect.center().y - text.size().y / 2.0), text, pal.text);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// The people who reacted with `emoji`; the row action (remove) or paging, if any.
fn people(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, (ch, mid): (Id, Id), guild_id: Option<Id>, emoji: &Emoji, (moderator, me): (bool, Option<Id>)) -> Option<Action> {
    let view = cx.state.chat.reaction_users.as_ref().filter(|v| (v.channel_id, v.message_id) == (ch, mid) && v.emoji == *emoji);
    let Some(v) = view else {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.spinner());
        return None;
    };
    let (users, loading, has_more, error) = (v.users.clone(), v.loading, v.has_more, v.error.clone());
    let mut action = None;
    for u in &users {
        let member = guild_id.and_then(|g| cx.state.find_member(g, u.id)).cloned();
        let name = cx.state.member_display_name(guild_id, u, member.as_ref());
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        if resp.hovered() {
            ui.painter().rect_filled(rect, pal.radius, pal.tint());
        }
        let url = images::user_avatar_url(guild_id, u, member.as_ref(), 64, false);
        let at = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(28.0));
        crate::ui::sidebar::user_avatar_at(ui, cx.images, &url, at, false, 1.0, (u.id, &name));
        let removable = moderator || me == Some(u.id);
        let name_w = rect.width() - 48.0 - if removable { 36.0 } else { 8.0 };
        let g = ui.painter().layout(name, FontId::new(pal.size, crate::theme::medium_family()), pal.text, name_w.max(20.0));
        ui.painter().galley(pos2(rect.left() + 44.0, rect.center().y - g.size().y / 2.0), g, pal.text);
        if removable {
            let at = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), Vec2::splat(28.0));
            let tip = if me == Some(u.id) { "Remove my reaction".to_owned() } else { format!("Remove {}'s reaction", u.display_name()) };
            if icon_button(&mut ui.new_child(UiBuilder::new().max_rect(at)), pal, "×", &tip, 28.0, false, pal.danger).clicked() {
                action = Some(Action::Remove(u.id));
            }
        }
    }
    if users.is_empty() && !loading && error.is_none() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("No one yet.").color(pal.muted)));
    }
    if loading {
        ui.add_space(8.0);
        ui.vertical_centered(|ui| ui.spinner());
    }
    if let Some(e) = error {
        ui.label(RichText::new(e).color(pal.danger));
        if small_button(ui, pal, "Retry", pal.text).clicked() {
            action = Some(Action::Retry);
        }
    } else if has_more && !loading && small_button(ui, pal, "Show more", pal.text).clicked() {
        action = Some(Action::More);
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emoji(name: &str) -> Emoji {
        Emoji { id: None, name: Some(name.to_owned()), animated: false }
    }

    fn reaction(name: &str, count: u32) -> Reaction {
        Reaction { emoji: emoji(name), count, ..Default::default() }
    }

    #[test]
    fn only_a_reaction_without_normal_ones_is_a_super_reaction_list() {
        let mut r = reaction("🔥", 2);
        assert!(!burst_only(&r));
        r.count_details = crate::model::ReactionCountDetails { burst: 2, normal: 0 };
        assert!(burst_only(&r));
        r.count_details.normal = 1;
        assert!(!burst_only(&r));
    }

    #[test]
    fn the_asked_tab_wins_while_it_exists() {
        let rs = [reaction("👍", 3), reaction("🔥", 1)];
        assert_eq!(selected(&rs, Some(&emoji("🔥"))).map(|r| r.count), Some(1));
        // Its last reaction was removed: fall back to the first.
        assert_eq!(selected(&rs, Some(&emoji("❤️"))).map(|r| r.count), Some(3));
        assert_eq!(selected(&rs, None).map(|r| r.count), Some(3));
        assert!(selected(&[], None).is_none());
    }

    #[test]
    fn a_foreign_list_is_waited_for_not_overwritten() {
        let (ch, mid, e) = (Id(1), Id(2), emoji("👍"));
        assert_eq!(fetch_state(None, ch, mid, &e), Fetch::Ask);
        let mut v = ReactionUsersView { channel_id: ch, message_id: mid, emoji: e.clone(), loading: true, ..Default::default() };
        assert_eq!(fetch_state(Some(&v), ch, mid, &e), Fetch::Mine);
        // The tooltip's request for another emoji is in flight: wait.
        assert_eq!(fetch_state(Some(&v), ch, mid, &emoji("🔥")), Fetch::Wait);
        // Once it has answered, the tab asks for its own.
        v.loading = false;
        assert_eq!(fetch_state(Some(&v), ch, mid, &emoji("🔥")), Fetch::Ask);
        assert_eq!(fetch_state(Some(&v), ch, Id(3), &e), Fetch::Ask);
    }
}
