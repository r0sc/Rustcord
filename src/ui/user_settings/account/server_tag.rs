//! Profiles > User profile > Server tag: which server's tag and badge I wear beside my name, or
//! none. Picking a server asks Discord for that server's public profile once (a click, cached) to
//! learn its tag; "Wear this tag" is one `PUT /users/@me/clan` (`AccountCommand::SetServerTag`),
//! "Remove" the same call with no server. USER_UPDATE then refreshes `primary_guild`. Free: the
//! tag itself is set by the server (Server settings > Server tag).

use super::*;
use crate::model::{GuildProfile, Id, PrimaryGuild};

/// The tag I wear now: shown, with text.
fn worn(me: &User) -> Option<&PrimaryGuild> {
    let pg = me.primary_guild.as_deref().or(me.clan.as_deref())?;
    (pg.identity_enabled == Some(true) && pg.identity_guild_id.is_some() && pg.tag.as_deref().is_some_and(|t| !t.trim().is_empty())).then_some(pg)
}

/// The tag a server's profile offers, as a chip to preview. None = the server has no tag.
fn offered(guild_id: Id, p: &GuildProfile) -> Option<PrimaryGuild> {
    let tag = p.tag.as_deref().map(str::trim).filter(|t| !t.is_empty())?;
    Some(PrimaryGuild { identity_guild_id: Some(guild_id), identity_enabled: Some(true), tag: Some(tag.to_owned()), badge: p.badge_hash.clone() })
}

/// Offline there is no backend: a sample profile with a tag answers the pick.
fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if crate::config::offline_mode() {
        if cx.state.request_guild_profile(guild_id, std::time::Instant::now()) {
            let p = GuildProfile { id: guild_id, tag: Some("RUST".into()), ..Default::default() };
            cx.state.apply_account(crate::backend::AccountEvent::GuildProfileLoaded { guild_id, result: Ok(Some(p)) });
        }
        return;
    }
    crate::ui::guild_card::fetch(cx, guild_id);
}

pub(super) fn section(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, me: &User) {
    if cx.state.guilds.is_empty() {
        return;
    }
    let pick_id = egui::Id::unique("rc_server_tag_pick");
    let mut pick = ui.data(|d| d.get_temp::<Option<Id>>(pick_id)).flatten();
    field_label(ui, pal, "Server tag");
    crate::ui::hint(ui, cx.theme, "Show the tag and badge of one of your servers beside your name.");
    ui.add_space(6.0);
    let name = |cx: &UiCx<'_>, id: Id| cx.state.guilds.iter().find(|g| g.id == id).map_or_else(String::new, |g| g.name.clone());
    let pending = cx.state.account.ops.get(&my_op(OpKind::SetServerTag)) == Some(&OpState::Pending);
    let mut send: Option<Option<Id>> = None;
    // What I wear now, with a way off.
    let now = worn(me).cloned();
    ui.horizontal(|ui| {
        match &now {
            Some(pg) => {
                let (rect, _) = ui.allocate_exact_size(vec2(cosmetics::tag_chip_width(ui, pg, pal.size), pal.size + 8.0), Sense::hover());
                cosmetics::tag_chip(ui, cx.images, pg, rect.left_center(), pal.size, pal.text);
                let from = pg.identity_guild_id.map(|g| name(cx, g)).filter(|n| !n.is_empty());
                ui.label(RichText::new(from.map_or_else(|| "You wear this tag".to_owned(), |n| format!("from {n}"))).size(pal.meta()).color(pal.muted));
                if crate::ui::messages::button(ui, pal, Btn::Ghost, "Remove tag", !pending).on_hover_text("Stop showing a server tag").clicked() {
                    send = Some(None);
                }
            }
            None => {
                ui.label(RichText::new("You are not wearing a tag.").size(pal.meta()).color(pal.muted));
            }
        }
    });
    ui.add_space(6.0);
    let before = pick;
    egui::ComboBox::from_id_salt("rc_server_tag").width(260.0).selected_text(pick.map_or_else(|| "Choose a server".to_owned(), |g| name(cx, g))).icon(super::super::combo_icon).show_ui(ui, |ui| {
        for g in &cx.state.guilds {
            ui.selectable_value(&mut pick, Some(g.id), &g.name);
        }
    });
    if pick != before {
        ui.data_mut(|d| d.insert_temp(pick_id, pick));
        if let Some(g) = pick {
            fetch(cx, g);
        }
    }
    if let Some(g) = pick {
        match cx.state.guild_profile_entry(g).map(|e| (e.loading, e.result.clone())) {
            Some((true, _)) | None => {
                ui.add_space(6.0);
                ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
            }
            Some((false, Some(Err(e)))) => {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Could not load this server ({e}).")).size(pal.meta()).color(pal.danger));
            }
            Some((false, Some(Ok(profile)))) => {
                ui.add_space(6.0);
                match profile.as_deref().and_then(|p| offered(g, p)) {
                    Some(pg) => {
                        let already = now.as_ref().is_some_and(|w| w.identity_guild_id == Some(g) && w.tag == pg.tag);
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(cosmetics::tag_chip_width(ui, &pg, pal.size), pal.size + 8.0), Sense::hover());
                            cosmetics::tag_chip(ui, cx.images, &pg, rect.left_center(), pal.size, pal.text);
                            let label = if already { "Wearing this tag" } else { "Wear this tag" };
                            if primary_button(ui, cx.theme, label, !already && !pending).clicked() {
                                send = Some(Some(g));
                            }
                        });
                    }
                    None => crate::ui::hint(ui, cx.theme, &format!("{} has no server tag.", name(cx, g))),
                }
            }
            Some((false, None)) => {}
        }
    }
    op_line(ui, pal, cx.state.account.ops.get(&my_op(OpKind::SetServerTag)), "Saving…");
    if let Some(guild_id) = send {
        let cmd = AccountCommand::SetServerTag { guild_id };
        if cx.state.account.begin(cmd.op()) {
            cx.cmd.send(Command::Account(cmd));
        }
    }
    ui.add_space(12.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_worn_only_when_shown_and_not_blank() {
        let pg = |on, tag: Option<&str>| PrimaryGuild { identity_guild_id: Some(Id(5)), identity_enabled: on, tag: tag.map(Into::into), badge: None };
        let me = |pg| User { primary_guild: Some(Box::new(pg)), ..Default::default() };
        assert!(worn(&me(pg(Some(true), Some("RUST")))).is_some());
        assert!(worn(&me(pg(Some(false), Some("RUST")))).is_none(), "hidden");
        assert!(worn(&me(pg(Some(true), Some("  ")))).is_none(), "blank");
        assert!(worn(&me(pg(Some(true), None))).is_none(), "re-affirm pending");
        assert!(worn(&User::default()).is_none());
    }

    #[test]
    fn a_pick_survives_into_the_next_frame() {
        let ctx = egui::Context::default();
        let pid = egui::Id::unique("rc_server_tag_pick");
        ctx.data_mut(|d| d.insert_temp(pid, Some(Id(7))));
        assert_eq!(ctx.data(|d| d.get_temp::<Option<Id>>(pid)).flatten(), Some(Id(7)));
    }

    #[test]
    fn a_server_offers_its_tag_with_the_badge() {
        let p = GuildProfile { tag: Some(" CRAB ".into()), badge_hash: Some("b1".into()), ..Default::default() };
        let o = offered(Id(9), &p).unwrap();
        assert_eq!((o.identity_guild_id, o.tag.as_deref(), o.badge.as_deref()), (Some(Id(9)), Some("CRAB"), Some("b1")));
        assert!(offered(Id(9), &GuildProfile::default()).is_none());
        assert!(offered(Id(9), &GuildProfile { tag: Some("".into()), ..Default::default() }).is_none());
    }
}
