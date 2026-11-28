//! The attachment tray of the message box: files from the dialog, drops and pastes are read off the
//! UI thread, shown as cards above the input and sent with the message.
//! OWNERSHIP: composer engineer.

use crate::ui::messages::{channel_prefix, demo, icon_button, small_button, Pal};
use super::{trays_id, ERROR_S};
use crate::theme::bold_family;
use crate::ui::{one_line, UiCx};
use crate::api::upload::MAX_FILES;
use crate::backend::{UploadFile, UploadSource};
use crate::model::Id;
use egui::{pos2, vec2, Align2, Color32, ColorImage, FontId, Frame, Image, Layout, TextEdit, Align, Margin, Order, Rect, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, UiBuilder, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Tray card; its preview is the card minus 56 px (name and size). Short windows get `SMALL_CARD_H`.
pub(super) const CARD: Vec2 = vec2(152.0, 136.0);
pub(super) const SMALL_CARD_H: f32 = 104.0;
/// Margins of the tray row around its cards.
pub(super) const TRAY_PAD_H: f32 = 28.0;
/// Thumbnail texture side (px): sharp at 2x on the 136 px preview, ~100 KB each.
pub(super) const THUMB_PX: u32 = 272;
/// Thumbnails are skipped for images whose decode would allocate more (transient RAM).
pub(super) const THUMB_MAX_ALLOC: u64 = 48 << 20;
/// Longest file name the tray accepts (Discord cuts longer ones).
pub(super) const MAX_NAME: usize = 100;

/// One file waiting in the tray.
#[derive(Clone)]
pub(super) struct PendingFile {
    pub(super) file: UploadFile,
    pub(super) size: u64,
    /// Small preview of an image (freed with the entry).
    pub(super) thumb: Option<TextureHandle>,
}

/// Per-channel tray (temp memory, like the drafts it belongs to).
#[derive(Clone, Default)]
pub(super) struct Tray {
    pub(super) files: Vec<PendingFile>,
    /// Files still being read / encoded off the UI thread.
    pub(super) loading: usize,
    /// Short inline error and the ctx time it hides at.
    pub(super) error: Option<(String, f64)>,
    /// The error is "over the length limit": it offers to send the text as `message.txt`.
    pub(super) over: bool,
}

/// Files prepared off the UI thread: (channel, file or error text).
pub(super) static INBOX: Mutex<Vec<(Id, Result<PendingFile, String>)>> = Mutex::new(Vec::new());

pub(super) enum Job {
    Path(PathBuf),
    Pasted(Arc<ColorImage>),
}


// ---------------------------------------------------------------------------
// Attachments
// ---------------------------------------------------------------------------

/// New files for the tray: finished background jobs, files dropped on the window (with the
/// "Upload to #channel" overlay while hovering) and images pasted while the input (or nothing)
/// has focus. `edit_id` None: the other box (thread panel / chat) takes drops and pastes now.
pub(super) fn collect_files(ctx: &egui::Context, cx: &mut UiCx<'_>, trays: &mut HashMap<Id, Tray>, ch: Id, edit_id: Option<egui::Id>, can_attach: bool, pal: &Pal) {
    let now = ctx.input(|i| i.time);
    drain_prepared(trays, now);
    let Some(edit_id) = edit_id else { return };
    let (hovering, dropped, pasted) = ctx.input(|i| {
        let pasted: Vec<_> = i.events.iter().filter_map(|e| if let egui::Event::PasteImage(img) = e { Some(img.clone()) } else { None }).collect();
        (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>(), pasted)
    });
    let paste_here = ctx.memory(|m| m.focused().is_none_or(|f| f == edit_id));
    let mut jobs: Vec<Job> = dropped.into_iter().map(Job::Path).collect();
    if paste_here {
        jobs.extend(pasted.into_iter().map(Job::Pasted));
    }
    if (hovering || demo("drop")) && can_attach {
        drop_overlay(ctx, pal, &format!("Upload to {}{}", channel_prefix(cx.state.channels.get(&ch).map_or(0, |c| c.kind)), cx.state.channel_name(ch)));
    }
    if jobs.is_empty() {
        return;
    }
    let tray = trays.entry(ch).or_default();
    if !can_attach {
        tray.error = Some(("You can't upload files here".into(), now + ERROR_S));
        return;
    }
    add_jobs(ctx, tray, ch, jobs, cx.state.upload_limit(ch));
}

/// Files for a form outside the box (forum.rs New Post), kept under `key` like a channel's
/// tray: the cards (preview, spoiler, alt text, remove), an inline error and "Upload a File".
pub(in crate::ui) fn form_files(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, key: Id) {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let mut trays: HashMap<Id, Tray> = ctx.data_mut(|d| d.remove_temp(trays_id())).unwrap_or_default();
    drain_prepared(&mut trays, now);
    let mut tray = trays.remove(&key).unwrap_or_default();
    if tray.error.as_ref().is_some_and(|(_, until)| *until <= now) {
        tray.error = None;
    }
    if let Some((err, until)) = &tray.error {
        ui.label(RichText::new(err).size(pal.meta()).color(pal.danger));
        ctx.request_repaint_after(Duration::from_secs_f64(until - now));
    }
    if !tray.files.is_empty() || tray.loading > 0 {
        tray_row(ui, pal, &mut tray, key, SMALL_CARD_H);
    }
    if small_button(ui, pal, "📎 Upload a File", pal.text).clicked()
        && let Some(paths) = rfd::FileDialog::new().set_title("Upload a file").pick_files()
    {
        let limit = cx.state.upload_limit(key);
        add_jobs(&ctx, &mut tray, key, paths.into_iter().map(Job::Path).collect(), limit);
    }
    trays.insert(key, tray);
    ctx.data_mut(|d| d.insert_temp(trays_id(), trays));
}

/// The files `form_files` holds for `key` (cheap handles) and whether some are still loading.
pub(in crate::ui) fn form_file_list(ctx: &egui::Context, key: Id) -> (Vec<UploadFile>, bool) {
    ctx.data(|d| d.get_temp::<HashMap<Id, Tray>>(trays_id()))
        .and_then(|mut t| t.remove(&key))
        .map_or((Vec::new(), false), |t| (t.files.into_iter().map(|f| f.file).collect(), t.loading > 0))
}

/// Drops the files (and previews) `form_files` holds for `key`.
pub(in crate::ui) fn clear_form_files(ctx: &egui::Context, key: Id) {
    ctx.data_mut(|d| {
        if let Some(t) = d.get_temp_mut_or_default::<HashMap<Id, Tray>>(trays_id()).get_mut(&key) {
            (t.files, t.error) = (Vec::new(), None);
        }
    });
}

/// Moves files prepared off the UI thread into their trays.
pub(super) fn drain_prepared(trays: &mut HashMap<Id, Tray>, now: f64) {
    let done = std::mem::take(&mut *INBOX.lock().unwrap_or_else(|e| e.into_inner()));
    for (c, file) in done {
        let t = trays.entry(c).or_default();
        t.loading = t.loading.saturating_sub(1);
        match file {
            Ok(f) => t.files.push(f),
            Err(e) => t.error = Some((e, now + ERROR_S)),
        }
    }
}

/// Starts preparing up to the free slots of `tray`; the rest is refused with an error.
pub(super) fn add_jobs(ctx: &egui::Context, tray: &mut Tray, ch: Id, jobs: Vec<Job>, limit: u64) {
    let room = MAX_FILES.saturating_sub(tray.files.len() + tray.loading);
    if jobs.len() > room {
        tray.error = Some((format!("Up to {MAX_FILES} files per message"), ctx.input(|i| i.time) + ERROR_S));
    }
    for job in jobs.into_iter().take(room) {
        tray.loading += 1;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // One preparation at a time: parallel full decodes would spike RAM far past the budget.
            static PREP: Mutex<()> = Mutex::new(());
            let _one = PREP.lock().unwrap_or_else(|e| e.into_inner());
            let file = match job {
                Job::Path(p) => from_path(&ctx, p, limit),
                Job::Pasted(img) => from_paste(&ctx, &img, limit),
            };
            INBOX.lock().unwrap_or_else(|e| e.into_inner()).push((ch, file));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }
}

pub(super) fn check_size(name: &str, size: u64, limit: u64) -> Result<(), String> {
    if size > limit { Err(format!("{name} is over the {} limit", human_size(limit))) } else { Ok(()) }
}

/// A file on disk: size check and, for images, a thumbnail (off the UI thread).
pub(super) fn from_path(ctx: &egui::Context, path: PathBuf, limit: u64) -> Result<PendingFile, String> {
    let name = path.file_name().map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
    let meta = std::fs::metadata(&path).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is not a file"));
    }
    check_size(&name, meta.len(), limit)?;
    let thumb = image::ImageReader::open(&path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|mut r| {
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(THUMB_MAX_ALLOC);
            r.limits(limits);
            r.decode().ok()
        })
        .map(|img| thumbnail(ctx, &name, &img));
    let file = UploadFile { source: UploadSource::Path(path), filename: name, spoiler: false, description: None };
    Ok(PendingFile { file, size: meta.len(), thumb })
}

/// A pasted clipboard image as `image.png` (encoded in memory, off the UI thread).
pub(super) fn from_paste(ctx: &egui::Context, img: &ColorImage, limit: u64) -> Result<PendingFile, String> {
    let name = "image.png";
    let [w, h] = img.size;
    // Above 8K: refused before the RGBA copy and PNG encode below (transient RAM).
    if w * h > 7680 * 4320 {
        return Err("The pasted image is too large".into());
    }
    let rgba = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, rgba).ok_or("The pasted image is unreadable")?;
    let mut png = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    let png = png.into_inner();
    let size = png.len() as u64;
    check_size(name, size, limit)?;
    let thumb = thumbnail(ctx, name, &image::DynamicImage::ImageRgba8(buf));
    let file = UploadFile { source: UploadSource::Bytes(png.into()), filename: name.into(), spoiler: false, description: None };
    Ok(PendingFile { file, size, thumb: Some(thumb) })
}

pub(super) fn thumbnail(ctx: &egui::Context, name: &str, img: &image::DynamicImage) -> TextureHandle {
    // `thumbnail` also scales up; small images stay as they are.
    let t = if img.width().max(img.height()) > THUMB_PX { img.thumbnail(THUMB_PX, THUMB_PX).to_rgba8() } else { img.to_rgba8() };
    let image = ColorImage::from_rgba_unmultiplied([t.width() as usize, t.height() as usize], t.as_raw());
    ctx.load_texture(format!("rc_tray/{name}"), image, TextureOptions::LINEAR)
}

/// "1.5 MB", "20 MB", "340 KB", "12 B" (binary units, as Discord's limits).
pub(in crate::ui) fn human_size(bytes: u64) -> String {
    let (mut v, mut unit) = (bytes as f64, "B");
    for u in ["KB", "MB", "GB"] {
        if v < 1024.0 {
            break;
        }
        (v, unit) = (v / 1024.0, u);
    }
    if unit == "B" {
        return format!("{bytes} B");
    }
    let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {unit}", s.trim_end_matches(".0"))
}

/// Full-window drop target while files are dragged over it.
pub(super) fn drop_overlay(ctx: &egui::Context, pal: &Pal, title: &str) {
    let screen = ctx.content_rect();
    egui::Area::new(trays_id().with("drop")).order(Order::Foreground).fixed_pos(screen.min).interactable(false).show(ctx, |ui| {
        crate::ui::motion::own(ctx, ui.layer_id());
        let p = ui.painter();
        p.rect_filled(screen, 0, Color32::from_black_alpha(170));
        let card = Rect::from_center_size(screen.center(), vec2(320.0, 168.0));
        // A raised card (E3) with the drop zone outlined inside it.
        let fill = pal.tk.raised;
        p.rect(card, pal.modal_radius(), fill, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside);
        p.rect_stroke(card.shrink(8.0), pal.card_radius().saturating_sub(4), Stroke::new(2.0, pal.tk.edge), egui::StrokeKind::Inside);
        crate::ui::icons::paint(p, crate::ui::icons::Icon::File, Rect::from_center_size(card.center() - vec2(0.0, 22.0), Vec2::splat(48.0)), pal.muted, fill);
        p.text(card.center() + vec2(0.0, 30.0), Align2::CENTER_CENTER, title, FontId::new(pal.title(), crate::theme::semibold_family()), pal.text);
    });
}

/// The tray: one card per file (preview or file glyph, name, size; spoiler, name and alt text and
/// remove on its corner), placeholders for files still being prepared. `card_h`: `CARD.y`, or
/// `SMALL_CARD_H` in short windows.
pub(super) fn tray_row(ui: &mut egui::Ui, pal: &Pal, tray: &mut Tray, ch: Id, card_h: f32) {
    let size = vec2(CARD.x, card_h);
    let top = if card_h < CARD.y { 12 } else { 16 };
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 16, top, bottom: 12 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::horizontal().id_salt(("rc_tray", ch.0)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    let mut remove = None;
                    for (i, f) in tray.files.iter_mut().enumerate() {
                        if file_card(ui, pal, f, i, size) {
                            remove = Some(i);
                        }
                    }
                    for _ in 0..tray.loading {
                        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                        ui.painter().rect_filled(r, pal.radius, pal.bg);
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, "…", FontId::proportional(20.0), pal.muted);
                    }
                    if let Some(i) = remove {
                        tray.files.remove(i);
                        ui.ctx().request_repaint();
                    }
                });
            });
        })
        .response
        .rect;
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, pal.tk.rule));
}

/// One tray card of `size`; true when its remove button was clicked.
pub(super) fn file_card(ui: &mut egui::Ui, pal: &Pal, f: &mut PendingFile, i: usize, size: Vec2) -> bool {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let p = ui.painter().clone();
    p.rect_filled(rect, pal.radius, pal.bg);
    // Name and size take the card's bottom 56 px.
    let preview = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(rect.width() - 16.0, rect.height() - 56.0));
    match &f.thumb {
        Some(t) => {
            let fit = (preview.size() / t.size_vec2()).min_elem().min(1.0) * t.size_vec2();
            let r = Rect::from_center_size(preview.center(), fit);
            Image::from_texture(t).corner_radius(4).paint_at(ui, r);
            if f.file.spoiler {
                p.rect_filled(r, 4, Color32::from_black_alpha(215));
            }
        }
        None => {
            crate::ui::icons::paint(&p, crate::ui::icons::Icon::File, Rect::from_center_size(preview.center(), Vec2::splat(preview.height().min(48.0))), pal.muted, Color32::TRANSPARENT);
        }
    }
    if f.file.spoiler {
        let g = p.layout_no_wrap("Spoiler".into(), FontId::new(pal.meta(), crate::theme::semibold_family()), Color32::WHITE);
        let pill = Rect::from_center_size(preview.center(), g.size() + vec2(16.0, 8.0));
        p.rect_filled(pill, pill.height() / 2.0, Color32::from_black_alpha(160));
        p.galley(pill.center() - g.size() / 2.0, g, Color32::WHITE);
    }
    let x = rect.left() + 8.0;
    let w = rect.width() - 16.0;
    let name = one_line(ui, f.file.filename.clone(), FontId::new(pal.meta(), bold_family()), pal.text, w);
    let name_y = preview.bottom() + 6.0;
    p.galley(pos2(x, name_y), name.clone(), pal.text);
    p.text(pos2(x, name_y + name.size().y + 2.0), Align2::LEFT_TOP, human_size(f.size), FontId::proportional(pal.meta() - 1.0), pal.muted);

    // Spoiler | alt text | remove, in a small bar over the preview's top-right corner.
    let bar = Rect::from_min_size(pos2(rect.right() - 4.0 - 3.0 * 26.0, rect.top() + 4.0), vec2(3.0 * 26.0, 26.0));
    p.rect_filled(bar, pal.radius, pal.surface);
    p.rect_stroke(bar, pal.radius, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside);
    let mut child = ui.new_child(UiBuilder::new().id_salt(("rc_tray_card", i)).max_rect(bar.shrink(1.0)).layout(Layout::left_to_right(Align::Center)));
    child.spacing_mut().item_spacing.x = 0.0;
    if icon_button(&mut child, pal, "👁", "Mark as spoiler", 24.0, f.file.spoiler, pal.text).clicked() {
        f.file.spoiler = !f.file.spoiler;
    }
    let alt = icon_button(&mut child, pal, "✏", "Edit name and alt text", 24.0, f.file.description.is_some(), pal.text);
    egui::Popup::from_toggle_button_response(&alt).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(260.0);
        // The name as typed lives here while the popup is open (empty keeps the last good name); focus is asked on 3 passes, the first is a hidden sizing pass.
        let name_buf = alt.id.with("name");
        let focus_left = name_buf.with("focus");
        if alt.clicked() {
            ui.data_mut(|d| d.remove::<String>(name_buf));
            ui.data_mut(|d| d.insert_temp(focus_left, 3u8));
        }
        let mut name = ui.data(|d| d.get_temp::<String>(name_buf)).unwrap_or_else(|| f.file.filename.clone());
        ui.label(RichText::new("File name").size(pal.meta()).family(bold_family()).color(pal.muted));
        let name_edit = ui.add(TextEdit::singleline(&mut name).char_limit(MAX_NAME).desired_width(f32::INFINITY).hint_text("File name"));
        super::text_menu::text_menu(ui, &name_edit, &mut name);
        if let Some(n) = ui.data(|d| d.get_temp::<u8>(focus_left)).filter(|n| *n > 0) {
            name_edit.request_focus();
            ui.data_mut(|d| d.insert_temp(focus_left, n - 1));
            ui.ctx().request_repaint();
        }
        if let Some(n) = super::tools::clean_name(&name) {
            f.file.filename = n;
        }
        ui.data_mut(|d| d.insert_temp(name_buf, name));
        ui.add_space(8.0);
        ui.label(RichText::new("Alt text").size(pal.meta()).family(bold_family()).color(pal.muted));
        let mut text = f.file.description.take().unwrap_or_default();
        let edit = ui.add(TextEdit::multiline(&mut text).char_limit(1024).desired_rows(2).desired_width(f32::INFINITY).hint_text("Describe this file"));
        super::text_menu::text_menu(ui, &edit, &mut text);
        f.file.description = (!text.trim().is_empty()).then_some(text);
    });
    // Remove is the danger action: red, not only on hover.
    let remove = icon_button(&mut child, pal, "🗑", "Remove", 24.0, false, pal.danger);
    remove.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_discord() {
        assert_eq!(human_size(12), "12 B");
        assert_eq!(human_size(2048), "2 KB");
        assert_eq!(human_size(348_160), "340 KB");
        assert_eq!(human_size(1_572_864), "1.5 MB");
        assert_eq!(human_size(20 << 20), "20 MB");
        assert_eq!(check_size("a.mp4", 21 << 20, 20 << 20), Err("a.mp4 is over the 20 MB limit".into()));
        assert!(check_size("a.png", 20 << 20, 20 << 20).is_ok());
    }

    #[test]
    fn pasted_and_picked_files_get_size_and_thumbnail() {
        let ctx = egui::Context::default();
        let img = ColorImage::new([40, 20], vec![Color32::RED; 800]);
        let f = from_paste(&ctx, &img, 1 << 20).unwrap();
        let UploadSource::Bytes(png) = &f.file.source else { panic!("pasted images are in memory") };
        assert!(png.starts_with(b"\x89PNG") && f.size == png.len() as u64 && f.file.filename == "image.png");
        assert_eq!(f.thumb.as_ref().map(|t| t.size()), Some([40, 20]), "small images keep their size");
        assert!(from_paste(&ctx, &img, 10).is_err(), "over the limit");

        let dir = std::env::temp_dir().join(format!("rc_composer_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (png_path, txt_path) = (dir.join("red.png"), dir.join("notes.txt"));
        std::fs::write(&png_path, png).unwrap();
        std::fs::write(&txt_path, "hello").unwrap();
        let p = from_path(&ctx, png_path, 1 << 20).unwrap();
        assert!(p.thumb.is_some() && p.size == png.len() as u64 && p.file.filename == "red.png");
        let t = from_path(&ctx, txt_path, 1 << 20).unwrap();
        assert!(t.thumb.is_none() && t.size == 5);
        assert!(from_path(&ctx, dir.clone(), 1 << 20).is_err(), "folders are refused");
        let _ = std::fs::remove_dir_all(dir);
    }
}
