//! Server settings > Server tag: the short tag (up to four letters or numbers) and the two colours
//! of the badge members can wear beside their name. It is a boost perk: the controls open when the
//! server lists the Server tag feature (`GUILD_TAGS`, read from `GET /guilds/{g}` like the other
//! pages); without it the page says what unlocks it and links to Discord. The profile is read and
//! saved like the Server profile page (`ProfileGet` / `ProfileSave`, Manage Server); Discord draws
//! the badge from its icon and the colours, so the new badge shows after the save is read back.
//! The badge icon itself is not picked here. The endpoint is unconfirmed.

use super::profile::{colour_row, demo, op};
use super::*;
use crate::api::community::{MAX_TAG, Profile, ProfilePatch};
use crate::backend::{CommunityCommand, Fetch, ProfileSlot, Reply};
use crate::model::PrimaryGuild;

/// The server feature that unlocks tags.
const PERK: &str = "GUILD_TAGS";

/// The edits (None = as saved).
#[derive(Debug, Default, PartialEq)]
pub(super) struct Draft {
    tag: Option<String>,
    primary: Option<String>,
    secondary: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct State {
    draft: Draft,
    slot: Option<ProfileSlot>,
    save: Option<Reply>,
}

/// Does the server list the perk? None while its settings aren't in.
fn unlocked(features: &[String]) -> bool {
    features.iter().any(|f| f == PERK)
}

fn patch_of(d: &Draft) -> ProfilePatch {
    ProfilePatch { tag: d.tag.clone(), badge_color_primary: d.primary.clone(), badge_color_secondary: d.secondary.clone(), ..ProfilePatch::default() }
}

/// Offline: the sample after a save.
fn applied(mut p: Profile, patch: &ProfilePatch) -> Profile {
    if let Some(t) = &patch.tag {
        p.tag = Some(t.trim().to_owned());
    }
    if let Some(c) = &patch.badge_color_primary {
        p.badge_color_primary = Some(c.clone());
    }
    if let Some(c) = &patch.badge_color_secondary {
        p.badge_color_secondary = Some(c.clone());
    }
    p
}

/// Asks for the profile (and, for the perk, the server's settings); offline a sample answers.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    fetch_config(cx, guild_id);
    if super::profile::allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = ProfileSlot::default();
    if crate::config::offline_mode() {
        let sample = Profile { tag: Some("RUST".into()), badge_color_primary: Some("#32a070".into()), badge_color_secondary: Some("#57b59e".into()), ..demo() };
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(sample);
        cx.view.server_settings_ui.tag.slot = Some(slot);
        return;
    }
    cx.view.server_settings_ui.tag.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::ProfileGet { guild_id, slot }));
}

pub(super) fn tag(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let answer = cx.view.server_settings_ui.tag.save.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        cx.view.server_settings_ui.tag.save = None;
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        cx.view.server_settings_ui.tag.draft = Draft::default();
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = super::profile::allowed(cx.state, guild_id);
    let perk = match &cx.state.account.guild_config {
        // Offline sample: unlocked, or locked with `RUSTCORD_TAG_DEMO=locked`.
        _ if crate::config::offline_mode() => Some(std::env::var("RUSTCORD_TAG_DEMO").map_or(true, |v| v != "locked")),
        Some((g, Some(Ok(cfg)))) if *g == guild_id => Some(unlocked(&cfg.features)),
        _ => None,
    };
    let can = check.is_ok() && perk == Some(true);
    let saved = cx.view.server_settings_ui.tag.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let images = &mut *cx.images;
    let s = &mut cx.view.server_settings_ui.tag;
    let mut retry = false;
    let mut problem = None;
    page_title(ui, theme, "Server tag");
    hint(ui, theme, "A short tag with a badge. Members can wear it beside their name to show they belong here.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    if perk == Some(false) {
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new("Server tags are a boost perk. Spend your boosts on it in Discord, then come back to set the tag.").color(pal.muted)).wrap());
        if button(ui, &pal, Btn::Secondary, "Boost on Discord", true).on_hover_text("Opens Discord's own page: boosting is bought and applied there").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://discord.com/channels/{guild_id}")));
        }
    }
    match &saved {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if check.is_ok() { "Loading…" } else { "The tag is only shown to members who can manage the server." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(saved)) => {
            problem = patch_of(&s.draft).problem();
            let now_tag = s.draft.tag.clone().unwrap_or_else(|| saved.tag.clone().unwrap_or_default());
            section(ui, theme, "Tag");
            hint(ui, theme, &format!("Up to {MAX_TAG} letters or numbers."));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut text = now_tag.clone();
                if ui.add_enabled(can, TextEdit::singleline(&mut text).hint_text("TAG").char_limit(MAX_TAG + 4).desired_width(96.0)).changed() {
                    set(&mut s.draft.tag, saved.tag.clone().unwrap_or_default(), text);
                }
                // How it will read beside a name: the saved badge and the tag as typed.
                let pg = PrimaryGuild { identity_guild_id: Some(guild_id), identity_enabled: Some(true), tag: Some(now_tag.trim().to_owned()), badge: saved.badge_hash.clone() };
                if !now_tag.trim().is_empty() {
                    let (rect, _) = ui.allocate_exact_size(vec2(super::super::cosmetics::tag_chip_width(ui, &pg, pal.size) + 8.0, 28.0), Sense::hover());
                    super::super::cosmetics::tag_chip(ui, images, &pg, pos2(rect.left() + 4.0, rect.center().y), pal.size, pal.text);
                }
            });

            section(ui, theme, "Badge colours");
            hint(ui, theme, "Discord draws the badge from its icon and these two colours. The new badge shows after you save.");
            ui.add_space(4.0);
            for (label, saved_c, draft) in [("Primary colour", &saved.badge_color_primary, &mut s.draft.primary), ("Secondary colour", &saved.badge_color_secondary, &mut s.draft.secondary)] {
                field_label(ui, theme, label);
                let saved_c = saved_c.as_deref().unwrap_or("");
                let shown = draft.clone().unwrap_or_else(|| saved_c.to_owned());
                colour_row(ui, &pal, (&shown, saved_c), draft, can);
            }
            ui.add_space(24.0);
        }
    }
    let patch = patch_of(&s.draft);
    let dirty = !patch.is_empty();
    // A tag field left empty is no change to save; a tag typed away is named by `problem`.
    let why_not = problem.or_else(|| (perk != Some(true) && dirty).then_some("This server needs the Server tag perk."));
    match save_bar(ui, cx, dirty, why_not) {
        Some(true) => {
            let op = op(guild_id);
            if cx.state.account.begin(op) {
                cx.view.server_settings_ui.op = Some(op);
                if crate::config::offline_mode() {
                    if let Some(slot) = &cx.view.server_settings_ui.tag.slot {
                        let mut v = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if let Fetch::Ready(p) = &*v {
                            *v = Fetch::Ready(applied(p.clone(), &patch));
                        }
                    }
                    cx.state.account.ops.insert(op, OpState::Done(None));
                } else {
                    let reply = Reply::default();
                    cx.view.server_settings_ui.tag.save = Some(reply.clone());
                    cx.cmd.send(Command::Community(CommunityCommand::ProfileSave { guild_id, patch: Box::new(patch), reply }));
                }
            }
        }
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.tag.draft = Draft::default();
        }
        None => {}
    }
    if retry {
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_perk_is_the_servers_tag_feature() {
        assert!(unlocked(&["COMMUNITY".to_owned(), PERK.to_owned()]));
        assert!(!unlocked(&["COMMUNITY".to_owned()]));
    }

    #[test]
    fn a_save_carries_only_the_edited_tag_fields() {
        let d = Draft { tag: Some("CRAB".into()), secondary: Some("#112233".into()), ..Draft::default() };
        let patch = patch_of(&d);
        assert_eq!(patch.problem(), None);
        assert!(patch.badge_color_primary.is_none() && patch.description.is_none());
        let after = applied(Profile::default(), &patch);
        assert_eq!((after.tag.as_deref(), after.badge_color_secondary.as_deref(), after.badge_color_primary), (Some("CRAB"), Some("#112233"), None));
        assert!(patch_of(&Draft::default()).is_empty());
        assert!(patch_of(&Draft { tag: Some("TOO LONG".into()), ..Draft::default() }).problem().is_some());
    }
}
