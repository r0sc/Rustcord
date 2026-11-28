//! The star on a GIF in chat: hovering a gifv embed shows a star that keeps it among the
//! favourites of the GIF picker (and of the account, `pickers::queue_gif`), the same as the
//! picker's own star.

use crate::model::GifItem;
use super::*;

/// The favourite for a gifv embed: the page link and a picture of it from Discord's media proxy
/// for the local list, plus the media link the account stores. None for an embed without link
/// or proxied picture.
pub(super) fn favorite(e: &Embed) -> Option<(GifItem, String)> {
    let url = e.url.clone().filter(|u| !u.is_empty())?;
    let still = e.thumbnail.as_ref().or(e.image.as_ref())?;
    let shown = cdn::embed_media_url(still, 320, 320)?;
    let media = e.video.as_ref().map(|v| v.url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| still.url.clone());
    let (w, h) = (still.width.unwrap_or(0), still.height.unwrap_or(0));
    Some((GifItem { category: None, url, src: shown.clone(), preview: shown, width: w, height: h }, media))
}

/// Draws the star over `rect`'s top right while the pointer is on it; a click adds or removes
/// the favourite.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect, e: &Embed, salt: (Id, usize)) {
    if e.kind.as_deref() != Some("gifv") || !ui.rect_contains_pointer(rect) {
        return;
    }
    let Some((item, media)) = favorite(e) else { return };
    let fav = cx.settings.favorite_gifs.iter().any(|f| f.url == item.url);
    let star = Rect::from_center_size(rect.right_top() + vec2(-20.0, 20.0), Vec2::splat(28.0));
    let resp = ui.interact(star, ui.scope_id().with(("rc_gif_star", salt)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let alpha = if resp.hovered() { 200 } else { 150 };
    ui.painter().circle_filled(star.center(), 14.0, Color32::from_black_alpha(alpha));
    let tint = if fav { pickers::star_color() } else { Color32::WHITE };
    icons::paint(ui.painter(), icons::Icon::Star, Rect::from_center_size(star.center(), Vec2::splat(18.0)), tint, Color32::TRANSPARENT);
    let label = if fav { "Remove from favorites" } else { "Add to favorites" };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if resp.on_hover_text(label).clicked() {
        let on = pickers::toggle_favorite(&mut cx.settings.favorite_gifs, item.clone());
        let url = item.url.clone();
        pickers::queue_gif(&url, on.then_some(GifItem { src: media, ..item }));
        if let Err(err) = cx.settings.save() {
            cx.view.toast(format!("Could not save settings: {err}"), true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gifv(url: Option<&str>, proxy: Option<&str>, video: Option<&str>) -> Embed {
        let media = |u: &str, p: Option<&str>| EmbedMedia { url: u.into(), proxy_url: p.map(Into::into), width: Some(320), height: Some(200), content_type: None };
        Embed {
            kind: Some("gifv".into()),
            url: url.map(Into::into),
            thumbnail: Some(media("https://media.tenor.com/a.gif", proxy)),
            video: video.map(|v| media(v, None)),
            ..Default::default()
        }
    }

    #[test]
    fn a_gifv_becomes_a_favourite_with_the_media_link_for_the_account() {
        let proxy = "https://images-ext-1.discordapp.net/external/x/https/media.tenor.com/a.gif";
        let (item, media) = favorite(&gifv(Some("https://tenor.com/view/a-1"), Some(proxy), Some("https://media.tenor.com/a.mp4"))).unwrap();
        assert_eq!((item.url.as_str(), media.as_str(), item.width, item.height), ("https://tenor.com/view/a-1", "https://media.tenor.com/a.mp4", 320, 200));
        assert!(item.preview.starts_with("https://images-ext-1.discordapp.net/"), "a picture of Discord's proxy, never the third-party host");
        assert_eq!(favorite(&gifv(Some("https://tenor.com/view/a-1"), Some(proxy), None)).unwrap().1, "https://media.tenor.com/a.gif");
        assert!(favorite(&gifv(None, Some(proxy), None)).is_none(), "no link to send");
        assert!(favorite(&gifv(Some("https://tenor.com/view/a-1"), None, None)).is_none(), "no proxied picture");
    }
}
