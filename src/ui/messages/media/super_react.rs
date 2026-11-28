//! Super Reactions under a message: one pill per emoji that carries burst reactions, apart from
//! the ordinary ones, with its burst count and a bolt. Mine is tinted (the `chip` fill and edge);
//! a click puts mine on or takes it back. Adding needs Nitro and a reaction right here; taking
//! mine back never does.

use super::*;
use crate::backend::SocialCommand;
use crate::model::Reaction;

/// The reactions to draw here: the ones with a burst count (or one of mine).
fn bursts(msg: &Message) -> Vec<&Reaction> {
    msg.reactions.iter().filter(|r| r.count_details.burst > 0 || r.me_burst).collect()
}

/// What a pill counts: the burst reactions, at least mine.
fn burst_count(r: &Reaction) -> u32 {
    r.count_details.burst.max(u32::from(r.me_burst))
}

/// What the ordinary chip counts: the reactions that are not Super Reactions (`count` when the
/// details are missing).
pub(in crate::ui::messages) fn normal_count(r: &Reaction) -> u32 {
    r.count.saturating_sub(r.count_details.burst)
}

/// Whether a click may add my Super Reaction: Nitro, and a reaction right in this channel (an emoji
/// already on the message needs only `add_existing`).
fn may_add(premium_type: u8, can_react: bool, can_add_existing: bool) -> bool {
    crate::api::super_reactions_allowed(premium_type) && (can_react || can_add_existing)
}

pub(super) fn row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let list = bursts(msg);
    // Settings > Chat > Show emoji reactions hides these pills like the normal ones.
    if list.is_empty() || !cx.state.account.settings.chat_shows(13) {
        return;
    }
    let premium = cx.state.me.as_ref().map_or(0, |u| u.premium_type);
    let may = may_add(premium, lc.can_react, lc.can_add_existing);
    let pal = lc.pal;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for r in list {
            let name = r.emoji.name.clone().unwrap_or_default();
            let tex = r.emoji.id.and_then(|id| emoji_texture(ui, cx.images, id, None));
            let glyph = r.emoji.id.is_none().then(|| if has_emoji_glyph(ui, &name) { name.clone() } else { NO_GLYPH.to_owned() });
            let resp = pill(ui, &pal, tex, glyph.as_deref(), &burst_count(r).to_string(), r.me_burst);
            let label = if r.emoji.id.is_some() { format!(":{name}:") } else { name };
            let tip = if r.me_burst {
                format!("Super Reaction {label}: click to take yours back")
            } else if may {
                format!("Super Reaction {label}: click to add yours")
            } else {
                format!("Super Reaction {label}")
            };
            let resp = resp.on_hover_text(tip);
            if resp.clicked() && (r.me_burst || may) {
                let (channel_id, message_id, emoji) = (lc.ch, msg.id, r.emoji.clone());
                cx.cmd.send(Command::Social(SocialCommand::SetSuperReaction { channel_id, message_id, emoji, add: !r.me_burst }));
            }
        }
    });
}

/// A 24 px pill like a reaction's, led by a small bolt: the bolt tells it is a Super Reaction.
fn pill(ui: &mut egui::Ui, pal: &Pal, tex: Option<egui::load::SizedTexture>, glyph: Option<&str>, count: &str, me: bool) -> egui::Response {
    let p = ui.painter().clone();
    let count_g = p.layout_no_wrap(count.to_owned(), FontId::new(pal.meta(), crate::theme::medium_family()), pal.text);
    let glyph_g = glyph.map(|g| p.layout_no_wrap(g.to_owned(), FontId::proportional(pal.size), pal.text));
    let icon_w = glyph_g.as_ref().map_or(18.0, |g| g.size().x);
    let (rect, resp) = ui.allocate_exact_size(vec2(10.0 + 12.0 + icon_w + 6.0 + count_g.size().x + 8.0, 24.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, me, "Super Reaction"));
    if ui.is_rect_visible(rect) {
        let hot = resp.hovered();
        let fill = match (me, hot) {
            (true, false) => pal.tk.chip,
            (true, true) => pal.tk.chip.blend(pal.tk.hover),
            (false, true) => pal.surface.blend(pal.tk.hover),
            _ => pal.surface,
        };
        let stroke = if me { Stroke::new(1.0, pal.tk.accent_ink) } else { Stroke::new(1.0, pal.tk.rule) };
        p.rect(rect, pal.radius, fill, stroke, egui::StrokeKind::Inside);
        bolt(&p, pos2(rect.left() + 10.0, rect.center().y), pal.tk.attention);
        let x = rect.left() + 22.0;
        match (tex, glyph_g) {
            (Some(t), _) => {
                Image::from_texture(t).paint_at(ui, Rect::from_min_size(pos2(x, rect.center().y - 9.0), vec2(18.0, 18.0)));
            }
            (None, Some(g)) => {
                p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, pal.text);
            }
            (None, None) => {}
        }
        p.galley(pos2(x + icon_w + 6.0, rect.center().y - count_g.size().y / 2.0), count_g, pal.text);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A 7 x 12 px lightning bolt centred on `c`.
fn bolt(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    let pts = [vec2(1.5, -6.0), vec2(-3.5, 1.0), vec2(-0.5, 1.0), vec2(-1.5, 6.0), vec2(3.5, -1.5), vec2(0.5, -1.5)];
    p.add(egui::Shape::convex_polygon(pts.iter().map(|d| c + *d).collect(), color, Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ReactionCountDetails;

    fn reaction(name: &str, normal: u32, burst: u32, me_burst: bool) -> Reaction {
        Reaction {
            emoji: Emoji { id: None, name: Some(name.into()), animated: false },
            count: normal + burst,
            me_burst,
            count_details: ReactionCountDetails { normal, burst },
            ..Default::default()
        }
    }

    #[test]
    fn only_emoji_with_burst_reactions_show_apart() {
        let msg = Message { reactions: vec![reaction("a", 2, 0, false), reaction("b", 1, 3, false), reaction("c", 0, 1, true)], ..Default::default() };
        let shown: Vec<_> = bursts(&msg).iter().map(|r| (r.emoji.name.clone().unwrap(), burst_count(r))).collect();
        assert_eq!(shown, [("b".to_owned(), 3), ("c".to_owned(), 1)]);
        // Mine counts at least once even before the count catches up.
        assert_eq!(burst_count(&reaction("d", 0, 0, true)), 1);
    }

    #[test]
    fn the_ordinary_chip_leaves_out_the_super_reactions() {
        assert_eq!(normal_count(&reaction("b", 1, 3, false)), 1);
        assert_eq!(normal_count(&reaction("c", 0, 1, true)), 0);
        let old = Reaction { count: 4, ..Default::default() };
        assert_eq!(normal_count(&old), 4, "no details: the whole count");
    }

    #[test]
    fn adding_needs_nitro_and_a_reaction_right() {
        assert!(may_add(2, true, false) && may_add(3, false, true) && may_add(1, true, true));
        assert!(!may_add(0, true, true), "no Nitro");
        assert!(!may_add(2, false, false), "no right to react here");
    }
}
