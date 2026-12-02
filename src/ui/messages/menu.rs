use super::*;

mod apps;
mod reactions;
pub(in crate::ui) mod targets;

/// Quick reactions | Add reaction, Reply, Edit, More ("…", the context menu) at the hovered
/// message's top-right corner.
pub(super) fn hover_toolbar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, memo: &mut Memo, h: &HoverRow) {
    let pal = lc.pal;
    let pass = ui.ctx().cumulative_pass_nr();
    const SIDE: f32 = 24.0;
    let reacts = lc.can_react && !h.system;
    let quick = if reacts {
        let custom: HashSet<Id> = lc.guild_id.and_then(|g| cx.state.guild(g)).map(|g| g.emojis.iter().map(|e| e.id).collect()).unwrap_or_default();
        quick_reactions(ui.ctx(), |id| custom.contains(&id))
    } else {
        Vec::new()
    };
    // Mostly above the row (web: top -25), so its header line stays readable.
    let top = (h.rect.top() - 25.0).max(ui.clip_rect().top() + 4.0);
    let right = h.rect.right().min(ui.clip_rect().right()) - 16.0;
    let area = Rect::from_min_max(pos2(h.rect.left(), top), pos2(right, top + SIDE + 4.0));
    // A child that is not allocated in the list, so it neither moves the cursor nor the content size.
    let mut bar = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::right_to_left(Align::Center)));
    // It rises 4 px and fades in each time it lands on a row (paint only: the hit area is where it settles).
    let t = super::super::motion::arrive(ui.ctx(), toolbar_in_id(lc.ch), h.id.0, super::super::motion::FAST);
    bar.multiply_opacity(t);
    let shadow = egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(if pal.dark { 60 } else { 18 }) };
    // A float (E2 colours; a small shadow, the bar sits on the message it belongs to).
    let rect = super::super::motion::shifted(&mut bar, 4.0 * (1.0 - t), None, |bar| {
        Frame::new()
        .fill(pal.tk.raised)
        .stroke(Stroke::new(1.0, pal.tk.rule))
        .corner_radius(pal.card_radius())
        .shadow(shadow)
        .inner_margin(Margin::same(2))
        .show(bar, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Right-to-left: the first button ends up rightmost.
            let open = lc.menu_target == Some(h.id);
            let more = vector_button(ui, &pal, Icon::More, "More", SIDE, open, pal.text);
            // Follow the button (window resized, list scrolled) while its menu is open.
            if open && let Some(m) = memo.menu.as_mut().filter(|m| m.from_button) {
                m.anchor = more.rect;
            }
            let demo_menu = demo("menu") && !DEMO_MENU.swap(true, std::sync::atomic::Ordering::Relaxed);
            if more.clicked() || demo_menu {
                memo.menu = (!open).then_some(MsgMenu { id: h.id, anchor: more.rect, from_button: true, new: true });
                memo.hit = None;
                ui.ctx().request_repaint();
            }
            // Shift held: a Delete that skips the question.
            if ui.input(|i| i.modifiers.shift) && !h.system && (h.own || is_moderator(cx.state, lc)) && icon_button(ui, &pal, "🗑", "Delete", SIDE, false, pal.danger).clicked() {
                cx.cmd.send(Command::DeleteMessage { channel_id: lc.ch, message_id: h.id });
                ui.ctx().request_repaint();
            }
            // Discord's hover bar starts a thread too, where the channel has them and I may.
            if !h.system && super::super::threads::has_threads(lc.kind) && cx.state.can_create_thread(lc.ch, false) && vector_button(ui, &pal, Icon::Thread, "Create thread", SIDE, false, pal.text).clicked() {
                super::super::threads::open_create(cx, lc.ch, Some(h.id));
                ui.ctx().request_repaint();
            }
            if h.forwardable && vector_button(ui, &pal, Icon::Forward, "Forward", SIDE, false, pal.text).clicked() {
                super::super::forward::open(cx, lc.ch, h.id);
                ui.ctx().request_repaint();
            }
            if h.own && !h.system && h.editable && icon_button(ui, &pal, "✏", "Edit", SIDE, false, pal.text).clicked() {
                start_edit(cx, lc.ch, h.id, &h.content);
                ui.ctx().request_repaint();
            }
            if lc.can_send && !h.system && icon_button(ui, &pal, "↩", "Reply", SIDE, false, pal.text).clicked() {
                cx.view.reply_to = Some((lc.ch, h.id, reply_ping(ui.ctx(), cx.state, lc.ch, h.id)));
                ui.ctx().request_repaint();
            }
            // QuickMention: @name into the composer; never sends.
            if crate::plugins::enabled(crate::plugins::Plugin::QuickMention)
                && lc.can_send
                && !h.system
                && vector_button(ui, &pal, Icon::At, "Mention", SIDE, false, pal.text).clicked()
                && let Some(m) = shown(cx.state, lc.ch).iter().find(|m| m.id == h.id)
            {
                let member = message_member(cx.state, lc.guild_id, m);
                // The real name: a local name must never reach sent text.
                let name = cx.state.real_display_name(lc.guild_id, &m.author, member.as_ref());
                composer::queue_mention(ui.ctx(), lc.ch, format!("@{name}"), format!("<@{}>", m.author.id.0));
            }
            if reacts {
                let r = icon_button(ui, &pal, "☺", "Add reaction", SIDE, false, pal.text);
                if r.clicked() {
                    open_picker(cx, memo, lc.ch, h.id, r.rect, pass);
                }
            }
            if !quick.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(9.0, SIDE), Sense::hover());
                ui.painter().vline(r.center().x, r.shrink2(vec2(0.0, 6.0)).y_range(), Stroke::new(1.0, pal.tk.rule));
            }
            for e in quick.iter().rev() {
                if quick_button(ui, cx, &pal, e, SIDE).clicked() {
                    let mine = msg_reacted(cx.state, lc.ch, h.id, e);
                    react(ui.ctx(), cx, lc.ch, h.id, e.clone(), mine);
                }
            }
        })
        .response
        .rect
    });
    memo.toolbar = Some((h.id, rect));
}

/// The hover toolbar's arrival clock of one list: keyed by the message it sits on, 0 when none.
/// One per list, or two panes on screen would reset each other's stamp every pass.
pub(super) fn toolbar_in_id(ch: Id) -> egui::Id {
    egui::Id::unique("rc_toolbar_in").with(ch.0)
}

/// `RUSTCORD_MSG_DEMO=menu` opens the menu once, as if "…" was clicked.
static DEMO_MENU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Toolbar button with a reaction emoji (glyph or custom emoji texture).
fn quick_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, e: &Emoji, side: f32) -> egui::Response {
    let name = e.name.clone().unwrap_or_default();
    let tip = if e.id.is_some() { format!("React with :{name}:") } else { format!("React with {name}") };
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
    let hot = resp.hovered() || resp.has_focus();
    if hot {
        ui.painter().rect_filled(rect, pal.radius, pal.tint());
    }
    // A notch larger than the other toolbar glyphs: emoji detail smudges at icon size.
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(side * 0.66));
    match e.id {
        Some(id) => {
            let anim = (e.animated && hot).then(|| cdn::reaction_emoji_url(e, 48)).flatten();
            if let Some(tex) = emoji_texture(ui, cx.images, id, anim) {
                Image::from_texture(tex).paint_at(ui, icon);
            }
        }
        None => {
            let color = if hot { pal.text } else { pal.muted };
            let glyph = if has_emoji_glyph(ui, &name) { name.as_str() } else { NO_GLYPH };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(icon.height()), color);
        }
    }
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand)
}

/// A reply's ping: the account's default, off while Shift is held (Discord's Shift+Reply).
fn reply_ping(ctx: &egui::Context, state: &AppState, ch: Id, mid: Id) -> bool {
    crate::plugins::chat::reply_ping(state, ch, mid) && !ctx.input(|i| i.modifiers.shift)
}

pub(super) fn start_edit(cx: &mut UiCx<'_>, ch: Id, mid: Id, content: &str) {
    cx.view.edit_text = content.to_owned();
    cx.view.editing = Some((ch, mid));
}

/// The message context menu (right-click on a row, or the toolbar's "…"). One popup id per
/// message, so moving the menu to another message starts a fresh popup.
pub(super) fn message_menu(ui: &egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, memo: &mut Memo) {
    let Some(menu) = memo.menu.as_mut() else { return };
    let MsgMenu { id, anchor, from_button, new: open } = *menu;
    menu.new = false;
    let Some(msg) = shown(cx.state, lc.ch).iter().find(|m| m.id == id) else {
        memo.menu = None;
        return;
    };
    // For the plugins' entries (Translate, Search Image, View Raw, …).
    let plugin_msg = msg.clone();
    let system = !normal_kind(msg.kind);
    let ephemeral = msg.is_ephemeral();
    let own = lc.me == Some(msg.author.id);
    let moderator = is_moderator(cx.state, lc);
    let (can_edit, forwardable, forwarded) = (msg.can_edit(), msg.forwardable(), !msg.message_snapshots.is_empty());
    let content = msg.content.clone();
    // A Components V2 message has no content: Copy text takes its text displays, like Ctrl+C.
    let copy = msg.fallback_text();
    let (mid, pinned, flags, kind) = (msg.id, msg.pinned, msg.flags, msg.kind);
    let has_reactions = !msg.reactions.is_empty();
    let embeds = !msg.embeds.is_empty() && flags & SUPPRESS_EMBEDS == 0;
    let ctx = ui.ctx().clone();
    let popup_id = egui::Id::unique(("rc_message_menu", mid.0));
    let custom: Vec<CustomEmoji> = lc
        .guild_id
        .and_then(|g| cx.state.guild(g))
        .map(|g| g.emojis.iter().filter(|e| e.available).cloned().collect())
        .unwrap_or_default();
    let pal = lc.pal;
    // Left of "…" (never over the member list), flipping upward near the window bottom.
    let (align, alternatives): (_, &[RectAlign]) = if from_button {
        (RectAlign::LEFT_START, &[RectAlign::LEFT_END])
    } else {
        (RectAlign::BOTTOM_START, &[RectAlign::TOP_START, RectAlign::BOTTOM_END, RectAlign::TOP_END])
    };
    let (mut marked, mut view_more) = (false, false);
    let hit = memo.hit.clone();
    egui::Popup::new(popup_id, ctx.clone(), anchor, ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(Layout::top_down_justified(Align::Min))
        .style(egui::containers::menu::menu_style)
        .open_memory(open.then_some(egui::SetOpenCommand::Bool(true)))
        .align(align)
        .align_alternatives(alternatives)
        .gap(4.0)
        .show(|ui| {
            menu_setup(ui);
            if let Some(hit) = &hit {
                targets::items(ui, cx, &pal, hit);
                ui.separator();
            }
            if lc.can_react && !system {
                // The hover toolbar's quick reactions as a row on top.
                let usable: HashSet<Id> = custom.iter().map(|e| e.id).collect();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for e in quick_reactions(&ctx, |id| usable.contains(&id)) {
                        if quick_button(ui, cx, &pal, &e, 32.0).clicked() {
                            let mine = msg_reacted(cx.state, lc.ch, mid, &e);
                            react(&ctx, cx, lc.ch, mid, e, mine);
                            ui.close();
                        }
                    }
                });
                ui.separator();
                // Discord: a few frequently used ones, then "View more" (the reaction picker).
                let picked = ui
                    .menu_button("Add reaction", |ui| {
                        menu_setup(ui);
                        let keys = cx.settings.frequent_emoji.iter().map(|(k, _)| k.as_str()).chain(DEFAULT_QUICK);
                        let mut pick = None;
                        for (e, name) in pickers::frequent_reactions(cx.state, keys, lc.ch, 5) {
                            if emoji_menu_item(ui, cx, &pal, &e, &name) {
                                pick = Some(e);
                            }
                        }
                        ui.separator();
                        view_more = menu_item(ui, "View more", MenuIcon::Glyph("☺"), pal.text);
                        pick
                    })
                    .inner
                    .flatten();
                if let Some(e) = picked.filter(|e| !msg_reacted(cx.state, lc.ch, mid, e)) {
                    react(&ctx, cx, lc.ch, mid, e, false);
                }
            }
            if has_reactions && !system && menu_item(ui, "View reactions", MenuIcon::Glyph("☺"), pal.text) {
                reactions::open(&ctx, lc.ch, mid);
            }
            if own && !system && can_edit && menu_item(ui, "Edit message", MenuIcon::Glyph("✏"), pal.text) {
                start_edit(cx, lc.ch, mid, &content);
            }
            if lc.can_send && !system && menu_item(ui, "Reply", MenuIcon::Glyph("↩"), pal.text) {
                cx.view.reply_to = Some((lc.ch, mid, reply_ping(&ctx, cx.state, lc.ch, mid)));
            }
            if !system && forwardable && menu_item(ui, "Forward", MenuIcon::Icon(Icon::Forward), pal.text) {
                super::super::forward::open(cx, lc.ch, mid);
            }
            if !system
                && super::super::threads::has_threads(lc.kind)
                && cx.state.can_create_thread(lc.ch, false)
                && menu_item(ui, "Create thread", MenuIcon::Icon(Icon::Thread), pal.text)
            {
                super::super::threads::open_create(cx, lc.ch, Some(mid));
            }
            if !copy.is_empty() && menu_item(ui, "Copy text", MenuIcon::Icon(Icon::Copy), pal.text) {
                ctx.copy_text(copy.clone());
            }
            ui.separator();
            if lc.can_pin && !system && menu_item(ui, if pinned { "Unpin message" } else { "Pin message" }, MenuIcon::Glyph("📌"), pal.text) {
                super::super::pins::toggle_pin(cx, lc.ch, mid, pinned, ctx.input(|i| i.modifiers.shift));
            }
            if menu_item(ui, "Mark unread", MenuIcon::Glyph("✉"), pal.text) {
                mark_unread(cx, lc.ch, mid);
                marked = true;
            }
            if !system {
                let saved = lc.me.is_some_and(|me| crate::saved::position(&cx.settings.saved, me, mid).is_some());
                if menu_item(ui, if saved { "Remove from saved" } else { "Save message" }, MenuIcon::Icon(Icon::Star), pal.text) {
                    super::super::inbox::toggle_saved(cx, lc.ch, mid);
                }
                ui.menu_button("Remind me", |ui| {
                    menu_setup(ui);
                    super::super::inbox::remind_items(ui, cx, lc.ch, mid);
                });
            }
            if menu_item(ui, "Copy message link", MenuIcon::Icon(Icon::Link), pal.text) {
                ctx.copy_text(message_link(lc.guild_id, lc.ch, mid));
            }
            // Reads it out with the speech engine; off with "Allow the /tts command".
            if !system && !content.trim().is_empty() && crate::plugins::voice::tts::allowed(cx.state) && menu_item(ui, "Speak message", MenuIcon::Glyph("🔊"), pal.text) {
                crate::plugins::voice::say(crate::plugins::voice::tts::spoken(cx.state, &plugin_msg), cx.settings.tts_rate);
            }
            if can_publish(lc.kind, kind, flags, own && lc.can_send, moderator, forwarded) && menu_item(ui, "Publish", MenuIcon::Glyph("📢"), pal.text) {
                // Not destructive: the primary button, not the red one.
                cx.view.confirm = Some(crate::ui::Confirm {
                    title: "Publish message".into(),
                    body: "This sends the post to every server that follows this channel. It can't be taken back.".into(),
                    button: "Publish".into(),
                    danger: false,
                    then: Command::Chat(ChatCommand::Publish { channel_id: lc.ch, message_id: mid }),
                });
            }
            if (own || moderator) && embeds && menu_item(ui, "Remove embeds", MenuIcon::Glyph("🚫"), pal.text) {
                let then = Command::Chat(ChatCommand::SuppressEmbeds { channel_id: lc.ch, message_id: mid, flags });
                if own {
                    cx.cmd.send(then);
                } else {
                    cx.view.confirm("Remove embeds", "The links in this message stop showing previews for everyone. This can't be undone.", "Remove embeds", then);
                }
            }
            if moderator && has_reactions && menu_item(ui, "Remove all reactions", MenuIcon::Glyph("🚫"), pal.danger) {
                cx.view.confirm(
                    "Remove all reactions",
                    "Every reaction is removed from the message, for everyone. This can't be undone.",
                    "Remove all",
                    Command::Chat(ChatCommand::RemoveAllReactions { channel_id: lc.ch, message_id: mid }),
                );
            }
            crate::plugins::menus::message_items(ui, cx, &plugin_msg, &mut |ui, text, glyph| menu_item(ui, text, MenuIcon::Glyph(glyph), pal.text));
            if !system && !ephemeral {
                apps::item(ui, cx, lc, &pal, mid);
            }
            if can_delete(own, moderator, kind) {
                ui.separator();
                if menu_item(ui, "Delete message", MenuIcon::Glyph("🗑"), pal.danger) {
                    if ctx.input(|i| i.modifiers.shift) {
                        cx.cmd.send(Command::DeleteMessage { channel_id: lc.ch, message_id: mid });
                    } else {
                        cx.view.confirm_delete = Some((lc.ch, mid));
                    }
                }
            }
            // No developer-mode setting here yet: the ID stays, last like Discord's.
            // Settings > Advanced > Developer Mode.
            let dev = cx.state.account.settings.developer_mode();
            if dev {
                ui.separator();
            }
            if dev && menu_item(ui, "Copy message ID", MenuIcon::Glyph("🆔"), pal.text) {
                ctx.copy_text(mid.0.to_string());
            }
        });
    if marked {
        memo.bar_closed = false;
    }
    if view_more {
        open_picker(cx, memo, lc.ch, mid, anchor, ctx.cumulative_pass_nr());
    }
    if !egui::Popup::is_id_open(&ctx, popup_id) {
        memo.menu = None;
        ctx.request_repaint();
    }
}

fn msg_reacted(state: &AppState, ch: Id, mid: Id, e: &Emoji) -> bool {
    shown(state, ch).iter().find(|m| m.id == mid).is_some_and(|m| m.reactions.iter().any(|r| r.me && same_emoji(&r.emoji, e)))
}

/// "Mark unread": my read position moves to just before `mid` (the NEW divider and the
/// new-messages bar show there) and automatic acks pause until I leave or send.
pub(super) fn mark_unread(cx: &mut UiCx<'_>, ch: Id, mid: Id) {
    let Some((target, mention_count)) = cx.state.mark_unread(ch, mid) else { return };
    // A queued read ack would undo it.
    cx.view.pending_acks.remove(&ch);
    cx.state.unread_marker = Some((ch, target));
    if cx.settings.send_read_acks {
        cx.cmd.send(Command::Chat(ChatCommand::MarkUnread { channel_id: ch, message_id: target, mention_count }));
    }
}

/// Announcement channel type.
const ANNOUNCEMENT: u8 = 5;
/// Message flags: CROSSPOSTED (already published) and IS_CROSSPOST (a copy from a followed channel).
const CROSSPOSTED: u64 = 1;
const IS_CROSSPOST: u64 = 1 << 1;

/// "Publish": a normal post in an announcement channel that went out to no one yet. Your own
/// need Send Messages (`own_sendable`), other people's Manage Messages (`moderator`).
fn can_publish(channel_kind: u8, msg_kind: u8, flags: u64, own_sendable: bool, moderator: bool, forwarded: bool) -> bool {
    !forwarded && channel_kind == ANNOUNCEMENT && matches!(msg_kind, 0 | 19) && flags & (CROSSPOSTED | IS_CROSSPOST) == 0 && (own_sendable || moderator)
}

/// The "View reactions" dialog is open (Esc closes it and nothing else).
pub(super) fn reactions_open(ctx: &egui::Context) -> bool {
    reactions::is_open(ctx)
}

/// Manage Messages in a server channel (never in DMs, where the permission set is a stand-in for "all").
pub(super) fn is_moderator(state: &AppState, lc: &Lcx) -> bool {
    manages_messages(lc.guild_id.is_some(), state.channel_permissions(lc.ch))
}

fn manages_messages(in_guild: bool, perms: u64) -> bool {
    in_guild && perms & perm::MANAGE_MESSAGES != 0
}

/// Whether "Delete message" shows: my own, or anyone's with Manage Messages. Discord keeps
/// recipient changes, calls, channel renames and the thread starter undeletable.
pub(super) fn can_delete(own: bool, moderator: bool, kind: u8) -> bool {
    (own || moderator) && !matches!(kind, 1..=5 | 21)
}

pub(super) fn message_link(guild_id: Option<Id>, ch: Id, mid: Id) -> String {
    let place = guild_id.map_or_else(|| "@me".to_owned(), |g| g.0.to_string());
    format!("https://discord.com/channels/{place}/{}/{}", ch.0, mid.0)
}

/// The reaction picker: the expression picker's Emoji tab in reaction mode
/// (`pickers::reaction_contents`), below the button that opened it, flipped to stay on screen.
/// Shift-click reacts and keeps it open.
pub(super) fn reaction_picker(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx, memo: &mut Memo) {
    let Some((ch, mid)) = cx.view.reaction_picker else {
        pickers::reaction_closed(ctx, cx);
        return;
    };
    // The other list's (chat / thread panel); the chat's list drops one left on neither.
    if ch != lc.ch && (lc.panel || on_screen(cx, ch)) {
        return;
    }
    if ch != lc.ch || !lc.can_react {
        cx.view.reaction_picker = None;
        return;
    }
    let screen = ctx.content_rect();
    let (at, opened) = memo.picker.unwrap_or((Rect::from_center_size(screen.center(), Vec2::ZERO), 0));
    let (pivot, pos) = if at.center().x > screen.center().x {
        (Align2::RIGHT_TOP, at.right_bottom())
    } else {
        (Align2::LEFT_TOP, at.left_bottom())
    };
    let mine: Vec<Emoji> = shown(cx.state, ch)
        .iter()
        .find(|m| m.id == mid)
        .map(|m| m.reactions.iter().filter(|r| r.me).map(|r| r.emoji.clone()).collect())
        .unwrap_or_default();
    let pal = lc.pal;
    let out = egui::Area::new(egui::Id::unique("rc_reaction_picker"))
        .order(Order::Foreground)
        .fixed_pos(pos + vec2(0.0, 4.0))
        .pivot(pivot)
        .constrain(true)
        .show(ctx, |ui| {
            Frame::popup(ui.style())
                .fill(pal.surface)
                .corner_radius(pal.card_radius())
                .inner_margin(0)
                .show(ui, |ui| pickers::reaction_contents(ui, cx, &pal, ch))
                .inner
        });
    // The click that opened the picker is not a click outside it.
    let mut close = ctx.input(|i| i.key_pressed(Key::Escape)) || (ctx.cumulative_pass_nr() != opened && out.response.clicked_elsewhere());
    if let Some(emoji) = out.inner {
        if !mine.iter().any(|m| same_emoji(m, &emoji)) {
            react(ctx, cx, ch, mid, emoji, false);
        }
        close |= !ctx.input(|i| i.modifiers.shift);
    }
    if close {
        cx.view.reaction_picker = None;
        memo.picker = None;
    }
}

/// Add Reaction submenu row: `:name:` with the emoji on the right, where `menu_item` puts icons.
fn emoji_menu_item(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, e: &Emoji, name: &str) -> bool {
    let glyph = match (e.id, e.name.as_deref()) {
        (None, Some(g)) if has_emoji_glyph(ui, g) => g,
        (None, _) => NO_GLYPH,
        // An em space keeps room for the image painted below.
        (Some(_), _) => "\u{2003}",
    };
    let resp = ui.add(Button::new(RichText::new(format!(":{name}:")).color(pal.text)).right_text(RichText::new(glyph).size(18.0).color(pal.text)));
    if let Some(id) = e.id {
        let icon = Rect::from_center_size(pos2(resp.rect.right() - ui.spacing().button_padding.x - 9.0, resp.rect.center().y), Vec2::splat(18.0));
        if let Some(tex) = emoji_texture(ui, cx.images, id, None) {
            Image::from_texture(tex).paint_at(ui, icon);
        }
    }
    resp.clicked()
}

/// Whether the chat, the thread panel or the split pane shows `ch`.
pub(super) fn on_screen(cx: &UiCx<'_>, ch: Id) -> bool {
    cx.state.selected_channel == Some(ch) || cx.view.thread_panel == Some(ch) || cx.state.split_channel == Some(ch)
}

pub(super) fn delete_modal(ctx: &egui::Context, cx: &mut UiCx<'_>, lc: &Lcx) {
    reactions::dialog(ctx, cx, lc);
    let pal = &lc.pal;
    let Some((ch, mid)) = cx.view.confirm_delete else { return };
    // Asked by the other list (chat / thread panel); the chat's list drops one left on neither.
    if ch != lc.ch && (lc.panel || on_screen(cx, ch)) {
        return;
    }
    let preview = shown(cx.state, ch)
        .iter()
        .find(|m| m.id == mid)
        .map(|m| {
            let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
            let text = resolve_tokens(&truncate_chars(&m.content, 300), |tok| token_name(cx.state, guild_id, &m.mentions, tok));
            (m.author.display_name().to_string(), text)
        });
    let Some((author, text)) = preview else {
        cx.view.confirm_delete = None;
        return;
    };
    let frame = Frame::popup(&ctx.global_style()).fill(pal.surface).corner_radius(pal.card_radius()).inner_margin(Margin::same(24));
    let id = egui::Id::unique("rc_confirm_delete");
    let resp = super::super::motion::modal(ctx, egui::Modal::default_area(id), frame, pal.tk.scrim, |ui| {
        ui.set_width(380.0);
        ui.label(RichText::new("Delete message").family(bold_family()).size(pal.size + 3.0).color(pal.text));
        ui.label(RichText::new("This can't be undone.").color(pal.muted));
        Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(author).family(bold_family()).color(pal.text));
            if !text.is_empty() {
                ui.label(RichText::new(text).color(pal.text));
            }
        });
        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(Button::new(RichText::new("Delete").color(Color32::WHITE)).fill(pal.danger)).clicked() {
                return Some(true);
            }
            if ui.button("Cancel").clicked() {
                return Some(false);
            }
            None
        })
        .inner
    });
    let close = match resp.inner {
        Some(true) => {
            cx.cmd.send(Command::DeleteMessage { channel_id: ch, message_id: mid });
            true
        }
        Some(false) => true,
        None => resp.should_close(),
    };
    if close {
        cx.view.confirm_delete = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{can_delete, can_publish, manages_messages};
    use crate::model::perm;

    #[test]
    fn a_dm_has_no_moderator_even_though_its_permissions_are_everything() {
        assert!(!manages_messages(false, perm::ALL));
        assert!(!manages_messages(true, 0));
        assert!(manages_messages(true, perm::MANAGE_MESSAGES));
    }

    #[test]
    fn moderators_delete_other_peoples_messages() {
        assert!(can_delete(true, false, 0));
        assert!(!can_delete(false, false, 0));
        assert!(can_delete(false, true, 0));
        assert!(can_delete(false, true, 7));
    }

    #[test]
    fn publish_shows_once_in_announcement_channels_with_the_right_permission() {
        assert!(can_publish(5, 0, 0, true, false, false));
        assert!(can_publish(5, 19, 0, false, true, false), "a reply, by a moderator");
        assert!(!can_publish(0, 0, 0, true, true, false), "a text channel");
        assert!(!can_publish(5, 0, 1, true, true, false), "already published");
        assert!(!can_publish(5, 0, 2, true, true, false), "a copy of a followed channel");
        assert!(!can_publish(5, 7, 0, true, true, false), "a system message");
        assert!(!can_publish(5, 0, 0, false, false, false), "someone else's, no Manage Messages");
        assert!(!can_publish(5, 0, 0, true, true, true), "a forward");
    }

    #[test]
    fn calls_renames_and_the_thread_starter_stay() {
        for kind in [1, 2, 3, 4, 5, 21] {
            assert!(!can_delete(true, true, kind), "type {kind}");
        }
    }
}
