//! The lists a select menu offers (an app's message menus and the pickers of its popup forms):
//! the members, roles and channels of the chat in front of the user, the rows they are shown in
//! and the one-or-many choosing rule. A move out of `ui/messages/components.rs`; the lists take
//! the server and the channel instead of the message list's context.

use super::icons::{self, Icon};
use super::images;
use super::messages::{channel_prefix, emoji_texture, paint_checkbox, Pal};
use crate::model::{channel_type, Id};
use egui::{pos2, vec2, Color32, CursorIcon, FontId, Image, Rect, Sense, Vec2};
use std::collections::HashSet;

/// Widest a menu grows.
pub(crate) const MENU_W: f32 = 420.0;
/// Entries listed at once (a big server has thousands; narrow them with the search).
pub(crate) const LISTED: usize = 200;
/// A list longer than this gets a search box.
pub(crate) const SEARCHABLE: usize = 8;

/// One entry of a menu.
pub(crate) struct Opt {
    pub value: String,
    pub label: String,
    pub desc: Option<String>,
    /// A custom emoji of the option, painted in front of the label.
    pub emoji: Option<Id>,
}

pub(crate) fn opt(value: impl ToString, label: impl Into<String>) -> Opt {
    Opt { value: value.to_string(), label: label.into(), desc: None, emoji: None }
}

/// Members the client knows of in this chat: the loaded member list, or the people of a DM.
pub(crate) fn member_opts(state: &crate::state::AppState, guild: Option<Id>, ch: Id) -> Vec<Opt> {
    use crate::model::MemberListItem;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut add = |id: Id, name: &str| {
        if seen.insert(id) {
            out.push(opt(id.0, name));
        }
    };
    match guild {
        Some(g) => {
            for it in state.member_lists.get(&g).map_or(&[][..], |l| &l.items[..]) {
                if let MemberListItem::Member { member, .. } = it
                    && let Some(u) = &member.user
                {
                    add(u.id, member.nick.as_deref().unwrap_or_else(|| u.display_name()));
                }
            }
        }
        None => {
            for id in state.channels.get(&ch).map_or(&[][..], |c| &c.recipient_ids[..]) {
                if let Some(u) = state.users.get(id) {
                    add(u.id, u.display_name());
                }
            }
        }
    }
    // Who wrote here, and whom a name search found.
    for m in state.messages.get(&ch).map_or(&[][..], |l| &l.msgs[..]) {
        add(m.author.id, m.member.as_ref().and_then(|m| m.nick.as_deref()).unwrap_or_else(|| m.author.display_name()));
    }
    for m in state.chat.member_search.iter().filter(|s| Some(s.guild_id) == guild).flat_map(|s| &s.members) {
        if let Some(u) = &m.user {
            add(u.id, m.nick.as_deref().unwrap_or_else(|| u.display_name()));
        }
    }
    if let Some(me) = &state.me {
        add(me.id, me.display_name());
    }
    out
}

pub(crate) fn role_opts(state: &crate::state::AppState, guild: Option<Id>) -> Vec<Opt> {
    let Some(g) = guild.and_then(|g| state.guild(g)) else { return Vec::new() };
    let mut roles: Vec<_> = g.roles.iter().filter(|r| r.id != g.id).collect();
    roles.sort_by_key(|r| std::cmp::Reverse(r.position));
    roles.into_iter().map(|r| opt(r.id.0, r.name.clone())).collect()
}

pub(crate) fn channel_opts(state: &crate::state::AppState, guild: Option<Id>, kinds: &[u8]) -> Vec<Opt> {
    use crate::state::SidebarItem;
    let Some(g) = guild else { return Vec::new() };
    let wanted = |k: u8| kinds.is_empty() || kinds.contains(&k);
    // The sidebar's own order and its View Channel filter.
    state
        .sidebar_channels(g)
        .into_iter()
        .filter_map(|it| match it {
            SidebarItem::Category { id, name } => wanted(channel_type::GUILD_CATEGORY).then(|| opt(id.0, name)),
            SidebarItem::Channel { id } => {
                let c = state.channels.get(&id).filter(|c| wanted(c.kind))?;
                let prefix = if matches!(c.kind, channel_type::GUILD_VOICE | channel_type::GUILD_STAGE_VOICE) { "" } else { channel_prefix(c.kind) };
                Some(opt(id.0, format!("{prefix}{}", state.channel_name(id))))
            }
        })
        .collect()
}

/// `chosen` with `value` flipped: a menu that takes one value replaces it, one that takes
/// several adds up to `max` and removes freely.
pub(crate) fn toggled(chosen: &[String], value: &str, max: usize) -> Vec<String> {
    if max == 1 {
        return vec![value.to_owned()];
    }
    if chosen.iter().any(|c| c == value) {
        return chosen.iter().filter(|c| *c != value).cloned().collect();
    }
    let mut v = chosen.to_vec();
    if v.len() < max {
        v.push(value.to_owned());
    }
    v
}


/// One row of an open menu: 32 px (44 with a description), a check box for menus that take
/// several values, a check mark at the right for the chosen one of the others.
pub(crate) fn option_row(ui: &mut egui::Ui, images: &mut images::ImageCache, pal: &Pal, o: &Opt, on: bool, multi: bool, room: bool) -> egui::Response {
    let h = if o.desc.is_some() { 44.0 } else { 32.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), h), Sense::click());
    let resp = resp.on_hover_cursor(if room || on { CursorIcon::PointingHand } else { CursorIcon::NotAllowed });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &o.label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(rect, pal.radius, pal.tk.hover);
    } else if on && !multi {
        p.rect_filled(rect, pal.radius, pal.tk.selected);
    }
    let mut x = rect.left() + 8.0;
    if multi {
        paint_checkbox(p, &pal.tk, Rect::from_min_size(pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)), on, 4.0);
        x += 24.0;
    }
    let color = if room || on { pal.text } else { pal.muted };
    if let Some(id) = o.emoji {
        if let Some(tex) = emoji_texture(ui, images, id, None) {
            let at = Rect::from_center_size(pos2(x + 9.0, rect.center().y), Vec2::splat(18.0));
            Image::from_texture(tex).tint(if room || on { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.5) }).paint_at(ui, at);
        }
        x += 26.0;
    }
    let width = rect.right() - x - 28.0;
    let g = p.layout(o.label.clone(), FontId::proportional(pal.ui()), color, width);
    let top = match &o.desc {
        Some(_) => rect.top() + 4.0,
        None => rect.center().y - g.size().y / 2.0,
    };
    let below = top + g.size().y;
    p.galley(pos2(x, top), g, color);
    if let Some(d) = &o.desc {
        let g = p.layout(d.clone(), FontId::proportional(pal.meta()), pal.muted, width);
        p.galley(pos2(x, below), g, pal.muted);
    }
    if on && !multi {
        icons::paint(p, Icon::Check, Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(16.0)), pal.text, Color32::TRANSPARENT);
    }
    resp
}

