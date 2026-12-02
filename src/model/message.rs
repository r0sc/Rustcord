//! Messages, embeds, reactions, polls, pins, search and GIFs.

use super::*;

/// `flags` bit of an attachment or embed that holds explicit or graphic media.
pub const CONTAINS_EXPLICIT_MEDIA: u64 = 1 << 4;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub filename: String,
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    #[serde(deserialize_with = "null_default")]
    pub proxy_url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub content_type: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub size: u64,
    #[serde(deserialize_with = "null_default")]
    pub flags: u64,
    /// The alt text its author wrote (up to 1024 characters).
    pub description: Option<String>,
}

impl Attachment {
    /// The alt text, when there is one.
    pub fn alt(&self) -> Option<&str> {
        self.description.as_deref().map(str::trim).filter(|d| !d.is_empty())
    }
    pub fn is_image(&self) -> bool {
        match &self.content_type {
            Some(ct) => ct.starts_with("image/"),
            None => {
                let f = self.filename.to_ascii_lowercase();
                [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|e| f.ends_with(e))
            }
        }
    }
    pub fn is_spoiler(&self) -> bool {
        self.filename.starts_with("SPOILER_") || self.flags & (1 << 3) != 0
    }
    /// Discord marked the file as explicit or graphic media (`CONTAINS_EXPLICIT_MEDIA`, 1 << 4).
    /// UNVERIFIED: the bit follows the developer docs; no real payload was captured, so check one
    /// with a flagged upload before relying on it. The media filter reads it (`ui/messages/media/filter.rs`).
    pub fn explicit(&self) -> bool {
        self.flags & CONTAINS_EXPLICIT_MEDIA != 0
    }
    /// A video upload (media: plays inline when MP4/MOV, else the can't-play card).
    pub fn is_video(&self) -> bool {
        match &self.content_type {
            Some(ct) => ct.starts_with("video/"),
            None => {
                let f = self.filename.to_ascii_lowercase();
                [".mp4", ".mov", ".m4v", ".webm", ".mkv"].iter().any(|e| f.ends_with(e))
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedMedia {
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    pub proxy_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// `video/mp4` … on video media (media: the can't-play pre-check).
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedAuthor {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub url: Option<String>,
    pub icon_url: Option<String>,
    pub proxy_icon_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedFooter {
    #[serde(deserialize_with = "null_default")]
    pub text: String,
    pub icon_url: Option<String>,
    pub proxy_icon_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedField {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub value: String,
    #[serde(deserialize_with = "null_default")]
    pub inline: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedProvider {
    pub name: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Embed {
    /// rich, image, video, gifv, link, article, ...
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub color: Option<u32>,
    pub timestamp: Option<String>,
    pub author: Option<EmbedAuthor>,
    pub footer: Option<EmbedFooter>,
    #[serde(deserialize_with = "null_default")]
    pub fields: Vec<EmbedField>,
    pub thumbnail: Option<EmbedMedia>,
    pub image: Option<EmbedMedia>,
    pub video: Option<EmbedMedia>,
    pub provider: Option<EmbedProvider>,
    /// `CONTAINS_EXPLICIT_MEDIA` (1 << 4) marks an embed with explicit media; UNVERIFIED like the attachment bit.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "is_zero_flags")]
    pub flags: u64,
}

fn is_zero_flags(f: &u64) -> bool {
    *f == 0
}

impl Embed {
    /// Whether Discord marked this embed as explicit or graphic media.
    pub fn explicit(&self) -> bool {
        self.flags & CONTAINS_EXPLICIT_MEDIA != 0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactionCountDetails {
    #[serde(deserialize_with = "null_default")]
    pub burst: u32,
    #[serde(deserialize_with = "null_default")]
    pub normal: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reaction {
    pub emoji: Emoji,
    #[serde(deserialize_with = "null_default")]
    pub count: u32,
    #[serde(deserialize_with = "null_default")]
    pub me: bool,
    #[serde(deserialize_with = "null_default")]
    pub me_burst: bool,
    pub count_details: ReactionCountDetails,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageReference {
    pub message_id: Option<Id>,
    pub channel_id: Option<Id>,
    pub guild_id: Option<Id>,
    /// 0 = default (reply), 1 = forward.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerItem {
    pub id: Id,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// 1 png, 2 apng, 3 lottie, 4 gif.
    #[serde(deserialize_with = "null_default")]
    pub format_type: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub id: Id,
    pub channel_id: Id,
    pub guild_id: Option<Id>,
    pub author: User,
    pub member: Option<Member>,
    #[serde(deserialize_with = "null_default")]
    pub content: String,
    /// ISO-8601.
    #[serde(deserialize_with = "null_default")]
    pub timestamp: String,
    pub edited_timestamp: Option<String>,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    #[serde(deserialize_with = "null_default")]
    pub flags: u64,
    #[serde(deserialize_with = "null_default")]
    pub mentions: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub mention_roles: Vec<Id>,
    #[serde(deserialize_with = "null_default")]
    pub mention_everyone: bool,
    #[serde(deserialize_with = "null_default")]
    pub attachments: Vec<Attachment>,
    #[serde(deserialize_with = "null_default")]
    pub embeds: Vec<Embed>,
    #[serde(deserialize_with = "null_default")]
    pub reactions: Vec<Reaction>,
    /// Some(None) on the wire means "replied-to message was deleted"; we flatten to None.
    pub referenced_message: Option<Box<Message>>,
    pub message_reference: Option<MessageReference>,
    #[serde(deserialize_with = "null_default")]
    pub sticker_items: Vec<StickerItem>,
    /// String or integer on the wire.
    pub nonce: Option<serde_json::Value>,
    #[serde(deserialize_with = "null_default")]
    pub pinned: bool,
    /// Discord's keyword filter (Content & social: profanity, sexual content, slurs) marked this
    /// message. UNVERIFIED: the wire field's name is a guess (no real payload was captured), so
    /// nothing sets it yet; the cover in `ui/messages.rs` reads it (extra-037).
    #[serde(rename = "keyword_filter_flagged", deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub keyword_flagged: bool,
    /// Sent with `/tts`: read aloud where the reader allows it (plugins/voice/tts.rs).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub tts: bool,
    /// A forward carries the forwarded message here (one snapshot is used).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub message_snapshots: Vec<MessageSnapshot>,
    /// Boxed: a poll is rare, and every cached message carries the slot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poll: Option<Box<Poll>>,
    /// A rich-presence invite or join request (docs/RPC_DESIGN.md §4.3).
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub activity: Option<MessageActivity>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub application_id: Option<Id>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub application: Option<MessageApplication>,
    /// An app's reply to a slash or context command (kinds 20 and 23): the old `interaction`
    /// field (name, user) and the newer `interaction_metadata` (user; the command name only when
    /// the client payload carries it, unverified).
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub interaction: Option<MessageInteraction>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub interaction_metadata: Option<MessageInteraction>,
    /// A call message (kind 3): who took part and when it ended.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub call: Option<MessageCall>,
    /// The webhook that posted this message (crossposts and integrations); `author` carries its
    /// per-message name and avatar and is no real account.
    #[serde(deserialize_with = "nonzero_id", skip_serializing_if = "Option::is_none")]
    pub webhook_id: Option<Id>,
    /// The thread started from this message (same id as the message). Boxed: rare.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub thread: Option<Box<Channel>>,
    /// An app's buttons and select menus (`ui/messages/components.rs`).
    #[serde(deserialize_with = "lenient_components", skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
}

/// `call` of a kind 3 message; `ended_timestamp` is null while the call goes on.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageCall {
    #[serde(deserialize_with = "null_default")]
    pub participants: Vec<Id>,
    pub ended_timestamp: Option<String>,
}

/// Who ran an app command and, when the payload says it, which one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageInteraction {
    /// 2 command, 3 component, 5 modal submit.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    pub name: Option<String>,
    pub user: Option<User>,
}

/// `activity` of a message: 1 JOIN (an invite), 3 LISTEN, 5 JOIN_REQUEST.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageActivity {
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    pub party_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageApplication {
    pub id: Option<Id>,
    pub name: Option<String>,
}

/// A field whose wrong shape is None instead of a failed message.
fn lenient<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).ok())
}

/// An id field that is null or 0 on the wire is none.
fn nonzero_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Id>, D::Error> {
    Ok(lenient::<D, Id>(d)?.filter(|i| i.0 != 0))
}

impl Message {
    /// The game of an invite: `application_id`, else `application.id`.
    pub fn app_id(&self) -> Option<Id> {
        self.application_id.or(self.application.as_ref().and_then(|a| a.id)).filter(|i| i.0 != 0)
    }

    /// The person who ran the command this message answers, and the command's name.
    pub fn command(&self) -> Option<(&User, Option<&str>)> {
        // Only slash and context command replies; a button or form answer is a plain message.
        if !matches!(self.kind, 20 | 23) {
            return None;
        }
        let i = self.interaction.as_ref().filter(|i| i.user.is_some()).or(self.interaction_metadata.as_ref())?;
        let name = [&self.interaction, &self.interaction_metadata].into_iter().flatten().find_map(|i| i.name.as_deref()).map(|n| n.trim_start_matches('/')).filter(|n| !n.is_empty());
        Some((i.user.as_ref()?, name))
    }

    /// The application's name when the payload carries it.
    pub fn app_name(&self) -> Option<&str> {
        self.application.as_ref().and_then(|a| a.name.as_deref()).filter(|n| !n.is_empty())
    }
}

/// A poll's question or answer text, with an optional emoji.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollMedia {
    #[serde(deserialize_with = "null_default")]
    pub text: String,
    pub emoji: Option<Emoji>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollAnswer {
    #[serde(deserialize_with = "null_default")]
    pub answer_id: u32,
    pub poll_media: PollMedia,
}

/// Votes for one answer; an answer without an entry has none.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollAnswerCount {
    #[serde(deserialize_with = "null_default")]
    pub id: u32,
    #[serde(deserialize_with = "null_default")]
    pub count: u32,
    #[serde(deserialize_with = "null_default")]
    pub me_voted: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollResults {
    #[serde(deserialize_with = "null_default")]
    pub is_finalized: bool,
    #[serde(deserialize_with = "null_default")]
    pub answer_counts: Vec<PollAnswerCount>,
}

/// `results` missing means unknown (not zero): keep the last ones.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Poll {
    pub question: PollMedia,
    #[serde(deserialize_with = "null_default")]
    pub answers: Vec<PollAnswer>,
    /// ISO-8601.
    pub expiry: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub allow_multiselect: bool,
    pub results: Option<PollResults>,
}

/// A forwarded message. Its fields are a subset of `Message`; the missing id/author/channel_id
/// stay at their defaults.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageSnapshot {
    pub message: Message,
}

impl Message {
    /// Its author may edit its text: not a forward or a poll.
    pub fn can_edit(&self) -> bool {
        matches!(self.kind, 0 | 19) && self.message_snapshots.is_empty() && self.poll.is_none()
    }

    /// Discord forwards plain messages only: no poll, components, ephemeral or forward of a
    /// forward (unconfirmed).
    pub fn forwardable(&self) -> bool {
        matches!(self.kind, 0 | 19 | 20 | 23) && self.poll.is_none() && self.message_snapshots.is_empty() && self.flags & (1 << 15 | 1 << 6) == 0
    }

    pub fn nonce_str(&self) -> Option<String> {
        match &self.nonce {
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(serde_json::Value::Number(n)) => Some(n.to_string()),
            _ => None,
        }
    }
}

/// One component of an app's message (`components`): an action row (type 1) holding buttons
/// (2) or one select menu (3 string, 5 user, 6 role, 7 mentionable, 8 channel). The newer
/// layout types (9 and up) parse into the same shape and are ignored by the row drawing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Component {
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    pub custom_id: Option<String>,
    /// Buttons: 1 primary, 2 secondary, 3 success, 4 danger, 5 link, 6 premium.
    #[serde(deserialize_with = "null_default")]
    pub style: u8,
    pub label: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub emoji: Option<Emoji>,
    pub url: Option<String>,
    /// A premium button's product.
    #[serde(deserialize_with = "nonzero_id")]
    pub sku_id: Option<Id>,
    #[serde(deserialize_with = "null_default")]
    pub disabled: bool,
    pub placeholder: Option<String>,
    pub min_values: Option<u32>,
    pub max_values: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub options: Vec<SelectOption>,
    /// Channel selects: the channel types they list (empty: all).
    #[serde(deserialize_with = "null_default")]
    pub channel_types: Vec<u8>,
    /// User, role, mentionable and channel selects: what is chosen from the start.
    #[serde(deserialize_with = "null_default")]
    pub default_values: Vec<DefaultValue>,
    /// An action row's, section's or container's children.
    #[serde(deserialize_with = "null_default")]
    pub components: Vec<Component>,
    /// Layout types (9 and up): a text display's markdown.
    pub content: Option<String>,
    /// A section's thumbnail or button.
    #[serde(deserialize_with = "lenient")]
    pub accessory: Option<Box<Component>>,
    /// A thumbnail's picture and a file's file (the proxied copy is shown).
    #[serde(deserialize_with = "lenient")]
    pub media: Option<EmbedMedia>,
    #[serde(deserialize_with = "lenient")]
    pub file: Option<EmbedMedia>,
    /// A thumbnail's alt text.
    pub description: Option<String>,
    /// A media gallery's pictures.
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<GalleryItem>,
    /// A file's name and size, as Discord resolved them.
    pub name: Option<String>,
    pub size: Option<u64>,
    /// Thumbnails, files and containers: behind a cover until clicked.
    #[serde(deserialize_with = "null_default")]
    pub spoiler: bool,
    /// A separator draws a line unless this is false.
    pub divider: Option<bool>,
    /// A separator's padding: 1 small, 2 large.
    pub spacing: Option<u8>,
    /// A container's bar colour (0xRRGGBB).
    pub accent_color: Option<u32>,
}

/// One picture of a media gallery.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GalleryItem {
    #[serde(deserialize_with = "lenient")]
    pub media: Option<EmbedMedia>,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub spoiler: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectOption {
    #[serde(deserialize_with = "null_default")]
    pub label: String,
    #[serde(deserialize_with = "null_default")]
    pub value: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub emoji: Option<Emoji>,
    /// Chosen from the start.
    #[serde(deserialize_with = "null_default")]
    pub default: bool,
}

/// `default_values` entry of an entity select: `type` is "user", "role" or "channel".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultValue {
    pub id: Id,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
}

/// Kinds of `Component::kind`: rows, buttons and the select menus.
pub mod component_type {
    pub const ACTION_ROW: u8 = 1;
    pub const BUTTON: u8 = 2;
    pub const STRING_SELECT: u8 = 3;
    pub const USER_SELECT: u8 = 5;
    pub const ROLE_SELECT: u8 = 6;
    pub const MENTIONABLE_SELECT: u8 = 7;
    pub const CHANNEL_SELECT: u8 = 8;
    /// The layout types of Components V2.
    pub const SECTION: u8 = 9;
    pub const TEXT_DISPLAY: u8 = 10;
    pub const THUMBNAIL: u8 = 11;
    pub const MEDIA_GALLERY: u8 = 12;
    pub const FILE: u8 = 13;
    pub const SEPARATOR: u8 = 14;
    pub const CONTAINER: u8 = 17;
}

/// The message flags that matter to app replies.
pub mod message_flag {
    /// Only the user who ran the command sees it.
    pub const EPHEMERAL: u64 = 1 << 6;
    /// The app is still working on its answer.
    pub const LOADING: u64 = 1 << 7;
    pub const IS_COMPONENTS_V2: u64 = 1 << 15;
}

/// A `components` of the wrong shape is none rather than a failed message.
fn lenient_components<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Component>, D::Error> {
    Ok(lenient::<D, Vec<Component>>(d)?.unwrap_or_default())
}

impl Message {
    /// A deferred app reply: "<app> is thinking" until the app edits it.
    pub fn is_loading(&self) -> bool {
        self.flags & message_flag::LOADING != 0
    }

    /// An app reply only I see.
    pub fn is_ephemeral(&self) -> bool {
        self.flags & message_flag::EPHEMERAL != 0
    }

    /// The text to quote, notify with, find and copy: `content`, or, when a Components V2
    /// message has none, its text displays in the order they are drawn (those inside sections
    /// and containers too), one per line. Empty when there is no text at all.
    pub fn fallback_text(&self) -> String {
        if !self.content.trim().is_empty() || self.flags & message_flag::IS_COMPONENTS_V2 == 0 {
            return self.content.clone();
        }
        fn walk<'a>(cs: &'a [Component], depth: usize, out: &mut Vec<&'a str>) {
            for c in cs {
                match c.kind {
                    component_type::TEXT_DISPLAY => out.extend(c.content.as_deref().map(str::trim).filter(|t| !t.is_empty())),
                    component_type::SECTION | component_type::CONTAINER if depth < 3 => walk(&c.components, depth + 1, out),
                    _ => {}
                }
            }
        }
        let mut lines = Vec::new();
        walk(&self.components, 0, &mut lines);
        lines.join("\n")
    }

    /// The top-level pieces of a Components V2 message (`ui/messages/components/v2.rs`); none
    /// for a classic one.
    pub fn layout(&self) -> &[Component] {
        if self.flags & message_flag::IS_COMPONENTS_V2 != 0 { &self.components } else { &[] }
    }

    /// The rows of buttons and selects under the text: classic action rows only (a V2 message
    /// is drawn by `layout`), each with something to show.
    pub fn component_rows(&self) -> impl Iterator<Item = &Component> {
        let drawn = self.flags & message_flag::IS_COMPONENTS_V2 == 0;
        self.components.iter().filter(move |c| drawn && c.kind == component_type::ACTION_ROW && !c.components.is_empty())
    }
}

/// MESSAGE_UPDATE is partial: only `id`/`channel_id` are guaranteed.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MessageUpdate {
    pub id: Id,
    pub channel_id: Id,
    pub guild_id: Option<Id>,
    pub content: Option<String>,
    pub edited_timestamp: Option<String>,
    pub flags: Option<u64>,
    pub mentions: Option<Vec<User>>,
    pub mention_roles: Option<Vec<Id>>,
    pub mention_everyone: Option<bool>,
    pub attachments: Option<Vec<Attachment>>,
    pub embeds: Option<Vec<Embed>>,
    pub pinned: Option<bool>,
    pub poll: Option<Box<Poll>>,
    /// A call message's end and participants arrive here, after the call.
    #[serde(deserialize_with = "lenient")]
    pub call: Option<MessageCall>,
    /// An app edits its buttons and menus in place; the merge is `AppState::on_message_update`.
    #[serde(deserialize_with = "lenient")]
    pub components: Option<Vec<Component>>,
}

/// One entry of `GET /channels/{c}/messages/pins` (pinned messages carry no reactions).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PinnedMessage {
    /// ISO-8601; the last item's value is the next page's `before`.
    #[serde(deserialize_with = "null_default")]
    pub pinned_at: String,
    pub message: Message,
}

/// `GET /channels/{c}/messages/pins` response.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PinsPage {
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<PinnedMessage>,
    #[serde(deserialize_with = "null_default")]
    pub has_more: bool,
}

/// One page of message search results (`GET …/messages/search`, 25 hits).
#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    /// Approximate.
    pub total_results: u32,
    /// The hits (the wire's inner arrays flattened), in the requested order. No `reactions`,
    /// no `member`, no `guild_id`.
    pub messages: Vec<Message>,
    /// Threads the hits are in (guild search), so the UI can name them.
    pub threads: Vec<Channel>,
    /// Old history is still being indexed: results may be incomplete.
    #[allow(dead_code, reason = "the search panel does not show this notice yet")]
    pub doing_deep_historical_index: bool,
}

/// A GIF from Discord's `/gifs/*` endpoints (`media_format=gif`; provider Klipy). Serialized
/// for the local GIF favourites (settings).
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct GifItem {
    /// Set on trending's category tiles (`{name, src}`): the search term; `src` is its GIF.
    #[serde(skip)]
    pub category: Option<String>,
    /// Page URL: sent as the message content; the server unfurls it into a `gifv` embed.
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    /// The animated GIF shown in the picker.
    #[serde(deserialize_with = "null_default")]
    pub src: String,
    /// Still preview image.
    #[serde(deserialize_with = "null_default")]
    pub preview: String,
    #[serde(deserialize_with = "null_default")]
    pub width: u32,
    #[serde(deserialize_with = "null_default")]
    pub height: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_essentials_types() {
        for s in [UserStatus::Online, UserStatus::Idle, UserStatus::Dnd, UserStatus::Invisible] {
            assert_eq!(UserStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(UserStatus::parse("offline"), None);
        assert_eq!((UserStatus::Dnd.presence(), UserStatus::Invisible.presence()), (Presence::Dnd, Presence::Offline));
        assert_eq!(Activity { kind: 2, name: "Spotify".into(), rich: None }.label(), "Listening to Spotify");
        assert_eq!(Activity { kind: 0, name: "Chess".into(), rich: None }.label(), "Playing Chess");
        let started = |start| Activity { rich: Some(Box::new(RichPresence { start, ..Default::default() })), ..Default::default() };
        let now = 10 * 86_400_000;
        let ago = |mins: u64| started(Some(now - mins * 60_000 - 59_000)).elapsed(now);
        assert_eq!([ago(0), ago(12), ago(120), ago(125), ago(3 * 1440 + 5)].map(Option::unwrap), ["for 0 min", "for 12 min", "for 2 h", "for 2 h 5 min", "for 3 d"]);
        assert_eq!(started(Some(now + 1)).elapsed(now), None, "start in the future");
        assert_eq!((started(None).elapsed(now), Activity::default().elapsed(now)), (None, None));
        assert_eq!(Activity { kind: 1, name: "Twitch".into(), rich: None }.heading(), "Live on Twitch");
        assert_eq!(Activity { kind: 3, name: "YouTube".into(), rich: None }.heading(), "Watching");
        assert_eq!([clock(0), clock(247_900), clock(3_753_000)], ["0:00", "4:07", "1:02:33"]);
        let song = |sync: &str| Activity {
            kind: 2,
            name: "Spotify".into(),
            rich: Some(Box::new(RichPresence { sync_id: Some(sync.into()), start: Some(1_000), end: Some(181_000), ..Default::default() })),
        };
        assert_eq!(song("4uLU6hMCjMI75M1A2tKUQC").spotify_track_url().as_deref(), Some("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"));
        for bad in ["4uLU6hMCjMI75M1A2tKUQ", "4uLU6hMCjMI75M1A2tKU/C", "../../evil.example/xx", ""] {
            assert_eq!(song(bad).spotify_track_url(), None, "{bad}");
        }
        assert_eq!(Activity { name: "Chess".into(), ..song("4uLU6hMCjMI75M1A2tKUQC") }.spotify_track_url(), None, "not Spotify");
        assert_eq!(song("x").progress(61_000), Some((60_000, 180_000)));
        assert_eq!(song("x").progress(999_000), Some((180_000, 180_000)), "capped at the end");
        assert_eq!(Activity::default().progress(5), None);
        let stream = |url: &str| Activity { kind: 1, name: "Twitch".into(), rich: Some(Box::new(RichPresence { url: Some(url.into()), ..Default::default() })) };
        assert_eq!(stream("https://www.twitch.tv/rustcord").stream_url(), Some("https://www.twitch.tv/rustcord"));
        assert_eq!(stream("https://www.youtube.com/watch?v=x").stream_url(), Some("https://www.youtube.com/watch?v=x"));
        for bad in ["http://www.twitch.tv/x", "https://www.twitch.tv.evil.example/x", "https://evil@www.twitch.tv/x", "javascript:alert(1)", "file:///c:/x"] {
            assert_eq!(stream(bad).stream_url(), None, "{bad}");
        }
        assert_eq!(Activity { kind: 0, ..stream("https://www.twitch.tv/x") }.stream_url(), None, "not a stream");
        let game = |flags| Activity { rich: Some(Box::new(RichPresence { flags, ..Default::default() })), ..Default::default() };
        let (join, friends, voice) = (RichPresence::JOIN, RichPresence::PARTY_PRIVACY_FRIENDS, RichPresence::PARTY_PRIVACY_VOICE_CHANNEL);
        assert_eq!([game(0).join_label(true, true), Activity::default().join_label(true, true)], [None, None]);
        assert_eq!(game(friends).join_label(true, true), None, "privacy without JOIN");
        assert_eq!([game(join | friends).join_label(true, false), game(join | friends).join_label(false, true)], [Some("Join"), Some("Ask to Join")]);
        assert_eq!([game(join | voice).join_label(false, true), game(join | voice).join_label(true, false)], [Some("Join"), Some("Ask to Join")]);
        assert_eq!(game(join).join_label(true, true), Some("Ask to Join"), "no privacy flag: the host decides");
        let id = Id::from_timestamp_ms(1_700_000_000_000);
        assert_eq!(id.timestamp_ms(), 1_700_000_000_000);
        assert_eq!(Id::from_timestamp_ms(0), Id(0));
        let pins: PinsPage = serde_json::from_str(
            r#"{"items":[{"pinned_at":"2026-01-01T00:00:00+00:00","message":{"id":"5","channel_id":"1","author":{"id":"2"}}}],"has_more":true}"#,
        )
        .unwrap();
        assert_eq!((pins.items[0].message.id, pins.has_more), (Id(5), true));
        let gif: GifItem =
            serde_json::from_str(r#"{"id":"1","url":"https://klipy.com/gifs/x","src":"https://static.klipy.com/x.gif","preview":null,"width":200,"height":100}"#)
                .unwrap();
        assert_eq!((gif.url.as_str(), gif.preview.as_str(), gif.width), ("https://klipy.com/gifs/x", "", 200));
        let me: User = serde_json::from_str(r#"{"id":"1","premium_type":2}"#).unwrap();
        assert_eq!(me.premium_type, 2);
    }

    #[test]
    fn attachment_videos() {
        let a = |ct: Option<&str>, name: &str| Attachment { content_type: ct.map(Into::into), filename: name.into(), ..Default::default() };
        assert!(a(Some("video/mp4"), "x").is_video());
        assert!(a(Some("video/quicktime"), "x.mov").is_video());
        assert!(!a(Some("image/gif"), "x.mp4").is_video(), "the content type wins");
        assert!(a(None, "Clip.MOV").is_video() && a(None, "a.webm").is_video() && a(None, "a.m4v").is_video());
        assert!(!a(None, "a.mp3").is_video());
    }

    #[test]
    fn forward_with_a_snapshot_without_id_or_author() {
        let m: Message = serde_json::from_str(
            r#"{"id":"5","channel_id":"2","type":0,"content":"","flags":16384,"message_reference":{"type":1,"message_id":"4","channel_id":"3"},
            "message_snapshots":[{"message":{"content":"hello","timestamp":"2026-01-01T10:00:00+00:00","type":0,"attachments":[{"id":"9","filename":"a.png"}]}}]}"#,
        )
        .unwrap();
        let s = &m.message_snapshots[0].message;
        assert_eq!((s.content.as_str(), s.id, s.author.id, s.attachments.len()), ("hello", Id(0), Id(0), 1));
        assert!(!m.can_edit());
        // A plain message carries no snapshot key into the cache.
        assert!(!serde_json::to_string(&Message::default()).unwrap().contains("message_snapshots"));
    }

    #[test]
    fn only_text_and_replies_can_be_edited() {
        let m = |kind| Message { kind, ..Default::default() };
        assert!(m(0).can_edit() && m(19).can_edit());
        assert!(!m(7).can_edit() && !m(20).can_edit());
        let fwd = Message { message_snapshots: vec![MessageSnapshot::default()], ..Default::default() };
        assert!(!fwd.can_edit());
    }

    #[test]
    fn forwardable_messages() {
        let m = |kind, flags| Message { kind, flags, ..Default::default() };
        assert!(m(0, 0).forwardable() && m(19, 0).forwardable() && m(20, 0).forwardable() && m(23, 0).forwardable());
        assert!(!m(7, 0).forwardable() && !m(46, 0).forwardable());
        assert!(!m(0, 1 << 15).forwardable(), "components v2");
        assert!(!m(0, 1 << 6).forwardable(), "ephemeral");
        assert!(m(0, 1 << 2).forwardable(), "suppressed embeds are fine");
        let fwd = Message { message_snapshots: vec![MessageSnapshot::default()], ..Default::default() };
        assert!(!fwd.forwardable());
        let poll = Message { poll: Some(Box::default()), ..Default::default() };
        assert!(!poll.forwardable() && !poll.can_edit());
    }

    #[test]
    fn polls_parse_with_and_without_results() {
        let wire = |results: &str| {
            format!(
                r#"{{"id":"5","poll":{{"question":{{"text":"Best?"}},"answers":[{{"answer_id":1,"poll_media":{{"text":"A","emoji":{{"name":"x"}}}}}},{{"answer_id":2,"poll_media":{{"text":"B"}}}}],
                "expiry":"2026-01-02T00:00:00.000000+00:00","allow_multiselect":false,"layout_type":1{results}}}}}"#
            )
        };
        let m: Message = serde_json::from_str(&wire("")).unwrap();
        let p = m.poll.as_deref().unwrap();
        assert_eq!((p.question.text.as_str(), p.answers.len(), p.answers[1].answer_id), ("Best?", 2, 2));
        assert!(p.results.is_none() && p.answers[0].poll_media.emoji.is_some());
        let m: Message = serde_json::from_str(&wire(r#","results":{"is_finalized":true,"answer_counts":[{"id":2,"count":7,"me_voted":true}]}"#)).unwrap();
        let r = m.poll.as_deref().unwrap().results.as_ref().unwrap();
        assert!(r.is_finalized && (r.answer_counts[0].id, r.answer_counts[0].count, r.answer_counts[0].me_voted) == (2, 7, true));
        // A plain message carries no poll key into the cache.
        assert!(!serde_json::to_string(&Message::default()).unwrap().contains("\"poll\""));
        let u: MessageUpdate = serde_json::from_str(r#"{"id":"1","channel_id":"2"}"#).unwrap();
        assert!(u.poll.is_none());
    }

    #[test]
    fn app_replies_name_who_ran_which_command() {
        let m: Message = serde_json::from_str(r#"{"id":"5","type":20,"interaction":{"id":"1","type":2,"name":"roll","user":{"id":"9","username":"ann"}}}"#).unwrap();
        let (u, name) = m.command().unwrap();
        assert_eq!((u.username.as_str(), name), ("ann", Some("roll")));
        // The newer field alone has the user; the name is unverified, so none is invented.
        let m: Message = serde_json::from_str(r#"{"id":"5","type":20,"interaction_metadata":{"id":"1","type":2,"user":{"id":"9","username":"ann"}}}"#).unwrap();
        assert_eq!(m.command().map(|(u, n)| (u.id.0, n)), Some((9, None)));
        let m: Message = serde_json::from_str(r#"{"id":"5","type":23,"interaction_metadata":{"name":"/ping","user":{"id":"9"}}}"#).unwrap();
        assert_eq!(m.command().and_then(|c| c.1), Some("ping"));
        // A button or form answer (kind 0) is no command reply.
        let m: Message = serde_json::from_str(r#"{"id":"5","type":0,"interaction_metadata":{"type":3,"user":{"id":"9"}}}"#).unwrap();
        assert!(m.command().is_none());
        // A wrong shape is no command, not a lost message.
        let m: Message = serde_json::from_str(r#"{"id":"5","interaction":"x"}"#).unwrap();
        assert!(m.command().is_none());
    }

    #[test]
    fn call_messages_parse() {
        let m: Message = serde_json::from_str(r#"{"id":"5","type":3,"call":{"participants":["1","2"],"ended_timestamp":"2026-01-01T00:05:00.000000+00:00"}}"#).unwrap();
        let c = m.call.unwrap();
        assert_eq!((c.participants.len(), c.ended_timestamp.is_some()), (2, true));
        let m: Message = serde_json::from_str(r#"{"id":"5","type":3,"call":{"participants":["1"],"ended_timestamp":null}}"#).unwrap();
        assert!(m.call.unwrap().ended_timestamp.is_none());
    }

    #[test]
    fn an_attachment_carries_its_alt_text() {
        let m: Message = serde_json::from_str(r#"{"id":"5","attachments":[{"id":"1","filename":"a.png","description":"  a red fox "},{"id":"2","filename":"b.png","description":" "},{"id":"3","filename":"c.png","description":null}]}"#).unwrap();
        let alts: Vec<_> = m.attachments.iter().map(Attachment::alt).collect();
        assert_eq!(alts, [Some("a red fox"), None, None]);
    }

    #[test]
    fn a_webhook_message_names_its_webhook() {
        let m: Message = serde_json::from_str(r#"{"id":"5","webhook_id":"77","author":{"id":"77","username":"CI","bot":true}}"#).unwrap();
        assert_eq!(m.webhook_id, Some(Id(77)));
        let m: Message = serde_json::from_str(r#"{"id":"5","webhook_id":null}"#).unwrap();
        assert_eq!(m.webhook_id, None);
    }

    #[test]
    fn a_starter_message_carries_its_thread() {
        let m: Message = serde_json::from_str(r#"{"id":"5","thread":{"id":"5","type":11,"name":"plans","parent_id":"2","message_count":7,"last_message_id":"90"}}"#).unwrap();
        let t = m.thread.unwrap();
        assert_eq!((t.name.as_deref(), t.message_count, t.last_message_id), (Some("plans"), Some(7), Some(Id(90))));
        let m: Message = serde_json::from_str(r#"{"id":"5","thread":7}"#).unwrap();
        assert!(m.thread.is_none(), "a wrong shape is no thread, not a lost message");
    }

    #[test]
    fn a_deferred_reply_is_loading() {
        let m = |flags| Message { flags, ..Default::default() };
        assert!(m(128).is_loading() && m(128 | 64).is_loading() && !m(64).is_loading());
        assert!(m(64).is_ephemeral() && !m(128).is_ephemeral());
    }

    #[test]
    fn buttons_and_menus_parse_and_a_bad_shape_loses_nothing() {
        let m: Message = serde_json::from_str(
            r#"{"id":"5","flags":0,"components":[{"type":1,"components":[
              {"type":2,"style":1,"label":"Go","custom_id":"go","emoji":{"name":"x"}},
              {"type":2,"style":5,"label":"Docs","url":"https://e.com","disabled":null}]},
              {"type":1,"components":[{"type":3,"custom_id":"pick","min_values":1,"max_values":3,
                "options":[{"label":"A","value":"a","default":true},{"label":"B","value":"b","description":"second"}]}]},
              {"type":1,"components":[]}]}"#,
        )
        .unwrap();
        let rows: Vec<_> = m.component_rows().collect();
        assert_eq!(rows.len(), 2, "an empty row is not drawn");
        assert_eq!((rows[0].components[0].style, rows[0].components[0].custom_id.as_deref()), (1, Some("go")));
        assert!(!rows[0].components[1].disabled && rows[0].components[1].url.is_some());
        let menu = &rows[1].components[0];
        assert!(menu.kind == 3 && menu.options.len() == 2 && menu.options[0].default && menu.options[1].description.as_deref() == Some("second"));
        let m: Message = serde_json::from_str(r#"{"id":"5","components":"nope"}"#).unwrap();
        assert!(m.components.is_empty(), "a wrong shape is no components, not a lost message");
        let v2: Message = serde_json::from_str(r#"{"id":"5","flags":32768,"components":[{"type":1,"components":[{"type":2,"style":2}]}]}"#).unwrap();
        assert_eq!(v2.component_rows().count(), 0, "the newer layouts are not drawn as rows");
        let u: MessageUpdate = serde_json::from_str(r#"{"id":"5","channel_id":"2","components":[]}"#).unwrap();
        assert_eq!(u.components, Some(Vec::new()));
    }

    #[test]
    fn a_layout_message_has_its_texts_as_the_fallback() {
        let m = |json: &str, content: &str| -> Message { serde_json::from_str(&format!(r#"{{"id":"5","content":"{content}","flags":32768,"components":{json}}}"#)).unwrap() };
        let v2 = m(
            r#"[{"type":10,"content":"Title"},{"type":17,"components":[{"type":9,"components":[{"type":10,"content":"in a section"},{"type":10,"content":"  "}],"accessory":{"type":2,"label":"x","custom_id":"x"}},{"type":14},{"type":10,"content":"in a container"}]},{"type":1,"components":[{"type":2,"label":"Button","custom_id":"b"}]}]"#,
            "",
        );
        assert_eq!(v2.fallback_text(), "Title\nin a section\nin a container", "in order, no blank lines, no buttons");
        assert_eq!(m(r#"[{"type":10,"content":"ignored"}]"#, "own text").fallback_text(), "own text", "content wins");
        let classic: Message = serde_json::from_str(r#"{"id":"5","content":"","flags":0,"components":[{"type":10,"content":"x"}]}"#).unwrap();
        assert_eq!(classic.fallback_text(), "", "a classic message has no layout text");
        assert_eq!(m("[]", "").fallback_text(), "");
    }
}
