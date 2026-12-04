//! Spaces: named groups of servers (Gaming, Work, Friends). The server bar shows only the active
//! one's servers. Local only (`Settings::spaces`, `active_space`): nothing is sent to Discord.
//! The pure rules live here; the rail tile, menus and modals are `ui/sidebar/spaces.rs` and `ui/spaces.rs`.

use crate::model::Id;
use crate::state::account::ServerBarItem;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Longest a space's name may be.
pub const NAME_MAX: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Space {
    pub id: u64,
    pub name: String,
    pub guilds: Vec<Id>,
    /// While it is active, plain messages of servers outside it make no notification or sound
    /// and don't count in the taskbar badge (`quiet`).
    pub quiet_others: bool,
}

/// The id of a new space: the largest id plus one.
pub fn next_id(spaces: &[Space]) -> u64 {
    spaces.iter().map(|s| s.id).max().map_or(1, |m| m + 1)
}

/// "Space 1", "Space 2", ...: the first name no space has.
pub fn default_name(spaces: &[Space]) -> String {
    (1..).map(|n| format!("Space {n}")).find(|n| !spaces.iter().any(|s| &s.name == n)).unwrap_or_default()
}

/// The space `id` names, if there is one (a deleted space reads as "all servers").
pub fn active(spaces: &[Space], id: Option<u64>) -> Option<&Space> {
    id.and_then(|id| spaces.iter().find(|s| s.id == id))
}

/// The space's servers on the bar: servers outside it are dropped, and so are the folders left
/// empty; a folder keeps only the servers that are in it. The saved order is untouched.
pub fn filter_bar(items: Vec<ServerBarItem>, space: &Space) -> Vec<ServerBarItem> {
    items
        .into_iter()
        .filter_map(|item| match item {
            ServerBarItem::Guild(g) => space.guilds.contains(&g).then_some(item),
            ServerBarItem::Folder(mut f) => {
                f.guild_ids.retain(|g| space.guilds.contains(g));
                (!f.guild_ids.is_empty()).then_some(ServerBarItem::Folder(f))
            }
        })
        .collect()
}

/// Mentions in the servers outside the space (what its tile's badge shows, so none is missed).
pub fn outside_mentions(badges: &HashMap<Id, (bool, u32)>, space: &Space) -> u32 {
    badges.iter().filter(|(g, _)| !space.guilds.contains(g)).map(|(_, (_, mentions))| mentions).sum()
}

/// Whether `guilds` are all in the space: a menu's check.
pub fn holds_all(space: &Space, guilds: &[Id]) -> bool {
    !guilds.is_empty() && guilds.iter().all(|g| space.guilds.contains(g))
}

/// A menu click: takes `guilds` out of the space when it holds them all, else puts the missing ones in.
pub fn toggle(space: &mut Space, guilds: &[Id]) {
    if holds_all(space, guilds) {
        space.guilds.retain(|g| !guilds.contains(g));
    } else {
        let missing: Vec<Id> = guilds.iter().copied().filter(|g| !space.guilds.contains(g)).collect();
        space.guilds.extend(missing);
    }
}

/// The servers a quiet space keeps loud (`AppState::quiet_scope`); None while no quiet space is active.
pub fn quiet_scope(spaces: &[Space], active_id: Option<u64>) -> Option<Vec<Id>> {
    active(spaces, active_id).filter(|s| s.quiet_others).map(|s| s.guilds.clone())
}

/// The quiet rule, for the desktop notification, its sound and the badge: a plain message of a
/// server outside the quiet space (`scope`) is silent. Mentions, keyword alerts and DMs (no
/// guild) are not.
pub fn quiet(scope: Option<&[Id]>, guild: Option<Id>, mentioned: bool) -> bool {
    !mentioned && guild.zip(scope).is_some_and(|(g, scope)| !scope.contains(&g))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GuildFolder;

    fn space(id: u64, name: &str, guilds: &[u64]) -> Space {
        Space { id, name: name.into(), guilds: guilds.iter().map(|g| Id(*g)).collect(), quiet_others: false }
    }

    #[test]
    fn new_spaces_take_the_next_id_and_the_first_free_name() {
        assert_eq!((next_id(&[]), default_name(&[])), (1, "Space 1".to_owned()));
        let list = [space(4, "Space 1", &[]), space(2, "Work", &[])];
        assert_eq!((next_id(&list), default_name(&list)), (5, "Space 2".to_owned()));
    }

    #[test]
    fn a_deleted_space_reads_as_all_servers() {
        let list = [space(1, "Games", &[])];
        assert_eq!(active(&list, Some(1)).map(|s| s.name.as_str()), Some("Games"));
        assert!(active(&list, Some(9)).is_none() && active(&list, None).is_none());
    }

    #[test]
    fn the_bar_keeps_the_spaces_servers_and_the_folders_that_hold_any() {
        let folder = |id, guilds: &[u64]| ServerBarItem::Folder(GuildFolder { id: Some(id), guild_ids: guilds.iter().map(|g| Id(*g)).collect(), ..Default::default() });
        let bar = vec![ServerBarItem::Guild(Id(1)), folder(7, &[2, 3]), folder(8, &[4]), ServerBarItem::Guild(Id(5))];
        let got = filter_bar(bar.clone(), &space(1, "x", &[3, 5]));
        assert_eq!(got, vec![folder(7, &[3]), ServerBarItem::Guild(Id(5))], "a folder holds only the space's servers, an empty one is gone");
        assert_eq!(filter_bar(bar, &space(1, "x", &[])), vec![]);
    }

    #[test]
    fn mentions_outside_the_space_add_up() {
        let badges = HashMap::from([(Id(1), (true, 2)), (Id(2), (true, 3)), (Id(3), (false, 0))]);
        assert_eq!(outside_mentions(&badges, &space(1, "x", &[1])), 3);
    }

    #[test]
    fn a_click_adds_or_removes_the_servers() {
        let mut s = space(1, "x", &[1]);
        toggle(&mut s, &[Id(1), Id(2)]);
        assert_eq!(s.guilds, [Id(1), Id(2)], "a partly held folder is filled up");
        toggle(&mut s, &[Id(1), Id(2)]);
        assert!(s.guilds.is_empty(), "a held one goes");
        toggle(&mut s, &[]);
        assert!(s.guilds.is_empty());
    }

    #[test]
    fn only_a_quiet_space_silences_plain_messages_of_others() {
        let mut games = space(1, "Games", &[10]);
        assert_eq!(quiet_scope(&[games.clone()], Some(1)), None, "quiet others is off");
        games.quiet_others = true;
        assert_eq!(quiet_scope(&[games.clone()], None), None, "no space active");
        let scope = quiet_scope(&[games], Some(1));
        let quiet = |guild, mentioned| quiet(scope.as_deref(), guild, mentioned);
        assert!(quiet(Some(Id(20)), false), "a plain message outside the space");
        assert!(!quiet(Some(Id(20)), true), "a mention outside it still notifies");
        assert!(!quiet(Some(Id(10)), false), "a message inside it");
        assert!(!quiet(None, false), "a DM");
        assert!(!super::quiet(None, Some(Id(20)), false), "no quiet space");
    }

    #[test]
    fn spaces_round_trip_and_old_settings_load() {
        let s = Space { quiet_others: true, ..space(3, "Work", &[7, 8]) };
        let text = toml::to_string_pretty(&crate::config::Settings { spaces: vec![s.clone()], active_space: Some(3), ..Default::default() }).unwrap();
        let back: crate::config::Settings = toml::from_str(&text).unwrap();
        assert_eq!((back.spaces, back.active_space), (vec![s], Some(3)));
        let old: crate::config::Settings = toml::from_str("zoom = 1.0\n").unwrap();
        assert!(old.spaces.is_empty() && old.active_space.is_none());
    }
}
