//! The Invite dialog's friend list: a search field and one row per friend with an Invite button.
//! A click sends the link in that friend's DM (opened first when there is none): one request
//! pair per click, nothing in bulk. The row says "Sending…", "Sent" or "Try again".

use super::*;
use crate::backend::{CommunityCommand, Reply};
use crate::state::social::FriendsTab;

const ROW_H: f32 = 48.0;
/// Rows shown before the list scrolls.
const MAX_ROWS: f32 = 5.0;

/// How a friend's invite stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sent {
    Idle,
    Sending,
    Done,
    Failed(String),
}

fn sent(reply: Option<&Reply>) -> Sent {
    let Some(r) = reply else { return Sent::Idle };
    match r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
        None => Sent::Sending,
        Some(Ok(())) => Sent::Done,
        Some(Err(e)) => Sent::Failed(e.clone()),
    }
}

/// Friends whose name holds `filter` (case-insensitive), in the Friends page's order.
fn matching(state: &AppState, filter: &str) -> Vec<Id> {
    let f = filter.trim().to_lowercase();
    let mut friends = state.friends_tab(FriendsTab::All);
    friends.retain(|&id| f.is_empty() || state.friend_name(id).to_lowercase().contains(&f) || state.users.get(&id).is_some_and(|u| u.username.to_lowercase().contains(&f)));
    friends
}

/// The friend list of the Invite dialog. `link` is None while the link is still being made.
pub(super) fn friend_list(
    ui: &mut egui::Ui,
    (state, images, cmd): (&AppState, &mut super::super::images::ImageCache, &crate::backend::CommandSender),
    m: &mut ServerMenuUi,
    pal: &Pal,
    theme: &crate::theme::Theme,
    link: Option<&str>,
) {
    field_label(ui, theme, "Or send it to a friend");
    let friends = matching(state, &m.friend_filter);
    let have_any = !state.friends_tab(FriendsTab::All).is_empty();
    ui.add_enabled(have_any, TextEdit::singleline(&mut m.friend_filter).hint_text("Search for friends").desired_width(f32::INFINITY));
    ui.add_space(4.0);
    if friends.is_empty() {
        let text = if have_any { "No friend matches that." } else { "Add friends to invite them from here." };
        ui.label(RichText::new(text).color(pal.muted));
        return;
    }
    let mut send = None;
    egui::ScrollArea::vertical().max_height(ROW_H * MAX_ROWS).auto_shrink([false, true]).id_salt("rc_invite_friends").show_rows(ui, ROW_H, friends.len(), |ui, range| {
        for &id in &friends[range] {
            let progress = sent(m.sent.get(&id));
            ui.horizontal(|ui| {
                ui.set_height(ROW_H);
                ui.spacing_mut().item_spacing.x = 12.0;
                let name = state.friend_name(id);
                if let Some(u) = state.users.get(&id) {
                    let url = super::super::images::user_avatar_url(None, u, None, 64, false);
                    super::super::images::avatar(ui, images, &url, 32.0, false, Some((id, &name)));
                }
                let button_w = 84.0;
                ui.allocate_ui_with_layout(vec2((ui.available_width() - button_w - 12.0).max(40.0), 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(&name).color(pal.text)).truncate().selectable(false)));
                let (label, kind, enabled) = match &progress {
                    Sent::Idle => ("Invite", Btn::Secondary, link.is_some()),
                    Sent::Sending => ("Sending…", Btn::Secondary, false),
                    Sent::Done => ("Sent", Btn::Positive, false),
                    Sent::Failed(_) => ("Try again", Btn::Secondary, link.is_some()),
                };
                let resp = ui.allocate_ui(vec2(button_w, 32.0), |ui| button(ui, pal, kind, label, enabled)).inner;
                let resp = if let Sent::Failed(e) = &progress { resp.on_hover_text(e.as_str()) } else { resp };
                if resp.clicked() {
                    send = Some(id);
                }
            });
        }
    });
    let failed = friends.iter().find_map(|id| match sent(m.sent.get(id)) {
        Sent::Failed(e) => Some(e),
        _ => None,
    });
    if let Some(e) = failed {
        error_text(ui, theme, &e);
    }
    if let (Some(user_id), Some(link)) = (send, link) {
        let reply = Reply::default();
        m.sent.insert(user_id, reply.clone());
        let dm = state.dm_with(user_id);
        cmd.send(Command::Community(CommunityCommand::InviteFriend { user_id, dm, link: link.to_owned(), reply }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::User;
    use crate::model::Relationship;

    fn friends(names: &[(u64, &str)]) -> AppState {
        let mut s = AppState::default();
        for &(id, name) in names {
            s.users.insert(Id(id), User { id: Id(id), username: name.into(), ..Default::default() });
            s.social.relationships.insert(Id(id), Relationship { id: Id(id), kind: 1, ..Default::default() });
        }
        s
    }

    #[test]
    fn the_filter_matches_names_in_any_case() {
        let s = friends(&[(1, "Ann"), (2, "bob"), (3, "Annabel")]);
        assert_eq!(matching(&s, "").len(), 3);
        assert_eq!(matching(&s, " ANN "), [Id(1), Id(3)]);
        assert!(matching(&s, "zed").is_empty());
    }

    #[test]
    fn a_reply_tells_how_the_invite_stands() {
        assert_eq!(sent(None), Sent::Idle);
        let r = Reply::default();
        assert_eq!(sent(Some(&r)), Sent::Sending);
        *r.lock().unwrap() = Some(Ok(()));
        assert_eq!(sent(Some(&r)), Sent::Done);
        *r.lock().unwrap() = Some(Err("no".into()));
        assert_eq!(sent(Some(&r)), Sent::Failed("no".into()));
    }
}
