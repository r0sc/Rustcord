//! The popout of a custom emoji in a message: a click shows the emoji large, its name, and the
//! server it belongs to. A server I am in is named from my own cache ("Go to server"); another
//! one needs the source lookup (`GET /emojis/{id}/source`, undocumented: the answer is parsed
//! tolerantly by `parse_source` and kept in `SOURCES`) and then offers Join through the server
//! card's button (`guild_card::action`). Nothing is asked for here by itself.

use crate::api::cdn;
use crate::backend::{ChatCommand, Command};
use crate::model::Id;
use crate::state::chat::EmojiLookup;
use crate::ui::guild_card;
use crate::ui::messages::{Btn, Pal, button};
use crate::ui::{UiCx, icons, semibold};
use egui::{Frame, Label, Margin, RichText, Sense, Vec2, vec2};
use std::collections::HashMap;
use std::sync::Mutex;

/// Where an emoji comes from, as far as an answer said.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    pub guild: Id,
    pub name: String,
    pub icon: Option<String>,
}

/// Offline demo only (`demo_emoji_card`): canned answers. Real ones live in
/// `AppState::chat.emoji_sources`.
static SOURCES: Mutex<Option<HashMap<u64, Source>>> = Mutex::new(None);

/// Stores what a source lookup answered for emoji `id` (see `parse_source`).
pub(super) fn remember(id: Id, source: Source) {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id.0, source);
}

fn known(id: Id) -> Option<Source> {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&id.0).cloned()
}

fn id_of(v: &serde_json::Value) -> Option<Id> {
    match v {
        serde_json::Value::String(s) => s.parse().ok().map(Id),
        serde_json::Value::Number(n) => n.as_u64().map(Id),
        _ => None,
    }
}

/// The server in a source answer: `{"guild": {"id", "name", "icon"}}`, or the same fields at
/// the top (`guild_id` / `id`, `name`, `icon`). None without an id and a name.
pub(super) fn parse_source(v: &serde_json::Value) -> Option<Source> {
    let g = v.get("guild").filter(|g| g.is_object()).unwrap_or(v);
    let guild = g.get("id").or_else(|| g.get("guild_id")).or_else(|| v.get("guild_id")).and_then(id_of)?;
    let name = g.get("name")?.as_str().filter(|n| !n.is_empty())?.to_owned();
    Some(Source { guild, name, icon: g.get("icon").and_then(|i| i.as_str()).map(str::to_owned) })
}

/// What the popout says about the server, from my servers first.
#[derive(Debug, PartialEq)]
enum Home {
    /// One of my servers: id, name, icon hash.
    Mine(Id, String, Option<String>),
    /// Another server a lookup named.
    Other(Source),
    Unknown,
}

fn home(guilds: &[crate::model::Guild], id: Id, lookup: Option<Source>) -> Home {
    if let Some(g) = guilds.iter().find(|g| g.emojis.iter().any(|e| e.id == id)) {
        return Home::Mine(g.id, g.name.clone(), g.icon.clone());
    }
    match lookup {
        // A lookup that names a server I am in is mine too.
        Some(s) => match guilds.iter().find(|g| g.id == s.guild) {
            Some(g) => Home::Mine(g.id, g.name.clone(), g.icon.clone()),
            None => Home::Other(s),
        },
        None => Home::Unknown,
    }
}

/// The popup of the emoji `r` was drawn as; a click on it toggles.
pub(super) fn popup(r: &egui::Response, cx: &mut UiCx<'_>, name: &str, id: Id, animated: bool) {
    let pal = Pal::new(cx.theme);
    egui::Popup::from_toggle_button_response(r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(guild_card::WIDTH);
        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(guild_card::WIDTH - 32.0);
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            body(ui, cx, &pal, name, id, animated);
        });
    });
}

fn body(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, name: &str, id: Id, animated: bool) {
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
        // The animated form plays while the popout is open.
        let tex = cx.images.get(ui.ctx(), &cdn::emoji_url(id, animated, 96), 96, animated);
        if let Some(t) = tex {
            egui::Image::from_texture(t).fit_to_exact_size(rect.size()).paint_at(ui, rect);
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add(Label::new(RichText::new(format!(":{name}:")).font(semibold(pal.heading())).color(pal.text)).truncate());
            ui.add(Label::new(RichText::new(if animated { "Animated custom emoji" } else { "Custom emoji" }).size(pal.meta()).color(pal.muted)).selectable(false));
        });
    });
    ui.separator();
    // An emoji of a server I am not in: ask where it is from, once (the popout was opened).
    let mine = cx.state.guilds.iter().any(|g| g.emojis.iter().any(|e| e.id == id));
    if !mine && cx.state.want_emoji_source(id) {
        cx.cmd.send(Command::Chat(ChatCommand::EmojiSource { id }));
    }
    let asked = matches!(cx.state.chat.emoji_sources.get(&id), Some(EmojiLookup::Asked));
    let answered = match cx.state.chat.emoji_sources.get(&id) {
        Some(EmojiLookup::Answered(v)) => parse_source(v),
        _ => None,
    };
    match home(&cx.state.guilds, id, answered.or_else(|| known(id))) {
        Home::Mine(g, server, icon) => {
            server_row(ui, cx, pal, g, &server, icon.as_deref());
            ui.add(Label::new(RichText::new("You are in this server.").size(pal.meta()).color(pal.muted)).selectable(false));
            if button(ui, pal, Btn::Secondary, "Go to server", true).clicked() {
                cx.state.select_guild(Some(g));
                cx.view.settings_open = false;
                ui.close();
            }
        }
        Home::Other(s) => {
            server_row(ui, cx, pal, s.guild, &s.name, s.icon.as_deref());
            guild_card::fetch(cx, s.guild);
            let profile = cx.state.guild_profile(s.guild).cloned();
            guild_card::action(ui, cx, pal, s.guild, false, profile.as_ref());
            // `action` draws nothing without a public profile: say why.
            let note = match cx.state.guild_profile_entry(s.guild) {
                _ if profile.is_some() => None,
                Some(e) if !e.loading && e.result.is_some() => Some("This server only takes new members by invite."),
                _ => Some("Looking up this server…"),
            };
            if let Some(note) = note {
                ui.add(Label::new(RichText::new(note).size(pal.meta()).color(pal.muted)).wrap());
            }
        }
        Home::Unknown => {
            let note = if asked { "Looking up this emoji's server…" } else { "This emoji is from a server you are not in." };
            ui.add(Label::new(RichText::new(note).size(pal.meta()).color(pal.muted)).wrap());
        }
    }
}

fn server_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, g: Id, name: &str, icon: Option<&str>) {
    ui.add(Label::new(RichText::new("From").size(pal.badge()).family(crate::theme::bold_family()).color(pal.muted)).selectable(false));
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
        let tex = icon.and_then(|h| cdn::guild_icon_hash_url(g, h, 64, false)).and_then(|u| cx.images.get(ui.ctx(), &u, 64, false));
        match tex {
            Some(t) => egui::Image::from_texture(t).corner_radius(10).paint_at(ui, rect),
            None => crate::ui::images::paint_initial(ui.painter(), rect, 10.0, g.0, name, pal.dark),
        }
        if let Some((mark, tip)) = cx.state.guild(g).and_then(|x| icons::guild_mark(&x.features, 0)) {
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icons::paint(ui.painter(), mark, r, pal.text, pal.surface);
            resp.on_hover_text(tip);
        }
        ui.add(Label::new(RichText::new(name).font(semibold(pal.heading())).color(pal.text)).truncate());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CustomEmoji, Guild};

    fn guild(id: u64, emoji: u64) -> Guild {
        Guild { id: Id(id), name: format!("g{id}"), emojis: vec![CustomEmoji { id: Id(emoji), name: "e".into(), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn an_emoji_of_my_servers_is_found_in_the_cache() {
        let gs = [guild(1, 10), guild(2, 20)];
        assert_eq!(home(&gs, Id(20), None), Home::Mine(Id(2), "g2".into(), None));
        assert_eq!(home(&gs, Id(30), None), Home::Unknown);
    }

    #[test]
    fn a_lookup_names_another_server_unless_i_am_in_it() {
        let gs = [guild(1, 10)];
        let other = Source { guild: Id(9), name: "Elsewhere".into(), icon: None };
        assert_eq!(home(&gs, Id(30), Some(other.clone())), Home::Other(other));
        let mine = Source { guild: Id(1), ..Source { guild: Id(1), name: "x".into(), icon: None } };
        assert!(matches!(home(&gs, Id(30), Some(mine)), Home::Mine(Id(1), ..)), "a server I am in wins");
    }

    #[test]
    fn an_emoji_is_looked_up_once_per_session_and_the_cache_is_bounded() {
        use crate::state::AppState;
        let mut s = AppState::default();
        assert!(s.want_emoji_source(Id(5)) && !s.want_emoji_source(Id(5)), "the second open asks nothing");
        s.chat.emoji_sources.insert(Id(5), EmojiLookup::Failed);
        assert!(!s.want_emoji_source(Id(5)), "a failure is not retried either");
        for i in 0..200 {
            s.want_emoji_source(Id(100 + i));
            s.chat.emoji_sources.insert(Id(100 + i), EmojiLookup::Failed);
        }
        assert!(s.chat.emoji_sources.len() <= 65);
    }

    #[test]
    fn source_answers_parse_in_both_shapes() {
        let nested = serde_json::json!({"type": "GUILD", "guild": {"id": "42", "name": "Crabs", "icon": "abc"}});
        assert_eq!(parse_source(&nested), Some(Source { guild: Id(42), name: "Crabs".into(), icon: Some("abc".into()) }));
        let flat = serde_json::json!({"guild_id": 7, "name": "Flat"});
        assert_eq!(parse_source(&flat), Some(Source { guild: Id(7), name: "Flat".into(), icon: None }));
        assert_eq!(parse_source(&serde_json::json!({"guild": {"id": "1"}})), None, "no name");
        assert_eq!(parse_source(&serde_json::json!({"type": "APPLICATION"})), None);
    }
}
