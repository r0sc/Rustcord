//! The linked-role tag next to a name: a small link glyph for a member who holds a linked role
//! (a role the server gives to members whose connected accounts pass its checks). Hover names the
//! roles; a click opens a note. Discord sends other members' checks to nobody, so the note says what
//! a linked role is and which roles the member holds, not which checks they passed.

use super::*;
use crate::model::Role;

/// The linked roles of a member of `guild_id`, highest first.
pub(super) fn held(state: &AppState, guild_id: Option<Id>, member: Option<&Member>) -> Vec<Role> {
    let (Some(g), Some(m)) = (guild_id.and_then(|g| state.guild(g)), member) else { return Vec::new() };
    let mut roles: Vec<Role> = g.roles.iter().filter(|r| r.linked() && m.roles.contains(&r.id)).cloned().collect();
    roles.sort_by_key(|r| std::cmp::Reverse(r.position));
    roles
}

/// The glyph in a name row `h` high, then its popup on a click.
pub(super) fn tag(ui: &mut egui::Ui, pal: &Pal, h: f32, roles: &[Role]) {
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0, h), Sense::click());
    let color = if resp.hovered() || resp.has_focus() { pal.text } else { pal.muted };
    icons::paint(ui.painter(), Icon::Link, Rect::from_center_size(rect.center(), Vec2::splat(14.0)), color, pal.bg);
    let names = roles.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Linked role: {names}")));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("Linked role: {names}"));
    egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(280.0);
        Frame::new().inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(252.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new(if roles.len() == 1 { "Linked role" } else { "Linked roles" }).family(bold_family()).size(pal.size + 1.0).color(pal.text));
            for r in roles {
                ui.label(RichText::new(&r.name).family(bold_family()).color(if r.color != 0 { crate::theme::readable_on(rgb(r.color), pal.tk.raised) } else { pal.text }));
            }
            ui.add(Label::new(RichText::new(if roles.len() == 1 { "A server gives this role to members whose connected accounts pass its checks, such as account age or data from an app." } else { "A server gives these roles to members whose connected accounts pass their checks, such as account age or data from an app." }).color(pal.muted)).wrap());
            ui.add(Label::new(RichText::new("Discord doesn't tell other members which checks someone passed.").size(pal.meta()).color(pal.muted)).wrap());
        });
    });
}

/// `RUSTCORD_MSG_DEMO=linked` (offline only): a linked role joins the open channel's server and the
/// authors of the four newest messages hold it (once per run).
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !crate::config::offline_mode() || !super::demo("linked") {
        return;
    }
    let Some(g) = cx.state.channels.get(&ch).and_then(|c| c.guild_id) else { return };
    ONCE.call_once(|| {
        let role = Id(7_700_000_000_000_020);
        if let Some(guild) = cx.state.guilds.iter_mut().find(|x| x.id == g) {
            guild.roles.push(Role { id: role, name: "Verified Rustacean".into(), position: 3, color: 0xE0_6C_2D, tags: Some(crate::model::RoleTags { guild_connections: true }), ..Default::default() });
        }
        if let Some(list) = cx.state.messages.get_mut(&ch) {
            for m in list.msgs.iter_mut().rev().take(4) {
                m.member = Some(Member { roles: vec![role], ..Default::default() });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Guild, RoleTags};

    #[test]
    fn only_the_linked_roles_a_member_holds_show_highest_first() {
        let role = |id: u64, position: i32, linked: bool| Role { id: Id(id), position, name: format!("r{id}"), tags: linked.then_some(RoleTags { guild_connections: true }), ..Default::default() };
        let mut state = AppState::default();
        state.guilds.push(Guild { id: Id(1), roles: vec![role(10, 1, true), role(11, 5, true), role(12, 9, false), role(13, 7, true)], ..Default::default() });
        let member = Member { roles: vec![Id(10), Id(11), Id(12)], ..Default::default() };
        let names: Vec<_> = held(&state, Some(Id(1)), Some(&member)).into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["r11", "r10"], "r12 is not linked, r13 is not held");
        assert!(held(&state, None, Some(&member)).is_empty() && held(&state, Some(Id(1)), None).is_empty() && held(&state, Some(Id(2)), Some(&member)).is_empty());
    }

    #[test]
    fn a_role_is_linked_when_its_tags_have_guild_connections_even_as_null() {
        let role = |json: &str| serde_json::from_str::<Role>(json).unwrap();
        assert!(role(r#"{"id":"1","tags":{"guild_connections":null}}"#).linked());
        assert!(role(r#"{"id":"1","tags":{"bot_id":"5","guild_connections":null}}"#).linked());
        assert!(!role(r#"{"id":"1","tags":{"bot_id":"5"}}"#).linked());
        assert!(!role(r#"{"id":"1"}"#).linked() && !role(r#"{"id":"1","tags":null}"#).linked());
        assert!(!role(r#"{"id":"1","tags":"odd"}"#).linked(), "a wrong shape is no tags, not a failed guild");
    }
}
