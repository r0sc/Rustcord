//! Several accounts (up to five): switching to a saved one, adding another, removing one from this
//! device, and the list on the login screen. Every step is one click of the user; a switch ends the
//! one gateway connection and starts the other account's from its saved token (`auth.rs` swaps the
//! keyring entries, `cache::accounts` keeps who is signed in, each account has its own cache file).
//! The keyring and the cache are read by the backend (`Command::Switch`): the state changes when it
//! answers (`on_switched`), and what the old session still sends meanwhile is dropped (`drops`).

use crate::backend::{BackendEvent, Command};
use crate::cache::accounts::{self, SavedAccount};
use crate::model::Id;
use crate::state::AppState;
use crate::ui::{Screen, UiCx, ViewState};
use egui::{Color32, Frame, Margin, Rect, Sense, Vec2, pos2, vec2};
use std::sync::atomic::{AtomicU64, Ordering};
use zeroize::Zeroize as _;

/// Row height in the list and in the switcher flyout.
pub(in crate::ui) const ROW_H: f32 = 44.0;

/// What `switch_to` needs from the signed-in side, split out so the state change is testable: the
/// other account's snapshot comes in as an argument (the test never reads the real cache folder).
fn load_state(snapshot: Option<crate::cache::Snapshot>, account: Option<&SavedAccount>, previous: &mut AppState) -> AppState {
    previous.reset();
    crate::plugins::message_logger::clear(); // the other account's captured edits are not this one's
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

/// The account a `Command::Switch` was sent for, until its answer (0: none). One at a time.
static PENDING: AtomicU64 = AtomicU64::new(0);

/// Whether an event is not for the state on screen and is dropped: while a switch is on its way the old
/// session still sends (the state changes when the backend has closed it), a rejected token of another
/// session than the open one is stale, and nothing of a closed session is applied behind the login screen.
pub(in crate::ui) fn drops(ev: &BackendEvent, state: &AppState, view: &ViewState) -> bool {
    let pending = PENDING.load(Ordering::Relaxed) != 0;
    match ev {
        BackendEvent::Gateway(_) => pending || (view.screen == Screen::Login && state.me.is_none()),
        BackendEvent::AuthFailed { user, .. } => pending || user.is_some_and(|u| state.me.as_ref().is_some_and(|m| m.id.0 != u)),
        _ => false,
    }
}

/// Signs in as a saved account (one click): the current account's cache and token entry are kept,
/// the one connection moves to the other account (`Command::Switch`, answered by `on_switched`). Never
/// retried: a token that no longer works ends in the login screen.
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
    if PENDING.load(Ordering::Relaxed) != 0 {
        return;
    }
    PENDING.store(id.0, Ordering::Relaxed);
    cx.cmd.send(Command::LeaveVoice);
    if crate::config::offline_mode() {
        let snapshot = crate::cache::load_snapshot_of(Some(id.0));
        on_switched(cx.state, cx.images, cx.view, Ok(crate::backend::switcher::Switched { snapshot, filed: false }));
        return;
    }
    cx.cmd.send(Command::Switch { from: filed_from(cx.state.me.as_ref(), &list, id.0), to: id.0 });
}

/// The backend answered `Command::Switch`: on success the state is the other account's (its own cache, nothing
/// of the old one) with its session starting; the account it left keeps what it had loaded. An error leaves the
/// old account open, the target marked signed out, and shows its login screen.
pub(in crate::ui) fn on_switched(state: &mut AppState, images: &mut crate::ui::images::ImageCache, view: &mut ViewState, result: Result<crate::backend::switcher::Switched, String>) {
    let to = PENDING.swap(0, Ordering::Relaxed);
    let Some(target) = accounts::get().list.into_iter().find(|a| a.id == to) else { return };
    let switched = match result {
        Ok(switched) => switched,
        Err(e) => {
            // The entry stays, signed out; nothing is retried.
            accounts::update(|a| a.sign_out(to));
            view.toast(format!("Could not switch to {}: {e}", target.name), true);
            show_login(state, view, Some(SavedAccount { signed_out: true, ..target }));
            return;
        }
    };
    // An account of the list, or one whose token was just filed (the list had room): its cache is kept for its return.
    let listed = state.me.as_ref().is_some_and(|me| accounts::get().list.iter().any(|a| a.id == me.id.0));
    if let Some(me) = state.me.as_ref().filter(|_| switched.filed && !listed) {
        accounts::update(|a| a.note(accounts::saved_of(me)));
    }
    if (listed || switched.filed) && state.has_data && !crate::config::offline_mode() {
        save_snapshot_off_thread(state);
    }
    accounts::update(|a| a.active = Some(to));
    *state = load_state(switched.snapshot, Some(&target), state);
    images.clear();
    // A fresh view: no popouts or open pages of the other account. Its drafts are saved under its id and the
    // new account's loaded; the crash card is the app's, not an account's.
    let drafts = crate::cache::drafts::switch(&view.drafts, Some(to));
    *view = ViewState { screen: Screen::Main, drafts, crash: view.crash.take(), ..ViewState::default() };
}

fn save_snapshot_off_thread(state: &AppState) {
    let snap = state.to_snapshot();
    std::thread::spawn(move || {
        if let Err(e) = crate::cache::save_snapshot(&snap) {
            eprintln!("rustcord: cache save failed: {e}");
        }
    });
}

/// "Add account": the login screen with a Back control (one click; nothing is sent). The signed-in account
/// stays as it is: its state, its session and the screen behind are untouched, and Back returns to it.
/// Only a successful new login leaves it (`new_login_landed`).
pub(in crate::ui) fn add_account(cx: &mut UiCx<'_>) {
    if accounts::get().full() {
        cx.view.toast("You can be signed in to five accounts. Remove one first.", true);
        return;
    }
    open_login(cx, None);
}

/// The login screen over the open account (a click on Add account or on a signed-out account): the open account's
/// token is filed under its own entry first, in the backend's order, so the sign-in that follows cannot take its
/// place in `user-token` before (only a saved account: an unsaved one would leave an entry no list names).
fn open_login(cx: &mut UiCx<'_>, target: Option<SavedAccount>) {
    if let Some(me) = cx.state.me.as_ref().map(|u| u.id.0).filter(|me| accounts::get().list.iter().any(|a| a.id == *me)) {
        cx.cmd.send(Command::Remember { user: me });
    }
    show_login(cx.state, cx.view, target);
}

/// The login screen, over the open account when there is one (Back returns to it): `target`: a signed-out account
/// of the list to sign in again.
fn show_login(state: &AppState, view: &mut ViewState, target: Option<SavedAccount>) {
    view.login_form = super::LoginForm { adding: state.me.is_some(), target, ..Default::default() };
    view.login_busy = false;
    view.login_error = None;
    view.screen = Screen::Login;
}

/// Leaving the login card for the account behind it or another one (Back, or a saved account's row): a QR
/// login stops and the typed password, code and pasted token are wiped, as `on_logged_in` does.
pub(super) fn leave_card(ctx: &egui::Context, view: &mut ViewState, cmd: &crate::backend::CommandSender) {
    super::cancel_qr(&mut view.login_form, cmd);
    super::forget_all_history(ctx);
    view.login_form = super::LoginForm::default(); // drop wipes password and 2FA code
    view.login_input.zeroize();
    view.login_show_token = false;
    view.login_error = None;
}

/// Whose token is filed under its own entry when the account `to` becomes the signed-in one: the signed-in
/// account, when it is one of the list or the list has room for it (a sixth account gets no entry that no list or
/// purge names; one that was not remembered writes none either, `auth::activate` says whether it did).
fn filed_from(me: Option<&crate::model::User>, list: &[SavedAccount], to: u64) -> Option<u64> {
    me.map(|u| u.id.0).filter(|f| *f != 0 && *f != to && (list.len() < accounts::MAX_ACCOUNTS || list.iter().any(|a| a.id == *f)))
}

/// A login landed (`BackendEvent::LoggedIn`): the main screen, over the state of the new account.
pub(in crate::ui) fn logged_in(ctx: &egui::Context, state: &mut AppState, images: &mut crate::ui::images::ImageCache, view: &mut ViewState, cmd: &crate::backend::CommandSender) {
    new_login_landed(state, images, view);
    super::on_logged_in(ctx, view, cmd);
    view.screen = Screen::Main;
}

/// The login of "Add account" worked (`BackendEvent::LoggedIn`; the backend has closed the old session): the
/// old account's cache and drafts are kept under its id, the memory and the view start over for the new one.
/// It keys on an account being open, not on the card: the card may have been left while the login was out.
/// Nothing else changes the state: the login card's own buffers are wiped by `on_logged_in` right after.
pub(in crate::ui) fn new_login_landed(state: &mut AppState, images: &mut crate::ui::images::ImageCache, view: &mut ViewState) {
    if state.me.is_none() {
        return;
    }
    if state.has_data && !crate::config::offline_mode() {
        save_snapshot_off_thread(state);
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
        let adding = cx.view.login_form.adding;
        leave_card(ui.ctx(), cx.view, cx.cmd);
        if adding {
            cx.view.screen = Screen::Main;
        }
    }
}

/// Logout (`error` None: the account leaves the list) or a rejected token (`Some`: it stays listed, signed out): ends
/// the session and shows the login screen. Only the signed-in account's own entries go: its id is read before the
/// reset (`rejected`: the one the backend named, when the state has none yet), and the backend closes the gateway
/// and deletes the keyring entries that are that account's (`auth::sign_out`). A rejected token is not sent back
/// to Discord to end it.
pub(in crate::ui) fn end_session(state: &mut AppState, images: &mut crate::ui::images::ImageCache, view: &mut ViewState, cmd: &crate::backend::CommandSender, rejected: Option<u64>, error: Option<String>) {
    let me = state.me.as_ref().map(|u| u.id.0).filter(|id| *id != 0).or(rejected);
    let error_shown = error.is_some();
    cmd.send(Command::Logout { user: me, revoke: !error_shown });
    crate::plugins::message_logger::clear();
    // The drafts on screen go under this account's id (a logout deletes that file; a rejected token keeps it).
    crate::cache::drafts::switch(&view.drafts, None);
    state.reset();
    images.clear();
    // Fresh view state: login screen, no drafts or other leftovers of this account.
    *view = ViewState { login_error: error, crash: view.crash.take(), ..ViewState::default() };
    std::thread::spawn(move || crate::cache::clear_all(me, error_shown));
}

/// Takes an account that is not the signed-in one off this device: its token, cache and list entry (the backend does
/// it, `on_forgot` tells the result; the entry stays when the credential store refuses).
pub(in crate::ui) fn remove(cx: &mut UiCx<'_>, id: Id) {
    let Some(account) = accounts::get().list.into_iter().find(|a| a.id == id.0) else { return };
    if cx.state.me.as_ref().is_some_and(|u| u.id == id) || PENDING.load(Ordering::Relaxed) != 0 {
        return;
    }
    cx.cmd.send(Command::Forget { user: id.0, name: account.name });
}

/// The answer of `Command::Forget`.
pub(in crate::ui) fn on_forgot(view: &mut ViewState, name: &str, result: Result<(), String>) {
    match result {
        Ok(()) => view.toast(format!("Removed {name} from this device"), false),
        Err(e) => view.toast(format!("Could not remove {name}: {e}"), true),
    }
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

/// The name at `left` of `row`, with "Signed out" under it for an account whose token is gone (not the open
/// account, `current`: it works, whatever its entry says).
pub(in crate::ui) fn paint_name(ui: &mut egui::Ui, pal: &crate::ui::messages::Pal, account: &SavedAccount, current: bool, row: Rect, (left, max_w): (f32, f32), color: Color32) {
    let name = crate::ui::one_line(ui, account.name.clone(), egui::FontId::new(pal.ui(), crate::theme::medium_family()), color, max_w);
    if !account.signed_out || current {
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
            // While a sign-in is out the rows wait (Back does too): leaving then would let it land on another account.
            let sense = if cx.view.login_busy { Sense::hover() } else { Sense::click() };
            for account in &list {
                let current = cx.state.me.as_ref().is_some_and(|u| u.id.0 == account.id);
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), sense);
                let hovered = ui.rect_contains_pointer(row) || resp.has_focus();
                let resp_focus = resp.has_focus();
                if hovered {
                    ui.painter().rect_filled(row, pal.radius.saturating_sub(4).max(2), pal.tk.raised.blend(pal.tk.hover));
                }
                paint_picture(ui, cx, account, Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(28.0)));
                paint_name(ui, &pal, account, current, row, (row.left() + 46.0, row.width() - 48.0 - 36.0), pal.text);
                let sign_in = if account.signed_out { format!("Sign in to {}", account.name) } else { format!("Sign in as {}", account.name) };
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, sign_in.clone()));
                if resp_focus {
                    crate::ui::messages::focus_ring(ui, &pal, row, f32::from(pal.radius.saturating_sub(4).max(2)));
                }
                // The remove button is registered after the row, so it takes its own click. The open account has none
                // (the flyout shows a check there): it cannot be removed while it is open.
                let mut x_clicked = false;
                if !current {
                    let x = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), Vec2::splat(24.0));
                    let xr = ui.interact(x, ui.make_persistent_id(("rc_account_remove", account.id)), sense);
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
                    x_clicked = xr.on_hover_text("Remove from this device").on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                }
                if x_clicked {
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
        leave_card(ui.ctx(), cx.view, cx.cmd);
        switch_to(cx, Id(id));
    }
    ui.min_rect().bottom() - top
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::User;

    #[test]
    fn a_saved_account_or_one_the_list_has_room_for_is_filed_on_a_switch() {
        let user = |id| User { id: Id(id), ..User::default() };
        let list = [SavedAccount { id: 1, name: "one".into(), avatar: None, signed_out: false }];
        assert_eq!(filed_from(Some(&user(1)), &list, 2), Some(1));
        assert_eq!(filed_from(Some(&user(9)), &list, 2), Some(9), "unsaved with room: filed first (the backend says whether it was its token)");
        assert_eq!(filed_from(Some(&user(1)), &list, 1), None);
        assert_eq!(filed_from(Some(&user(0)), &list, 2), None);
        assert_eq!(filed_from(None, &list, 2), None);
        let full: Vec<SavedAccount> = (1..=5).map(|id| SavedAccount { id, name: "x".into(), avatar: None, signed_out: false }).collect();
        assert_eq!(filed_from(Some(&user(9)), &full, 2), None, "a sixth account gets no orphan entry");
        assert_eq!(filed_from(Some(&user(3)), &full, 2), Some(3));
    }

    #[test]
    fn a_stale_rejection_and_events_behind_the_login_screen_are_not_applied() {
        let mut state = AppState::default();
        state.me = Some(User { id: Id(2), ..User::default() });
        let mut view = ViewState::default();
        let failed = |user| BackendEvent::AuthFailed { user, message: String::new() };
        assert!(drops(&failed(Some(1)), &state, &view), "another session's rejection is stale");
        assert!(!drops(&failed(Some(2)), &state, &view) && !drops(&failed(None), &state, &view));
        let gateway = BackendEvent::Gateway(crate::model::GatewayEvent::Resumed);
        assert!(!drops(&gateway, &state, &view));
        view.screen = Screen::Login; // Add account: the open account still gets its events
        assert!(!drops(&gateway, &state, &view));
        state.me = None; // logged out: a late event of the closed session is not applied behind the card
        assert!(drops(&gateway, &state, &view));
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
