//! Edit emoji: rename one emoji and choose who may use it (everyone, or only members with some of
//! the picked roles). The roles are not in the cached guild, so the dialog reads the emoji list
//! (`GET /guilds/{g}/emojis`, `AccountState::extras`) and keeps Save off until it has them; saving
//! without them would let everyone use a restricted emoji.

use super::*;
use crate::api::guild_admin::{EmojiInfo, Extra, ExtraKind};
use crate::ui::{dialog_closable, dialog_text};

/// The open dialog's draft.
#[derive(Debug)]
pub(in crate::ui::server_settings) struct Edit {
    id: Id,
    name: String,
    limited: bool,
    roles: Vec<Id>,
    /// The saved roles came in (they fill `limited` and `roles` once).
    synced: bool,
    /// The list was asked for again because it lacked this emoji (someone added it meanwhile).
    refetched: bool,
}

impl Edit {
    pub(in crate::ui::server_settings) fn new(id: Id, name: &str) -> Self {
        Self { id, name: name.to_owned(), limited: false, roles: Vec::new(), synced: false, refetched: false }
    }

    /// Takes the saved roles of this emoji out of the list.
    fn sync(&mut self, list: &[EmojiInfo]) {
        // An emoji missing from the list stays unsynced: saving would send no roles and lift its limit.
        if let Some(e) = list.iter().find(|e| e.id == self.id) {
            self.roles.clone_from(&e.roles);
            self.limited = !e.roles.is_empty();
            self.synced = true;
        }
    }

    /// Why Save is off, if it is.
    fn problem(&self) -> Option<&'static str> {
        if !valid_emoji_name(&self.name) {
            return Some("Names have 2-32 letters, numbers or _.");
        }
        if !self.synced {
            return Some(if self.refetched { "Close this and reopen the page to load the emoji's roles." } else { "Waiting for the emoji's roles." });
        }
        (self.limited && self.roles.is_empty()).then_some("Pick at least one role, or let everyone use it.")
    }

    /// The roles to send: none when everyone may use it.
    fn roles_to_send(&self) -> Vec<Id> {
        if self.limited { self.roles.clone() } else { Vec::new() }
    }
}

/// Asks for the emoji list; offline a sample takes its place (the first emoji is limited to the
/// server's first non-everyone role).
pub(in crate::ui::server_settings) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if cx.state.account_check(&AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Emojis }).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        // `RUSTCORD_EMOJI_DEMO` (offline only): a server without emoji gets three, for the rows.
        if std::env::var_os("RUSTCORD_EMOJI_DEMO").is_some()
            && let Some(g) = cx.state.guilds.iter_mut().find(|g| g.id == guild_id && g.emojis.is_empty())
        {
            g.emojis = ["party_parrot", "pog", "wave"].iter().zip(101u64..).map(|(n, i)| crate::model::CustomEmoji { id: Id(i), name: (*n).to_owned(), animated: false, available: true }).collect();
        }
        let role = cx.state.guild(guild_id).and_then(|g| g.roles.iter().find(|r| r.id != guild_id)).map(|r| r.id);
        let list = (cx.state.guild(guild_id).into_iter().flat_map(|g| &g.emojis)).enumerate().map(|(i, e)| EmojiInfo { id: e.id, name: e.name.clone(), roles: if i == 0 { role.into_iter().collect() } else { Vec::new() } });
        cx.state.account.extras.apply(guild_id, ExtraKind::Emojis, Ok(Extra::Emojis(list.collect())));
        // `RUSTCORD_EMOJI_DEMO=edit` (offline only): Edit emoji is open for the first emoji.
        if std::env::var("RUSTCORD_EMOJI_DEMO").is_ok_and(|v| v == "edit")
            && let Some(e) = cx.state.guild(guild_id).and_then(|g| g.emojis.first())
        {
            cx.view.server_settings_ui.emoji_edit = Some(Edit::new(e.id, &e.name));
        }
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Emojis);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Emojis }));
}

/// One frame of the dialog while `ServerSettingsUi::emoji_edit` is set.
pub(in crate::ui::server_settings) fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    let Some(mut edit) = cx.view.server_settings_ui.emoji_edit.take() else { return };
    let (theme, pal) = (cx.theme.clone(), Pal::new(cx.theme));
    let op = AccountCommand::UpdateEmoji { guild_id, emoji_id: edit.id, name: String::new(), roles: Vec::new() }.op();
    let status = cx.state.account.ops.get(&op).cloned();
    if matches!(status, Some(OpState::Done(_))) {
        // Saved: its roles are asked for again so the next edit starts from them.
        cx.state.account.ops.remove(&op);
        fetch(cx, guild_id);
        return;
    }
    let busy = status == Some(OpState::Pending);
    let extras = &cx.state.account.extras;
    let list = if extras.guild_id == guild_id { extras.emojis.as_ref() } else { None };
    if let Some(Ok(l)) = list
        && !edit.synced
    {
        edit.sync(l);
    }
    let load_error = match list {
        Some(Err(e)) => Some(e.clone()),
        _ => None,
    };
    if !edit.synced && !edit.refetched && matches!(list, Some(Ok(_))) {
        edit.refetched = true;
        fetch(cx, guild_id);
    }
    let roles: Vec<(Id, String)> = cx.state.guild(guild_id).map_or_else(Vec::new, |g| sorted_roles(&g.roles).into_iter().filter(|r| r.id != guild_id).map(|r| (r.id, r.name.clone())).collect());
    let url = cdn::emoji_url(edit.id, false, EMOJI_PX);
    let preview = cx.images.get(ctx, &url, EMOJI_PX, false);
    let esc = !cx.view.dialog_open() && !busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let (mut retry, mut enter) = (false, false);
    let problem = edit.problem();
    let resp = dialog_closable(ctx, &theme, "rc_emoji_edit", 460.0, "Edit emoji", !busy, |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                match preview {
                    Some(t) => egui::Image::from_texture(t).maintain_aspect_ratio(true).fit_to_exact_size(rect.size()).paint_at(ui, rect),
                    None => {
                        ui.painter().rect_filled(rect, (pal.radius / 2).max(2), pal.tk.hover);
                    }
                }
                let r = ui.add(TextEdit::singleline(&mut edit.name).char_limit(32).prefix(":").suffix(":").desired_width(f32::INFINITY));
                if r.ctx.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            field_label(ui, &theme, "Who can use it");
            if radio_row(ui, &pal, "Everyone", !edit.limited, edit.synced).clicked() {
                edit.limited = false;
            }
            if radio_row(ui, &pal, "Only members with a role I pick", edit.limited, edit.synced).clicked() {
                edit.limited = true;
            }
            if let Some(e) = &load_error {
                error_text(ui, &theme, e);
                retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
            } else if !edit.synced {
                hint(ui, &theme, "Loading…");
            }
            if edit.limited {
                egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                    for (id, name) in &roles {
                        let mut on = edit.roles.contains(id);
                        let before = on;
                        crate::ui::server_menu::check_row(ui, &pal, name, &mut on, true);
                        if on != before {
                            edit.roles.retain(|r| r != id);
                            if on {
                                edit.roles.push(*id);
                            }
                        }
                    }
                    if roles.is_empty() {
                        empty(ui, &pal, "This server has no roles yet.");
                    }
                });
            } else {
                dialog_text(ui, &theme, "Anyone in the server can use it.");
            }
        });
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, &theme, e);
        } else if let Some(why) = problem.filter(|_| edit.synced) {
            error_text(ui, &theme, why);
        }
        crate::ui::dialog_buttons(ui, &theme, if busy { "Saving…" } else { "Save" }, false, problem.is_none() && !busy)
    });
    let go = resp.inner == Some(true) || (enter && problem.is_none());
    let cancel = !busy && (esc || resp.inner == Some(false) || resp.should_close());
    if retry {
        fetch(cx, guild_id);
    }
    if go && !busy {
        let cmd = AccountCommand::UpdateEmoji { guild_id, emoji_id: edit.id, name: edit.name.clone(), roles: edit.roles_to_send() };
        if cx.state.account_check(&cmd).is_ok() && cx.state.account.begin(op) {
            cx.cmd.send(Command::Account(cmd));
        }
    }
    if cancel {
        cx.state.account.ops.remove(&op);
        return;
    }
    cx.view.server_settings_ui.emoji_edit = Some(edit);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: u64, roles: &[u64]) -> EmojiInfo {
        EmojiInfo { id: Id(id), name: "x".into(), roles: roles.iter().map(|r| Id(*r)).collect() }
    }

    #[test]
    fn save_waits_for_the_saved_roles() {
        let mut e = Edit::new(Id(1), "party");
        assert!(e.problem().is_some(), "not loaded yet");
        e.sync(&[info(2, &[]), info(1, &[7, 8])]);
        assert_eq!((e.limited, e.roles.clone()), (true, vec![Id(7), Id(8)]));
        assert_eq!(e.problem(), None);
        assert_eq!(e.roles_to_send(), [Id(7), Id(8)]);
    }

    #[test]
    fn everyone_sends_no_roles_and_a_limit_needs_one() {
        let mut e = Edit::new(Id(1), "party");
        e.sync(&[info(1, &[7])]);
        e.limited = false;
        assert!(e.roles_to_send().is_empty(), "the picked roles are kept but not sent");
        e.limited = true;
        e.roles.clear();
        assert!(e.problem().is_some());
    }

    #[test]
    fn an_emoji_missing_from_the_list_cannot_be_saved() {
        let mut e = Edit::new(Id(1), "party");
        e.sync(&[info(2, &[])]);
        assert!(!e.synced);
        assert!(e.problem().is_some());
    }

    #[test]
    fn the_name_is_checked() {
        let mut e = Edit::new(Id(1), "a");
        e.sync(&[info(1, &[])]);
        assert!(e.problem().is_some());
        e.name = "party_parrot".into();
        assert_eq!(e.problem(), None);
        e.name = "no spaces".into();
        assert!(e.problem().is_some());
    }
}
