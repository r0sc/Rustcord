//! Edit Channel > Overview of forum and media channels: the tag list, "Require a tag", the default
//! reaction, the default sort order and (forums) the default layout. Drafts live in the page's
//! `ChannelPatch`, saved by the same bar as the rest of the page.

use super::*;
use crate::model::{Channel, CustomEmoji, DefaultReaction, ForumTag};

/// Channel flags a forum / media edit touches; the others are kept as saved.
const REQUIRE_TAG: u64 = 1 << 4;
const HIDE_MEDIA_DOWNLOAD: u64 = 1 << 15;
const MAX_TAGS: usize = 20;
const SORT: [(u32, &str); 2] = [(0, "Latest activity"), (1, "Date posted")];
const LAYOUT: [(u32, &str); 3] = [(0, "Not set"), (1, "List view"), (2, "Gallery view")];

/// What a unicode or server emoji shows as in a field: the emoji, or `:name:`.
fn emoji_text(id: Option<Id>, name: Option<&str>, emojis: &[CustomEmoji]) -> String {
    match (id, name) {
        (Some(id), n) => emojis.iter().find(|e| e.id == id).map(|e| e.name.as_str()).or(n).map_or_else(|| ":?:".to_owned(), |n| format!(":{n}:")),
        (None, Some(n)) => n.to_owned(),
        (None, None) => String::new(),
    }
}

/// What typed text means: `Some((emoji_id, emoji_name))` (both None = no emoji), or None while
/// it is still being typed (an unfinished or unknown `:name:`, or letters that are no emoji).
fn parse_emoji(text: &str, emojis: &[CustomEmoji]) -> Option<(Option<Id>, Option<String>)> {
    let t = text.trim();
    if t.is_empty() {
        return Some((None, None));
    }
    if let Some(name) = t.strip_prefix(':').and_then(|r| r.strip_suffix(':')).filter(|n| !n.is_empty()) {
        return emojis.iter().find(|e| e.name == name).map(|e| (Some(e.id), None));
    }
    (t.chars().count() <= 16 && !t.chars().any(|c| c.is_ascii_alphanumeric() || c == ':')).then(|| (None, Some(t.to_owned())))
}

/// The flags after the two switches: bits other than these two stay as saved.
fn flags_with(saved: u64, require_tag: bool, hide_download: bool) -> u64 {
    let mut f = saved & !(REQUIRE_TAG | HIDE_MEDIA_DOWNLOAD);
    if require_tag {
        f |= REQUIRE_TAG;
    }
    if hide_download {
        f |= HIDE_MEDIA_DOWNLOAD;
    }
    f
}

/// A tag id no tag in the list has: above every draft id in it.
fn next_draft_id(tags: &[ForumTag]) -> Id {
    Id(tags.iter().filter(|t| t.is_draft()).map(|t| t.id.0 + 1).max().unwrap_or(ForumTag::DRAFT_BASE))
}

/// A text field that keeps what is being typed across frames (a `:name:` is unfinished until its
/// second colon); Some(text) when it changed.
fn emoji_field(ui: &mut egui::Ui, key: egui::Id, shown: String, hint_text: &str, enabled: bool) -> Option<String> {
    let mut text: String = ui.data(|d| d.get_temp(key)).unwrap_or(shown);
    let r = ui.add_enabled(enabled, TextEdit::singleline(&mut text).hint_text(hint_text).desired_width(72.0).char_limit(32));
    let (changed, focused) = (r.changed(), r.has_focus());
    ui.data_mut(|d| {
        if focused {
            d.insert_temp(key, text.clone());
        } else {
            d.remove_temp::<String>(key);
        }
    });
    changed.then_some(text)
}

pub(super) fn rows(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, ch: &Channel, emojis: &[CustomEmoji], s: &mut ServerSettingsUi, can: bool) {
    let media = ch.kind == ct::GUILD_MEDIA;
    section(ui, theme, "Tags");
    hint(ui, theme, "Members add up to five to a post. Moderator-only tags can only be added by people who manage threads.");
    ui.add_space(4.0);
    let mut tags = s.channel.available_tags.clone().unwrap_or_else(|| ch.available_tags.clone());
    let (mut changed, mut remove) = (false, None);
    for (i, t) in tags.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let key = egui::Id::unique(("rc_tag_emoji", ch.id.0, t.id.0));
            if let Some(text) = emoji_field(ui, key, emoji_text(t.emoji_id, t.emoji_name.as_deref(), emojis), "Emoji", can)
                && let Some((id, name)) = parse_emoji(&text, emojis)
            {
                (t.emoji_id, t.emoji_name) = (id, name);
                changed = true;
            }
            let w = (ui.available_width() - 190.0).clamp(100.0, 260.0);
            changed |= ui.add_enabled(can, TextEdit::singleline(&mut t.name).hint_text("Tag name").char_limit(20).desired_width(w)).changed();
            let mut only_mods = t.moderated;
            crate::ui::server_menu::check_row(ui, pal, "Moderators only", &mut only_mods, can);
            if only_mods != t.moderated {
                (t.moderated, changed) = (only_mods, true);
            }
            if vector_button(ui, pal, Icon::Trash, "Delete tag", 24.0, false, pal.danger).clicked() && can {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        tags.remove(i);
        changed = true;
    }
    if tags.len() < MAX_TAGS && button(ui, pal, Btn::Secondary, "Add a tag", can).clicked() {
        let id = next_draft_id(&tags);
        tags.push(ForumTag { id, ..Default::default() });
        changed = true;
    }
    if tags.len() >= MAX_TAGS {
        hint(ui, theme, "A forum can have 20 tags.");
    }
    if changed {
        set(&mut s.channel.available_tags, ch.available_tags.clone(), tags);
    }
    ui.add_space(12.0);
    hairline(ui, pal);
    let flags = s.channel.flags.unwrap_or(ch.flags);
    let (require, hide) = (flags & REQUIRE_TAG != 0, flags & HIDE_MEDIA_DOWNLOAD != 0);
    if let Some(v) = switch_row(ui, pal, "Require a tag", "New posts need at least one tag.", require, can) {
        set(&mut s.channel.flags, ch.flags, flags_with(ch.flags, v, hide));
    }
    let flags = s.channel.flags.unwrap_or(ch.flags);
    if media && let Some(v) = switch_row(ui, pal, "Hide media download options", "Members can't download media from the gallery's cards.", hide, can) {
        set(&mut s.channel.flags, ch.flags, flags_with(ch.flags, flags & REQUIRE_TAG != 0, v));
    }
    field_label(ui, theme, "Default reaction emoji");
    let has = |r: &DefaultReaction| r.emoji_id.is_some() || r.emoji_name.is_some();
    let saved = ch.default_reaction_emoji.clone().filter(has);
    let now = s.channel.default_reaction_emoji.clone().unwrap_or_else(|| saved.clone());
    let shown = now.as_ref().map(|r| emoji_text(r.emoji_id, r.emoji_name.as_deref(), emojis)).unwrap_or_default();
    let key = egui::Id::unique(("rc_default_reaction", ch.id.0));
    if let Some(text) = emoji_field(ui, key, shown, "Emoji", can)
        && let Some((emoji_id, emoji_name)) = parse_emoji(&text, emojis)
    {
        let v = (emoji_id.is_some() || emoji_name.is_some()).then_some(DefaultReaction { emoji_id, emoji_name });
        set(&mut s.channel.default_reaction_emoji, saved, v);
    }
    hint(ui, theme, "The reaction suggested under new posts. Type an emoji or :name: of a server emoji.");
    field_label(ui, theme, "Default sort order");
    let saved = u32::from(ch.default_sort_order.unwrap_or(0));
    let mut v = s.channel.default_sort_order.map_or(saved, u32::from);
    if ui.add_enabled_ui(can, |ui| choice(ui, "rc_forum_sort", &mut v, &SORT)).inner {
        let mut d = s.channel.default_sort_order.map(u32::from);
        set(&mut d, saved, v);
        s.channel.default_sort_order = d.map(|d| d as u8);
    }
    if !media {
        field_label(ui, theme, "Default layout");
        let saved = u32::from(ch.default_forum_layout.unwrap_or(0));
        let mut v = s.channel.default_forum_layout.map_or(saved, u32::from);
        if ui.add_enabled_ui(can, |ui| choice(ui, "rc_forum_layout", &mut v, &LAYOUT)).inner {
            let mut d = s.channel.default_forum_layout.map(u32::from);
            set(&mut d, saved, v);
            s.channel.default_forum_layout = d.map(|d| d as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emojis() -> Vec<CustomEmoji> {
        vec![CustomEmoji { id: Id(5), name: "party".into(), ..Default::default() }]
    }

    #[test]
    fn typed_emoji_are_unicode_or_a_known_server_emoji() {
        let e = emojis();
        assert_eq!(parse_emoji("", &e), Some((None, None)));
        assert_eq!(parse_emoji(" 🐛 ", &e), Some((None, Some("🐛".into()))));
        assert_eq!(parse_emoji(":party:", &e), Some((Some(Id(5)), None)));
        assert_eq!(parse_emoji(":par", &e), None, "unfinished");
        assert_eq!(parse_emoji(":nope:", &e), None, "no such server emoji");
        assert_eq!(parse_emoji("bug", &e), None, "letters are no emoji");
    }

    #[test]
    fn emoji_show_as_typed() {
        let e = emojis();
        assert_eq!(emoji_text(Some(Id(5)), Some("party"), &e), ":party:");
        assert_eq!(emoji_text(Some(Id(6)), Some("gone"), &e), ":gone:", "another server's, by its name");
        assert_eq!(emoji_text(None, Some("🐛"), &e), "🐛");
        assert_eq!(emoji_text(None, None, &e), "");
    }

    #[test]
    fn the_switches_keep_the_other_flag_bits() {
        let saved = 1 << 1 | REQUIRE_TAG;
        assert_eq!(flags_with(saved, false, false), 1 << 1);
        assert_eq!(flags_with(saved, true, true), saved | HIDE_MEDIA_DOWNLOAD);
        assert_eq!(flags_with(0, true, false), REQUIRE_TAG);
    }

    #[test]
    fn new_tags_get_draft_ids_that_do_not_repeat() {
        let t = |id: u64| ForumTag { id: Id(id), ..Default::default() };
        assert_eq!(next_draft_id(&[t(7)]), Id(ForumTag::DRAFT_BASE));
        let first = next_draft_id(&[t(7)]);
        assert_eq!(next_draft_id(&[t(7), t(first.0)]), Id(ForumTag::DRAFT_BASE + 1));
        assert!(t(first.0).is_draft() && !t(7).is_draft());
    }
}
