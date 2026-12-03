//! Back and Forward: a browser-style history of the places I opened (a server's or direct
//! message's chat, the Friends page, a settings page), the last 50, in memory for this run.
//! Alt+Left / Alt+Right (rebindable on Keybinds), mouse buttons 4 and 5 (egui's Extra1 / Extra2,
//! no OS hook) and the two arrows at the left of the title bar. Going back does what opening that
//! place by hand does and sends nothing more. A place that is gone (a left server, a channel I
//! can no longer see) is dropped from the list on the way.
//! OWNERSHIP: navigation (docs/ARCHITECTURE.md).

use super::icons::Icon;
use super::messages::{self, Pal};
use super::user_settings::{Bind, Page, priority_key, recording_shortcut, shortcut};
use super::{Screen, UiCx, sidebar};
use crate::model::Id;
use crate::state::AppState;
use egui::{Rect, pos2, vec2};

/// Places kept; the oldest one goes first.
const CAP: usize = 50;

/// Where I was: a chat (or the Friends page, no channel) or a settings page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Chat { guild: Option<Id>, channel: Option<Id> },
    Settings(Page),
}

#[derive(Clone, Default, PartialEq, Debug)]
struct History {
    stack: Vec<Place>,
    /// The entry that is open now.
    at: usize,
}

impl History {
    /// The place I am at now: nothing happens when it is the open entry, else it becomes the
    /// newest one and the entries after the open one (what Forward led to) are gone.
    fn visit(&mut self, p: Place) {
        if self.stack.get(self.at) == Some(&p) {
            return;
        }
        self.stack.truncate(self.at + 1);
        self.stack.push(p);
        if self.stack.len() > CAP {
            self.stack.remove(0);
        }
        self.at = self.stack.len() - 1;
    }

    fn can_back(&self) -> bool {
        self.at > 0
    }

    fn can_forward(&self) -> bool {
        self.at + 1 < self.stack.len()
    }

    /// The next place back or forward that `ok` accepts, which becomes the open entry; entries
    /// it rejects are dropped. None when there is none.
    fn step(&mut self, back: bool, ok: impl Fn(Place) -> bool) -> Option<Place> {
        loop {
            let i = if back { self.at.checked_sub(1)? } else { Some(self.at + 1).filter(|i| *i < self.stack.len())? };
            let p = self.stack[i];
            if ok(p) {
                self.at = i;
                return Some(p);
            }
            self.stack.remove(i);
            if back {
                self.at -= 1;
            }
        }
    }
}

fn store_id() -> egui::Id {
    egui::Id::unique("rc_nav_history")
}

fn load(ctx: &egui::Context) -> History {
    ctx.data(|d| d.get_temp::<History>(store_id())).unwrap_or_default()
}

/// Where the user is right now.
fn here(cx: &UiCx<'_>) -> Place {
    if cx.view.settings_open { Place::Settings(cx.view.settings_page) } else { Place::Chat { guild: cx.state.selected_guild, channel: cx.state.selected_channel } }
}

/// The place can still be opened.
fn exists(s: &AppState, p: Place) -> bool {
    match p {
        Place::Settings(_) => true,
        Place::Chat { guild, channel } => guild.is_none_or(|g| s.guild(g).is_some_and(|g| !g.unavailable)) && channel.is_none_or(|c| s.channels.contains_key(&c) && s.can_view(c)),
    }
}

/// Opens `p` the way the user does: the server's or the DM list's button, then the channel row.
fn open(ctx: &egui::Context, cx: &mut UiCx<'_>, p: Place) {
    match p {
        Place::Settings(page) => (cx.view.settings_open, cx.view.settings_page) = (true, page),
        Place::Chat { guild, channel } => {
            cx.view.settings_open = false;
            if guild != cx.state.selected_guild || channel.is_none() {
                match (guild, channel) {
                    (None, None) => super::friends::open(cx.state),
                    _ => cx.state.select_guild(guild),
                }
            }
            if let Some(c) = channel {
                if cx.state.selected_channel != Some(c) {
                    cx.state.select_channel(c);
                }
                sidebar::reveal(ctx, c);
            }
        }
    }
}

/// Back (`back`) or Forward. True when it went somewhere.
fn go(ctx: &egui::Context, cx: &mut UiCx<'_>, back: bool) -> bool {
    let mut h = load(ctx);
    let before = h.clone();
    let Some(p) = h.step(back, |p| exists(cx.state, p)) else {
        if h != before {
            ctx.data_mut(|d| d.insert_temp(store_id(), h));
        }
        return false;
    };
    open(ctx, cx, p);
    // What opening reached (the DM list reopens its last chat): the entry is that place, so the
    // next pass sees nothing new.
    let reached = here(cx);
    h.stack[h.at] = reached;
    ctx.data_mut(|d| d.insert_temp(store_id(), h));
    true
}

/// Called every pass before the shortcuts: records the place the user is at, then Back and Forward
/// by key and by mouse buttons 4 and 5.
pub(super) fn frame(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if cx.view.screen != Screen::Main || crate::lock::locked() || !cx.state.has_data {
        return;
    }
    let here = here(cx);
    let mut h = load(ctx);
    let before = h.clone();
    h.visit(here);
    if h != before {
        ctx.data_mut(|d| d.insert_temp(store_id(), h));
    }
    if blocked(ctx, cx) {
        return;
    }
    let mouse = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
    // The push-to-talk recorder takes these buttons as the key.
    let recording = cx.view.settings_open && cx.view.settings_page == Page::VoiceVideo;
    // macOS: Option+Left / Right move the caret a word in a text field; Back and Forward leave it alone there.
    let typing = cfg!(target_os = "macos") && ctx.memory(|m| m.focused()).is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some());
    let pressed = |b| shortcut(cx.settings, b).is_some_and(|k| !text_owns(&k, typing) && keys::press(ctx, &k));
    let (m4, m5) = mouse_free(cx.settings);
    let (back, forward) = (pressed(Bind::Back) || (mouse.0 && !recording && m4), pressed(Bind::Forward) || (mouse.1 && !recording && m5));
    if back {
        go(ctx, cx, true);
    } else if forward {
        go(ctx, cx, false);
    }
    keys::run(ctx, cx);
}

/// Mouse 4 (VK 0x05) and 5 (0x06) stay with push to talk while either key uses them.
fn mouse_free(s: &crate::config::Settings) -> (bool, bool) {
    let ptt = [s.push_to_talk_key, priority_key(s)];
    (!ptt.contains(&0x05), !ptt.contains(&0x06))
}

/// A dialog, a menu or a text edit of a row owns the keys; so does a shortcut being recorded.
fn blocked(ctx: &egui::Context, cx: &UiCx<'_>) -> bool {
    cx.view.dialog_open() || cx.view.editing.is_some() || messages::overlay_open(ctx, cx) || cx.view.server_settings.is_some() || recording_shortcut(ctx)
}

/// The arrows at the left of the title bar (after the traffic lights on macOS).
pub(super) fn buttons(ui: &mut egui::Ui, cx: &mut UiCx<'_>, row: Rect) {
    let ctx = ui.ctx().clone();
    let pal = Pal::new(cx.theme);
    let h = load(&ctx);
    // Under Server settings the layer owns the page, like the keys.
    let open = cx.view.server_settings.is_none();
    // From the window's left edge, like Discord's: `row` leaves room for the window buttons on both sides.
    let x = ctx.content_rect().left() + if cfg!(target_os = "macos") { 80.0 } else { 8.0 };
    for (i, (back, icon, name, can)) in [(true, Icon::ArrowLeft, "Back", h.can_back() && open), (false, Icon::ArrowRight, "Forward", h.can_forward() && open)].into_iter().enumerate() {
        let slot = Rect::from_min_size(pos2(x + 32.0 * i as f32, row.center().y - 14.0), vec2(28.0, 28.0));
        let tip = match shortcut(cx.settings, if back { Bind::Back } else { Bind::Forward }) {
            Some(k) => format!("{name} ({})", ctx.format_shortcut(&k)),
            None => name.to_owned(),
        };
        let clicked = ui
            .scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| {
                ui.add_enabled_ui(can, |ui| messages::vector_button(ui, &pal, icon, &tip, 28.0, false, pal.text)).inner.on_disabled_hover_text(&tip).clicked()
            })
            .inner;
        if clicked {
            go(&ctx, cx, back);
        }
    }
}

mod keys;

/// Option (Alt) with Left or Right alone is a word move while a text field has the keyboard.
fn text_owns(k: &egui::KeyboardShortcut, typing: bool) -> bool {
    typing && k.modifiers == egui::Modifiers::ALT && matches!(k.logical_key, egui::Key::ArrowLeft | egui::Key::ArrowRight)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(c: u64) -> Place {
        Place::Chat { guild: Some(Id(1)), channel: Some(Id(c)) }
    }

    #[test]
    fn visiting_adds_places_and_a_new_place_cuts_off_what_forward_led_to() {
        let mut h = History::default();
        for c in [1, 2, 3] {
            h.visit(chat(c));
        }
        h.visit(chat(3));
        assert_eq!((h.stack.len(), h.at), (3, 2), "the same place twice is one entry");
        assert!(h.can_back() && !h.can_forward());
        assert_eq!(h.step(true, |_| true), Some(chat(2)));
        assert_eq!(h.step(true, |_| true), Some(chat(1)));
        assert_eq!(h.step(true, |_| true), None);
        assert_eq!(h.step(false, |_| true), Some(chat(2)));
        h.visit(chat(9));
        assert_eq!(h.stack, [chat(1), chat(2), chat(9)]);
        assert_eq!(h.step(false, |_| true), None, "forward is gone");
    }

    #[test]
    fn mouse_side_buttons_stay_with_push_to_talk() {
        let mut s = crate::config::Settings::default();
        assert_eq!(mouse_free(&s), (true, true));
        s.push_to_talk_key = 0x05;
        assert_eq!(mouse_free(&s), (false, true));
        s.push_to_talk_key = 0;
        s.keybinds.insert("priority_ptt".into(), "6".into());
        assert_eq!(mouse_free(&s), (true, false));
    }

    #[test]
    fn the_history_keeps_the_last_fifty_places() {
        let mut h = History::default();
        for c in 0..80 {
            h.visit(chat(c));
        }
        assert_eq!((h.stack.len(), h.at), (CAP, CAP - 1));
        assert_eq!(h.stack[0], chat(30));
    }

    #[test]
    fn places_that_are_gone_are_skipped_and_dropped() {
        let mut h = History::default();
        for c in [1, 2, 3, 4] {
            h.visit(chat(c));
        }
        // Back from 4 passes the gone 3 and 2 and lands on 1.
        assert_eq!(h.step(true, |p| p == chat(1) || p == chat(4)), Some(chat(1)));
        assert_eq!(h.stack, [chat(1), chat(4)]);
        assert_eq!(h.at, 0);
        assert_eq!(h.step(false, |p| p == chat(1)), None, "the only entry ahead is gone");
        assert_eq!(h.stack, [chat(1)]);
        // Forward drops the gone ones ahead without moving the open entry.
        let mut f = History::default();
        for c in [1, 2, 3] {
            f.visit(chat(c));
        }
        f.step(true, |_| true);
        f.step(true, |_| true);
        assert_eq!(f.step(false, |p| p == chat(3)), Some(chat(3)));
        assert_eq!(f.stack, [chat(1), chat(3)]);
    }

    #[test]
    fn a_place_exists_while_its_server_and_channel_do() {
        use crate::model::{Channel, Guild};
        let mut s = AppState::default();
        s.me = Some(crate::model::User { id: Id(5), ..Default::default() });
        s.guilds = vec![Guild { id: Id(1), name: "Rust".into(), owner_id: Id(5), ..Default::default() }];
        s.channels.insert(Id(2), Channel { id: Id(2), guild_id: Some(Id(1)), kind: crate::model::channel_type::GUILD_TEXT, ..Default::default() });
        assert!(exists(&s, chat(2)) && exists(&s, Place::Settings(Page::default())));
        assert!(exists(&s, Place::Chat { guild: None, channel: None }), "the Friends page is always there");
        assert!(!exists(&s, chat(7)), "an unknown channel");
        assert!(!exists(&s, Place::Chat { guild: Some(Id(9)), channel: None }), "a server I left");
    }

    #[test]
    fn option_arrows_belong_to_a_text_field_that_has_focus() {
        let left = egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::ArrowLeft);
        assert!(text_owns(&left, true));
        assert!(!text_owns(&left, false), "no text field: Back works");
        assert!(!text_owns(&egui::KeyboardShortcut::new(egui::Modifiers::CTRL, egui::Key::ArrowLeft), true), "other keys are not word moves");
    }

    #[test]
    fn back_and_forward_start_on_alt_left_and_right() {
        let s = crate::config::Settings::default();
        assert_eq!(shortcut(&s, Bind::Back), Some(egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::ArrowLeft)));
        assert_eq!(shortcut(&s, Bind::Forward), Some(egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::ArrowRight)));
    }
}
