//! The moderation items of a member's menu (Timeout ▸, Server mute, Server deafen, Move to ▸,
//! Disconnect) and a channel's Clone channel ▸. Every item is offered only when the local gate
//! (`CommunityCommand::check`) lets its request through; each click sends one request, and the
//! gateway's member and voice updates show the result.

use super::*;
use crate::backend::{CommunityCommand, TIMEOUT_PRESETS, cached_member};
use crate::backend::{VoiceChange, voice_channel_of};

/// Sends one gated request, or says why not.
pub(super) fn send(cx: &mut UiCx<'_>, cmd: CommunityCommand) {
    match cmd.check(cx.state) {
        Ok(()) => cx.cmd.send(Command::Community(cmd)),
        Err(why) => cx.view.toast(why, true),
    }
}

fn timeout_cmd(guild_id: Id, user_id: Id, secs: Option<u32>, reason: Option<String>) -> CommunityCommand {
    CommunityCommand::Timeout { guild_id, user_id, secs, reason }
}

/// May I time this member out (or lift it)?
pub(super) fn can_timeout(state: &AppState, guild_id: Id, user_id: Id) -> bool {
    timeout_cmd(guild_id, user_id, Some(60), None).check(state).is_ok()
}

/// "Timeout ▸": the presets, an optional reason (the audit log's), and Remove timeout while one
/// runs. A click sends at once; a timeout is lifted the same way.
pub(super) fn timeout_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, user_id: Id) {
    let pal = Pal::new(cx.theme);
    let until = cached_member(cx.state, guild_id, user_id).filter(|m| m.timed_out()).and_then(|m| m.communication_disabled_until.clone());
    let keep_open = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::new(RichText::new("Timeout").color(pal.text)).config(keep_open).ui(ui, |ui| {
        menu_setup(ui);
        ui.set_width(240.0);
        if let Some(t) = &until {
            ui.label(RichText::new(format!("Timed out until {}", super::super::format_timestamp(t))).size(pal.meta()).color(pal.muted));
            if menu_item(ui, "Remove timeout", MenuIcon::Icon(Icon::Check), pal.text) {
                send(cx, timeout_cmd(guild_id, user_id, None, None));
                ui.close();
            }
            ui.separator();
        }
        let reason = &mut cx.view.server_menu_ui.reason;
        ui.add(TextEdit::singleline(reason).char_limit(512).hint_text("Reason (optional)").desired_width(f32::INFINITY));
        ui.separator();
        for (secs, label) in TIMEOUT_PRESETS {
            if menu_item(ui, label, MenuIcon::Glyph(""), pal.text) {
                let reason = Some(cx.view.server_menu_ui.reason.trim().to_owned()).filter(|r| !r.is_empty());
                cx.view.server_menu_ui.reason.clear();
                send(cx, timeout_cmd(guild_id, user_id, Some(secs), reason));
                ui.close();
            }
        }
    });
}

/// What I may do to a member who is in a voice channel of this server.
pub(super) struct VoiceActions {
    /// Their server mute / deafen now.
    muted: bool,
    deaf: bool,
    mute: bool,
    deafen: bool,
    disconnect: bool,
    /// Voice and stage channels I may move them to (not the one they are in): (id, name, kind).
    moves: Vec<(Id, String, u8)>,
}

impl VoiceActions {
    pub(super) fn any(&self) -> bool {
        self.mute || self.deafen || self.disconnect || !self.moves.is_empty()
    }
}

/// None when the member is not in a voice channel here.
pub(super) fn voice_actions(state: &AppState, guild_id: Id, user_id: Id) -> Option<VoiceActions> {
    let from = voice_channel_of(state, guild_id, user_id)?;
    let v = state.voice_states.get(&from)?.get(&user_id)?;
    let ok = |change| CommunityCommand::VoiceMember { guild_id, user_id, change }.check(state).is_ok();
    let mut moves: Vec<_> = (state.channels.values())
        .filter(|c| c.guild_id == Some(guild_id) && c.id != from && matches!(c.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE))
        .filter(|c| ok(VoiceChange::Move(Some(c.id))))
        .map(|c| (c.position, c.id, c.kind))
        .collect();
    moves.sort();
    Some(VoiceActions {
        muted: v.mute,
        deaf: v.deaf,
        mute: ok(VoiceChange::Mute(!v.mute)),
        deafen: ok(VoiceChange::Deafen(!v.deaf)),
        disconnect: ok(VoiceChange::Move(None)),
        moves: moves.into_iter().map(|(_, id, kind)| (id, state.channel_name(id), kind)).collect(),
    })
}

/// "Voice ▸" with Server mute, Server deafen, Move to ▸ and Disconnect for a member in voice: one row
/// so the member menu still fits a small window.
pub(super) fn voice_items(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, user_id: Id, v: &VoiceActions) {
    let c = &cx.theme.colors;
    let (text, danger) = (c.text.to_color32(), c.danger.to_color32());
    let mut change = None;
    SubMenuButton::new(RichText::new("Voice").color(text)).ui(ui, |ui| {
        menu_setup(ui);
        if v.mute && menu_item(ui, "Server mute", MenuIcon::Check(v.muted), text) {
        change = Some(VoiceChange::Mute(!v.muted));
    }
    if v.deafen && menu_item(ui, "Server deafen", MenuIcon::Check(v.deaf), text) {
        change = Some(VoiceChange::Deafen(!v.deaf));
    }
    if !v.moves.is_empty() {
        SubMenuButton::new(RichText::new("Move to").color(text)).ui(ui, |ui| {
            menu_setup(ui);
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (id, name, kind) in &v.moves {
                    if menu_item(ui, name, MenuIcon::Icon(icons::channel(*kind, false, false, false).0), text) {
                        change = Some(VoiceChange::Move(Some(*id)));
                    }
                }
            });
        });
    }
    if v.disconnect && menu_item(ui, "Disconnect", MenuIcon::Icon(Icon::Hangup), danger) {
        change = Some(VoiceChange::Move(None));
    }
    });
    if let Some(change) = change {
        send(cx, CommunityCommand::VoiceMember { guild_id, user_id, change });
    }
}

/// What a dragged voice row carries (the sidebar's rows; `Response::dnd_set_drag_payload`).
#[derive(Debug, Clone)]
pub(in crate::ui) struct VoiceDrag {
    pub guild_id: Id,
    pub user_id: Id,
}

/// May I drag this member? Only a moderator who may move them somewhere.
pub(in crate::ui) fn can_drag_voice(state: &AppState, guild_id: Id, user_id: Id) -> bool {
    CommunityCommand::VoiceMember { guild_id, user_id, change: VoiceChange::Move(None) }.check(state).is_ok()
}

/// May the dragged member be dropped on this voice channel?
pub(in crate::ui) fn can_drop_voice(state: &AppState, d: &VoiceDrag, to: Id) -> bool {
    state.channels.get(&to).is_some_and(|c| c.guild_id == Some(d.guild_id))
        && CommunityCommand::VoiceMember { guild_id: d.guild_id, user_id: d.user_id, change: VoiceChange::Move(Some(to)) }.check(state).is_ok()
}

/// The drop: one move request (nothing when the channel does not take them).
pub(in crate::ui) fn drop_voice(cx: &mut UiCx<'_>, d: &VoiceDrag, to: Id) {
    if can_drop_voice(cx.state, d, to) {
        send(cx, CommunityCommand::VoiceMember { guild_id: d.guild_id, user_id: d.user_id, change: VoiceChange::Move(Some(to)) });
    }
}

/// The name that follows the pointer while a voice row is dragged.
pub(in crate::ui) fn voice_drag_ghost(ui: &egui::Ui, pal: &Pal, name: &str) {
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let Some(at) = ui.ctx().pointer_latest_pos() else { return };
    egui::Area::new(egui::Id::unique("rc_voice_drag")).order(egui::Order::Tooltip).fixed_pos(at + vec2(14.0, 10.0)).interactable(false).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(pal.tk.raised).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.radius).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.label(RichText::new(name).color(pal.text));
        });
    });
}

/// Channel kinds a clone can copy (not threads).
fn clonable(kind: u8) -> bool {
    matches!(kind, ct::GUILD_TEXT | ct::GUILD_VOICE | ct::GUILD_CATEGORY | ct::GUILD_ANNOUNCEMENT | ct::GUILD_STAGE_VOICE | ct::GUILD_FORUM | ct::GUILD_MEDIA)
}

/// "Clone channel ▸" (Clone category for a category): a name field filled with the channel's own
/// name, Enter or Clone sends. The copy keeps the settings and permission overwrites; for a
/// category not its channels.
pub(super) fn clone_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, channel_id: Id) {
    let Some((guild_id, kind, name)) = cx.state.channels.get(&channel_id).and_then(|c| Some((c.guild_id?, c.kind, c.name.clone().unwrap_or_default()))) else { return };
    let cmd = |name: String| CommunityCommand::CloneChannel { guild_id, channel_id, name };
    if !clonable(kind) || cmd(String::new()).check(cx.state).is_err() {
        return;
    }
    let pal = Pal::new(cx.theme);
    let noun = if kind == ct::GUILD_CATEGORY { "category" } else { "channel" };
    let keep_open = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::new(RichText::new(format!("Clone {noun}")).color(pal.text)).config(keep_open).ui(ui, |ui| {
        menu_setup(ui);
        ui.set_width(240.0);
        let m = &mut cx.view.server_menu_ui;
        let fresh = m.clone_name.as_ref().is_none_or(|(c, _)| *c != channel_id);
        if fresh {
            m.clone_name = Some((channel_id, name));
        }
        let Some((_, draft)) = m.clone_name.as_mut() else { return };
        let field = ui.add(TextEdit::singleline(draft).char_limit(100).hint_text("New name").desired_width(f32::INFINITY));
        if fresh {
            field.request_focus();
        }
        if field.changed() && !matches!(kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE | ct::GUILD_CATEGORY) {
            *draft = draft.to_lowercase().replace(' ', "-");
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ready = !draft.trim().is_empty();
        let name = draft.trim().to_owned();
        let clone = ui.horizontal(|ui| button(ui, &pal, Btn::Primary, "Clone", ready).clicked()).inner;
        if (clone || enter) && ready {
            cx.view.server_menu_ui.clone_name = None;
            send(cx, cmd(name));
            ui.close();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, Guild, Member, Perms, Role, User, VoiceState};

    #[test]
    fn only_real_channels_clone() {
        assert!(clonable(ct::GUILD_MEDIA) && clonable(ct::GUILD_CATEGORY) && clonable(ct::GUILD_STAGE_VOICE));
        assert!(!clonable(ct::PUBLIC_THREAD) && !clonable(ct::DM));
    }

    #[test]
    fn a_member_in_voice_offers_the_moves_the_gate_allows() {
        let g = Id(10);
        let (mut s, me) = (AppState::default(), User { id: Id(1), ..Default::default() });
        s.me = Some(me);
        let all = Perms(perm::MUTE_MEMBERS | perm::MOVE_MEMBERS | perm::CONNECT | perm::VIEW_CHANNEL);
        s.guilds = vec![Guild { id: g, owner_id: Id(99), roles: vec![Role { id: Id(5), position: 1, permissions: all, ..Default::default() }], ..Default::default() }];
        s.my_members.insert(g, Member { roles: vec![Id(5)], ..Default::default() });
        for (id, pos) in [(20, 2), (21, 1), (22, 3)] {
            s.channels.insert(Id(id), Channel { id: Id(id), kind: ct::GUILD_VOICE, guild_id: Some(g), position: pos, name: Some(format!("v{id}")), ..Default::default() });
        }
        let vs = VoiceState { guild_id: Some(g), channel_id: Some(Id(20)), user_id: Id(7), mute: true, ..Default::default() };
        s.voice_states.entry(Id(20)).or_default().insert(Id(7), vs);
        let v = voice_actions(&s, g, Id(7)).unwrap();
        assert!(v.mute && v.disconnect && !v.deafen, "no Deafen Members");
        assert!(v.muted && !v.deaf);
        let order: Vec<u64> = v.moves.iter().map(|m| m.0.0).collect();
        assert_eq!(order, [21, 22], "by position, not the channel they are in");
        assert!(voice_actions(&s, g, Id(8)).is_none(), "not in voice");
        let drag = VoiceDrag { guild_id: g, user_id: Id(7) };
        assert!(can_drag_voice(&s, g, Id(7)) && !can_drag_voice(&s, g, Id(8)), "only someone in voice can be dragged");
        assert!(can_drop_voice(&s, &drag, Id(21)) && !can_drop_voice(&s, &drag, Id(20)), "not where they are");
        assert!(!can_drop_voice(&s, &VoiceDrag { guild_id: Id(11), ..drag }, Id(21)), "not into another server");
    }
}
