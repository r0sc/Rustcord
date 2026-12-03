//! Add app: the authorize screen. It opens from an app's profile card and from add-app links in
//! messages (`oauth2/authorize?client_id&scope…`), asks Discord who is asking (`GET /oauth2/authorize`,
//! live-only), shows the app, what it may do (scopes) and the permissions it asks, and lists the servers
//! where I have Manage Server. Nothing is ticked beyond what the app asks and an unticked permission is
//! left out of the grant. The grant is one `POST /oauth2/authorize` on the Authorize click; Cancel, Esc
//! and the x send nothing. The screen is kept in egui memory, so nothing here redraws at rest.
//! Test hook `RUSTCORD_AUTHORIZE_DEMO=1` (offline only): opens with a fixture app and its answer.

use super::images::paint_initial;
use super::messages::{button, callout, Btn, Callout, Pal};
use super::pick::{option_row, Opt};
use super::{dialog_closable, dialog_footer, UiCx};
use crate::api::apps::{parse_link, AuthLink, Grant, GrantSlot, Preview, PreviewSlot, GUILD_INSTALL, USER_INSTALL};
use crate::backend::{ChatCommand, Command};
use crate::model::{perm, Id};
use crate::state::AppState;
use egui::{vec2, Align, Layout, RichText, Sense};
use std::sync::{Arc, Mutex, PoisonError};

/// The description is cut here.
const DESCRIPTION_MAX: usize = 200;

/// The permission bits an app can ask, named as the roles page names them, Administrator first (as
/// Discord's own authorize screen).
fn named_permissions() -> impl Iterator<Item = (u8, &'static str)> {
    let admin = perm::ADMINISTRATOR.trailing_zeros() as u8;
    let all = super::server_settings::perm_names;
    all().filter(move |p| p.0 == admin).chain(all().filter(move |p| p.0 != admin))
}

/// What a scope lets the app do, in plain words (a scope Discord adds later shows its own name).
fn scope_text(scope: &str) -> Option<&'static str> {
    Some(match scope {
        "bot" => "Join a server as a bot, with the permissions below",
        "applications.commands" => "Add its commands, which you and others can use",
        "identify" => "See your username, avatar and banner",
        "email" => "See your email address",
        "guilds" => "See the servers you are in",
        "guilds.join" => "Add you to servers for you",
        "connections" => "See your connected accounts",
        "role_connections.write" => "Update your linked roles for it",
        "webhook.incoming" => "Post to a channel with a webhook",
        _ => return None,
    })
}

/// The ways the app can be added: what Discord lists, or what the link says; a bot link always has "A server"
/// and has "My apps" too when Discord lists it.
fn kinds_of(link: &AuthLink, preview: &Preview) -> Vec<u8> {
    if link.has_bot() {
        return if preview.kinds.contains(&USER_INSTALL) { vec![GUILD_INSTALL, USER_INSTALL] } else { vec![GUILD_INSTALL] };
    }
    let kinds: Vec<u8> = preview.kinds.clone();
    if kinds.is_empty() { vec![link.integration_type] } else { kinds }
}

/// May I add an app to a server with these permissions: Manage Server (owners and Administrators have every bit).
fn manages(perms: u64) -> bool {
    perms & perm::MANAGE_GUILD != 0
}

/// The permission bits I hold in the picked server (all of them while none is picked): a bit I lack is shown disabled and left out of the grant.
fn have(state: &AppState, s: &Screen) -> u64 {
    s.guild.filter(|_| s.kind == GUILD_INSTALL).map_or(u64::MAX, |g| state.guild_permissions(g))
}

fn managed_guilds(state: &AppState) -> Vec<(Id, String)> {
    state.guilds.iter().filter(|g| manages(state.guild_permissions(g.id))).map(|g| (g.id, g.name.clone())).collect()
}

/// The permissions the link asks, in the order of `named_permissions`; a bit with no name last.
fn asked_permissions(bits: u64) -> Vec<(u8, String)> {
    let mut v: Vec<(u8, String)> = named_permissions().filter(|(b, _)| bits >> b & 1 == 1).map(|(b, n)| (b, n.to_owned())).collect();
    v.extend((0..64u8).filter(|b| bits >> b & 1 == 1 && !named_permissions().any(|(k, _)| k == *b)).map(|b| (b, format!("Permission {b}"))));
    v
}

#[derive(Clone)]
struct Screen {
    link: AuthLink,
    asked: bool,
    slot: PreviewSlot,
    preview: Option<Result<Preview, String>>,
    kind: u8,
    guild: Option<Id>,
    ticked: u64,
    grant: Option<GrantSlot>,
    /// The grant's answer: `Ok` = added.
    outcome: Option<Result<(), String>>,
}

fn key() -> egui::Id {
    egui::Id::unique("rc_app_authorize_screen")
}

/// Opens the screen for an add-app link; false (nothing opened) for a link that is not one.
pub fn open_link(ctx: &egui::Context, url: &str) -> bool {
    let Some(link) = parse_link(url) else { return false };
    open(ctx, link, Arc::default());
    true
}

fn open(ctx: &egui::Context, link: AuthLink, slot: PreviewSlot) {
    let (kind, ticked) = (link.integration_type, link.permissions);
    let s = Screen { link, asked: false, slot, preview: None, kind, guild: None, ticked, grant: None, outcome: None };
    ctx.data_mut(|d| d.insert_temp::<Option<Screen>>(key(), Some(s)));
    ctx.request_repaint();
}

fn demo() -> bool {
    std::env::var_os("RUSTCORD_AUTHORIZE_DEMO").is_some() && crate::config::offline_mode()
}

/// The fixture screen, opened once on the first pass.
fn demo_open(ctx: &egui::Context) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !demo() {
        return;
    }
    ONCE.call_once(|| {
        let link = parse_link("https://discord.com/oauth2/authorize?client_id=1565443437363200099&scope=bot%20applications.commands&permissions=277025770560").expect("fixture link");
        let preview = Preview { name: "Tidy".into(), icon: None, description: Some("Keeps the build channel tidy: posts CI results and closes stale threads.".into()), kinds: vec![0], authorized: false };
        let slot: PreviewSlot = Arc::new(Mutex::new(Some(Ok(preview))));
        open(ctx, link, slot);
    });
}

/// The screen while one is open (called with the other dialogs, `app_modal::show`).
pub fn show(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    demo_open(ctx);
    let Some(mut s) = ctx.data(|d| d.get_temp::<Option<Screen>>(key())).flatten() else { return };
    if !s.asked {
        s.asked = true;
        // The demo's slot is full already: nothing is asked.
        if s.slot.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            cx.cmd.send(Command::Chat(ChatCommand::AuthorizePreview { link: s.link.clone(), slot: s.slot.clone() }));
        }
    }
    if s.preview.is_none() {
        s.preview = s.slot.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(Ok(p)) = &s.preview {
            s.kind = kinds_of(&s.link, p).iter().copied().find(|k| *k == s.link.integration_type).unwrap_or_else(|| kinds_of(&s.link, p)[0]);
        }
    }
    if s.outcome.is_none() {
        s.outcome = s.grant.as_ref().and_then(|g| g.lock().unwrap_or_else(PoisonError::into_inner).take());
        if matches!(s.outcome, Some(Err(_))) {
            s.grant = None;
        }
    }
    let guilds = managed_guilds(cx.state);
    if s.guild.is_none() {
        s.guild = s.link.guild_id.filter(|g| guilds.iter().any(|(id, _)| id == g));
    }
    let busy = s.grant.is_some() && s.outcome.is_none();
    let theme = cx.theme.clone();
    let pal = Pal::new(&theme);
    let title = match &s.preview {
        Some(Ok(p)) => format!("Add {}", p.name),
        _ => "Add app".to_owned(),
    };
    let resp = dialog_closable(ctx, &theme, "rc_app_authorize", 480.0, &title, !busy, |ui| body(ui, cx, &pal, &mut s, &guilds, busy));
    match resp.inner {
        Some(Act::Authorize) => {
            let slot: GrantSlot = Arc::default();
            let grant = Grant { integration_type: s.kind, guild_id: s.guild.filter(|_| s.kind == GUILD_INSTALL), permissions: s.ticked & s.link.permissions & have(cx.state, &s) };
            cx.cmd.send(Command::Chat(ChatCommand::Authorize { link: s.link.clone(), grant, slot: slot.clone() }));
            (s.grant, s.outcome) = (Some(slot), None);
        }
        Some(Act::Close) => return close(ctx),
        None if resp.should_close() && !busy => return close(ctx),
        None => {}
    }
    ctx.data_mut(|d| d.insert_temp::<Option<Screen>>(key(), Some(s)));
}

fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp::<Option<Screen>>(key(), None));
}

enum Act {
    Authorize,
    Close,
}

fn body(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, s: &mut Screen, guilds: &[(Id, String)], busy: bool) -> Option<Act> {
    let added = matches!(s.outcome, Some(Ok(())));
    match s.preview.clone() {
        None => {
            ui.label(RichText::new("Asking Discord about this app…").size(pal.ui()).color(pal.muted));
            ui.add_space(8.0);
            dialog_footer(ui, |ui| button(ui, pal, Btn::Ghost, "Cancel", true).clicked().then_some(Act::Close))
        }
        Some(Err(e)) => {
            callout(ui, pal, Callout::Danger, &format!("This app could not be loaded. {}", if e.ends_with('.') { e.clone() } else { format!("{e}.") }));
            ui.add_space(8.0);
            dialog_footer(ui, |ui| button(ui, pal, Btn::Primary, "Close", true).clicked().then_some(Act::Close))
        }
        Some(Ok(p)) => {
            header(ui, cx, pal, s, &p);
            let kinds = kinds_of(&s.link, &p);
            ui.add_enabled_ui(!busy && !added, |ui| {
                if kinds.len() > 1 {
                    section(ui, pal, "Add it to");
                    for (k, label) in [(GUILD_INSTALL, "A server"), (USER_INSTALL, "My apps")].into_iter().filter(|(k, _)| kinds.contains(k)) {
                        let o = Opt { value: k.to_string(), label: label.into(), desc: None, emoji: None };
                        if option_row(ui, cx.images, pal, &o, s.kind == k, false, true).clicked() {
                            s.kind = k;
                        }
                    }
                }
                if s.kind == GUILD_INSTALL {
                    servers(ui, cx, pal, s, guilds);
                }
                scopes(ui, pal, &p.name, &s.link, s.kind);
                if s.kind == GUILD_INSTALL && s.link.has_bot() && s.link.permissions != 0 {
                    permissions(ui, cx, pal, s);
                }
            });
            match &s.outcome {
                Some(Err(e)) => callout(ui, pal, Callout::Danger, &format!("{} could not be added. {e}", p.name)),
                Some(Ok(())) => callout(ui, pal, Callout::Info, &format!("{} was added.", p.name)),
                None if p.authorized => callout(ui, pal, Callout::Info, "You added this app before. Authorizing again changes what it may do."),
                None => {}
            }
            ui.add_space(8.0);
            let ready = s.kind == USER_INSTALL || s.guild.is_some();
            dialog_footer(ui, |ui| {
                if added {
                    return button(ui, pal, Btn::Primary, "Close", true).clicked().then_some(Act::Close);
                }
                let go = button(ui, pal, Btn::Primary, if busy { "Adding…" } else { "Authorize" }, ready && !busy);
                let tip = if ready { "Adds the app with what is ticked above" } else { "Pick a server first" };
                if go.on_hover_text(tip).clicked() {
                    return Some(Act::Authorize);
                }
                button(ui, pal, Btn::Ghost, "Cancel", !busy).clicked().then_some(Act::Close)
            })
        }
    }
}

fn section(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.add_space(16.0 - ui.spacing().item_spacing.y);
    ui.label(RichText::new(text).font(super::semibold(pal.label())).color(pal.muted));
}

fn header(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, s: &Screen, p: &Preview) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        let url = p.icon.as_deref().and_then(|h| crate::api::cdn::app_icon_url(s.link.client_id, h, 128));
        match url {
            Some(u) => {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                super::images::circle_image(&mut child, cx.images, &u, 48.0, false);
            }
            None => paint_initial(ui.painter(), rect, 24.0, s.link.client_id.0, &p.name, ui.visuals().dark_mode),
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(&p.name).font(super::semibold(pal.title())).color(pal.text));
            ui.label(RichText::new("wants to be added").size(pal.meta()).color(pal.muted));
        });
    });
    if let Some(d) = &p.description {
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(clip(d)).size(pal.ui()).color(pal.text)).wrap());
    }
}

fn servers(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, s: &mut Screen, guilds: &[(Id, String)]) {
    section(ui, pal, "Add to server");
    if guilds.is_empty() {
        ui.label(RichText::new("You need the Manage Server permission in a server to add an app to it.").size(pal.ui()).color(pal.muted));
        return;
    }
    egui::ScrollArea::vertical().id_salt("rc_authorize_servers").max_height(160.0).auto_shrink([false, true]).show(ui, |ui| {
        for (id, name) in guilds {
            let o = Opt { value: id.0.to_string(), label: name.clone(), desc: None, emoji: None };
            if option_row(ui, cx.images, pal, &o, s.guild == Some(*id), false, true).clicked() {
                s.guild = Some(*id);
            }
        }
    });
}

fn scopes(ui: &mut egui::Ui, pal: &Pal, name: &str, link: &AuthLink, kind: u8) {
    section(ui, pal, &format!("This will let {name}"));
    for scope in &link.scopes_for(kind) {
        let text = scope_text(scope).map_or_else(|| format!("Use the {scope} access"), str::to_owned);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("•").color(pal.muted));
            ui.add(egui::Label::new(RichText::new(text).size(pal.ui()).color(pal.text)).wrap());
        });
    }
}

fn permissions(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, s: &mut Screen) {
    section(ui, pal, "Permissions it asks for");
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        // No inner scroll: the dialog scrolls as a whole, so no asked permission hides before Authorize.
        let have = have(cx.state, s);
        for (bit, name) in asked_permissions(s.link.permissions) {
            let held = have >> bit & 1 == 1;
            let o = Opt { value: bit.to_string(), label: if held { name } else { format!("{name} (you lack it in this server)") }, desc: None, emoji: None };
            if option_row(ui, cx.images, pal, &o, held && s.ticked >> bit & 1 == 1, true, held).clicked() && held {
                s.ticked ^= 1 << bit;
            }
        }
    });
    if s.ticked & have(cx.state, s) & perm::ADMINISTRATOR != 0 {
        ui.add_space(4.0);
        callout(ui, pal, Callout::Warn, "Administrator gives this app every permission in the server. Untick it unless you trust the app.");
    }
}

/// The description, cut at a word near `DESCRIPTION_MAX` characters.
fn clip(text: &str) -> String {
    if text.chars().count() <= DESCRIPTION_MAX {
        return text.to_owned();
    }
    let cut: String = text.chars().take(DESCRIPTION_MAX).collect();
    let end = cut.rfind(char::is_whitespace).filter(|&i| i > DESCRIPTION_MAX / 2).unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str) -> AuthLink {
        parse_link(url).unwrap()
    }

    #[test]
    fn only_manage_server_lists_a_server() {
        assert!(manages(perm::MANAGE_GUILD | perm::SEND_MESSAGES) && manages(perm::ALL));
        assert!(!manages(perm::SEND_MESSAGES | perm::MANAGE_ROLES) && !manages(0));
    }

    #[test]
    fn a_bot_goes_to_a_server_and_the_rest_follows_what_discord_lists() {
        let none = Preview::default();
        assert_eq!(kinds_of(&link("https://discord.com/oauth2/authorize?client_id=1&scope=bot&integration_type=1"), &Preview { kinds: vec![0, 1], ..none.clone() }), [GUILD_INSTALL, USER_INSTALL], "a bot link offers My apps when Discord lists it");
        assert_eq!(kinds_of(&link("https://discord.com/oauth2/authorize?client_id=1&scope=bot"), &Preview { kinds: vec![0], ..none.clone() }), [GUILD_INSTALL]);
        assert_eq!(kinds_of(&link("https://discord.com/oauth2/authorize?client_id=1&scope=bot"), &none), [GUILD_INSTALL]);
        let cmds = link("https://discord.com/oauth2/authorize?client_id=1&scope=applications.commands&integration_type=1");
        assert_eq!(kinds_of(&cmds, &none), [USER_INSTALL]);
        assert_eq!(kinds_of(&cmds, &Preview { kinds: vec![0, 1], ..none }), [GUILD_INSTALL, USER_INSTALL]);
    }

    #[test]
    fn a_permission_i_lack_in_the_server_is_not_granted() {
        let state = AppState::default();
        let s = Screen { link: link("https://discord.com/oauth2/authorize?client_id=1&scope=bot"), asked: true, slot: Arc::default(), preview: None, kind: GUILD_INSTALL, guild: Some(Id(9)), ticked: u64::MAX, grant: None, outcome: None };
        assert_eq!(have(&state, &s), 0, "a server I do not know gives me nothing");
        assert_eq!(have(&state, &Screen { guild: None, ..s.clone() }), u64::MAX, "no server picked: nothing is masked");
    }

    #[test]
    fn the_grant_for_a_known_server_is_capped_by_my_own_permissions() {
        use crate::model::{Guild, Member, Perms, Role};
        let mut state = AppState::default();
        state.me = Some(crate::model::User { id: Id(5), ..Default::default() });
        let role = |id: u64, bits: u64| Role { id: Id(id), permissions: Perms(bits), ..Default::default() };
        state.guilds.push(Guild { id: Id(9), owner_id: Id(1), roles: vec![role(9, perm::SEND_MESSAGES), role(50, perm::MANAGE_GUILD)], ..Default::default() });
        state.my_members.insert(Id(9), Member { roles: vec![Id(50)], ..Default::default() });
        let link = link(&format!("https://discord.com/oauth2/authorize?client_id=1&scope=bot&permissions={}", perm::SEND_MESSAGES | perm::BAN_MEMBERS));
        let asked = link.permissions;
        let s = Screen { link, asked: true, slot: Arc::default(), preview: None, kind: GUILD_INSTALL, guild: Some(Id(9)), ticked: u64::MAX, grant: None, outcome: None };
        assert_eq!(have(&state, &s), perm::SEND_MESSAGES | perm::MANAGE_GUILD, "@everyone and my role");
        // What the Authorize click sends: ticked, asked and held; Ban Members is asked but I lack it there.
        assert_eq!(s.ticked & asked & have(&state, &s), perm::SEND_MESSAGES);
        state.guilds[0].owner_id = Id(5);
        assert_eq!(s.ticked & asked & have(&state, &s), asked, "the owner holds every bit");
    }

    #[test]
    fn the_asked_permissions_are_named_in_order() {
        let names: Vec<String> = asked_permissions(perm::SEND_MESSAGES | perm::MANAGE_GUILD | perm::ADMINISTRATOR | 1 << 60).into_iter().map(|(_, n)| n).collect();
        assert_eq!(names, ["Administrator", "Manage Server", "Send Messages", "Permission 60"]);
        assert!(asked_permissions(0).is_empty());
    }

    #[test]
    fn every_named_bit_is_listed_once() {
        let mut bits: Vec<u8> = named_permissions().map(|p| p.0).collect();
        let count = bits.len();
        bits.sort_unstable();
        bits.dedup();
        assert_eq!(bits.len(), count);
        assert_eq!(named_permissions().next(), Some((3, "Administrator")));
    }

    #[test]
    fn a_long_description_is_cut_at_a_word() {
        assert_eq!(clip("short"), "short");
        assert!(clip(&"word ".repeat(100)).ends_with("word…"));
    }
}
