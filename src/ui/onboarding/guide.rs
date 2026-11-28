//! The Server guide: the welcome sign, the new member to-dos and the resource channels of a
//! community, in a dialog opened from its entry above the channel list. One request on that
//! click (`CommunityCommand::Guide`); a click on a row opens its channel. Which to-dos I did is
//! not shown (the route is unknown). Test hook: `RUSTCORD_NAV_DEMO=server-guide`.

use super::{Pal, UiCx, keep_known, known_hidden, lock, paint_emoji};
use crate::api::community::{Guide, GuideItem, WelcomeMessage};
use crate::backend::{Command, CommunityCommand, Fetch, GuideSlot};
use crate::model::Id;
use crate::ui::icons::{self, Icon};
use crate::ui::messages::{Btn, button, focus_ring};
use crate::ui::semibold;
use egui::{FontId, Rect, Role, Sense, Vec2, WidgetInfo, pos2, vec2};

#[derive(Clone, Default)]
struct Dialog {
    guild_id: Id,
    slot: GuideSlot,
    /// The answer: None while loading, Some(None) for a server without a guide.
    guide: Option<Option<Guide>>,
    error: Option<String>,
}

fn dialog_id() -> egui::Id {
    egui::Id::unique("rc_guide_dialog")
}

fn known_id() -> egui::Id {
    egui::Id::unique("rc_guide_known")
}

/// Does the Server guide entry show: a community whose guide is not known to be empty.
pub fn entry_shown(ctx: &egui::Context, cx: &UiCx<'_>, guild_id: Id) -> bool {
    super::is_community(cx, guild_id) && !known_hidden(ctx, known_id(), guild_id)
}

/// Opens the guide and asks for it (one request).
pub fn open_guide(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    let slot = GuideSlot::default();
    cx.cmd.send(Command::Community(CommunityCommand::Guide { guild_id, slot: slot.clone() }));
    ctx.data_mut(|m| m.insert_temp(dialog_id(), Dialog { guild_id, slot, ..Default::default() }));
}

pub fn show_guide(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    demo(ctx, cx);
    let Some(mut d) = ctx.data_mut(|m| m.remove_temp::<Dialog>(dialog_id())) else { return };
    if cx.state.selected_guild != Some(d.guild_id) {
        return;
    }
    match std::mem::take(&mut *lock(&d.slot)) {
        Fetch::Ready(g) => {
            keep_known(ctx, known_id(), d.guild_id, g.is_some());
            d.guide = Some(g);
        }
        Fetch::Failed(e) => d.error = Some(e),
        Fetch::Loading => {}
    }
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let mut again = false;
    let mut go = None;
    let resp = crate::ui::dialog(ctx, &theme, "rc_guide", 520.0, "Server guide", |ui| {
        if let Some(e) = &d.error {
            crate::ui::server_menu::error_text(ui, &theme, e);
            again = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
            return;
        }
        match &d.guide {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Loading").color(pal.muted));
                });
            }
            Some(None) => {
                ui.add_space(8.0);
                ui.add(egui::Label::new(egui::RichText::new("No guide yet").font(semibold(pal.heading())).color(pal.text)).selectable(false));
                crate::ui::dialog_text(ui, &theme, "This server has not set up a guide for new members.");
            }
            Some(Some(g)) => go = body(ui, cx, &pal, d.guild_id, g),
        }
    });
    if again {
        open_guide(ctx, cx, d.guild_id);
        return;
    }
    if let Some(ch) = go {
        crate::ui::sidebar::open_channel(cx, ch);
        return;
    }
    if !resp.should_close() {
        ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
    }
}

/// The welcome sign and the two lists; the channel of a clicked row.
fn body(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, guild_id: Id, g: &Guide) -> Option<Id> {
    let name = cx.state.guild(guild_id).map(|x| x.name.clone()).unwrap_or_default();
    if let Some(text) = g.welcome() {
        let from: Vec<String> = g.welcome_message.iter().flat_map(|w| &w.author_ids).filter_map(|id| cx.state.users.get(id)).map(|u| cx.state.member_display_name(Some(guild_id), u, None)).collect();
        egui::Frame::new().fill(pal.tk.selected).corner_radius(pal.card_radius()).inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(format!("Welcome to {name}")).font(semibold(pal.heading())).color(pal.text)).selectable(false));
            ui.add_space(2.0);
            ui.add(egui::Label::new(egui::RichText::new(text).size(pal.ui()).color(pal.text)).wrap().selectable(true));
            if !from.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(egui::RichText::new(format!("From {}", from.join(", "))).size(pal.meta()).color(pal.muted)).wrap().selectable(false));
            }
        });
    }
    let mut go = None;
    for (heading, items) in [("Get started", g.actions().collect::<Vec<_>>()), ("Good to know", g.resources().collect::<Vec<_>>())] {
        if items.is_empty() {
            continue;
        }
        ui.add_space(10.0);
        ui.add(egui::Label::new(egui::RichText::new(heading).font(semibold(pal.heading())).color(pal.text)).selectable(false));
        for item in items {
            if item_row(ui, cx, pal, item) {
                go = Some(item.channel_id);
            }
        }
    }
    go
}

/// One to-do or resource: emoji, title, line, and a chevron when its channel opens.
fn item_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, item: &GuideItem) -> bool {
    let can = cx.state.channels.contains_key(&item.channel_id) && cx.state.can_view(item.channel_id);
    let has_emoji = item.emoji_id.is_some() || item.emoji_name.as_deref().is_some_and(|n| !n.is_empty());
    let left = 14.0 + if has_emoji { 36.0 } else { 0.0 };
    let width = ui.available_width();
    let wrap = (width - left - 40.0).max(40.0);
    let color = if can { pal.text } else { pal.muted };
    let title = ui.painter().layout(item.title.clone(), semibold(pal.ui()), color, wrap);
    let desc = item.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(|d| ui.painter().layout(d.to_owned(), FontId::proportional(pal.meta()), pal.muted, wrap));
    let h = (title.size().y + desc.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 20.0).max(44.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), if can { Sense::click() } else { Sense::hover() });
    let radius = f32::from(pal.radius);
    if can && resp.hovered() {
        ui.painter().rect_filled(rect, radius, pal.tk.hover);
    }
    if has_emoji {
        paint_emoji(ui, cx.images, (item.emoji_id, item.emoji_name.as_deref()), pos2(rect.left() + 14.0 + 12.0, rect.center().y), pal);
    }
    let text_h = title.size().y + desc.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let top = rect.center().y - text_h / 2.0;
    let below = title.size().y + 2.0;
    ui.painter().galley(pos2(rect.left() + left, top), title, color);
    if let Some(g) = desc {
        ui.painter().galley(pos2(rect.left() + left, top + below), g, pal.muted);
    }
    if can {
        icons::paint(ui.painter(), Icon::ChevronRight, Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(16.0)), pal.muted, pal.tk.raised);
    }
    if resp.has_focus() {
        focus_ring(ui, pal, rect, radius);
    }
    let label = item.title.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, can, &label));
    let resp = if can { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_text("You can't see this channel.") };
    can && resp.clicked()
}

/// Fixture guide for the offline hook (nothing is sent).
fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !crate::ui::sidebar::nav_demo("server-guide") {
        return;
    }
    let Some(guild_id) = cx.state.selected_guild else { return };
    ONCE.call_once(|| {
        let channels: Vec<Id> = cx.state.channels.values().filter(|c| c.guild_id == Some(guild_id) && c.is_text_chat()).map(|c| c.id).collect();
        let at = |i: usize| channels.get(i).copied().unwrap_or_default();
        let item = |i: usize, title: &str, desc: Option<&str>, emoji: &str, kind: Option<u8>| GuideItem {
            channel_id: at(i),
            title: title.to_owned(),
            description: desc.map(str::to_owned),
            emoji_name: Some(emoji.to_owned()),
            action_type: kind,
            ..Default::default()
        };
        let welcome = WelcomeMessage { author_ids: Vec::new(), message: Some("A small place to build things in Rust. Start with the to-dos below, then look around.".into()) };
        let guide = Guide {
            guild_id,
            welcome_message: Some(welcome),
            new_member_actions: vec![item(0, "Say hello", Some("Tell us what you are building."), "👋", Some(1)), item(1, "Read the help channel", None, "📖", Some(0))],
            resource_channels: vec![
                item(2, "Showcase", Some("Projects from the community."), "🛠", None),
                GuideItem { channel_id: Id(7), title: "A channel you can't see".into(), ..Default::default() },
            ],
        };
        keep_known(ctx, known_id(), guild_id, true);
        if let Some(g) = cx.state.guilds.iter_mut().find(|g| g.id == guild_id) {
            g.rules_channel_id = g.rules_channel_id.or(channels.first().copied());
        }
        let d = Dialog { guild_id, slot: GuideSlot::default(), guide: Some(Some(guide)), error: None };
        ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_hides_once_the_guide_is_known_to_be_empty() {
        let ctx = egui::Context::default();
        assert!(!known_hidden(&ctx, known_id(), Id(1)));
        keep_known(&ctx, known_id(), Id(1), true);
        assert!(!known_hidden(&ctx, known_id(), Id(1)));
        keep_known(&ctx, known_id(), Id(1), false);
        assert!(known_hidden(&ctx, known_id(), Id(1)));
        assert!(!known_hidden(&ctx, known_id(), Id(2)), "per server");
    }
}
