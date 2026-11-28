//! Scheduled events: `GET /guilds/{g}/scheduled-events`, my interest in one, and creating, editing,
//! starting, ending and cancelling them. Every request is one user click (the Events entry
//! opening, a button in the dialog). Writes show through GUILD_SCHEDULED_EVENT_*.

use super::{ApiClient, ApiError, text};
use crate::model::{Id, Recurrence, ScheduledEvent, event_entity};
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The longest cover file Rustcord reads (it is shrunk before it is sent).
const MAX_COVER_FILE: u64 = 10 * 1024 * 1024;
/// A cover larger than this is scaled down to fit.
const COVER_MAX: (u32, u32) = (1920, 1080);

/// What a save does to the cover image.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Cover {
    #[default]
    Keep,
    Remove,
    /// A picture the user picked.
    Set(PathBuf),
}

/// What the event dialog sends: everything the form holds.
#[derive(Debug, Clone)]
pub struct EventDraft {
    pub name: String,
    pub description: String,
    /// `event_entity`: stage, voice or somewhere else.
    pub kind: u8,
    pub channel_id: Option<Id>,
    pub location: String,
    pub start: DateTime<Utc>,
    pub end: Option<DateTime<Utc>>,
    pub repeat: Option<Recurrence>,
    pub cover: Cover,
}

/// Error codes of these routes in plain words.
fn event_error(e: ApiError, code: Option<u64>) -> ApiError {
    match code {
        Some(10070) => text("That event no longer exists."),
        Some(30038) => text("This server has reached its limit of 100 scheduled events."),
        _ => e,
    }
}

fn events_url(guild_id: Id, tail: &[&str]) -> reqwest::Url {
    let g = guild_id.to_string();
    let mut parts = vec!["guilds", g.as_str(), "scheduled-events"];
    parts.extend_from_slice(tail);
    ApiClient::url(&parts)
}

impl ApiClient {
    /// The server's scheduled events with their interested counts, as the Events entry lists them.
    pub async fn scheduled_events(&self, guild_id: Id) -> Result<Vec<ScheduledEvent>, ApiError> {
        let mut url = events_url(guild_id, &[]);
        url.query_pairs_mut().append_pair("with_user_count", "true");
        let bytes = self.event_send(Method::GET, url, None).await?.bytes().await.map_err(super::net_err)?;
        let mut list: Vec<ScheduledEvent> = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
        for e in &mut list {
            e.guild_id = guild_id;
        }
        Ok(list)
    }

    /// `PUT` or `DELETE /guilds/{g}/scheduled-events/{e}/users/@me`: Interested on or off.
    pub async fn event_interest(&self, guild_id: Id, event_id: Id, on: bool) -> Result<(), ApiError> {
        let url = events_url(guild_id, &[&event_id.to_string(), "users", "@me"]);
        let (method, body) = if on { (Method::PUT, Some(json!({}))) } else { (Method::DELETE, None) };
        self.event_send(method, url, body).await.map(drop)
    }

    /// `POST /guilds/{g}/scheduled-events` (`old` None: a new event) or `PATCH .../{e}` with only what
    /// differs from `old`. A cover the user picked is shrunk and sent with it. Answers with the event.
    pub async fn save_event(&self, guild_id: Id, old: Option<&ScheduledEvent>, draft: &EventDraft) -> Result<ScheduledEvent, ApiError> {
        let mut body = event_body(draft, old.is_none(), Utc::now())?;
        if let Some(old) = old {
            only_changes(&mut body, old);
        }
        match &draft.cover {
            Cover::Keep => {}
            Cover::Remove => body["image"] = Value::Null,
            Cover::Set(path) => body["image"] = cover_data_uri(path.clone()).await?.into(),
        }
        let (method, url) = match old {
            None => (Method::POST, events_url(guild_id, &[])),
            Some(e) => (Method::PATCH, events_url(guild_id, &[&e.id.to_string()])),
        };
        let bytes = self.event_send(method, url, Some(body)).await?.bytes().await.map_err(super::net_err)?;
        let mut ev: ScheduledEvent = serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))?;
        ev.guild_id = guild_id;
        Ok(ev)
    }

    /// `PATCH .../{e} {"status": 2 | 3}`: start a scheduled event, end a running one.
    pub async fn set_event_status(&self, guild_id: Id, event_id: Id, status: u8) -> Result<(), ApiError> {
        let url = events_url(guild_id, &[&event_id.to_string()]);
        self.event_send(Method::PATCH, url, Some(json!({ "status": status }))).await.map(drop)
    }

    /// `DELETE .../{e}`: cancel an event.
    pub async fn cancel_event(&self, guild_id: Id, event_id: Id) -> Result<(), ApiError> {
        self.event_send(Method::DELETE, events_url(guild_id, &[&event_id.to_string()]), None).await.map(drop)
    }

    async fn event_send(&self, method: Method, url: reqwest::Url, body: Option<Value>) -> Result<reqwest::Response, ApiError> {
        self.send_coded(method, url, body, &[]).await.map_err(|(e, code)| event_error(e, code))
    }
}

/// Whether a form is worth sending (the checks of `event_body`), as the text to show.
pub fn check_draft(d: &EventDraft, creating: bool, now: DateTime<Utc>) -> Result<(), String> {
    event_body(d, creating, now).map(drop).map_err(|e| e.to_string())
}

/// The request body of an event form; `creating` leaves out what is empty, an edit sends it as
/// null so it is cleared. The checks are Discord's own limits.
fn event_body(d: &EventDraft, creating: bool, now: DateTime<Utc>) -> Result<Value, ApiError> {
    let name = d.name.trim();
    if !(1..=100).contains(&name.chars().count()) {
        return Err(text("Give the event a name (at most 100 characters)."));
    }
    let description = d.description.trim();
    if description.chars().count() > 1000 {
        return Err(text("The description can be at most 1000 characters."));
    }
    let location = d.location.trim();
    match d.kind {
        event_entity::STAGE | event_entity::VOICE if d.channel_id.is_none() => return Err(text("Pick the channel the event takes place in.")),
        event_entity::STAGE | event_entity::VOICE => {}
        event_entity::EXTERNAL if !(1..=100).contains(&location.chars().count()) => return Err(text("Say where the event takes place (at most 100 characters).")),
        event_entity::EXTERNAL if d.end.is_none() => return Err(text("An event somewhere else needs an end time.")),
        event_entity::EXTERNAL => {}
        _ => return Err(text("That kind of event can't be made here.")),
    }
    if d.end.is_some_and(|end| end <= d.start) {
        return Err(text("The event has to end after it starts."));
    }
    if creating && d.start <= now {
        return Err(text("The event has to start in the future."));
    }
    let time = |t: DateTime<Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut body = json!({ "name": name, "privacy_level": 2, "entity_type": d.kind, "scheduled_start_time": time(d.start) });
    let external = d.kind == event_entity::EXTERNAL;
    let mut put = |key: &str, value: Option<Value>| match value {
        Some(v) => body[key] = v,
        None if !creating => body[key] = Value::Null,
        None => {}
    };
    put("channel_id", (!external).then(|| json!(d.channel_id)));
    put("entity_metadata", external.then(|| json!({ "location": location })));
    put("scheduled_end_time", d.end.map(|e| json!(time(e))));
    put("description", (!description.is_empty()).then(|| json!(description)));
    put("recurrence_rule", d.repeat.as_ref().and_then(|r| serde_json::to_value(r).ok()));
    Ok(body)
}

/// Takes out of an edit what `old` already has: a running or late event keeps its past start, and
/// Discord has less to refuse. A new kind of event keeps its end (somewhere else needs one).
fn only_changes(body: &mut Value, old: &ScheduledEvent) {
    let time = |t: Option<DateTime<Utc>>| t.map_or(Value::Null, |t| json!(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
    let text = |t: Option<&str>| t.map(str::trim).filter(|t| !t.is_empty()).map_or(Value::Null, |t| json!(t));
    let kind_changed = body["entity_type"] != json!(old.entity_type);
    let same = [
        ("entity_type", json!(old.entity_type)),
        ("privacy_level", json!(2)),
        ("name", json!(old.name.trim())),
        ("scheduled_start_time", time(old.start())),
        ("scheduled_end_time", time(old.end())),
        ("channel_id", old.channel_id.map_or(Value::Null, |c| json!(c))),
        ("entity_metadata", old.location().map_or(Value::Null, |l| json!({ "location": l.trim() }))),
        ("description", text(old.description.as_deref())),
        ("recurrence_rule", old.recurrence_rule.as_ref().and_then(|r| serde_json::to_value(r).ok()).unwrap_or(Value::Null)),
    ];
    for (key, was) in same {
        if body[key] == was && !(kind_changed && key == "scheduled_end_time") {
            body.as_object_mut().map(|o| o.remove(key));
        }
    }
}

/// A picked picture as a data URI: read (at most 10 MB), scaled to fit 1920 x 1080, JPEG, or PNG
/// when it has transparency.
async fn cover_data_uri(path: PathBuf) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&path).map_err(|_| text("Could not open that file."))?;
        if !meta.is_file() {
            return Err(text("That is not a file."));
        }
        if meta.len() > MAX_COVER_FILE {
            return Err(text("That image is too large (over 10 MB)."));
        }
        cover_from_bytes(&std::fs::read(&path).map_err(|_| text("Could not read that file."))?)
    })
    .await
    .map_err(|_| text("Reading the image failed."))?
}

fn cover_from_bytes(bytes: &[u8]) -> Result<String, ApiError> {
    use base64::Engine as _;
    let not_image = || text("That file is not an image Rustcord can read (PNG, JPEG, GIF, WebP).");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| not_image())?;
    let mut limits = image::Limits::default(); // non_exhaustive: start from default
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let mut img = reader.decode().map_err(|_| not_image())?;
    if img.width() > COVER_MAX.0 || img.height() > COVER_MAX.1 {
        img = img.resize(COVER_MAX.0, COVER_MAX.1, image::imageops::FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    // JPEG has no alpha: an opaque picture goes through RGB8.
    let mime = if img.color().has_alpha() {
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map(|()| "png")
    } else {
        image::DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).map(|()| "jpeg")
    }
    .map_err(|_| text("Could not convert the image."))?;
    Ok(format!("data:image/{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 5, h, 0, 0).unwrap()
    }

    fn draft() -> EventDraft {
        EventDraft {
            name: " Game night ".into(),
            description: String::new(),
            kind: event_entity::VOICE,
            channel_id: Some(Id(20)),
            location: String::new(),
            start: at(19),
            end: None,
            repeat: None,
            cover: Cover::Keep,
        }
    }

    fn msg<T: std::fmt::Debug>(r: Result<T, ApiError>) -> String {
        match r {
            Err(ApiError::Http { message, .. }) => message,
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn the_routes_name_the_server_and_the_event() {
        assert_eq!(events_url(Id(1), &[]).path(), "/api/v9/guilds/1/scheduled-events");
        assert_eq!(events_url(Id(1), &["5", "users", "@me"]).path(), "/api/v9/guilds/1/scheduled-events/5/users/@me");
    }

    #[test]
    fn two_codes_get_their_own_words() {
        let e = || ApiError::Http { status: 400, message: "x".into() };
        assert!(matches!(event_error(e(), Some(30038)), ApiError::Http { message, .. } if message.contains("limit of 100")));
        assert!(matches!(event_error(e(), Some(10070)), ApiError::Http { message, .. } if message.contains("no longer exists")));
        assert!(matches!(event_error(e(), None), ApiError::Http { message, .. } if message == "x"));
    }

    #[test]
    fn a_new_voice_event_sends_only_what_is_set() {
        let b = event_body(&draft(), true, at(9)).unwrap();
        assert_eq!((b["name"].as_str(), b["entity_type"].as_u64(), b["channel_id"].as_str(), b["privacy_level"].as_u64()), (Some("Game night"), Some(2), Some("20"), Some(2)));
        assert_eq!(b["scheduled_start_time"], "2026-12-05T19:00:00Z");
        for left_out in ["description", "scheduled_end_time", "recurrence_rule", "entity_metadata", "image"] {
            assert!(b.get(left_out).is_none(), "{left_out}");
        }
    }

    #[test]
    fn an_edit_clears_what_was_emptied() {
        let b = event_body(&draft(), false, at(9)).unwrap();
        for cleared in ["description", "scheduled_end_time", "recurrence_rule", "entity_metadata"] {
            assert!(b[cleared].is_null() && b.get(cleared).is_some(), "{cleared}");
        }
        // An edit may keep a start that has passed (a late event being renamed).
        assert!(event_body(&draft(), false, at(23)).is_ok());
    }

    #[test]
    fn an_edit_sends_only_what_changed() {
        let old = ScheduledEvent {
            id: Id(5),
            name: "Game night".into(),
            entity_type: event_entity::VOICE,
            channel_id: Some(Id(20)),
            scheduled_start_time: at(19).to_rfc3339(),
            ..Default::default()
        };
        let mut b = event_body(&draft(), false, at(23)).unwrap();
        only_changes(&mut b, &old);
        assert_eq!(b, json!({}), "a late event nobody changed sends nothing");
        let mut b = event_body(&EventDraft { name: "Board games".into(), description: "Snacks".into(), ..draft() }, false, at(23)).unwrap();
        only_changes(&mut b, &old);
        assert_eq!(b, json!({ "name": "Board games", "description": "Snacks" }));
        let mut b = event_body(&EventDraft { start: at(20), ..draft() }, false, at(9)).unwrap();
        only_changes(&mut b, &old);
        assert_eq!(b, json!({ "scheduled_start_time": "2026-12-05T20:00:00Z" }));
    }

    #[test]
    fn an_event_somewhere_else_needs_a_place_and_an_end() {
        let ext = EventDraft { kind: event_entity::EXTERNAL, channel_id: None, location: " Town hall ".into(), end: Some(at(21)), ..draft() };
        let b = event_body(&ext, true, at(9)).unwrap();
        assert_eq!((b["entity_metadata"]["location"].as_str(), b["scheduled_end_time"].as_str()), (Some("Town hall"), Some("2026-12-05T21:00:00Z")));
        assert!(b.get("channel_id").is_none());
        assert!(event_body(&ext, false, at(9)).unwrap()["channel_id"].is_null(), "an edit to somewhere else drops the channel");
        assert!(msg(event_body(&EventDraft { location: "  ".into(), ..ext.clone() }, true, at(9))).contains("where"));
        assert!(msg(event_body(&EventDraft { end: None, ..ext }, true, at(9))).contains("end time"));
    }

    #[test]
    fn the_limits_are_checked_before_anything_is_sent() {
        assert!(msg(event_body(&EventDraft { name: "  ".into(), ..draft() }, true, at(9))).contains("name"));
        assert!(msg(event_body(&EventDraft { name: "x".repeat(101), ..draft() }, true, at(9))).contains("name"));
        assert!(msg(event_body(&EventDraft { description: "x".repeat(1001), ..draft() }, true, at(9))).contains("1000"));
        assert!(msg(event_body(&EventDraft { channel_id: None, ..draft() }, true, at(9))).contains("channel"));
        assert!(msg(event_body(&draft(), true, at(20))).contains("future"));
        assert!(msg(event_body(&EventDraft { end: Some(at(19)), ..draft() }, true, at(9))).contains("end after"));
        assert!(msg(event_body(&EventDraft { kind: 9, ..draft() }, true, at(9))).contains("kind"));
    }

    #[test]
    fn a_repeat_rule_and_a_description_go_along() {
        let rule = crate::model::Repeat::Weekly.rule(chrono::Local.with_ymd_and_hms(2026, 12, 5, 19, 0, 0).unwrap());
        let b = event_body(&EventDraft { repeat: rule, description: " Bring snacks ".into(), end: Some(at(21)), ..draft() }, true, at(9)).unwrap();
        assert_eq!((b["recurrence_rule"]["frequency"].as_u64(), b["description"].as_str()), (Some(2), Some("Bring snacks")));
    }

    #[test]
    fn a_cover_is_shrunk_and_sent_as_jpeg_or_png() {
        let png = |img: image::DynamicImage| {
            let mut out = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        let uri = cover_from_bytes(&png(image::DynamicImage::new_rgb8(2400, 1200))).unwrap();
        assert!(uri.starts_with("data:image/jpeg;base64,/9j/"), "{}", &uri[..40]);
        let transparent = cover_from_bytes(&png(image::DynamicImage::new_rgba8(4, 4))).unwrap();
        assert!(transparent.starts_with("data:image/png;base64,iVBOR"));
        assert!(msg(cover_from_bytes(b"not an image")).contains("not an image"));
    }
}
