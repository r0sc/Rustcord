//! The blurred backdrop of the frame behind a modal (docs/DESIGN.md §7.2).

use std::sync::Arc;

/// Asks for one picture of the frame being drawn, shrinks it to 1/8 and blurs it (§7.2); the next frame
/// finds it in `slot`. The full-size copies are gone when the callback returns.
pub(super) fn capture_backdrop(ctx: &egui::Context, slot: Arc<std::sync::Mutex<Option<egui::ColorImage>>>) {
    let ctx2 = ctx.clone();
    ctx.request_screenshot(move |img| {
        let [w, h] = img.size;
        let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
        if let Some(big) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
            let small = image::imageops::thumbnail(&big, (w as u32 / 8).max(1), (h as u32 / 8).max(1));
            let small = image::imageops::blur(&small, 1.5);
            let size = [small.width() as usize, small.height() as usize];
            if let Ok(mut s) = slot.lock() {
                *s = Some(egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw()));
            }
        }
        ctx2.request_repaint();
    });
}
