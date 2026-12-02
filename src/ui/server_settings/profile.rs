//! Server settings > Server profile: the card people see when they find the server. Edit the
//! description, the colour, up to five traits (an emoji and a label each) and the games it
//! plays. The profile is read when the page opens (`CommunityCommand::ProfileGet`); the edits
//! are a draft saved by the page's bar, one `ProfileSave` carrying the changed fields only
//! (Manage Server). The endpoint is unconfirmed (api/community/profile.rs).

use super::*;
use crate::api::community::{MAX_DESCRIPTION, MAX_GAMES, MAX_LABEL, MAX_TRAITS, Profile, ProfilePatch, Trait, valid_hex};
use crate::backend::{CommunityCommand, Fetch, ProfileSlot, Reply};

/// The edits (None = as saved).
#[derive(Debug, Default, PartialEq)]
pub(super) struct Draft {
    description: Option<String>,
    color: Option<String>,
    games: Option<Vec<Id>>,
    traits: Option<Vec<Trait>>,
}

#[derive(Debug, Default)]
pub(super) struct State {
    draft: Draft,
    slot: Option<ProfileSlot>,
    /// The save on its way.
    save: Option<Reply>,
    /// The game being typed and why it wasn't added.
    new_game: String,
    game_problem: Option<&'static str>,
    /// The saved games list (names of the profile's games, and what a typed name is looked up
    /// in), read once when the page opens: None = not read yet, Some(None) = none on disk.
    table: Option<Option<crate::activity::Table>>,
}

/// May I edit the profile?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::ProfileGet { guild_id, slot: ProfileSlot::default() }.check(state)
}

/// The progress entry the page's bar watches.
fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// Offline sample.
fn demo() -> Profile {
    Profile { description: Some("A workshop for people who write Rust and want a second pair of eyes.".into()), brand_color_primary: Some("#3d6f8e".into()), game_application_ids: Vec::new(), traits: vec![Trait::new("🦀", "Rust"), Trait::new("🛠", "Tools")] }
}

/// Asks for the profile; offline a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = ProfileSlot::default();
    let table = &mut cx.view.server_settings_ui.profile.table;
    if table.is_none() {
        *table = Some(crate::activity::Table::load(&crate::activity::table_path()));
    }
    if crate::config::offline_mode() {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Fetch::Ready(demo());
        cx.view.server_settings_ui.profile.slot = Some(slot);
        return;
    }
    cx.view.server_settings_ui.profile.slot = Some(slot.clone());
    cx.cmd.send(Command::Community(CommunityCommand::ProfileGet { guild_id, slot }));
}

/// What the profile is with the draft applied.
fn effective(saved: &Profile, d: &Draft) -> Profile {
    Profile {
        description: d.description.clone().or_else(|| saved.description.clone()),
        brand_color_primary: d.color.clone().or_else(|| saved.brand_color_primary.clone()),
        game_application_ids: d.games.clone().unwrap_or_else(|| saved.game_application_ids.clone()),
        traits: d.traits.clone().unwrap_or_else(|| saved.traits.clone()),
    }
}

/// The save for the draft.
fn patch_of(d: &Draft) -> ProfilePatch {
    ProfilePatch { description: d.description.clone(), brand_color_primary: d.color.clone(), game_application_ids: d.games.clone(), traits: d.traits.clone() }
}

/// Offline: the sample after a save.
fn applied(mut p: Profile, patch: &ProfilePatch) -> Profile {
    if let Some(d) = &patch.description {
        p.description = Some(d.clone());
    }
    if let Some(c) = &patch.brand_color_primary {
        p.brand_color_primary = Some(c.clone());
    }
    if let Some(g) = &patch.game_application_ids {
        p.game_application_ids.clone_from(g);
    }
    if let Some(t) = &patch.traits {
        p.traits.clone_from(t);
    }
    p
}

fn parse_hex(s: &str) -> Option<Color32> {
    valid_hex(s).then(|| Color32::from_rgb(u8::from_str_radix(&s[1..3], 16).unwrap_or(0), u8::from_str_radix(&s[3..5], 16).unwrap_or(0), u8::from_str_radix(&s[5..7], 16).unwrap_or(0)))
}

/// A game's name from the saved games list, or its number.
fn game_name(table: Option<&crate::activity::Table>, id: Id) -> String {
    table.and_then(|t| t.app(id)).map_or_else(|| format!("Game {id}"), |a| a.name.to_string())
}

pub(super) fn profile(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    // The answer of a save: the page's bar shows it.
    let answer = cx.view.server_settings_ui.profile.save.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    if let Some(r) = answer {
        cx.view.server_settings_ui.profile.save = None;
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        cx.view.server_settings_ui.profile.draft = Draft::default();
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let can = check.is_ok();
    let saved = cx.view.server_settings_ui.profile.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let s = &mut cx.view.server_settings_ui.profile;
    let (mut retry, mut add_game) = (false, false);
    page_title(ui, theme, "Server profile");
    hint(ui, theme, "The card people see when they find your server: what it's about, its colour, what it's into and the games it plays.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    let mut problem = None;
    match &saved {
        None | Some(Fetch::Loading) => {
            ui.add_space(8.0);
            hint(ui, theme, if can { "Loading…" } else { "The profile is only shown to members who can manage the server." });
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(saved)) => {
            let now = effective(saved, &s.draft);
            problem = patch_of(&s.draft).problem();
            section(ui, theme, "Description");
            hint(ui, theme, &format!("{} of {MAX_DESCRIPTION} characters", now.description.as_deref().unwrap_or("").chars().count()));
            ui.add_space(4.0);
            text_field(ui, &mut s.draft.description, saved.description.as_deref().unwrap_or(""), MAX_DESCRIPTION + 20, 4, can);

            section(ui, theme, "Colour");
            hint(ui, theme, "The colour at the top of the card.");
            ui.add_space(4.0);
            let shown = now.brand_color_primary.clone().unwrap_or_default();
            ui.horizontal(|ui| {
                let mut c = parse_hex(&shown).unwrap_or(pal.accent);
                let mut rgb = [c.r(), c.g(), c.b()];
                ui.add_enabled_ui(can, |ui| {
                    if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Pick a colour").changed() {
                        c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        set(&mut s.draft.color, saved.brand_color_primary.clone().unwrap_or_default(), format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()));
                    }
                });
                let mut text = shown.clone();
                if ui.add_enabled(can, TextEdit::singleline(&mut text).hint_text("#3d6f8e").char_limit(7).desired_width(96.0)).changed() {
                    set(&mut s.draft.color, saved.brand_color_primary.clone().unwrap_or_default(), text);
                }
            });

            section_count(ui, theme, "Traits", now.traits.len());
            hint(ui, theme, "Up to five short phrases with an emoji, like a hobby or a topic.");
            ui.add_space(4.0);
            let mut traits = now.traits.clone();
            let mut remove = None;
            for (i, t) in traits.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let mut emoji = t.emoji_name.clone().unwrap_or_default();
                    if ui.add_enabled(can && t.emoji_id.is_none(), TextEdit::singleline(&mut emoji).hint_text("🙂").char_limit(8).desired_width(48.0)).changed() {
                        t.emoji_name = Some(emoji);
                    }
                    ui.add_enabled(can, TextEdit::singleline(&mut t.label).hint_text("Label").char_limit(MAX_LABEL + 10).desired_width((ui.available_width() - 44.0).clamp(80.0, 320.0)));
                    if vector_button(ui, &pal, Icon::Trash, "Remove trait", 28.0, false, pal.danger).clicked() && can {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                traits.remove(i);
            }
            if button(ui, &pal, Btn::Secondary, "Add trait", can && traits.len() < MAX_TRAITS).clicked() {
                traits.push(Trait::default());
            }
            s.draft.traits = (traits != saved.traits).then_some(traits);

            section_count(ui, theme, "Games", now.game_application_ids.len());
            hint(ui, theme, "Games your members play together. Type the name as Discord lists it.");
            ui.add_space(4.0);
            let names = s.table.as_ref().and_then(Option::as_ref);
            let mut games = now.game_application_ids.clone();
            let mut gone = None;
            for (i, id) in games.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(game_name(names, *id)).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if vector_button(ui, &pal, Icon::Trash, "Remove game", 28.0, false, pal.danger).clicked() && can {
                            gone = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = gone {
                games.remove(i);
            }
            ui.horizontal(|ui| {
                let enter = ui.add_enabled(can && games.len() < MAX_GAMES, TextEdit::singleline(&mut s.new_game).hint_text("Game name").char_limit(64).desired_width(240.0)).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                add_game = (button(ui, &pal, Btn::Secondary, "Add game", can && games.len() < MAX_GAMES && !s.new_game.trim().is_empty()).clicked() || enter) && !s.new_game.trim().is_empty();
            });
            if add_game {
                let typed = s.new_game.trim();
                match names.map(|t| t.by_name(typed).map(|a| a.id)) {
                    None => s.game_problem = Some("The games list isn't downloaded yet. It arrives a moment after you sign in."),
                    Some(None) => s.game_problem = Some("Discord's list has no game with that name."),
                    Some(Some(id)) if games.contains(&id) => s.game_problem = Some("That game is listed already."),
                    Some(Some(id)) => {
                        games.push(id);
                        s.new_game.clear();
                        s.game_problem = None;
                    }
                }
            }
            if let Some(why) = s.game_problem {
                ui.add(egui::Label::new(RichText::new(why).size(pal.meta()).color(pal.danger)).wrap());
            }
            s.draft.games = (games != saved.game_application_ids).then_some(games);
            ui.add_space(24.0);
        }
    }
    let patch = patch_of(&s.draft);
    let dirty = !patch.is_empty();
    match save_bar(ui, cx, dirty, problem) {
        Some(true) => {
            let op = op(guild_id);
            if cx.state.account.begin(op) {
                cx.view.server_settings_ui.op = Some(op);
                if crate::config::offline_mode() {
                    // No backend offline: the sample takes the edits.
                    if let Some(slot) = &cx.view.server_settings_ui.profile.slot {
                        sample_save(slot, &patch);
                    }
                    cx.state.account.ops.insert(op, OpState::Done(None));
                } else {
                    let reply = Reply::default();
                    cx.view.server_settings_ui.profile.save = Some(reply.clone());
                    cx.cmd.send(Command::Community(CommunityCommand::ProfileSave { guild_id, patch: Box::new(patch), reply }));
                }
            }
        }
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.profile.draft = Draft::default();
        }
        None => {}
    }
    if retry {
        fetch(cx, guild_id);
    }
}

/// Offline: the saved sample takes `patch`.
fn sample_save(slot: &ProfileSlot, patch: &ProfilePatch) {
    let mut v = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Fetch::Ready(p) = &*v {
        *v = Fetch::Ready(applied(p.clone(), patch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draft_shows_over_the_saved_profile() {
        let saved = demo();
        assert_eq!(effective(&saved, &Draft::default()), saved);
        let d = Draft { description: Some("New".into()), games: Some(vec![Id(7)]), ..Draft::default() };
        let now = effective(&saved, &d);
        assert_eq!((now.description.as_deref(), now.game_application_ids.as_slice(), now.traits.len()), (Some("New"), &[Id(7)][..], 2));
        assert_eq!(now.brand_color_primary, saved.brand_color_primary);
    }

    #[test]
    fn a_save_carries_the_draft_and_the_sample_takes_it() {
        let d = Draft { color: Some("#112233".into()), traits: Some(vec![Trait::new("🎮", "Games")]), ..Draft::default() };
        let patch = patch_of(&d);
        assert_eq!(patch.problem(), None);
        assert!(patch.description.is_none() && patch.game_application_ids.is_none());
        let after = applied(demo(), &patch);
        assert_eq!((after.brand_color_primary.as_deref(), after.traits.len(), after.description), (Some("#112233"), 1, demo().description));
        assert!(patch_of(&Draft::default()).is_empty());
    }

    #[test]
    fn colours_parse_only_as_hex() {
        assert_eq!(parse_hex("#3d6f8e"), Some(Color32::from_rgb(0x3d, 0x6f, 0x8e)));
        assert_eq!(parse_hex("3d6f8e"), None);
        assert_eq!(parse_hex("#3d6f8"), None);
    }

    #[test]
    fn only_managers_may_edit() {
        assert!(allowed(&AppState::default(), Id(1)).is_err());
    }

    #[test]
    fn a_game_without_the_list_is_named_by_its_number() {
        assert_eq!(game_name(None, Id(9)), "Game 9");
    }
}
