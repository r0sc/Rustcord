//! Invite cards: a discord.gg / discord.com/invite link in a message shows the server it opens
//! (icon, name, how many are online and in it) with Join, or Joined when I am in it already.
//! The invite is asked for when its card is drawn (`GET /invites/{code}`, cached 10 minutes by
//! `AppState::request_invite`, what the official client does too); joining is one
//! `AcceptInvite` per click, never retried, and a captcha answer says to join in the official
//! app. A click on the link itself shows the same card in a popup (`link_popup`).

use crate::api::cdn;
use crate::backend::{AccountCommand, Command};
use crate::state::account::OpState;
use crate::ui::images;
use crate::ui::messages::{Btn, Pal, button};
use crate::ui::{UiCx, icons, semibold};
use crate::theme::bold_family;
use egui::{Color32, Frame, Label, Margin, RichText, Sense, Stroke, Vec2, vec2};

/// Cards one message shows (the first links; the rest stay plain links).
const MAX_CARDS: usize = 3;
const WIDTH: f32 = 440.0;
const ICON: f32 = 48.0;

/// The distinct invite codes in `text`, in order, at most `MAX_CARDS`: bare links, `<link>` and
/// the target of a masked link alike.
pub(in crate::ui) fn codes(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for host in ["discord.gg/", "discord.com/invite/", "discordapp.com/invite/"] {
        for (at, _) in text.match_indices(host) {
            // Not the tail of another word or host (`notdiscord.gg/x`, `a.discord.gg/x`).
            if text[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '-') && !text[..at].ends_with("www.") {
                continue;
            }
            let tail = &text[at + host.len()..];
            let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(tail.len());
            if let Some(code) = crate::api::guild_admin::invite_code(&format!("{host}{}", &tail[..end]))
                && !out.iter().any(|c| c.eq_ignore_ascii_case(code))
            {
                out.push(code.to_owned());
            }
        }
    }
    // Several hosts interleave: keep the order the codes have in the text.
    out.sort_by_key(|c| text.find(c.as_str()).unwrap_or(usize::MAX));
    out.truncate(MAX_CARDS);
    out
}

/// What a card shows, decided from the answer (pure, tested).
#[derive(Debug, PartialEq)]
enum Look {
    Loading,
    /// Gone, revoked or expired.
    Invalid,
    /// Another failure (offline, rate limited); `Retry` asks again.
    Failed(String),
    Server,
    /// A friend invite: nothing to join here.
    Friend,
}

fn look(result: Option<&Result<crate::model::Invite, String>>, now: chrono::DateTime<chrono::Utc>) -> Look {
    match result {
        None => Look::Loading,
        Some(Err(e)) if e.contains("invalid or has expired") => Look::Invalid,
        Some(Err(e)) => Look::Failed(e.clone()),
        Some(Ok(i)) if i.expires_at.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).is_some_and(|t| t < now) => Look::Invalid,
        Some(Ok(i)) if i.kind == 2 => Look::Friend,
        Some(Ok(_)) => Look::Server,
    }
}

/// 12345 -> "12,345".
fn grouped(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The popup of a clicked invite link (markdown.rs).
pub(in crate::ui) fn link_popup(r: &egui::Response, cx: &mut UiCx<'_>, code: &str) {
    let pal = Pal::new(cx.theme);
    egui::Popup::from_toggle_button_response(r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_max_width(WIDTH);
        card(ui, cx, &pal, code, false);
    });
}

fn joining_id() -> egui::Id {
    egui::Id::unique("rc_invite_joining")
}

pub(in crate::ui) fn card(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, code: &str, own: bool) {
    if cx.state.request_invite(code, std::time::Instant::now()) {
        cx.cmd.send(Command::Account(AccountCommand::ResolveInvite { code: code.to_owned() }));
    }
    let result = cx.state.invite_preview(code).and_then(|p| p.result.clone());
    let which = look(result.as_ref(), chrono::Utc::now());
    let invite = result.and_then(Result::ok).filter(|_| matches!(which, Look::Server | Look::Friend));
    let guild = invite.as_ref().and_then(|i| i.guild.as_ref());
    let group = invite.as_ref().is_some_and(|i| i.kind == 1);
    let member = guild.is_some_and(|g| cx.state.guild(g.id).is_some());
    let accept = AccountCommand::AcceptInvite {
        code: code.to_owned(),
        guild_id: guild.map(|g| g.id),
        channel_id: invite.as_ref().and_then(|i| i.channel.as_ref()).map(|c| c.id),
        channel_type: invite.as_ref().and_then(|i| i.channel.as_ref()).map(|c| c.kind),
    };
    let mine: Option<String> = ui.ctx().data(|d| d.get_temp(joining_id()));
    let op = mine.as_deref().filter(|m| *m == code).and_then(|_| cx.state.account.ops.get(&accept.op()).cloned());

    let header = match (&which, own, group) {
        (Look::Friend, ..) => "Friend invite",
        (_, true, true) => "You sent an invite to join a group",
        (_, true, false) => "You sent an invite to join a server",
        (_, false, true) => "You've been invited to join a group",
        _ => "You've been invited to join a server",
    };
    let mut retry = false;
    let mut join = false;
    Frame::new().fill(pal.surface).stroke(Stroke::new(1.0, pal.tk.rule)).corner_radius(pal.card_radius()).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(WIDTH));
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.add(Label::new(RichText::new(header.to_uppercase()).size(pal.badge()).family(bold_family()).color(pal.muted)).selectable(false));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
            let name = guild.map(|g| g.name.clone()).or_else(|| invite.as_ref().and_then(|i| i.channel.as_ref()).and_then(|c| c.name.clone())).unwrap_or_default();
            let seed = guild.map_or(0, |g| g.id.0);
            let tex = guild.and_then(|g| cdn::guild_icon_url(g, 96, false)).and_then(|u| cx.images.get(ui.ctx(), &u, 96, false));
            match (&which, tex) {
                (Look::Server, Some(t)) => egui::Image::from_texture(t).corner_radius(14).paint_at(ui, rect),
                (Look::Server | Look::Friend, None) if !name.is_empty() => images::paint_initial(ui.painter(), rect, 14.0, seed, &name, pal.dark),
                _ => _ = ui.painter().rect_filled(rect, 14, pal.tk.selected),
            }
            let button_w = 84.0;
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - button_w - 8.0).max(120.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                match &which {
                    Look::Loading => {
                        ui.add(Label::new(RichText::new("Loading invite…").size(pal.heading()).color(pal.muted)).selectable(false));
                    }
                    Look::Invalid => {
                        ui.add(Label::new(RichText::new("Invite invalid").font(semibold(pal.heading())).color(pal.text)).selectable(false));
                        ui.add(Label::new(RichText::new(if own { "It expired or was revoked. Send a new one." } else { "It expired or was revoked. Ask for a new one." }).size(pal.meta()).color(pal.muted)).wrap());
                    }
                    Look::Failed(e) => {
                        ui.add(Label::new(RichText::new("Couldn't load this invite").font(semibold(pal.heading())).color(pal.text)).selectable(false));
                        ui.add(Label::new(RichText::new(e).size(pal.meta()).color(pal.danger)).wrap());
                    }
                    Look::Friend => {
                        let who = invite.as_ref().and_then(|i| i.inviter.as_ref()).map_or_else(|| "Someone".to_owned(), |u| u.display_name().to_owned());
                        ui.add(Label::new(RichText::new(format!("{who} wants to be friends")).font(semibold(pal.heading())).color(pal.text)).truncate());
                        ui.add(Label::new(RichText::new("Open this invite in the official app.").size(pal.meta()).color(pal.muted)).wrap());
                    }
                    Look::Server => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if let Some((icon, tip)) = guild.and_then(|g| icons::guild_mark(&g.features, 0)) {
                                let (r, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                icons::paint(ui.painter(), icon, r, pal.text, pal.surface);
                                resp.on_hover_text(tip);
                            }
                            ui.add(Label::new(RichText::new(&name).font(semibold(pal.heading())).color(pal.text)).truncate());
                        });
                        ui.horizontal(|ui| {
                            let online = crate::theme::Tokens::new(&cx.theme.colors).positive;
                            if let Some(n) = invite.as_ref().and_then(|i| i.approximate_presence_count) {
                                stat(ui, pal, online, &format!("{} Online", grouped(n)));
                            }
                            if let Some(n) = invite.as_ref().and_then(|i| i.approximate_member_count) {
                                stat(ui, pal, pal.muted, &format!("{} Members", grouped(n)));
                            }
                        });
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                let wide = |ui: &mut egui::Ui, kind, text: &str, on: bool| {
                    ui.allocate_ui_with_layout(vec2(button_w, 32.0), egui::Layout::top_down_justified(egui::Align::Center), |ui| button(ui, pal, kind, text, on)).inner
                };
                match which {
                    Look::Server if member => _ = wide(ui, Btn::Secondary, "Joined", false).on_disabled_hover_text("You are in this server"),
                    Look::Server if matches!(op, Some(OpState::Pending)) => _ = wide(ui, Btn::Positive, "Joining…", false),
                    Look::Server => join = wide(ui, Btn::Positive, "Join", true).on_hover_text("Join this server").clicked(),
                    Look::Failed(_) => retry = wide(ui, Btn::Secondary, "Retry", true).clicked(),
                    _ => {}
                }
            });
        });
        if let Some(OpState::Failed(e)) = &op {
            ui.add(Label::new(RichText::new(e).size(pal.meta()).color(pal.danger)).wrap());
        }
    });
    if retry {
        cx.state.account.invite_previews.retain(|p| p.code != code);
    }
    if join && cx.state.account.begin(accept.op()) {
        ui.ctx().data_mut(|d| d.insert_temp(joining_id(), code.to_owned()));
        cx.cmd.send(Command::Account(accept));
    }
}

fn stat(ui: &mut egui::Ui, pal: &Pal, dot: Color32, text: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, dot);
    ui.add(Label::new(RichText::new(text).size(pal.meta()).color(pal.muted)).selectable(false));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Invite;

    #[test]
    fn finds_links_in_text() {
        assert_eq!(codes("join https://discord.gg/abc-1 now"), ["abc-1"]);
        assert_eq!(codes("<https://discord.com/invite/Xy9> and discord.gg/Xy9"), ["Xy9"], "the same code once");
        assert_eq!(codes("[here](https://discordapp.com/invite/q1)"), ["q1"]);
        assert_eq!(codes("x https://discord.gg/a https://discord.gg/b"), ["a", "b"]);
        assert!(codes("notdiscord.gg/abc and a.discord.gg/abc and https://discord.gg/").is_empty());
        assert_eq!(codes("https://www.discord.gg/abc"), ["abc"]);
        let many = (0..6).map(|i| format!("discord.gg/c{i} ")).collect::<String>();
        assert_eq!(codes(&many).len(), MAX_CARDS);
    }

    #[test]
    fn the_card_follows_the_answer() {
        let now = chrono::Utc::now();
        let ok = |kind: u8, expires: Option<&str>| Ok(Invite { kind, expires_at: expires.map(str::to_owned), ..Default::default() });
        assert_eq!(look(None, now), Look::Loading);
        assert_eq!(look(Some(&Err("This invite is invalid or has expired.".into())), now), Look::Invalid);
        assert_eq!(look(Some(&Err("Offline".into())), now), Look::Failed("Offline".into()));
        assert_eq!(look(Some(&ok(0, None)), now), Look::Server);
        assert_eq!(look(Some(&ok(1, None)), now), Look::Server, "a group joins like a server");
        assert_eq!(look(Some(&ok(2, None)), now), Look::Friend);
        assert_eq!(look(Some(&ok(0, Some("2001-01-01T00:00:00+00:00"))), now), Look::Invalid, "past its end");
        assert_eq!(look(Some(&ok(0, Some("2999-01-01T00:00:00+00:00"))), now), Look::Server);
    }

    #[test]
    fn counts_get_separators() {
        assert_eq!([0, 999, 1000, 12_345, 1_234_567].map(grouped), ["0", "999", "1,000", "12,345", "1,234,567"]);
    }
}
