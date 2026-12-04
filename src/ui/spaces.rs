//! Spaces (`crate::spaces`): the "Add to space" submenu of server and folder menus, and the two
//! modals, New space (`Modal::NewSpace`) and Edit spaces (`Modal::EditSpaces`). Every change is
//! saved at once. The rail tile and the bar's filter are `sidebar/spaces.rs`.

use super::icons::Icon;
use super::messages::{Btn, MenuIcon, Pal, button, menu_item, menu_setup, paint_checkbox, switch};
use super::threads::field_label;
use super::{Modal, UiCx, dialog, dialog_buttons, dialog_footer, one_line, sidebar};
use crate::model::Id;
use crate::spaces::{self, NAME_MAX, Space};
use egui::containers::menu::SubMenuButton;
use egui::{Align, CornerRadius, Layout, RichText, Sense, TextEdit, pos2, vec2};

/// The spaces' form state.
#[derive(Default)]
pub struct SpacesUi {
    /// New space: the name typed (None until the dialog shows its default) and the servers it starts with.
    name: Option<String>,
    with: Vec<Id>,
    /// Edit spaces: the space shown, and whether its "Delete space" waits for a second click.
    selected: Option<u64>,
    deleting: bool,
}

/// Opens New space; "Create" puts `with` into it.
pub(super) fn open_new(cx: &mut UiCx<'_>, with: &[Id]) {
    cx.view.spaces_ui = SpacesUi { with: with.to_vec(), ..Default::default() };
    cx.view.modal = Some(Modal::NewSpace);
}

/// Opens Edit spaces on the active space.
pub(super) fn open_edit(cx: &mut UiCx<'_>) {
    cx.view.spaces_ui = SpacesUi::default();
    cx.view.modal = Some(Modal::EditSpaces);
}

fn save(cx: &mut UiCx<'_>) {
    let _ = cx.settings.save();
}

fn close(cx: &mut UiCx<'_>) {
    cx.view.modal = None;
    cx.view.spaces_ui = SpacesUi::default();
}

/// "Add to space" in the menu of a server (`guilds` = it) or a folder (its servers): each space,
/// checked when it holds them all, a click adds or removes them; then "New space…".
pub(in crate::ui) fn add_to_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guilds: &[Id]) {
    let text = cx.theme.colors.text.to_color32();
    let (mut toggled, mut new) = (None, false);
    SubMenuButton::new(RichText::new("Add to space").color(text)).ui(ui, |ui| {
        menu_setup(ui);
        for s in &cx.settings.spaces {
            let mark = if spaces::holds_all(s, guilds) { MenuIcon::Icon(Icon::Check) } else { MenuIcon::Glyph("") };
            if menu_item(ui, &s.name, mark, text) {
                toggled = Some(s.id);
            }
        }
        if !cx.settings.spaces.is_empty() {
            ui.separator();
        }
        new = menu_item(ui, "New space…", MenuIcon::Icon(Icon::Plus), text);
    });
    if let Some(s) = cx.settings.spaces.iter_mut().find(|s| Some(s.id) == toggled) {
        spaces::toggle(s, guilds);
        save(cx);
    }
    if new {
        open_new(cx, guilds);
    }
}

/// `Modal::NewSpace`: a name (default "Space 1", "Space 2", ...), Create and Cancel. Create makes
/// the space with the servers it came from and turns it on.
pub fn new_modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let (pal, theme) = (Pal::new(cx.theme), cx.theme.clone());
    let default = spaces::default_name(&cx.settings.spaces);
    let name = cx.view.spaces_ui.name.get_or_insert_with(|| default.clone());
    let resp = dialog(ctx, &theme, "rc_new_space", 440.0, "New space", |ui| {
        field_label(ui, &pal, "Name");
        let field = ui.add(TextEdit::singleline(name).char_limit(NAME_MAX).hint_text(default.as_str()).desired_width(f32::INFINITY));
        if ui.memory(|m| m.focused().is_none()) {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ready = !name.trim().is_empty();
        dialog_buttons(ui, &theme, "Create", false, ready).or((enter && ready).then_some(true))
    });
    match resp.inner {
        Some(true) => {
            let st = std::mem::take(&mut cx.view.spaces_ui);
            let id = spaces::next_id(&cx.settings.spaces);
            let name = st.name.unwrap_or(default).trim().to_owned();
            cx.settings.spaces.push(Space { id, name, guilds: st.with, quiet_others: false });
            cx.settings.active_space = Some(id);
            save(cx);
            close(cx);
        }
        Some(false) => close(cx),
        None if resp.should_close() => close(cx),
        None => {}
    }
}

/// The index of the space the dialog shows: the chosen one, else the active one, else the first.
fn shown(cx: &UiCx<'_>) -> usize {
    let at = |id: Option<u64>| cx.settings.spaces.iter().position(|s| Some(s.id) == id);
    at(cx.view.spaces_ui.selected).or_else(|| at(cx.settings.active_space)).unwrap_or(0)
}

/// `Modal::EditSpaces`: the spaces on the left; for the chosen one its name, "quiet other
/// servers", a checklist of all servers and "Delete space" (asks once more).
pub fn edit_modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    if cx.settings.spaces.is_empty() {
        return close(cx);
    }
    let (pal, theme) = (Pal::new(cx.theme), cx.theme.clone());
    let i = shown(cx);
    cx.view.spaces_ui.selected = Some(cx.settings.spaces[i].id);
    let mut changed = false;
    let resp = dialog(ctx, &theme, "rc_edit_spaces", 640.0, "Edit spaces", |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                ui.set_width(160.0);
                list(ui, cx, &pal, i);
            });
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                changed = detail(ui, cx, &pal, i);
            });
        });
        ui.add_space(8.0);
        dialog_footer(ui, |ui| button(ui, &pal, Btn::Primary, "Done", true).clicked())
    });
    if changed {
        save(cx);
    }
    if resp.inner || resp.should_close() {
        close(cx);
    }
}

/// The spaces as rows; a click shows that space.
fn list(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, shown: usize) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for (i, s) in cx.settings.spaces.iter().enumerate() {
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
        let fill = if i == shown { Some(pal.tk.selected) } else { resp.hovered().then_some(pal.tk.hover) };
        if let Some(fill) = fill {
            ui.painter().rect_filled(row, pal.radius, fill);
        }
        let font = egui::FontId::new(pal.ui(), if i == shown { crate::theme::semibold_family() } else { crate::theme::medium_family() });
        let g = one_line(ui, s.name.as_str(), font, if i == shown { pal.text } else { pal.muted }, row.width() - 24.0);
        ui.painter().galley(pos2(row.left() + 12.0, row.center().y - g.size().y / 2.0), g, pal.text);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == shown, &s.name));
        if resp.clicked() {
            cx.view.spaces_ui.selected = Some(s.id);
            cx.view.spaces_ui.deleting = false;
        }
    }
}

/// The chosen space's name, switch, servers and delete. True when something changed.
fn detail(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, i: usize) -> bool {
    let mut changed = false;
    field_label(ui, pal, "Name");
    let name = ui.add(TextEdit::singleline(&mut cx.settings.spaces[i].name).char_limit(NAME_MAX).desired_width(f32::INFINITY));
    changed |= name.changed();
    // A space with no name reads "?" on its tile: put the default back.
    if name.lost_focus() && cx.settings.spaces[i].name.trim().is_empty() {
        cx.settings.spaces[i].name = spaces::default_name(&cx.settings.spaces);
        changed = true;
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Quiet other servers while this space is on").font(egui::FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed |= switch(ui, pal, &mut cx.settings.spaces[i].quiet_others, "Quiet other servers while this space is on").changed();
        });
    });
    ui.label(RichText::new("Plain messages in servers outside the space make no sound or notification. Mentions and direct messages still do.").size(pal.meta()).color(pal.muted));
    field_label(ui, pal, "Servers");
    egui::ScrollArea::vertical().id_salt("rc_space_servers").max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for index in 0..cx.state.guilds.len() {
            changed |= server_row(ui, cx, pal, i, index);
        }
    });
    ui.add_space(8.0);
    changed |= delete(ui, cx, pal, i);
    changed
}

/// One server of the checklist: icon, name, a checkbox; a click puts it in or takes it out.
fn server_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, space: usize, index: usize) -> bool {
    let (id, name) = (cx.state.guilds[index].id, cx.state.guilds[index].name.clone());
    let name = if name.is_empty() { "Unavailable server".to_owned() } else { name };
    let on = cx.settings.spaces[space].guilds.contains(&id);
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(row, pal.radius, pal.tint());
    }
    let icon = egui::Rect::from_min_size(pos2(row.left() + 8.0, row.center().y - 14.0), egui::Vec2::splat(28.0));
    sidebar::paint_guild_icon(ui, cx, index, icon, CornerRadius::same(8), 0.0, false);
    let left = icon.right() + 12.0;
    let g = one_line(ui, name.as_str(), egui::FontId::proportional(pal.size), pal.text, row.right() - 44.0 - left);
    ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, pal.text);
    let check = egui::Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), egui::Vec2::splat(20.0));
    paint_checkbox(ui.painter(), &pal.tk, check, on, f32::from(pal.radius / 2));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &name));
    if resp.clicked() {
        spaces::toggle(&mut cx.settings.spaces[space], &[id]);
    }
    resp.clicked()
}

/// "Delete space": the first click asks, the second removes it (the servers stay). True when removed.
fn delete(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, i: usize) -> bool {
    if !cx.view.spaces_ui.deleting {
        if button(ui, pal, Btn::Secondary, "Delete space", true).clicked() {
            cx.view.spaces_ui.deleting = true;
        }
        return false;
    }
    let s = &cx.settings.spaces[i];
    ui.label(RichText::new(format!("Delete {}? The servers in it stay where they are.", s.name)).color(pal.text));
    let id = s.id;
    let mut gone = false;
    ui.horizontal(|ui| {
        gone = button(ui, pal, Btn::Danger, "Delete", true).clicked();
        if button(ui, pal, Btn::Ghost, "Keep", true).clicked() {
            cx.view.spaces_ui.deleting = false;
        }
    });
    if gone {
        cx.settings.spaces.remove(i);
        if cx.settings.active_space == Some(id) {
            cx.settings.active_space = None;
        }
        cx.view.spaces_ui = SpacesUi::default();
    }
    gone
}
