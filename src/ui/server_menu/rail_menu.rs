//! The server bar's menus for moving things: "Move to" in a server's menu (top, bottom, a folder)
//! and a folder's own menu (Mark folder as read, Folder settings, Move to). One click is one
//! `SetGuildFolders` with the whole list, shown at once.

use super::*;
use crate::model::GuildFolder;
use crate::state::account::{GuildDrop, ServerBarItem};

/// Colours a folder can take (a pick of Discord's own list; the purple stays the brand's).
const FOLDER_COLORS: [u32; 8] = [0x3fb950, 0x1f9bd7, 0xe6a817, 0xf0743c, 0xe0485a, 0xd160c8, 0x7a8499, 0xb8c0cc];

/// What a server's "Move to" offers: Top, Bottom, then each folder it is not in.
pub(super) fn guild_targets(s: &AppState, guild_id: Id) -> Vec<(String, GuildDrop)> {
    let mut out = vec![("Top".to_owned(), GuildDrop::Top(0)), ("Bottom".to_owned(), GuildDrop::Top(usize::MAX))];
    for item in s.server_bar() {
        if let ServerBarItem::Folder(f) = item
            && let Some(id) = f.id
            && !f.guild_ids.contains(&guild_id)
        {
            out.push((folder_name(s, &f), GuildDrop::Folder { id, index: usize::MAX }));
        }
    }
    out
}

/// A folder's name, or its servers' names joined (as the bar's tooltip says it).
pub(super) fn folder_name(s: &AppState, f: &GuildFolder) -> String {
    f.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| f.guild_ids.iter().filter_map(|g| s.guild(*g)).map(|g| g.name.as_str()).collect::<Vec<_>>().join(", "))
}

/// The whole list as the bar shows it (singles as folders without an id), for `SetGuildFolders`.
pub(in crate::ui) fn whole_list(s: &AppState) -> Vec<GuildFolder> {
    (s.server_bar().into_iter())
        .map(|i| match i {
            ServerBarItem::Guild(id) => GuildFolder { guild_ids: vec![id], ..Default::default() },
            ServerBarItem::Folder(f) => f,
        })
        .collect()
}

/// `list` with folder `id` first or last.
pub(super) fn move_folder(mut list: Vec<GuildFolder>, id: i64, top: bool) -> Vec<GuildFolder> {
    if let Some(at) = list.iter().position(|f| f.id == Some(id)) {
        let f = list.remove(at);
        if top { list.insert(0, f) } else { list.push(f) }
    }
    list
}

/// Shows `folders` on the bar at once and saves them, when they differ from what is there.
fn save(cx: &mut UiCx<'_>, folders: Vec<GuildFolder>) {
    let before = cx.state.server_bar();
    let changed = cx.state.account.settings.folders != folders;
    cx.state.account.settings.folders = folders.clone();
    if changed || cx.state.server_bar() != before {
        cx.cmd.send(Command::Account(AccountCommand::SetGuildFolders { folders }));
    }
}

/// "Move to ▸" in a server's menu, once the saved folders are known (before that a list built
/// from the fallback order would delete every folder).
pub(super) fn guild_move_to(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if !cx.state.account.settings.loaded {
        return;
    }
    let text = cx.theme.colors.text.to_color32();
    let targets = guild_targets(cx.state, guild_id);
    let mut pick = None;
    SubMenuButton::new(RichText::new("Move to").color(text)).ui(ui, |ui| {
        menu_setup(ui);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (i, (label, to)) in targets.iter().enumerate() {
                if i == 2 {
                    ui.separator();
                }
                if menu_item(ui, label, MenuIcon::Glyph(""), text) {
                    pick = Some(*to);
                }
            }
        });
    });
    if let Some(to) = pick
        && let Some(folders) = cx.state.move_guild(guild_id, to)
    {
        save(cx, folders);
    }
}

/// A folder's right-click menu.
pub fn folder_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, folder_id: i64) {
    menu_setup(ui);
    let Some(f) = cx.state.server_bar().into_iter().find_map(|i| match i {
        ServerBarItem::Folder(f) if f.id == Some(folder_id) => Some(f),
        _ => None,
    }) else {
        return;
    };
    let text = cx.theme.colors.text.to_color32();
    let unread = f.guild_ids.iter().any(|g| cx.state.channels.values().any(|c| c.guild_id == Some(*g) && cx.state.is_unread(c.id)));
    if ui.add_enabled_ui(unread, |ui| menu_item(ui, "Mark folder as read", MenuIcon::Icon(Icon::Check), text)).inner {
        mark_servers_read(cx, &f.guild_ids.clone());
    }
    ui.separator();
    crate::ui::spaces::add_to_menu(ui, cx, &f.guild_ids);
    if !cx.state.account.settings.loaded {
        return;
    }
    let mut edit = None;
    let keep = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::new(RichText::new("Folder settings").color(text)).config(keep).ui(ui, |ui| {
        menu_setup(ui);
        ui.set_width(240.0);
        edit = settings_form(ui, cx, &f);
    });
    let mut moved = None;
    SubMenuButton::new(RichText::new("Move to").color(text)).ui(ui, |ui| {
        menu_setup(ui);
        for (label, top) in [("Top", true), ("Bottom", false)] {
            if menu_item(ui, label, MenuIcon::Glyph(""), text) {
                moved = Some(top);
            }
        }
    });
    if let Some(top) = moved {
        save(cx, move_folder(whole_list(cx.state), folder_id, top));
    }
    if let Some((name, color)) = edit {
        let mut list = whole_list(cx.state);
        if let Some(e) = list.iter_mut().find(|e| e.id == Some(folder_id)) {
            (e.name, e.color) = (name, color);
        }
        save(cx, list);
    }
}

/// The name field and the colour swatches; Some((name, colour)) on Save, Enter or a swatch.
fn settings_form(ui: &mut egui::Ui, cx: &UiCx<'_>, f: &GuildFolder) -> Option<(Option<String>, Option<u32>)> {
    let pal = Pal::new(cx.theme);
    let key = egui::Id::unique(("rc_folder_form", f.id, f.name.clone()));
    let mut draft = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| f.name.clone().unwrap_or_default());
    let field = ui.add(TextEdit::singleline(&mut draft).char_limit(32).hint_text("Folder name").desired_width(f32::INFINITY));
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(4.0);
    let mut color = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for c in FOLDER_COLORS {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            ui.painter().circle_filled(rect.center(), 10.0, super::super::rgb(c));
            if f.color == Some(c) {
                ui.painter().circle_stroke(rect.center(), 12.0, Stroke::new(2.0, pal.text));
            }
            let name = format!("Colour #{c:06x}");
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, f.color == Some(c), &name));
            if resp.clicked() {
                color = Some(c);
            }
        }
    });
    ui.add_space(4.0);
    let (reset, save) = ui
        .horizontal(|ui| {
            let reset = button(ui, &pal, Btn::Ghost, "Reset", true).clicked();
            let save = button(ui, &pal, Btn::Primary, "Save", true).clicked();
            (reset, save)
        })
        .inner;
    let name = |s: &str| Some(s.trim().to_owned()).filter(|n| !n.is_empty());
    if reset {
        ui.data_mut(|d| d.remove::<String>(key));
        ui.close();
        return Some((None, None));
    }
    if save || enter || color.is_some() {
        ui.data_mut(|d| d.remove::<String>(key));
        ui.close();
        return Some((name(&draft), color.or(f.color)));
    }
    ui.data_mut(|d| d.insert_temp(key, draft));
    None
}

/// The folders a server is not in (name, id): what Clean up servers' "Move to folder" offers.
pub(in crate::ui) fn folder_targets(s: &AppState, guild_id: Id) -> Vec<(String, i64)> {
    guild_targets(s, guild_id).into_iter().filter_map(|(name, to)| if let GuildDrop::Folder { id, .. } = to { Some((name, id)) } else { None }).collect()
}

/// `list` with `guild_id` taken out of where it is and put into a new folder `id` of its own, at its place.
fn with_new_folder(mut list: Vec<GuildFolder>, guild_id: Id, id: i64) -> Vec<GuildFolder> {
    let at = list.iter().position(|e| e.guild_ids.contains(&guild_id)).unwrap_or(list.len());
    list.iter_mut().for_each(|e| e.guild_ids.retain(|g| *g != guild_id));
    list.insert(at, GuildFolder { id: Some(id), guild_ids: vec![guild_id], ..Default::default() });
    list.retain(|e| !e.guild_ids.is_empty());
    list
}

/// Files a server into folder `folder`, or into a new folder of its own (None); once the saved folders are known.
pub(in crate::ui) fn file_guild(cx: &mut UiCx<'_>, guild_id: Id, folder: Option<i64>) {
    if !cx.state.account.settings.loaded {
        return;
    }
    let list = match folder {
        Some(id) => cx.state.move_guild(guild_id, GuildDrop::Folder { id, index: usize::MAX }),
        None => Some(with_new_folder(whole_list(cx.state), guild_id, crate::state::account::new_folder_id(&whole_list(cx.state)))),
    };
    if let Some(list) = list {
        save(cx, list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: i64, guilds: &[u64]) -> GuildFolder {
        GuildFolder { id: Some(id), guild_ids: guilds.iter().map(|g| Id(*g)).collect(), ..Default::default() }
    }

    #[test]
    fn folders_go_to_the_top_or_the_bottom() {
        let list = vec![GuildFolder { guild_ids: vec![Id(1)], ..Default::default() }, folder(7, &[2, 3]), folder(8, &[4])];
        let ids = |l: &[GuildFolder]| l.iter().map(|f| f.id).collect::<Vec<_>>();
        assert_eq!(ids(&move_folder(list.clone(), 8, true)), [Some(8), None, Some(7)]);
        assert_eq!(ids(&move_folder(list.clone(), 7, false)), [None, Some(8), Some(7)]);
        assert_eq!(move_folder(list.clone(), 99, true), list, "an unknown folder changes nothing");
    }

    #[test]
    fn a_new_folder_takes_the_server_out_of_its_old_place() {
        let single = |g| GuildFolder { guild_ids: vec![Id(g)], ..Default::default() };
        let list = vec![single(1), folder(7, &[2, 3]), single(4)];
        assert_eq!(with_new_folder(list.clone(), Id(1), 9), vec![folder(9, &[1]), folder(7, &[2, 3]), single(4)]);
        assert_eq!(with_new_folder(list.clone(), Id(3), 9), vec![single(1), folder(9, &[3]), folder(7, &[2]), single(4)]);
        assert_eq!(with_new_folder(vec![folder(7, &[2])], Id(2), 9), vec![folder(9, &[2])], "the folder it left empty is gone");
    }

    #[test]
    fn a_server_may_move_to_top_bottom_and_folders_it_is_not_in() {
        let mut s = AppState::default();
        s.guilds = (1..=3).map(|id| crate::model::Guild { id: Id(id), name: format!("g{id}"), ..Default::default() }).collect();
        s.account.settings.loaded = true;
        s.account.settings.folders = vec![GuildFolder { id: Some(7), name: Some("Hobbies".into()), color: None, guild_ids: vec![Id(2), Id(3)] }, folder(8, &[1])];
        let labels = |g| guild_targets(&s, Id(g)).into_iter().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!(labels(2), ["Top", "Bottom"].map(String::from).into_iter().chain(["g1".to_owned()]).collect::<Vec<_>>());
        assert_eq!(labels(1), ["Top", "Bottom", "Hobbies"]);
    }
}
