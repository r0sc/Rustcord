//! Text and code attachments: the first lines of the file in a card, in the colours of its
//! language (`markdown::code_job`), with line numbers, Expand (more lines, then a link to the
//! whole file) and Download. The first 64 KiB are read once per file by `net::read_head` (the
//! same host list and cache as images, no token) when its card is drawn. A file that is not text
//! (a NUL byte), too big, spoilered or unreadable stays the plain file chip.

use super::*;
use std::sync::{Arc, Mutex};

/// Bytes read from the start of a file.
const HEAD: usize = 64 << 10;
/// Larger files are not previewed (they stay a chip).
const MAX_FILE: u64 = 8 << 20;
const COLLAPSED: usize = 8;
const EXPANDED: usize = 120;
const WIDTH: f32 = 520.0;
/// Files kept in `SLOTS` (the oldest go first).
const KEPT: usize = 32;

/// File extensions that are text. A `text/*` content type counts too.
const EXTENSIONS: &[&str] = &[
    "txt", "log", "md", "markdown", "rs", "py", "js", "mjs", "ts", "tsx", "jsx", "json", "jsonc", "toml", "yaml", "yml", "ini", "cfg", "conf", "c", "h", "cpp", "cc", "cxx", "hpp",
    "cs", "java", "kt", "go", "rb", "php", "sh", "bash", "zsh", "sql", "lua", "css", "scss", "html", "htm", "xml", "csv", "tsv", "diff", "patch", "swift", "dart", "gradle",
];

/// What the first bytes of a file turned into.
struct Preview {
    text: String,
    /// The file goes on after `text`.
    more: bool,
}

#[derive(Clone)]
enum Slot {
    Loading,
    Ready(Arc<Preview>),
    Failed,
}

static SLOTS: Mutex<Vec<(String, Slot)>> = Mutex::new(Vec::new());

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Whether `a` is a text file worth a preview.
pub(super) fn is_text(a: &Attachment) -> bool {
    let by_type = a.content_type.as_deref().is_some_and(|c| c.starts_with("text/"));
    (by_type || extension(&a.filename).is_some_and(|e| EXTENSIONS.contains(&e.as_str()))) && a.size <= MAX_FILE
}

/// The text of the head of a file, or None for a binary one.
fn decode(head: &[u8], total: u64) -> Option<Preview> {
    if head.contains(&0) {
        return None;
    }
    Some(Preview { text: String::from_utf8_lossy(head).into_owned(), more: total > head.len() as u64 })
}

/// The first `n` lines of `text` (without the final newline) and whether lines follow.
fn first_lines(text: &str, n: usize) -> (&str, bool) {
    let mut at = 0;
    for _ in 0..n {
        match text[at..].find('\n') {
            Some(p) => at += p + 1,
            None => return (text.trim_end_matches(['\n', '\r']), false),
        }
    }
    (text[..at].trim_end_matches(['\n', '\r']), at < text.trim_end_matches(['\n', '\r']).len())
}

fn slot_of(ctx: &egui::Context, url: &str) -> Slot {
    let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = slots.iter().find(|(u, _)| u == url) {
        return s.clone();
    }
    if slots.len() >= KEPT {
        slots.remove(0);
    }
    let (ctx, key) = (ctx.clone(), url.to_owned());
    let started = crate::media::net::read_head(url.to_owned(), HEAD, move |r| {
        let slot = match r.ok().and_then(|(head, total)| decode(&head, total)) {
            Some(p) => Slot::Ready(Arc::new(p)),
            None => Slot::Failed,
        };
        if let Some(e) = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|(u, _)| *u == key) {
            e.1 = slot;
        }
        ctx.request_repaint();
    });
    let slot = if started { Slot::Loading } else { Slot::Failed };
    slots.push((url.to_owned(), slot.clone()));
    slot
}

/// The card for `a`; false when the file is not previewed (the caller draws the chip).
pub(super) fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, i: usize, a: &Attachment) -> bool {
    if !is_text(a) || a.is_spoiler() || !markdown::is_web_scheme(&a.url) {
        return false;
    }
    let preview = match slot_of(ui.ctx(), &a.url) {
        Slot::Failed => return false,
        Slot::Loading => None,
        Slot::Ready(p) => Some(p),
    };
    let pal = lc.pal;
    let open_id = ui.make_persistent_id(("rc_text_file_open", msg.id, i));
    let open: bool = ui.ctx().data(|d| d.get_temp(open_id)).unwrap_or(false);
    let mut toggle = false;
    Frame::new().fill(pal.surface).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).show(ui, |ui| {
        ui.set_width(ui.available_width().min(WIDTH));
        // Header: icon, name, size, Download.
        Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                icons::paint(ui.painter(), Icon::File, r, pal.muted, pal.surface);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_max_width(ui.available_width() - 36.0);
                    ui.add(Label::new(RichText::new(&a.filename).color(pal.text)).truncate());
                    ui.add(Label::new(RichText::new(human_size(a.size)).size(pal.meta()).color(pal.muted)).selectable(false));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, &pal, Icon::Download, "Download").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&a.url));
                    }
                });
            });
        });
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0, pal.tk.rule);
        let code_bg = ui.visuals().extreme_bg_color;
        let r = pal.card_radius().saturating_sub(1);
        Frame::new().fill(code_bg).corner_radius(CornerRadius { nw: 0, ne: 0, sw: r, se: r }).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some(p) = &preview else {
                ui.add(Label::new(RichText::new("Loading preview…").size(pal.meta()).color(pal.muted)).selectable(false));
                return;
            };
            let (shown, more_lines) = first_lines(&p.text, if open { EXPANDED } else { COLLAPSED });
            let font = FontId::new(pal.size * 0.9, egui::FontFamily::Monospace);
            let ext = extension(&a.filename).unwrap_or_default();
            ScrollArea::horizontal().id_salt(("rc_text_file", msg.id, i)).auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let count = shown.lines().count().max(1);
                    let gutter: String = (1..=count).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
                    ui.add(Label::new(RichText::new(gutter).font(font.clone()).color(crate::theme::readable_on(pal.muted, code_bg))).selectable(false));
                    ui.add_space(8.0);
                    ui.add(Label::new(markdown::code_job(cx.theme, code_bg, &ext, shown, font.clone())).extend());
                });
            });
            // Footer: Expand / Collapse and the way to the rest of the file.
            let can_expand = !open && more_lines;
            if can_expand || open || more_lines || p.more {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if can_expand && link_button(ui, &pal, "Expand", "Show more lines").clicked() {
                        toggle = true;
                    }
                    if open && link_button(ui, &pal, "Collapse", "Show fewer lines").clicked() {
                        toggle = true;
                    }
                    if (open || !more_lines) && (more_lines || p.more) && link_button(ui, &pal, "View whole file", "Open the file in the browser").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&a.url));
                    }
                });
            }
        });
    });
    if toggle {
        ui.ctx().data_mut(|d| d.insert_temp(open_id, !open));
    }
    true
}

/// A 24 px icon button with a tooltip and an accessible name.
fn icon_button(ui: &mut egui::Ui, pal: &Pal, icon: Icon, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.hover);
    }
    icons::paint(ui.painter(), icon, Rect::from_center_size(rect.center(), Vec2::splat(18.0)), if resp.hovered() { pal.text } else { pal.muted }, pal.surface);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand)
}

/// A link-coloured text button (focusable, with a tooltip).
fn link_button(ui: &mut egui::Ui, pal: &Pal, text: &str, tip: &str) -> egui::Response {
    let r = ui.add(Label::new(RichText::new(text).size(pal.meta()).color(pal.link)).selectable(false).sense(Sense::click()));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    if r.has_focus() {
        focus_ring(ui, pal, r.rect.expand(2.0), 3.0);
    }
    r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(name: &str, ct: Option<&str>, size: u64) -> Attachment {
        Attachment { filename: name.into(), content_type: ct.map(str::to_owned), size, ..Default::default() }
    }

    #[test]
    fn text_files_are_told_by_extension_or_type() {
        assert!(is_text(&att("main.RS", None, 10)));
        assert!(is_text(&att("notes", Some("text/plain; charset=utf-8"), 10)));
        assert!(is_text(&att("a.b.json", Some("application/json"), 10)));
        assert!(!is_text(&att("photo.png", Some("image/png"), 10)));
        assert!(!is_text(&att("archive.zip", None, 10)));
        assert!(!is_text(&att(".env", None, 10)), "a dot file is no extension");
        assert!(!is_text(&att("big.log", None, MAX_FILE + 1)), "too big stays a chip");
    }

    #[test]
    fn a_binary_file_is_no_preview() {
        assert!(decode(b"MZ\0\0binary", 11).is_none());
        let p = decode("héllo\nworld".as_bytes(), 100).unwrap();
        assert!(p.more && p.text == "héllo\nworld");
        assert!(!decode(b"all of it", 9).unwrap().more);
    }

    #[test]
    fn lines_are_cut_and_the_rest_is_noticed() {
        assert_eq!(first_lines("a\nb\nc\nd", 2), ("a\nb", true));
        assert_eq!(first_lines("a\nb\n", 2), ("a\nb", false), "a final newline is no line");
        assert_eq!(first_lines("a\r\nb", 5), ("a\r\nb", false));
        assert_eq!(first_lines("", 3), ("", false));
        assert_eq!(first_lines("one line", 1), ("one line", false));
    }
}
