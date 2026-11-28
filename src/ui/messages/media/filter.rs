//! The media filter (Settings > Content & social > Sensitive media and Graphic content): a
//! picture or video Discord flagged as explicit or graphic shows, sits under a cover or is
//! blocked, by where it was posted: a server channel, a DM from a friend, a DM from anyone else.
//! The lightbox skips what is covered (`viewer::open`).
//!
//! UNVERIFIED wire: the flag bit (`model::CONTAINS_EXPLICIT_MEDIA`) follows the developer docs and
//! one flag cannot tell sexual from graphic media, so the stricter of the two settings applies.
//! Nothing is blurred or blocked until a flagged payload arrives.

use super::*;
use crate::model::relationship_type;

/// What a flagged file shows as, ordered by how much it hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::ui) enum Level {
    Show,
    /// Under a cover until clicked (adults only).
    Blur,
    /// Under a cover that does not open.
    Block,
}

/// Which of the three settings rows applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Place {
    Server,
    FriendDm,
    OtherDm,
}

/// Settings 6.29 (Sensitive media) and 6.32 (Graphic content), each with `.1` server channels,
/// `.2` DMs from friends and `.3` DMs from others: 1 Show, 2 Blur, 3 Block.
const SETTINGS: [u32; 2] = [29, 32];

/// The level of one row: its stored value (None = never set) or Discord's default (friends and
/// servers show, others are blocked). Server channels have no Block: a 3 there is a Blur.
pub(in crate::ui) fn level_of(stored: Option<u64>, place: Place) -> Level {
    let default = if place == Place::OtherDm { 3 } else { 1 };
    match (stored.unwrap_or(default), place) {
        (2, _) | (3, Place::Server) => Level::Blur,
        (3, _) => Level::Block,
        _ => Level::Show,
    }
}

/// The place of a message: a server channel (or thread), a DM from a friend, any other DM.
fn place(state: &AppState, msg: &Message) -> Place {
    let in_guild = msg.guild_id.is_some() || state.channels.get(&msg.channel_id).is_some_and(|c| c.guild_id.is_some());
    if in_guild {
        Place::Server
    } else if state.social.relationships.get(&msg.author.id).is_some_and(|r| r.kind == relationship_type::FRIEND) {
        Place::FriendDm
    } else {
        Place::OtherDm
    }
}

/// The stricter of the two settings for where `msg` was posted.
pub(in crate::ui) fn level(state: &AppState, msg: &Message) -> Level {
    let place = place(state, msg);
    let slot = match place {
        Place::Server => 1,
        Place::FriendDm => 2,
        Place::OtherDm => 3,
    };
    SETTINGS.iter().map(|&top| level_of(state.account.settings.proto_varint(6, &[top, slot], false), place)).max().unwrap_or(Level::Show)
}

/// What a file of `msg` shows as: only Discord's flagged files are filtered, never my own.
pub(in crate::ui) fn veil(state: &AppState, msg: &Message, explicit: bool) -> Level {
    if !explicit || state.me.as_ref().is_some_and(|me| me.id == msg.author.id) {
        return Level::Show;
    }
    level(state, msg)
}

/// Whether a flagged file of `msg` stays out of the lightbox: covered and not clicked open.
pub(in crate::ui) fn hides(state: &AppState, revealed: bool, msg: &Message, explicit: bool) -> bool {
    match veil(state, msg, explicit) {
        Level::Show => false,
        Level::Blur => !revealed,
        Level::Block => true,
    }
}

/// The cover over a flagged file of `size`, in place of it. True while covered. A click opens a
/// Blur (adults only: a teen's account cannot unblur); a Block only says why.
pub(in crate::ui) fn veiled(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, key: (Id, usize), size: Vec2, level: Level) -> bool {
    if level == Level::Show || (level == Level::Blur && cx.view.revealed_spoilers.contains(&key)) {
        return false;
    }
    let adult = !cx.state.me.as_ref().is_some_and(|me| me.age_blocked());
    let can_show = level == Level::Blur && adult;
    let (rect, r) = ui.allocate_exact_size(size, if can_show { Sense::click() } else { Sense::hover() });
    let (title, hint) = match (level, adult) {
        (Level::Blur, true) => ("Sensitive content", "Click to show"),
        (Level::Blur, false) => ("Sensitive content", "Only adults can show this"),
        _ => ("Sensitive content", "Hidden by your media filter"),
    };
    let fill = if can_show && r.hovered() { pal.surface.blend(pal.tint()) } else { pal.surface };
    let p = ui.painter().with_clip_rect(rect);
    p.rect(rect, pal.radius, fill, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside);
    p.text(rect.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, title, FontId::new(pal.meta(), crate::theme::semibold_family()), pal.text);
    p.text(rect.center() + vec2(0.0, 8.0), Align2::CENTER_CENTER, hint, FontId::proportional(pal.meta()), pal.muted);
    r.widget_info(|| egui::WidgetInfo::labeled(if can_show { egui::Role::Button } else { egui::Role::Label }, true, format!("{title}. {hint}")));
    let r = if can_show { r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show this picture") } else { r.on_hover_text(if level == Level::Block { "Change this in Settings > Content & social" } else { "Teen accounts can't unblur media" }) };
    if can_show && r.clicked() {
        cx.view.revealed_spoilers.insert(key);
        ui.ctx().request_repaint();
    }
    true
}

/// `RUSTCORD_MSG_DEMO=sensitive` / `sensitive-blur` / `sensitive-teen` (offline only): under the
/// newest message a flagged picture and a normal one in a DM from a stranger, one from a friend
/// and a server channel. `sensitive`: the account's settings (strangers blocked); `-blur`: every
/// row on Blur; `-teen` the same for an account that is not allowed to unblur.
pub(super) fn demo(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    let mode = ["sensitive", "sensitive-blur", "sensitive-teen"].into_iter().position(super::super::demo);
    if !crate::config::offline_mode() || mode.is_none() || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (friend, blur) = (Id(7_700_000_000_000_010), mode != Some(0));
        cx.state.social.relationships.insert(friend, crate::model::Relationship { id: friend, kind: relationship_type::FRIEND, ..Default::default() });
        if blur {
            let rows = [29, 32].into_iter().flat_map(|top| [1, 2, 3].map(|slot| (top, slot))).collect::<Vec<_>>();
            for (top, slot) in rows {
                cx.state.account.settings.set_local(6, &[(vec![top, slot], crate::api::settings_proto::SettingValue::Plain(2))]);
            }
        }
        if mode == Some(2) && let Some(me) = cx.state.me.as_mut() {
            me.nsfw_allowed = Some(false);
        }
    });
    let pic = |n: u64, flags: u64| Attachment { id: Id(8200 + n), filename: format!("p{n}.png"), url: "https://cdn.discordapp.com/attachments/1/1/demo.png".into(), content_type: Some("image/png".into()), width: Some(480), height: Some(300), size: 1000, flags, ..Default::default() };
    let stranger = User { id: Id(7_700_000_000_000_011), username: "stranger".into(), ..Default::default() };
    let places = [("A DM from a stranger", None, stranger.clone()), ("A DM from a friend", None, User { id: Id(7_700_000_000_000_010), username: "friend".into(), ..Default::default() }), ("A server channel", lc.guild_id, stranger)];
    for (n, (label, guild_id, author)) in places.into_iter().enumerate() {
        ui.label(RichText::new(label).size(lc.pal.meta()).color(lc.pal.muted));
        let mut synth = Message { id: Id(msg.id.0 ^ (0x10 + n as u64)), channel_id: Id(2), guild_id, author, ..Default::default() };
        synth.attachments = vec![pic(n as u64 * 2, crate::model::CONTAINS_EXPLICIT_MEDIA), pic(n as u64 * 2 + 1, 0)];
        ui.horizontal(|ui| {
            for a in synth.attachments.clone() {
                let one = Message { attachments: vec![a], ..synth.clone() };
                ui.scope(|ui| {
                    ui.set_max_width(260.0);
                    attachments(ui, cx, lc, &one);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_show_friends_and_servers_and_block_strangers() {
        assert_eq!(level_of(None, Place::FriendDm), Level::Show);
        assert_eq!(level_of(None, Place::Server), Level::Show);
        assert_eq!(level_of(None, Place::OtherDm), Level::Block);
    }

    #[test]
    fn a_stored_value_picks_show_blur_or_block() {
        for place in [Place::FriendDm, Place::OtherDm] {
            assert_eq!(level_of(Some(1), place), Level::Show);
            assert_eq!(level_of(Some(2), place), Level::Blur);
            assert_eq!(level_of(Some(3), place), Level::Block);
        }
        assert_eq!(level_of(Some(3), Place::Server), Level::Blur, "server channels cannot block");
    }

    fn state(me: u64) -> AppState {
        let mut s = AppState::default();
        s.me = Some(User { id: Id(me), ..Default::default() });
        s
    }

    #[test]
    fn only_flagged_files_of_other_people_are_filtered_by_where_they_were_posted() {
        let mut s = state(1);
        let msg = |author: u64, guild: Option<u64>| Message { channel_id: Id(9), guild_id: guild.map(Id), author: User { id: Id(author), ..Default::default() }, ..Default::default() };
        assert_eq!(veil(&s, &msg(5, None), true), Level::Block, "a stranger's DM");
        assert_eq!(veil(&s, &msg(5, None), false), Level::Show, "not flagged");
        assert_eq!(veil(&s, &msg(1, None), true), Level::Show, "my own");
        assert_eq!(veil(&s, &msg(5, Some(2)), true), Level::Show, "a server shows by default");
        s.social.relationships.insert(Id(5), crate::model::Relationship { id: Id(5), kind: relationship_type::FRIEND, ..Default::default() });
        assert_eq!(veil(&s, &msg(5, None), true), Level::Show, "a friend's DM");
        s.account.settings.set_local(6, &[(vec![32, 2], crate::api::settings_proto::SettingValue::Plain(3))]);
        assert_eq!(veil(&s, &msg(5, None), true), Level::Block, "the stricter of the two settings");
    }

    #[test]
    fn the_flag_bits_and_the_age_of_the_account_read_from_the_wire() {
        let a: Attachment = serde_json::from_str(r#"{"id":"1","filename":"a.png","flags":16}"#).unwrap();
        assert!(a.explicit() && !Attachment { flags: 8, ..a.clone() }.explicit(), "1 << 4, not the spoiler bit");
        let e: Embed = serde_json::from_str(r#"{"type":"image","flags":16}"#).unwrap();
        assert!(e.explicit() && !Embed::default().explicit());
        let user = |json: &str| serde_json::from_str::<User>(json).unwrap();
        assert!(user(r#"{"id":"1","nsfw_allowed":false}"#).age_blocked());
        assert!(user(r#"{"id":"1","age_group":"teen"}"#).age_blocked());
        assert!(user(r#"{"id":"1","age_group":"unconfirmed"}"#).age_blocked(), "unconfirmed");
        assert!(!user(r#"{"id":"1","nsfw_allowed":true}"#).age_blocked() && !user(r#"{"id":"1","nsfw_allowed":null}"#).age_blocked() && !user(r#"{"id":"1"}"#).age_blocked());
    }

    #[test]
    fn a_blocked_file_never_opens_in_the_lightbox() {
        let s = state(1);
        let m = Message { channel_id: Id(9), author: User { id: Id(5), ..Default::default() }, ..Default::default() };
        assert!(hides(&s, false, &m, true) && hides(&s, true, &m, true), "a block never opens");
        assert!(!hides(&s, false, &m, false));
    }
}
