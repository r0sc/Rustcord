//! Voice channels > Hide names: the people of a voice channel fold into one row of overlapping
//! avatars with a "+N" count, no names anywhere in the row. Local only (`Settings::voice_names_hidden`,
//! this device); the channel menu's Hide names / Show names switches it for that channel.

use super::*;

/// Avatars shown before the "+N".
const MAX_SHOWN: usize = 5;
const AVATAR_SIDE: f32 = 24.0;
/// Distance between avatar centres: a third of each is covered by the next.
const STEP: f32 = 16.0;
/// Bound of `Settings::voice_names_hidden`.
const MAX_HIDDEN: usize = 200;

/// How many of `total` people show as avatars and how many the "+N" counts.
pub(super) fn split(total: usize) -> (usize, usize) {
    let shown = total.min(MAX_SHOWN);
    (shown, total - shown)
}

/// The channel's names are hidden.
pub(super) fn hidden(cx: &UiCx<'_>, channel_id: Id) -> bool {
    cx.settings.voice_names_hidden.contains(&channel_id)
}

/// Flips Hide names for `channel_id` (the list stays bounded; the oldest choice drops first) and saves.
fn toggle(cx: &mut UiCx<'_>, channel_id: Id) {
    let list = &mut cx.settings.voice_names_hidden;
    if let Some(i) = list.iter().position(|c| *c == channel_id) {
        list.remove(i);
    } else {
        if list.len() >= MAX_HIDDEN {
            list.remove(0);
        }
        list.push(channel_id);
    }
    if let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}

/// The channel menu's entry (voice and stage channels).
pub(super) fn menu_entry(ui: &mut egui::Ui, cx: &mut UiCx<'_>, channel_id: Id, text: Color32) {
    let hide = !hidden(cx, channel_id);
    let icon = if hide { Icon::EyeOff } else { Icon::Eye };
    if menu_item(ui, if hide { "Hide names" } else { "Show names" }, MenuIcon::Icon(icon), text) {
        toggle(cx, channel_id);
    }
}

/// The folded row: up to five avatars overlapping, then "+N". Right-click offers Show names.
pub(super) fn folded(ui: &mut egui::Ui, cx: &mut UiCx<'_>, (_, channel_id): (Id, Id), people: &[VoiceUser], plate: &Plate) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(VOICE_ROW_H)), Sense::hover());
    let bg_slot = ui.painter().add(Shape::Noop);
    let resp = ui.interact(row, ui.make_persistent_id(("voice_folded", channel_id)), Sense::click());
    row_chrome(ui, cx, bg_slot, row.with_min_x(row.left() + 20.0), resp.id, resp.hovered(), false, plate);
    let (shown, more) = split(people.len());
    let cy = row.center().y;
    let c = &cx.theme.colors;
    let sel = crate::theme::Tokens::new(c).selected;
    // Later avatars first underneath: each one is painted over its left neighbour, with a ring in the row's colour.
    for (i, p) in people.iter().take(shown).enumerate() {
        let at = Rect::from_min_size(pos2(row.left() + 36.0 + i as f32 * STEP, cy - AVATAR_SIDE / 2.0), Vec2::splat(AVATAR_SIDE));
        ui.painter().circle_filled(at.center(), AVATAR_SIDE / 2.0 + 2.0, c.sidebar.to_color32());
        // A neutral person under the picture, never an initial: that would give the name away.
        ui.painter().circle_filled(at.center(), AVATAR_SIDE / 2.0, sel);
        icons::paint(ui.painter(), Icon::Person, at.shrink(5.0), c.text_muted.to_color32(), sel);
        if let Some(url) = &p.url {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
            super::super::super::images::avatar(&mut child, cx.images, url, AVATAR_SIDE, false, None);
        }
    }
    // The speaking rings last, so the next avatar's backing circle never cuts into one.
    for (i, _) in people.iter().take(shown).enumerate().filter(|(_, p)| cx.state.voice.speaking.contains(&p.id)) {
        let centre = pos2(row.left() + 36.0 + i as f32 * STEP + AVATAR_SIDE / 2.0, cy);
        ui.painter().circle_stroke(centre, AVATAR_SIDE / 2.0 + 1.5, Stroke::new(2.0, presence_color(Presence::Online, c)));
    }
    if more > 0 {
        let left = row.left() + 36.0 + (shown - 1) as f32 * STEP + AVATAR_SIDE + 8.0;
        let color = c.text_muted.to_color32();
        let g = ui.painter().layout_no_wrap(format!("+{more}"), FontId::proportional(cx.theme.font.size - 1.0), color);
        ui.painter().galley(pos2(left, cy - g.size().y / 2.0), g, color);
    }
    let label = format!("{} {} in the channel, names hidden", people.len(), if people.len() == 1 { "person" } else { "people" });
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, label.clone()));
    resp.context_menu(|ui| super::super::dark::menu(ui, cx, |ui, cx| {
        let text = cx.theme.colors.text.to_color32();
        menu_entry(ui, cx, channel_id, text);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_people_show_all_and_many_fold_into_a_count() {
        assert_eq!(split(0), (0, 0));
        assert_eq!(split(3), (3, 0));
        assert_eq!(split(MAX_SHOWN), (MAX_SHOWN, 0));
        assert_eq!(split(MAX_SHOWN + 7), (MAX_SHOWN, 7));
    }
}
