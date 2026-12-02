//! The small tag after a name: APP for an app (with a check when Discord verified it) and Server for
//! a crossposted announcement. Chat rows, the profile card and the member list draw it the same way.

use crate::model::User;
use crate::ui::icons::{self, Icon};
use crate::ui::messages::Pal;
use egui::{pos2, vec2, Color32, FontId, Rect, Sense, Vec2};
use std::sync::Arc;

/// `public_flags` bit of an app Discord verified.
const VERIFIED_BOT: u64 = 1 << 16;
/// The check's side and the gap before it.
const CHECK: f32 = 10.0;
const GAP: f32 = 2.0;

/// The tag a user's name carries: APP for a bot (its check says whether Discord verified it).
pub(in crate::ui) fn app_chip(user: &User) -> Option<(&'static str, bool)> {
    user.bot.then_some(("APP", user.public_flags & VERIFIED_BOT != 0))
}

/// What a tag with a check says when hovered.
pub(in crate::ui) const VERIFIED_TIP: &str = "Verified app";

/// The tag's text laid out in the badge font.
pub(in crate::ui) fn galley(p: &egui::Painter, pal: &Pal, text: &str) -> Arc<egui::Galley> {
    p.layout_no_wrap(text.to_owned(), FontId::new(pal.badge(), crate::theme::bold_family()), pal.link)
}

/// The tag's width: the text, 4 px each side, and the check.
pub(in crate::ui) fn width(g: &egui::Galley, check: bool) -> f32 {
    g.size().x + 8.0 + if check { GAP + CHECK } else { 0.0 }
}

/// Paints the tag in `rect` (width from `width`): `fill`, the text, then the check in the same colour.
pub(in crate::ui) fn paint(p: &egui::Painter, rect: Rect, g: Arc<egui::Galley>, check: bool, fill: Color32, color: Color32, radius: u8) {
    p.rect_filled(rect, radius, fill);
    let at = pos2(rect.left() + 4.0, rect.center().y - g.size().y / 2.0);
    let right = at.x + g.size().x;
    p.galley(at, g, color);
    if check {
        icons::paint(p, Icon::Check, Rect::from_center_size(pos2(right + GAP + CHECK / 2.0, rect.center().y), Vec2::splat(CHECK)), color, fill);
    }
}

/// A tag laid out in a row (the profile card): its text height plus 2, the hover note for a check.
pub(in crate::ui) fn show(ui: &mut egui::Ui, pal: &Pal, text: &str, check: bool, fill: Color32) -> egui::Response {
    let g = galley(ui.painter(), pal, text);
    let (r, resp) = ui.allocate_exact_size(vec2(width(&g, check), g.size().y + 2.0), Sense::hover());
    paint(ui.painter(), r, g, check, fill, pal.link, pal.radius / 2);
    if check { resp.on_hover_text(VERIFIED_TIP) } else { resp }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_wears_app_and_a_verified_one_a_check() {
        let user = |bot: bool, flags: u64| User { bot, public_flags: flags, ..Default::default() };
        assert_eq!(app_chip(&user(true, 0)), Some(("APP", false)));
        assert_eq!(app_chip(&user(true, 1 << 16 | 64)), Some(("APP", true)));
        assert_eq!(app_chip(&user(false, 1 << 16)), None, "a person is no app");
    }
}
