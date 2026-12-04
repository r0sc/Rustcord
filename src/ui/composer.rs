//! Message input like Discord's box: "+" (Upload a File, Create Thread) on the left, GIF and emoji buttons on
//! the right, an attachment tray above the text (file dialog, drag and drop anywhere, pasted
//! images), `@` / `#` / `:` autocomplete (rows from autocomplete.rs in a popup as wide as the box,
//! right above it), the expression picker (pickers.rs) and the typing line under the box (with
//! the slowmode countdown on its right). Uploads in flight show in the message list
//! (`messages::pending_rows`). Enter sends (with files: `SendWithFiles`), Shift+Enter newline,
//! Esc cancels the reply, Up on empty input edits my last message. Chips: offline, length.
//! Disabled without SEND_MESSAGES. Keys (`composer/keys.rs`): Ctrl+B / I / U wrap the selection, Ctrl+E / Ctrl+G
//! the pickers, Ctrl+Shift+U the file dialog. On Enter (`composer/tools.rs`): `@silent ` first sends
//! without notifications, `+:emoji:` reacts to the last message, `s/old/new` edits mine, emoticons become
//! emoji (synced setting), over-long text goes out as `message.txt`. Right-click: Cut, Copy, Paste,
//! Select all (`composer/text_menu.rs`). A draft that is only `/name` opens the slash command picker
//! (`composer/commands.rs`; the index is fetched once per server, DM and my own apps). The text shows
//! styled while typing (`composer/style.rs`, a layouter only). The Apps button beside GIF opens the app launcher
//! (`composer/launcher.rs`).
//! Test hooks (`RUSTCORD_MSG_DEMO`, see `messages::demo`): `attach` (tray with sample files and
//! an error), `upload` (an upload in flight), `typing` (two people typing), `gif` (GIF tab with
//! placeholder categories and results), `ac` / `ac-channel` / `ac-emoji` (`@` / `#` / `:`
//! autocomplete open), `cooldown` (send cooldown), `drop` (the drag-and-drop overlay), `online` (no
//! "Offline" chip, for README screenshots), `select` (a draft with "brave" selected, for the keys), `play` (a game with a joinable party, so "+" offers Invite to play),
//! `style` (markdown in the draft, styled), `slash` / `slash-chosen` / `slash-fuzzy` / `slash-none` / `slash-loading` / `slash-failed` / `slash-run` / `slash-options` / `slash-pick` / `slash-file` / `slash-launcher` / `slash-launcher-app` (the index only, for a click on Apps; the app page stands open) / `slash-mention` / `slash-restored` (the slash picker with a fixture index, or none).
//! OWNERSHIP: composer engineer.

use super::autocomplete::{self, Row};
use super::icons::Icon;
use super::messages::{channel_prefix, demo, icon_button, menu_item, menu_setup, message_member, overlay_open, small_button, status_chip, MenuIcon, Pal, COUNTER_FROM};
use super::pickers::{self, Pick, Tab};
use super::{images, one_line, sidebar, UiCx};
use crate::api::cdn;
use crate::backend::{ChatCommand, Command, ConnState, ReplyTo, UploadFile, UploadSource};
use crate::model::{perm, GifItem, Id};
use crate::state::chat::{GifView, Typist, Upload};
use crate::state::PendingMessage;
use crate::theme::bold_family;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, EventFilter, FontId, Frame, Image, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers,
    Order, Rect, RectAlign, RichText, ScrollArea, Sense, Stroke, TextEdit, TextureOptions, UiBuilder, Vec2,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(super) mod keys;
pub(in crate::ui) use keys::chat_keys;
pub(super) mod commands;
mod builtin;
pub(super) mod gate;
mod handoff;
mod launcher;
mod options;
mod sticker;
mod style;
mod text_menu;
mod tools;
mod tray;
use tray::{add_jobs, collect_files, tray_row, Job, PendingFile, Tray};
pub(in crate::ui) use tray::{clear_form_files, form_file_list, form_files, human_size};
mod typing;
pub(in crate::ui) use text_menu::text_menu;
use typing::typing_line;
pub(in crate::ui) use handoff::{focus_box, queue_quote, queue_text};

/// The input grows up to this many rows, then scrolls.
const MAX_ROWS: f32 = 8.0;
/// Tray card size (tray.rs).
use tray::{CARD, SMALL_CARD_H, TRAY_PAD_H};
/// One height for every autocomplete row (avatars, channels, emoji).
const AC_ROW_H: f32 = 36.0;
const AC_HEADER_H: f32 = 28.0;
/// Inline errors hide after this many seconds.
const ERROR_S: f64 = 6.0;
/// Height of the typing line under the box (+ the panel's 8 px margin = Discord's 24).
const TYPING_H: f32 = 16.0;

/// Autocomplete state between passes (per input), as egui's `CompletionPopup` keeps it.
#[derive(Clone, Default)]
struct AcState {
    selected: usize,
    /// The word `selected` belongs to; a new word starts at the first row.
    word: String,
    open: bool,
    /// The word whose popup Esc closed: it stays closed until the word changes.
    dismissed: Option<String>,
}

/// Popup keys of this pass, taken before the input sees them.
#[derive(Default)]
struct AcKeys {
    down: usize,
    up: usize,
    accept: bool,
    dismiss: bool,
}

impl AcState {
    fn take_keys(&self, ui: &egui::Ui) -> AcKeys {
        if !self.open {
            return AcKeys::default();
        }
        // Unmodified presses only: Shift+Enter still makes a newline.
        let take = |i: &mut egui::InputState, key: Key| {
            let n = i.events.len();
            i.events.retain(|e| !matches!(e, egui::Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.is_none()));
            n - i.events.len()
        };
        ui.input_mut(|i| AcKeys {
            down: take(i, Key::ArrowDown),
            up: take(i, Key::ArrowUp),
            accept: take(i, Key::Enter) + take(i, Key::Tab) > 0,
            dismiss: take(i, Key::Escape) > 0,
        })
    }

    /// The rows for `word` after `keys`, and the row Enter/Tab accepted.
    fn update<R>(&mut self, word: &str, keys: &AcKeys, rows: impl FnOnce() -> Vec<R>) -> (Vec<R>, Option<usize>) {
        if keys.dismiss {
            self.dismissed = Some(word.to_owned());
        }
        let rows = if self.dismissed.as_deref() == Some(word) { Vec::new() } else { rows() };
        if self.word != word {
            self.selected = 0;
            self.word = word.to_owned();
        }
        if let Some(last) = rows.len().checked_sub(1) {
            let n = rows.len();
            self.selected = (self.selected.min(last) + keys.down + n - keys.up % n) % n;
        }
        let accept = (keys.accept && !rows.is_empty()).then_some(self.selected);
        (rows, accept)
    }
}

/// The open autocomplete of this pass: its rows, the word's char range and the popup title.
struct AcView {
    rows: Vec<Row>,
    range: std::ops::Range<usize>,
    title: String,
    accepted: Option<usize>,
    moved: bool,
    focused: bool,
}

/// The open slash picker of this pass (`composer/commands.rs`).
struct SlashView {
    typed: String,
    hits: Vec<commands::Hit>,
    rail: Vec<crate::backend::IndexApp>,
    status: Option<commands::Status>,
    only: Option<Id>,
    accepted: Option<usize>,
    moved: bool,
    focused: bool,
}

/// The box for `ch`. `panel`: the thread panel's (threads.rs), shown beside the open channel's:
/// its own focus; drops, pastes and the expression picker go to whichever box has the focus
/// (the channel's when neither).
pub fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, chat_top: f32, panel: bool) {
    let ctx = ui.ctx().clone();
    pickers::tick(&ctx, cx);
    let pal = Pal::new(cx.theme);
    let r = pal.card_radius();
    // E1: `surface`, the container radius, ~56 px tall at one row; no border (High Contrast
    // keeps one: its `surface` sits close to the chat).
    let edge = if pal.tk.mode == crate::theme::Mode::HighContrast { Stroke::new(1.0, pal.tk.rule) } else { Stroke::NONE };
    // Rustcord: a faint white lift on the glass instead of the opaque `surface`.
    let lift = if crate::theme::is_rustcord() && pal.tk.mode != crate::theme::Mode::HighContrast { Color32::from_white_alpha(13) } else { pal.surface };
    let card = Frame::new().fill(lift).stroke(edge).corner_radius(r);
    let input_margin = Margin { left: 16, right: 12, top: 17, bottom: 17 };
    // A server's verification level (composer/gate.rs): what is still needed, and the email banner.
    let gate = gate::blocker(cx, ch, unix_ms());
    if !panel && cx.state.can_send(ch) {
        gate::banner(ui, cx, &pal, card, gate);
    }
    if !cx.state.can_send(ch) {
        if !panel {
            pickers::close_if_open(&ctx, cx);
        }
        if cx.state.is_message_request(ch) {
            super::requests::bar(ui, cx, &pal, ch);
        } else {
            card.inner_margin(input_margin).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new("You can't send messages here").color(pal.muted)).selectable(false))
                    .on_hover_text("You don't have permission to send messages in this channel.");
            });
        }
        typing_line(ui, cx, &pal, ch, 0);
        return;
    }
    if let Some(need) = gate {
        if !panel {
            pickers::close_if_open(&ctx, cx);
        }
        gate::notice(ui, &pal, card.inner_margin(input_margin), need);
        typing_line(ui, cx, &pal, ch, 0);
        return;
    }
    // A reply ends with its channel leaving the screen (chat, thread panel or split pane).
    if cx.view.reply_to.is_some_and(|(c, _, _)| cx.state.selected_channel != Some(c) && cx.view.thread_panel != Some(c) && cx.state.split_channel != Some(c)) {
        cx.view.reply_to = None;
    }
    let reply_here = cx.view.reply_to.filter(|r| r.0 == ch);
    if !panel {
        demo_setup(&ctx, cx, ch);
    }
    let (kind, guild_id) = cx.state.channels.get(&ch).map_or((0, None), |c| (c.kind, c.guild_id));
    let hint = format!("Message {}{}", channel_prefix(kind), cx.state.channel_name(ch));
    // While (re)connecting, sends still go out over REST.
    let offline = cx.state.conn == ConnState::Offline && !demo("online");
    let show_send = cx.settings.show_send_button;
    let mut send_click = false;
    let wait_ms = slowmode_wait(cx, ch).max(cooldown_ms(cx, ch, Instant::now()));
    let can_attach = cx.state.channels.get(&ch).is_some_and(|c| c.guild_id.is_none()) || cx.state.channel_permissions(ch) & perm::ATTACH_FILES != 0;
    let can_poll = cx.state.channel_permissions(ch) & perm::SEND_POLLS != 0;
    let now = ctx.input(|i| i.time);

    // Focus the input when the channel changes, a reply starts or an inline edit here ends.
    // An edit open in another channel does not count: its box is not on screen.
    let editing_here = cx.view.editing.is_some_and(|(c, _)| c == ch);
    let marker = (ch, reply_here.map(|r| r.1), editing_here);
    let marker_id = egui::Id::unique("rc_composer_focus").with(panel);
    let want_focus = !editing_here && ctx.data(|d| d.get_temp::<(Id, Option<Id>, bool)>(marker_id)) != Some(marker);
    ctx.data_mut(|d| d.insert_temp(marker_id, marker));

    let row_h = ui.text_style_height(&egui::TextStyle::Body);
    let edit_id = ui.make_persistent_id(("rc_composer", ch.0));
    super::tabs::note_composer(&ctx, ch, edit_id);
    // QuickMention's click (messages.rs) lands in the box of its channel.
    if ctx.data(|d| d.get_temp::<(Id, String, String)>(mention_queue_id()).is_some_and(|q| q.0 == ch))
        && let Some((_, readable, wire)) = ctx.data_mut(|d| d.remove_temp::<(Id, String, String)>(mention_queue_id()))
    {
        let draft = cx.view.drafts.entry(ch).or_default();
        let state = egui::text_edit::TextEditState::load(&ctx, edit_id).unwrap_or_default();
        let at = state.cursor.char_range().map_or(usize::MAX, |r| r.primary.index.0);
        let before = draft.chars().take(at).last();
        remember_mention(&ctx, ch, &readable, &wire);
        insert_at_cursor(&ctx, edit_id, draft, &padded(before, &readable));
    }
    handoff::take_quote(&ctx, cx, ch, edit_id);
    let pass = ctx.cumulative_pass_nr();
    // The panel's box comes first in a pass (its panel is laid out before the chat).
    let panel_box = if panel {
        ctx.data_mut(|d| d.insert_temp(panel_box_id(), (edit_id, pass)));
        Some(edit_id)
    } else {
        ctx.data(|d| d.get_temp::<(egui::Id, u64)>(panel_box_id())).filter(|(_, p)| *p == pass).map(|(id, _)| id)
    };
    let focused = ctx.memory(|m| m.focused());
    // QuickReply: Ctrl+Up / Down, taken before the text box sees them (also from an inline edit).
    if (focused == Some(edit_id) || editing_here) && let Some((own, up)) = crate::plugins::compose::quick_reply_key(&ctx) {
        crate::plugins::compose::quick_reply(cx, ch, own, up);
    }
    // Two boxes on screen: the focused one takes drops and pastes, else the channel's.
    let takes_files = if panel { focused == Some(edit_id) } else { panel_box.is_none() || focused != panel_box };
    let mut trays: HashMap<Id, Tray> = ctx.data_mut(|d| d.remove_temp(trays_id())).unwrap_or_default();
    collect_files(&ctx, cx, &mut trays, ch, takes_files.then_some(edit_id), can_attach, &pal);
    let mut tray = trays.remove(&ch).unwrap_or_default();
    if tray.error.as_ref().is_some_and(|(_, until)| *until <= now) {
        (tray.error, tray.over) = (None, false);
    }
    if let Some((_, until)) = &tray.error {
        ctx.request_repaint_after(Duration::from_secs_f64(until - now));
    }

    let len_before = cx.view.drafts.get(&ch).map_or(0, |d| d.chars().count());
    // Plugins (CharacterCounter): a counter on every non-empty draft. Nitro's limit is 4000.
    let counting = crate::plugins::compose::counting();
    let max_len = crate::plugins::compose::max_len(cx.state.me.as_ref().map_or(0, |u| u.premium_type));
    // "Upload as file" goes as soon as the text fits again, not when its error runs out.
    if tray.over && !over_limit(&autocomplete::expand(cx.view.drafts.get(&ch).map_or("", |d| d), &mentions(&ctx, ch)), max_len) {
        (tray.error, tray.over) = (None, false);
    }
    // The chip counts what the send checks: mentions and custom emoji expanded.
    let shown_len = match cx.view.drafts.get(&ch) {
        Some(d) if len_before > COUNTER_FROM || counting => autocomplete::expand(d, &mentions(&ctx, ch)).chars().count(),
        _ => len_before,
    };
    let picker_tab = pickers::open_tab(&ctx);
    // Keys and long pastes, taken before the input sees them.
    let picker_mine = pickers::is_open(&ctx) && {
        let owns = ctx.data(|d| d.get_temp::<bool>(picker_owner_id())).unwrap_or(false);
        if panel { owns } else { !owns || panel_box.is_none() }
    };
    keys::note_selection(&ctx, edit_id);
    keys::demo_select(&ctx, edit_id, cx.view.drafts.entry(ch).or_default());
    let key_action = keys::take(&ctx, edit_id, cx.view.drafts.entry(ch).or_default(), focused == Some(edit_id), picker_mine, can_attach);
    if can_attach && focused == Some(edit_id) && let Some(text) = tools::long_paste(&ctx, len_before, max_len, &tray, cx.state.upload_limit(ch)) {
        match tools::attach_text(&mut tray, &text, cx.state.upload_limit(ch)) {
            Ok(()) => cx.view.toast(format!("That text is over {max_len} characters: added as message.txt"), false),
            Err(e) => tray.error = Some((e, now + ERROR_S)),
        }
    }
    let (mut toggle, mut pick_files, mut new_thread, mut new_poll, mut to_file, mut invite_play) = (None, false, false, false, false, false);
    // My game's party can be joined (a join secret and a party id), and my session is known.
    let play = Some(&cx.state.rpc).filter(|r| !r.session_id.is_empty() && !offline).and_then(|r| r.invite_target()).map(|i| cx.state.rpc.name(i.app).map_or_else(|| "Invite to play".to_owned(), |n| format!("Invite to play {n}")));
    match key_action {
        Some(keys::Action::Picker(tab)) => toggle = Some(tab),
        Some(keys::Action::Upload) => pick_files = true,
        None => {}
    }
    let thread_ok = super::threads::has_threads(kind) && cx.state.can_create_thread(ch, false);
    let mut member_query = None;
    let picked = mentions(&ctx, ch);
    let cx_code_bg = cx.theme.colors.code_background.to_color32();
    // A command picked earlier stays with this channel's draft, also after a look at other channels.
    let chosen = commands::chosen_here(cx, ch);
    let ac_id = edit_id.with("ac");
    let ac_area = ac_id.with("popup");
    let mut ac: AcState = ctx.data(|d| d.get_temp(ac_id)).unwrap_or_default();
    let mut ac_view = None;
    let mut slash_view = None;
    // Enter or Esc in an option field of the picked command.
    let (mut field_run, mut field_back) = (false, false);
    // One calm card: reply bar, the tray, then the input row.
    let shown = card.show(ui, |ui| {
        // The box's outer top (the content starts inside its 1 px border).
        let card_top = ui.max_rect().top() - 1.0;
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some((_, mid, ping)) = reply_here {
            reply_bar(ui, cx, &pal, ch, guild_id, mid, ping);
        }
        if let Some(c) = &chosen
            && commands::chip(ui, cx, &pal, c)
        {
            commands::clear(&ctx, cx, ch, edit_id);
        } else if let Some(c) = &chosen {
            let o = options::panel(&ctx, ui, cx, &pal, ch, guild_id, c);
            (field_run, field_back) = (o.run, o.back);
        }
        if !tray.files.is_empty() || tray.loading > 0 {
            // Short windows (720x420): smaller cards, so a whole card still fits and the history keeps ~120 px.
            let room = ctx.content_rect().height() - 280.0;
            let card_h = if room >= CARD.y + TRAY_PAD_H { CARD.y } else { SMALL_CARD_H };
            tray_row(ui, &pal, &mut tray, ch, card_h);
        }
        // Outside any scrolling: the only feedback on a refused file.
        if let Some((err, _)) = &tray.error {
            Frame::new().inner_margin(Margin { left: 16, right: 16, top: 8, bottom: 0 }).show(ui, |ui| {
                let text = RichText::new(err).size(pal.meta()).color(pal.danger);
                if tray.over {
                    // Discord offers the text as a file instead of cutting it.
                    ui.horizontal(|ui| {
                        ui.add(Label::new(text).selectable(false));
                        to_file = small_button(ui, &pal, "Upload as file", pal.text).on_hover_text("Send the text as message.txt").clicked();
                    });
                } else {
                    ui.add(Label::new(text).truncate());
                }
            });
        }
        Frame::new()
            .inner_margin(input_margin)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    // Right-to-left: the first item ends up rightmost.
                    if show_send {
                        let send = slot_button(ui, row_h, |ui| painted_button(ui, &pal, "Send message", false, paint_send));
                        send_click = send.clicked();
                    }
                    let emoji = slot_button(ui, row_h, |ui| icon_button(ui, &pal, "☺", "Emoji", 24.0, picker_tab == Some(Tab::Emoji), pal.text));
                    // Rustcord keeps `+` and emoji: GIFs and stickers are tabs of the picker, apps come with `/`.
                    let full = !crate::theme::is_rustcord();
                    let sticker = full.then(|| slot_button(ui, row_h, |ui| painted_button(ui, &pal, "Stickers", picker_tab == Some(Tab::Sticker), paint_sticker_badge)));
                    let gif = full.then(|| slot_button(ui, row_h, |ui| painted_button(ui, &pal, "GIF", picker_tab == Some(Tab::Gif), paint_gif_badge)));
                    if full {
                        let apps = slot_button(ui, row_h, |ui| painted_button(ui, &pal, "Apps", launcher::is_open(&ctx), launcher::paint_apps));
                        launcher::show(&ctx, cx, &pal, &apps, ch, edit_id, apps.rect.top() - card_top + 8.0);
                    }
                    crate::plugins::chat::silent_button(ui, row_h, (pal.text, pal.muted, pal.tint()));
                    if emoji.clicked() {
                        toggle = Some(Tab::Emoji);
                    } else if sticker.is_some_and(|r| r.clicked()) {
                        toggle = Some(Tab::Sticker);
                    } else if gif.is_some_and(|r| r.clicked()) {
                        toggle = Some(Tab::Gif);
                    }
                    let counter = crate::plugins::compose::counter(shown_len, max_len).filter(|_| counting || shown_len > COUNTER_FROM);
                    if let Some((text, over)) = counter {
                        status_chip(ui, &pal, None, &text, if over { pal.danger } else { pal.muted }).on_hover_text("Message length limit");
                    }
                    if offline {
                        status_chip(ui, &pal, Some(pal.muted), "Offline", pal.muted).on_hover_text("Offline – sending disabled until reconnected");
                    }
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        if can_attach || can_poll || play.is_some() {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let tip = if can_attach { "Upload a file" } else if can_poll { "Create poll" } else { "Invite to play" };
                            let plus = slot_button(ui, row_h, |ui| painted_button(ui, &pal, tip, false, paint_plus));
                            // Fully above the box with 8 px of air (Discord), whatever sits above the row.
                            egui::Popup::menu(&plus).align(RectAlign::TOP_START).gap(plus.rect.top() - card_top + 8.0).show(|ui| {
                                menu_setup(ui);
                                pick_files = can_attach && menu_item(ui, "Upload a file", MenuIcon::Glyph("📎"), pal.text);
                                new_thread = thread_ok && menu_item(ui, "Create thread", MenuIcon::Glyph("🧵"), pal.text);
                                new_poll = can_poll && menu_item(ui, "Create poll", MenuIcon::Icon(Icon::Poll), pal.text);
                                invite_play = play.as_deref().is_some_and(|label| menu_item(ui, label, MenuIcon::Icon(Icon::Playing), pal.text));
                            });
                        }
                        let state = &*cx.state;
                        let draft = cx.view.drafts.entry(ch).or_default();
                        ScrollArea::vertical()
                            .id_salt(("rc_composer_scroll", ch.0))
                            .max_height(row_h * MAX_ROWS)
                            .show(ui, |ui| {
                                // Keys for the open popup first, so the input never sees them.
                                let keys = ac.take_keys(ui);
                                // Bold, code, spoilers and picked names show styled; the text is untouched.
                                let font = egui::TextStyle::Body.resolve(ui.style());
                                let line_height = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().extra_text_line_spacing;
                                let look = style::Look {
                                    text: pal.text,
                                    dim: pal.muted,
                                    link: pal.link,
                                    code_bg: cx_code_bg,
                                    spoiler_bg: pal.tk.selected,
                                    chip_fg: pal.tk.accent_ink,
                                    chip_bg: pal.tk.chip,
                                    font,
                                    line_height,
                                };
                                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| ui.fonts_mut(|f| f.layout_job(style::job(buf.as_str(), &look, &picked, wrap)));
                                let edit = TextEdit::multiline(draft)
                                    .layouter(&mut layouter)
                                    .id(edit_id)
                                    .hint_text(fit_hint(ui, hint))
                                    .desired_rows(1)
                                    .desired_width(f32::INFINITY)
                                    .frame(Frame::NONE)
                                    // Only Shift+Enter inserts a newline; plain Enter sends (handled below).
                                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
                                let filter = edit.get_event_filter();
                                let edit = edit.event_filter(EventFilter { tab: filter.tab || ac.open, escape: filter.escape || ac.open, ..filter });
                                // A click on the popup must not take the focus from the input.
                                let layer = egui::LayerId::new(Order::Foreground, ac_area);
                                let on_popup = ac.open && ctx.pointer_interact_pos().and_then(|p| ctx.layer_id_at(p)) == Some(layer);
                                let surrender = ctx.options(|o| o.input_options.surrender_focus_on);
                                if on_popup {
                                    ctx.options_mut(|o| o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never);
                                }
                                let out = edit.show(ui);
                                ctx.options_mut(|o| o.input_options.surrender_focus_on = surrender);
                                let resp = out.response.response;
                                text_menu::text_menu(ui, &resp, draft);
                                let cursor = out.cursor_range.map_or_else(|| draft.chars().count(), |r| r.primary.index.0);
                                let start = draft.chars().take(cursor).enumerate().filter(|(_, c)| c.is_whitespace()).last().map_or(0, |(i, _)| i + 1);
                                let mut word: String = draft.chars().skip(start).take(cursor - start).collect();
                                // Accessibility > "Suggest people while typing @": off, no member list opens.
                                if !cx.settings.mention_suggestions && word.starts_with('@') {
                                    word.clear();
                                }
                                let glyph = |s: &str| pickers::drawable(&ctx, s);
                                // A draft that is just a command's name opens the slash picker instead.
                                if let Some(typed) = commands::query(draft) {
                                    let only = commands::app_filter(&ctx, edit_id);
                                    let (found, rail) = commands::hits(state, ch, typed, only);
                                    let status = found.is_empty().then(|| commands::status(state, ch, typed)).flatten();
                                    // Nothing to list or say: `/tts hi @Al` is an ordinary draft and its @ still completes.
                                    if !found.is_empty() || status.is_some() {
                                        let exact = commands::exact(&found, typed, state.chat.commands.chosen.contains_key(&ch));
                                        let (hits, accepted) = ac.update(&format!("/{typed}"), &keys, || found);
                                        let accepted = accepted.or(exact.filter(|_| !hits.is_empty()));
                                        // Only a list takes Enter and Tab; a message ("Loading…") must never swallow a send.
                                        if status.is_some() && ctx.input(|i| i.key_pressed(Key::Escape)) {
                                            ac.dismissed = Some(format!("/{typed}"));
                                        }
                                        if !hits.is_empty() || (status.is_some() && ac.dismissed.as_deref() != Some(&format!("/{typed}"))) {
                                            slash_view = Some(SlashView { typed: typed.to_owned(), hits, rail, status, only, accepted, moved: keys.down != keys.up, focused: resp.has_focus() });
                                        }
                                        return resp;
                                    }
                                }
                                let (rows, accepted) = ac.update(&word, &keys, || {
                                    if let Some(autocomplete::Trigger::Member(m)) = autocomplete::trigger(&word) {
                                        member_query = Some(m.to_owned());
                                    }
                                    let mut rows = crate::plugins::chat::sort_emoji_rows(autocomplete::suggest(state, ch, &word, &glyph), &cx.settings.frequent_emoji);
                                    rows.extend(autocomplete::games(state, &word, autocomplete::MAX_ROWS.saturating_sub(rows.len())));
                                    rows
                                });
                                if !rows.is_empty() {
                                    let title = if rows.iter().all(|r| r.detail == "Game") { "Games".to_owned() } else { autocomplete::title(&word) };
                                    ac_view = Some(AcView { rows, range: start..cursor, title, accepted, moved: keys.down != keys.up, focused: resp.has_focus() });
                                }
                                resp
                            })
                            .inner
                    })
                    .inner
                })
                .inner
            })
            .inner
    });
    let resp = shown.inner;
    let frame_rect = shown.response.rect;
    if !panel {
        // Toasts sit above it (ui/mod.rs `show_toasts`).
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("rc_composer_top"), (frame_rect.top(), pass)));
    }
    super::messages::sheen(ui.painter(), frame_rect, f32::from(r), &pal.tk);
    // The popup and the row it accepted (Enter / Tab this pass, or a click).
    let mut ac_open = false;
    if let Some(v) = ac_view {
        let mut pick = v.accepted;
        if pick.is_none() && v.focused {
            // Between the chat header and the box, 8 px off both: it never covers the input.
            let max_h = (frame_rect.top() - chat_top - 16.0).max(AC_HEADER_H + AC_ROW_H + 16.0);
            pick = ac_popup(&ctx, cx, &pal, guild_id, ac_area, frame_rect, max_h, &v.title, &v.rows, &mut ac.selected, v.moved);
            ac_open = pick.is_none();
        }
        if let Some(row) = pick.and_then(|i| v.rows.get(i)) {
            accept_row(&ctx, cx, ch, edit_id, v.range, row);
            ac.dismissed = None;
            ac.selected = 0;
        }
    }
    if let Some(v) = slash_view {
        let mut pick = v.accepted;
        let mut retry = false;
        if pick.is_none() && v.focused {
            let max_h = (frame_rect.top() - chat_top - 16.0).max(AC_HEADER_H + AC_ROW_H + 16.0);
            let view = commands::View { typed: &v.typed, hits: &v.hits, rail: &v.rail, status: v.status, only: v.only, reveal: v.moved };
            let out = commands::popup(&ctx, cx, &pal, ac_area, edit_id, frame_rect, max_h, &view, &mut ac.selected);
            (pick, retry) = (out.pick, out.retry);
            // Only a list takes Enter and Tab; a message ("Loading…") never swallows a send.
            ac_open = pick.is_none() && !v.hits.is_empty();
        }
        if let Some(hit) = pick.and_then(|i| v.hits.get(i)) {
            commands::accept(&ctx, cx, ch, edit_id, hit);
            ac.dismissed = None;
            ac.selected = 0;
        }
        if retry {
            commands::fetch(cx, ch, true);
        }
    }
    ac.open = ac_open;
    ctx.data_mut(|d| d.insert_temp(ac_id, ac));

    let draft = cx.view.drafts.entry(ch).or_default();
    let len = draft.chars().count();
    let empty = draft.is_empty();
    // "I'm typing" on edits of real text (not commands); the backend throttles to one per 8 s.
    if resp.changed() && !draft.trim().is_empty() && !draft.starts_with('/') && !crate::plugins::chat::silent_typing() {
        cx.cmd.send(Command::Chat(ChatCommand::Typing { channel_id: ch }));
    }
    // The counter chip was drawn before this frame's typing.
    if (counting || len > COUNTER_FROM || len_before > COUNTER_FROM) && len != len_before {
        ctx.request_repaint();
    }
    if empty {
        forget_mentions(&ctx, ch);
    }
    // `/` typed at the start: the command index of this channel, once (the user's own keystroke).
    if resp.changed() && cx.view.drafts.get(&ch).is_some_and(|d| commands::query(d).is_some()) {
        commands::fetch(cx, ch, false);
    }
    if let (Some(q), Some(g)) = (member_query, guild_id) {
        search_members(&ctx, cx, g, q);
    }

    let (enter, esc, up) = ui.input(|i| (i.key_pressed(Key::Enter) && !i.modifiers.shift, i.key_pressed(Key::Escape), i.key_pressed(Key::ArrowUp)));
    let overlay = editing_here || overlay_open(&ctx, cx);
    if field_back {
        resp.request_focus();
    }
    // The Send button is Enter for a click (the box lost the focus to it).
    let enter = enter || send_click;
    let typing = resp.has_focus() || send_click;
    if (field_run || typing && enter) && chosen.is_some() && cx.state.chat.commands.chosen.contains_key(&ch) {
        // A picked command runs as an interaction, never as the text `/name`. The fields may have
        // changed since the frame began: run what the state holds now.
        match cx.state.chat.commands.chosen.get(&ch).cloned().map_or(Ok(()), |c| commands::run(&ctx, cx, ch, guild_id, &c)) {
            Ok(()) => {
                cx.view.drafts.entry(ch).or_default().clear();
                cx.state.clear_chosen_command(ch);
                forget_mentions(&ctx, ch);
                tray.error = None;
            }
            Err(e) => tray.error = Some((e, now + ERROR_S)),
        }
        if !field_run || !cx.state.chat.commands.chosen.contains_key(&ch) {
            resp.request_focus();
        }
    } else if typing && enter && let Some(typed) = commands::typed_command(&ctx, cx, ch, edit_id) {
        // `/name` with no command picked is not sent as text when the name is a command here.
        match typed {
            commands::Typed::Picked => tray.error = None,
            commands::Typed::Loading => tray.error = Some(("Loading commands… press Enter again".into(), now + ERROR_S)),
            commands::Typed::Ambiguous => tray.error = Some(("Several apps have this command: pick one from the list".into(), now + ERROR_S)),
        }
        if typed != commands::Typed::Picked {
            resp.request_focus();
        }
    } else if typing && enter {
        let text = autocomplete::expand(cx.view.drafts.get(&ch).map_or("", |d| d), &mentions(&ctx, ch));
        // Plugins (TextReplace): the user's rules, once, on this send.
        let text = crate::plugins::compose::text_replace(text);
        // "@silent " first: no notifications for this message.
        let (text, silent) = tools::strip_silent(&text).map_or_else(|| (text.clone(), false), |t| (t.to_owned(), true));
        // Files in the tray, or still being prepared, make it a message with files: no shortcut then.
        let quick = if tray.files.is_empty() && tray.loading == 0 { tools::parse_quick(&text) } else { None };
        let text = if quick.is_none() && tools::convert_emoticons(cx) { tools::emoticons(&text) } else { text };
        // `/tts text` goes out as a spoken message.
        let tts = tools::tts_command(cx, ch, &text, !tray.files.is_empty());
        let text = match &tts {
            Some(Ok(spoken)) => spoken.clone(),
            _ => text,
        };
        // Plugins (FakeNitro): custom emoji I can't use here go out as picture links.
        let (text, too_long) = match pickers::emoji_links(cx.state, ch, &text, max_len) {
            Ok(linked) => (linked, None),
            Err(e) => (text, Some(e)),
        };
        let content = prepare_send(&text, !tray.files.is_empty(), max_len);
        // Files still being prepared belong to this message: wait for them (the draft stays).
        let refused = if let Some(Err(e)) = &tts {
            Some(e.clone())
        } else if tray.loading > 0 {
            Some("Still preparing files…".to_owned())
        } else if too_long.is_some() {
            too_long
        } else if content.is_none() && !text.trim().is_empty() {
            tray.over = can_attach;
            Some(format!("Message is over {max_len} characters"))
        } else {
            None
        };
        if let Some(q) = quick {
            // `+:emoji:` and `s/old/new` are not messages: one reaction or one edit.
            match tools::run_quick(cx, ch, q) {
                Ok(()) => {
                    cx.view.drafts.entry(ch).or_default().clear();
                    forget_mentions(&ctx, ch);
                    tray.error = None;
                }
                Err(e) => tray.error = Some((e, now + ERROR_S)),
            }
        } else if let Some(e) = refused {
            tray.error = Some((e, now + if tray.over { 3.0 * ERROR_S } else { ERROR_S }));
            ctx.request_repaint();
        } else if let (0, Some(content)) = (wait_ms, content) {
            let files = tray.files.drain(..).map(|f| f.file).collect();
            send(cx, ch, guild_id, content, files, silent, matches!(tts, Some(Ok(_))));
            tray.error = None;
            if let Some(d) = cx.view.drafts.get_mut(&ch) {
                d.clear();
            }
            forget_mentions(&ctx, ch);
        }
        resp.request_focus();
    } else if esc && !overlay && (reply_here.is_some() || resp.lost_focus()) {
        // egui drops focus on Esc; keep typing possible without a click (keyboard mode is
        // entered with Tab, messages/keys.rs).
        if reply_here.is_some() {
            cx.view.reply_to = None;
        }
        resp.request_focus();
        ctx.request_repaint();
    } else if up && empty && resp.has_focus() {
        edit_last(cx, ch);
    } else if super::tabs::take_focus_request(&ctx, edit_id) || (want_focus && (panel || panel_box.is_none())) {
        // A thread panel opening beside the chat takes the focus.
        resp.request_focus();
    }
    // A command mention was clicked in a message: its fields (or the box) take the focus.
    commands::focus_filled(&ctx, cx, ch, edit_id);

    if to_file {
        let text = autocomplete::expand(cx.view.drafts.get(&ch).map_or("", |d| d), &mentions(&ctx, ch));
        match tools::attach_text(&mut tray, &crate::plugins::compose::text_replace(text), cx.state.upload_limit(ch)) {
            Ok(()) => {
                (tray.error, tray.over) = (None, false);
                cx.view.drafts.entry(ch).or_default().clear();
                forget_mentions(&ctx, ch);
            }
            Err(e) => (tray.error, tray.over) = (Some((e, now + ERROR_S)), false),
        }
        resp.request_focus();
    }
    typing_line(ui, cx, &pal, ch, wait_ms);
    // One picker for both boxes: drawn by the box that opened it (the channel's when the panel's
    // is gone).
    if toggle.is_some() {
        ctx.data_mut(|d| d.insert_temp(picker_owner_id(), panel));
    }
    let panel_owns = ctx.data(|d| d.get_temp::<bool>(picker_owner_id())).unwrap_or(false);
    let pick = if panel { panel_owns } else { !panel_owns || panel_box.is_none() };
    // After the Esc handling above, which must still see the picker open.
    let picked = if pick { pickers::show(&ctx, cx, &pal, ch, frame_rect, toggle) } else { None };
    match picked {
        Some(Pick::Insert(text)) => {
            // Custom emoji read `:name:` in the draft, like the autocomplete's.
            let readable = autocomplete::readable_emoji(&text);
            if let Some(r) = &readable {
                remember_mention(&ctx, ch, r, &text);
            }
            let draft = cx.view.drafts.entry(ch).or_default();
            insert_at_cursor(&ctx, edit_id, draft, readable.as_deref().unwrap_or(&text));
        }
        Some(Pick::SendGif(url)) if wait_ms == 0 => send(cx, ch, guild_id, url, Vec::new(), false, false),
        Some(Pick::SendSticker(id)) if wait_ms == 0 => sticker::send(cx, ch, guild_id, id),
        Some(Pick::SendGif(_) | Pick::SendSticker(_)) => cx.view.toast("Slowmode is on: try again in a moment", true),
        None => {}
    }
    if new_thread {
        super::threads::open_create(cx, ch, None);
    }
    if new_poll {
        super::polls::open_create(cx, ch);
    }
    // One message per click, to this channel.
    if invite_play {
        cx.state.rpc.send_invite(cx.cmd, ch);
    }
    // The one blocking call the UI allows: the user's own file dialog.
    if pick_files && let Some(paths) = rfd::FileDialog::new().set_title("Upload a file").pick_files() {
        let limit = cx.state.upload_limit(ch);
        add_jobs(&ctx, &mut tray, ch, paths.into_iter().map(Job::Path).collect(), limit);
    }
    trays.insert(ch, tray);
    trays.retain(|_, t| !t.files.is_empty() || t.loading > 0 || t.error.is_some());
    ctx.data_mut(|d| d.insert_temp(trays_id(), trays));
}

/// The placeholder cut to one line ("Message #a-long-na…"): a multiline input wraps it.
fn fit_hint(ui: &egui::Ui, hint: String) -> String {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let max = ui.available_width() - 8.0;
    let w = ui.painter().layout_no_wrap(hint.clone(), font, Color32::WHITE).size().x;
    if w <= max {
        return hint;
    }
    let keep = (hint.chars().count() as f32 * max / w) as usize;
    hint.chars().take(keep.saturating_sub(2)).chain(['…']).collect()
}

fn trays_id() -> egui::Id {
    egui::Id::unique("rc_composer_trays")
}

/// (input id, pass) of the thread panel's box in the pass it was drawn.
fn panel_box_id() -> egui::Id {
    egui::Id::unique("rc_panel_box")
}

/// Whether the thread panel's box opened the expression picker (else the channel's).
fn picker_owner_id() -> egui::Id {
    egui::Id::unique("rc_picker_owner")
}

/// Temp-memory key of the expression picker (also set by the `emoji` demo hook).
pub(super) fn emoji_picker_id() -> egui::Id {
    pickers::id()
}

/// Whether the composer's expression picker (GIFs / emoji) is open.
pub(super) fn emoji_picker_open(ctx: &egui::Context) -> bool {
    pickers::is_open(ctx)
}

/// A 24 px button centred on the first text line without making the row taller.
fn slot_button(ui: &mut egui::Ui, row_h: f32, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    let (slot, _) = ui.allocate_exact_size(vec2(24.0, row_h), Sense::hover());
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(slot.center(), Vec2::splat(24.0))));
    add(&mut child)
}

/// `icon_button` with a painted icon: muted, bright on hover / while `on`.
fn painted_button(ui: &mut egui::Ui, pal: &Pal, tip: &str, on: bool, paint: fn(&egui::Painter, Rect, Color32, &Pal)) -> egui::Response {
    let resp = icon_button(ui, pal, "", tip, 24.0, on, pal.text);
    let color = if on || resp.hovered() || resp.has_focus() { pal.text } else { pal.muted };
    paint(ui.painter(), resp.rect, color, pal);
    resp
}

/// Discord's attach button: a filled circle with a plus cut out.
fn paint_plus(p: &egui::Painter, r: Rect, color: Color32, pal: &Pal) {
    let c = r.center();
    p.circle_filled(c, 10.0, color);
    let s = Stroke::new(2.0, pal.surface);
    p.line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], s);
    p.line_segment([c - vec2(0.0, 5.0), c + vec2(0.0, 5.0)], s);
}

/// The Send button: a paper arrow pointing right, with a notch.
fn paint_send(p: &egui::Painter, r: Rect, color: Color32, _: &Pal) {
    let c = r.center();
    let (tip, top, notch, bottom) = (c + vec2(9.0, 0.0), c + vec2(-8.0, -7.0), c + vec2(-4.0, 0.0), c + vec2(-8.0, 7.0));
    p.add(egui::Shape::convex_polygon(vec![tip, top, notch], color, Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![tip, notch, bottom], color, Stroke::NONE));
}

/// "GIF" in a rounded outline.
fn paint_gif_badge(p: &egui::Painter, r: Rect, color: Color32, _: &Pal) {
    let b = Rect::from_center_size(r.center(), vec2(20.0, 14.0));
    p.rect_stroke(b, 3, Stroke::new(1.6, color), egui::StrokeKind::Inside);
    p.text(b.center() + vec2(0.0, 0.5), Align2::CENTER_CENTER, "GIF", FontId::new(8.5, bold_family()), color);
}

/// The Stickers button: a rounded square with a peeled corner and a smile.
fn paint_sticker_badge(p: &egui::Painter, r: Rect, color: Color32, _: &Pal) {
    let b = Rect::from_center_size(r.center(), Vec2::splat(18.0));
    let s = Stroke::new(1.6, color);
    let (lt, rt, lb, rb) = (b.left_top(), b.right_top(), b.left_bottom(), b.right_bottom());
    p.add(egui::Shape::closed_line(vec![lt + vec2(3.0, 0.0), rt - vec2(3.0, 0.0), rt + vec2(0.0, 3.0), rb - vec2(0.0, 6.0), rb - vec2(6.0, 0.0), lb + vec2(3.0, 0.0), lb - vec2(0.0, 3.0), lt + vec2(0.0, 3.0)], s));
    p.add(egui::Shape::line(vec![rb - vec2(0.0, 6.0), rb - vec2(6.0, 6.0), rb - vec2(6.0, 0.0)], s));
    p.circle_filled(b.center() + vec2(-2.5, -2.0), 1.1, color);
    p.circle_filled(b.center() + vec2(2.5, -2.0), 1.1, color);
    p.add(egui::Shape::line(vec![b.center() + vec2(-3.0, 1.5), b.center() + vec2(0.0, 3.5), b.center() + vec2(3.0, 1.5)], s));
}

fn mention_queue_id() -> egui::Id {
    trays_id().with("mention")
}

/// QuickMention: `readable` goes into the box of `ch` on its next pass (`wire` is what a send expands it to).
pub(super) fn queue_mention(ctx: &egui::Context, ch: Id, readable: String, wire: String) {
    ctx.data_mut(|d| d.insert_temp(mention_queue_id(), (ch, readable, wire)));
    ctx.request_repaint();
}

/// "@Name " for the cursor, with a space first when the char before it is not whitespace.
fn padded(before: Option<char>, readable: &str) -> String {
    let lead = if before.is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
    format!("{lead}{readable} ")
}

/// Inserts `text` at the input's cursor (end if it never had one) and focuses it after.
fn insert_at_cursor(ctx: &egui::Context, edit_id: egui::Id, draft: &mut String, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ctx, edit_id).unwrap_or_default();
    let len = draft.chars().count();
    let at = state.cursor.char_range().map_or(len, |r| r.primary.index.0.min(len));
    let byte = draft.char_indices().nth(at).map_or(draft.len(), |(b, _)| b);
    draft.insert_str(byte, text);
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at + text.chars().count()))));
    state.store(ctx, edit_id);
    ctx.memory_mut(|m| m.request_focus(edit_id));
}

// ---------------------------------------------------------------------------
// Autocomplete
// ---------------------------------------------------------------------------

/// Readable mentions of the drafts (channel -> (readable, wire)), expanded on send.
type Mentions = HashMap<Id, Vec<(String, String)>>;

fn mentions_id() -> egui::Id {
    trays_id().with("mentions")
}

fn remember_mention(ctx: &egui::Context, ch: Id, readable: &str, wire: &str) {
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Mentions>(mentions_id()).entry(ch).or_default();
        // The newest wins: two people called "Alice" can't both be meant by "@Alice".
        list.retain(|(r, _)| r != readable);
        if list.len() >= 64 {
            list.remove(0);
        }
        list.push((readable.to_owned(), wire.to_owned()));
    });
}

fn mentions(ctx: &egui::Context, ch: Id) -> Vec<(String, String)> {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Mentions>(mentions_id()).get(&ch).cloned().unwrap_or_default())
}

fn forget_mentions(ctx: &egui::Context, ch: Id) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Mentions>(mentions_id()).remove(&ch));
}

/// An accepted row: its readable text replaces the word (chars `range`), its wire form is kept
/// for the send, and an emoji counts for "Frequently used".
fn accept_row(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, edit_id: egui::Id, range: std::ops::Range<usize>, row: &Row) {
    let draft = cx.view.drafts.entry(ch).or_default();
    let byte = |i: usize| draft.char_indices().nth(i).map_or(draft.len(), |(b, _)| b);
    let bytes = byte(range.start)..byte(range.end);
    draft.replace_range(bytes, &row.insert);
    let mut state = egui::text_edit::TextEditState::load(ctx, edit_id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(range.start + row.insert.chars().count()))));
    state.store(ctx, edit_id);
    ctx.memory_mut(|m| m.request_focus(edit_id));
    if let Some(wire) = &row.wire {
        remember_mention(ctx, ch, row.insert.trim_end(), wire);
    }
    pickers::record_use(cx, row.wire.as_deref().unwrap_or(&row.insert));
    ctx.request_repaint();
}

/// The autocomplete card: as wide as the composer box (`anchor`), 8 px above it and at most
/// `max_h` tall, a header line over ≤ 10 rows of one height. Hovering selects; returns the
/// clicked row. `reveal` scrolls the selected row into view (arrow keys).
#[allow(clippy::too_many_arguments)]
fn ac_popup(
    ctx: &egui::Context,
    cx: &mut UiCx<'_>,
    pal: &Pal,
    guild_id: Option<Id>,
    id: egui::Id,
    anchor: Rect,
    max_h: f32,
    title: &str,
    rows: &[Row],
    selected: &mut usize,
    reveal: bool,
) -> Option<usize> {
    // E2: the raised float colour with a `rule` edge (the popup frame's shadow).
    let frame = Frame::popup(&ctx.global_style()).fill(pal.tk.raised).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::same(8));
    let margin = frame.total_margin().sum();
    let mut clicked = None;
    egui::Area::new(id).order(Order::Foreground).fixed_pos(anchor.left_top() - vec2(0.0, 8.0)).pivot(Align2::LEFT_BOTTOM).fade_in(false).show(ctx, |ui| {
        super::motion::own(ctx, ui.layer_id());
        frame.show(ui, |ui| {
            let w = anchor.width() - margin.x;
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            let (head, _) = ui.allocate_exact_size(vec2(w, AC_HEADER_H), Sense::hover());
            let font = FontId::new(pal.label(), crate::theme::semibold_family());
            ui.painter().text(pos2(head.left() + 8.0, head.center().y - 2.0), Align2::LEFT_CENTER, title, font, pal.muted);
            let moving = ui.input(|i| i.pointer.is_moving());
            // The menus' hover fill, not the accent: role colors stay readable on it.
            let hot = ui.visuals().widgets.hovered.weak_bg_fill;
            // Whole rows only, so the last one never shows as a cut-off strip.
            let rows_h = ((max_h - margin.y - AC_HEADER_H) / AC_ROW_H).floor().max(1.0) * AC_ROW_H;
            ScrollArea::vertical().max_height(rows_h).show(ui, |ui| {
                for (i, row) in rows.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, AC_ROW_H), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == *selected, &row.label));
                    if resp.hovered() && moving {
                        *selected = i;
                    }
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                    let on = i == *selected;
                    if on && reveal {
                        resp.scroll_to_me(None);
                    }
                    if ui.is_rect_visible(rect) {
                        let fill = if on { hot } else { pal.tk.raised };
                        ui.painter().rect_filled(rect, pal.radius, fill);
                        ac_row(ui, cx, pal, guild_id, row, rect, fill);
                    }
                }
            });
        });
    });
    clicked
}

/// One row: 24 px avatar with status (members), glyph (channels, roles) or 20 px emoji, the
/// label (role colored) and the muted detail on the right.
fn ac_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, guild_id: Option<Id>, row: &Row, rect: Rect, fill: Color32) {
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(24.0));
    match &row.icon {
        autocomplete::Icon::User(u) => {
            let (user, member) = &**u;
            let url = images::user_avatar_url(guild_id, user, member.as_ref(), 48, false);
            sidebar::user_avatar_at(ui, cx.images, &url, icon, false, 1.0, (user.id, &row.label));
            sidebar::user_dot(ui.painter(), icon, cx.state, user.id, &cx.theme.colors, fill);
        }
        autocomplete::Icon::Vector(v) => super::icons::paint_channel(ui.painter(), *v, Rect::from_center_size(icon.center(), Vec2::splat(20.0)), pal.muted, fill),
        autocomplete::Icon::Emoji(e) => {
            ui.painter().text(icon.center(), Align2::CENTER_CENTER, e, FontId::proportional(20.0), pal.text);
        }
        autocomplete::Icon::Custom(e) => {
            if let Some(t) = cx.images.get(ui.ctx(), &cdn::emoji_url(e.id, false, 48), 48, false) {
                Image::from_texture(t).paint_at(ui, Rect::from_center_size(icon.center(), Vec2::splat(20.0)));
            }
        }
    }
    let x = icon.right() + 12.0;
    let detail = (!row.detail.is_empty()).then(|| one_line(ui, row.detail.clone(), FontId::proportional(pal.meta()), pal.muted, rect.width() * 0.4));
    let detail_w = detail.as_ref().map_or(0.0, |g| g.size().x + 16.0);
    let color = row.color.map_or(pal.text, |c| crate::theme::readable_on(c, pal.tk.raised.blend(fill)));
    let label = one_line(ui, row.label.clone(), FontId::proportional(pal.size), color, (rect.right() - 12.0 - detail_w - x).max(24.0));
    ui.painter().galley(pos2(x, rect.center().y - label.size().y / 2.0), label, color);
    if let Some(g) = detail {
        ui.painter().galley(pos2(rect.right() - 12.0 - g.size().x, rect.center().y - g.size().y / 2.0), g, pal.muted);
    }
}

/// `@query` beyond the local cache: op 8 once per new query (the gateway debounces).
pub(in crate::ui) fn search_members(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, query: String) {
    let id = trays_id().with("member_search");
    let key = (guild_id, query);
    if key.1.trim().is_empty() || ctx.data(|d| d.get_temp::<(Id, String)>(id)).as_ref() == Some(&key) {
        return;
    }
    if cx.state.need_member_search(guild_id, &key.1, autocomplete::SEARCH_LIMIT) {
        cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id, query: key.1.clone(), limit: autocomplete::SEARCH_LIMIT }));
    }
    ctx.data_mut(|d| d.insert_temp(id, key));
}

// ---------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------

/// Milliseconds until slowmode lets me send in `ch` again (0 = now). While one of my sends
/// there is still in flight its time is unknown, so that blocks too (1 s re-check).
fn slowmode_wait(cx: &UiCx<'_>, ch: Id) -> u64 {
    let rate = cx.state.channels.get(&ch).map_or(0, |c| c.rate_limit_per_user);
    let exempt = perm::MANAGE_MESSAGES | perm::MANAGE_CHANNELS | perm::BYPASS_SLOWMODE;
    if rate == 0 || cx.state.channel_permissions(ch) & exempt != 0 {
        return 0;
    }
    if cx.state.pending.iter().any(|p| p.channel_id == ch && p.failed.is_none()) {
        return 1000;
    }
    let me = cx.state.me.as_ref().map(|u| u.id);
    let last_mine = cx
        .state
        .messages
        .get(&ch)
        .and_then(|c| c.msgs.iter().rev().find(|m| Some(m.author.id) == me))
        .map(|m| m.id.timestamp_ms());
    slowmode_left_ms(rate, last_mine, unix_ms())
}

/// The server's send cooldown from a typing answer (`ChatEvent::SendCooldown`).
fn cooldown_ms(cx: &UiCx<'_>, ch: Id, now: Instant) -> u64 {
    cx.state.chat.send_cooldowns.get(&ch).map_or(0, |until| until.saturating_duration_since(now).as_millis() as u64)
}

fn slowmode_left_ms(rate_s: u32, last_mine_ms: Option<u64>, now_ms: u64) -> u64 {
    last_mine_ms.map_or(0, |t| (t + u64::from(rate_s) * 1000).saturating_sub(now_ms))
}

#[allow(clippy::too_many_arguments)]
fn reply_bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, guild_id: Option<Id>, mid: Id, ping: bool) {
    let state = &*cx.state;
    let name = state
        .messages
        .get(&ch)
        .and_then(|c| c.msgs.iter().find(|m| m.id == mid))
        .map(|m| state.member_display_name(guild_id, &m.author, message_member(state, guild_id, m).as_ref()))
        .unwrap_or_else(|| "a message".to_string());
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 8, top: 4, bottom: 4 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new("Replying to").size(pal.meta()).color(pal.muted));
                ui.label(RichText::new(name).size(pal.meta()).family(bold_family()).color(pal.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, pal, "×", "Cancel reply (Esc)", 24.0, false, pal.text).clicked() {
                        cx.view.reply_to = None;
                        ui.ctx().request_repaint();
                    }
                    let tip = if ping { "Mention on: the author is notified" } else { "Mention off: the author is not notified" };
                    if icon_button(ui, pal, "@", tip, 24.0, ping, pal.text).clicked()
                        && let Some(reply) = &mut cx.view.reply_to
                    {
                        reply.2 = !reply.2;
                        ui.ctx().request_repaint();
                    }
                });
            });
        })
        .response
        .rect;
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, pal.tk.rule));
}

/// Sends `content` (and `files` through the upload pipeline) as a reply if one is set. `silent`:
/// without notifications (the `@silent ` prefix); `tts`: a spoken message (`/tts`).
fn send(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, content: String, files: Vec<UploadFile>, silent: bool, tts: bool) {
    let nonce = next_nonce(unix_ms()).to_string();
    // Plugins: ClearURLs, SilentMessageToggle.
    let content = crate::plugins::chat::outgoing(content);
    crate::plugins::chat::on_send(&nonce);
    if silent {
        crate::plugins::chat::mark_silent(&nonce);
    }
    if tts {
        crate::plugins::voice::tts::mark(&nonce);
    }
    let reply = cx
        .view
        .reply_to
        .take_if(|r| r.0 == ch)
        .map(|(_, message_id, mention_author)| ReplyTo { message_id, guild_id, mention_author });
    cx.state.pending.push(PendingMessage { nonce: nonce.clone(), channel_id: ch, content: content.clone(), failed: None, reply: reply.clone() });
    if files.is_empty() {
        cx.cmd.send(Command::SendMessage { channel_id: ch, content, nonce, reply });
    } else {
        cx.state.chat.uploads.insert(nonce.clone(), Upload { files: files.clone(), ..Default::default() });
        cx.cmd.send(Command::Chat(ChatCommand::SendWithFiles { channel_id: ch, content, nonce, reply, files }));
    }
    cx.view.scroll_to_bottom = true;
}

/// Start editing my most recent editable message in the channel.
fn edit_last(cx: &mut UiCx<'_>, ch: Id) {
    let me = cx.state.me.as_ref().map(|u| u.id);
    let last = cx
        .state
        .messages
        .get(&ch)
        .and_then(|c| c.msgs.iter().rev().find(|m| Some(m.author.id) == me && m.can_edit()));
    if let Some(m) = last {
        cx.view.edit_text = m.content.clone();
        cx.view.editing = Some((ch, m.id));
    }
}

/// Whether the trimmed `text` is longer than `max` characters.
fn over_limit(text: &str, max: usize) -> bool {
    text.trim().chars().count() > max
}

/// Trimmed content, or None if over the length limit `max` or empty without files.
fn prepare_send(draft: &str, with_files: bool, max: usize) -> Option<String> {
    let t = draft.trim();
    ((with_files || !t.is_empty()) && t.chars().count() <= max).then(|| t.to_string())
}

fn snowflake_from_unix_ms(ms: u64) -> u64 {
    ms.saturating_sub(Id::DISCORD_EPOCH_MS) << 22
}

/// Current-time snowflake used as nonce, strictly increasing so two sends never share one
/// (Discord drops a repeated nonce).
fn next_nonce(unix_ms: u64) -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let n = snowflake_from_unix_ms(unix_ms).max(LAST.load(Ordering::Relaxed) + 1);
    LAST.store(n, Ordering::Relaxed);
    n
}

/// A fresh nonce for a send that does not go through the composer (Forward, polls).
pub(super) fn new_nonce() -> String {
    next_nonce(unix_ms()).to_string()
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// `RUSTCORD_MSG_DEMO` composer states (module doc), set once.
fn demo_setup(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || std::env::var_os("RUSTCORD_MSG_DEMO").is_none() || std::env::var_os("RUSTCORD_OFFLINE").is_none() {
        return;
    }
    ONCE.call_once(|| {
        let now = ctx.input(|i| i.time);
        let file = |name: &str, spoiler, description: Option<&str>| UploadFile {
            source: UploadSource::Bytes(Arc::from([])),
            filename: name.into(),
            spoiler,
            description: description.map(Into::into),
        };
        if demo("attach") {
            let gradient = |seed: u8| {
                let px = (0..150u8).flat_map(|y| (0..240u8).map(move |x| Color32::from_rgb(x.wrapping_add(seed), y.wrapping_mul(2), 160u8.wrapping_sub(seed))));
                let img = ColorImage::new([240, 150], px.collect());
                ctx.load_texture("rc_tray/demo", img, TextureOptions::LINEAR)
            };
            let files = vec![
                PendingFile { file: file("sunset.png", false, Some("A sunset")), size: 1_572_864, thumb: Some(gradient(0)) },
                PendingFile { file: file("notes.pdf", false, None), size: 348_160, thumb: None },
                PendingFile { file: file("plot-twist.png", true, None), size: 92_000, thumb: Some(gradient(90)) },
            ];
            let error = Some((format!("trailer.mp4 is over the {} limit", human_size(cx.state.upload_limit(ch))), now + 600.0));
            let tray = Tray { files, loading: 0, error, ..Default::default() };
            ctx.data_mut(|d| d.get_temp_mut_or_default::<HashMap<Id, Tray>>(trays_id()).insert(ch, tray));
        }
        if demo("select") {
            cx.view.drafts.insert(ch, "hello brave new world".into());
        }
        if demo("upload") {
            let nonce = "demo-upload".to_owned();
            let content = "Photos from the meetup".to_owned();
            cx.state.pending.push(PendingMessage { nonce: nonce.clone(), channel_id: ch, content, failed: None, reply: None });
            let files = vec![file("holiday.jpg", false, None), file("clip.gif", false, None)];
            cx.state.chat.uploads.insert(nonce, Upload { files, sent: 2 << 20, total: 5 << 20 });
        }
        if demo("typing") {
            let me = cx.state.me.as_ref().map(|u| u.id);
            let mut users: Vec<Id> = cx.state.users.keys().copied().filter(|u| Some(*u) != me).collect();
            users.sort();
            let until = Instant::now() + Duration::from_secs(60);
            let typing = cx.state.chat.typing.entry(ch).or_default();
            for u in users.into_iter().take(2) {
                typing.insert(u, Typist { until, nick: None });
            }
        }
        if demo("stickers") {
            pickers::open(ctx, Tab::Sticker);
        }
        if demo("gif") {
            pickers::open(ctx, Tab::Gif);
            let categories = ["happy", "thumbs up", "dance", "facepalm", "hug", "wow"].map(|c| GifItem { category: Some(c.into()), ..Default::default() });
            let gifs = [(498, 280), (480, 480), (320, 240), (400, 520), (498, 374), (360, 202), (300, 300), (480, 270)]
                .map(|(width, height)| GifItem { width, height, ..Default::default() });
            let items = categories.into_iter().chain(gifs).collect();
            cx.state.chat.gifs = Some(GifView { query: None, result: Some(Ok(items)) });
        }
        if demo("style") {
            let draft = "**bold** *italic* __under__ ~~strike~~ `code` ||spoiler|| hi @Ferris https://rust-lang.org
> a quote with **bold**
# heading
-# small print
- list item";
            cx.view.drafts.insert(ch, draft.into());
            remember_mention(ctx, ch, "@Ferris", "<@1>");
        }
        for (flag, draft) in [("ac", "@"), ("ac-channel", "see #"), ("ac-emoji", "nice :sm"), ("ac-game", "anyone up for @fa")] {
            if demo(flag) {
                cx.view.drafts.insert(ch, draft.into());
            }
        }
        if demo("ac-game") && cx.state.activity.table.is_none() {
            let games = r#"[{"id":"427520","name":"Factorio","executables":[{"name":"factorio.exe","os":"win32"},{"name":"factorio","os":"linux"},{"name":"factorio.app","os":"darwin"}]},
                {"id":"1","name":"Fall Guys","executables":[{"name":"fallguys_client.exe","os":"win32"},{"name":"fallguys","os":"linux"},{"name":"fall guys.app","os":"darwin"}]}]"#;
            cx.state.activity.table = crate::activity::Table::from_json(games.as_bytes()).ok().map(Arc::new);
        }
        for (flag, draft) in [("slash", "/"), ("slash-chosen", "/role add "), ("slash-fuzzy", "/r a"), ("slash-none", "/zzz"), ("slash-loading", "/"), ("slash-failed", "/he"), ("slash-run", ""), ("slash-options", "/poll "), ("slash-pick", "/warn "), ("slash-file", "/describe "), ("slash-launcher", ""), ("slash-launcher-app", ""), ("slash-builtin", "/"), ("slash-builtin-chosen", "/timeout "), ("slash-mention", ""), ("slash-restored", "/poll")] {
            if demo(flag) {
                cx.view.drafts.insert(ch, draft.into());
                commands::demo_index(cx.state, ch, flag);
                if flag == "slash-pick" {
                    ctx.memory_mut(|m| m.request_focus(options::field_id(ch, 0)));
                }
            }
        }
        if demo("play") && crate::config::offline_mode() {
            cx.state.rpc.demo_party();
        }
        if demo("cooldown") {
            cx.state.chat.send_cooldowns.insert(ch, Instant::now() + Duration::from_secs(42));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::typing::typing_job;
    use super::*;

    #[test]
    fn a_mention_gets_a_space_after_text_and_one_behind() {
        assert_eq!(padded(None, "@A"), "@A ");
        assert_eq!(padded(Some('i'), "@A"), " @A ");
        assert_eq!(padded(Some(' '), "@A"), "@A ");
        assert_eq!(padded(Some('\n'), "@A"), "@A ");
        let map = [("@Alice".to_string(), "<@2>".to_string())];
        assert_eq!(autocomplete::expand("hi @Alice ", &map), "hi <@2> ");
    }

    #[test]
    fn slowmode_counts_down_from_my_last_message() {
        assert_eq!(slowmode_left_ms(10, None, 5_000), 0);
        assert_eq!(slowmode_left_ms(10, Some(1_000), 5_000), 6_000);
        assert_eq!(slowmode_left_ms(10, Some(1_000), 11_000), 0);
        assert_eq!(slowmode_left_ms(10, Some(1_000), 99_000), 0);
    }

    #[test]
    fn send_text_is_trimmed_and_limited() {
        const MAX_LEN: usize = 2000;
        assert_eq!(prepare_send("  hi\n", false, MAX_LEN), Some("hi".to_string()));
        assert_eq!(prepare_send(" \n\t", false, MAX_LEN), None);
        assert_eq!(prepare_send(" \n\t", true, MAX_LEN), Some(String::new()), "files may go without text");
        assert_eq!(prepare_send(&"ä".repeat(MAX_LEN), false, MAX_LEN).map(|s| s.chars().count()), Some(MAX_LEN));
        assert_eq!(prepare_send(&"a".repeat(MAX_LEN + 1), true, MAX_LEN), None);
        // Nitro: 4000.
        assert!(prepare_send(&"a".repeat(MAX_LEN + 1), true, 4000).is_some());
    }

    #[test]
    fn the_file_offer_ends_when_the_text_fits() {
        assert!(over_limit(&"a".repeat(2001), 2000));
        assert!(!over_limit(&format!("  {} ", "a".repeat(2000)), 2000), "trimmed, exactly at the limit");
        assert!(!over_limit("", 2000));
    }

    #[test]
    fn nonce_is_a_time_snowflake() {
        let ms = 1_768_478_400_000;
        let n = snowflake_from_unix_ms(ms);
        assert_eq!(Id(n).timestamp_ms(), ms);
        let a = next_nonce(ms);
        let b = next_nonce(ms);
        assert!(a >= n && b > a);
    }

    #[test]
    fn typing_names_are_bold() {
        let f = FontId::proportional(12.0);
        let job = typing_job("Ann and Bo are typing…", &["Ann".into(), "Bo".into()], f.clone(), f, Color32::GRAY, Color32::WHITE);
        let parts: Vec<_> = job.sections.iter().map(|s| (&job.text[s.byte_range.start.0..s.byte_range.end.0], s.format.color == Color32::WHITE)).collect();
        assert_eq!(parts, [("", false), ("Ann", true), (" and ", false), ("Bo", true), (" are typing…", false)]);
    }

    #[test]
    fn insert_goes_to_the_cursor() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("t");
        let mut s = "héllo".to_string();
        insert_at_cursor(&ctx, id, &mut s, "👍");
        assert_eq!(s, "héllo👍", "no cursor yet: at the end");
        let mut st = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(2))));
        st.store(&ctx, id);
        insert_at_cursor(&ctx, id, &mut s, "x");
        assert_eq!(s, "héxllo👍");
    }
}
