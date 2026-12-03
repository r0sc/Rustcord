//! The compact message row: "time name: text" on one line.

use super::*;

pub(super) fn compact_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, memo: &mut Memo, msg: &Message, hovered: bool) {
    let pal = lc.pal;
    let member = message_member(cx.state, lc.guild_id, msg);
    reply_line(ui, cx, lc, msg);
    rows::command_line(ui, cx, lc, msg);
    rows::source_deleted_line(ui, lc, msg);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let row_h = ui.text_style_height(&egui::TextStyle::Body);
        let (r, resp) = ui.allocate_exact_size(vec2(COMPACT_GUTTER, row_h), Sense::hover());
        let t = time_labels(ui.ctx(), &msg.timestamp);
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, &t.short, FontId::proportional(pal.meta()), pal.muted);
        resp.on_hover_text(t.full.as_str());
        if cx.settings.compact_avatars {
            avatar(ui, cx, lc, msg, member.as_ref(), hovered);
        }
        // Compact puts the tag before the name.
        if let Some((chip, check)) = rows::author_chip(msg) {
            // The app tag: `chip` fill, `link` badge text, chip radius.
            let g = chip::galley(ui.painter(), &pal, chip);
            let (r, resp) = ui.allocate_exact_size(vec2(chip::width(&g, check), row_h), Sense::hover());
            chip::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(r.width(), g.size().y + 2.0)), g, check, pal.tk.chip, pal.link, pal.radius / 2);
            check.then(|| resp.on_hover_text(chip::VERIFIED_TIP));
            ui.add_space(6.0);
        }
        if let Some(t) = crate::names::tag(msg.author.id) {
            custom_tag(ui, &pal, &t, row_h, None);
            ui.add_space(6.0);
        }
        let name = cx.state.member_display_name(lc.guild_id, &msg.author, member.as_ref());
        let name_tip = real_name_tip(cx, lc.guild_id, &msg.author, member.as_ref(), &name);
        let color = name_color(cx, lc.guild_id, msg.author.id, member.as_ref(), row_bg(cx, &pal, msg)).unwrap_or(pal.text);
        let style = crate::overrides::effective_for(current_user(cx.state, &msg.author), member.as_ref()).name_style;
        let name_g = crate::ui::cosmetics::name_galley(ui, &format!("{name}:"), FontId::new(pal.size, crate::theme::semibold_family()), style.as_ref(), color, f32::INFINITY);
        // shortcut: the hover is not known before the Label, so compact names stay still on hover.
        let name_g = crate::ui::cosmetics::styled(ui, name_g, style.as_ref(), crate::ui::cosmetics::NameFx::Still);
        let linked = msg.webhook_id.is_none();
        rows::role_dot(ui, cx, lc.guild_id, member.as_ref(), row_h);
        let r = ui.add(Label::new(name_g).selectable(false).sense(Sense::click())).on_hover_cursor(if linked { CursorIcon::PointingHand } else { CursorIcon::Default });
        let r = match name_tip {
            Some(t) => r.on_hover_text(t),
            None => r,
        };
        if r.clicked() && linked {
            cx.view.open_profile(msg.author.id, lc.guild_id, r.rect.right_top() + vec2(8.0, 0.0));
        }
        rows::person_menu(ui, cx, lc, &r, msg.author.id, !linked);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            body(ui, cx, lc, memo, msg, hovered);
        });
    });
}

/// Settings > Appearance > Show avatars in Compact mode: a 16 px avatar before the name; a click
/// opens the profile like the Cozy one (a webhook has none).
fn avatar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, member: Option<&Member>, hovered: bool) {
    const SIZE: f32 = 16.0;
    let animate = lc.animate(msg.author.id, hovered);
    let url = images::user_avatar_url(lc.guild_id, &msg.author, member, 32, animate);
    let name = cx.state.member_display_name(lc.guild_id, &msg.author, member);
    let linked = msg.webhook_id.is_none();
    let r = ui
        .vertical(|ui| {
            // The name's line is taller than the avatar: sit it on the line's middle.
            ui.add_space((ui.text_style_height(&egui::TextStyle::Body) - SIZE) / 2.0 + 1.0);
            images::avatar(ui, cx.images, &url, SIZE, animate, Some((msg.author.id, &name))).on_hover_cursor(if linked { CursorIcon::PointingHand } else { CursorIcon::Default })
        })
        .inner;
    if r.clicked() && linked {
        cx.view.open_profile(msg.author.id, lc.guild_id, r.rect.right_top() + vec2(8.0, 0.0));
    }
    rows::person_menu(ui, cx, lc, &r, msg.author.id, !linked);
    ui.add_space(6.0);
}
