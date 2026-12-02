//! On a stream tile: who is watching (up to three avatars and the count, the names on hover)
//! and a "Paused" label while the streamer has paused. Both come from STREAM_CREATE /
//! STREAM_UPDATE; a stream Discord told nothing about shows neither.

use super::*;
use crate::state::calls::info::StreamInfo;

/// The chip's text: "1 watching", "12 watching".
fn count_text(n: usize) -> String {
    format!("{n} watching")
}

/// The names for the chip's tooltip: the first few, then "and n more".
fn names_text(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let more = names.len().saturating_sub(SHOWN);
    let list = names.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if more > 0 { format!("{list} and {more} more") } else { list }
}

pub(super) fn paint(ui: &mut egui::Ui, cx: &mut UiCx<'_>, p: &egui::Painter, rect: Rect, key: &str) {
    let Some(StreamInfo { viewers, paused }) = cx.state.stream_info(key).cloned() else { return };
    if paused {
        let g = p.layout_no_wrap("Paused".into(), bold(13.0), FG);
        let pill = Rect::from_center_size(rect.center(), g.size() + vec2(24.0, 12.0));
        p.rect_filled(pill, 8, Color32::from_black_alpha(190));
        p.galley(pill.center() - g.size() / 2.0, g, FG);
    }
    if viewers.is_empty() {
        return;
    }
    let guild_id = parse_stream_key(key).and_then(|(g, ..)| g);
    let text = count_text(viewers.len());
    let g = p.layout_no_wrap(text.clone(), FontId::proportional(12.0), FG);
    let shown = viewers.len().min(3);
    let avatars = if shown == 0 { 0.0 } else { 16.0 + (shown as f32 - 1.0) * 11.0 };
    let w = 8.0 + avatars + 6.0 + g.size().x + 8.0;
    let chip = Rect::from_min_size(pos2(rect.right() - 8.0 - w, rect.top() + 8.0), vec2(w, 24.0));
    p.rect_filled(chip, 12, Color32::from_black_alpha(170));
    let names: Vec<String> = viewers
        .iter()
        .map(|id| cx.state.users.get(id).map_or_else(|| "Unknown user".to_owned(), |u| cx.state.member_display_name(guild_id, u, None)))
        .collect();
    for (i, id) in viewers.iter().take(3).enumerate() {
        let a = Rect::from_min_size(pos2(chip.left() + 8.0 + i as f32 * 11.0, chip.center().y - 8.0), Vec2::splat(16.0));
        match cx.state.users.get(id) {
            Some(u) => {
                let url = crate::ui::images::user_avatar_url(guild_id, u, None, 32, false);
                user_avatar_at(ui, cx.images, &url, a, false, 1.0, (*id, &names[i]));
            }
            None => crate::ui::images::paint_initial(p, a, 8.0, id.0, &names[i], true),
        }
    }
    p.galley(pos2(chip.right() - 8.0 - g.size().x, chip.center().y - g.size().y / 2.0), g, FG);
    let resp = ui.interact(chip, ui.make_persistent_id(("stream_viewers", key)), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{text}: {}", names_text(&names))));
    resp.on_hover_text(names_text(&names));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chip_counts_and_the_tooltip_cuts_a_long_list() {
        assert_eq!(count_text(12), "12 watching");
        let names: Vec<String> = (1..=10).map(|n| format!("u{n}")).collect();
        assert_eq!(names_text(&names[..2]), "u1, u2");
        assert_eq!(names_text(&names), "u1, u2, u3, u4, u5, u6, u7, u8 and 2 more");
    }
}
