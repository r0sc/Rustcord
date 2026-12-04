//! Set Custom Status (`Modal::CustomStatus`: emoji, text, "Clear after") and the lower part of
//! the account popout (status picker, custom status row, Edit Profile). Both save through the
//! settings proto: `ChatCommand::SetStatus` (op 3), then `SetPersistentStatus` (the PATCH), and `SetCustomStatus`.
//! OWNERSHIP: user-settings engineer (docs/SOCIAL_UI_DESIGN.md).

mod accounts;

use super::{Page, finish_op, op_line, op_state};
use crate::api::cdn;
use crate::api::settings_proto::SettingValue;
use crate::backend::{AccountCommand, ChatCommand, Command, CommandSender, OpKind};
use crate::config::{MAX_STATUS_PRESETS, StatusPreset};
use crate::model::{CustomEmoji, CustomStatus, Emoji, UserStatus};
use crate::state::AppState;
use crate::state::account::OpState;
use crate::ui::icons::{self, Icon};
use crate::ui::messages::{Btn, Pal, button, icon_button};
use crate::ui::sidebar::{paint_status, presence_label, status_label, user_presence};
use crate::ui::{Modal, UiCx, dialog, dialog_footer, pickers};
use chrono::{DateTime, Duration, TimeZone};
use egui::{Align2, FontId, Frame, Margin, Rect, Sense, TextEdit, Vec2, pos2, vec2};

/// Set Custom Status drafts.
#[derive(Default)]
pub(super) struct StatusForm {
    text: String,
    /// Unicode emoji (a saved custom emoji is kept as it was).
    emoji: Option<Emoji>,
    clear: Expiry,
    /// Emoji search in the little picker.
    query: String,
    /// Save was clicked: the modal closes once that write is done.
    saving: bool,
}

/// "Clear after" presets (Discord's order).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Expiry {
    #[default]
    Today,
    Hours4,
    Hour1,
    Min30,
    Never,
}

impl Expiry {
    const ALL: [Expiry; 5] = [Expiry::Today, Expiry::Hours4, Expiry::Hour1, Expiry::Min30, Expiry::Never];

    /// The key stored in `StatusPreset::clear`.
    fn key(self) -> &'static str {
        match self {
            Expiry::Today => "today",
            Expiry::Hours4 => "4h",
            Expiry::Hour1 => "1h",
            Expiry::Min30 => "30m",
            Expiry::Never => "never",
        }
    }

    /// Unknown keys read as "Today".
    fn from_key(k: &str) -> Expiry {
        Expiry::ALL.into_iter().find(|e| e.key() == k).unwrap_or_default()
    }

    /// A preset row's tooltip.
    fn clears(self) -> &'static str {
        match self {
            Expiry::Today => "Clears today",
            Expiry::Hours4 => "Clears after 4 hours",
            Expiry::Hour1 => "Clears after 1 hour",
            Expiry::Min30 => "Clears after 30 minutes",
            Expiry::Never => "Doesn't clear",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Expiry::Today => "Today",
            Expiry::Hours4 => "4 hours",
            Expiry::Hour1 => "1 hour",
            Expiry::Min30 => "30 minutes",
            Expiry::Never => "Don't clear",
        }
    }

    /// Unix ms when a status set at `now` ends ("Today": the next local midnight); None = never.
    fn ends<Tz: TimeZone>(self, now: DateTime<Tz>) -> Option<u64> {
        let after = |d: Duration| Some((now.clone() + d).timestamp_millis().max(0) as u64);
        match self {
            Expiry::Today => {
                let midnight = now.date_naive().succ_opt()?.and_hms_opt(0, 0, 0)?;
                // A skipped midnight (DST): a day from now.
                match now.timezone().from_local_datetime(&midnight).earliest() {
                    Some(t) => Some(t.timestamp_millis().max(0) as u64),
                    None => after(Duration::hours(24)),
                }
            }
            Expiry::Hours4 => after(Duration::hours(4)),
            Expiry::Hour1 => after(Duration::hours(1)),
            Expiry::Min30 => after(Duration::minutes(30)),
            Expiry::Never => None,
        }
    }
}

/// Adds `p` at the front, or says why it can't (the button's disabled tooltip).
fn add_preset(list: &mut Vec<StatusPreset>, p: StatusPreset) -> Result<(), &'static str> {
    preset_check(list, &p)?;
    list.insert(0, p);
    Ok(())
}

fn preset_check(list: &[StatusPreset], p: &StatusPreset) -> Result<(), &'static str> {
    if p.text.is_none() && p.emoji.is_none() {
        return Err("Add text or an emoji first.");
    }
    if list.contains(p) {
        return Err("Already a preset");
    }
    if list.len() >= MAX_STATUS_PRESETS {
        return Err("You have 8 presets. Remove one first.");
    }
    Ok(())
}

/// The modal's draft as a preset.
fn draft_preset(f: &StatusForm) -> StatusPreset {
    let text = f.text.trim();
    StatusPreset { text: (!text.is_empty()).then(|| text.to_owned()), emoji: f.emoji.clone(), clear: f.clear.key().to_owned() }
}

/// The write one click on a preset sends.
fn preset_command<Tz: TimeZone>(p: &StatusPreset, now: DateTime<Tz>) -> AccountCommand {
    let set = p.text.is_some() || p.emoji.is_some();
    let expires_at_ms = if set { Expiry::from_key(&p.clear).ends(now) } else { None };
    AccountCommand::SetCustomStatus { text: p.text.clone(), emoji: p.emoji.clone(), expires_at_ms }
}

/// The statuses that can end by themselves (Online is the status they return to).
const TIMED_STATUSES: [UserStatus; 3] = [UserStatus::Idle, UserStatus::Dnd, UserStatus::Invisible];

/// "For …" lengths of a timed status in ms (Discord's list).
const STATUS_FOR: [(&str, u64); 5] = [
    ("For 15 minutes", 15 * 60_000),
    ("For 1 hour", 3_600_000),
    ("For 8 hours", 8 * 3_600_000),
    ("For 24 hours", 24 * 3_600_000),
    ("For 3 days", 72 * 3_600_000),
];

fn timed(s: UserStatus) -> bool {
    TIMED_STATUSES.contains(&s)
}

/// The settings-proto write of a timed status: 11.1 and 11.4 (`ends` None = no end).
fn timed_values(status: UserStatus, ends: Option<u64>) -> Vec<(Vec<u32>, SettingValue)> {
    vec![(vec![1], SettingValue::Str(status.as_str().to_owned())), (vec![4], SettingValue::Fixed64(ends.unwrap_or(0)))]
}

/// How long Discord is given to end a timed status itself before Rustcord does (UNCONFIRMED
/// which side does it, docs/FEATURES_NOTES.md §3.1).
const END_GRACE_MS: u64 = 15_000;

/// The end that Rustcord already acted on (or tried), so a failed write is not repeated every frame.
static ENDED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What a timed status needs at `now_ms`: nothing, a wait of this many ms, or to be ended.
#[derive(Debug, PartialEq)]
enum Timed {
    Nothing,
    Wait(u64),
    End,
}

fn timed_step(ends: Option<u64>, now_ms: u64, already: u64) -> Timed {
    match ends {
        Some(at) if at != already => match (at + END_GRACE_MS).checked_sub(now_ms) {
            Some(left) if left > 0 => Timed::Wait(left),
            _ => Timed::End,
        },
        _ => Timed::Nothing,
    }
}

/// Called every frame on the main screen. When the time I chose for Idle, Do not disturb or
/// Invisible is up, I am back to Online: Discord is left `END_GRACE_MS` to do it, then the one
/// op 3 and the one settings write that carry out my own choice go out (and the status shows
/// Online at once, like any synced option). Nothing else is ever changed this way.
pub(in crate::ui) fn end_timed(ctx: &egui::Context, state: &mut AppState, cmd: &CommandSender) {
    use std::sync::atomic::Ordering;
    if !state.account.settings.loaded || state.conn != crate::backend::ConnState::Connected {
        return;
    }
    let ends = state.account.settings.status_expires_at_ms();
    match timed_step(ends, now_ms(), ENDED.load(Ordering::Relaxed)) {
        Timed::Nothing => {}
        Timed::Wait(ms) => ctx.request_repaint_after(std::time::Duration::from_millis(ms)),
        // An end left behind while the status is already Online carries out no choice of mine:
        // it is only forgotten here, nothing is sent.
        Timed::End if !state.account.settings.status.status.is_some_and(timed) => {
            ENDED.store(ends.unwrap_or(0), Ordering::Relaxed);
            state.account.settings.set_local(11, &[(vec![4], SettingValue::Fixed64(0))]);
        }
        Timed::End => {
            let write = AccountCommand::SetSetting { top: 11, values: timed_values(UserStatus::Online, None) };
            if state.account.begin(write.op()) {
                ENDED.store(ends.unwrap_or(0), Ordering::Relaxed);
                cmd.send(Command::Chat(ChatCommand::SetStatus { status: UserStatus::Online, afk: false }));
                if let AccountCommand::SetSetting { top, values } = &write {
                    state.account.settings.set_local(*top, values);
                }
                cmd.send(Command::Account(write));
            }
        }
    }
}

/// When my timed status ends, if it hasn't yet.
fn status_ends(state: &AppState, now_ms: u64) -> Option<DateTime<chrono::Local>> {
    let at = state.account.settings.status_expires_at_ms().filter(|&t| t > now_ms)?;
    chrono::Local.timestamp_millis_opt(i64::try_from(at).ok()?).single()
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// My custom status as saved, hidden once expired; before READY's settings, the effective one.
/// With its expiry.
fn current(state: &AppState, now_ms: u64) -> (Option<&CustomStatus>, Option<u64>) {
    let s = &state.account.settings;
    if !s.loaded {
        return (state.chat.my_custom_status.as_ref(), None);
    }
    let ends = s.status.custom_status_expires_at_ms;
    if ends.is_some_and(|e| e <= now_ms) {
        return (None, None);
    }
    (s.status.custom_status.as_ref(), ends)
}

/// A status emoji centred at `c`: a custom one's image, a unicode one the font has, else ☺.
fn paint_emoji(ui: &mut egui::Ui, images: &mut crate::ui::images::ImageCache, e: Option<&Emoji>, c: egui::Pos2, fallback: egui::Color32) {
    let font = FontId::proportional(18.0);
    match e {
        Some(Emoji { id: Some(id), animated, .. }) => {
            if let Some(tex) = images.get(ui.ctx(), &cdn::emoji_url(*id, *animated, 48), 48, false) {
                egui::Image::from_texture(tex).paint_at(ui, Rect::from_center_size(c, Vec2::splat(20.0)));
            }
        }
        Some(Emoji { name: Some(n), .. }) if pickers::drawable(ui.ctx(), n) => {
            ui.painter().text(c, Align2::CENTER_CENTER, n, font, ui.visuals().text_color());
        }
        _ => {
            icons::paint(ui.painter(), Icon::Smile, Rect::from_center_size(c, Vec2::splat(20.0)), fallback, egui::Color32::TRANSPARENT);
        }
    }
}

/// Opens Set Custom Status (account popout), prefilled with the current one.
pub(super) fn open_custom_status(cx: &mut UiCx<'_>) {
    let (cur, ends) = current(cx.state, now_ms());
    let f = &mut cx.view.user_settings_ui.status;
    f.text = cur.and_then(|c| c.text.clone()).unwrap_or_default();
    f.emoji = cur.and_then(|c| c.emoji.clone());
    f.clear = if cur.is_some() && ends.is_none() { Expiry::Never } else { Expiry::Today };
    f.query.clear();
    f.saving = false;
    cx.view.profile_card = None;
    cx.view.modal = Some(Modal::CustomStatus);
}

/// `Modal::CustomStatus`: emoji button + text (128) + clear ×, "Clear after", Save. Saving an
/// empty status clears it. Closes once the write is done; its error stays in the dialog.
pub fn custom_status_modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let state = op_state(cx, OpKind::SetCustomStatus).filter(|_| cx.view.user_settings_ui.status.saving);
    if matches!(state, Some(OpState::Done(_))) {
        close(cx);
        return;
    }
    let pending = state == Some(OpState::Pending);
    let theme = &*cx.theme;
    let pal = Pal::new(theme);
    let (f, frequent) = (&mut cx.view.user_settings_ui.status, &cx.settings.frequent_emoji);
    let images = &mut *cx.images;
    let server = pickers::status_emoji(cx.state);
    // Server emoji exist but this account may not use them in a status: say so in the picker.
    let needs_nitro = server.is_empty() && cx.state.guilds.iter().any(|g| !g.emojis.is_empty());
    let preset = draft_preset(f);
    let problem = preset_check(&cx.settings.status_presets, &preset).err();
    let mut save_preset = false;
    let resp = dialog(ctx, theme, "rc_custom_status", 442.0, "Set a custom status", |ui| {
        ui.add_enabled_ui(!pending, |ui| {
            // An input (§9): the well fill and a 1 px `edge` border; focused, the 2 px focus ring
            // replaces the border, as on egui-framed fields.
            let well = theme.colors.code_background.to_color32();
            let edit_id = ui.make_persistent_id("rc_custom_status_text");
            let focused = ui.memory(|m| m.has_focus(edit_id));
            let field = Frame::new().fill(well).stroke(egui::Stroke::new(1.0, pal.tk.edge)).corner_radius(pal.radius).inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let button = icon_button(ui, &pal, "", "Choose an emoji", 28.0, f.emoji.is_some(), pal.text);
                    paint_emoji(ui, images, f.emoji.as_ref(), button.rect.center(), if button.hovered() { pal.text } else { pal.muted });
                    egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        if let Some(e) = emoji_grid(ui, images, &pal, &mut f.query, frequent, &server, needs_nitro) {
                            f.emoji = Some(e);
                            ui.close();
                        }
                    });
                    let set = !f.text.is_empty() || f.emoji.is_some();
                    let w = ui.available_width() - if set { 34.0 } else { 0.0 };
                    let edit = TextEdit::singleline(&mut f.text).id(edit_id).char_limit(128).hint_text("What's on your mind?").frame(Frame::NONE).desired_width(w);
                    ui.add(edit);
                    if set && super::super::messages::vector_button(ui, &pal, Icon::Close, "Clear status", 28.0, false, pal.text).clicked() {
                        (f.text, f.emoji) = (String::new(), None);
                    }
                });
            });
            if focused {
                ui.painter().rect_stroke(field.response.rect, pal.radius, egui::Stroke::new(2.0, pal.tk.focus), egui::StrokeKind::Inside);
            }
            ui.add_space(4.0);
            super::field_label(ui, &pal, "Clear after");
            egui::ComboBox::from_id_salt("rc_status_clear").width(ui.available_width()).selected_text(f.clear.label()).icon(super::combo_icon).show_ui(ui, |ui| {
                for e in Expiry::ALL {
                    ui.selectable_value(&mut f.clear, e, e.label());
                }
            });
        });
        op_line(ui, &pal, state.as_ref(), "Saving…");
        ui.add_space(8.0);
        dialog_footer(ui, |ui| {
            if button(ui, &pal, Btn::Primary, if pending { "Saving…" } else { "Save" }, !pending).clicked() {
                return Some(true);
            }
            if button(ui, &pal, Btn::Ghost, "Cancel", true).clicked() {
                return Some(false);
            }
            // At the left end of the same row.
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let b = button(&mut left, &pal, Btn::Secondary, "Save as preset", !pending && problem.is_none());
            save_preset = b.on_disabled_hover_text(problem.unwrap_or_default()).clicked();
            None
        })
    });
    if save_preset {
        let f = &cx.view.user_settings_ui.status;
        if add_preset(&mut cx.settings.status_presets, draft_preset(f)).is_ok() {
            match cx.settings.save() {
                Ok(()) => cx.view.toast("Saved as a preset", false),
                Err(e) => cx.view.toast(format!("Could not save settings: {e}"), true),
            }
        }
    }
    match resp.inner {
        Some(true) => {
            let f = &cx.view.user_settings_ui.status;
            let text = f.text.trim();
            let text = (!text.is_empty()).then(|| text.to_owned());
            let set = text.is_some() || f.emoji.is_some();
            let expires_at_ms = if set { f.clear.ends(chrono::Local::now()) } else { None };
            let cmd = AccountCommand::SetCustomStatus { text, emoji: f.emoji.clone(), expires_at_ms };
            if cx.state.account.begin(cmd.op()) {
                cx.cmd.send(Command::Account(cmd));
                cx.view.user_settings_ui.status.saving = true;
            }
        }
        Some(false) => close(cx),
        None if resp.should_close() => close(cx),
        None => {}
    }
}

fn close(cx: &mut UiCx<'_>) {
    cx.view.modal = None;
    cx.view.user_settings_ui.status.saving = false;
    finish_op(cx, OpKind::SetCustomStatus);
}

/// A small emoji chooser: search, else my frequently used plus the first smileys; with Nitro my
/// servers' emoji below (`server`, filtered by the search); `needs_nitro` adds the hint instead.
/// Returns the clicked emoji.
fn emoji_grid(ui: &mut egui::Ui, images: &mut crate::ui::images::ImageCache, pal: &Pal, query: &mut String, frequent: &[(String, u32)], server: &[(&str, Vec<&CustomEmoji>)], needs_nitro: bool) -> Option<Emoji> {
    const MAX: usize = 48;
    ui.set_width(8.0 * 36.0);
    ui.add(TextEdit::singleline(query).hint_text("Find an emoji").desired_width(f32::INFINITY)).request_focus();
    let ctx = ui.ctx().clone();
    let mut list: Vec<&str> = Vec::with_capacity(MAX);
    let mut push = |s: &'static str| {
        if list.len() < MAX && !list.contains(&s) && pickers::drawable(&ctx, s) {
            list.push(s);
        }
    };
    if query.trim().is_empty() {
        // `frequent_emoji` holds owned strings: map them to the static table entries.
        for (s, _) in frequent.iter().filter(|(s, _)| !s.starts_with('<')) {
            if let Some(e) = emojis::get(s) {
                push(e.as_str());
            }
        }
        for e in crate::emoji::category_emojis(crate::emoji::CATEGORIES[0].1) {
            push(e.as_str());
        }
    } else {
        for (_, e) in crate::emoji::search(query, MAX) {
            push(e.as_str());
        }
    }
    let mut picked = None;
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for s in list {
                // Drawn like the picker's cells (colour font), not as the button's monochrome icon text.
                let b = icon_button(ui, pal, "", s, 32.0, true, pal.text);
                ui.painter().text(b.rect.center(), Align2::CENTER_CENTER, s, FontId::proportional(20.0), pal.text);
                if b.clicked() {
                    picked = Some(Emoji { id: None, name: Some(s.to_owned()), animated: false });
                }
            }
        });
        let q = query.trim().to_lowercase();
        for (guild, emoji) in server {
            let shown: Vec<_> = emoji.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)).collect();
            if shown.is_empty() {
                continue;
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new(*guild).size(pal.meta()).color(pal.muted)).truncate());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for e in shown {
                    let this = Emoji { id: Some(e.id), name: Some(e.name.clone()), animated: e.animated };
                    let b = icon_button(ui, pal, "", &format!(":{}:", e.name), 32.0, true, pal.text);
                    paint_emoji(ui, images, Some(&this), b.rect.center(), pal.text);
                    if b.clicked() {
                        picked = Some(this);
                    }
                }
            });
        }
        if needs_nitro {
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new("Server emoji in a status need Nitro.").size(pal.meta()).color(pal.muted)).wrap());
        }
    });
    picked
}

/// A submenu flyout beside `row`: opens on hover or click, closes once the pointer leaves the
/// row and the flyout (the account popout's status and pause rows). `children`: flyouts opened
/// from inside this one; the pointer over one of them keeps this open, and they close with it.
/// `nested`: this one is itself opened from a flyout (egui keeps one popup open, so its state
/// is kept here).
#[allow(clippy::too_many_arguments)]
fn flyout(ctx: &egui::Context, id: egui::Id, row: Rect, resp: &egui::Response, layer: egui::LayerId, children: &[egui::Id], nested: bool, add: impl FnOnce(&mut egui::Ui)) {
    let open = if nested { ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) } else { egui::Popup::is_id_open(ctx, id) };
    let near = children.iter().filter(|c| ctx.data(|d| d.get_temp::<bool>(**c)).unwrap_or(false)).filter_map(|c| ctx.memory(|m| m.area_rect(*c))).fold(ctx.memory(|m| m.area_rect(id)).map_or(row, |r| row.union(r)), |a, r| a.union(r)).expand(6.0);
    let away = open && ctx.pointer_hover_pos().is_some_and(|p| !near.contains(p));
    // The right arrow on a focused row opens it too (keyboard).
    let want = resp.hovered() || resp.clicked() || (resp.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)));
    if away {
        for c in children {
            ctx.data_mut(|d| d.insert_temp(*c, false));
        }
    }
    let popup = egui::Popup::new(id, ctx.clone(), row, layer).kind(egui::PopupKind::Menu).style(egui::containers::menu::menu_style);
    let popup = if nested {
        let now = want || (open && !away);
        ctx.data_mut(|d| d.insert_temp(id, now));
        popup.open(now)
    } else {
        popup.open_memory(if want { Some(egui::SetOpenCommand::Bool(true)) } else { away.then_some(egui::SetOpenCommand::Bool(false)) })
    };
    popup
        // A click in the list (the × on a preset) keeps it open; picks close the whole popout.
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::RIGHT_START)
        .align_alternatives(&[egui::RectAlign::LEFT_START])
        .gap(16.0)
        .show(|ui| {
            ui.set_width(188.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
}

/// Sets my status, optionally until `ends` (ms): op 3 now, then the settings write (errors: toast); the
/// proto codec is unit-tested against the FEATURES_NOTES §3.1 vectors (api/settings_proto.rs `vectors_*`).
/// A timed one writes the status and its end (11.4) together, shown at once like a synced option.
/// False when the last change is still saving.
pub(in crate::ui) fn set_status(cx: &mut UiCx<'_>, status: UserStatus, ends: Option<u64>) -> bool {
    let timed_write = ends.map(|_| AccountCommand::SetSetting { top: 11, values: timed_values(status, ends) });
    if timed_write.as_ref().is_some_and(|c| !cx.state.account.begin(c.op())) {
        cx.view.toast("Your last status change is still saving.", true);
        return false;
    }
    cx.cmd.send(Command::Chat(ChatCommand::SetStatus { status, afk: false }));
    match timed_write {
        Some(cmd) => {
            if let AccountCommand::SetSetting { top, values } = &cmd {
                cx.state.account.settings.set_local(*top, values);
            }
            cx.cmd.send(Command::Account(cmd));
        }
        None => cx.cmd.send(Command::Account(AccountCommand::SetPersistentStatus { status })),
    }
    true
}

/// Do not disturb for one hour: the "For 1 hour" entry of the status menu.
pub(in crate::ui) fn dnd_for_hour(cx: &mut UiCx<'_>) {
    let hour = STATUS_FOR[1].1;
    set_status(cx, UserStatus::Dnd, Some(now_ms() + hour));
}

/// Lower part of the account popout (my card above the user panel): one row with my status
/// (icon, name, ▸) whose flyout on the right lists the statuses I can pick (mine checked; it
/// opens on hover or click; a pick is saved with `SetPersistentStatus` and closes the popout),
/// then my custom status (click: edit; ×: clear) or Set Custom Status, and Edit Profile; under
/// it a second group with Copy User ID (clipboard only).
pub(in crate::ui) fn account_popout(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal) {
    let current_status = cx.state.chat.my_status;
    let c = cx.theme.colors.clone();
    let me = cx.state.me.as_ref().map(|u| u.id).unwrap_or_default();
    let (presence, label) = match current_status {
        Some(s) => (s.presence(), status_label(s)),
        None => (user_presence(cx.state, me), presence_label(user_presence(cx.state, me))),
    };
    // A timed Idle, Do not disturb or Invisible says when it ends.
    let label = match status_ends(cx.state, now_ms()) {
        Some(t) if current_status.is_some_and(timed) => format!("{label} until {}", crate::alerts::time_label(t, chrono::Local::now())),
        _ => label.to_owned(),
    };
    let label = label.as_str();
    let child_ids = TIMED_STATUSES.map(|s| egui::Id::unique(("rc_status_for", s.as_str())));
    let (custom, custom_emoji) = match current(cx.state, now_ms()).0 {
        Some(s) => (Some(s.text.clone().unwrap_or_else(|| "Edit custom status".into())), s.emoji.clone()),
        None => (None, None),
    };
    let ctx = ui.ctx().clone();
    let flyout_id = egui::Id::unique("rc_status_flyout");
    // The status flyout's pick and, for a timed one, when it ends (unix ms).
    let mut picked: Option<(UserStatus, Option<u64>)> = None;
    // The preset rows' results: set it / remove it (index).
    let (mut preset_pick, mut preset_remove): (Option<usize>, Option<usize>) = (None, None);
    let mine = current(cx.state, now_ms()).0.map(|s| (s.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned), s.emoji.clone()));
    // The pause flyout's pick: Some(Some(t)) pause until t, Some(None) resume.
    let mut pause_pick: Option<Option<DateTime<chrono::Local>>> = None;
    let now = chrono::Local::now();
    let (mut edit_status, mut clear_status, mut edit, mut copy_id) = (false, false, false, false);
    let mut account_pick = None;
    // A 32 px menu row (§9 menus, ui 14/500): hover fill concentric with its group, the label at
    // x 32; `open` keeps the fill (its flyout is open).
    let item_r = pal.radius.saturating_sub(4).max(2);
    let row = |ui: &mut egui::Ui, label: &str, open: bool, right: f32| {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
        let fill = if open || resp.hovered() || resp.has_focus() { pal.bg.blend(pal.tk.hover) } else { pal.bg };
        ui.painter().rect_filled(row, item_r, fill);
        let g = crate::ui::one_line(ui, label, FontId::new(pal.ui(), crate::theme::medium_family()), pal.text, row.width() - 32.0 - right);
        ui.painter().galley(pos2(row.left() + 32.0, row.center().y - g.size().y / 2.0), g, pal.text);
        (row, fill, resp)
    };
    Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 12 }).show(ui, |ui| {
        Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(4).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let open = egui::Popup::is_id_open(&ctx, flyout_id);
            let (row_rect, fill, resp) = row(ui, label, open, 24.0);
            paint_status(ui.painter(), pos2(row_rect.left() + 16.0, row_rect.center().y), 5.0, presence, &c, fill);
            let arrow = Rect::from_center_size(pos2(row_rect.right() - 14.0, row_rect.center().y), Vec2::splat(14.0));
            ui.painter().add(egui::containers::menu::SubMenuButton::arrow_shape(arrow, pal.muted));
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Status: {label}")));
            flyout(&ctx, flyout_id, row_rect, &resp, ui.layer_id(), &child_ids, false, |ui| {
                for s in [UserStatus::Online, UserStatus::Idle, UserStatus::Dnd, UserStatus::Invisible] {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                    let bg = ui.visuals().window_fill;
                    let child = child_ids.iter().zip(TIMED_STATUSES).find(|(_, t)| *t == s).map(|(id, _)| *id);
                    let open = child.is_some_and(|id| ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false));
                    // One timed flyout at a time: a row under the pointer closes the others.
                    if resp.hovered() || resp.has_focus() {
                        for other in child_ids.iter().filter(|o| Some(**o) != child) {
                            ctx.data_mut(|d| d.insert_temp(*other, false));
                        }
                    }
                    let fill = if open || resp.hovered() || resp.has_focus() { ui.visuals().widgets.hovered.weak_bg_fill } else { bg };
                    ui.painter().rect_filled(row, item_r, fill);
                    paint_status(ui.painter(), pos2(row.left() + 14.0, row.center().y), 5.0, s.presence(), &c, fill);
                    let label = status_label(s);
                    // The app's menu colours: `pal` may be a themed card's (cosmetics::theme_pal).
                    let text = ui.visuals().text_color();
                    ui.painter().text(pos2(row.left() + 30.0, row.center().y), Align2::LEFT_CENTER, label, FontId::new(pal.ui(), crate::theme::medium_family()), text);
                    if child.is_some() {
                        let arrow = Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), Vec2::splat(14.0));
                        ui.painter().add(egui::containers::menu::SubMenuButton::arrow_shape(arrow, pal.muted));
                    }
                    if current_status == Some(s) {
                        let x = row.right() - if child.is_some() { 36.0 } else { 18.0 };
                        icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(pos2(x, row.center().y), Vec2::splat(16.0)), text, fill);
                    }
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, current_status == Some(s), label));
                    // Idle, Do not disturb and Invisible: a second flyout asks for how long; a
                    // click on the row itself keeps it until it is changed.
                    if let Some(child) = child {
                        flyout(&ctx, child, row, &resp, ui.layer_id(), &[], true, |ui| {
                            let note = match s {
                                UserStatus::Dnd => "You will not receive desktop notifications",
                                UserStatus::Invisible => "You will appear offline",
                                _ => "You will show as away",
                            };
                            Frame::new().inner_margin(Margin::symmetric(12, 2)).show(ui, |ui| ui.add(egui::Label::new(egui::RichText::new(note).size(pal.meta()).color(pal.muted)).wrap()));
                            ui.add_space(4.0);
                            let now = now_ms();
                            for (label, ms) in STATUS_FOR.into_iter().map(|(l, ms)| (l, Some(ms))).chain([("Forever", None)]) {
                                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                                let fill = if resp.hovered() || resp.has_focus() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().window_fill };
                                ui.painter().rect_filled(row, item_r, fill);
                                ui.painter().text(pos2(row.left() + 12.0, row.center().y), Align2::LEFT_CENTER, label, FontId::new(pal.ui(), crate::theme::medium_family()), ui.visuals().text_color());
                                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, format!("{} {}", status_label(s), label.to_lowercase())));
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    picked = Some((s, ms.map(|ms| now + ms)));
                                }
                            }
                        });
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        picked = Some((s, None));
                    }
                }
                if !cx.settings.status_presets.is_empty() {
                    ui.separator();
                }
                for (i, p) in cx.settings.status_presets.iter().enumerate() {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                    let fill = if resp.hovered() || ui.rect_contains_pointer(row) || resp.has_focus() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().window_fill };
                    ui.painter().rect_filled(row, item_r, fill);
                    let text = ui.visuals().text_color();
                    paint_emoji(ui, cx.images, p.emoji.as_ref(), pos2(row.left() + 14.0, row.center().y), pal.muted);
                    let (label, color) = match p.text.as_deref() {
                        Some(t) => (t, text),
                        None => ("Emoji only", pal.muted),
                    };
                    let g = crate::ui::one_line(ui, label, FontId::new(pal.ui(), crate::theme::medium_family()), color, row.width() - 30.0 - 28.0);
                    ui.painter().galley(pos2(row.left() + 30.0, row.center().y - g.size().y / 2.0), g, color);
                    let is_mine = mine.as_ref().is_some_and(|m| *m == (p.text.clone(), p.emoji.clone()));
                    let x = Rect::from_center_size(pos2(row.right() - 18.0, row.center().y), Vec2::splat(20.0));
                    let hovered_row = ui.rect_contains_pointer(row);
                    if hovered_row {
                        let xr = ui.interact(x, ui.make_persistent_id(("rc_preset_remove", i)), Sense::click());
                        if xr.hovered() {
                            ui.painter().circle_filled(x.center(), 10.0, fill.blend(pal.tk.hover));
                        }
                        let c = if xr.hovered() { text } else { pal.muted };
                        icons::paint(ui.painter(), Icon::Close, Rect::from_center_size(x.center(), Vec2::splat(16.0)), c, fill);
                        xr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Remove preset"));
                        if xr.on_hover_text("Remove preset").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            preset_remove = Some(i);
                        }
                    } else if is_mine {
                        icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(x.center(), Vec2::splat(16.0)), text, fill);
                    }
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, label));
                    if resp.on_hover_text(Expiry::from_key(&p.clear).clears()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && preset_remove.is_none() {
                        preset_pick = Some(i);
                    }
                }
            });

            // Pause notifications: a flyout with the same choices as the tray.
            let (pause_label, quiet, paused) = {
                let q = &cx.settings.quiet_hours;
                match q.until(now) {
                    Some(t) if q.paused(now.timestamp()) => (format!("Paused until {}", crate::alerts::time_label(t, now)), true, true),
                    Some(t) => (format!("Quiet hours until {}", crate::alerts::time_label(t, now)), true, false),
                    None => ("Pause notifications".to_owned(), false, false),
                }
            };
            let pause_id = egui::Id::unique("rc_pause_flyout");
            let open = egui::Popup::is_id_open(&ctx, pause_id);
            let (r, fill, resp) = row(ui, &pause_label, open, 24.0);
            let bell = if quiet { Icon::BellOff } else { Icon::Bell };
            icons::paint(ui.painter(), bell, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(18.0)), pal.muted, fill);
            let arrow = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), Vec2::splat(14.0));
            ui.painter().add(egui::containers::menu::SubMenuButton::arrow_shape(arrow, pal.muted));
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, pause_label.clone()));
            flyout(&ctx, pause_id, r, &resp, ui.layer_id(), &[], false, |ui| {
                let choices = [("For 1 hour", Some(now + chrono::TimeDelta::hours(1))), ("Until tomorrow", Some(crate::alerts::tomorrow_morning(now))), ("Resume notifications", None)];
                for (label, until) in choices.into_iter().filter(|c| paused || c.1.is_some()) {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                    let fill = if resp.hovered() || resp.has_focus() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().window_fill };
                    ui.painter().rect_filled(row, item_r, fill);
                    ui.painter().text(pos2(row.left() + 12.0, row.center().y), Align2::LEFT_CENTER, label, FontId::new(pal.ui(), crate::theme::medium_family()), ui.visuals().text_color());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, label));
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        pause_pick = Some(until);
                    }
                }
            });

            // My custom status (click edits it, × clears it), or Set custom status.
            let label = custom.as_deref().unwrap_or("Set custom status");
            let (r, fill, resp) = row(ui, label, false, if custom.is_some() { 24.0 } else { 0.0 });
            paint_emoji(ui, cx.images, custom_emoji.as_ref(), pos2(r.left() + 16.0, r.center().y), pal.muted);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if custom.is_some() { "Edit custom status" } else { label }));
            edit_status = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            if custom.is_some() {
                // Registered after the row, so it takes the click.
                let x = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), Vec2::splat(20.0));
                let resp = ui.interact(x, ui.make_persistent_id("rc_clear_custom_status"), Sense::click());
                let color = if resp.hovered() { pal.text } else { pal.muted };
                if resp.hovered() {
                    ui.painter().circle_filled(x.center(), 10.0, fill.blend(pal.tk.hover));
                }
                icons::paint(ui.painter(), Icon::Close, Rect::from_center_size(x.center(), Vec2::splat(16.0)), color, egui::Color32::TRANSPARENT);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear custom status"));
                clear_status = resp.on_hover_text("Clear custom status").on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            }

            let (r, _, resp) = row(ui, "Edit profile", false, 0.0);
            icons::paint(ui.painter(), Icon::Edit, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(18.0)), pal.muted, egui::Color32::TRANSPARENT);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Edit profile"));
            edit = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        });
        // Discord's second group: Switch accounts, then Copy user ID.
        ui.add_space(8.0);
        Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(4).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            account_pick = accounts::switcher(ui, cx, pal, item_r);
            let (r, fill, resp) = row(ui, "Copy user ID", false, 0.0);
            icons::paint(ui.painter(), Icon::IdCard, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(18.0)), pal.muted, fill);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Copy user ID"));
            copy_id = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        });
    });
    if let Some(pick) = account_pick {
        accounts::act(cx, pick);
        return;
    }
    if copy_id {
        ui.ctx().copy_text(me.0.to_string());
        cx.view.toast("Copied your user ID".to_owned(), false);
    }
    if let Some((status, ends)) = picked
        && set_status(cx, status, ends)
    {
        cx.view.profile_card = None;
    }
    if let Some(i) = preset_remove {
        cx.settings.status_presets.remove(i);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    } else if let Some(p) = preset_pick.and_then(|i| cx.settings.status_presets.get(i)) {
        let cmd = preset_command(p, chrono::Local::now());
        if cx.state.account.begin(cmd.op()) {
            cx.cmd.send(Command::Account(cmd));
        }
        cx.view.profile_card = None;
    }
    if let Some(until) = pause_pick {
        let toast = crate::alerts::pause(&mut cx.settings.quiet_hours, until, now);
        cx.view.toast(toast, false);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
        cx.view.profile_card = None;
    }
    if clear_status {
        cx.cmd.send(Command::Account(AccountCommand::SetCustomStatus { text: None, emoji: None, expires_at_ms: None }));
    } else if edit_status {
        open_custom_status(cx);
    }
    if edit {
        cx.view.profile_card = None;
        (cx.view.settings_open, cx.view.settings_page) = (true, Page::Profiles);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn expiry_presets() {
        let now = Utc.with_ymd_and_hms(2026, 11, 12, 21, 30, 0).unwrap();
        let ms = |t: DateTime<Utc>| t.timestamp_millis() as u64;
        assert_eq!(Expiry::Today.ends(now), Some(ms(Utc.with_ymd_and_hms(2026, 11, 13, 0, 0, 0).unwrap())));
        assert_eq!(Expiry::Hours4.ends(now), Some(ms(now) + 4 * 3_600_000));
        assert_eq!(Expiry::Hour1.ends(now), Some(ms(now) + 3_600_000));
        assert_eq!(Expiry::Min30.ends(now), Some(ms(now) + 1_800_000));
        assert_eq!(Expiry::Never.ends(now), None);
    }

    #[test]
    fn a_timed_status_writes_its_status_and_end() {
        assert_eq!(timed_values(UserStatus::Dnd, Some(7)), [(vec![1], SettingValue::Str("dnd".into())), (vec![4], SettingValue::Fixed64(7))]);
        assert_eq!(timed_values(UserStatus::Idle, None)[1].1, SettingValue::Fixed64(0), "no end clears 11.4");
        assert!(timed(UserStatus::Invisible) && !timed(UserStatus::Online));
        assert!(STATUS_FOR.windows(2).all(|w| w[0].1 < w[1].1), "short to long");
    }

    #[test]
    fn a_timed_status_shows_until_it_ends() {
        let mut s = AppState::default();
        assert_eq!(status_ends(&s, 10), None);
        s.account.settings.set_local(11, &timed_values(UserStatus::Dnd, Some(1_800_000_000_000)));
        assert_eq!(status_ends(&s, 10).map(|t| t.timestamp_millis()), Some(1_800_000_000_000));
        assert_eq!(status_ends(&s, 1_800_000_000_000), None, "over");
    }

    #[test]
    fn expiry_keys_round_trip() {
        for e in Expiry::ALL {
            assert_eq!(Expiry::from_key(e.key()), e);
        }
        assert_eq!(Expiry::from_key("bogus"), Expiry::Today);
    }

    #[test]
    fn presets_reject_empty_duplicates_and_a_full_list() {
        let p = |t: &str| StatusPreset { text: Some(t.into()), emoji: None, clear: "today".into() };
        let mut list = Vec::new();
        assert_eq!(add_preset(&mut list, StatusPreset::default()), Err("Add text or an emoji first."));
        assert_eq!(add_preset(&mut list, p("a")), Ok(()));
        assert_eq!(add_preset(&mut list, p("a")), Err("Already a preset"));
        add_preset(&mut list, p("b")).unwrap();
        assert_eq!(list[0].text.as_deref(), Some("b"), "newest first");
        for i in 0..6 {
            add_preset(&mut list, p(&format!("x{i}"))).unwrap();
        }
        assert_eq!(list.len(), MAX_STATUS_PRESETS);
        assert_eq!(add_preset(&mut list, p("full")), Err("You have 8 presets. Remove one first."));
    }

    #[test]
    fn a_preset_sets_its_expiry_from_now() {
        let now = Utc.with_ymd_and_hms(2026, 11, 12, 21, 30, 0).unwrap();
        let ms = now.timestamp_millis() as u64;
        let expiry = |clear: &str| match preset_command(&StatusPreset { text: Some("x".into()), emoji: None, clear: clear.into() }, now) {
            AccountCommand::SetCustomStatus { expires_at_ms, .. } => expires_at_ms,
            _ => panic!("not a custom status write"),
        };
        assert_eq!(expiry("1h"), Some(ms + 3_600_000));
        assert_eq!(expiry("never"), None);
        assert_eq!(expiry("today"), Some(Utc.with_ymd_and_hms(2026, 11, 13, 0, 0, 0).unwrap().timestamp_millis() as u64));
    }

    #[test]
    fn expired_custom_status_is_hidden() {
        let mut s = AppState::default();
        s.chat.my_custom_status = Some(CustomStatus { text: Some("live".into()), emoji: None });
        assert_eq!(current(&s, 10).0.and_then(|c| c.text.as_deref()), Some("live"), "before READY: the effective one");
        s.account.settings.loaded = true;
        s.account.settings.status.custom_status = Some(CustomStatus { text: Some("saved".into()), emoji: None });
        s.account.settings.status.custom_status_expires_at_ms = Some(100);
        assert_eq!(current(&s, 99), (s.account.settings.status.custom_status.as_ref(), Some(100)));
        assert_eq!(current(&s, 100), (None, None));
    }

    #[test]
    fn a_timed_status_is_ended_once_after_the_grace() {
        assert_eq!(timed_step(None, 1_000, 0), Timed::Nothing);
        assert_eq!(timed_step(Some(10_000), 4_000, 0), Timed::Wait(21_000), "waits for the end plus the grace");
        assert_eq!(timed_step(Some(10_000), 24_999, 0), Timed::Wait(1));
        assert_eq!(timed_step(Some(10_000), 25_000, 0), Timed::End);
        assert_eq!(timed_step(Some(10_000), 99_000, 10_000), Timed::Nothing, "already acted on: no second write");
        assert_eq!(timed_step(Some(70_000), 99_000, 10_000), Timed::End, "a newer timed status is ended too");
    }

    #[test]
    fn a_status_whose_time_is_up_goes_back_to_online_once() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = CommandSender(tx);
        let mut s = AppState::default();
        s.conn = crate::backend::ConnState::Connected;
        s.account.settings.loaded = true;
        // Do not disturb that ended long ago (the end is a time in the past, unlike the 1_800_000_000_000 above).
        s.account.settings.set_local(11, &timed_values(UserStatus::Dnd, Some(1_700_000_000_000)));
        s.account.settings.status.status = Some(UserStatus::Dnd);
        let ctx = egui::Context::default();
        end_timed(&ctx, &mut s, &cmd);
        assert!(matches!(rx.try_recv(), Ok(Command::Chat(ChatCommand::SetStatus { status: UserStatus::Online, afk: false }))));
        assert!(matches!(rx.try_recv(), Ok(Command::Account(AccountCommand::SetSetting { top: 11, .. }))));
        assert_eq!(s.account.settings.status_expires_at_ms(), None, "shown as ended at once");
        end_timed(&ctx, &mut s, &cmd);
        assert!(rx.try_recv().is_err(), "once");
        // Already Online with an old end left in 11.4: forgotten, nothing sent.
        s.account.settings.status.status = Some(UserStatus::Online);
        s.account.settings.set_local(11, &timed_values(UserStatus::Online, Some(1_700_000_000_001)));
        end_timed(&ctx, &mut s, &cmd);
        assert!(rx.try_recv().is_err(), "nothing to end");
        assert_eq!(s.account.settings.status_expires_at_ms(), None);
    }
}
