//! Profile Cosmetics > Game widgets: my favourite game (with a comment and tags), the games I am
//! playing now, the ones I want to play and my collection (COSMETICS_NOTES §11). The list is
//! edited as a draft and goes to Discord whole on Save (`SocialCommand::SaveWidgets`, one
//! request per click). Games come from Discord's suggestions for me (the free-text game search
//! route is not captured, so the picker filters the suggestions).
//! UNCONFIRMED against a live account: the PUT route and the suggestions answer's shape.

use super::super::super::icons::Icon;
use super::super::super::messages::{Pal, vector_button};
use super::super::super::{UiCx, hint, one_line, profile_modal, section, semibold};
use super::super::primary_button;
use crate::backend::{Command, SocialCommand};
use crate::model::{Id, ProfileWidget, WidgetData, WidgetGame};
use egui::{RichText, Sense, TextEdit, vec2};

/// (kind, title, most games, what it is).
const KINDS: [(&str, &str, usize, &str); 4] = [
    ("favorite_games", "Favorite game", 1, "The one game you would pick. Add a note and what you are like at it."),
    ("current_games", "Currently playing", 5, "What you are into right now."),
    ("want_to_play_games", "Want to play", 20, "Games on your list."),
    ("played_games", "Game collection", 20, "Games you like."),
];
/// A comment on the favorite game, in characters [MOB].
const COMMENT_MAX: usize = 200;
/// Only one of these at a time (UD).
const SKILL_TAGS: [&str; 7] = ["noob", "learning_the_ropes", "casual", "getting_good", "intermediate", "expert", "better_than_you"];
const OTHER_TAGS: [&str; 13] = [
    "obsessed",
    "love_it",
    "kind_of_love_it",
    "kind_of_hate_it",
    "rage_quitting",
    "like_it",
    "frustrated",
    "too_easy",
    "looking_for_group",
    "open_to_play",
    "looking_for_tips",
    "open_to_teach",
    "looking_to_discuss",
];

#[derive(Default)]
pub(super) struct Form {
    /// The list as my profile has it, and the draft (one entry per `KINDS`); None until my profile loaded.
    base: Option<Vec<WidgetData>>,
    draft: Vec<WidgetData>,
    /// My profile has widget types this editor cannot write: a save would drop them.
    foreign: bool,
    /// The section whose picker is open, and its search.
    picking: Option<usize>,
    query: String,
    /// A save was sent and its answer is still to come (the draft becomes the base on Ok).
    sent: bool,
}

/// "open_to_teach" -> "Open to teach".
fn tag_label(tag: &str) -> String {
    let t = tag.replace('_', " ");
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// One entry per section from the profile's list, and whether the profile has widgets of other types.
fn split(list: &[ProfileWidget]) -> (Vec<WidgetData>, bool) {
    let mut out: Vec<WidgetData> = KINDS.iter().map(|(k, ..)| WidgetData { kind: (*k).into(), games: Vec::new() }).collect();
    let mut foreign = false;
    for w in list {
        match KINDS.iter().position(|(k, ..)| *k == w.data.kind) {
            Some(i) => out[i].games = w.data.games.iter().filter(|g| !g.game_id.is_zero()).take(KINDS[i].2).cloned().collect(),
            None => foreign = true,
        }
    }
    (out, foreign)
}

/// Toggles a tag: the skill tags exclude each other.
fn toggle_tag(g: &mut WidgetGame, tag: &str) {
    if let Some(i) = g.tags.iter().position(|t| t == tag) {
        g.tags.remove(i);
        return;
    }
    if SKILL_TAGS.contains(&tag) {
        g.tags.retain(|t| !SKILL_TAGS.contains(&t.as_str()));
    }
    g.tags.push(tag.to_owned());
}

fn same(a: &[WidgetData], b: &[WidgetData]) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

/// Adds a game to a section unless it is full or already there.
fn add(draft: &mut [WidgetData], section: usize, id: Id) -> bool {
    let list = &mut draft[section].games;
    if list.len() >= KINDS[section].2 || list.iter().any(|g| g.game_id == id) {
        return false;
    }
    list.push(WidgetGame { game_id: id, ..Default::default() });
    true
}

/// Test hook `RUSTCORD_NAV_DEMO=game-widgets` (offline only, with `profile`): suggested games without a request.
pub(super) fn demo(cx: &mut UiCx<'_>) -> bool {
    if !crate::config::offline_mode() || !crate::ui::sidebar::nav_demo("game-widgets") {
        return false;
    }
    if cx.state.social.suggested_games.is_none() {
        let list = [(101, "Factorio"), (102, "Hollow Knight"), (103, "Celeste"), (104, "Stardew Valley")];
        for (id, name) in list {
            cx.state.social.games.insert(Id(id), Some(crate::model::Game { id: Id(id), name: name.into(), ..Default::default() }));
        }
        cx.state.social.suggested_games = Some(Ok(list.iter().map(|(i, _)| Id(*i)).collect()));
    }
    true
}

pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, f: &mut Form, me: Id) {
    let pal = Pal::new(cx.theme);
    demo(cx);
    hint(ui, cx.theme, "Show the games you play on your full profile. They stay hidden while your profile is private.");
    if f.base.is_none() {
        let Some(p) = profile_modal::loaded(cx, me, None) else {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
                ui.label(RichText::new("Loading your widgets…").size(pal.meta()).color(pal.muted));
            });
            return;
        };
        let (draft, foreign) = split(&p.widgets);
        (f.base, f.draft, f.foreign) = (Some(draft.clone()), draft, foreign);
    }
    // The answer to a save: the draft is what my profile has now.
    if f.sent && !cx.state.social.widgets_saving {
        f.sent = false;
        if matches!(cx.state.social.widgets_saved, Some(Ok(()))) {
            f.base = Some(f.draft.clone());
        }
    }
    let mut ids: Vec<Id> = f.draft.iter().flat_map(|w| w.games.iter().map(|g| g.game_id)).collect();
    if let Some(Ok(s)) = &cx.state.social.suggested_games {
        ids.extend(s.iter().copied());
    }
    let asked = cx.state.request_games(ids);
    if !asked.is_empty() {
        cx.cmd.send(Command::Social(SocialCommand::FetchGames { ids: asked }));
    }
    for (i, (kind, title, max, about)) in KINDS.iter().enumerate() {
        section(ui, cx.theme, title);
        hint(ui, cx.theme, about);
        ui.add_space(6.0);
        let mut remove = None;
        for (gi, g) in f.draft[i].games.iter_mut().enumerate() {
            if game_row(ui, cx, &pal, g, kind) {
                remove = Some(gi);
            }
        }
        if let Some(gi) = remove {
            f.draft[i].games.remove(gi);
        }
        if f.draft[i].games.is_empty() {
            hint(ui, cx.theme, "Nothing here yet.");
        }
        ui.add_space(4.0);
        let full = f.draft[i].games.len() >= *max;
        let label = if f.picking == Some(i) { "Close" } else { "Add a game" };
        let tip = if full { format!("You can show up to {max} here. Remove one first.") } else { format!("{} of {max}", f.draft[i].games.len()) };
        let resp = ui.add_enabled(!full || f.picking == Some(i), egui::Button::new(label).min_size(vec2(96.0, 32.0)));
        let resp = if full && f.picking != Some(i) { resp.on_disabled_hover_text(tip) } else { resp.on_hover_text(tip) };
        if resp.clicked() {
            if f.picking == Some(i) {
                f.picking = None;
            } else {
                f.picking = Some(i);
                f.query.clear();
                if !matches!(cx.state.social.suggested_games, Some(Ok(_))) {
                    cx.state.social.suggested_games = None;
                    cx.cmd.send(Command::Social(SocialCommand::FetchSuggestedGames));
                }
            }
        }
        if f.picking == Some(i) {
            picker(ui, cx, &pal, f, i);
        }
    }
    ui.add_space(20.0);
    ui.separator();
    ui.add_space(8.0);
    let dirty = f.base.as_ref().is_some_and(|b| !same(b, &f.draft));
    let saving = cx.state.social.widgets_saving;
    if f.foreign {
        hint(ui, cx.theme, "Your profile has widgets Rustcord cannot edit yet. Saving here would remove them, so edit them in Discord.");
    }
    ui.horizontal_wrapped(|ui| {
        let can = dirty && !saving && !f.foreign;
        if primary_button(ui, cx.theme, "Save changes", can).clicked() && can {
            cx.state.social.widgets_saving = true;
            cx.state.social.widgets_saved = None;
            f.sent = true;
            cx.cmd.send(Command::Social(SocialCommand::SaveWidgets { widgets: f.draft.clone() }));
        }
        if ui.add_enabled(dirty && !saving, egui::Button::new("Discard").min_size(vec2(72.0, 32.0))).on_hover_text("Back to what your profile has").clicked() {
            f.draft = f.base.clone().unwrap_or_default();
        }
    });
    if saving {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
            ui.label(RichText::new("Saving…").size(pal.meta()).color(pal.muted));
        });
    } else if let Some(Err(e)) = &cx.state.social.widgets_saved {
        ui.add(egui::Label::new(RichText::new(e).size(pal.meta()).color(pal.danger)).wrap().selectable(true));
    } else if matches!(cx.state.social.widgets_saved, Some(Ok(()))) && !dirty {
        hint(ui, cx.theme, "Saved");
    }
}

/// One game of a section: its name, the note and tags where Discord shows them, and an x.
/// Returns true when the x was clicked.
fn game_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, g: &mut WidgetGame, kind: &str) -> bool {
    let name = cx.state.social.games.get(&g.game_id).and_then(Option::as_ref).map(|x| x.name.clone()).filter(|n| !n.is_empty());
    let mut remove = false;
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 40.0).max(80.0);
        let galley = one_line(ui, name.unwrap_or_else(|| "…".into()), semibold(pal.body()), pal.text, w);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
        ui.painter().galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, pal.text);
        remove = vector_button(ui, pal, Icon::Close, "Remove", 28.0, false, pal.danger).clicked();
    });
    if kind == "favorite_games" {
        ui.label(RichText::new("Note").size(pal.meta()).color(pal.muted));
        let mut c = g.comment.clone().unwrap_or_default();
        if ui.add(TextEdit::singleline(&mut c).char_limit(COMMENT_MAX).hint_text("Say something about it").desired_width(f32::INFINITY)).changed() {
            g.comment = Some(c).filter(|c| !c.is_empty());
        }
    }
    if matches!(kind, "favorite_games" | "current_games") {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for tag in SKILL_TAGS.iter().chain(OTHER_TAGS.iter()) {
                let on = g.tags.iter().any(|t| t == tag);
                if ui.selectable_label(on, tag_label(tag)).clicked() {
                    toggle_tag(g, tag);
                }
            }
        });
    }
    ui.add_space(8.0);
    remove
}

/// The picker under a section: Discord's suggestions, filtered by the search.
fn picker(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, f: &mut Form, section: usize) {
    ui.add_space(6.0);
    ui.add(TextEdit::singleline(&mut f.query).hint_text("Search suggested games").desired_width(280.0));
    ui.add_space(4.0);
    match cx.state.social.suggested_games.clone() {
        None => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(pal.muted));
                ui.label(RichText::new("Loading suggestions…").size(pal.meta()).color(pal.muted));
            });
        }
        Some(Err(e)) => {
            ui.add(egui::Label::new(RichText::new(&e).size(pal.meta()).color(pal.danger)).wrap());
            if ui.button("Try again").clicked() {
                cx.state.social.suggested_games = None;
                cx.cmd.send(Command::Social(SocialCommand::FetchSuggestedGames));
            }
        }
        Some(Ok(ids)) => {
            let q = f.query.trim().to_lowercase();
            let name = |id: Id| cx.state.social.games.get(&id).and_then(Option::as_ref).map(|g| g.name.clone()).unwrap_or_default();
            let hits: Vec<(Id, String)> = ids.into_iter().map(|id| (id, name(id))).filter(|(_, n)| !n.is_empty() && n.to_lowercase().contains(&q)).take(40).collect();
            if hits.is_empty() {
                hint(ui, cx.theme, if q.is_empty() { "No suggestions yet. Games you play show up here." } else { "No suggested game matches." });
            }
            for (id, n) in hits {
                let have = f.draft[section].games.iter().any(|g| g.game_id == id);
                if ui.add_enabled(!have, egui::Button::new(if have { format!("{n} (added)") } else { n }).min_size(vec2(240.0, 28.0))).clicked() {
                    add(&mut f.draft, section, id);
                    if f.draft[section].games.len() >= KINDS[section].2 {
                        f.picking = None;
                    }
                }
            }
        }
    }
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(kind: &str, ids: &[u64]) -> ProfileWidget {
        ProfileWidget { data: WidgetData { kind: kind.into(), games: ids.iter().map(|&i| WidgetGame { game_id: Id(i), ..Default::default() }).collect() } }
    }

    #[test]
    fn the_profile_list_is_split_into_the_four_sections() {
        let (d, foreign) = split(&[w("played_games", &[1, 2]), w("favorite_games", &[3, 4])]);
        assert_eq!(d.iter().map(|x| x.kind.as_str()).collect::<Vec<_>>(), ["favorite_games", "current_games", "want_to_play_games", "played_games"]);
        assert_eq!((d[0].games.len(), d[3].games.len()), (1, 2), "the favorite is cut to one");
        assert!(!foreign);
        assert!(split(&[w("application", &[])]).1, "a widget this editor cannot write is noticed");
    }

    #[test]
    fn a_section_takes_each_game_once_up_to_its_limit() {
        let (mut d, _) = split(&[]);
        assert!(add(&mut d, 0, Id(1)));
        assert!(!add(&mut d, 0, Id(2)), "one favorite");
        assert!(add(&mut d, 1, Id(1)) && !add(&mut d, 1, Id(1)), "no duplicate");
        for i in 10..20 {
            add(&mut d, 1, Id(i));
        }
        assert_eq!(d[1].games.len(), 5);
    }

    #[test]
    fn only_one_skill_tag_at_a_time() {
        let mut g = WidgetGame::default();
        toggle_tag(&mut g, "casual");
        toggle_tag(&mut g, "obsessed");
        toggle_tag(&mut g, "expert");
        assert_eq!(g.tags, ["obsessed", "expert"]);
        toggle_tag(&mut g, "obsessed");
        assert_eq!(g.tags, ["expert"]);
        assert_eq!(tag_label("open_to_teach"), "Open to teach");
    }

    #[test]
    fn a_changed_draft_differs_from_the_base() {
        let (a, _) = split(&[w("played_games", &[1])]);
        let mut b = a.clone();
        assert!(same(&a, &b));
        b[3].games[0].comment = Some("x".into());
        assert!(!same(&a, &b));
    }
}
