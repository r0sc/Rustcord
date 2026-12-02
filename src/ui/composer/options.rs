//! The option fields of a picked slash command, in a card above the input: one row per option
//! with its name and a field that fits its kind. Text and numbers are typed; fixed choices and
//! true / false are a dropdown; members, roles, channels and mentionables are found by name in a
//! list (the same lists as `@` and `#` in the box); options the app suggests for ask the app while
//! I type, after a pause. Enter in a field runs the command (or takes the highlighted
//! suggestion), Esc goes back to the box. A field that is wrong says why under itself, empty
//! required ones once Enter was pressed.
//! OWNERSHIP: composer engineer.

use crate::backend::{check_all, option_kind as kind, ChatCommand, Command, CommandOption, Entry, OptionValue, RunCommand, UploadFile, UploadSource};
use crate::model::Id;
use crate::state::chat::ChosenCommand;
use crate::ui::messages::Pal;
use crate::ui::{autocomplete, UiCx};
use egui::{pos2, vec2, Align2, Color32, FontId, Frame, Key, KeyboardShortcut, Margin, Modifiers, Order, ScrollArea, Sense, Stroke, TextEdit};
use serde_json::Value;

/// The width of the name column.
const LABEL_W: f32 = 120.0;
/// The card scrolls past this height (a command may have 25 options).
const MAX_H: f32 = 220.0;
const SUG_ROW: f32 = 28.0;
/// Suggestions listed at most.
const MAX_SUGGESTIONS: usize = 8;
/// A pause in typing before the app is asked for suggestions (Discord's own client waits about
/// as long).
const ASK_AFTER: f64 = 0.3;
/// How often a waiting question looks again while an earlier one is still out (s).
const RECHECK: f64 = 0.5;

/// The text field of option `i` in `ch`'s box (also where focus goes after picking the command).
pub(super) fn field_id(ch: Id, i: usize) -> egui::Id {
    egui::Id::unique(("rc_slash_opt", ch.0, i))
}

/// What the user did in the card this pass.
#[derive(Default)]
pub(super) struct Out {
    /// Enter in a field.
    pub run: bool,
    /// Esc in a field: back to the box.
    pub back: bool,
}

/// One suggestion row.
struct Sug {
    label: String,
    detail: String,
    /// What the field shows once picked.
    text: String,
    value: Value,
    color: Option<Color32>,
}

/// A request for suggestions waiting for a pause in typing: when the user last typed.
#[derive(Clone)]
struct Waiting {
    at: f64,
}

/// What a waiting suggestion request does this pass.
#[derive(Debug, PartialEq)]
enum Due {
    /// Nothing to ask any more: the field lost the focus, is empty or was asked as it is.
    Drop,
    /// Look again in this many seconds.
    Wait(f64),
    /// Ask the app now.
    Ask,
}

/// Whether the app is asked: only while the user is in that field with text it has not been asked
/// about, after a pause in typing, and never while an earlier request is still out.
fn due(now: f64, typed_at: f64, focused: bool, in_flight: bool, text: &str, asked: Option<&str>) -> Due {
    if !focused || text.trim().is_empty() || asked == Some(text) {
        return Due::Drop;
    }
    let left = typed_at + ASK_AFTER - now;
    if left > 0.0 {
        Due::Wait(left)
    } else if in_flight {
        Due::Wait(RECHECK)
    } else {
        Due::Ask
    }
}

fn hint(o: &CommandOption) -> String {
    if !o.description.is_empty() {
        return o.description.clone();
    }
    match o.kind {
        kind::USER => "Member",
        kind::ROLE => "Role",
        kind::CHANNEL => "Channel",
        kind::MENTIONABLE => "Member or role",
        kind::INTEGER => "Whole number",
        kind::NUMBER => "Number",
        _ => "Text",
    }
    .to_owned()
}

fn id_of(wire: &str) -> Option<Id> {
    wire.trim_matches(['<', '>', '@', '#', '&']).parse().ok().map(Id)
}

/// Members, roles or channels of this box matching the typed text, as the option's kind allows.
fn object_rows(cx: &UiCx<'_>, ch: Id, guild_id: Option<Id>, o: &CommandOption, text: &str) -> Vec<Sug> {
    let q = text.trim().trim_start_matches(['@', '#']).to_lowercase();
    let mut out = Vec::new();
    if matches!(o.kind, kind::USER | kind::MENTIONABLE) {
        for r in autocomplete::suggest(cx.state, ch, &format!("@{q}"), &|_| false) {
            let Some(w) = r.wire.as_deref().filter(|w| w.starts_with("<@") && !w.starts_with("<@&")) else { continue };
            if let Some(id) = id_of(w) {
                out.push(Sug { label: r.label.clone(), detail: r.detail.clone(), text: r.insert.trim().to_owned(), value: Value::String(id.0.to_string()), color: r.color });
            }
        }
    }
    if matches!(o.kind, kind::ROLE | kind::MENTIONABLE)
        && let Some(g) = guild_id.and_then(|g| cx.state.guild(g))
    {
        for r in g.roles.iter().filter(|r| r.id != g.id && r.name.to_lowercase().contains(&q)) {
            out.push(Sug {
                label: format!("@{}", r.name),
                detail: "Role".into(),
                text: format!("@{}", r.name),
                value: Value::String(r.id.0.to_string()),
                color: (r.color != 0).then(|| crate::ui::rgb(r.color)),
            });
        }
    }
    if o.kind == kind::CHANNEL {
        for r in autocomplete::suggest(cx.state, ch, &format!("#{q}"), &|_| false) {
            let Some(id) = r.wire.as_deref().filter(|w| w.starts_with("<#")).and_then(id_of) else { continue };
            let k = cx.state.channels.get(&id).map(|c| c.kind);
            if o.channel_types.is_empty() || k.is_some_and(|k| o.channel_types.contains(&k)) {
                out.push(Sug { label: r.label.clone(), detail: r.detail.clone(), text: r.insert.trim().to_owned(), value: Value::String(id.0.to_string()), color: None });
            }
        }
    }
    out.truncate(MAX_SUGGESTIONS);
    out
}

/// The app's latest suggestions for option `i`.
fn app_rows(cx: &UiCx<'_>, ch: Id, i: usize) -> Vec<Sug> {
    let Some(s) = cx.state.chat.commands.suggestions.get(&ch).filter(|s| s.option == i) else { return Vec::new() };
    s.choices.iter().take(MAX_SUGGESTIONS).map(|(name, value)| Sug { label: name.clone(), detail: String::new(), text: name.clone(), value: value.clone(), color: None }).collect()
}

/// Op 8 for a member name not in the cache, once per text (the user's own typing).
fn search_members(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, query: &str) {
    let id = egui::Id::unique("rc_slash_member_search");
    let key = (guild_id, query.trim().to_lowercase());
    if key.1.is_empty() || ctx.data(|d| d.get_temp::<(Id, String)>(id)).as_ref() == Some(&key) {
        return;
    }
    if cx.state.need_member_search(guild_id, &key.1, autocomplete::SEARCH_LIMIT) {
        cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id, query: key.1.clone(), limit: autocomplete::SEARCH_LIMIT }));
    }
    ctx.data_mut(|d| d.insert_temp(id, key));
}

/// Asks the app for suggestions for option `i`: the other fields' valid values plus the typed
/// text, as a type 4 interaction. One request per call.
fn ask_app(cx: &mut UiCx<'_>, ch: Id, guild_id: Option<Id>, c: &ChosenCommand, entries: &[Entry], i: usize) {
    let session_id = cx.state.rpc.session_id.clone();
    if session_id.is_empty() {
        return;
    }
    let results = check_all(&c.slash.options, entries, &|id| cx.state.channels.get(&id).map(|c| c.kind));
    let mut options = Vec::new();
    for (j, o) in c.slash.options.iter().enumerate() {
        // A picked file's path never goes to the app while I type.
        if o.kind == kind::ATTACHMENT {
            continue;
        }
        let value = if j == i { Some(Value::String(entries[j].text.clone())) } else { results[j].as_ref().ok().cloned().flatten() };
        if let Some(value) = value {
            options.push(OptionValue { name: o.name.clone(), kind: o.kind, value });
        }
    }
    let nonce = crate::ui::composer::new_nonce();
    let run = RunCommand { guild_id, channel_id: ch, session_id, nonce: nonce.clone(), command: c.slash.clone(), options, focused: Some(c.slash.options[i].name.clone()), target: None };
    cx.cmd.send(Command::Chat(ChatCommand::RunCommand(run)));
    cx.state.asked_suggestions(ch, i, entries[i].text.clone(), nonce);
}

/// The card. `c` is the picked command as the frame started; what the user changes is written
/// back to the state.
pub(super) fn panel(ctx: &egui::Context, ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, guild_id: Option<Id>, c: &ChosenCommand) -> Out {
    let mut out = Out::default();
    if c.slash.options.is_empty() {
        return out;
    }
    let mut entries = c.entries.clone();
    let results = check_all(&c.slash.options, &entries, &|id| cx.state.channels.get(&id).map(|c| c.kind));
    let before = entries.clone();
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 16, top: 6, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ScrollArea::vertical().id_salt(("rc_slash_opts", ch.0)).max_height(MAX_H).auto_shrink([false, true]).show(ui, |ui| {
                for (i, o) in c.slash.options.iter().enumerate() {
                    field_row(ctx, ui, cx, pal, ch, guild_id, c, &mut entries, &results, i, o, &mut out);
                }
            });
        })
        .response
        .rect;
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, pal.tk.rule));
    if entries != before
        && let Some(chosen) = cx.state.chat.commands.chosen.get_mut(&ch)
    {
        chosen.entries = entries;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn field_row(ctx: &egui::Context, ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, guild_id: Option<Id>, c: &ChosenCommand, entries: &mut [Entry], results: &[Result<Option<Value>, String>], i: usize, o: &CommandOption, out: &mut Out) {
    let id = field_id(ch, i);
    // A name still being typed is not wrong yet; the rest says so as soon as it is.
    let typing_name = o.picks_object() && ctx.memory(|m| m.has_focus(id));
    let error = results[i].as_ref().err().filter(|_| c.attempted || (!entries[i].text.trim().is_empty() || entries[i].picked.is_some()) && !typing_name).cloned();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // The name is painted once the field is placed, centred on it.
        let (slot, _) = ui.allocate_exact_size(vec2(LABEL_W, 1.0), Sense::hover());
        let field = ui
            .vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                let rect = if o.kind == kind::ATTACHMENT {
                    file_field(ui, pal, o, &mut entries[i], cx.state.upload_limit(ch))
                } else if !o.choices.is_empty() && !o.autocomplete || o.kind == kind::BOOLEAN {
                    list_field(ui, id, o, &mut entries[i])
                } else {
                    text_field(ctx, ui, cx, pal, ch, guild_id, c, entries, i, o, out)
                };
                if let Some(e) = error {
                    ui.add(egui::Label::new(egui::RichText::new(e).size(pal.meta()).color(pal.danger)).wrap());
                }
                rect
            })
            .inner;
        let name = format!("{}{}", o.shown, if o.required { " *" } else { "" });
        let g = crate::ui::one_line(ui, name, FontId::new(pal.meta(), crate::theme::semibold_family()), pal.text, LABEL_W);
        let at = pos2(slot.left(), field.center().y - g.size().y / 2.0);
        let area = egui::Rect::from_min_size(at, g.size());
        ui.painter().galley(at, g, pal.text);
        if !o.description.is_empty() {
            ui.interact(area, id.with("label"), Sense::hover()).on_hover_text(&o.description);
        }
    });
}

/// A file option: a button that opens the dialog, then the chosen file's name and size with a ×
/// that drops it. Only that one file is ever read, when the command runs.
fn file_field(ui: &mut egui::Ui, pal: &Pal, o: &CommandOption, e: &mut Entry, limit: u64) -> egui::Rect {
    use crate::ui::messages::{button, vector_button, Btn};
    let path = e.picked.as_ref().and_then(Value::as_str).map(std::path::PathBuf::from);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let Some(path) = path else {
            let r = button(ui, pal, Btn::Secondary, "Choose file", true).on_hover_text(format!("Pick a file, up to {}", super::human_size(limit)));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &o.shown));
            if r.clicked()
                && let Some(path) = pick_file(o)
            {
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                if !name.is_empty() {
                    (e.text, e.picked) = (name, Some(Value::String(path.to_string_lossy().into_owned())));
                }
            }
            return;
        };
        // Read once per picked file, not on every frame (a slow network path would stall the UI).
        let size = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(ui.scope_id().with(("file-size", &path)), || std::fs::metadata(&path).map_or(0, |m| m.len())));
        if vector_button(ui, pal, crate::ui::icons::Icon::Close, "Remove the file", 24.0, false, pal.text).clicked() {
            *e = Entry::default();
        }
        let color = if size > limit { pal.danger } else { pal.text };
        ui.add(egui::Label::new(egui::RichText::new(format!("{}  ({})", e.text, super::human_size(size))).color(color)).truncate());
    })
    .response
    .rect
}

/// The file dialog, narrowed to what the option takes.
fn pick_file(o: &CommandOption) -> Option<std::path::PathBuf> {
    let mut d = rfd::FileDialog::new().set_title("Choose a file");
    let exts = o.file_exts();
    if !exts.is_empty() {
        d = d.add_filter("Allowed files", &exts);
    }
    d.pick_file()
}

/// The files of a command's file options, in option order. Each such value (a path until now)
/// becomes the file's number in the request (the attachment id its `attachments` list names), and
/// the file is returned for the upload. `Err` is the words for the user: too many files, one over
/// the limit, one that cannot be read.
pub(super) fn take_files(values: &mut [OptionValue], limit: u64, size_of: impl Fn(&std::path::Path) -> std::io::Result<u64>) -> Result<Vec<UploadFile>, String> {
    let mut files = Vec::new();
    for v in values.iter_mut().filter(|v| v.kind == kind::ATTACHMENT) {
        let Some(path) = v.value.as_str().map(std::path::PathBuf::from) else { continue };
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if files.len() >= crate::api::upload::MAX_FILES {
            return Err(format!("A command takes at most {} files", crate::api::upload::MAX_FILES));
        }
        let size = size_of(&path).map_err(|_| format!("Could not read {name}"))?;
        if size > limit {
            return Err(format!("{name} is over the {} limit", super::human_size(limit)));
        }
        v.value = Value::from(files.len());
        files.push(UploadFile { source: UploadSource::Path(path), filename: name, spoiler: false, description: None });
    }
    Ok(files)
}

/// Fixed choices or true / false.
fn list_field(ui: &mut egui::Ui, id: egui::Id, o: &CommandOption, e: &mut Entry) -> egui::Rect {
    let items: Vec<(String, Value)> = if o.kind == kind::BOOLEAN { vec![("True".into(), Value::Bool(true)), ("False".into(), Value::Bool(false))] } else { o.choices.iter().map(|c| (c.name.clone(), c.value.clone())).collect() };
    let shown = e.picked.as_ref().and_then(|v| items.iter().find(|(_, x)| x == v)).map_or_else(|| "Choose…".to_owned(), |(n, _)| n.clone());
    let r = egui::ComboBox::from_id_salt(id.with("combo")).width(ui.available_width()).selected_text(shown).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
        for (name, value) in &items {
            if ui.selectable_label(e.picked.as_ref() == Some(value), name).clicked() {
                (e.text, e.picked) = (name.clone(), Some(value.clone()));
            }
        }
        if !o.required && ui.selectable_label(false, "None").clicked() {
            *e = Entry::default();
        }
    });
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &o.shown));
    r.response.rect
}

#[allow(clippy::too_many_arguments)]
fn text_field(ctx: &egui::Context, ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, guild_id: Option<Id>, c: &ChosenCommand, entries: &mut [Entry], i: usize, o: &CommandOption, out: &mut Out) -> egui::Rect {
    let id = field_id(ch, i);
    // Offline demo (`RUSTCORD_MSG_DEMO=slash-pick`): the first field keeps the focus for a few passes.
    if i == 0 && ctx.cumulative_pass_nr() < 8 && std::env::var("RUSTCORD_MSG_DEMO").is_ok_and(|v| v.split(',').any(|x| x == "slash-pick")) {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let had_focus = ctx.memory(|m| m.has_focus(id));
    let lists = o.picks_object() || o.autocomplete;
    let sugs = if had_focus && lists && entries[i].picked.is_none() {
        if o.autocomplete { app_rows(cx, ch, i) } else { object_rows(cx, ch, guild_id, o, &entries[i].text) }
    } else {
        Vec::new()
    };
    // Up / Down move the highlight; Enter takes it once the user typed or moved (else Enter runs).
    let sel_id = id.with("sel");
    let (mut sel, mut armed) = ctx.data(|d| d.get_temp::<(usize, bool)>(sel_id)).unwrap_or((0, false));
    sel = sel.min(sugs.len().saturating_sub(1));
    let mut pick = None;
    if !sugs.is_empty() {
        let n = sugs.len();
        ctx.input_mut(|inp| {
            if inp.consume_key(Modifiers::NONE, Key::ArrowDown) {
                (sel, armed) = ((sel + 1) % n, true);
            }
            if inp.consume_key(Modifiers::NONE, Key::ArrowUp) {
                (sel, armed) = ((sel + n - 1) % n, true);
            }
        });
    }
    let e = &mut entries[i];
    let edit = TextEdit::multiline(&mut e.text)
        .id(id)
        .hint_text(hint(o))
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        // Only Shift+Enter inserts a newline; plain Enter runs the command (below).
        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
    let r = ui.add(edit);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &o.shown));
    let typed = r.changed();
    if typed {
        e.picked = None;
        (sel, armed) = (0, !e.text.trim().is_empty());
    }
    let enter = r.has_focus() && ctx.input(|inp| inp.key_pressed(Key::Enter) && !inp.modifiers.shift);
    if enter {
        if !sugs.is_empty() && armed {
            pick = Some(sel);
        } else {
            out.run = true;
        }
    }
    if had_focus && ctx.input(|inp| inp.key_pressed(Key::Escape)) {
        out.back = true;
    }
    if r.has_focus() && !sugs.is_empty() {
        suggestion_popup(ctx, pal, id, r.rect, &sugs, &mut sel, &mut pick);
    }
    ctx.data_mut(|d| d.insert_temp(sel_id, (sel, armed)));
    if let Some(s) = pick.and_then(|k| sugs.get(k)) {
        (e.text, e.picked) = (s.text.clone(), Some(s.value.clone()));
        // Picking moves on to the next option.
        ctx.memory_mut(|m| m.request_focus(field_id(ch, i + 1)));
        ctx.request_repaint();
    }
    // The user's own typing asks for more names, or (after a pause) the app for suggestions.
    if typed && matches!(o.kind, kind::USER | kind::MENTIONABLE) && let Some(g) = guild_id {
        let q = e.text.trim().trim_start_matches('@').to_owned();
        search_members(ctx, cx, g, &q);
    }
    if o.autocomplete {
        let (now, wait_id) = (ctx.input(|inp| inp.time), id.with("wait"));
        if typed {
            ctx.data_mut(|d| d.insert_temp(wait_id, Waiting { at: now }));
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(ASK_AFTER));
        } else if let Some(w) = ctx.data(|d| d.get_temp::<Waiting>(wait_id)) {
            match due(now, w.at, r.has_focus(), cx.state.suggestions_in_flight(ch), entries[i].text.as_str(), cx.state.suggestions_asked(ch, i)) {
                Due::Drop => ctx.data_mut(|d| d.remove::<Waiting>(wait_id)),
                Due::Wait(secs) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(secs)),
                Due::Ask => {
                    ctx.data_mut(|d| d.remove::<Waiting>(wait_id));
                    ask_app(cx, ch, guild_id, c, entries, i);
                }
            }
        }
    }
    r.rect
}

/// The list above the field; a click picks (`pick`), hovering moves the highlight.
fn suggestion_popup(ctx: &egui::Context, pal: &Pal, id: egui::Id, field: egui::Rect, sugs: &[Sug], sel: &mut usize, pick: &mut Option<usize>) {
    let frame = Frame::popup(&ctx.global_style()).fill(pal.tk.raised).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::same(4));
    egui::Area::new(id.with("pop")).order(Order::Foreground).fixed_pos(field.left_top() - vec2(0.0, 4.0)).pivot(Align2::LEFT_BOTTOM).fade_in(false).show(ctx, |ui| {
        crate::ui::motion::own(ctx, ui.layer_id());
        frame.show(ui, |ui| {
            let w = field.width().max(220.0);
            ui.set_width(w);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let moving = ui.input(|i| i.pointer.is_moving());
            for (k, s) in sugs.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, SUG_ROW), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, k == *sel, &s.label));
                if resp.hovered() && moving {
                    *sel = k;
                }
                if resp.clicked() {
                    *pick = Some(k);
                }
                if k == *sel {
                    ui.painter().rect_filled(rect, pal.radius, ui.visuals().widgets.hovered.weak_bg_fill);
                }
                let color = s.color.unwrap_or(pal.text);
                let g = ui.painter().layout_no_wrap(s.label.clone(), FontId::proportional(pal.size), color);
                let x = rect.left() + 8.0;
                let y = rect.center().y - g.size().y / 2.0;
                let end = x + g.size().x;
                ui.painter().galley(pos2(x, y), g, color);
                if !s.detail.is_empty() {
                    let d = ui.painter().layout_no_wrap(s.detail.clone(), FontId::proportional(pal.meta()), pal.muted);
                    ui.painter().galley(pos2((end + 12.0).max(rect.right() - 8.0 - d.size().x), rect.center().y - d.size().y / 2.0), d, pal.muted);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_value(path: &str) -> OptionValue {
        OptionValue { name: "f".into(), kind: kind::ATTACHMENT, value: Value::String(path.into()) }
    }

    #[test]
    fn file_options_become_numbered_uploads_within_the_limit() {
        let size = |p: &std::path::Path| if p.ends_with("gone.png") { Err(std::io::ErrorKind::NotFound.into()) } else { Ok(if p.ends_with("big.mov") { 900 } else { 10 }) };
        let text = OptionValue { name: "why".into(), kind: kind::STRING, value: Value::String("because".into()) };
        let mut v = vec![file_value("/x/one.png"), text.clone(), file_value("/x/two.png")];
        let files = take_files(&mut v, 100, size).unwrap();
        assert_eq!(files.iter().map(|f| f.filename.as_str()).collect::<Vec<_>>(), ["one.png", "two.png"]);
        assert_eq!((v[0].value.clone(), v[1].value.clone(), v[2].value.clone()), (Value::from(0), text.value, Value::from(1)), "numbers in file order; other options untouched");
        assert!(take_files(&mut [file_value("/x/big.mov")], 100, size).unwrap_err().starts_with("big.mov is over the"));
        assert_eq!(take_files(&mut [file_value("/x/gone.png")], 100, size).unwrap_err(), "Could not read gone.png");
        let mut many: Vec<OptionValue> = (0..11).map(|i| file_value(&format!("/x/{i}.png"))).collect();
        assert!(take_files(&mut many, 100, size).unwrap_err().starts_with("A command takes at most"));
        assert!(take_files(&mut [], 100, size).unwrap().is_empty());
    }

    #[test]
    fn the_app_is_asked_after_a_pause_once_and_only_while_the_field_has_the_focus() {
        // Typed at t = 10: 0.3 s of quiet first, as Discord's client waits.
        assert_eq!(ASK_AFTER, 0.3);
        assert!(matches!(due(10.1, 10.0, true, false, "ru", None), Due::Wait(w) if (w - 0.2).abs() < 1e-9));
        assert_eq!(due(10.3, 10.0, true, false, "ru", None), Due::Ask);
        assert_eq!(due(10.0, 10.0, false, false, "ru", None), Due::Drop, "the user left the field");
        assert_eq!(due(11.0, 10.0, true, false, "  ", None), Due::Drop, "nothing typed");
        assert_eq!(due(11.0, 10.0, true, false, "ru", Some("ru")), Due::Drop, "already asked about this text");
        assert_eq!(due(11.0, 10.0, true, false, "rus", Some("ru")), Due::Ask);
    }

    #[test]
    fn a_second_request_waits_for_the_first() {
        assert_eq!(due(11.0, 10.0, true, true, "rus", Some("ru")), Due::Wait(RECHECK));
        assert_eq!(due(11.0, 10.0, true, false, "rus", Some("ru")), Due::Ask, "answered, refused or lost");
    }
}
