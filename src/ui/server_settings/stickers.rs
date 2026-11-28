//! Server settings > Stickers: the server's custom stickers with their slots, an upload form
//! (a file, a name, a description and the tags the picker finds it by), and rename or delete
//! for each. The list is `GET /guilds/{g}/stickers` (`AccountState::extras`); Discord's gateway
//! event for stickers is not read, so the page asks again after each write.

use super::*;
use crate::api::guild_admin::{ExtraKind, Sticker, sticker_problem, sticker_slots};

/// Thumbnail texture size (a 48 px thumbnail at up to 2x).
const THUMB_PX: u32 = 96;

/// A sticker being added or edited: `id` None = a new one from `path`.
#[derive(Debug, Default)]
pub(super) struct Draft {
    id: Option<Id>,
    path: Option<PathBuf>,
    name: String,
    description: String,
    tags: String,
}

impl Draft {
    fn problem(&self) -> Option<&'static str> {
        if self.id.is_none() && self.path.is_none() {
            return Some("Choose a file first.");
        }
        sticker_problem(&self.name, &self.description, &self.tags)
    }
}

/// A name from a file name: letters and digits only, at most 30.
fn name_from_file(stem: &str) -> String {
    let n: String = stem.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '_' || *c == '-').take(30).collect();
    let n = n.trim().to_owned();
    if n.chars().count() < 2 { "sticker".to_owned() } else { n }
}

/// Texture keys of the open list (dropped when the page closes).
pub(super) fn thumb_urls(stickers: &[Sticker]) -> Vec<String> {
    stickers.iter().filter_map(|s| cdn::sticker_url(s.id, s.format_type, THUMB_PX)).collect()
}

/// Asks for the list; offline there is no backend, so a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if cx.state.account_check(&AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Stickers }).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        let demo = ["Party", "Wave hello", "Thumbs up"].iter().zip(1u64..).map(|(n, i)| Sticker { id: Id(i), name: (*n).to_owned(), description: Some(format!("{n} sticker")), tags: Some("happy, fun".into()), format_type: 1 });
        cx.state.account.extras.apply(guild_id, ExtraKind::Stickers, Ok(crate::api::guild_admin::Extra::Stickers(demo.collect())));
        // `RUSTCORD_STICKER_DEMO=edit` (offline only): the edit form of the first sticker is open.
        if std::env::var("RUSTCORD_STICKER_DEMO").is_ok_and(|v| v == "edit") {
            cx.view.server_settings_ui.sticker = Draft { id: Some(Id(1)), name: "Party".into(), description: "Party sticker".into(), tags: "x".into(), ..Draft::default() };
        }
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Stickers);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Stickers }));
}

pub(super) fn stickers(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        cx.view.server_settings_ui.sticker = Draft::default();
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let Some(g) = state.guild(guild_id) else { return };
    let upload = AccountCommand::UploadSticker { guild_id, name: String::new(), description: String::new(), tags: String::new(), path: PathBuf::new() };
    let upload_check = state.account_check(&upload);
    let manage = state.account_check(&AccountCommand::DeleteSticker { guild_id, sticker_id: Id(0) }).is_ok();
    let slots = sticker_slots(g.premium_tier, &g.features);
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let busy = matches!(status, Some(OpState::Pending));
    let list = match &state.account.extras {
        x if x.guild_id == guild_id => x.stickers.as_ref(),
        _ => None,
    };
    let images = &mut *cx.images;
    let s = &mut cx.view.server_settings_ui;
    let (mut acts, mut retry) = (Vec::new(), false);
    page_title(ui, theme, "Stickers");
    hint(ui, theme, "PNG, APNG or GIF files of 320×320 pixels, up to 512 KB. A larger PNG is fitted for you.");
    ui.add_space(8.0);
    let full = list.is_some_and(|l| l.as_ref().is_ok_and(|l| l.len() >= slots as usize));
    let mut b = accent_button(ui, theme, "Upload sticker", upload_check.is_ok() && s.sticker.id.is_none() && !busy && !full);
    if let Err(why) = upload_check {
        b = b.on_disabled_hover_text(why);
    } else if full {
        b = b.on_disabled_hover_text("No free slots. Delete a sticker first.");
    }
    if b.clicked()
        && let Some(path) = rfd::FileDialog::new().add_filter("Stickers", &["png", "apng", "gif"]).pick_file()
    {
        let name = name_from_file(&path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        s.sticker = Draft { name, path: Some(path), ..Draft::default() };
    }
    // The form of a new sticker or of one being edited.
    let mut cancel = false;
    if s.sticker.path.is_some() || s.sticker.id.is_some() {
        let d = &mut s.sticker;
        egui::Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(12).show(ui, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                let target = d.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
                if let Some(file) = target {
                    ui.add(egui::Label::new(RichText::new(file).color(pal.muted)).truncate());
                }
                field_label(ui, theme, "Name");
                ui.add(TextEdit::singleline(&mut d.name).char_limit(30).desired_width(f32::INFINITY));
                field_label(ui, theme, "Description (optional)");
                ui.add(TextEdit::singleline(&mut d.description).char_limit(100).desired_width(f32::INFINITY));
                field_label(ui, theme, "Tags");
                let tags = ui.add(TextEdit::singleline(&mut d.tags).char_limit(200).hint_text("happy, wave, hello").desired_width(f32::INFINITY));
                hint(ui, theme, "Words members type to find it, separated by commas.");
                let problem = d.problem();
                let enter = tags.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if let Some(why) = problem.filter(|_| !d.tags.is_empty() || !d.name.is_empty()) {
                    error_text(ui, theme, why);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = match (busy, d.id.is_some()) {
                        (true, _) => "Saving…",
                        (_, true) => "Save",
                        _ => "Upload",
                    };
                    let mut go = button(ui, &pal, Btn::Primary, label, problem.is_none() && !busy);
                    if let Some(why) = problem {
                        go = go.on_disabled_hover_text(why);
                    }
                    if (go.clicked() || (enter && problem.is_none())) && !busy {
                        let (name, description, tags) = (d.name.trim().to_owned(), d.description.trim().to_owned(), d.tags.trim().to_owned());
                        acts.push(Act::Save(match (d.id, &d.path) {
                            (Some(sticker_id), _) => AccountCommand::UpdateSticker { guild_id, sticker_id, name, description, tags },
                            (None, Some(path)) => AccountCommand::UploadSticker { guild_id, name, description, tags, path: path.clone() },
                            (None, None) => return,
                        }));
                    }
                    cancel = button(ui, &pal, Btn::Ghost, "Cancel", !busy).clicked();
                });
            });
            if let Some(OpState::Failed(e)) = &status {
                error_text(ui, theme, e);
            }
        });
    }
    if cancel {
        s.sticker = Draft::default();
    }
    match list {
        None => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        Some(Err(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Ok(list)) => {
            section_count(ui, theme, "Stickers", list.len());
            hint(ui, theme, &format!("{} of {slots} slots free", slots.saturating_sub(list.len())));
            ui.add_space(4.0);
            if list.is_empty() {
                empty(ui, &pal, "No stickers yet. Upload one for your members to send.");
            }
            for st in list {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                if !ui.is_rect_visible(row) {
                    continue;
                }
                if resp.hovered() {
                    ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
                }
                let thumb = Rect::from_center_size(pos2(row.left() + 30.0, row.center().y), Vec2::splat(44.0));
                match cdn::sticker_url(st.id, st.format_type, THUMB_PX).and_then(|u| images.get(ui.ctx(), &u, THUMB_PX, false)) {
                    Some(t) => egui::Image::from_texture(t).maintain_aspect_ratio(true).fit_to_exact_size(thumb.size()).paint_at(ui, thumb),
                    None => {
                        ui.painter().rect_filled(thumb, pal.radius, pal.tk.hover);
                    }
                }
                let room = row.width() - 140.0;
                let name = one_line(ui, st.name.clone(), FontId::new(pal.ui(), crate::theme::medium_family()), pal.text, room);
                let sub = st.description.clone().filter(|d| !d.is_empty()).or_else(|| st.tags.clone()).unwrap_or_default();
                let sub = one_line(ui, sub, FontId::proportional(pal.meta()), pal.muted, room);
                let x = row.left() + 64.0;
                ui.painter().galley(pos2(x, row.center().y - 18.0), name, pal.text);
                ui.painter().galley(pos2(x, row.center().y + 2.0), sub, pal.muted);
                if manage && resp.hovered() {
                    let at = |dx: f32| Rect::from_center_size(pos2(row.right() - dx, row.center().y), Vec2::splat(24.0));
                    let edit = { let ui = &mut ui.new_child(UiBuilder::new().max_rect(at(48.0))); vector_button(ui, &pal, Icon::Edit, "Edit sticker", 24.0, false, pal.text) }.clicked();
                    let del = { let ui = &mut ui.new_child(UiBuilder::new().max_rect(at(20.0))); vector_button(ui, &pal, Icon::Trash, "Delete sticker", 24.0, false, pal.danger) }.clicked();
                    if edit {
                        s.sticker = Draft { id: Some(st.id), path: None, name: st.name.clone(), description: st.description.clone().unwrap_or_default(), tags: st.tags.clone().unwrap_or_default() };
                    }
                    if del {
                        let then = AccountCommand::DeleteSticker { guild_id, sticker_id: st.id };
                        let body = "Members can't send it any more. Messages that used it keep showing it.".to_owned();
                        acts.push(Act::Ask { title: format!("Delete {}?", st.name), body, button: "Delete sticker", then, danger: true, watch: true });
                    }
                }
                hairline(ui, &pal);
            }
        }
    }
    if cancel && let Some(op) = cx.view.server_settings_ui.op.take() {
        cx.state.account.ops.remove(&op);
    }
    apply(cx, guild_id, acts);
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_sticker_needs_a_file_and_text() {
        let mut d = Draft { name: "Wave".into(), tags: "hello".into(), ..Draft::default() };
        assert_eq!(d.problem(), Some("Choose a file first."));
        d.path = Some(PathBuf::from("a.png"));
        assert_eq!(d.problem(), None);
        d.tags.clear();
        assert!(d.problem().is_some());
        let edit = Draft { id: Some(Id(1)), name: "Wave".into(), tags: "hi".into(), ..Draft::default() };
        assert_eq!(edit.problem(), None, "an edit needs no file");
    }

    #[test]
    fn names_come_from_the_file() {
        assert_eq!(name_from_file("party parrot!"), "party parrot");
        assert_eq!(name_from_file("x"), "sticker");
        assert_eq!(name_from_file(&"a".repeat(40)).len(), 30);
    }

    #[test]
    fn lottie_has_no_thumbnail() {
        let s = |t| Sticker { id: Id(1), format_type: t, ..Sticker::default() };
        assert_eq!(thumb_urls(&[s(1), s(3), s(4)]).len(), 2);
    }
}
