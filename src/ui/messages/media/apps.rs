//! "Edit image with Apps": a small button in the top-right corner of a picture, shown while the
//! pointer is over it (or the button has the focus or its list is open), that lists the message
//! commands of the apps usable here. A click on one runs it on this message (one
//! `POST /interactions`); the app's answer is posted as a new message. The command index is asked
//! for on the first click only, never while merely hovering.

use super::*;
use crate::ui::composer::commands as cmds;

const BUTTON: f32 = 28.0;
const ROW_H: f32 = 32.0;
const LIST_W: f32 = 260.0;

/// What the list says when it has no commands to show.
#[derive(Debug, PartialEq, Eq)]
enum Empty {
    Loading,
    Failed,
    None,
}

/// The button over the picture at `image` and the list it opens. `salt` tells pictures of one
/// message apart.
pub(in crate::ui::messages) fn button(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, image: Rect, salt: usize) {
    if msg.is_ephemeral() || !ui.is_rect_visible(image) || image.width() < BUTTON * 2.0 || image.height() < BUTTON * 2.0 {
        return;
    }
    // Known to have nothing for this channel: no button at all.
    let known = cx.state.channel_commands(lc.ch);
    if !known.ready.is_empty() && !known.loading && cmds::message_commands(cx.state, lc.ch).is_empty() {
        return;
    }
    let pal = lc.pal;
    let rect = Rect::from_min_size(pos2(image.right() - 8.0 - BUTTON, image.top() + 8.0), Vec2::splat(BUTTON));
    let resp = ui.interact(rect, ui.make_persistent_id(("rc_image_apps", msg.id.0, salt)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Edit image with Apps"));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if !(ui.rect_contains_pointer(image) || resp.has_focus() || open) {
        return;
    }
    let p = ui.painter();
    p.circle_filled(rect.center(), BUTTON / 2.0, if resp.hovered() || open { pal.tk.media_scrim.gamma_multiply(1.3) } else { pal.tk.media_scrim });
    icons::paint(p, Icon::Puzzle, Rect::from_center_size(rect.center(), Vec2::splat(16.0)), pal.tk.on_media, Color32::TRANSPARENT);
    if resp.has_focus() {
        focus_ring(ui, &pal, rect, BUTTON / 2.0);
    }
    if resp.clicked() {
        cmds::fetch(cx, lc.ch, false);
    }
    let resp = resp.on_hover_text("Edit image with Apps");
    let mut run: Option<cmds::Hit> = None;
    egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(LIST_W);
        ui.spacing_mut().item_spacing.y = 0.0;
        let hits = cmds::message_commands(cx.state, lc.ch);
        let state = cx.state.channel_commands(lc.ch);
        let empty = if !hits.is_empty() {
            None
        } else if state.loading {
            Some(Empty::Loading)
        } else if state.failed.is_some() {
            Some(Empty::Failed)
        } else {
            Some(Empty::None)
        };
        ui.add(Label::new(RichText::new("Edit image with Apps").size(pal.meta()).family(bold_family()).color(pal.muted)).selectable(false));
        ui.add_space(4.0);
        match empty {
            Some(Empty::Loading) => {
                ui.label(RichText::new("Loading apps…").color(pal.muted));
            }
            Some(Empty::Failed) => {
                ui.label(RichText::new("Could not load apps").color(pal.muted));
                if small_button(ui, &pal, "Try again", pal.link).clicked() {
                    cmds::fetch(cx, lc.ch, true);
                }
            }
            Some(Empty::None) => {
                ui.label(RichText::new("No app here has a command for an image").color(pal.muted));
            }
            None => {
                ScrollArea::vertical().max_height(280.0).auto_shrink([true, true]).show(ui, |ui| {
                    let mut last = None;
                    for h in &hits {
                        if last != Some(h.slash.app) {
                            last = Some(h.slash.app);
                            let name = h.app.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("App");
                            ui.add_space(4.0);
                            ui.add(Label::new(RichText::new(name).size(pal.meta()).family(crate::theme::semibold_family()).color(pal.muted)).selectable(false));
                        }
                        if row(ui, cx, &pal, h).clicked() {
                            run = Some(h.clone());
                            ui.close();
                        }
                    }
                });
            }
        }
    });
    if let Some(h) = run {
        cmds::run_on_message(cx, lc.ch, lc.guild_id, &h, msg.id);
    }
}

/// One command: the app's icon and the command's name.
fn row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, h: &cmds::Hit) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(LIST_W - 16.0), ROW_H), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &h.slash.shown[0]));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.hover);
    }
    let mut x = rect.left() + 8.0;
    if let Some(app) = &h.app {
        cmds::app_icon(ui, cx, pal, app, Rect::from_center_size(pos2(x + 10.0, rect.center().y), Vec2::splat(20.0)));
        x += 28.0;
    }
    let g = crate::ui::one_line(ui, h.slash.shown[0].clone(), FontId::proportional(pal.ui()), pal.text, rect.right() - x - 8.0);
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, pal.text);
    resp
}

/// `RUSTCORD_MSG_DEMO=image-apps` (offline only): a picture under the newest message and the
/// demo command index (three message commands of two apps).
pub(in crate::ui::messages) fn demo(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
    if !demo("image-apps") || !crate::config::offline_mode() {
        return;
    }
    cmds::demo_index(cx.state, ch, "slash");
    let author = super::super::super::forward::demo_author(cx.state);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let Some(list) = cx.state.messages.get_mut(&ch) else { return };
    let Some(newest) = list.msgs.last().map(|m| (m.id, m.timestamp.clone())) else { return };
    let pic = Attachment { id: Id(newest.0.0 + 1), filename: "sunset.png".into(), content_type: Some("image/png".into()), width: Some(640), height: Some(360), url: "https://cdn.discordapp.com/attachments/1/2/sunset.png".into(), proxy_url: "https://media.discordapp.net/attachments/1/2/sunset.png".into(), size: 120_000, ..Default::default() };
    list.msgs.push(Message { id: Id(newest.0.0 + (1 << 22)), channel_id: ch, guild_id, author, content: "Sunset from the roof".into(), timestamp: newest.1, attachments: vec![pic], ..Message::default() });
}
