//! Server settings (FEATURES_NOTES §3.3-§3.8, layout §4.9): a full-screen layer while
//! `ViewState::server_settings` is `Some((guild, page))`, drawn by `main_layout` in the chat's
//! place. Nav (shared chrome: `settings_layer`, `nav_item`): the server name, then Overview, Server boost (open to every member: level, count, perks),
//! (name, icon, default notifications: `UpdateGuild`), Roles (list with drag reorder:
//! `ReorderRoles`; Create Role; `Page::Role` edits name / colour / hoist / mentionable /
//! permissions: `UpdateRole`, `DeleteRole`), Emoji (`UploadEmoji` with an `rfd` picker,
//! `DeleteEmoji`); User Management: Members (op 37 list + `ChatCommand::SearchMembers`; roles,
//! nickname, kick, ban through server_menu.rs), Invites (`InvitesView` + `FetchGuildInvites`,
//! `DeleteInvite`), Applications (join requests: `ActionJoinRequest`), Bans (`BansView` + `FetchBans` paging, `Unban`); Moderation: Safety Setup
//! (verification level, explicit media filter: `UpdateGuild`; 2FA requirement: `SetGuildMfa`), AutoMod
//! (rules: `SaveAutoModRule`, `DeleteAutoModRule`);
//! last, the owner's red Delete server row (its question is drawn here, over any page; the
//! guild's own settings come from `fetch_config`). `Page::Channel` is Edit
//! Channel / Edit Category with its own nav: Overview (name, topic, slowmode, age-restricted,
//! category: `UpdateChannel`), Permissions (overwrites: `SetPermissionOverwrite` /
//! `DeletePermissionOverwrite`), Delete Channel.
//!
//! Hook-up guide: docs/ACCOUNT_SERVER_DESIGN.md. Gate every control with `account_check(&cmd)`
//! (Err = disabled control with the text as hover); edits are drafts (`GuildPatch`,
//! `RolePatch`, `ChannelPatch`: None = as saved) with a floating "unsaved changes" bar whose
//! Save goes out with `begin(op)` and shows `account.ops[&op]`; deletes go through
//! `ViewState::confirm`. Only the open page's view is kept: `close` and page changes drop the
//! bans / invites views, ops entries and emoji textures.
//! OWNERSHIP: server engineer (docs/SOCIAL_UI_DESIGN.md).

use super::icons::{self, Icon};
use super::messages::{Btn, MenuIcon, Pal, button, focus_ring, menu_item, menu_setup, paint_radio, vector_button, vector_icon};
use super::server_menu::{self, choice, error_text, field_label, op_state, switch};
use super::{UiCx, hint, nav_heading, nav_item, one_line, page_title, rgb, section, settings_layer};
use crate::api::cdn;
use crate::backend::{AccountCommand, AccountOp, ChannelPatch, ChatCommand, Command, GuildPatch, OpKind, RolePatch};
use crate::model::{Id, Member, MemberListItem, Overwrite, Perms, Role as GuildRole, channel_type as ct, perm};
use crate::state::AppState;
use crate::state::account::{BansView, InvitesView, OpState};
use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, TextEdit, UiBuilder, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Overview,
    /// Boost level, count and perks: open to every member.
    Boost,
    /// The card people see when they find the server: description, colour, traits, games.
    Profile,
    /// The server tag and its badge colours (a boost perk).
    Tag,
    Roles,
    Emoji,
    Stickers,
    /// Sounds members can play in voice channels.
    Soundboard,
    /// The server widget's switch and invite channel.
    Widget,
    /// Create, sync or delete the server template.
    Template,
    /// The public web page of a discoverable server.
    Web,
    /// List the server in Discover: the requirements, category, keywords, Enable and Disable.
    Discovery,
    /// Turn Community on, its overview, turn it off.
    Community,
    /// The questions new members answer and the default channels (Community).
    Onboarding,
    /// The description and recommended channels shown when someone joins (Community).
    Welcome,
    /// Apps added to the server and Twitch or YouTube links.
    Integrations,
    /// Webhooks and followed announcement channels.
    Webhooks,
    Members,
    /// Join requests to approve or decline.
    Applications,
    Invites,
    /// How people join: Invite only or Apply to join, the rules and the applicants' questions.
    Access,
    Bans,
    /// Safety Setup: verification level, explicit media filter, the 2FA requirement.
    Safety,
    /// AutoMod rules: blocked words, spam, mention spam, member profiles.
    AutoMod,
    /// What moderators and admins changed, read only.
    AuditLog,
    /// Edit Channel / Edit Category of this channel.
    Channel(Id),
    /// Roles > Edit Role.
    Role(Id),
}

impl Page {
    /// Nav groups: the server's own pages, Apps, Community, User management, Moderation.
    const SERVER: [Page; 10] = [Page::Overview, Page::Boost, Page::Profile, Page::Tag, Page::Roles, Page::Emoji, Page::Stickers, Page::Soundboard, Page::Widget, Page::Template];
    const COMMUNITY: [Page; 5] = [Page::Community, Page::Onboarding, Page::Welcome, Page::Discovery, Page::Web];
    const PEOPLE: [Page; 5] = [Page::Members, Page::Applications, Page::Invites, Page::Access, Page::Bans];
    const MODERATION: [Page; 3] = [Page::Safety, Page::AutoMod, Page::AuditLog];
    const APPS: [Page; 2] = [Page::Integrations, Page::Webhooks];

    pub fn title(self) -> &'static str {
        match self {
            Page::Overview | Page::Channel(_) => "Overview",
            Page::Boost => "Server boost",
            Page::Profile => "Server profile",
            Page::Tag => "Server tag",
            Page::Roles | Page::Role(_) => "Roles",
            Page::Emoji => "Emoji",
            Page::Stickers => "Stickers",
            Page::Soundboard => "Soundboard",
            Page::Widget => "Widget",
            Page::Template => "Server template",
            Page::Community => "Community",
            Page::Web => "Web presence",
            Page::Discovery => "Discovery",
            Page::Onboarding => "Onboarding",
            Page::Welcome => "Welcome screen",
            Page::Integrations => "Integrations",
            Page::Webhooks => "Webhooks",
            Page::Members => "Members",
            Page::Applications => "Applications",
            Page::Invites => "Invites",
            Page::Access => "Access",
            Page::Bans => "Bans",
            Page::Safety => "Safety setup",
            Page::AutoMod => "AutoMod",
            Page::AuditLog => "Audit log",
        }
    }

    /// The nav row's line icon.
    fn icon(self) -> Icon {
        match self {
            Page::Overview | Page::Channel(_) => Icon::Gear,
            Page::Boost => Icon::Boost,
            Page::Profile => Icon::IdCard,
            Page::Tag => Icon::At,
            Page::Roles | Page::Role(_) => Icon::Shield,
            Page::Emoji => Icon::Smile,
            Page::Stickers => Icon::Star,
            Page::Soundboard => Icon::Soundboard,
            Page::Widget => Icon::Puzzle,
            Page::Template => Icon::Copy,
            Page::Community => Icon::Flag,
            Page::Web => Icon::Globe,
            Page::Discovery => Icon::Search,
            Page::Onboarding => Icon::Poll,
            Page::Welcome => Icon::Info,
            Page::Integrations => Icon::Desktop,
            Page::Webhooks => Icon::Code,
            Page::Members => Icon::Members,
            Page::Applications => Icon::Inbox,
            Page::Invites => Icon::Link,
            Page::Access => Icon::Key,
            Page::Bans => Icon::Ban,
            Page::Safety => Icon::Lock,
            Page::AutoMod => Icon::Block,
            Page::AuditLog => Icon::File,
        }
    }

    /// `RUSTCORD_OPEN=server-settings:<name>`: overview, boost, profile, tag, roles, emoji, stickers, soundboard, widget, template, web presence, onboarding, welcome screen, integrations, webhooks, members, applications, invites, access, bans, safety, automod, audit log,
    /// `role-<id>` (Edit Role), `channel-<id>` (Edit Channel).
    pub fn from_name(name: &str) -> Option<Page> {
        let id = |prefix: &str| name.strip_prefix(prefix)?.parse().ok().map(Id);
        (Page::SERVER.into_iter().chain(Page::APPS).chain(Page::COMMUNITY).chain(Page::PEOPLE).chain(Page::MODERATION))
            .find(|p| p.title().eq_ignore_ascii_case(name) || (*p == Page::Safety && name.eq_ignore_ascii_case("safety")) || (*p == Page::Boost && name.eq_ignore_ascii_case("boost")) || (*p == Page::Template && name.eq_ignore_ascii_case("template")) || (*p == Page::Profile && name.eq_ignore_ascii_case("profile")) || (*p == Page::Tag && name.eq_ignore_ascii_case("tag")))
            .or_else(|| id("role-").map(Page::Role))
            .or_else(|| id("channel-").map(Page::Channel))
    }

    /// Whether I may use this page (nav rows are hidden otherwise).
    fn allowed(self, state: &AppState, guild_id: Id) -> bool {
        let ok = |cmd: AccountCommand| state.account_check(&cmd).is_ok();
        match self {
            Page::Overview | Page::Safety => ok(AccountCommand::UpdateGuild { guild_id, patch: GuildPatch::default() }),
            Page::Boost => state.guild(guild_id).is_some(),
            Page::Profile | Page::Tag => profile::allowed(state, guild_id).is_ok(),
            Page::Roles | Page::Role(_) => ok(AccountCommand::CreateRole { guild_id, role: RolePatch::default() }),
            Page::Emoji => ok(AccountCommand::UploadEmoji { guild_id, name: String::new(), path: PathBuf::new() }),
            Page::Stickers => ok(AccountCommand::UploadSticker { guild_id, name: String::new(), description: String::new(), tags: String::new(), path: PathBuf::new() }),
            Page::Soundboard => soundboard::allowed(state, guild_id).is_ok(),
            Page::Widget => ok(AccountCommand::SetWidget { guild_id, enabled: false, channel_id: None }),
            Page::Template => ok(AccountCommand::CreateTemplate { guild_id, name: String::new(), description: String::new() }),
            Page::Community => community::allowed(state, guild_id).is_ok(),
            Page::Integrations => integrations::allowed(state, guild_id).is_ok(),
            Page::Webhooks => webhooks::allowed(state, guild_id).is_ok(),
            Page::AutoMod => automod::allowed(state, guild_id).is_ok(),
            Page::AuditLog => audit_log::allowed(state, guild_id).is_ok(),
            Page::Members => state.guild_permissions(guild_id) & (perm::KICK_MEMBERS | perm::BAN_MEMBERS | perm::MANAGE_ROLES | perm::MANAGE_NICKNAMES) != 0,
            // Only a server that reviews new members has applications.
            Page::Applications => members::applications::allowed(state, guild_id).is_ok() && state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "MEMBER_VERIFICATION_MANUAL_APPROVAL")),
            Page::Invites => ok(AccountCommand::FetchGuildInvites { guild_id }),
            Page::Access => access::allowed(state, guild_id).is_ok(),
            // Only a server that can be found has a web page; the page itself says if it isn't.
            Page::Web => web::allowed(state, guild_id).is_ok() && state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "COMMUNITY")),
            // Only a Community server can be listed; the page itself says what is missing.
            Page::Discovery => discovery::allowed(state, guild_id).is_ok() && state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "COMMUNITY")),
            // Onboarding belongs to Community servers.
            Page::Onboarding => onboarding::allowed(state, guild_id).is_ok() && state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "COMMUNITY")),
            Page::Welcome => welcome::allowed(state, guild_id).is_ok() && state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == "COMMUNITY")),
            Page::Bans => ok(AccountCommand::FetchBans { guild_id, after: None }),
            Page::Channel(channel_id) => ok(AccountCommand::UpdateChannel { channel_id, patch: ChannelPatch::default() }),
        }
    }
}

/// The first server page I may use: what "Server Settings" opens (None = no such item).
pub fn first_page(state: &AppState, guild_id: Id) -> Option<Page> {
    // Server boost is open to everyone: it alone is no reason to offer "Server Settings".
    Page::SERVER.into_iter().filter(|p| *p != Page::Boost).chain(Page::APPS).chain(Page::COMMUNITY).chain(Page::PEOPLE).chain(Page::MODERATION).find(|p| p.allowed(state, guild_id))
}

/// Drafts of the server settings forms (in `ViewState::server_settings_ui`); a page change
/// starts them fresh.
#[derive(Debug, Default)]
pub struct ServerSettingsUi {
    /// The page these drafts belong to (None = just opened).
    page: Option<Page>,
    /// Overview / Edit Role / Edit Channel: changed fields only.
    guild: GuildPatch,
    role: RolePatch,
    channel: ChannelPatch,
    /// Edit Role: Permissions tab; Edit Channel: the Permissions page.
    perms_tab: bool,
    /// Edit Channel > Permissions: the role / member edited and its draft (allow, deny).
    target: Option<(Id, u8)>,
    overwrite: Option<(u64, u64)>,
    /// Search field (roles, members, bans).
    filter: String,
    /// Bans: the indices matching (filter, ban count) — filtered once per change, not per frame.
    ban_hits: Option<(String, usize, Vec<usize>)>,
    /// Emoji: the picked file and its name.
    emoji: Option<(PathBuf, String)>,
    /// Emoji: the one being renamed or limited to roles.
    emoji_edit: Option<EmojiEdit>,
    /// Overview: the custom invite link dialog (its draft while open) and whether the saved link
    /// was asked for.
    vanity: Option<String>,
    vanity_asked: bool,
    /// Stickers: the one being added or edited.
    sticker: stickers::Draft,
    /// Soundboard: the sound being added or edited.
    sound: soundboard::Draft,
    /// Widget: the unsaved edits.
    widget: widget::Draft,
    /// Server template: the form of a new one.
    template: template::Draft,
    /// Webhooks: the form of a new webhook or the one being edited.
    webhook: webhooks::Draft,
    /// Integrations: the app whose command permissions are open and their edits.
    integrations: integrations::State,
    /// AutoMod: the rule being made or changed.
    automod: automod::Draft,
    /// Server profile: the edits and the profile as read.
    profile: profile::State,
    /// Server tag: the edits and the profile as read.
    tag: tag::State,
    /// Safety setup: the pause lengths picked and the request on its way.
    safety: safety::State,
    /// Access: the edits and the form as read.
    access: access::State,
    /// Web presence: the edits and the settings as read.
    web: web::State,
    /// Discovery: the listing edits and what was read once when the page opened.
    discovery: discovery::State,
    /// Community: the walk-through, the overview's edits and the settings as read.
    community: community::State,
    /// Onboarding: the edits and the questions as read.
    onboarding: onboarding::State,
    /// Welcome screen: the edits and the screen as read.
    welcome: welcome::State,
    /// Audit log: the filters and the rows read so far.
    audit: audit_log::State,
    /// Applications: the list's filter and the decline reason being typed.
    applications: members::applications::State,
    /// Edit role > Links.
    links: roles::links::Draft,
    /// Roles: the role being dragged.
    drag: Option<Id>,
    /// The write this page waits on (save bar, emoji upload, revoke).
    op: Option<AccountOp>,
}

/// Opens the layer (server menu "Server Settings", channel menu "Edit Channel").
pub fn open(cx: &mut UiCx<'_>, guild_id: Id, page: Page) {
    cx.view.profile_card = None;
    cx.view.settings_open = false;
    cx.view.server_settings_ui = ServerSettingsUi::default();
    cx.view.server_settings = Some((guild_id, page));
}

/// Opens Transfer ownership for `user_id` from the member menu: the Overview page, with its dialog
/// already asking about that member (the owner's own action; nothing is sent before its button).
pub fn open_transfer(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id, user_id: Id) {
    open(cx, guild_id, Page::Overview);
    overview::open_transfer(ctx, guild_id, user_id);
}

/// Closes the layer and drops what its pages loaded.
pub fn close(cx: &mut UiCx<'_>) {
    leave_page(cx);
    cx.view.server_settings = None;
    cx.view.server_settings_ui = ServerSettingsUi::default();
}

/// Drops the open page's view, progress entry and emoji textures.
fn leave_page(cx: &mut UiCx<'_>) {
    if let Some(op) = cx.view.server_settings_ui.op.take() {
        cx.state.account.ops.remove(&op);
    }
    cx.state.account.bans = None;
    cx.state.account.invites = None;
    cx.state.account.guild_config = None;
    if cx.view.server_settings_ui.page == Some(Page::Stickers) {
        let extras = &cx.state.account.extras;
        if let Some(Ok(list)) = &extras.stickers {
            for url in stickers::thumb_urls(list) {
                cx.images.remove(&url);
            }
        }
    }
    if cx.view.server_settings_ui.page == Some(Page::Integrations)
        && let Some(Ok(list)) = &cx.state.account.extras.integrations
    {
        for url in integrations::icon_urls(list) {
            cx.images.remove(&url);
        }
    }
    if cx.view.server_settings_ui.page == Some(Page::Webhooks) {
        if let Some(Ok(list)) = &cx.state.account.extras.webhooks {
            for url in webhooks::avatar_urls(list) {
                cx.images.remove(&url);
            }
        }
        // The list holds each webhook's secret token: it goes with the page.
        webhooks::forget(&mut cx.state.account.extras);
    }
    if cx.view.server_settings_ui.page == Some(Page::Applications)
        && let Some((_, Ok(list))) = &cx.state.account.extras.join_requests
    {
        for url in members::applications::avatar_urls(list) {
            cx.images.remove(&url);
        }
    }
    if cx.view.server_settings_ui.page == Some(Page::Emoji)
        && let Some((g, _)) = cx.view.server_settings
        && let Some(guild) = cx.state.guild(g)
    {
        for e in &guild.emojis {
            cx.images.remove(&cdn::emoji_url(e.id, false, EMOJI_PX));
        }
    }
}

/// First frame of a page: fresh drafts, and the one fetch its view needs (opening it is the
/// user action).
fn enter(cx: &mut UiCx<'_>, guild_id: Id, page: Page) {
    if cx.view.server_settings_ui.page == Some(page) {
        return;
    }
    leave_page(cx);
    cx.view.server_settings_ui = ServerSettingsUi { page: Some(page), ..Default::default() };
    let ok = |cx: &UiCx<'_>, cmd: &AccountCommand| cx.state.account_check(cmd).is_ok();
    match page {
        Page::Bans => {
            let cmd = AccountCommand::FetchBans { guild_id, after: None };
            if ok(cx, &cmd) {
                cx.state.account.bans = Some(BansView::new(guild_id));
                cx.cmd.send(Command::Account(cmd));
            }
        }
        Page::Invites => {
            let cmd = AccountCommand::FetchGuildInvites { guild_id };
            if ok(cx, &cmd) {
                cx.state.account.invites = Some(InvitesView::new(guild_id));
                cx.cmd.send(Command::Account(cmd));
            }
        }
        Page::Overview | Page::Safety => fetch_config(cx, guild_id),
        Page::Profile => profile::fetch(cx, guild_id),
        Page::Tag => tag::fetch(cx, guild_id),
        Page::Stickers => stickers::fetch(cx, guild_id),
        Page::Soundboard => soundboard::fetch(cx, guild_id),
        Page::Emoji => fetch_emoji_roles(cx, guild_id),
        Page::Widget => widget::fetch(cx, guild_id),
        Page::Template => template::fetch(cx, guild_id),
        Page::Integrations => integrations::fetch(cx, guild_id),
        Page::Webhooks => webhooks::fetch(cx, guild_id),
        Page::AutoMod => automod::fetch(cx, guild_id),
        Page::AuditLog => audit_log::fetch(cx, guild_id),
        Page::Access => access::fetch(cx, guild_id),
        Page::Community => community::fetch(cx, guild_id),
        Page::Web => web::fetch(cx, guild_id),
        Page::Discovery => discovery::fetch(cx, guild_id),
        Page::Onboarding => onboarding::fetch(cx, guild_id),
        Page::Welcome => welcome::fetch(cx, guild_id),
        Page::Applications => members::applications::fetch(cx, guild_id),
        _ => {}
    }
}

/// Asks for the guild's own settings (`GuildConfig`) for the page that shows them; a
/// page showing them for a server I may not edit stays without them.
pub(super) fn fetch_config(cx: &mut UiCx<'_>, guild_id: Id) {
    let cmd = AccountCommand::FetchGuildConfig { guild_id };
    if cx.state.account_check(&AccountCommand::UpdateGuild { guild_id, patch: GuildPatch::default() }).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        // No backend offline: a sample (docs/ARCHITECTURE.md Test hooks).
        let demo = overview::demo_config(cx.state, guild_id);
        cx.state.account.guild_config = Some((guild_id, Some(Ok(demo))));
    } else {
        // After a save the old values stay on show until the new ones land (no jump to "Loading").
        if !matches!(cx.state.account.guild_config, Some((g, Some(Ok(_)))) if g == guild_id) {
            cx.state.account.guild_config = Some((guild_id, None));
        }
        cx.cmd.send(Command::Account(cmd));
    }
}

/// What a page asks for once drawn (pages draw with shared borrows).
enum Act {
    /// A one-click write (errors become toasts).
    Send(AccountCommand),
    /// The page's save / upload: progress in the page.
    Save(AccountCommand),
    /// Ask first; `watch` keeps its progress (a revoked invite refetches the list).
    Ask { title: String, body: String, button: &'static str, then: AccountCommand, danger: bool, watch: bool },
    Go(Page),
    /// A refused action's reason.
    Toast(&'static str),
    /// Bans: the next page after this user.
    MoreBans(Id),
}

fn apply(cx: &mut UiCx<'_>, guild_id: Id, acts: Vec<Act>) {
    for act in acts {
        match act {
            Act::Send(cmd) => cx.cmd.send(Command::Account(cmd)),
            Act::Save(cmd) => {
                let op = cmd.op();
                if cx.state.account.begin(op) {
                    cx.cmd.send(Command::Account(cmd));
                }
                cx.view.server_settings_ui.op = Some(op);
            }
            Act::Ask { title, body, button, then, danger, watch } => {
                if watch {
                    // Pending until the confirmation sends it; a cancelled one is dropped with the page.
                    let _ = cx.state.account.begin(then.op());
                    cx.view.server_settings_ui.op = Some(then.op());
                }
                cx.view.confirm(title, body, button, Command::Account(then));
                if let Some(c) = cx.view.confirm.as_mut() {
                    c.danger = danger;
                }
            }
            Act::Go(page) => cx.view.server_settings = Some((guild_id, page)),
            Act::Toast(why) => cx.view.toast(why, true),
            Act::MoreBans(after) => {
                if let Some(v) = cx.state.account.bans.as_mut() {
                    v.loading = true;
                    cx.cmd.send(Command::Account(AccountCommand::FetchBans { guild_id, after: Some(after) }));
                }
            }
        }
    }
}

/// The page's save finished: forget it and its drafts (the gateway update shows the saved
/// values). Returns what it created, if anything.
fn settled(cx: &mut UiCx<'_>) -> Option<Option<Id>> {
    let op = cx.view.server_settings_ui.op?;
    let Some(OpState::Done(id)) = cx.state.account.ops.get(&op).cloned() else { return None };
    cx.state.account.ops.remove(&op);
    let s = &mut cx.view.server_settings_ui;
    (s.op, s.guild, s.role, s.channel, s.overwrite, s.emoji) = (None, GuildPatch::default(), RolePatch::default(), ChannelPatch::default(), None, None);
    Some(id)
}

/// The layer.
pub fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, page: Page) {
    // Left or deleted meanwhile (GUILD_DELETE).
    let Some(name) = cx.state.guild(guild_id).map(|g| g.name.clone()) else {
        close(cx);
        return;
    };
    // A deleted channel or role: back to the server's pages.
    let page = match page {
        Page::Channel(c) if !cx.state.channels.contains_key(&c) => Page::Overview,
        Page::Role(r) if !cx.state.guild(guild_id).is_some_and(|g| g.roles.iter().any(|x| x.id == r)) => Page::Roles,
        p => p,
    };
    cx.view.server_settings = Some((guild_id, page));
    enter(cx, guild_id, page);
    // An answer that landed after the page was left must not keep the webhook tokens.
    if page != Page::Webhooks {
        webhooks::forget(&mut cx.state.account.extras);
    }
    let (mut pick, mut tab, mut delete, mut delete_server) = (None, None, false, false);
    let asking = delete_open(ui.ctx(), guild_id);
    let close_now = settings_layer(
        ui,
        cx,
        "server_settings",
        |ui, cx| match page {
            Page::Channel(c) => {
                let ch = cx.state.channels.get(&c);
                let category = ch.is_some_and(|c| c.kind == ct::GUILD_CATEGORY);
                let parent = ch.and_then(|c| c.parent_id).map(|p| cx.state.channel_name(p));
                let prefix = if category { "" } else { "# " };
                nav_heading(ui, cx.theme, &format!("{prefix}{}", cx.state.channel_name(c)), true);
                if let Some(p) = parent {
                    hint(ui, cx.theme, &p);
                }
                let perms = cx.view.server_settings_ui.perms_tab;
                if nav_item(ui, cx.theme, Icon::Gear, "Overview", !perms, false) {
                    tab = Some(false);
                }
                if nav_item(ui, cx.theme, Icon::Lock, "Permissions", perms, false) {
                    tab = Some(true);
                }
                if cx.state.account_check(&AccountCommand::DeleteChannel { channel_id: c }).is_ok() {
                    delete = nav_item(ui, cx.theme, Icon::Trash, if category { "Delete category" } else { "Delete channel" }, false, true);
                }
            }
            _ => {
                let mut first = true;
                for (heading, pages) in [(name.as_str(), &Page::SERVER[..]), ("Apps", &Page::APPS[..]), ("Community", &Page::COMMUNITY[..]), ("User management", &Page::PEOPLE[..]), ("Moderation", &Page::MODERATION[..])] {
                    let shown: Vec<Page> = pages.iter().copied().filter(|p| p.allowed(cx.state, guild_id) || *p == page).collect();
                    if shown.is_empty() {
                        continue;
                    }
                    nav_heading(ui, cx.theme, heading, std::mem::take(&mut first));
                    for p in shown {
                        if nav_item(ui, cx.theme, p.icon(), p.title(), page.title() == p.title(), false) {
                            pick = Some(p);
                        }
                    }
                }
                // Last row, as in Discord: the owner's red Delete Server, asking first.
                if cx.state.account_check(&AccountCommand::DeleteGuild { guild_id }).is_ok() {
                    ui.add_space(8.0);
                    delete_server = nav_item(ui, cx.theme, Icon::Trash, "Delete server", false, true);
                }
            }
        },
        |ui, cx| match page {
            Page::Overview => overview(ui, cx, guild_id),
            Page::Safety => {
                safety(ui, cx, guild_id);
                safety::actions(ui, cx, guild_id);
            }
            Page::Boost => boost::boost(ui, cx, guild_id),
            Page::Profile => profile::profile(ui, cx, guild_id),
            Page::Tag => tag::tag(ui, cx, guild_id),
            Page::Roles => roles(ui, cx, guild_id),
            Page::Role(r) => role_editor(ui, cx, guild_id, r),
            Page::Emoji => emoji(ui, cx, guild_id),
            Page::Stickers => stickers::stickers(ui, cx, guild_id),
            Page::Soundboard => soundboard::soundboard(ui, cx, guild_id),
            Page::Widget => widget::widget(ui, cx, guild_id),
            Page::Template => template::template(ui, cx, guild_id),
            Page::Integrations => integrations::integrations(ui, cx, guild_id),
            Page::Webhooks => webhooks::webhooks(ui, cx, guild_id),
            Page::AutoMod => automod::automod(ui, cx, guild_id),
            Page::AuditLog => audit_log::audit_log(ui, cx, guild_id),
            Page::Members => members(ui, cx, guild_id),
            Page::Applications => members::applications::applications(ui, cx, guild_id),
            Page::Invites => invites(ui, cx, guild_id),
            Page::Access => access::access(ui, cx, guild_id),
            Page::Community => community::community(ui, cx, guild_id),
            Page::Web => web::web(ui, cx, guild_id),
            Page::Discovery => discovery::discovery(ui, cx, guild_id),
            Page::Onboarding => onboarding::onboarding(ui, cx, guild_id),
            Page::Welcome => welcome::welcome(ui, cx, guild_id),
            Page::Bans => bans(ui, cx, guild_id),
            Page::Channel(c) if cx.view.server_settings_ui.perms_tab => channel_permissions(ui, cx, guild_id, c),
            Page::Channel(c) => channel_overview(ui, cx, guild_id, c),
        },
    );
    if let Some(p) = pick {
        cx.view.server_settings = Some((guild_id, p));
    }
    if let Some(perms) = tab {
        let s = &mut cx.view.server_settings_ui;
        (s.perms_tab, s.channel, s.target, s.overwrite) = (perms, ChannelPatch::default(), None, None);
    }
    if delete_server {
        open_delete(ui.ctx(), guild_id);
    }
    // The question belongs to the layer, not to Overview: the nav row opens it from any page.
    delete_dialog(ui.ctx(), cx, guild_id);
    if delete && let Page::Channel(c) = page {
        server_menu::ask_delete_channel(cx.view, cx.state, c);
    }
    if close_now && !asking {
        close(cx);
    }
}

// ---------------------------------------------------------------------------
// Shared bits
// ---------------------------------------------------------------------------

/// Text field over a draft: shows `saved` until edited; editing back to `saved` drops the draft.
fn text_field(ui: &mut egui::Ui, draft: &mut Option<String>, saved: &str, limit: usize, rows: usize, enabled: bool) {
    let mut v = draft.clone().unwrap_or_else(|| saved.to_owned());
    let edit = if rows > 1 { TextEdit::multiline(&mut v).desired_rows(rows) } else { TextEdit::singleline(&mut v) };
    if ui.add_enabled(enabled, edit.char_limit(limit).desired_width(f32::INFINITY)).changed() {
        *draft = (v != saved).then_some(v);
    }
}

/// A value draft: None when it equals the saved value.
fn set<T: PartialEq>(draft: &mut Option<T>, saved: T, v: T) {
    *draft = (v != saved).then_some(v);
}

/// A setting row (§12): the label (ui 14/500) and `tip` as its muted description on the left,
/// the switch on the right, a hairline under it. Some(new value) when toggled.
fn switch_row(ui: &mut egui::Ui, pal: &Pal, label: &str, tip: &str, on: bool, enabled: bool) -> Option<bool> {
    let mut v = on;
    let changed = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(0, 12))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let w = (ui.available_width() - 56.0).max(80.0);
                ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(RichText::new(label).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).wrap());
                    if !tip.is_empty() {
                        ui.add(egui::Label::new(RichText::new(tip).size(pal.meta()).color(pal.muted)).wrap());
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| ui.add_enabled(enabled, |ui: &mut egui::Ui| switch(ui, pal, &mut v)).changed()).inner
            })
            .inner
        })
        .inner;
    hairline(ui, pal);
    changed.then_some(v)
}

/// The `rule` hairline between rows of one list.
fn hairline(ui: &mut egui::Ui, pal: &Pal) {
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, pal.tk.rule));
    ui.add_space(1.0);
}

/// Floating "unsaved changes" bar at the bottom of the page column while `dirty` or a save is
/// pending / failed. Some(true) = Save, Some(false) = Reset.
fn save_bar(ui: &mut egui::Ui, cx: &UiCx<'_>, dirty: bool, why_not: Option<&str>) -> Option<bool> {
    let status = op_state(cx.state, cx.view.server_settings_ui.op);
    let pending = matches!(status, Some(OpState::Pending));
    let failed = match status {
        Some(OpState::Failed(e)) => Some(e.as_str()),
        _ => None,
    };
    if !dirty && !pending && failed.is_none() {
        return None;
    }
    let pal = Pal::new(cx.theme);
    let clip = ui.clip_rect();
    let col = ui.max_rect();
    let width = col.width().min(clip.width() - 20.0).max(200.0);
    let pos = pos2(col.left(), clip.bottom() - 20.0 - 52.0);
    // A float (E2): `raised`, a `rule` edge, the popup shadow.
    let shadow = ui.ctx().global_style().visuals.popup_shadow;
    let frame = egui::Frame::new().fill(pal.tk.raised).corner_radius(pal.card_radius()).stroke(Stroke::new(1.0, pal.tk.rule)).inner_margin(egui::Margin::symmetric(12, 10)).shadow(shadow);
    egui::Area::new(ui.make_persistent_id("rc_save_bar"))
        .order(egui::Order::Middle)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            frame
                .show(ui, |ui| {
                    ui.set_width(width - 24.0);
                    let (text, color) = match failed {
                        Some(e) => (e, pal.danger),
                        None => ("You have unsaved changes.", pal.text),
                    };
                    egui::Sides::new()
                        .height(32.0)
                        .shrink_left()
                        .show(
                            ui,
                            |ui| ui.add(egui::Label::new(RichText::new(text).color(color)).truncate()).on_hover_text(text),
                            |ui| {
                                let label = if pending { "Saving…" } else { "Save changes" };
                                let mut r = button(ui, &pal, Btn::Primary, label, !pending && dirty && why_not.is_none());
                                if let Some(w) = why_not {
                                    r = r.on_disabled_hover_text(w);
                                }
                                let reset = button(ui, &pal, Btn::Ghost, "Reset", !pending).clicked();
                                if r.clicked() { Some(true) } else { reset.then_some(false) }
                            },
                        )
                        .1
                })
                .inner
        })
        .inner
}

/// Search field with a magnifier inside. True when the text changed.
fn search_field(ui: &mut egui::Ui, text: &mut String, hint_text: &str) -> bool {
    // Leaves ~120 px for a button beside it (Create Role) in narrow windows.
    let w = (ui.available_width() - 120.0).clamp(120.0, 360.0);
    let field = TextEdit::singleline(text).hint_text(hint_text).margin(egui::Margin { left: 26, right: 4, top: 2, bottom: 2 }).desired_width(w);
    let resp = ui.add(field);
    let glass = Rect::from_center_size(pos2(resp.rect.left() + 14.0, resp.rect.center().y), Vec2::splat(14.0));
    icons::paint(ui.painter(), Icon::Search, glass, ui.visuals().weak_text_color(), Color32::TRANSPARENT);
    resp.changed()
}

/// A list heading with its count right-aligned (meta, muted), as the member list groups do:
/// "Roles" .... 12. No "Roles — 12".
fn section_count(ui: &mut egui::Ui, theme: &crate::theme::Theme, title: &str, n: usize) {
    // `section`'s spacing and type, plus the count at the row's right edge.
    let pal = Pal::new(theme);
    ui.add_space(32.0 - ui.spacing().item_spacing.y);
    let head = ui.label(RichText::new(title).font(super::semibold(pal.heading())).color(pal.text)).rect;
    ui.painter().text(pos2(ui.max_rect().right(), head.center().y), Align2::RIGHT_CENTER, n.to_string(), FontId::proportional(pal.meta()), pal.muted);
}

/// A muted line in the middle of an empty list.
fn empty(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).color(pal.muted)));
}

/// The page's one primary action (Create role, Upload emoji): `messages::button` `Primary`.
fn accent_button(ui: &mut egui::Ui, theme: &crate::theme::Theme, label: &str, enabled: bool) -> egui::Response {
    button(ui, &Pal::new(theme), Btn::Primary, label, enabled)
}

fn danger_button(ui: &mut egui::Ui, pal: &Pal, label: &str, enabled: bool) -> egui::Response {
    button(ui, pal, Btn::Danger, label, enabled)
}

/// A radio row (§9): the 20 px radio, then the label (ui 14/500). Clicked = picked.
fn radio_row(ui: &mut egui::Ui, pal: &Pal, label: &str, on: bool, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(360.0), 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let dot = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), Vec2::splat(20.0));
    paint_radio(ui.painter(), pal, dot, on);
    let color = if enabled { pal.text } else { pal.muted };
    ui.painter().text(pos2(rect.left() + 32.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::new(pal.ui(), crate::theme::medium_family()), color);
    if resp.has_focus() {
        focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, on, label));
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// Roles highest first (rank: position, then the lower id higher); @everyone last.
fn sorted_roles(roles: &[GuildRole]) -> Vec<&GuildRole> {
    let mut v: Vec<&GuildRole> = roles.iter().collect();
    v.sort_by_key(|r| (std::cmp::Reverse(r.position), r.id));
    v
}

fn role_color(r: &GuildRole, pal: &Pal) -> Color32 {
    if r.color == 0 { pal.muted } else { rgb(r.color) }
}

mod access;
mod audit_log;
mod automod;
mod boost;
mod channel;
mod community;
mod integrations;
mod members;
mod onboarding;
mod overview;
mod profile;
mod roles;
mod safety;
mod soundboard;
mod stickers;
mod tag;
mod template;
mod discovery;
mod web;
mod webhooks;
mod welcome;
mod widget;

pub(in crate::ui) use boost::{bar_shown, progress};
pub(in crate::ui) use channel::SLOWMODE;
use channel::{channel_overview, channel_permissions};
use members::{bans, invites, members};
pub(in crate::ui) use overview::can_hand_to;
use overview::{EMOJI_PX, EmojiEdit, delete_dialog, delete_open, emoji, fetch_emoji_roles, open_delete, overview, reset, safety};
use roles::{PERMS, PermRow, T, V, role_editor, roles};

/// Every permission bit the roles page lists, with its name, in the page's order.
pub(in crate::ui) fn perm_names() -> impl Iterator<Item = (u8, &'static str)> {
    PERMS.iter().flat_map(|(_, rows)| rows.iter().map(|r| (r.0, r.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_names() {
        assert_eq!(Page::from_name("roles"), Some(Page::Roles));
        assert_eq!(Page::from_name("Bans"), Some(Page::Bans));
        assert_eq!(Page::from_name("safety"), Some(Page::Safety));
        assert_eq!(Page::from_name("Safety Setup"), Some(Page::Safety));
        assert_eq!(Page::from_name("server template"), Some(Page::Template));
        assert_eq!(Page::from_name("widget"), Some(Page::Widget));
        assert_eq!(Page::from_name("soundboard"), Some(Page::Soundboard));
        assert_eq!(Page::from_name("integrations"), Some(Page::Integrations));
        assert_eq!(Page::from_name("webhooks"), Some(Page::Webhooks));
        assert_eq!(Page::from_name("automod"), Some(Page::AutoMod));
        assert_eq!(Page::from_name("applications"), Some(Page::Applications));
        assert_eq!(Page::from_name("audit log"), Some(Page::AuditLog));
        assert_eq!(Page::from_name("access"), Some(Page::Access));
        assert_eq!(Page::from_name("web presence"), Some(Page::Web));
        assert_eq!(Page::from_name("discovery"), Some(Page::Discovery));
        assert_eq!(Page::from_name("community"), Some(Page::Community));
        assert_eq!(Page::from_name("onboarding"), Some(Page::Onboarding));
        assert_eq!(Page::from_name("welcome screen"), Some(Page::Welcome));
        assert_eq!(Page::from_name("role-42"), Some(Page::Role(Id(42))));
        assert_eq!(Page::from_name("channel-7"), Some(Page::Channel(Id(7))));
        assert_eq!(Page::from_name("boost"), Some(Page::Boost));
        assert_eq!(Page::from_name("Server profile"), Some(Page::Profile));
        assert_eq!(Page::from_name("server tag"), Some(Page::Tag));
        assert_eq!(Page::from_name(""), None);
        assert_eq!(Page::from_name("role-x"), None);
    }

    #[test]
    fn web_presence_sits_in_the_community_group_and_every_page_is_in_one_group() {
        assert!(Page::COMMUNITY.contains(&Page::Web) && !Page::SERVER.contains(&Page::Web));
        assert!(Page::COMMUNITY.contains(&Page::Discovery));
        let all: Vec<Page> = Page::SERVER.into_iter().chain(Page::APPS).chain(Page::COMMUNITY).chain(Page::PEOPLE).chain(Page::MODERATION).collect();
        for (i, p) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(p), "{p:?} is listed twice");
        }
    }

    /// A server where I hold `bits`, with the given features.
    fn member(bits: u64, features: &[&str]) -> AppState {
        use crate::model::{Guild, Member, Perms, User};
        let mut s = AppState::default();
        s.me = Some(User { id: Id(1), ..Default::default() });
        let role = GuildRole { id: Id(5), permissions: Perms(bits), ..Default::default() };
        s.guilds = vec![Guild { id: Id(10), owner_id: Id(99), roles: vec![role], features: features.iter().map(|f| (*f).to_owned()).collect(), ..Default::default() }];
        s.my_members.insert(Id(10), Member { roles: vec![Id(5)], ..Default::default() });
        s
    }

    #[test]
    fn applications_show_only_where_the_server_reviews_new_members() {
        let g = Id(10);
        let kick = |features: &[&str]| member(perm::KICK_MEMBERS, features);
        assert!(Page::Applications.allowed(&kick(&["MEMBER_VERIFICATION_MANUAL_APPROVAL"]), g));
        assert!(!Page::Applications.allowed(&kick(&["COMMUNITY"]), g), "kick rights alone are no reason");
        let plain = member(0, &[]);
        assert!(Page::Boost.allowed(&plain, g) && !Page::Profile.allowed(&plain, g), "boost is for everyone, the profile for managers");
        assert_eq!(first_page(&plain, g), None, "the boost page alone doesn't make Server Settings appear");
    }
}
