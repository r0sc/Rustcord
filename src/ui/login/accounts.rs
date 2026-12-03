//! Several accounts (up to five): switching to a saved one, adding another, removing one from this
//! device, and the list on the login screen. Every step is one click of the user; a switch ends the
//! one gateway connection and starts the other account's from its saved token (`auth.rs` swaps the
//! keyring entries, `cache::accounts` keeps who is signed in, each account has its own cache file).

use crate::backend::Command;
use crate::cache::accounts::{self, SavedAccount};
use crate::model::Id;
use crate::state::AppState;
use crate::ui::{Screen, UiCx, ViewState};
use egui::{Color32, Frame, Margin, Rect, Sense, Vec2, pos2, vec2};

/// Row height in the list and in the switcher flyout.
pub(in crate::ui) const ROW_H: f32 = 44.0;

/// What `switch_to` needs from the signed-in side, split out so the state change is testable: the
/// other account's snapshot comes in as an argument (the test never reads the real cache folder).
fn load_state(snapshot: Option<crate::cache::Snapshot>, account: Option<&SavedAccount>, previous: &mut AppState) -> AppState {
    previous.reset();
    let mut loaded = snapshot.map(AppState::from_snapshot).unwrap_or_default();
    // No cache yet: the user panel shows the saved name and picture (and the id is known to a logout) until READY.
    if loaded.me.is_none() {
        loaded.me = account.map(SavedAccount::user);
    }
    // This device's games and rich-presence apps are not an account's (`AppState::reset` keeps them).
    let mut state = loaded;
    state.activity = std::mem::take(&mut previous.activity);
    state.rpc = std::mem::take(&mut previous.rpc);
    state
}

/// Signs in as a saved account (one click): the current account's cache and token entry are kept,
/// the one connection moves to the other account. Never retried: a token that no longer works ends
/// in the login screen through the usual "token rejected" path.
pub(in crate::ui) fn switch_to(cx: &mut UiCx<'_>, id: Id) {
    let list = accounts::get().list;
    let Some(target) = list.iter().find(|a| a.id == id.0).cloned() else { return };
    if cx.state.me.as_ref().is_some_and(|u| u.id == id) {
        // The row of the account that is open: nothing to switch, the login screen of "Add account" goes.
        cx.view.login_form = super::LoginForm::default();
        cx.view.screen = Screen::Main;
        return;
    }
    if target.signed_out {
        open_login(cx, Some(target)); // its token is gone: the login screen, not a switch
        return;
    }
    let from = filed_from(cx.state.me.as_ref(), &list, id.0);
    let offline = crate::config::offline_mode();
    let token = if offline {
        None
    } else {
        match crate::auth::activate(from, id.0) {
            Ok(t) => Some(t),
            Err(e) => {
                // The entry stays, signed out; nothing is retried.
                accounts::update(|a| a.sign_out(id.0));
                cx.view.toast(format!("Could not switch to {}: {e}", target.name), true);
                open_login(cx, Some(SavedAccount { signed_out: true, ..target }));
                return;
            }
        }
    };
    // The account it leaves keeps what it had loaded.
    if from.is_some() && cx.state.has_data && !offline {
        let snap = cx.state.to_snapshot();
        std::thread::spawn(move || {
            if let Err(e) = crate::cache::save_snapshot(&snap) {
                eprintln!("rustcord: cache save failed: {e}");
            }
        });
    }
    cx.cmd.send(Command::LeaveVoice);
    accounts::update(|a| a.active = Some(id.0));
    *cx.state = load_state(crate::cache::load_snapshot_of(Some(id.0)), Some(&target), cx.state);
    cx.images.clear();
    // A fresh view: no popouts or open pages of the other account. Its drafts are saved under its id and the
    // new account's loaded; the crash card is the app's, not an account's.
    let drafts = crate::cache::drafts::switch(&cx.view.drafts, Some(id.0));
    *cx.view = ViewState { screen: Screen::Main, drafts, crash: cx.view.crash.take(), ..ViewState::default() };
    if let Some(token) = token {
        cx.cmd.send(Command::Resume { token });
    }
}

/// "Add account": the login screen with a Back control (one click; nothing is sent). The signed-in account
/// stays as it is: its state, its session and the screen behind are untouched, and Back returns to it.
/// Only a successful new login leaves it (`new_login_landed`).
pub(in crate::ui) fn add_account(cx: &mut UiCx<'_>) {
    if accounts::get().full() {
        cx.view.toast("You can be signed in to five accounts. Remove one first.", true);
        return;
    }
    // The current account's token is filed under its own entry before a new sign-in takes `user-token`
    // (only a saved account: an unsaved one would leave an entry no list names).
    if let Some(me) = cx.state.me.as_ref().map(|u| u.id.0).filter(|me| accounts::get().list.iter().any(|a| a.id == *me)) {
        std::thread::spawn(move || {
            crate::auth::remember_active(me);
        });
    }
    open_login(cx, None);
}

/// The login screen, over the open account when there is one (Back returns to it): `target`: a signed-out account
/// of the list to sign in again.
fn open_login(cx: &mut UiCx<'_>, target: Option<SavedAccount>) {
    cx.view.login_form = super::LoginForm { adding: cx.state.me.is_some(), target, ..Default::default() };
    cx.view.login_busy = false;
    cx.view.login_error = None;
    cx.view.screen = Screen::Login;
}

/// Whose token is filed under its own entry when the account `to` becomes the signed-in one: the signed-in
/// account, when it is one of the list (an unsaved one gets no entry that no list or purge names).
fn filed_from(me: Option<&crate::model::User>, list: &[SavedAccount], to: u64) -> Option<u64> {
    me.map(|u| u.id.0).filter(|f| *f != to && list.iter().any(|a| a.id == *f))
}

/// The login of "Add account" worked (`BackendEvent::LoggedIn`; the backend has closed the old session): the
/// old account's cache and drafts are kept under its id, the memory and the view start over for the new one.
/// Nothing else changes the state: the login card's own buffers are wiped by `on_logged_in` right after.
pub(in crate::ui) fn new_login_landed(state: &mut AppState, images: &mut crate::ui::images::ImageCache, view: &mut ViewState) {
    if !view.login_form.adding {
        return;
    }
    if state.has_data && !crate::config::offline_mode() {
        let snap = state.to_snapshot();
        std::thread::spawn(move || {
            if let Err(e) = crate::cache::save_snapshot(&snap) {
                eprintln!("rustcord: cache save failed: {e}");
            }
        });
    }
    *state = load_state(None, None, state);
    images.clear();
    let drafts = crate::cache::drafts::switch(&view.drafts, None);
    let (form, input) = (std::mem::take(&mut view.login_form), std::mem::take(&mut view.login_input));
    *view = ViewState { drafts, crash: view.crash.take(), login_form: form, login_input: input, ..ViewState::default() };
}

/// Back, at the top of the login card of "Add account" (or "Sign in to <name>"): the account that is still
/// signed in comes back as it was; with none, the plain login screen.
pub(super) fn back_button(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    if !cx.view.login_form.adding && cx.view.login_form.target.is_none() {
        return;
    }
    let muted = crate::ui::messages::Pal::new(cx.theme).muted;
    let back = ui.add_enabled(!cx.view.login_busy, super::text_button(egui::RichText::new("Back").color(muted))).on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.add_space(8.0);
    if back.clicked() {
        super::cancel_qr(&mut cx.view.login_form, cx.cmd);
        let adding = cx.view.login_form.adding;
        cx.view.login_form = super::LoginForm { adding, ..Default::default() }; // drop wipes password and 2FA code
        super::forget_all_history(ui.ctx());
        cx.view.login_error = None;
        if adding {
            cx.view.login_form.adding = false;
            cx.view.screen = Screen::Main;
        }
    }
}

/// Logout (`error` None: the account leaves the list) or a rejected token (`Some`: it stays listed, signed out): ends
/// the session and shows the login screen. Only the
/// signed-in account's own entries go: its id is read before the reset, and the backend closes the
/// gateway and deletes the keyring entries that are that account's (`auth::sign_out`).
pub(in crate::ui) fn end_session(state: &mut AppState, images: &mut crate::ui::images::ImageCache, view: &mut ViewState, cmd: &crate::backend::CommandSender, error: Option<String>) {
    let me = state.me.as_ref().map(|u| u.id.0).filter(|id| *id != 0);
    let error_shown = error.is_some();
    cmd.send(Command::Logout { user: me });
    // The drafts on screen go under this account's id (a logout deletes that file; a rejected token keeps it).
    crate::cache::drafts::switch(&view.drafts, None);
    state.reset();
    images.clear();
    // Fresh view state: login screen, no drafts or other leftovers of this account.
    *view = ViewState { login_error: error, crash: view.crash.take(), ..ViewState::default() };
    std::thread::spawn(move || crate::cache::clear_all(me, error_shown));
}

/// Takes an account that is not the signed-in one off this device: its token, cache and list entry.
pub(in crate::ui) fn remove(cx: &mut UiCx<'_>, id: Id) {
    let Some(account) = accounts::get().list.into_iter().find(|a| a.id == id.0) else { return };
    if cx.state.me.as_ref().is_some_and(|u| u.id == id) {
        return;
    }
    crate::cache::forget(id.0);
    cx.view.toast(format!("Removed {} from this device", account.name), false);
}

/// The saved accounts, newest sign-in last, with the signed-in one marked: `me` is listed even when
/// it was not remembered (it cannot be switched back to).
pub(in crate::ui) fn rows(me: Option<&crate::model::User>) -> Vec<SavedAccount> {
    let mut list = accounts::get().list;
    if let Some(me) = me.filter(|m| m.id.0 != 0 && !list.iter().any(|a| a.id == m.id.0)) {
        list.push(accounts::saved_of(me));
    }
    list
}

/// One account's picture at `rect`.
pub(in crate::ui) fn paint_picture(ui: &mut egui::Ui, cx: &mut UiCx<'_>, account: &SavedAccount, rect: Rect) {
    if account.avatar.is_none() {
        // No picture of its own: the first letter on a neutral disc (the default avatars are not cached).
        let fill = ui.visuals().widgets.inactive.bg_fill;
        ui.painter().circle_filled(rect.center(), rect.width() / 2.0, fill);
        let letter = account.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::new(rect.width() * 0.5, crate::theme::medium_family()), ui.visuals().text_color());
        return;
    }
    let url = crate::api::cdn::avatar_url(&account.user(), 64, false);
    crate::ui::avatar_at(ui, cx.images, &url, rect, false, 1.0);
}

/// The name at `left` of `row`, with "Signed out" under it for an account whose token is gone.
pub(in crate::ui) fn paint_name(ui: &mut egui::Ui, pal: &crate::ui::messages::Pal, account: &SavedAccount, row: Rect, left: f32, max_w: f32, color: Color32) {
    let name = crate::ui::one_line(ui, account.name.clone(), egui::FontId::new(pal.ui(), crate::theme::medium_family()), color, max_w);
    if !account.signed_out {
        ui.painter().galley(pos2(left, row.center().y - name.size().y / 2.0), name, color);
        return;
    }
    let note = crate::ui::one_line(ui, "Signed out".to_owned(), egui::FontId::proportional(pal.meta()), pal.muted, max_w);
    let top = row.center().y - (name.size().y + note.size().y) / 2.0;
    let below = top + name.size().y;
    ui.painter().galley(pos2(left, top), name, color);
    ui.painter().galley(pos2(left, below), note, pal.muted);
}

/// The list beside the card takes this much width and gap (windows of at least `beside`'s width).
pub(super) const SIDE_W: f32 = 300.0;
pub(super) const SIDE_GAP: f32 = 24.0;

/// Whether the saved accounts fit beside the card (`avail`: the panel's width, `card_w` the card's).
pub(super) fn beside(avail: f32, card_w: f32) -> bool {
    !accounts::get().list.is_empty() && avail >= card_w + SIDE_GAP + SIDE_W + 32.0
}

/// The accounts saved on this device, to sign in as one with a click: beside the login card on wide windows
/// (`below` false), else under it (`width` is the card's then). Returns the height it took (the card is
/// centred with it).
pub(super) fn saved_block(ui: &mut egui::Ui, cx: &mut UiCx<'_>, width: f32, below: bool) -> f32 {
    let list = accounts::get().list;
    if list.is_empty() {
        return 0.0;
    }
    let top = ui.cursor().top();
    let pal = crate::ui::messages::Pal::new(cx.theme);
    // The card's own edge: the box lines up with it (its width is the card's inner width plus both strokes).
    let edge = super::edge(&pal);
    if below {
        ui.add_space(16.0);
    }
    let mut chosen = None;
    let mut removed = None;
    ui.allocate_ui_with_layout(vec2(width + 2.0 * edge.width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        Frame::new().fill(pal.tk.raised).stroke(edge).corner_radius(pal.radius).inner_margin(Margin::same(8)).show(ui, |ui| {
            ui.set_width(width - 16.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = if cx.view.login_form.adding { "Or go back to one of your accounts" } else { "Your accounts on this device" };
            ui.add_space(4.0);
            ui.label(egui::RichText::new(title).size(pal.meta()).color(pal.muted));
            ui.add_space(4.0);
            for account in &list {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                let hovered = ui.rect_contains_pointer(row) || resp.has_focus();
                let resp_focus = resp.has_focus();
                if hovered {
                    ui.painter().rect_filled(row, pal.radius.saturating_sub(4).max(2), pal.tk.raised.blend(pal.tk.hover));
                }
                paint_picture(ui, cx, account, Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(28.0)));
                paint_name(ui, &pal, account, row, row.left() + 46.0, row.width() - 48.0 - 36.0, pal.text);
                let sign_in = if account.signed_out { format!("Sign in to {}", account.name) } else { format!("Sign in as {}", account.name) };
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, sign_in.clone()));
                // The remove button is registered after the row, so it takes its own click.
                let x = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), Vec2::splat(24.0));
                let xr = ui.interact(x, ui.make_persistent_id(("rc_account_remove", account.id)), Sense::click());
                if resp_focus {
                    crate::ui::messages::focus_ring(ui, &pal, row, f32::from(pal.radius.saturating_sub(4).max(2)));
                }
                if xr.has_focus() {
                    crate::ui::messages::focus_ring(ui, &pal, x, 12.0);
                }
                if hovered || xr.hovered() || xr.has_focus() {
                    if xr.hovered() {
                        ui.painter().circle_filled(x.center(), 12.0, pal.tk.raised.blend(pal.tk.hover).blend(pal.tk.hover));
                    }
                    let color = if xr.hovered() { pal.text } else { pal.muted };
                    crate::ui::icons::paint(ui.painter(), crate::ui::icons::Icon::Close, Rect::from_center_size(x.center(), Vec2::splat(16.0)), color, Color32::TRANSPARENT);
                }
                xr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {} from this device", account.name)));
                if xr.on_hover_text("Remove from this device").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    removed = Some(account.id);
                } else if resp.on_hover_text(sign_in).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(account.id);
                }
            }
        });
    });
    if let Some(id) = removed {
        remove(cx, Id(id));
    } else if let Some(id) = chosen {
        switch_to(cx, Id(id));
    }
    ui.min_rect().bottom() - top
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::User;

    #[test]
    fn only_a_saved_account_has_its_token_filed_on_a_switch() {
        let user = |id| User { id: Id(id), ..User::default() };
        let list = [SavedAccount { id: 1, name: "one".into(), avatar: None, signed_out: false }];
        assert_eq!(filed_from(Some(&user(1)), &list, 2), Some(1));
        assert_eq!(filed_from(Some(&user(9)), &list, 2), None, "unsaved: no orphan entry");
        assert_eq!(filed_from(Some(&user(1)), &list, 1), None);
        assert_eq!(filed_from(None, &list, 2), None);
    }

    #[test]
    fn the_signed_in_account_is_listed_even_when_not_saved() {
        let me = User { id: Id(9), username: "me".into(), ..User::default() };
        let list = rows(Some(&me));
        assert!(list.iter().any(|a| a.id == 9 && a.name == "me"));
        assert!(rows(None).iter().all(|a| a.id != 9));
        assert!(rows(Some(&User::default())).is_empty(), "no id, no row");
    }

    #[test]
    fn a_switch_starts_from_the_other_accounts_cache_not_the_old_state() {
        let mut old = AppState::default();
        old.me = Some(User { id: Id(1), username: "one".into(), ..User::default() });
        old.has_data = true;
        let two = SavedAccount { id: 2, name: "Two".into(), avatar: Some("h".into()), signed_out: false };
        let none = load_state(None, Some(&two), &mut old);
        assert!(!none.has_data, "no snapshot of account 2");
        assert_eq!(none.me.as_ref().map(|u| (u.id, u.username.as_str(), u.avatar.as_deref())), Some((Id(2), "Two", Some("h"))), "the panel is seeded from the saved account");
        assert!(load_state(None, None, &mut old).me.is_none());
        let snap = crate::cache::Snapshot { version: crate::cache::SNAPSHOT_VERSION, me: Some(User { id: Id(2), username: "two".into(), ..User::default() }), ..Default::default() };
        let fresh = load_state(Some(snap), Some(&two), &mut old);
        assert_eq!(fresh.me.map(|u| u.id), Some(Id(2)), "account 2's own cache, nothing of account 1");
    }
}
