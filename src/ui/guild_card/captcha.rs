#![cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
//! The card a join's captcha sits in: when Discord wants one before it takes me into a server
//! (invite card, tag card, Add a server), `captcha::Inline::sync` draws this over whatever screen is
//! up, covers its slot with hCaptcha's widget and sends the answer on. The user solves it; nothing
//! here (or anywhere) solves or skips it. The webview is a native child window, so the slot is
//! reported back each pass and the widget only shows while all of it is in view.

use crate::theme::Theme;
use crate::ui::messages::{Btn, Pal, button};
use crate::ui::{dialog_closable, dialog_text};
use egui::{Rect, Sense, vec2};

/// The widget's height (hCaptcha's checkbox is 78 px tall).
const SLOT_H: f32 = 78.0;

/// What one pass of the card shows.
#[derive(Debug, Default)]
pub struct Card {
    /// Where the widget goes (screen points) and whether all of it is in view.
    pub slot: Option<(Rect, bool)>,
    /// Cancel, the close button or Esc.
    pub cancel: bool,
}

/// The card's words, given the server's name when it is known.
pub fn lead(server: Option<&str>) -> String {
    match server {
        Some(name) => format!("Discord wants a quick check before you join {name}. Solve it here, it only takes a moment."),
        None => "Discord wants a quick check before you join. Solve it here, it only takes a moment.".to_owned(),
    }
}

pub fn show(ctx: &egui::Context, theme: &Theme, server: Option<&str>) -> Card {
    card(ctx, theme, "rc_join_captcha", &lead(server))
}

/// The same card with its own id and words (a friend request, a new DM or a send).
pub fn card(ctx: &egui::Context, theme: &Theme, id: &str, text: &str) -> Card {
    let pal = Pal::new(theme);
    let mut card = Card::default();
    let resp = dialog_closable(ctx, theme, id, 440.0, "Confirm you're a person", true, |ui| {
        dialog_text(ui, theme, text);
        ui.add_space(12.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), SLOT_H), Sense::hover());
        card.slot = Some((rect, ui.clip_rect().contains_rect(rect)));
        ui.add_space(8.0);
        crate::ui::dialog_footer(ui, |ui| button(ui, &pal, Btn::Ghost, "Cancel", true).clicked())
    });
    card.cancel = resp.inner || resp.should_close();
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_names_the_server_when_it_knows_it() {
        assert!(lead(Some("Rust Workshop")).contains("join Rust Workshop."));
        assert!(!lead(None).contains("None"));
    }
}
