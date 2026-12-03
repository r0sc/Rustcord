//! Op 3 (presence) payload and the pacing of Spotify changes; split out of conn.rs.

use super::conn::PRESENCE_DEBOUNCE;
#[cfg(test)]
use crate::model::Id;
use crate::model::{ConnectedAccount, CustomStatus, UserStatus};
use serde_json::json;
use tokio::time::Instant;

/// Op 3 (FEATURES_NOTES §1.3). It replaces the session's activity list, so the custom status
/// (type 4), a game's own presence over the local pipe (RPC_DESIGN §3), my detected game (type 0,
/// like the official client's: name, application id, start time) and Rustcord's own presence
/// (type 0, left out while Invisible) go along, in that order. The game's join secret goes out
/// only here. `since` = when idle started (unix ms), else 0.
#[allow(clippy::too_many_arguments)] // one op 3 is built from each of my activity sources
pub(super) fn presence_payload(
    status: UserStatus,
    afk: bool,
    custom: Option<&CustomStatus>,
    hang: Option<&crate::activity::hang::Hang>,
    rpc: Option<&crate::rpc::Presence>,
    game: Option<&crate::activity::GameActivity>,
    app: Option<&crate::activity::AppActivity>,
    spotify: Option<&serde_json::Value>,
    now_ms: u64,
) -> String {
    let activities: Vec<serde_json::Value> = custom
        .map(|c| {
            let mut a = json!({"type": 4, "name": "Custom Status"});
            if let Some(text) = &c.text {
                a["state"] = json!(text);
            }
            if let Some(e) = &c.emoji {
                a["emoji"] = match e.id {
                    Some(id) => json!({"id": id, "name": e.name, "animated": e.animated}),
                    None => json!({"name": e.name}),
                };
            }
            a
        })
        .into_iter()
        .chain(hang.filter(|_| status != UserStatus::Invisible).map(crate::activity::hang::Hang::activity_json))
        .chain(spotify.filter(|_| status != UserStatus::Invisible).cloned())
        .chain(rpc.map(crate::rpc::Presence::op3))
        .chain(game.map(|g| {
            let mut a = json!({"type": 0, "name": g.name, "timestamps": {"start": g.start_ms}});
            if let Some(id) = g.application_id {
                a["application_id"] = json!(id);
            }
            a
        }))
        .chain(app.filter(|_| status != UserStatus::Invisible).map(|g| {
            let mut a = json!({
                "type": 0,
                "name": crate::config::APP_NAME,
                "details": crate::activity::APP_DETAILS,
                "state": format!("Version {}", env!("CARGO_PKG_VERSION")),
                "timestamps": {"start": g.start_ms},
            });
            // Buttons need the application: others' clients fetch the link by its id.
            if let Some(id) = g.application_id {
                a["application_id"] = json!(id);
                a["buttons"] = json!([crate::activity::APP_BUTTON.0]);
                a["metadata"] = json!({"button_urls": [crate::activity::APP_BUTTON.1]});
            }
            a
        }))
        .collect();
    let since = if status == UserStatus::Idle { now_ms } else { 0 };
    json!({"op": 3, "d": {"status": status.as_str(), "since": since, "activities": activities, "afk": afk}}).to_string()
}

/// When a Spotify change may go out: the debounce after `now`, and never sooner than
/// `MIN_PRESENCE_GAP` after the last Spotify change that went out.
pub(super) fn spotify_due(sent_at: Option<Instant>, now: Instant) -> Instant {
    sent_at.map_or(now, |at| at + crate::now_playing::spotify::MIN_PRESENCE_GAP).max(now + PRESENCE_DEBOUNCE)
}

/// READY's `connected_accounts`: my own connections, which the Spotify manager goes by instead of
/// asking Discord. None when READY has no such field (or it is unreadable): the list is then
/// not known, and the manager reads it once.
pub(super) fn ready_connections(bytes: &[u8]) -> Option<Vec<ConnectedAccount>> {
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Ready {
        connected_accounts: Option<Vec<ConnectedAccount>>,
    }
    super::normalize::data::<Ready>(bytes).ok().and_then(|r| r.connected_accounts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn spotify_changes_go_out_at_most_every_twelve_seconds() {
        let now = Instant::now();
        assert_eq!(spotify_due(None, now), now + PRESENCE_DEBOUNCE, "the first one: after the debounce");
        let sent = now - Duration::from_secs(3);
        assert_eq!(spotify_due(Some(sent), now), sent + Duration::from_secs(12), "3 s after the last: wait for the rest of the 12");
        assert_eq!(spotify_due(Some(now - Duration::from_secs(60)), now), now + PRESENCE_DEBOUNCE, "long ago: the debounce only");
    }

    #[test]
    fn a_hang_status_goes_after_the_custom_status_and_never_while_invisible() {
        use crate::activity::hang::{Hang, Preset};
        let v = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
        let custom = CustomStatus { text: Some("brb".into()), emoji: None };
        let hang = Hang::preset(Preset::Gaming);
        let list = v(presence_payload(UserStatus::Online, false, Some(&custom), Some(&hang), None, None, None, None, 5))["d"]["activities"].clone();
        assert_eq!(list, json!([{"type":4,"name":"Custom Status","state":"brb"}, {"type":6,"name":"Hang Status","state":"Gaming","emoji":{"name":"🎮"}}]));
        let hidden = v(presence_payload(UserStatus::Invisible, false, None, Some(&hang), None, None, None, None, 5))["d"]["activities"].clone();
        assert_eq!(hidden, json!([]));
    }

    #[test]
    fn presence_payloads() {
        let v = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
        let custom = CustomStatus { text: Some("brb".into()), emoji: Some(crate::model::Emoji { name: Some("🍕".into()), ..Default::default() }) };
        assert_eq!(
            v(presence_payload(UserStatus::Dnd, false, Some(&custom), None, None, None, None, None, 5)),
            json!({"op":3,"d":{"status":"dnd","since":0,"afk":false,"activities":[
                {"type":4,"name":"Custom Status","state":"brb","emoji":{"name":"🍕"}}]}})
        );
        let custom = CustomStatus { text: None, emoji: Some(crate::model::Emoji { id: Some(Id(9)), name: Some("pepe".into()), animated: true }) };
        let idle = v(presence_payload(UserStatus::Idle, true, Some(&custom), None, None, None, None, None, 1_700_000_000_000));
        assert_eq!((&idle["d"]["since"], &idle["d"]["status"], &idle["d"]["afk"]), (&json!(1_700_000_000_000u64), &json!("idle"), &json!(true)));
        assert_eq!(idle["d"]["activities"][0], json!({"type":4,"name":"Custom Status","emoji":{"id":"9","name":"pepe","animated":true}}));
        assert_eq!(v(presence_payload(UserStatus::Invisible, false, None, None, None, None, None, None, 5))["d"]["activities"], json!([]));
        // My game goes next to the custom status, which it never replaces.
        let game = crate::activity::GameActivity { name: "Factorio".into(), application_id: Some(Id(427520)), start_ms: 1_700_000_000_000 };
        let custom = CustomStatus { text: Some("brb".into()), emoji: None };
        assert_eq!(
            v(presence_payload(UserStatus::Online, false, Some(&custom), None, None, Some(&game), None, None, 5))["d"]["activities"],
            json!([{"type":4,"name":"Custom Status","state":"brb"},
                   {"type":0,"name":"Factorio","application_id":"427520","timestamps":{"start":1_700_000_000_000u64}}])
        );
        let added = crate::activity::GameActivity { application_id: None, ..game.clone() };
        assert_eq!(v(presence_payload(UserStatus::Dnd, false, None, None, None, Some(&added), None, None, 5))["d"]["activities"], json!([{"type":0,"name":"Factorio","timestamps":{"start":1_700_000_000_000u64}}]));
        // Rustcord's own presence comes last, with fixed texts; the Application ID only when set; never while invisible.
        let app = crate::activity::AppActivity { application_id: None, start_ms: 1_700_000_001_000 };
        let own = json!({"type":0,"name":"Rustcord","details":"Third-party client, built in Rust","state":concat!("Version ", env!("CARGO_PKG_VERSION")),"timestamps":{"start":1_700_000_001_000u64}});
        let list = v(presence_payload(UserStatus::Online, false, Some(&custom), None, None, Some(&game), Some(&app), None, 5))["d"]["activities"].clone();
        assert_eq!((list[0]["type"].clone(), list[1]["name"].clone(), list[2].clone()), (json!(4), json!("Factorio"), own.clone()));
        let with_id = crate::activity::AppActivity { application_id: Some(Id(123456789012345678)), ..app.clone() };
        let own_with_id = v(presence_payload(UserStatus::Idle, false, None, None, None, None, Some(&with_id), None, 5))["d"]["activities"][0].clone();
        assert_eq!(
            [&own_with_id["application_id"], &own_with_id["buttons"], &own_with_id["metadata"]],
            [&json!("123456789012345678"), &json!(["Get Rustcord"]), &json!({"button_urls": ["https://getrustcord.netlify.app/"]})],
            "the button goes along with an application id only (own above has none)"
        );
        assert_eq!(v(presence_payload(UserStatus::Invisible, false, None, None, None, Some(&game), Some(&app), None, 5))["d"]["activities"].as_array().map(Vec::len), Some(1));
        // A game's own presence: after the custom status, before my detected game and Rustcord's; its join secret goes out only here.
        let rpc = crate::rpc::test_presence(Id(77), "Halo", json!({"state":"In a match","party":{"id":"p1","size":[1,4]},"secrets":{"join":"j-1"}}));
        let list = v(presence_payload(UserStatus::Online, false, Some(&custom), None, Some(&rpc), Some(&game), Some(&app), None, 5))["d"]["activities"].clone();
        assert_eq!(list.as_array().map(Vec::len), Some(4));
        assert_eq!((&list[0]["type"], &list[1]["name"], &list[1]["secrets"], &list[1]["flags"], &list[2]["name"], &list[3]["name"]), (&json!(4), &json!("Halo"), &json!({"join":"j-1"}), &json!(2), &json!("Factorio"), &json!("Rustcord")));
        assert!(!format!("{rpc:?}").contains("j-1"));

        // My Spotify song comes right after the custom status, and never goes out while invisible.
        let song = json!({"type":2,"name":"Spotify","details":"Borrow Checker Blues","sync_id":"4uLU6hMCjMI75M1A2tKUQC"});
        let list = v(presence_payload(UserStatus::Online, false, Some(&custom), None, None, Some(&game), None, Some(&song), 5))["d"]["activities"].clone();
        assert_eq!((&list[0]["type"], &list[1], &list[2]["name"]), (&json!(4), &song, &json!("Factorio")));
        assert_eq!(v(presence_payload(UserStatus::Invisible, false, None, None, None, None, None, Some(&song), 5))["d"]["activities"], json!([]));
    }

    #[test]
    fn ready_carries_my_connections() {
        let list = ready_connections(br#"{"op":0,"t":"READY","s":1,"d":{"user":{"id":"1"},"connected_accounts":[
            {"type":"github","id":"g","name":"ferris","verified":true},
            {"type":"spotify","id":"s1","name":"Ferris","show_activity":true,"visibility":1}]}}"#).unwrap();
        assert_eq!(list.iter().map(|c| (c.kind.as_str(), c.show_activity)).collect::<Vec<_>>(), [("github", None), ("spotify", Some(true))]);
        assert!(ready_connections(br#"{"op":0,"d":{"connected_accounts":[]}}"#).is_some_and(|l| l.is_empty()), "an empty list is known");
        assert!(ready_connections(br#"{"op":0,"d":{"user":{"id":"1"}}}"#).is_none(), "absent: not known");
        assert!(ready_connections(br#"{"op":0,"d":{"connected_accounts":null}}"#).is_none(), "null");
        assert!(ready_connections(b"not json").is_none());
    }
}
