//! The dark sidebar of a light theme (`Theme::dark_sidebar`): the server bar, the channel list
//! card and the floating user panel draw with the theme's dark rail palette while the title bar,
//! the chat and the member list keep the light one. `scope` swaps the dark palette in for the
//! length of a rail (the theme in `cx`, the applied tokens, the egui visuals); a menu or popup
//! opened from inside it swaps the light one back (`menu`), as they are drawn on light floats.

use super::*;
use crate::theme::Tokens;

/// The light theme and tokens, kept while a rail draws with the dark ones.
#[derive(Clone)]
struct Real {
    theme: Theme,
    tokens: Tokens,
}

fn real_id() -> egui::Id {
    egui::Id::unique("rc_dark_sidebar_real")
}

/// Runs `f` (a rail drawn in `ui`) with the dark palette when the theme has a dark sidebar, over a
/// dark backdrop of the rail's own rectangle (and, for the channel list, its dark card).
pub(in crate::ui) fn scope<R>(ui: &mut egui::Ui, cx: &mut UiCx<'_>, card: bool, f: impl FnOnce(&mut egui::Ui, &mut UiCx<'_>) -> R) -> R {
    let Some(side) = cx.theme.side() else { return f(ui, cx) };
    // Under the rail's own paint (the card is drawn first by the caller, with the light colours).
    let dark = side.colors.guild_bar.to_color32();
    ui.painter().rect_filled(ui.max_rect().expand(2.0), 0, dark);
    if card {
        super::paint_card(ui.painter(), ui.max_rect(), &side.colors);
    }
    let ctx = ui.ctx().clone();
    swapped(&ctx, cx, side, |cx| {
        let before = ui.style().clone();
        ui.set_style(egui::Style { visuals: crate::theme::visuals(cx.theme), ..(*before).clone() });
        let out = f(ui, cx);
        ui.set_style(before);
        out
    })
}

/// `scope` for the floating user panel, which has no ui of its own to restyle here: it calls
/// `restyle` inside its area. The dark backdrop is its own fill.
pub(in crate::ui) fn panel<R>(ctx: &egui::Context, cx: &mut UiCx<'_>, f: impl FnOnce(&mut UiCx<'_>) -> R) -> R {
    match cx.theme.side() {
        Some(side) => swapped(ctx, cx, side, f),
        None => f(cx),
    }
}

/// In an area drawn inside `panel`: the dark visuals for it.
pub(in crate::ui) fn restyle(ui: &mut egui::Ui, cx: &UiCx<'_>) {
    if ui.ctx().data(|d| d.get_temp::<Real>(real_id())).is_some() {
        ui.set_style(egui::Style { visuals: crate::theme::visuals(cx.theme), ..(**ui.style()).clone() });
    }
}

/// Runs `f` with `side` as the theme and its tokens as the applied ones, then puts the light ones back.
fn swapped<R>(ctx: &egui::Context, cx: &mut UiCx<'_>, side: Theme, f: impl FnOnce(&mut UiCx<'_>) -> R) -> R {
    let real = Real { theme: std::mem::replace(&mut *cx.theme, side), tokens: crate::theme::applied_tokens(ctx) };
    crate::theme::set_applied_tokens(ctx, cx.theme.tokens());
    ctx.data_mut(|d| d.insert_temp(real_id(), real.clone()));
    let out = f(cx);
    ctx.data_mut(|d| d.remove::<Real>(real_id()));
    crate::theme::set_applied_tokens(ctx, real.tokens);
    *cx.theme = real.theme;
    out
}

/// Runs `f` (the content of a menu or popup opened from a rail, drawn in `ui`) with the light
/// theme and tokens: a no-op outside a dark rail.
pub(in crate::ui) fn menu<R>(ui: &mut egui::Ui, cx: &mut UiCx<'_>, f: impl FnOnce(&mut egui::Ui, &mut UiCx<'_>) -> R) -> R {
    let ctx = ui.ctx().clone();
    menu_ctx(&ctx, cx, |cx| f(ui, cx))
}

/// `menu` for a popup that is made without a ui at hand.
pub(in crate::ui) fn menu_ctx<R>(ctx: &egui::Context, cx: &mut UiCx<'_>, f: impl FnOnce(&mut UiCx<'_>) -> R) -> R {
    let Some(real) = ctx.data(|d| d.get_temp::<Real>(real_id())) else { return f(cx) };
    let tokens = real.tokens;
    let dark = std::mem::replace(&mut *cx.theme, real.theme);
    let dark_tokens = crate::theme::applied_tokens(ctx);
    crate::theme::set_applied_tokens(ctx, real.tokens);
    // Nested menus find no dark scope while they run.
    ctx.data_mut(|d| d.remove::<Real>(real_id()));
    let out = f(cx);
    ctx.data_mut(|d| d.insert_temp(real_id(), Real { theme: std::mem::replace(&mut *cx.theme, dark), tokens }));
    crate::theme::set_applied_tokens(ctx, dark_tokens);
    out
}

#[cfg(test)]
mod tests {
    use crate::theme::Theme;

    fn contrast(a: crate::theme::Rgba, b: crate::theme::Rgba) -> f32 {
        let lum = |c: crate::theme::Rgba| {
            let lin = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c.0[0]) + 0.7152 * lin(c.0[1]) + 0.0722 * lin(c.0[2])
        };
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn the_dark_rails_of_a_light_theme_are_readable() {
        let mut lilac = Theme::find("Lilac");
        lilac.set_dark_sidebar(true);
        let side = lilac.side().expect("Lilac can have dark rails");
        assert!(side.dark && side.gradient.is_none());
        let c = &side.colors;
        for (fg, bg, what) in [
            (c.text, c.sidebar, "text on the card"),
            (c.text, c.guild_bar, "text on the bar"),
            (c.text, c.surface, "text on the user panel"),
            (c.text_muted, c.sidebar, "muted text on the card"),
            (c.text_muted, c.surface, "muted text on the user panel"),
            (c.accent_text, c.accent, "the label on the primary"),
        ] {
            assert!(contrast(fg, bg) >= 4.5, "{what}: {:.2}", contrast(fg, bg));
        }
        // The rails are really dark where the theme is light.
        assert!(contrast(c.sidebar, lilac.colors.sidebar) > 4.0 && contrast(c.guild_bar, lilac.colors.background) > 8.0);
        // The links and the purple stay readable on the dark card through the tokens.
        let tk = side.tokens();
        assert!(contrast(crate::theme::Rgba([tk.accent_ink.r(), tk.accent_ink.g(), tk.accent_ink.b(), 255]), c.sidebar) >= 4.5);
    }

    #[test]
    fn the_dark_sidebar_survives_a_theme_file() {
        let mut t = Theme::find("Lilac");
        t.name = "Mine".into();
        t.set_dark_sidebar(true);
        let text = toml::to_string_pretty(&t).unwrap();
        assert!(text.contains("[dark_sidebar.colors]"), "{text}");
        assert_eq!(toml::from_str::<Theme>(&text).unwrap(), t);
        // A theme without the table has none.
        t.set_dark_sidebar(false);
        assert!(!toml::to_string_pretty(&t).unwrap().contains("dark_sidebar"));
    }

    #[test]
    fn the_switch_needs_a_flat_light_theme() {
        let mut dark = Theme::nightshade();
        dark.set_dark_sidebar(true);
        assert!(dark.dark_sidebar.is_none() && dark.side().is_none(), "a dark theme has nothing to darken");
        let mut gradient = Theme::find("Sunset");
        gradient.set_dark_sidebar(true);
        assert!(gradient.dark_sidebar.is_none(), "a gradient theme paints its panels as overlays");
        let mut lilac = Theme::find("Lilac");
        lilac.set_dark_sidebar(true);
        assert!(lilac.dark_sidebar.is_some());
        lilac.set_dark_sidebar(false);
        assert_eq!(lilac, Theme::find("Lilac"), "off leaves the theme as it was");
    }
}
