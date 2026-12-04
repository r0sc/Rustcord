//! One block of the Unreads page: the channel's header, its newest unread messages drawn compact,
//! the "more" link and the footer buttons. It only reads state; the page acts on what it returns.

use super::{Slice, slice};
use crate::model::{Id, Message};
use crate::ui::icons::{self, Icon};
use crate::ui::messages::{Btn, Pal, button, is_group_start};
use crate::ui::markdown::{self, MdOpts};
use crate::ui::{UiCx, bold, format_timestamp, images, one_line, pickers, sidebar};
use egui::{Align, FontId, Frame, Label, Layout, Margin, RichText, Sense, Vec2, vec2};

/// What a click in a block asks for.
pub(super) enum Act {
    None,
    /// "Mark as read".
    Read,
    /// "Open".
    Open,
    /// A "more" link: the channel at this message.
    Jump(Id),
    /// "Retry" after a failed fetch.
    Retry,
}

/// The block of `ch`, its messages those after `read`. Returns the click and the block's height.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, read: Id) -> (Act, f32) {
    let mut act = Act::None;
    let frame = Frame::new().fill(pal.surface).corner_radius(pal.card_radius()).stroke(egui::Stroke::new(1.0, pal.tk.rule)).inner_margin(Margin { left: 14, right: 14, top: 12, bottom: 12 });
    let out = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        let guild = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
        let place = place(cx, ch);
        header(ui, cx, pal, ch, &place);
        let cm = cx.state.messages.get(&ch);
        let online = cx.state.conn == crate::backend::ConnState::Connected;
        let (error, loaded, loading) = (cm.and_then(|c| c.error.clone()), cm.is_some_and(|c| c.loaded), cm.is_some_and(|c| c.loading));
        let (msgs, before) = cm.map_or((&[][..], false), |c| (c.msgs.as_slice(), c.has_more_before));
        let s = slice(msgs, before, read);
        if let Some(first) = more_link(ui, pal, &s, &place) {
            act = Act::Jump(first);
        }
        // Cloned: drawing a message needs `cx` mutably (images, markdown), and `s` borrows state.
        let shown = s.shown.to_vec();
        ui.scope(|ui| {
            // No interact-size floor: each row is as tall as its text, like the chat's.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.spacing_mut().item_spacing.y = 4.0;
            let mut prev = None;
            for m in &shown {
                // Grouped like the chat: a run by one author shows the name once.
                let start = is_group_start(prev, m, false);
                if start && prev.is_some() {
                    ui.add_space(6.0);
                }
                message(ui, cx, pal, m, guild, start);
                prev = Some(m);
            }
        });
        if shown.is_empty() {
            let (text, retry) = match error {
                Some(e) => (format!("Could not load the messages: {e}"), true),
                None if loading || (online && !loaded) => ("Loading\u{2026}".to_owned(), false),
                None => ("Open the channel to read them.".to_owned(), false),
            };
            ui.label(RichText::new(text).font(FontId::proportional(pal.meta())).color(if retry { pal.danger } else { pal.muted }));
            if retry && button(ui, pal, Btn::Secondary, "Retry", true).clicked() {
                act = Act::Retry;
            }
        }
        ui.add_space(2.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if button(ui, pal, Btn::Secondary, "Open", true).clicked() {
                act = Act::Open;
            }
            if button(ui, pal, Btn::Secondary, "Mark as read", true).clicked() {
                act = Act::Read;
            }
        });
    });
    (act, out.response.rect.height())
}

/// "#channel" or the DM's name.
fn place(cx: &UiCx<'_>, ch: Id) -> String {
    let dm = cx.state.channels.get(&ch).is_some_and(|c| c.is_dm_like());
    format!("{}{}", if dm { "" } else { "#" }, cx.state.channel_name(ch))
}

/// The server icon (20 px) and "Server › #channel", or the DM's avatar and name.
fn header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, place: &str) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let icon = egui::Rect::from_min_size(row.min, Vec2::splat(20.0));
    let guild = cx.state.channels.get(&ch).and_then(|c| c.guild_id).and_then(|g| cx.state.guild(g).map(|g| (g.id, g.name.clone())));
    let title = match &guild {
        Some((gid, name)) => {
            pickers::guild_icon(ui, cx, *gid, name, icon);
            format!("{name} \u{203A} {place}")
        }
        None => {
            sidebar::dm_avatar_at(ui, cx, ch, icon);
            cx.state.channel_name(ch)
        }
    };
    let g = one_line(ui, title, bold(pal.body()), pal.text, row.width() - 30.0);
    ui.painter().galley(egui::pos2(icon.right() + 10.0, row.center().y - g.size().y / 2.0), g, pal.text);
}

/// "12 more in #channel": opens the channel at the first unread message loaded. Its click, if any.
fn more_link(ui: &mut egui::Ui, pal: &Pal, s: &Slice<'_>, place: &str) -> Option<Id> {
    let first = s.first.filter(|_| s.more > 0 || s.partial)?;
    let plus = if s.partial { "+" } else { "" };
    let text = if s.more > 0 { format!("{}{plus} more in {place}", s.more) } else { format!("Earlier messages in {place}") };
    let resp = ui.add(Label::new(RichText::new(text).font(FontId::new(pal.meta(), crate::theme::semibold_family())).color(pal.link)).sense(Sense::click()));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked().then_some(first)
}

/// One message, compact: avatar 24 px, name and time (on a group's first message only), the
/// markdown text, attachments as file names.
fn message(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, m: &Message, guild: Option<Id>, start: bool) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (av, _) = ui.allocate_exact_size(vec2(24.0, if start { 24.0 } else { 0.0 }), Sense::hover());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if start {
                let name = cx.state.member_display_name(guild, &m.author, m.member.as_ref());
                let url = images::user_avatar_url(guild, &m.author, m.member.as_ref(), 48, false);
                sidebar::user_avatar_at(ui, cx.images, &url, av, false, 1.0, (m.author.id, &name));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(name).font(bold(pal.body())).color(pal.text)).truncate());
                    ui.label(RichText::new(format_timestamp(&m.timestamp)).font(FontId::proportional(pal.meta())).color(pal.muted));
                });
            }
            let opts = MdOpts { guild_id: guild, mentions: &m.mentions, id_salt: m.id, color: None, highlight: &[], bg: Some(pal.surface) };
            markdown::render(ui, cx, &m.content, &opts);
            for a in &m.attachments {
                attachment(ui, pal, &a.filename);
            }
        });
    });
}

fn attachment(ui: &mut egui::Ui, pal: &Pal, filename: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        icons::paint(ui.painter(), Icon::Attach, r, pal.muted, pal.surface);
        ui.add(Label::new(RichText::new(filename).font(FontId::proportional(pal.meta())).color(pal.muted)).truncate());
    });
}
