//! An app's popup form (`state/chat/components/modal.rs`): a title, then labelled fields (short
//! and paragraph text, selects of strings, people, roles and channels, radio buttons, check
//! boxes) and text the app shows between them. Submit sends one `POST /interactions` (type 5)
//! per click and waits for Discord's answer; Cancel, Esc and the x send nothing. A field that is
//! not right says so under itself once Submit was tried. Nothing here moves at rest.

use super::icons::Icon;
use super::messages::{button, callout, focus_ring, paint_checkbox, paint_radio, vector_button, Btn, Callout, Pal};
use super::pick::{channel_opts, member_opts, option_row, role_opts, toggled, Opt, LISTED, MENU_W, SEARCHABLE};
use super::composer::human_size;
use super::{dialog_closable, dialog_footer, markdown, UiCx};
use crate::backend::{ChatCommand, Command};
use crate::model::{modal_kind as mk, Id, ModalField, ModalItem};
use crate::state::chat::{FieldValue, ModalDraft, PickedFile};
use crate::state::AppState;
use egui::{pos2, vec2, CursorIcon, FontId, Rect, RichText, Sense, TextEdit, Vec2};

/// What a field of this kind offers to choose from.
fn options_of(state: &AppState, f: &ModalField, guild: Option<Id>, ch: Id) -> Vec<Opt> {
    match f.kind {
        mk::USER_SELECT => member_opts(state, guild, ch),
        mk::ROLE_SELECT => role_opts(state, guild),
        mk::MENTIONABLE_SELECT => {
            let mut v = role_opts(state, guild);
            v.extend(member_opts(state, guild, ch));
            v
        }
        mk::CHANNEL_SELECT => channel_opts(state, guild, &f.channel_types),
        _ => f.options.iter().map(|o| Opt { value: o.value.clone(), label: o.label.clone(), desc: o.description.clone().filter(|d| !d.is_empty()), emoji: o.emoji.as_ref().and_then(|e| e.id) }).collect(),
    }
}

/// The form while it is open, drawn after the page (`ui::show_modals`).
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some(mut d) = cx.state.chat.components.modal.draft.take() else { return };
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    // Discord took the submit and the app said nothing: the form closes, as it does without news.
    match d.answer_left() {
        Some(left) if left.is_zero() => return,
        Some(left) => ctx.request_repaint_after(left),
        None => {}
    }
    let busy = d.sending.is_some();
    let n = d.modal.items.len();
    let problems: Vec<Option<String>> = (0..n).map(|i| if d.tried { d.problem(i) } else { None }).collect();
    let title = if d.modal.title.is_empty() { "Form".to_owned() } else { d.modal.title.clone() };
    let salt = egui::Id::unique("rc_app_modal").with(d.modal.id.0);
    let (guild, ch, limit) = (d.guild_id, d.channel_id, d.limit);
    let first = d.modal.items.iter().position(|i| matches!(i, ModalItem::Field(f) if f.kind == mk::TEXT_INPUT));
    let ModalDraft { modal, values, error, tried, .. } = &mut d;
    let resp = dialog_closable(ctx, &theme, "rc_app_modal", 520.0, &title, !busy, |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            for (i, (item, value)) in modal.items.iter().zip(values.iter_mut()).enumerate() {
                let key = salt.with(i);
                match item {
                    ModalItem::Text(t) => {
                        let opts = markdown::MdOpts { guild_id: guild, mentions: &[], id_salt: Id(modal.id.0 ^ ((i as u64 + 1) << 40)), color: None, highlight: &[], bg: None };
                        markdown::render(ui, cx, t, &opts);
                    }
                    ModalItem::Field(f) => {
                        ui.add_space(4.0);
                        field(ui, cx, &pal, f, value, key, (guild, ch, limit), first == Some(i));
                        if let Some(p) = &problems[i] {
                            ui.label(RichText::new(p).size(pal.meta()).color(pal.danger));
                        }
                    }
                }
            }
        });
        if let Some(e) = error.as_deref() {
            callout(ui, &pal, Callout::Danger, e);
        } else if *tried && problems.iter().any(Option::is_some) {
            ui.label(RichText::new("Some fields need your attention.").size(pal.meta()).color(pal.danger));
        }
        let who = if modal.app_name.is_empty() { "the app".to_owned() } else { modal.app_name.clone() };
        ui.add_space(8.0);
        ui.label(RichText::new(format!("This form is sent to {who}. Do not share passwords or other sensitive information.")).size(pal.meta()).color(pal.muted));
        ui.add_space(8.0);
        // Cancel waits with the ×: once sent, Discord's answer is always shown.
        dialog_footer(ui, |ui| {
            if button(ui, &pal, Btn::Primary, if busy { "Sending…" } else { "Submit" }, !busy).clicked() {
                return Some(true);
            }
            button(ui, &pal, Btn::Ghost, "Cancel", !busy).clicked().then_some(false)
        })
    });
    match resp.inner {
        Some(true) => submit(cx, &mut d),
        Some(false) => return,
        None if resp.should_close() && !busy => return,
        None => {}
    }
    cx.state.chat.components.modal.draft = Some(d);
}

/// Submit was clicked: the first field that is not right is shown, else the one request goes out.
fn submit(cx: &mut UiCx<'_>, d: &mut ModalDraft) {
    d.tried = true;
    d.error = None;
    if d.first_problem().is_some() {
        return;
    }
    let session_id = cx.state.rpc.session_id.clone();
    if session_id.is_empty() {
        d.error = Some("Not connected".into());
        return;
    }
    let nonce = super::composer::new_nonce();
    let body = d.body(&session_id, &nonce);
    d.sending = Some(nonce.clone());
    let files = d.files();
    cx.cmd.send(Command::Chat(ChatCommand::ModalSubmit { nonce, channel_id: d.channel_id, body, files }));
}

/// Label, description and the input of one field.
#[allow(clippy::too_many_arguments)]
fn field(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, f: &ModalField, value: &mut FieldValue, key: egui::Id, (guild, ch, limit): (Option<Id>, Id, u64), focus: bool) {
    // A lone check box carries its label itself.
    if f.kind != mk::CHECKBOX {
        let mut job = egui::text::LayoutJob::default();
        job.append(&f.label, 0.0, egui::TextFormat::simple(FontId::new(pal.ui(), crate::theme::medium_family()), pal.text));
        if f.required && !f.label.is_empty() {
            job.append(" *", 0.0, egui::TextFormat::simple(FontId::proportional(pal.ui()), pal.danger));
        }
        if !f.label.is_empty() {
            ui.label(job);
        }
        if let Some(d) = &f.description {
            ui.label(RichText::new(d).size(pal.meta()).color(pal.muted));
        }
    }
    match (f.kind, value) {
        (mk::TEXT_INPUT, FieldValue::Text(t)) => {
            let mut edit = if f.paragraph { TextEdit::multiline(t).desired_rows(4) } else { TextEdit::singleline(t) };
            edit = edit.char_limit(f.max_len).desired_width(f32::INFINITY);
            if let Some(p) = &f.placeholder {
                edit = edit.hint_text(p);
            }
            let r = ui.add(edit.id(key));
            if focus && !ui.data(|d| d.get_temp::<bool>(key.with("focused")).unwrap_or(false)) {
                r.request_focus();
                ui.data_mut(|d| d.insert_temp(key.with("focused"), true));
            }
        }
        (mk::RADIO_GROUP, FieldValue::Picks(p)) => {
            for o in &f.options {
                let on = p.contains(&o.value);
                if choice_row(ui, pal, &o.label, o.description.as_deref().filter(|d| !d.is_empty()), on, true).clicked() {
                    *p = vec![o.value.clone()];
                }
            }
        }
        (mk::CHECKBOX_GROUP, FieldValue::Picks(p)) => {
            for o in &f.options {
                let on = p.contains(&o.value);
                let room = on || p.len() < f.max;
                if choice_row(ui, pal, &o.label, o.description.as_deref().filter(|d| !d.is_empty()), on, false).on_hover_text(if room { "" } else { "You can choose no more" }).clicked() && room {
                    *p = toggled(p, &o.value, f.max);
                }
            }
        }
        (mk::CHECKBOX, FieldValue::Check(on)) => {
            if choice_row(ui, pal, &f.label, f.description.as_deref(), *on, false).clicked() {
                *on = !*on;
            }
        }
        (mk::FILE_UPLOAD, FieldValue::Files(files)) => files_field(ui, pal, f, files, limit),
        (_, FieldValue::Picks(p)) if f.is_select() => select(ui, cx, pal, f, p, key, guild, ch),
        _ => {}
    }
}

/// An upload field: the files the user picked (each removable), and a button to pick more. Only
/// files chosen in the dialog are ever read; the size limit is the account's for this chat.
fn files_field(ui: &mut egui::Ui, pal: &Pal, f: &ModalField, files: &mut Vec<PickedFile>, limit: u64) {
    let mut remove = None;
    for (i, p) in files.iter().enumerate() {
        // The × sits at the row's right edge; the name takes what is left.
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if vector_button(ui, pal, Icon::Close, "Remove file", 32.0, false, pal.text).clicked() {
                remove = Some(i);
            }
            let color = if p.size > limit { pal.danger } else { pal.text };
            // The name starts at the left edge, in the room the × left.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(format!("{}  ({})", p.name, human_size(p.size))).color(color)).truncate());
            });
        });
    }
    if let Some(i) = remove {
        files.remove(i);
    }
    let room = f.max.saturating_sub(files.len());
    let note_id = ui.scope_id().with(("rc_modal_file_note", &f.custom_id));
    ui.horizontal(|ui| {
        let r = button(ui, pal, Btn::Secondary, if files.is_empty() { "Choose files" } else { "Add files" }, room > 0);
        let r = if room == 0 { r.on_hover_text("That is the most this field takes") } else { r };
        let exts = extensions(&f.file_types);
        if r.clicked() {
            let mut dialog = rfd::FileDialog::new().set_title("Choose files");
            if !exts.is_empty() {
                dialog = dialog.add_filter("Allowed files", &exts);
            }
            let picked = dialog.pick_files();
            let mut refused = Vec::new();
            for path in picked.into_iter().flatten().take(room) {
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                // The dialog's filter can be switched off by the user: check the pick too.
                if !takes(&exts, &name) {
                    refused.push(name);
                } else if !name.is_empty() && !files.iter().any(|p| p.path == path) {
                    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                    files.push(PickedFile { path, name, size });
                }
            }
            let note = (!refused.is_empty()).then(|| format!("{} not added: this field takes {}", refused.join(", "), taken_words(&f.file_types)));
            ui.data_mut(|d| d.insert_temp(note_id, note));
        }
        ui.label(RichText::new(format!("{} of {} files, up to {}", files.len(), f.max, human_size(limit))).size(pal.meta()).color(pal.muted));
    });
    if let Some(Some(note)) = ui.data(|d| d.get_temp::<Option<String>>(note_id)) {
        ui.add(egui::Label::new(RichText::new(note).size(pal.meta()).color(pal.danger)).wrap());
    }
}

/// The extensions (lowercase, no dot) a File Upload takes, as a command's file option reads its
/// `file_types`; empty = any file.
fn extensions(file_types: &[String]) -> Vec<String> {
    crate::api::apps::CommandOption { file_types: file_types.to_vec(), ..Default::default() }.file_exts()
}

/// Whether a file named `name` is one the field takes (`exts` empty = any).
fn takes(exts: &[String], name: &str) -> bool {
    let ext = std::path::Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    exts.is_empty() || exts.contains(&ext)
}

/// "images, .txt": what the field takes, in words.
fn taken_words(file_types: &[String]) -> String {
    let word = |t: &String| match t.as_str() {
        "image" => "images".to_owned(),
        "video" => "videos".to_owned(),
        "audio" => "audio files".to_owned(),
        other => other.to_lowercase(),
    };
    file_types.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// A radio button or a check box with its text: 32 px (44 with a description), the whole row clicks.
fn choice_row(ui: &mut egui::Ui, pal: &Pal, label: &str, desc: Option<&str>, on: bool, radio: bool) -> egui::Response {
    let h = if desc.is_some() { 44.0 } else { 32.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(if radio { egui::Role::RadioButton } else { egui::Role::CheckBox }, ui.is_enabled(), on, label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(rect, pal.radius, pal.tk.hover);
    }
    if resp.has_focus() {
        focus_ring(ui, pal, rect.shrink(4.0), f32::from(pal.radius));
    }
    let box_ = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0));
    if radio {
        paint_radio(p, pal, box_, on);
    } else {
        paint_checkbox(p, &pal.tk, box_, on, 4.0);
    }
    let x = rect.left() + 32.0;
    let width = rect.right() - x - 8.0;
    let g = p.layout(label.to_owned(), FontId::proportional(pal.ui()), pal.text, width);
    let top = if desc.is_some() { rect.top() + 4.0 } else { rect.center().y - g.size().y / 2.0 };
    let below = top + g.size().y;
    p.galley(pos2(x, top), g, pal.text);
    if let Some(d) = desc {
        let g = p.layout(d.to_owned(), FontId::proportional(pal.meta()), pal.muted, width);
        p.galley(pos2(x, below), g, pal.muted);
    }
    resp
}

/// A menu field: a drop-down of strings, people, roles or channels; several values when the field takes more.
#[allow(clippy::too_many_arguments)]
fn select(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, f: &ModalField, chosen: &mut Vec<String>, key: egui::Id, guild: Option<Id>, ch: Id) {
    let opts = options_of(cx.state, f, guild, ch);
    let multi = f.max > 1;
    // An entity not loaded (a default of the app) shows its id rather than nothing.
    let names: Vec<&str> = chosen.iter().filter_map(|v| opts.iter().find(|o| &o.value == v).map(|o| o.label.as_str()).or((f.kind != mk::STRING_SELECT).then_some(v.as_str()))).collect();
    let text: egui::WidgetText = if names.is_empty() { RichText::new(f.placeholder.clone().unwrap_or_else(|| "Make a selection".into())).color(pal.muted).into() } else { RichText::new(names.join(", ")).color(pal.text).into() };
    let search_id = key.with("search");
    let mut typed = String::new();
    egui::ComboBox::from_id_salt(key)
        .width(MENU_W.min(ui.available_width()))
        .selected_text(text)
        .icon(super::user_settings::combo_icon)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(240.0);
            let mut q: String = if opts.len() > SEARCHABLE { ui.data(|d| d.get_temp(search_id)).unwrap_or_default() } else { String::new() };
            if opts.len() > SEARCHABLE {
                ui.add(TextEdit::singleline(&mut q).hint_text("Search").desired_width(f32::INFINITY));
                ui.data_mut(|d| d.insert_temp(search_id, q.clone()));
            }
            let q = q.trim().to_lowercase();
            typed.clone_from(&q);
            egui::ScrollArea::vertical().max_height(280.0).auto_shrink([true, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for o in opts.iter().filter(|o| q.is_empty() || o.label.to_lowercase().contains(&q)).take(LISTED) {
                    let on = chosen.contains(&o.value);
                    let room = on || !multi || chosen.len() < f.max;
                    if option_row(ui, cx.images, pal, o, on, multi, room).clicked() && room {
                        *chosen = toggled(chosen, &o.value, f.max);
                        if !multi {
                            ui.close();
                        }
                    }
                }
                if opts.is_empty() {
                    ui.label(RichText::new("Nothing to choose from").color(pal.muted));
                }
            });
        });
    // Beyond the loaded members: op 8 on the user's own typing, once per text.
    if let Some(g) = guild.filter(|_| matches!(f.kind, mk::USER_SELECT | mk::MENTIONABLE_SELECT) && !typed.is_empty()) {
        let asked = key.with("asked");
        if ui.data(|d| d.get_temp::<String>(asked)).as_deref() != Some(typed.as_str()) {
            if cx.state.need_member_search(g, &typed, 25) {
                cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id: g, query: typed.clone(), limit: 25 }));
            }
            ui.data_mut(|d| d.insert_temp(asked, typed.clone()));
        }
    }
}

/// `RUSTCORD_OPEN=modal:app`, `modal:app-more` or `modal:app-tried` (Submit pressed on the empty form) (offline only): a sample form in the open channel.
pub fn demo(state: &mut AppState, name: &str) {
    let more = name == "app-more";
    use serde_json::json;
    if !crate::config::offline_mode() {
        return;
    }
    let opts = |names: &[&str]| names.iter().map(|n| json!({"label": n, "value": n.to_lowercase(), "description": if *n == "Voice" { "Calls and streams" } else { "" }})).collect::<Vec<_>>();
    let field = |label: &str, desc: Option<&str>, c: serde_json::Value| json!({"type": 18, "label": label, "description": desc, "component": c});
    let components = if name == "app-files" {
        vec![
            json!({"type": 10, "content": "Attach what helps. Only the files you choose here are sent."}),
            field("Files", Some("Up to three"), json!({"type": 19, "custom_id": "files", "max_values": 3, "min_values": 1})),
            field("Anything else", None, json!({"type": 4, "custom_id": "note", "style": 2, "required": false})),
        ]
    } else if more {
        vec![
            field("Steps to reproduce", Some("What did you click?"), json!({"type": 4, "custom_id": "steps", "style": 2, "required": false, "max_length": 500, "placeholder": "First I opened settings"})),
            field("Area", None, json!({"type": 3, "custom_id": "area", "placeholder": "Pick an area", "options": opts(&["Chat", "Voice", "Settings"])})),
            field("Who looks at it", None, json!({"type": 6, "custom_id": "role", "required": false, "placeholder": "Pick a role"})),
            field("Where it happened", None, json!({"type": 8, "custom_id": "chan", "required": false, "channel_types": [0]})),
            field("Send my client version too", Some("Helps the developers"), json!({"type": 23, "custom_id": "version", "default": true})),
        ]
    } else {
        vec![
            json!({"type": 10, "content": "Tell us **what** broke. The app only sees what you type here."}),
            field("Summary", Some("One line"), json!({"type": 4, "custom_id": "sum", "style": 1, "max_length": 80, "min_length": 5, "placeholder": "What happened"})),
            field("Reported by", None, json!({"type": 5, "custom_id": "who", "required": false, "placeholder": "Pick a person"})),
            field("How bad is it", None, json!({"type": 21, "custom_id": "sev", "options": opts(&["Minor", "Annoying", "Blocking"])})),
            field("Affects", None, json!({"type": 22, "custom_id": "aff", "required": false, "max_values": 2, "options": opts(&["Chat", "Voice", "Settings"])})),
        ]
    };
    let raw = json!({"id": "7700000000000000001", "application_id": "7700000000000000002", "title": "Report a bug", "custom_id": "bug", "components": components});
    if let (Some(m), Some(ch)) = (crate::model::AppModal::parse(&raw), state.selected_channel) {
        let guild = state.channels.get(&ch).and_then(|c| c.guild_id);
        let mut d = ModalDraft::new(m, guild, ch, state.upload_limit(ch));
        d.tried = name == "app-tried" || name == "app-files";
        if name == "app-files" {
            let picked = |n: &str, size| PickedFile { path: n.into(), name: n.into(), size };
            d.values[1] = FieldValue::Files(vec![picked("crash-log.txt", 48_213), picked("recording-of-the-crash-with-a-long-name.mp4", 64 << 20)]);
        }
        state.chat.components.modal.draft = Some(d);
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;

    #[test]
    fn a_file_field_takes_what_its_file_types_say() {
        let exts = extensions(&["image".to_owned(), ".TXT".to_owned()]);
        assert!(takes(&exts, "photo.PNG") && takes(&exts, "notes.txt") && !takes(&exts, "clip.mp4") && !takes(&exts, "noext"));
        assert!(takes(&extensions(&[]), "anything.bin"), "no file_types: any file");
        assert_eq!(taken_words(&["image".to_owned(), ".TXT".to_owned(), "audio".to_owned()]), "images, .txt, audio files");
    }
}
