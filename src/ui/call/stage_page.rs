//! The page of a stage channel (`call::stage` draws it in place of the tile grid): the topic and
//! LIVE mark, the speakers as tiles, the audience as a list of chips (a raised hand first) and the
//! buttons of my role. A stage that is not live shows its start card. Every button is one request
//! (`CommunityCommand::Stage`), gated by `StageAction::check`; VOICE_STATE_UPDATE and
//! STAGE_INSTANCE_* show the result.

use super::*;
use crate::backend::{CommunityCommand, StageAction, clean_topic};
use crate::model::{STAGE_TOPIC_MAX, channel_type};
use egui::{Key, TextEdit};

const HEAD_H: f32 = 52.0;
const ACT_H: f32 = 44.0;
const LABEL_H: f32 = 24.0;
const CHIP_W: f32 = 184.0;
const CHIP_H: f32 = 48.0;
const BTN_H: f32 = 36.0;

/// The topic being typed, in `CallUi::stage`.
#[derive(Default)]
pub(super) struct Ui {
    /// The start card's topic, or the edit of the live one.
    topic: String,
    /// Editing the live stage's topic (Edit topic was clicked).
    editing: bool,
}

/// A stage channel (the page replaces the tiles).
pub(super) fn applies(state: &AppState, ch: Id) -> bool {
    state.channels.get(&ch).is_some_and(|c| c.kind == channel_type::GUILD_STAGE_VOICE)
}

/// Sends one stage action, or says why not.
pub(in crate::ui) fn send(cx: &mut UiCx<'_>, ch: Id, action: StageAction) {
    let Some(guild_id) = cx.state.channels.get(&ch).and_then(|c| c.guild_id) else { return };
    let cmd = CommunityCommand::Stage { guild_id, channel_id: ch, action };
    match cmd.check(cx.state) {
        Ok(()) => cx.cmd.send(Command::Community(cmd)),
        Err(why) => cx.view.toast(why, true),
    }
}

/// A pill button on the stage.
pub(super) struct Btn<'a> {
    label: &'a str,
    primary: bool,
    enabled: bool,
    tip: &'a str,
}

pub(super) fn btn<'a>(label: &'a str, primary: bool, enabled: bool, tip: &'a str) -> Btn<'a> {
    Btn { label, primary, enabled, tip }
}

fn label_w(ui: &egui::Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.into(), FontId::proportional(14.0), FG).size().x + 32.0
}

pub(super) fn row_w(ui: &egui::Ui, btns: &[Btn<'_>]) -> f32 {
    btns.iter().map(|b| label_w(ui, b.label)).sum::<f32>() + 8.0 * btns.len().saturating_sub(1) as f32
}

/// Draws `btns` left to right from `left`, 8 px apart; the index of the one clicked.
pub(super) fn row(ui: &mut egui::Ui, cx: &UiCx<'_>, left: f32, cy: f32, btns: &[Btn<'_>]) -> Option<usize> {
    let c = &cx.theme.colors;
    let (accent, on_accent) = (c.accent.to_color32(), c.accent_text.to_color32());
    let (mut x, mut clicked) = (left, None);
    for (i, b) in btns.iter().enumerate() {
        let w = label_w(ui, b.label);
        let rect = Rect::from_min_size(pos2(x, cy - BTN_H / 2.0), vec2(w, BTN_H));
        let resp = ui.interact(rect, ui.make_persistent_id(("stage_btn", b.label)), if b.enabled { Sense::click() } else { Sense::hover() });
        let shown = super::super::motion::pressed(&resp, rect);
        let (base, fg) = if b.primary { (accent, on_accent) } else { (BUTTON, FG) };
        // Disabled: the plain button fill with a muted label (DESIGN §9.1), primary or not.
        let (fill, fg) = match (b.enabled, resp.hovered()) {
            (false, _) => (BUTTON, FG_MUTED),
            (true, true) => (base.lerp_to_gamma(Color32::WHITE, 0.06), fg),
            (true, false) => (base, fg),
        };
        ui.painter().rect_filled(shown, 8, fill);
        if resp.has_focus() {
            ui.painter().rect_stroke(shown.expand(2.0), 10, Stroke::new(2.0, FG), StrokeKind::Outside);
        }
        ui.painter().text(shown.center(), egui::Align2::CENTER_CENTER, b.label, FontId::proportional(14.0), fg);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, b.enabled, b.label));
        let resp = if b.tip.is_empty() { resp } else { resp.on_hover_text(b.tip) };
        if b.enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
        x += w + 8.0;
    }
    clicked
}

/// The stage in `area` (above the control bar): `tiles` are everyone in the channel.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, tiles: Vec<Tile>, area: Rect, glow: &mut Vec<Shape>) {
    let (speakers, order) = cx.state.stage_people(ch);
    let moderator = cx.state.can_moderate_stage(ch);
    let connected = cx.state.voice.connected;
    let live = cx.state.stages.get(ch).map(|s| s.topic.clone());
    let me = cx.state.me.as_ref().map(|u| u.id);
    let i_speak = me.is_some_and(|m| speakers.contains(&m));
    let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD_H));
    let acts = Rect::from_min_max(pos2(area.left(), area.bottom() - ACT_H), area.max);
    let body = Rect::from_min_max(pos2(area.left(), head.bottom()), pos2(area.right(), acts.top() - GAP));
    let Some(topic) = live else {
        cx.view.call_ui.stage.editing = false;
        return start_card(ui, cx, ch, area, moderator, connected);
    };
    if !moderator {
        cx.view.call_ui.stage.editing = false;
    }
    header(ui, cx, ch, head, &topic, moderator, connected);

    // A speaker's screen share stays on the page (Discord allows one); the audience has only people.
    let (mut spk, mut aud): (Vec<Tile>, Vec<Tile>) = tiles.into_iter().filter(|t| matches!(t.key, TileKey::User(_)) || speakers.contains(&t.user)).partition(|t| speakers.contains(&t.user));
    // The audience in the order `stage_people` gave (raised hands first), ranked once.
    let rank: HashMap<Id, usize> = order.iter().enumerate().map(|(i, u)| (*u, i)).collect();
    aud.sort_by_cached_key(|t| rank.get(&t.user).copied().unwrap_or(usize::MAX));
    spk.sort_by_cached_key(|t| (t.name.to_lowercase(), t.user, matches!(t.key, TileKey::Stream(_))));

    let per_row = (((body.width() + GAP) / (CHIP_W + GAP)) as usize).max(1);
    let rows = aud.len().div_ceil(per_row);
    let aud_h = if aud.is_empty() { 0.0 } else { (LABEL_H + rows as f32 * (CHIP_H + GAP)).min(body.height() * 0.4).max(LABEL_H + CHIP_H) };
    let spk_rect = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - aud_h - if aud.is_empty() { 0.0 } else { GAP }));
    section_label(ui, spk_rect.left_top(), &format!("Speakers · {}", spk.len()));
    let tiles_rect = spk_rect.with_min_y(spk_rect.top() + LABEL_H);
    if spk.is_empty() {
        let tip = if moderator { "Nobody is speaking. Invite someone from the audience, or join the speakers yourself." } else { "Nobody is speaking yet." };
        ui.painter().text(tiles_rect.center(), egui::Align2::CENTER_CENTER, tip, FontId::proportional(cx.theme.font.size), FG_MUTED);
    } else {
        grid_view(ui, cx, &spk, tiles_rect, glow);
    }
    if !aud.is_empty() {
        let aud_rect = Rect::from_min_max(pos2(body.left(), body.bottom() - aud_h), body.max);
        section_label(ui, aud_rect.left_top(), &format!("Audience · {}", aud.len()));
        audience(ui, cx, ch, &aud, aud_rect.with_min_y(aud_rect.top() + LABEL_H), per_row);
    }
    actions(ui, cx, ch, acts, i_speak, moderator, connected);
}

fn section_label(ui: &egui::Ui, at: egui::Pos2, text: &str) {
    ui.painter().text(at + vec2(2.0, LABEL_H / 2.0), egui::Align2::LEFT_CENTER, text, FontId::proportional(13.0), FG_MUTED);
}

/// A stage that is not live: why, and for moderators the topic and Start stage.
fn start_card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, area: Rect, moderator: bool, connected: bool) {
    let size = cx.theme.font.size;
    let mid = area.center();
    let (title, body) = if moderator {
        ("This stage isn't live", "Give it a topic and start it. Everyone who joins listens until you invite them to speak.")
    } else {
        ("This stage isn't live", "A moderator hasn't started it yet. You can wait here: you will hear the speakers as soon as it starts.")
    };
    let p = ui.painter().clone();
    p.text(pos2(mid.x, mid.y - 56.0), egui::Align2::CENTER_CENTER, title, bold(size + 4.0), FG);
    let g = p.layout(body.into(), FontId::proportional(size), FG_MUTED, area.width().min(440.0));
    let top = mid.y - 36.0;
    p.galley(pos2(mid.x - g.size().x / 2.0, top), g.clone(), FG_MUTED);
    if !moderator {
        return;
    }
    let y = top + g.size().y + 28.0;
    let edit = Rect::from_center_size(pos2(mid.x - 60.0, y), vec2(300.0, 36.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(edit));
    // The stage is dark in every theme: so is its topic field (a light theme's would glare).
    child.visuals_mut().override_text_color = Some(FG);
    let r = child.add(TextEdit::singleline(&mut cx.view.call_ui.stage.topic).char_limit(STAGE_TOPIC_MAX).hint_text("Topic").desired_width(edit.width()).margin(vec2(10.0, 8.0)).background_color(TILE));
    let topic = cx.view.call_ui.stage.topic.clone();
    let valid = clean_topic(&topic).is_some();
    let tip = if !connected { "Connecting…" } else if valid { "" } else { "Give the stage a topic first." };
    let start = [btn("Start stage", true, connected && valid, tip)];
    let clicked = row(ui, cx, edit.right() + 8.0, y, &start).is_some();
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && valid && connected;
    if clicked || enter {
        cx.view.call_ui.stage.topic.clear();
        send(cx, ch, StageAction::Start { topic });
    }
}

/// LIVE, the topic (or its edit field) and, for moderators, Edit topic and End stage.
fn header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, head: Rect, topic: &str, moderator: bool, connected: bool) {
    let (red, size, cy) = (cx.theme.tokens().danger_fill, cx.theme.font.size, head.center().y);
    let w = live_pill(ui.painter(), pos2(head.left() + 2.0, cy), red);
    let left = head.left() + w + 14.0;
    let editing = cx.view.call_ui.stage.editing;
    let buttons = if !moderator {
        Vec::new()
    } else if editing {
        vec![btn("Save", true, clean_topic(&cx.view.call_ui.stage.topic).is_some(), ""), btn("Cancel", false, true, "")]
    } else {
        vec![btn("Edit topic", false, connected, ""), btn("End stage", false, connected, "The stage ends for everyone. The channel stays.")]
    };
    let bw = row_w(ui, &buttons);
    let right = head.right() - bw - if bw > 0.0 { 12.0 } else { 0.0 };
    if editing {
        let edit = Rect::from_min_max(pos2(left, cy - 18.0), pos2((right - 8.0).max(left + 120.0), cy + 18.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(edit));
        child.visuals_mut().override_text_color = Some(FG);
        let id = ui.make_persistent_id("stage_topic_edit");
        let r = child.add(TextEdit::singleline(&mut cx.view.call_ui.stage.topic).id(id).char_limit(STAGE_TOPIC_MAX).hint_text("Topic").desired_width(edit.width()).margin(vec2(10.0, 8.0)).background_color(TILE));
        if !r.has_focus() && !r.lost_focus() {
            r.request_focus();
        }
        if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            cx.view.call_ui.stage.editing = false;
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            save_topic(cx, ch);
        }
    } else {
        let g = one_line(ui, topic, bold(size + 3.0), FG, (right - left).max(80.0));
        ui.painter().galley(pos2(left, cy - g.size().y / 2.0), g, FG);
    }
    match row(ui, cx, right, cy, &buttons) {
        Some(0) if editing => save_topic(cx, ch),
        Some(1) if editing => cx.view.call_ui.stage.editing = false,
        Some(0) => {
            cx.view.call_ui.stage.topic = topic.to_owned();
            cx.view.call_ui.stage.editing = true;
        }
        Some(_) => ask_end(cx, ch),
        None => {}
    }
}

/// End stage asks first, as Discord does: it ends the stage for everyone in it. The question's
/// button sends the command; one that could not be sent anyway says why instead.
fn ask_end(cx: &mut UiCx<'_>, ch: Id) {
    let Some(guild_id) = cx.state.channels.get(&ch).and_then(|c| c.guild_id) else { return };
    let cmd = CommunityCommand::Stage { guild_id, channel_id: ch, action: StageAction::End };
    match cmd.check(cx.state) {
        Ok(()) => {
            cx.view.confirm = Some(crate::ui::Confirm {
                title: "End the stage?".to_owned(),
                body: "The stage ends for everyone in it. The channel stays, and you can start a new stage there.".to_owned(),
                button: "End stage".to_owned(),
                danger: true,
                then: Command::Community(cmd),
            });
        }
        Err(why) => cx.view.toast(why, true),
    }
}

fn save_topic(cx: &mut UiCx<'_>, ch: Id) {
    let topic = cx.view.call_ui.stage.topic.clone();
    if clean_topic(&topic).is_some() {
        cx.view.call_ui.stage.editing = false;
        send(cx, ch, StageAction::Topic { topic });
    }
}

/// The audience as chips, `per_row` to a row; a raised hand shows as an icon and, for people who can
/// invite, an Invite button.
fn audience(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, aud: &[Tile], area: Rect, per_row: usize) {
    let guild = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let can_invite = cx.state.channel_permissions(ch) & crate::model::perm::MUTE_MEMBERS != 0;
    let accent = cx.theme.colors.accent.to_color32();
    let on_accent = cx.theme.colors.accent_text.to_color32();
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    egui::ScrollArea::vertical().id_salt("stage_audience").auto_shrink(false).show(&mut child, |ui| {
        let rows = aud.len().div_ceil(per_row);
        let (block, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (CHIP_H + GAP)), Sense::hover());
        for (i, t) in aud.iter().enumerate() {
            let at = Rect::from_min_size(pos2(block.left() + (i % per_row) as f32 * (CHIP_W + GAP), block.top() + (i / per_row) as f32 * (CHIP_H + GAP)), vec2(CHIP_W, CHIP_H));
            if !ui.is_rect_visible(at) {
                continue;
            }
            let hand = cx.state.hand_raised(ch, t.user);
            let resp = ui.interact(at, ui.make_persistent_id(("stage_chip", t.user)), Sense::click());
            let fill = if resp.hovered() || resp.has_focus() { TILE.lerp_to_gamma(Color32::WHITE, 0.06) } else { TILE };
            ui.painter().rect_filled(at, 8, fill);
            let avatar = Rect::from_center_size(pos2(at.left() + 8.0 + 16.0, at.center().y), Vec2::splat(32.0));
            match &t.avatar {
                Some(url) => user_avatar_at(ui, cx.images, url, avatar, false, 1.0, (t.user, &t.name)),
                None => super::super::images::paint_initial(ui.painter(), avatar, 16.0, t.user.0, &t.name, true),
            }
            let invite = can_invite && (hand || resp.hovered());
            // The hand icon follows the name; beside Invite there is no room for both, so it sits on the
            // avatar's corner (its words are the tooltip and the accessible name either way).
            let badge = hand && invite;
            let (tag_w, icon_w) = (if invite { 60.0 } else { 0.0 }, if hand && !badge { 22.0 } else { 0.0 });
            let name_left = avatar.right() + 8.0;
            let g = one_line(ui, &t.name, FontId::proportional(14.0), FG, (at.right() - 8.0 - tag_w - icon_w - name_left).max(24.0));
            let name_w = g.size().x;
            ui.painter().galley(pos2(name_left, at.center().y - g.size().y / 2.0), g, FG);
            if hand {
                let r = if badge {
                    let dot = Rect::from_center_size(avatar.right_bottom() - vec2(4.0, 4.0), Vec2::splat(18.0));
                    ui.painter().circle_filled(dot.center(), 9.0, accent);
                    ui.painter().circle_stroke(dot.center(), 9.0, egui::Stroke::new(1.5, fill));
                    Rect::from_center_size(dot.center(), Vec2::splat(12.0))
                } else {
                    Rect::from_center_size(pos2(name_left + name_w + 6.0 + 8.0, at.center().y), Vec2::splat(16.0))
                };
                icons::paint(ui.painter(), Icon::Hand, r, crate::theme::readable_on(accent, if badge { accent } else { TILE }), if badge { accent } else { fill });
                ui.interact(r, ui.make_persistent_id(("stage_hand", t.user)), Sense::hover()).on_hover_text("Hand raised");
            }
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}{}", t.name, if hand { ", hand raised" } else { "" })));
            let at_menu = (pos2(at.center().x, at.top() + 8.0), egui::Align2::CENTER_TOP);
            super::super::sidebar::user_context_menu(&resp, cx, t.user, guild, at_menu);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                && let Some(g) = guild
            {
                cx.view.open_profile_at(t.user, Some(g), at_menu);
            }
            if invite {
                let b = Rect::from_min_size(pos2(at.right() - 8.0 - 52.0, at.center().y - 12.0), vec2(52.0, 24.0));
                let r = ui.interact(b, ui.make_persistent_id(("stage_invite", t.user)), Sense::click());
                let shown = super::super::motion::pressed(&r, b);
                ui.painter().rect_filled(shown, 6, if r.hovered() { accent.lerp_to_gamma(Color32::WHITE, 0.1) } else { accent });
                ui.painter().text(shown.center(), egui::Align2::CENTER_CENTER, "Invite", FontId::proportional(12.0), on_accent);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Invite {} to speak", t.name)));
                if r.on_hover_text("Invite to speak").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    send(cx, ch, StageAction::Speaker(Some(t.user)));
                }
            }
        }
    });
}

/// The buttons of my role under the page: raise or lower my hand, join the speakers (moderators),
/// move myself to the audience.
fn actions(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id, acts: Rect, i_speak: bool, moderator: bool, connected: bool) {
    let me = cx.state.me.as_ref().map_or(Id(0), |u| u.id);
    let hand = cx.state.hand_raised(ch, me);
    let may_ask = cx.state.can_request_to_speak(ch);
    let (wait, no_perm) = ("Connecting…", "You need the Request to Speak permission to raise your hand here.");
    let mut btns = Vec::new();
    let mut acts_list = Vec::new();
    if i_speak {
        btns.push(btn("Move to audience", false, connected, "Step down: you stop speaking and listen"));
        acts_list.push(StageAction::Audience(None));
    } else {
        if moderator {
            btns.push(btn("Join the speakers", true, connected, if connected { "" } else { wait }));
            acts_list.push(StageAction::Speaker(None));
        }
        let (label, up) = if hand { ("Lower hand", false) } else { ("Raise hand", true) };
        btns.push(btn(label, !moderator && !hand, connected && (may_ask || hand), if !connected { wait } else if may_ask || hand { "" } else { no_perm }));
        acts_list.push(StageAction::Hand(up));
    }
    let left = acts.center().x - row_w(ui, &btns) / 2.0;
    if let Some(i) = row(ui, cx, left, acts.center().y, &btns) {
        send(cx, ch, acts_list.swap_remove(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_stage_channels_get_the_page() {
        let mut s = AppState::default();
        for (id, kind) in [(1, channel_type::GUILD_STAGE_VOICE), (2, channel_type::GUILD_VOICE)] {
            s.channels.insert(Id(id), crate::model::Channel { id: Id(id), kind, ..Default::default() });
        }
        assert!(applies(&s, Id(1)) && !applies(&s, Id(2)) && !applies(&s, Id(3)));
    }
}
