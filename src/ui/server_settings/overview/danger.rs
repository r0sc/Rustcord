//! The owner's part of Server overview: "Server ownership" (hand the server to a member, behind
//! an acknowledgement and the 2FA prompt) and the danger zone. The drafts live in egui memory
//! under the guild's id; nothing is sent until the dialog's own button is clicked. The Delete
//! server question belongs to the whole Server Settings layer (the red nav row opens it from
//! any page), so the shell draws it: `open_delete`, `delete_dialog`.

use super::*;
use crate::ui::{dialog_closable, dialog_text};

#[derive(Clone, Default)]
struct Form {
    transfer: Option<Transfer>,
}

#[derive(Clone, Default)]
struct Transfer {
    query: String,
    pick: Option<Id>,
    ack: bool,
}

fn form_id(guild_id: Id) -> egui::Id {
    egui::Id::unique(("rc_server_danger", guild_id.0))
}

/// Where the Delete server question keeps what has been typed of the name (None = closed).
fn delete_id(guild_id: Id) -> egui::Id {
    egui::Id::unique(("rc_server_delete", guild_id.0))
}

/// Opens the Delete server question (the Overview button, the red nav row).
pub(in crate::ui::server_settings) fn open_delete(ctx: &egui::Context, guild_id: Id) {
    ctx.data_mut(|d| d.insert_temp(delete_id(guild_id), Some(String::new())));
}

/// Opens Transfer ownership with `user_id` already picked (the member menu's entry): the Overview page
/// draws the dialog, so the caller opens that page too (`server_settings::open_transfer`). The member
/// need not be in the loaded member list.
pub(in crate::ui::server_settings) fn open_transfer(ctx: &egui::Context, guild_id: Id, user_id: Id) {
    let form = Form { transfer: Some(Transfer { pick: Some(user_id), ..Transfer::default() }) };
    ctx.data_mut(|d| d.insert_temp(form_id(guild_id), form));
}

/// Whether the server's owner (me) may hand it to this member: not a bot, not me.
pub(in crate::ui) fn can_hand_to(state: &AppState, guild_id: Id, user_id: Id) -> bool {
    let user = state.users.get(&user_id).or_else(|| state.find_member(guild_id, user_id).and_then(|m| m.user.as_ref()));
    state.account_check(&AccountCommand::TransferOwnership { guild_id, user_id }).is_ok() && !user.is_some_and(|u| u.bot)
}

/// Members I could hand the server to: not me, not a bot, matching `q` by name, nick or id.
fn candidates(state: &AppState, guild_id: Id, q: &str) -> Vec<Id> {
    let q = q.trim().to_lowercase();
    let listed = (state.member_lists.get(&guild_id).into_iter().flat_map(|l| &l.items)).filter_map(|it| match it {
        MemberListItem::Member { member, .. } => Some(member),
        MemberListItem::Group { .. } => None,
    });
    let found = (state.chat.member_search.iter()).filter(|s| !q.is_empty() && s.guild_id == guild_id).flat_map(|s| &s.members);
    let mut ids = Vec::new();
    for m in listed.chain(found) {
        let Some(u) = &m.user else { continue };
        let hit = q.is_empty() || [Some(u.username.as_str()), u.global_name.as_deref(), m.nick.as_deref()].into_iter().flatten().any(|n| n.to_lowercase().contains(&q)) || u.id.to_string() == q;
        if hit && !u.bot && !state.is_me(u.id) && !ids.contains(&u.id) {
            ids.push(u.id);
        }
    }
    ids
}

/// The page's owner-only block. Nothing for anyone else.
pub(super) fn ownership(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let pal = Pal::new(cx.theme);
    let give = AccountCommand::TransferOwnership { guild_id, user_id: Id(0) };
    if cx.state.guild(guild_id).is_none_or(|g| !cx.state.is_me(g.owner_id)) {
        return;
    }
    section(ui, cx.theme, "Server ownership");
    hint(ui, cx.theme, "Give this server to another member. Only they can give it back.");
    ui.add_space(8.0);
    let fid = form_id(guild_id);
    // `RUSTCORD_TRANSFER_DEMO=1` (offline only): once, the dialog opens as the member menu's entry opens it,
    // for the first cached user who is not me or a bot.
    if crate::config::offline_mode() && std::env::var_os("RUSTCORD_TRANSFER_DEMO").is_some() && !ui.data(|d| d.get_temp::<bool>(fid.with("demo")).unwrap_or(false)) {
        ui.data_mut(|d| d.insert_temp(fid.with("demo"), true));
        let mut users: Vec<Id> = cx.state.users.values().filter(|u| !u.bot && !cx.state.is_me(u.id)).map(|u| u.id).collect();
        users.sort();
        if let Some(&id) = users.first() {
            open_transfer(ui.ctx(), guild_id, id);
        }
    }
    let mut form: Form = ui.data(|d| d.get_temp(fid)).unwrap_or_default();
    if button(ui, &pal, Btn::Secondary, "Transfer ownership", true).on_hover_text("Choose the new owner").clicked() {
        form.transfer = Some(Transfer::default());
    }
    transfer_dialog(ui.ctx(), cx, guild_id, &mut form, give.op());
    section(ui, cx.theme, "Delete server");
    hint(ui, cx.theme, "Deletes the server, its channels and messages for everyone. This can't be undone.");
    ui.add_space(8.0);
    if danger_button(ui, &pal, "Delete server", true).clicked() {
        open_delete(ui.ctx(), guild_id);
    }
    ui.data_mut(|d| d.insert_temp(fid, form));
}

/// Whether `typed` is the server's name (case and edge spaces count the way Discord's field does: exactly).
fn name_matches(typed: &str, name: &str) -> bool {
    !name.is_empty() && typed.trim() == name
}

/// Whether the Delete server question is open (Esc then answers it, not the layer).
pub(in crate::ui::server_settings) fn delete_open(ctx: &egui::Context, guild_id: Id) -> bool {
    matches!(ctx.data(|d| d.get_temp::<Option<String>>(delete_id(guild_id))), Some(Some(_)))
}

/// The Delete server question while it is open (drawn by the shell on every page).
pub(in crate::ui::server_settings) fn delete_dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    let id = delete_id(guild_id);
    let Some(Some(mut typed)) = ctx.data(|d| d.get_temp::<Option<String>>(id)) else { return };
    let kept = run_delete_dialog(ctx, cx, guild_id, &mut typed);
    ctx.data_mut(|d| d.insert_temp(id, kept.then_some(typed)));
}

/// One frame of the question: false once it is answered or gone.
fn run_delete_dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, typed: &mut String) -> bool {
    let theme = cx.theme.clone();
    let op = AccountCommand::DeleteGuild { guild_id }.op();
    let status = cx.state.account.ops.get(&op).cloned();
    // Gone: the gateway's GUILD_DELETE removed it; leave its settings.
    if matches!(status, Some(OpState::Done(_))) {
        cx.state.account.ops.remove(&op);
        cx.view.server_settings = None;
        return false;
    }
    let busy = status == Some(OpState::Pending);
    let name = cx.state.guild(guild_id).map(|g| g.name.clone()).unwrap_or_default();
    let esc = !cx.view.dialog_open() && !busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let ok = name_matches(typed, &name) && !busy;
    let mut enter = false;
    let resp = dialog_closable(ctx, &theme, "rc_delete_server", 440.0, &format!("Delete {name}"), !busy, |ui| {
        dialog_text(ui, &theme, &format!("This deletes {name} for everyone. Type the server's name to confirm."));
        ui.add_enabled_ui(!busy, |ui| {
            let r = ui.add(TextEdit::singleline(typed).hint_text("Server name").desired_width(f32::INFINITY));
            if r.ctx.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, &theme, e);
        }
        crate::ui::dialog_buttons(ui, &theme, if busy { "Deleting…" } else { "Delete server" }, true, ok)
    });
    if (resp.inner == Some(true) || enter && ok) && cx.state.account_check(&AccountCommand::DeleteGuild { guild_id }).is_ok() && cx.state.account.begin(op) {
        cx.cmd.send(Command::Account(AccountCommand::DeleteGuild { guild_id }));
    } else if !busy && (esc || resp.inner == Some(false) || resp.should_close()) {
        cx.state.account.ops.remove(&op);
        return false;
    }
    true
}

fn transfer_dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, form: &mut Form, op: AccountOp) {
    let Some(t) = form.transfer.as_mut() else { return };
    let (theme, pal) = (cx.theme.clone(), Pal::new(cx.theme));
    let status = cx.state.account.ops.get(&op).cloned();
    // Done: the gateway's GUILD_UPDATE already moved the crown; the block disappears with it.
    if matches!(status, Some(OpState::Done(_))) {
        cx.state.account.ops.remove(&op);
        form.transfer = None;
        return;
    }
    let busy = status == Some(OpState::Pending);
    let ids = candidates(cx.state, guild_id, &t.query);
    let server = cx.state.guild(guild_id).map(|g| g.name.clone()).unwrap_or_default();
    let mut query_changed = false;
    let esc = !cx.view.dialog_open() && !busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let mut shown: Vec<(Id, String, String)> = Vec::new();
    // The member the menu picked comes first, even when the loaded list or the search lacks them.
    let picked = t.pick;
    for id in picked.into_iter().chain(ids.iter().copied().filter(|i| Some(*i) != picked)).take(8) {
        let m = super::super::members::member_of(cx.state, guild_id, id);
        match m.and_then(|m| m.user.as_ref()).or_else(|| cx.state.users.get(&id)) {
            Some(u) => shown.push((id, cx.state.member_display_name(Some(guild_id), u, m), format!("@{}", u.username))),
            None if picked == Some(id) => shown.push((id, id.to_string(), String::new())),
            None => {}
        }
    }
    let resp = dialog_closable(ctx, &theme, "rc_transfer_owner", 520.0, "Transfer ownership", !busy, |ui| {
        dialog_text(ui, &theme, &format!("Choose who owns {server} from now on."));
        ui.add_enabled_ui(!busy, |ui| {
            query_changed = search_field(ui, &mut t.query, "Search by name or ID");
            if shown.is_empty() {
                empty(ui, &pal, if t.query.trim().is_empty() { "Search to find members." } else { "No members found." });
            }
            for (id, name, user) in &shown {
                if radio_row(ui, &pal, &format!("{name}  {user}"), t.pick == Some(*id), true).clicked() {
                    t.pick = Some(*id);
                }
            }
            ui.add_space(8.0);
            crate::ui::server_menu::check_row(ui, &pal, &format!("I understand this is permanent: only the new owner can give {server} back."), &mut t.ack, !busy);
        });
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, &theme, e);
        }
        crate::ui::dialog_buttons(ui, &theme, if busy { "Transferring…" } else { "Transfer ownership" }, true, t.pick.is_some() && t.ack && !busy)
    });
    let pick = t.pick;
    let (go, cancel) = (resp.inner == Some(true), !busy && (esc || resp.inner == Some(false) || resp.should_close()));
    if query_changed {
        let q = t.query.trim().to_lowercase();
        if cx.state.need_member_search(guild_id, &q, 100) {
            cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id, query: q, limit: 100 }));
        }
    }
    if go && let Some(user_id) = pick {
        let cmd = AccountCommand::TransferOwnership { guild_id, user_id };
        if cx.state.account_check(&cmd).is_ok() && cx.state.account.begin(op) {
            cx.cmd.send(Command::Account(cmd));
        }
    }
    if cancel {
        cx.state.account.ops.remove(&op);
        form.transfer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_needs_the_exact_name() {
        assert!(name_matches("Rust Workshop", "Rust Workshop"));
        assert!(name_matches("  Rust Workshop ", "Rust Workshop"));
        assert!(!name_matches("rust workshop", "Rust Workshop"));
        assert!(!name_matches("", ""));
    }

    #[test]
    fn the_owner_may_hand_the_server_to_a_member_who_is_not_a_bot() {
        let mut state = AppState::default();
        let user = |id: u64, bot: bool| crate::model::User { id: Id(id), bot, ..Default::default() };
        state.me = Some(user(1, false));
        state.guilds.push(crate::model::Guild { id: Id(10), owner_id: Id(1), ..Default::default() });
        state.guilds.push(crate::model::Guild { id: Id(11), owner_id: Id(2), ..Default::default() });
        state.users.insert(Id(2), user(2, false));
        state.users.insert(Id(3), user(3, true));
        assert!(can_hand_to(&state, Id(10), Id(2)));
        assert!(!can_hand_to(&state, Id(10), Id(3)), "a bot cannot own a server");
        assert!(!can_hand_to(&state, Id(10), Id(1)), "not to myself");
        assert!(!can_hand_to(&state, Id(11), Id(2)), "only the owner may");
        assert!(can_hand_to(&state, Id(10), Id(99)), "a member nobody has loaded is still a member");
    }

    #[test]
    fn the_menu_opens_the_dialog_with_that_member_picked() {
        let ctx = egui::Context::default();
        open_transfer(&ctx, Id(10), Id(99));
        let form: Form = ctx.data(|d| d.get_temp(form_id(Id(10)))).expect("the form");
        assert_eq!(form.transfer.map(|t| (t.pick, t.ack)), Some((Some(Id(99)), false)));
        assert!(ctx.data(|d| d.get_temp::<Form>(form_id(Id(11)))).is_none());
    }

    #[test]
    fn the_form_id_is_per_server() {
        assert_ne!(form_id(Id(1)), form_id(Id(2)));
        assert_eq!(form_id(Id(1)), form_id(Id(1)));
    }
}
