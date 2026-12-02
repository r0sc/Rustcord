//! The server's banner above its channel list (16:9, the width of the card). The hash comes from
//! what the server settings read, else `Guild.banner` from the gateway; no banner, no space taken.

use super::*;
use crate::api::cdn;

/// Test hook `RUSTCORD_NAV_DEMO=banner` (offline only): a made-up banner on the open server.
fn demo(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    if !nav_demo("banner") || crate::model::banner_read(guild_id).is_some() {
        return;
    }
    crate::model::remember_banner(guild_id, Some("fixture".into()));
    let url = cdn::user_banner_url(guild_id, "fixture", 480);
    // A sunset gradient, so the card's edges and the name's contrast can be judged.
    let (w, h) = (480, 270);
    let pixels = (0..w * h).map(|i| {
        let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
        egui::Color32::from_rgb((240.0 - 120.0 * y) as u8, (120.0 + 40.0 * x - 60.0 * y) as u8, (90.0 + 120.0 * y) as u8)
    });
    let image = egui::ColorImage::new([w, h], pixels.collect());
    let img = crate::backend::DecodedImage { frames: vec![crate::backend::ImageFrame { image, delay_ms: 0 }], stream: None };
    // Asked for first, as a real load would be, then answered.
    cx.images.get(ctx, &url, 480, false);
    cx.images.on_loaded(ctx, url, Ok(img));
}

/// The banner hash to draw: what the settings page last read (it is the freshest), else the one
/// the gateway carried for every member.
fn hash(cx: &UiCx<'_>, guild_id: Id) -> Option<String> {
    crate::model::banner_read(guild_id).unwrap_or_else(|| cx.state.guild(guild_id).and_then(|g| g.banner.clone()))
}

/// The banner's height for a card `width` wide.
fn height(width: f32) -> f32 {
    (width * 9.0 / 16.0).round()
}

/// Whether the open server has a banner (the list then starts at its top edge, `show` leaves the gap).
pub(super) fn present(ui: &egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) -> bool {
    demo(ui.ctx(), cx, guild_id);
    hash(cx, guild_id).is_some()
}

/// Draws the banner as the first item of the channel list (it scrolls away with it), if the server has one.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let Some(hash) = hash(cx, guild_id) else { return };
    let edge = line(&cx.theme.colors);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height(ui.available_width())), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let url = cdn::user_banner_url(guild_id, &hash, 480);
        if let Some(tex) = cx.images.get(ui.ctx(), &url, 480, false) {
            egui::Image::from_texture(tex).paint_at(ui, rect);
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, edge);
    }
    ui.add_space(12.0);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_banner_is_sixteen_by_nine() {
        assert_eq!(super::height(240.0), 135.0);
        assert_eq!(super::height(0.0), 0.0);
    }
}
