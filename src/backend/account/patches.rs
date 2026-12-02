//! Patch structs of the guild, channel, role and notification commands.

use super::*;

/// Fields of `AccountCommand::UpdateGuild`; None = unchanged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GuildPatch {
    /// 2-100 chars.
    pub name: Option<String>,
    /// `Some(None)` removes the icon.
    pub icon: Option<Option<PathBuf>>,
    /// ≤ 300 chars (community guilds).
    pub description: Option<Option<String>>,
    pub system_channel_id: Option<Option<Id>>,
    pub afk_channel_id: Option<Option<Id>>,
    /// Seconds: 60, 300, 900, 1800, 3600.
    pub afk_timeout: Option<u32>,
    /// 0 all messages, 1 only mentions.
    pub default_message_notifications: Option<u8>,
    /// 0-4.
    pub verification_level: Option<u8>,
    /// 0-2.
    pub explicit_content_filter: Option<u8>,
    /// The whole `system_channel_flags` field (each set bit SUPPRESSES one system message).
    pub system_channel_flags: Option<u64>,
    pub premium_progress_bar_enabled: Option<bool>,
    /// The server banner (boost level 2); `Some(None)` removes it.
    pub banner: Option<Option<PathBuf>>,
    /// The invite background (boost level 1); `Some(None)` removes it.
    pub splash: Option<Option<PathBuf>>,
}

/// Fields of `AccountCommand::UpdateChannel`; None = unchanged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChannelPatch {
    pub name: Option<String>,
    /// ≤ 1024 chars (forums 4096); `""` clears.
    pub topic: Option<String>,
    pub nsfw: Option<bool>,
    /// Slowmode seconds 0..=21600.
    pub slowmode: Option<u32>,
    /// `Some(None)` = out of its category.
    pub parent_id: Option<Option<Id>>,
    pub position: Option<i32>,
    /// Minutes new threads hide after (60, 1440, 4320, 10080); text, announcement, forum, media.
    pub default_auto_archive_duration: Option<u32>,
    /// Slowmode seconds new threads start with, 0..=21600.
    pub default_thread_slowmode: Option<u32>,
    /// 0 text / 5 announcement: the announcement switch (servers with the NEWS feature).
    pub kind: Option<u8>,
    // ----- voice and stage channels
    /// Bits per second, 8000 up to the boost tier's cap (voice only).
    pub bitrate: Option<u32>,
    /// 0 = no limit, up to 99 (voice only).
    pub user_limit: Option<u32>,
    /// 1 auto, 2 full 720p (voice only).
    pub video_quality_mode: Option<u8>,
    /// `Some(None)` = automatic region.
    pub rtc_region: Option<Option<String>>,
    // ----- threads and forum posts (the same PATCH on the thread's id)
    /// A locked thread can only be unarchived by moderators.
    pub locked: Option<bool>,
    /// Private threads: whether members may add people.
    pub invitable: Option<bool>,
    /// Minutes the thread hides after (60, 1440, 4320, 10080).
    pub auto_archive_duration: Option<u32>,
    /// A forum post's tags (≤ 5, from the forum's `available_tags`).
    pub applied_tags: Option<Vec<Id>>,
    // ----- forum and media channels
    /// The whole tag list (≤ 20): kept tags carry their id, new ones a draft id
    /// (`ForumTag::is_draft`) that is not sent.
    pub available_tags: Option<Vec<crate::model::ForumTag>>,
    /// The whole flags field (REQUIRE_TAG 1<<4, HIDE_MEDIA_DOWNLOAD_OPTIONS 1<<15): saved bits kept.
    pub flags: Option<u64>,
    /// `Some(None)` clears the emoji new posts get as a reaction suggestion.
    pub default_reaction_emoji: Option<Option<crate::model::DefaultReaction>>,
    /// 0 latest activity, 1 creation time.
    pub default_sort_order: Option<u8>,
    /// 0 not set, 1 list, 2 gallery (forums only).
    pub default_forum_layout: Option<u8>,
}

/// One entry of `AccountCommand::ReorderChannels`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelPosition {
    pub id: Id,
    pub position: i32,
    /// None = not sent, `Some(None)` = top level.
    pub parent_id: Option<Option<Id>>,
    /// "Sync permissions" with the new category.
    pub lock_permissions: bool,
}

/// Fields of a role create/update; None = unchanged / server default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RolePatch {
    pub name: Option<String>,
    pub permissions: Option<u64>,
    /// 0xRRGGBB, 0 = none (sent as `colors.primary_color`).
    pub color: Option<u32>,
    /// Second and third colour of a gradient or holographic role (`None` entries = solid).
    /// A colour change sends the whole `colors` object, so save through `keep_saved_colors`.
    pub extra_colors: Option<[Option<u32>; 2]>,
    pub hoist: Option<bool>,
    pub mentionable: Option<bool>,
    /// Role icon image file (`Some(None)` removes it; needs the `ROLE_ICONS` feature).
    pub icon: Option<Option<PathBuf>>,
    /// Role icon as a unicode emoji (`Some(None)` removes it). Discord keeps one of icon and
    /// emoji, so the UI sets the other to `Some(None)`.
    pub unicode_emoji: Option<Option<String>>,
}

impl RolePatch {
    /// Fills the colours the edit leaves alone from the saved role: Discord replaces the whole
    /// `colors` object, so saving a new primary colour alone would wipe a gradient set elsewhere.
    pub fn keep_saved_colors(mut self, saved: &crate::model::Role) -> Self {
        if self.color.is_some() || self.extra_colors.is_some() {
            self.color.get_or_insert(saved.color);
            self.extra_colors.get_or_insert(saved.extra_colors());
        }
        self
    }
}

/// Notification-settings change (§3.10); None = unchanged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotificationPatch {
    /// Some(true) mutes (for `mute_secs`), Some(false) unmutes.
    pub muted: Option<bool>,
    /// With `muted: Some(true)`: 900, 3600, 10800, 28800, 86400 …; None = until unmuted.
    pub mute_secs: Option<u32>,
    /// 0 all, 1 only mentions, 2 nothing; 3 = inherit (channel overrides only).
    pub level: Option<u8>,
    pub suppress_everyone: Option<bool>,
    pub suppress_roles: Option<bool>,
    /// "Suppress highlights" (sent as `notify_highlights` 1, off as 0).
    pub suppress_highlights: Option<bool>,
    /// "Mute new events" (`mute_scheduled_events`).
    pub mute_new_events: Option<bool>,
    pub mobile_push: Option<bool>,
    /// "Hide muted channels" (the server's own settings, not a channel's).
    pub hide_muted: Option<bool>,
    /// Categories folded shut or open again, all in the one request of one click
    /// (`channel_overrides.<id>.collapsed`; a server's own settings, not a channel's).
    pub collapsed: Vec<(Id, bool)>,
}

/// Fields of `AccountCommand::SetServerProfile`; None = unchanged. Nitro only (every field).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServerProfilePatch {
    /// `Some(None)` goes back to the account avatar.
    pub avatar: Option<Option<PathBuf>>,
    /// `Some(None)` removes the server banner.
    pub banner: Option<Option<PathBuf>>,
    /// ≤ 190 chars in a server (as the account's About me); blank clears.
    pub bio: Option<String>,
    /// ≤ 40 chars; blank clears.
    pub pronouns: Option<String>,
}

impl ServerProfilePatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
