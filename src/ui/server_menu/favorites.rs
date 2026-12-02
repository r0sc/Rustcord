//! Favorites: channels and DMs the account keeps in a list at the top of the DM list. The list
//! is local (`Settings::favorites`): the settings-proto field Discord syncs it in is not
//! confirmed, so none is read or written. Adding needs Nitro, as Discord's does; taking one
//! off, and the list itself, never do.

use super::*;

/// Most channels and DMs the list holds.
pub(in crate::ui) const MAX_FAVORITES: usize = 200;

/// Adding to Favorites is a Nitro feature (any plan).
pub(in crate::ui) fn can_add(s: &AppState) -> bool {
    s.me.as_ref().is_some_and(|u| u.premium_type > 0)
}

/// Why `id` cannot join the list now (None: it may).
pub(in crate::ui) fn add_block(s: &AppState, list: &[Id]) -> Option<&'static str> {
    if !can_add(s) {
        Some("Favorites needs Nitro.")
    } else if list.len() >= MAX_FAVORITES {
        Some("Favorites hold up to 200 channels and DMs.")
    } else {
        None
    }
}

/// "Add to Favorites" / "Remove from Favorites" in a channel's or DM's menu. One click changes
/// one entry; the list is saved at once.
pub(in crate::ui) fn favorite_item(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id) {
    let on = cx.settings.favorites.contains(&id);
    let block = if on { None } else { add_block(cx.state, &cx.settings.favorites) };
    let text = cx.theme.colors.text.to_color32();
    let label = if on { "Remove from Favorites" } else { "Add to Favorites" };
    let item = ui.add_enabled_ui(block.is_none(), |ui| menu_item(ui, label, MenuIcon::Icon(Icon::Star), text));
    if let Some(why) = block {
        item.response.on_disabled_hover_text(why);
    } else if item.inner {
        remove_or_add(&mut cx.settings.favorites, id);
        if let Err(e) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {e}"), true);
        }
    }
}

fn remove_or_add(list: &mut Vec<Id>, id: Id) {
    match list.iter().position(|f| *f == id) {
        Some(i) => {
            list.remove(i);
        }
        None => list.push(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_adds_then_removes_and_adding_needs_nitro_and_room() {
        let mut list = vec![];
        remove_or_add(&mut list, Id(5));
        remove_or_add(&mut list, Id(6));
        assert_eq!(list, [Id(5), Id(6)]);
        remove_or_add(&mut list, Id(5));
        assert_eq!(list, [Id(6)]);

        let mut s = AppState::default();
        assert_eq!(add_block(&s, &list), Some("Favorites needs Nitro."));
        s.me = Some(crate::model::User { premium_type: 2, ..Default::default() });
        assert_eq!(add_block(&s, &list), None);
        let full: Vec<Id> = (0..MAX_FAVORITES as u64).map(Id).collect();
        assert!(add_block(&s, &full).is_some());
    }
}
