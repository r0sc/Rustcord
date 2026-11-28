//! Server settings > Webhooks: create a webhook (name, avatar, channel), see each one's channel,
//! creator and date, edit it, copy its URL and delete it; announcement channels followed from
//! other servers are listed with the same edit and remove. The list is
//! `GET /guilds/{g}/webhooks` (`AccountState::extras`); each write asks for it again. A
//! webhook's URL holds a secret token: the page shows it masked, Copy puts it on the clipboard
//! and nowhere else, and it is never logged, cached or written to a file. Manage Webhooks.

use super::*;
use crate::api::guild_admin::{AddedBy, Extra, ExtraKind, Webhook, WebhookSource, webhook_problem};
use overview::{channel_combo, channels_of};

/// Channel kinds a webhook can post to.
const KINDS: [u8; 5] = [ct::GUILD_TEXT, ct::GUILD_ANNOUNCEMENT, ct::GUILD_VOICE, ct::GUILD_FORUM, ct::GUILD_MEDIA];
/// Avatar texture size (a 40 px avatar at up to 2x).
const AVATAR_PX: u32 = 80;

/// May I see and change webhooks?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if state.guild_permissions(guild_id) & perm::MANAGE_WEBHOOKS != 0 { Ok(()) } else { Err("You need the Manage Webhooks permission.") }
}

/// The avatar choice of the form.
#[derive(Debug, Default, PartialEq)]
enum Avatar {
    /// As it is (or none, for a new webhook).
    #[default]
    Keep,
    Remove,
    File(PathBuf),
}

/// The form of a new webhook or of the one being edited (`id`).
#[derive(Debug, Default)]
pub(super) struct Draft {
    open: bool,
    id: Option<Id>,
    name: String,
    channel: Option<Id>,
    avatar: Avatar,
}

impl Draft {
    fn problem(&self) -> Option<&'static str> {
        webhook_problem(&self.name).or_else(|| self.channel.is_none().then_some("Choose the channel it posts to."))
    }

    /// The avatar as the update request wants it.
    fn avatar_change(&self) -> Option<Option<PathBuf>> {
        match &self.avatar {
            Avatar::Keep => None,
            Avatar::Remove => Some(None),
            Avatar::File(p) => Some(Some(p.clone())),
        }
    }

    fn command(&self) -> Option<AccountCommand> {
        let (name, channel_id) = (self.name.trim().to_owned(), self.channel?);
        Some(match self.id {
            Some(webhook_id) => AccountCommand::UpdateWebhook { webhook_id, name, channel_id, avatar: self.avatar_change() },
            None => AccountCommand::CreateWebhook { channel_id, name, avatar: self.avatar_change().flatten() },
        })
    }
}

/// Texture keys of the open list (dropped when the page closes).
pub(super) fn avatar_urls(list: &[Webhook]) -> Vec<String> {
    list.iter().filter_map(avatar_url).collect()
}

fn avatar_url(w: &Webhook) -> Option<String> {
    let user = crate::model::User { id: w.id, avatar: w.avatar.clone(), ..Default::default() };
    w.avatar.as_deref().filter(|h| !h.is_empty()).map(|_| cdn::avatar_url(&user, AVATAR_PX, false))
}

/// The channels I may see and manage webhooks in.
fn postable_channels(state: &AppState, guild_id: Id) -> Vec<(Id, String)> {
    let need = perm::VIEW_CHANNEL | perm::MANAGE_WEBHOOKS;
    let mut v = channels_of(state, guild_id, &KINDS);
    v.retain(|(id, _)| state.channel_permissions(*id) & need == need);
    v
}

/// Drops the parsed list (its webhooks carry their secret tokens) when the page is left.
pub(super) fn forget(extras: &mut crate::api::guild_admin::ServerExtras) {
    extras.webhooks = None;
}

/// Asks for the list; offline there is no backend, so a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    if crate::config::offline_mode() {
        let channels = channels_of(cx.state, guild_id, &KINDS);
        let list = demo(&channels.iter().map(|c| c.0).collect::<Vec<_>>());
        // `RUSTCORD_WEBHOOK_DEMO=edit` (offline only): the edit form of the first webhook is open.
        if std::env::var("RUSTCORD_WEBHOOK_DEMO").is_ok_and(|v| v == "edit") && cx.view.server_settings_ui.webhook.id.is_none() {
            let w = &list[0];
            cx.view.server_settings_ui.webhook = Draft { open: true, id: Some(w.id), name: w.title().to_owned(), channel: w.channel_id, avatar: Avatar::Keep };
        }
        cx.state.account.extras.apply(guild_id, ExtraKind::Webhooks, Ok(Extra::Webhooks(list)));
        return;
    }
    cx.state.account.extras.start(guild_id, ExtraKind::Webhooks);
    cx.cmd.send(Command::Account(AccountCommand::FetchServerExtra { guild_id, kind: ExtraKind::Webhooks }));
}

/// Offline sample: two incoming webhooks and one followed channel, in the server's own channels.
fn demo(channels: &[Id]) -> Vec<Webhook> {
    let at = |i: usize| channels.get(i % channels.len().max(1)).copied();
    let by = |n: &str| Some(AddedBy { id: Id(7), username: n.into(), global_name: None });
    let token = || Some(crate::auth::Secret::new("demo-token-never-shown".into()));
    vec![
        Webhook { id: Id(1_450_000_000_000_000_001), kind: Webhook::INCOMING, channel_id: at(0), user: by("ana"), name: Some("Build status".into()), token: token(), ..Default::default() },
        Webhook { id: Id(1_460_000_000_000_000_002), kind: Webhook::INCOMING, channel_id: at(1), user: by("ben"), name: Some("Release notes".into()), token: token(), ..Default::default() },
        Webhook {
            id: Id(1_470_000_000_000_000_003),
            kind: Webhook::FOLLOWER,
            channel_id: at(0),
            name: Some("Rust Blog".into()),
            source_guild: Some(WebhookSource { id: Id(9), name: "Rust Community".into() }),
            source_channel: Some(WebhookSource { id: Id(10), name: "announcements".into() }),
            ..Default::default()
        },
    ]
}

/// The line under a webhook's name: its channel, and who made it and when (the date is in its id).
fn subtitle(state: &AppState, w: &Webhook) -> String {
    let channel = w.channel_id.map(|c| state.channel_name(c));
    let mut parts: Vec<String> = Vec::new();
    if w.kind == Webhook::FOLLOWER {
        let from = match (&w.source_channel, &w.source_guild) {
            (Some(c), Some(g)) => format!("Follows #{} from {}", c.name, g.name),
            (Some(c), None) => format!("Follows #{}", c.name),
            _ => "Follows an announcement channel".to_owned(),
        };
        parts.push(from);
    }
    parts.extend(channel.map(|c| format!("Posts to {c}")));
    let made = created_on(w.id);
    match w.user.as_ref().map(|u| u.global_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| u.username.clone())) {
        Some(n) if !n.is_empty() => parts.push(format!("Created by {n} on {made}")),
        _ => parts.push(format!("Created on {made}")),
    }
    parts.join(" · ")
}

/// A snowflake's day, as "14.09.2026".
pub(super) fn created_on(id: Id) -> String {
    chrono::DateTime::from_timestamp_millis(i64::try_from(id.timestamp_ms()).unwrap_or(0)).map_or_else(String::new, |t| t.with_timezone(&chrono::Local).format("%d.%m.%Y").to_string())
}

pub(super) fn webhooks(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        cx.view.server_settings_ui.webhook = Draft::default();
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let check = allowed(state, guild_id);
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let busy = matches!(status, Some(OpState::Pending));
    let channels = postable_channels(state, guild_id);
    let list = match &state.account.extras {
        x if x.guild_id == guild_id => x.webhooks.as_ref(),
        _ => None,
    };
    let images = &mut *cx.images;
    let s = &mut cx.view.server_settings_ui;
    let (mut acts, mut retry, mut copied, mut cancel) = (Vec::new(), false, false, false);
    page_title(ui, theme, "Webhooks");
    hint(ui, theme, "A webhook lets another service post messages to a channel. Anyone who has its URL can post as it, so keep the URL private.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    ui.add_space(8.0);
    let mut b = accent_button(ui, theme, "Create webhook", check.is_ok() && !s.webhook.open && !busy && !channels.is_empty());
    if let Err(why) = check {
        b = b.on_disabled_hover_text(why);
    } else if channels.is_empty() {
        b = b.on_disabled_hover_text("This server has no channel a webhook can post to.");
    }
    if b.clicked() {
        s.webhook = Draft { open: true, channel: channels.first().map(|c| c.0), name: "New webhook".into(), ..Draft::default() };
    }
    // The form of a new webhook or of the one being edited.
    if s.webhook.open {
        let d = &mut s.webhook;
        let saved = list.and_then(|l| l.as_ref().ok()).and_then(|l| l.iter().find(|w| Some(w.id) == d.id));
        egui::Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(12).show(ui, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                field_label(ui, theme, "Name");
                let name = ui.add(TextEdit::singleline(&mut d.name).char_limit(80).desired_width(f32::INFINITY));
                field_label(ui, theme, "Channel");
                if let Some(c) = channel_combo(ui, "rc_webhook_channel", d.channel, &channels, "Choose a channel", true) {
                    d.channel = c;
                }
                field_label(ui, theme, "Avatar");
                ui.horizontal(|ui| {
                    if button(ui, &pal, Btn::Secondary, "Choose image", true).clicked()
                        && let Some(p) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
                    {
                        d.avatar = Avatar::File(p);
                    }
                    let has = match &d.avatar {
                        Avatar::File(_) => true,
                        Avatar::Keep => saved.is_some_and(|w| w.avatar.is_some()),
                        Avatar::Remove => false,
                    };
                    if button(ui, &pal, Btn::Ghost, "Remove image", has).clicked() {
                        d.avatar = if d.id.is_some() { Avatar::Remove } else { Avatar::Keep };
                    }
                    match &d.avatar {
                        Avatar::File(p) => drop(ui.add(egui::Label::new(RichText::new(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).color(pal.muted)).truncate())),
                        Avatar::Remove => hint(ui, theme, "The image is removed when you save."),
                        Avatar::Keep => {}
                    }
                });
                if let Some(w) = saved.filter(|w| w.token.is_some()) {
                    field_label(ui, theme, "Webhook URL");
                    // The label shrinks, so a large font never pushes the button out of the form.
                    egui::Sides::new().shrink_left().show(
                        ui,
                        |ui| drop(ui.add(egui::Label::new(RichText::new(w.masked_url()).color(pal.muted)).selectable(false).truncate())),
                        |ui| {
                            if button(ui, &pal, Btn::Secondary, "Copy URL", true).on_hover_text("Copy the webhook URL to the clipboard").clicked()
                                && let Some(url) = w.url()
                            {
                                ui.ctx().copy_text(url.expose().to_owned());
                                copied = true;
                            }
                        },
                    );
                }
                let problem = d.problem();
                if let Some(why) = problem.filter(|_| !d.name.is_empty()) {
                    error_text(ui, theme, why);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = match (busy, d.id.is_some()) {
                        (true, _) => "Saving…",
                        (_, true) => "Save",
                        _ => "Create",
                    };
                    let mut go = button(ui, &pal, Btn::Primary, label, problem.is_none() && !busy);
                    if let Some(why) = problem {
                        go = go.on_disabled_hover_text(why);
                    }
                    let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (go.clicked() || (enter && problem.is_none())) && !busy {
                        acts.extend(d.command().map(Act::Save));
                    }
                    cancel = button(ui, &pal, Btn::Ghost, "Cancel", !busy).clicked();
                    if let Some(id) = d.id {
                        ui.add_space(16.0);
                        if button(ui, &pal, Btn::Danger, "Delete webhook", !busy).clicked() {
                            let body = "Services that post to it stop working. This can't be undone.".to_owned();
                            acts.push(Act::Ask { title: format!("Delete {}?", d.name.trim()), body, button: "Delete webhook", then: AccountCommand::DeleteWebhook { webhook_id: id }, danger: true, watch: true });
                        }
                    }
                });
            });
            if let Some(OpState::Failed(e)) = &status {
                error_text(ui, theme, e);
            }
        });
    } else if let Some(OpState::Failed(e)) = &status {
        error_text(ui, theme, e);
    }
    match list {
        None => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        Some(Err(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Ok(list)) => {
            for (title, kind, none) in [("Webhooks", Webhook::INCOMING, "No webhooks yet. Create one to let another service post here."), ("Followed channels", Webhook::FOLLOWER, "No announcement channels are followed in this server.")] {
                let rows: Vec<&Webhook> = list.iter().filter(|w| w.kind == kind).collect();
                section_count(ui, theme, title, rows.len());
                ui.add_space(4.0);
                if rows.is_empty() {
                    empty(ui, &pal, none);
                }
                for w in rows {
                    let (mut edit, mut copy) = (false, false);
                    egui::Sides::new().height(56.0).shrink_left().show(
                        ui,
                        |ui| {
                            let (icon, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                            match avatar_url(w).and_then(|u| images.get(ui.ctx(), &u, AVATAR_PX, false)) {
                                Some(t) => egui::Image::from_texture(t).maintain_aspect_ratio(true).fit_to_exact_size(icon.size()).corner_radius(20.0).paint_at(ui, icon),
                                None => {
                                    ui.painter().circle_filled(icon.center(), 20.0, pal.tk.hover);
                                    let letter = w.title().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                                    ui.painter().text(icon.center(), Align2::CENTER_CENTER, letter, FontId::new(pal.heading(), crate::theme::medium_family()), pal.muted);
                                }
                            }
                            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), egui::Layout::top_down(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(egui::Label::new(RichText::new(w.title()).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                                ui.add(egui::Label::new(RichText::new(subtitle(state, w)).size(pal.meta()).color(pal.muted)).truncate());
                            });
                        },
                        |ui| {
                            edit = vector_button(ui, &pal, Icon::Edit, "Edit webhook", 28.0, false, pal.text).clicked();
                            if w.token.is_some() {
                                copy = button(ui, &pal, Btn::Secondary, "Copy URL", true).on_hover_text("Copy the webhook URL to the clipboard").clicked();
                            }
                        },
                    );
                    if copy && let Some(url) = w.url() {
                        ui.ctx().copy_text(url.expose().to_owned());
                        copied = true;
                    }
                    if edit {
                        s.webhook = Draft { open: true, id: Some(w.id), name: w.title().to_owned(), channel: w.channel_id, avatar: Avatar::Keep };
                    }
                    hairline(ui, &pal);
                }
            }
        }
    }
    if cancel {
        s.webhook = Draft::default();
        if let Some(op) = s.op.take() {
            cx.state.account.ops.remove(&op);
        }
    }
    if copied {
        cx.view.toast("Webhook URL copied.", false);
    }
    apply(cx, guild_id, acts);
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_webhook_needs_a_name_and_a_channel() {
        let mut d = Draft { name: "Build".into(), ..Draft::default() };
        assert!(d.problem().is_some(), "no channel");
        d.channel = Some(Id(5));
        assert_eq!(d.problem(), None);
        d.name = "  ".into();
        assert!(d.problem().is_some());
        d.name = "x".repeat(81);
        assert!(d.problem().is_some());
    }

    #[test]
    fn the_form_builds_the_right_request() {
        let mut d = Draft { name: " Build ".into(), channel: Some(Id(5)), ..Draft::default() };
        assert!(matches!(d.command(), Some(AccountCommand::CreateWebhook { channel_id: Id(5), ref name, avatar: None }) if name == "Build"));
        d.id = Some(Id(9));
        assert!(matches!(d.command(), Some(AccountCommand::UpdateWebhook { webhook_id: Id(9), avatar: None, .. })), "an edit keeps the avatar");
        d.avatar = Avatar::Remove;
        assert!(matches!(d.command(), Some(AccountCommand::UpdateWebhook { avatar: Some(None), .. })));
        d.avatar = Avatar::File("a.png".into());
        assert!(matches!(d.command(), Some(AccountCommand::UpdateWebhook { avatar: Some(Some(_)), .. })));
        d.channel = None;
        assert!(d.command().is_none());
    }

    #[test]
    fn rows_say_where_and_who() {
        let state = AppState::default();
        let list = demo(&[Id(1)]);
        let line = subtitle(&state, &list[0]);
        assert!(line.contains("Created by ana on "), "{line}");
        assert!(subtitle(&state, &list[2]).starts_with("Follows #announcements from Rust Community"));
    }

    #[test]
    fn the_token_never_shows_in_the_masked_url_or_in_debug() {
        let w = &demo(&[])[0];
        assert!(!w.masked_url().contains("demo-token") && w.masked_url().ends_with("••••••••••••••••"));
        assert!(!format!("{w:?}").contains("demo-token"));
        assert!(w.url().unwrap().expose().ends_with("/demo-token-never-shown"));
    }

    #[test]
    fn leaving_the_page_drops_the_tokens() {
        let mut extras = crate::api::guild_admin::ServerExtras::default();
        extras.apply(Id(1), ExtraKind::Webhooks, Ok(Extra::Webhooks(demo(&[]))));
        assert!(matches!(&extras.webhooks, Some(Ok(l)) if l.iter().any(|w| w.token.is_some())));
        forget(&mut extras);
        assert!(extras.webhooks.is_none());
    }

    #[test]
    fn only_webhook_managers_may_look() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }
}
