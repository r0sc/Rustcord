//! The Welcome screen a new member sees: a dialog over a community they just joined, with the
//! server's description and up to five recommended channels (a click on a row opens it). One
//! request per join at most, made when a server that lists WELCOME_SCREEN_ENABLED appears and opens
//! (`CommunityCommand::WelcomeGet`, the same moment the join questions are asked); nothing is
//! fetched on a timer and nothing is sent about me. It waits while the join questions are on
//! screen and stays away from a screen with nothing on it. Test hook:
//! `RUSTCORD_NAV_DEMO=welcome-screen` (fixture screen in the open server).
//! The join answer carries the screen too (`welcome_screen`, read in api/guild_admin.rs and kept
//! for this dialog by `AccountState::keep_join_screen`, from `AccountEvent::Joined`): the request is only made when the answer had none.

use super::{Pal, UiCx, has_feature, lock, paint_emoji};
use crate::api::community::{WelcomeChannel, WelcomeScreen};
use crate::backend::{Command, CommunityCommand, Fetch, WelcomeSlot};
use crate::model::Id;
use crate::ui::icons::{self, Icon};
use crate::ui::messages::{Btn, button, focus_ring};
use crate::ui::semibold;
use egui::{FontId, Rect, Role, Sense, Vec2, WidgetInfo, pos2, vec2};

/// The server feature that says the screen is on.
const FEATURE: &str = "WELCOME_SCREEN_ENABLED";

#[derive(Clone, Default)]
struct Dialog {
    guild_id: Id,
    slot: WelcomeSlot,
    /// The answer once it came; the dialog is only drawn for a screen worth showing.
    screen: Option<WelcomeScreen>,
}

fn dialog_id() -> egui::Id {
    egui::Id::unique("rc_welcome_dialog")
}

/// A server just joined and open: ask for its welcome screen if it has one on.
pub(super) fn on_join(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    // The Server guide replaces the Welcome screen for new members.
    if has_feature(cx, guild_id, "GUILD_SERVER_GUIDE") {
        return;
    }
    // Always taken, so a screen of a server without the feature does not wait for a later join.
    let kept = cx.state.account.take_join_screen(guild_id);
    if !has_feature(cx, guild_id, FEATURE) {
        return;
    }
    // The join answer's screen, when it came with one: no request.
    if let Some(screen) = kept {
        ctx.data_mut(|m| m.insert_temp(dialog_id(), Dialog { guild_id, slot: WelcomeSlot::default(), screen: Some(screen) }));
        return;
    }
    let slot = WelcomeSlot::default();
    cx.cmd.send(Command::Community(CommunityCommand::WelcomeGet { guild_id, slot: slot.clone() }));
    ctx.data_mut(|m| m.insert_temp(dialog_id(), Dialog { guild_id, slot, screen: None }));
}

/// Draws the dialog once the answer is in and the join questions are away.
pub(super) fn show_welcome(ctx: &egui::Context, cx: &mut UiCx<'_>, questions_open: bool) {
    demo(ctx, cx);
    let Some(mut d) = ctx.data_mut(|m| m.remove_temp::<Dialog>(dialog_id())) else { return };
    if cx.state.selected_guild != Some(d.guild_id) {
        return;
    }
    if d.screen.is_none() {
        let answer = std::mem::take(&mut *lock(&d.slot));
        match answer {
            Fetch::Ready(w) if w.is_useful() => d.screen = Some(w),
            // Nothing to show, or no answer: the join goes on without a pop-up.
            Fetch::Ready(_) | Fetch::Failed(_) => return,
            Fetch::Loading => {
                ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
                return;
            }
        }
    }
    if questions_open {
        ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
        return;
    }
    let Some(screen) = d.screen.clone() else { return };
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let name = cx.state.guild(d.guild_id).map(|g| g.name.clone()).unwrap_or_default();
    let mut go = None;
    let mut done = false;
    let resp = crate::ui::dialog(ctx, &theme, "rc_welcome", 520.0, &format!("Welcome to {name}"), |ui| {
        let text = screen.description.trim();
        if !text.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(text).size(pal.ui()).color(pal.text)).wrap().selectable(true));
        }
        if !screen.channels.is_empty() {
            ui.add_space(10.0);
            ui.add(egui::Label::new(egui::RichText::new("Where to start").font(semibold(pal.heading())).color(pal.text)).selectable(false));
        }
        for c in &screen.channels {
            if channel_row(ui, cx, &pal, c) {
                go = Some(c.channel_id);
            }
        }
        ui.add_space(12.0);
        done = crate::ui::dialog_footer(ui, |ui| button(ui, &pal, Btn::Primary, "Got it", true).clicked());
    });
    if let Some(ch) = go {
        super::open_chat(cx, ch);
        return;
    }
    if !resp.should_close() && !done {
        ctx.data_mut(|m| m.insert_temp(dialog_id(), d));
    }
}

/// One recommended channel: emoji, #name, its line, and a chevron when it opens.
fn channel_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, c: &WelcomeChannel) -> bool {
    let can = cx.state.channels.contains_key(&c.channel_id) && cx.state.can_view(c.channel_id);
    let emoji = (c.emoji_id, c.emoji_name.as_deref());
    let has_emoji = emoji.0.is_some() || emoji.1.is_some();
    let left = 14.0 + if has_emoji { 36.0 } else { 0.0 };
    let width = ui.available_width();
    let wrap = (width - left - 40.0).max(40.0);
    let color = if can { pal.text } else { pal.muted };
    let name = cx.state.channels.get(&c.channel_id).and_then(|ch| ch.name.clone()).map_or_else(|| "A channel".to_owned(), |n| format!("#{n}"));
    let title = ui.painter().layout(name.clone(), semibold(pal.ui()), color, wrap);
    let line = Some(c.description.trim()).filter(|d| !d.is_empty()).map(|d| ui.painter().layout(d.to_owned(), FontId::proportional(pal.meta()), pal.muted, wrap));
    let h = (title.size().y + line.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 20.0).max(44.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), if can { Sense::click() } else { Sense::hover() });
    let radius = f32::from(pal.radius);
    if can && resp.hovered() {
        ui.painter().rect_filled(rect, radius, pal.tk.hover);
    }
    if has_emoji {
        paint_emoji(ui, cx.images, emoji, pos2(rect.left() + 14.0 + 12.0, rect.center().y), pal);
    }
    let text_h = title.size().y + line.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let top = rect.center().y - text_h / 2.0;
    let below = title.size().y + 2.0;
    ui.painter().galley(pos2(rect.left() + left, top), title, color);
    if let Some(g) = line {
        ui.painter().galley(pos2(rect.left() + left, top + below), g, pal.muted);
    }
    if can {
        icons::paint(ui.painter(), Icon::ChevronRight, Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(16.0)), pal.muted, pal.tk.raised);
    }
    if resp.has_focus() {
        focus_ring(ui, pal, rect, radius);
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, can, &name));
    let resp = if can { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_text("You can't see this channel.") };
    can && resp.clicked()
}

/// Fixture screen for the offline hook (nothing is sent).
fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !crate::ui::sidebar::nav_demo("welcome-screen") {
        return;
    }
    let Some(guild_id) = cx.state.selected_guild else { return };
    ONCE.call_once(|| {
        let channels: Vec<Id> = cx.state.channels.values().filter(|c| c.guild_id == Some(guild_id) && c.is_text_chat()).map(|c| c.id).collect();
        let at = |i: usize| channels.get(i).copied().unwrap_or_default();
        let channel = |i: usize, line: &str, emoji: &str| WelcomeChannel { channel_id: at(i), description: line.to_owned(), emoji_id: None, emoji_name: Some(emoji.to_owned()) };
        let screen = WelcomeScreen {
            enabled: Some(true),
            description: "A small place to build things in Rust. Say hello, then look around.".into(),
            channels: vec![channel(0, "Say hello and tell us what you build", "👋"), channel(1, "Ask for a second pair of eyes", "🔍"), channel(2, "Show what you made", "🛠"), WelcomeChannel { channel_id: Id(7), description: "A channel you can't see".into(), ..WelcomeChannel::default() }],
        };
        if let Some(g) = cx.state.guilds.iter_mut().find(|g| g.id == guild_id) {
            g.features.push(FEATURE.into());
        }
        let slot = WelcomeSlot::default();
        *lock(&slot) = Fetch::Ready(screen);
        ctx.data_mut(|m| m.insert_temp(dialog_id(), Dialog { guild_id, slot, screen: None }));
    });
}
