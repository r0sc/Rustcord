//! "Hide muted channels" and the folded categories follow the account: the account's settings are
//! read into the view when a server's list is drawn (and again whenever the account's change), and
//! a click that changes the view (the server menu, a category's header or menu) is written back
//! in one request. Nothing is written without such a click.

use super::*;
use crate::backend::NotificationPatch;
use std::collections::BTreeSet;

/// What the account and the view say about one server's list.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    hide_muted: bool,
    collapsed: BTreeSet<Id>,
}

/// The account's side: `categories` are the server's category ids.
fn account_look(s: &AppState, guild_id: Id, categories: &[Id]) -> Look {
    let Some(g) = s.guild_settings.get(&Some(guild_id)) else { return Look::default() };
    Look { hide_muted: g.hide_muted_channels, collapsed: categories.iter().copied().filter(|c| g.collapsed_channels.contains(c)).collect() }
}

fn view_look(v: &ViewState, guild_id: Id, categories: &[Id]) -> Look {
    Look { hide_muted: v.hide_muted.contains(&guild_id), collapsed: categories.iter().copied().filter(|c| v.collapsed_categories.contains(c)).collect() }
}

/// The request that takes the account's look to the view's (None = they agree).
fn patch(account: &Look, view: &Look, categories: &[Id]) -> Option<NotificationPatch> {
    let hide_muted = (account.hide_muted != view.hide_muted).then_some(view.hide_muted);
    let collapsed: Vec<_> = categories.iter().filter(|c| account.collapsed.contains(c) != view.collapsed.contains(c)).map(|c| (*c, view.collapsed.contains(c))).collect();
    (hide_muted.is_some() || !collapsed.is_empty()).then_some(NotificationPatch { hide_muted, collapsed, ..Default::default() })
}

/// `listed`: the server's list is drawn (categories known); the others only track Hide muted.
fn memory(guild_id: Id, listed: bool) -> egui::Id {
    egui::Id::unique(("rc_view_sync", guild_id.0, listed))
}

/// Hide muted channels for the servers whose list is not drawn: the server icon's menu changes the
/// view, and the click is written now, not when that server is next opened.
pub(super) fn sync_unlisted(ctx: &egui::Context, cx: &mut UiCx<'_>, open: Option<Id>) {
    let guilds: Vec<Id> = cx.state.guild_settings.keys().filter_map(|g| *g).filter(|g| Some(*g) != open).collect();
    for g in guilds {
        run(ctx, cx, g, &[], false);
    }
}

/// Runs once per drawn list. `categories` are all of the server's categories (muted or not).
pub(super) fn sync(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, categories: &[Id]) {
    run(ctx, cx, guild_id, categories, true);
}

fn run(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, categories: &[Id], listed: bool) {
    let account = account_look(cx.state, guild_id, categories);
    let view = view_look(cx.view, guild_id, categories);
    // (the account's look as last read, the view's as last seen)
    let seen: Option<(Look, Look)> = ctx.data(|d| d.get_temp(memory(guild_id, listed)));
    let next = match seen {
        Some((acc, last)) if acc == account => {
            if view == last {
                return;
            }
            // A click changed the view: write it back (the account's answer lands as a change).
            if let Some(p) = patch(&account, &view, categories) {
                cx.cmd.send(Command::Account(AccountCommand::UpdateGuildNotifications { guild_id: Some(guild_id), patch: p }));
            }
            (account, view)
        }
        _ => {
            // First sight or the account changed: the account wins.
            adopt(cx.view, guild_id, categories, &account);
            (account.clone(), account)
        }
    };
    remember(ctx, guild_id, listed, next);
}

/// Stores what `run` saw. The other path tracks Hide muted too: it must not see this click again
/// and write it twice (a server left before the account's answer, or a failed write, would resend it).
fn remember(ctx: &egui::Context, guild_id: Id, listed: bool, next: (Look, Look)) {
    ctx.data_mut(|d| {
        let other = memory(guild_id, !listed);
        if let Some((mut acc, mut last)) = d.get_temp::<(Look, Look)>(other) {
            (acc.hide_muted, last.hide_muted) = (next.0.hide_muted, next.1.hide_muted);
            d.insert_temp(other, (acc, last));
        }
        d.insert_temp(memory(guild_id, listed), next);
    });
}

fn adopt(v: &mut ViewState, guild_id: Id, categories: &[Id], look: &Look) {
    if look.hide_muted {
        v.hide_muted.insert(guild_id);
    } else {
        v.hide_muted.remove(&guild_id);
    }
    for c in categories {
        if look.collapsed.contains(c) {
            v.collapsed_categories.insert(*c);
        } else {
            v.collapsed_categories.remove(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(hide: bool, shut: &[u64]) -> Look {
        Look { hide_muted: hide, collapsed: shut.iter().map(|i| Id(*i)).collect() }
    }

    #[test]
    fn agreeing_looks_write_nothing() {
        assert_eq!(patch(&look(true, &[1]), &look(true, &[1]), &[Id(1), Id(2)]), None);
    }

    #[test]
    fn one_click_is_one_request_with_only_what_changed() {
        let cats = [Id(1), Id(2), Id(3)];
        let p = patch(&look(false, &[1]), &look(true, &[1, 2, 3]), &cats).unwrap();
        assert_eq!((p.hide_muted, p.collapsed), (Some(true), vec![(Id(2), true), (Id(3), true)]));
        let open = patch(&look(false, &[1, 2]), &look(false, &[2]), &cats).unwrap();
        assert_eq!((open.hide_muted, open.collapsed), (None, vec![(Id(1), false)]));
    }

    #[test]
    fn the_account_fills_the_view_for_this_servers_categories_only() {
        let mut v = ViewState::default();
        v.collapsed_categories.extend([Id(1), Id(99)]);
        adopt(&mut v, Id(10), &[Id(1), Id(2)], &look(true, &[2]));
        assert!(v.hide_muted.contains(&Id(10)));
        assert_eq!(v.collapsed_categories, std::collections::HashSet::from([Id(2), Id(99)]));
    }

    #[test]
    fn a_hide_muted_click_seen_by_one_path_is_not_written_again_by_the_other() {
        let ctx = egui::Context::default();
        let g = Id(10);
        // The server was seen unlisted (account: off), then opened (its categories 1, 2).
        remember(&ctx, g, false, (look(false, &[]), look(false, &[])));
        remember(&ctx, g, true, (look(false, &[1]), look(false, &[1])));
        // A click in the open list turns Hide muted on and is written: (account as read, view now).
        remember(&ctx, g, true, (look(false, &[1]), look(true, &[1])));
        let unlisted: (Look, Look) = ctx.data(|d| d.get_temp(memory(g, false))).unwrap();
        assert_eq!(unlisted, (look(false, &[]), look(true, &[])), "leaving the server sees no new click");
        let listed: (Look, Look) = ctx.data(|d| d.get_temp(memory(g, true))).unwrap();
        assert_eq!(listed.1, look(true, &[1]), "the open list keeps its categories");
    }
}
