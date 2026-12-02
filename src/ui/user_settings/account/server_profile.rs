//! Profiles > Server profiles: how I look in one server. The nickname is free (`SetMyNick`);
//! the avatar, banner, About me and pronouns are Nitro's (`SetServerProfile`, gated on the real
//! `premium_type`, the fields stay visible but locked without it). Images are one request per
//! click (Change picks a file, Remove asks first); the nickname, About me and pronouns go out
//! together on Save, one request each. The values come from `GET /users/{me}/profile?guild_id=`.

use super::*;
use crate::api::account::server_profile_problem;
use crate::api::guild_admin::profile as sp;
use crate::backend::{AccountOp, ServerProfilePatch};
use crate::model::Id;

#[derive(Clone, Default, PartialEq)]
struct Texts {
    pronouns: String,
    bio: String,
}

/// The text fields' drafts for one server, kept in egui memory (dropped with the app).
#[derive(Clone, Default)]
struct Draft {
    guild: Id,
    loaded: bool,
    error: Option<String>,
    base: Texts,
    text: Texts,
    /// What the last Save sent (becomes `base` when it is answered).
    sent: Texts,
}

fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::SetServerProfile, target: Some(guild_id) }
}

/// Which fields of `text` differ from `base` once trimmed: the patch Save sends (None = nothing).
fn text_patch(base: &Texts, text: &Texts) -> Option<ServerProfilePatch> {
    let (b, t) = (base.bio.trim(), text.bio.trim());
    let (bp, tp) = (base.pronouns.trim(), text.pronouns.trim());
    let patch = ServerProfilePatch { bio: (b != t).then(|| t.to_owned()), pronouns: (bp != tp).then(|| tp.to_owned()), ..Default::default() };
    (!patch.is_empty()).then_some(patch)
}

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, me: &User) {
    let pal = Pal::new(cx.theme);
    let Some((guild_id, _)) = cx.view.user_settings_ui.server_tab else { return };
    crate::ui::hint(ui, cx.theme, "Show who you are with a different nickname in each of your servers. With Nitro, add an avatar, banner, About me and pronouns too.");
    ui.add_space(8.0);
    field_label(ui, &pal, "Choose a server");
    let name = |id| cx.state.guilds.iter().find(|g| g.id == id).map_or("", |g| g.name.as_str());
    let mut pick = guild_id;
    egui::ComboBox::from_id_salt("rc_server_profile").width(260.0).selected_text(name(guild_id)).icon(super::super::combo_icon).show_ui(ui, |ui| {
        for g in &cx.state.guilds {
            ui.selectable_value(&mut pick, g.id, &g.name);
        }
    });
    if pick != guild_id {
        cx.view.user_settings_ui.server_tab = Some((pick, None));
        return;
    }
    ui.add_space(10.0);
    field_label(ui, &pal, "Server nickname");
    let nick = cx.state.find_member(guild_id, me.id).and_then(|m| m.nick.clone()).unwrap_or_default();
    let probe = AccountCommand::SetMyNick { guild_id, nick: None };
    let (allowed, nick_op) = (cx.state.account_check(&probe), probe.op());
    let nick_state = cx.state.account.ops.get(&nick_op).cloned();
    let nick_pending = nick_state == Some(OpState::Pending);
    let mut nick_text = match &cx.view.user_settings_ui.server_tab {
        Some((_, Some(d))) => d.clone(),
        _ => nick.clone(),
    };
    ui.add_enabled(allowed.is_ok() && !nick_pending, TextEdit::singleline(&mut nick_text).char_limit(NAME_MAX).hint_text(me.display_name()).desired_width(320.0));
    cx.view.user_settings_ui.server_tab = Some((guild_id, Some(nick_text.clone())));
    if let Err(why) = allowed {
        crate::ui::hint(ui, cx.theme, why);
    }
    op_line(ui, &pal, nick_state.as_ref(), "Saving…");

    // ----- Nitro: pronouns, About me, avatar, banner
    crate::api::account::note_premium_type(me.premium_type);
    let gate = server_profile_problem(me.premium_type);
    let id = egui::Id::unique(("rc_server_profile_draft", guild_id.0));
    let mut d: Draft = ui.data(|d| d.get_temp(id)).filter(|d: &Draft| d.guild == guild_id).unwrap_or_else(|| Draft { guild: guild_id, ..Draft::default() });
    if gate.is_none() && !d.loaded && d.error.is_none() {
        crate::ui::profile_modal::fetch(cx, me.id, Some(guild_id));
        if let Some(entry) = cx.state.profile(me.id, Some(guild_id)).filter(|e| !e.loading) {
            match &entry.result {
                Some(Ok(p)) => {
                    let f = p.guild_member_profile.as_ref();
                    let t = Texts { pronouns: f.and_then(|f| f.pronouns.clone()).unwrap_or_default(), bio: f.and_then(|f| f.bio.clone()).unwrap_or_default() };
                    (d.base, d.text, d.sent) = (t.clone(), t.clone(), t);
                    d.loaded = true;
                }
                Some(Err(e)) => d.error = Some(e.clone()),
                None => {}
            }
        }
    }
    let state = cx.state.account.ops.get(&op(guild_id)).cloned();
    if let Some(OpState::Done(_)) = state {
        d.base = d.sent.clone();
        cx.state.account.ops.remove(&op(guild_id));
        // The cached profile is older than the save: read it again (Remove shows only with a banner).
        cx.state.social.profiles.retain(|e| (e.user_id, e.guild_id) != (me.id, Some(guild_id)));
        d.loaded = false;
    }
    let pending = state == Some(OpState::Pending);
    let ready = d.loaded && gate.is_none() && !pending;
    ui.add_space(10.0);
    if let Some(why) = gate {
        crate::ui::hint(ui, cx.theme, &format!("{why} Your nickname above is free."));
        ui.add_space(6.0);
    }
    if let Some(e) = &d.error {
        ui.label(RichText::new(format!("This server's profile didn't load ({e}).")).size(pal.meta()).color(pal.danger));
        if crate::ui::messages::button(ui, &pal, Btn::Ghost, "Try again", true).clicked() {
            d.error = None;
            cx.state.social.profiles.retain(|e| (e.user_id, e.guild_id) != (me.id, Some(guild_id)));
        }
    } else if gate.is_none() && !d.loaded {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
            ui.label(RichText::new("Loading this server's profile…").size(pal.meta()).color(pal.muted));
        });
    }
    let member = cx.state.find_member(guild_id, me.id);
    let has_avatar = member.is_some_and(|m| m.avatar.is_some());
    let has_banner = cx.state.profile(me.id, Some(guild_id)).and_then(|e| e.result.as_ref()?.as_ref().ok()?.guild_member_profile.as_ref()?.banner.as_ref()).is_some();
    let mut send: Option<ServerProfilePatch> = None;
    let mut ask: Option<(&str, ServerProfilePatch)> = None;
    for (avatar, has) in [(true, has_avatar), (false, has_banner)] {
        let (title, tip) = if avatar { ("Server avatar", "PNG, JPG, GIF or WebP, cropped to a square. A GIF keeps moving with Nitro.") } else { ("Server banner", "Cropped to 1024×409.") };
        ui.horizontal(|ui| {
            crate::ui::button_row(ui);
            // Locked like the fields below: the label dims with them.
            ui.add_enabled_ui(ready, |ui| field_label(ui, &pal, title));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if has {
                    let r = crate::ui::messages::button(ui, &pal, Btn::Ghost, "Remove", ready).on_hover_text(if avatar { "Use your account avatar here" } else { "Remove the server banner" });
                    if r.clicked() {
                        let none = Some(None);
                        ask = Some((title, if avatar { ServerProfilePatch { avatar: none, ..Default::default() } } else { ServerProfilePatch { banner: none, ..Default::default() } }));
                    }
                }
                let change = crate::ui::messages::button(ui, &pal, Btn::Secondary, "Change", ready);
                let clicked = match gate {
                    None => change.on_hover_text(tip).clicked(),
                    Some(why) => change.on_disabled_hover_text(why).clicked(),
                };
                if clicked && let Some(path) = rfd::FileDialog::new().add_filter("Images", &IMAGE_TYPES).pick_file() {
                    send = Some(if avatar { ServerProfilePatch { avatar: Some(Some(path)), ..Default::default() } } else { ServerProfilePatch { banner: Some(Some(path)), ..Default::default() } });
                    d.sent = d.base.clone();
                }
            });
        });
    }
    ui.add_enabled_ui(ready, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        field_label(ui, &pal, "Pronouns");
        ui.add(TextEdit::singleline(&mut d.text.pronouns).char_limit(sp::PRONOUNS_MAX).hint_text("Add your pronouns").desired_width(f32::INFINITY));
        ui.add_space(10.0);
        field_label(ui, &pal, "About me");
        format::bio_box(ui, &pal, &mut d.text.bio, sp::BIO_MAX);
        let n = d.text.bio.chars().count();
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| ui.label(RichText::new(format!("{}", sp::BIO_MAX.saturating_sub(n))).size(pal.meta()).color(pal.muted)));
    });
    let problem = text_problem(&d.text);
    if let Some(p) = problem {
        ui.label(RichText::new(p).size(pal.meta()).color(pal.danger));
    }
    op_line(ui, &pal, state.as_ref(), "Saving…");
    ui.add_space(8.0);
    let patch = text_patch(&d.base, &d.text);
    let nick_dirty = nick_text.trim() != nick;
    let dirty = patch.is_some() || nick_dirty;
    let busy = pending || nick_pending;
    let mut save = false;
    ui.horizontal(|ui| {
        let can_save = dirty && !busy && problem.is_none() && (!nick_dirty || allowed.is_ok()) && (patch.is_none() || ready);
        save = primary_button(ui, cx.theme, if busy { "Saving…" } else { "Save changes" }, can_save).clicked();
        if crate::ui::messages::button(ui, &pal, Btn::Ghost, "Reset", dirty && !busy).clicked() {
            d.text = d.base.clone();
            nick_text = nick.clone();
            cx.view.user_settings_ui.server_tab = Some((guild_id, Some(nick.clone())));
        }
    });
    if save {
        if nick_dirty {
            let cmd = AccountCommand::SetMyNick { guild_id, nick: Some(nick_text.trim().to_owned()).filter(|t| !t.is_empty()) };
            if cx.state.account.begin(cmd.op()) {
                cx.cmd.send(Command::Account(cmd));
            }
        }
        if let Some(patch) = patch {
            d.sent = d.text.clone();
            send = Some(patch);
        }
    }
    if let Some(patch) = send {
        let cmd = AccountCommand::SetServerProfile { guild_id, patch };
        if cx.state.account.begin(cmd.op()) {
            cx.cmd.send(Command::Account(cmd));
        }
    }
    if let Some((title, patch)) = ask {
        let then = Command::Account(AccountCommand::SetServerProfile { guild_id, patch });
        let what = title.to_lowercase();
        cx.view.confirm(format!("Remove the {what}?"), format!("Your {what} goes back to your account's for this server."), "Remove", then);
    }
    ui.data_mut(|data| data.insert_temp(id, d));
}

/// Why the About me or pronouns draft cannot be saved, if it cannot.
fn text_problem(t: &Texts) -> Option<&'static str> {
    sp::text_problem(Some(&t.bio), Some(&t.pronouns))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nitro_unlocks_the_fields_and_the_nickname_stays_free() {
        for other in [0, 1, 3] {
            assert!(server_profile_problem(other).is_some(), "premium_type {other}");
        }
        assert!(server_profile_problem(2).is_none());
    }

    #[test]
    fn save_sends_only_the_text_that_changed() {
        let base = Texts { pronouns: "she/her".into(), bio: "hi".into() };
        assert_eq!(text_patch(&base, &base), None);
        let same_but_spaces = Texts { pronouns: " she/her ".into(), bio: "hi ".into() };
        assert_eq!(text_patch(&base, &same_but_spaces), None, "whitespace is not an edit");
        let p = text_patch(&base, &Texts { pronouns: "".into(), bio: "hi".into() }).unwrap();
        assert_eq!((p.pronouns.as_deref(), p.bio), (Some(""), None), "cleared pronouns go out blank");
    }

    #[test]
    fn long_text_is_refused_before_it_is_sent() {
        assert!(text_problem(&Texts { pronouns: "x".into(), bio: "y".repeat(191) }).is_some());
        assert!(text_problem(&Texts { pronouns: "x".into(), bio: "y".repeat(190) }).is_none());
    }
}
