//! What a right-click landed on inside a message row: a picture, a video or a link. The widgets
//! that draw them call `note` with their rect while a right-click happens; the row's click
//! handler asks `at` for the one under the pointer and the message menu puts its items on top.

use crate::ui::viewer::MediaItem;
use egui::Rect;

#[derive(Clone, Debug)]
pub(in crate::ui) enum Target {
    Link(String),
    Media(Box<MediaItem>),
    /// A message author's name or avatar: the right-click opens the user menu, not the message menu.
    User,
}

/// The targets noted in one pass.
#[derive(Clone, Default)]
struct Seen {
    pass: u64,
    list: Vec<(Rect, Target)>,
}

/// A right-click happens this pass and its position, else None. Everything else skips the work.
fn click(ctx: &egui::Context) -> Option<egui::Pos2> {
    ctx.input(|i| i.pointer.secondary_clicked().then(|| i.pointer.interact_pos()).flatten())
}

/// A right-click inside `rect` this pass lands on `target()`. Called by the widgets as they draw;
/// costs one input read when nobody right-clicks.
pub(in crate::ui) fn note(ctx: &egui::Context, rect: Rect, target: impl FnOnce() -> Option<Target>) {
    let Some(pos) = click(ctx) else { return };
    if !rect.contains(pos) {
        return;
    }
    let Some(target) = target() else { return };
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let seen = d.get_temp_mut_or_default::<Seen>(egui::Id::unique("rc_menu_targets"));
        if seen.pass != pass {
            *seen = Seen { pass, list: Vec::new() };
        }
        seen.list.push((rect, target));
    });
}

/// The innermost target under `pos` noted this pass (a link inside an embed beats the embed's picture).
pub(in crate::ui) fn at(ctx: &egui::Context, pos: egui::Pos2) -> Option<Target> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Seen>(egui::Id::unique("rc_menu_targets"))).filter(|s| s.pass == pass).and_then(|s| s.list.into_iter().rev().find(|(r, _)| r.contains(pos)).map(|(_, t)| t))
}

/// Whether a right-click at `pos` landed on an author's name or avatar this pass.
pub(in crate::ui) fn on_person(ctx: &egui::Context, pos: egui::Pos2) -> bool {
    matches!(at(ctx, pos), Some(Target::User))
}

/// Whether the menu offers "Open link": web schemes only (other schemes in untrusted text could launch local programs).
pub(super) fn openable(url: &str) -> bool {
    crate::ui::markdown::is_web_scheme(url)
}

use super::super::{menu_item, MenuIcon, Pal};
use crate::ui::{icons::Icon, viewer, UiCx};
use crate::ui::viewer::Kind;

/// The top of the message menu for a right-click on a picture, video or link: Copy image, Save
/// image, Copy link, Open link. The rest of the menu follows under a separator.
pub(super) fn items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, target: &Target) {
    match target {
        Target::Link(url) => {
            if menu_item(ui, "Copy link", MenuIcon::Icon(Icon::Link), pal.text) {
                ui.ctx().copy_text(url.clone());
            }
            if openable(url) && menu_item(ui, "Open link", MenuIcon::Icon(Icon::External), pal.text) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
        Target::User => {}
        Target::Media(item) => {
            let image = matches!(item.kind, Kind::Image { .. });
            // A media channel that hides downloads drops these, as the lightbox does.
            let save = !item.hide_save;
            if save && image && menu_item(ui, "Copy image", MenuIcon::Icon(Icon::Copy), pal.text) {
                viewer::copy_image(&ui.ctx().clone(), cx, item);
            }
            if save && menu_item(ui, if image { "Save image" } else { "Save video" }, MenuIcon::Icon(Icon::Download), pal.text) {
                viewer::save(&ui.ctx().clone(), cx, item);
            }
            if menu_item(ui, "Copy link", MenuIcon::Icon(Icon::Link), pal.text) {
                ui.ctx().copy_text(item.open_url.clone());
            }
            if openable(&item.open_url) && menu_item(ui, "Open link", MenuIcon::Icon(Icon::External), pal.text) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&item.open_url));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn right_click(ctx: &egui::Context, pos: egui::Pos2, mut f: impl FnMut(&egui::Context)) {
        let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() };
        let raw = egui::RawInput { events: vec![egui::Event::PointerMoved(pos), press(true), press(false)], ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| f(ui.ctx()));
        out.textures_delta.clear();
    }

    #[test]
    fn the_innermost_target_under_the_click_wins() {
        let ctx = egui::Context::default();
        let pos = egui::pos2(50.0, 50.0);
        right_click(&ctx, pos, |ctx| {
            note(ctx, Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0)), || Some(Target::Link("https://a.example/".into())));
            note(ctx, Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0)), || Some(Target::Link("https://b.example/".into())));
            note(ctx, Rect::from_min_size(egui::pos2(300.0, 0.0), egui::vec2(10.0, 10.0)), || panic!("not under the pointer"));
            assert!(matches!(at(ctx, pos), Some(Target::Link(u)) if u == "https://b.example/"));
            assert!(at(ctx, egui::pos2(150.0, 150.0)).is_some_and(|t| matches!(t, Target::Link(u) if u == "https://a.example/")));
            assert!(at(ctx, egui::pos2(400.0, 400.0)).is_none());
        });
    }

    #[test]
    fn a_noted_name_or_avatar_is_a_person() {
        let ctx = egui::Context::default();
        let pos = egui::pos2(5.0, 5.0);
        right_click(&ctx, pos, |ctx| {
            assert!(!on_person(ctx, pos));
            note(ctx, Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(20.0, 20.0)), || Some(Target::User));
            assert!(on_person(ctx, pos) && !on_person(ctx, egui::pos2(50.0, 50.0)));
        });
    }

    #[test]
    fn nothing_is_noted_without_a_right_click() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx();
            note(ctx, Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0)), || panic!("no click, no work"));
            assert!(at(ctx, egui::pos2(5.0, 5.0)).is_none());
        });
        out.textures_delta.clear();
    }

    #[test]
    fn only_web_links_open() {
        assert!(openable("https://discord.com/x") && openable("http://a.b"));
        assert!(!openable("file:///c:/windows") && !openable("steam://run/1"));
    }
}
