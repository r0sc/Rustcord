//! The safety banner under the header of a 1:1 DM that Discord flagged (`Channel::safety_warnings`:
//! a first conversation with someone I may not know, or one that may be inappropriate): what it
//! is, then Block, Mute and Dismiss. Off with Settings > Privacy > "Warn me about risky
//! conversations". Dismiss hides it and sends one acknowledgement per click (`Command::AckSafety`; the
//! request's shape is unverified, so it is live-only: if Discord refuses it, the banner is back on the
//! next start).

use super::*;
use crate::backend::ContextLocation;
use crate::model::{SafetyKind, SafetyWarning};

fn dismissed_id() -> egui::Id {
    egui::Id::unique("rc_dm_safety_dismissed")
}

/// What the banner says.
pub(super) fn text(kind: SafetyKind, name: &str) -> String {
    match kind {
        SafetyKind::Stranger => format!("Stay safe: {name} may be someone you don't know. Don't share personal details, and block them if something feels off."),
        SafetyKind::Inappropriate => format!("This conversation with {name} may be inappropriate. You can block or mute them at any time."),
    }
}

/// The warning to show for DM `ch`: the first one, while the account setting is on (8.23 "Warn me
/// about risky conversations", on unless set off) and it was not dismissed here.
pub(super) fn shown(state: &crate::state::AppState, ch: Id, hidden: bool) -> Option<SafetyWarning> {
    let channel = state.channels.get(&ch).filter(|c| c.kind == channel_type::DM)?;
    let on = state.account.settings.proto_varint(8, &[23], true).is_none_or(|v| v != 0);
    channel.safety_warnings.first().filter(|_| on && !hidden).cloned()
}

/// The warning ids the Dismiss click acknowledges (none: no warning carries an id, nothing to send).
fn ack_ids(state: &crate::state::AppState, ch: Id) -> Option<Vec<String>> {
    let ids: Vec<String> = state.channels.get(&ch)?.safety_warnings.iter().map(|w| w.id.clone()).filter(|i| !i.is_empty()).collect();
    (!ids.is_empty()).then_some(ids)
}

/// The banner, a panel under the chat header. Call right after the header's panel.
pub(super) fn bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>, ch: Id) {
    demo(cx, ch);
    let hidden = ui.ctx().data(|d| d.get_temp::<Vec<Id>>(dismissed_id())).is_some_and(|v| v.contains(&ch));
    let Some(warning) = shown(cx.state, ch, hidden) else { return };
    let Some(user) = cx.state.channels.get(&ch).and_then(|c| c.recipient_ids.first().copied()) else { return };
    let pal = Pal::new(cx.theme);
    let name = cx.state.friend_name(user);
    let (mut block, mut dismiss) = (false, false);
    egui::Panel::top("rc_dm_safety")
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(pal.surface).inner_margin(Margin { left: 16, right: 12, top: 10, bottom: 10 }))
        .show(ui, |ui| {
            ui.add(Label::new(RichText::new(text(warning.kind, &name)).size(pal.ui()).color(pal.text)).wrap());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                block = button(ui, &pal, Btn::Danger, "Block", true).on_hover_text(format!("Block {name}")).clicked();
                let muted = cx.state.is_channel_muted(ch);
                let mute = button(ui, &pal, Btn::Secondary, if muted { "Muted" } else { "Mute" }, true);
                egui::Popup::menu(&mute).show(|ui| {
                    menu_setup(ui);
                    crate::ui::server_menu::dm_mute_items(ui, cx, ch);
                });
                dismiss = button(ui, &pal, Btn::Ghost, "Dismiss", true).on_hover_text("Hide this until Rustcord restarts").clicked();
            });
        });
    // Block asks first (its own dialog); the banner stays until the answer changes the DM.
    if block {
        crate::ui::friends::ask_block(cx, user, ContextLocation::DmChannel);
    }
    if dismiss {
        if let Some(ids) = ack_ids(cx.state, ch) {
            cx.cmd.send(crate::backend::Command::AckSafety { channel_id: ch, ids });
        }
        ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<Id>>(dismissed_id()).push(ch));
    }
}

/// `RUSTCORD_OFFLINE=1 RUSTCORD_NAV_DEMO=safety` (or `safety-tier`): once, the open DM carries a
/// warning (a first conversation, or an inappropriate one) as CHANNEL_CREATE would bring it.
fn demo(cx: &mut UiCx<'_>, ch: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let kind = match () {
        _ if crate::ui::sidebar::nav_demo("safety") => SafetyKind::Stranger,
        _ if crate::ui::sidebar::nav_demo("safety-tier") => SafetyKind::Inappropriate,
        _ => return,
    };
    if ONCE.is_completed() || std::env::var_os("RUSTCORD_OFFLINE").is_none() {
        return;
    }
    if let Some(c) = cx.state.channels.get_mut(&ch).filter(|c| c.kind == channel_type::DM) {
        ONCE.call_once(|| c.safety_warnings = vec![SafetyWarning { id: "1".into(), kind }]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Channel, User};

    fn cx_state(kind: SafetyKind) -> crate::state::AppState {
        let mut s = crate::state::AppState::default();
        s.me = Some(User { id: Id(1), ..Default::default() });
        s.channels.insert(Id(5), Channel { id: Id(5), kind: channel_type::DM, recipient_ids: vec![Id(2)], safety_warnings: vec![SafetyWarning { id: "9".into(), kind }], ..Default::default() });
        s
    }

    #[test]
    fn each_kind_has_its_own_line_with_the_name() {
        assert!(text(SafetyKind::Stranger, "Bob").contains("Bob") && text(SafetyKind::Inappropriate, "Bob").contains("Bob"));
        assert_ne!(text(SafetyKind::Stranger, "Bob"), text(SafetyKind::Inappropriate, "Bob"));
    }

    #[test]
    fn dismiss_acknowledges_the_warning_ids_of_that_dm_only() {
        let mut s = cx_state(SafetyKind::Stranger);
        assert_eq!(ack_ids(&s, Id(5)), Some(vec!["9".to_string()]));
        assert_eq!(ack_ids(&s, Id(6)), None, "unknown channel");
        s.channels.get_mut(&Id(5)).unwrap().safety_warnings[0].id.clear();
        assert_eq!(ack_ids(&s, Id(5)), None, "no id, nothing to send");
    }

    #[test]
    fn a_one_to_one_dm_with_a_warning_shows_it_until_dismissed_or_switched_off() {
        let mut s = cx_state(SafetyKind::Stranger);
        assert_eq!(shown(&s, Id(5), false).map(|w| w.kind), Some(SafetyKind::Stranger));
        assert!(shown(&s, Id(5), true).is_none(), "dismissed");
        s.account.settings.set_local(8, &[(vec![23], crate::api::settings_proto::SettingValue::Wrapped(0))]);
        assert!(shown(&s, Id(5), false).is_none(), "Warn me about risky conversations is off");
        s.account.settings.set_local(8, &[(vec![23], crate::api::settings_proto::SettingValue::Wrapped(1))]);
        assert!(shown(&s, Id(5), false).is_some());
        s.channels.get_mut(&Id(5)).unwrap().kind = channel_type::GROUP_DM;
        assert!(shown(&s, Id(5), false).is_none(), "not a 1:1 DM");
        assert!(shown(&s, Id(6), false).is_none(), "unknown channel");
    }
}
