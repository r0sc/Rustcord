//! A server's own profile (the card people see when they find it): read it for the editor
//! (`GET /guilds/{g}/profile`) and save what changed (`PATCH /guilds/{g}/profile`, Manage Server).
//! One request per click; only the fields that changed go out.
// UNCONFIRMED: the PATCH route and its body come from the shape of the GET answer and the web
// client's field names; no request was captured. A 404 on the GET is taken as "no profile
// yet" and opens an empty editor.

use super::*;

/// The longest description and trait label Discord's editor takes.
pub const MAX_DESCRIPTION: usize = 300;
pub const MAX_LABEL: usize = 30;
/// The characters of a server tag.
pub const MAX_TAG: usize = 4;
/// Traits a profile may list.
pub const MAX_TRAITS: usize = 5;
/// Games a profile may list.
pub const MAX_GAMES: usize = 5;

/// One trait chip: an emoji and a short label.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Trait {
    /// A custom emoji's id; None for a unicode emoji (then `emoji_name` is the emoji).
    pub emoji_id: Option<Id>,
    pub emoji_name: Option<String>,
    pub emoji_animated: bool,
    pub label: String,
}

impl Trait {
    /// A trait with a unicode emoji.
    pub fn new(emoji: &str, label: &str) -> Trait {
        Trait { emoji_id: None, emoji_name: Some(emoji.trim().to_owned()), emoji_animated: false, label: label.trim().to_owned() }
    }

    /// Why this trait can't be saved, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        let emoji = self.emoji_name.as_deref().map_or("", str::trim);
        if emoji.is_empty() && self.emoji_id.is_none() {
            Some("Give every trait an emoji.")
        } else if emoji.chars().count() > 8 {
            Some("A trait takes one emoji.")
        } else if self.label.trim().is_empty() {
            Some("Give every trait a label.")
        } else if self.label.trim().chars().count() > MAX_LABEL {
            Some("A trait label can be at most 30 characters long.")
        } else {
            None
        }
    }
}

/// What the editor reads of the profile.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub description: Option<String>,
    /// "#rrggbb".
    pub brand_color_primary: Option<String>,
    #[serde(deserialize_with = "crate::model::null_default")]
    pub game_application_ids: Vec<Id>,
    #[serde(deserialize_with = "crate::model::null_default")]
    pub traits: Vec<Trait>,
    /// The server tag, its badge colours and the badge Discord drew from them
    /// (`clan-badges/{g}/{hash}.png`).
    pub tag: Option<String>,
    pub badge_color_primary: Option<String>,
    pub badge_color_secondary: Option<String>,
    pub badge_hash: Option<String>,
    /// Who may join: 1 public, 2 invite only, 3 apply to join (None = not sent).
    pub visibility: Option<u8>,
}

/// The fields of a save: None = unchanged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfilePatch {
    pub description: Option<String>,
    pub brand_color_primary: Option<String>,
    pub game_application_ids: Option<Vec<Id>>,
    pub traits: Option<Vec<Trait>>,
    pub tag: Option<String>,
    pub badge_color_primary: Option<String>,
    pub badge_color_secondary: Option<String>,
    /// Who may join (2 invite only, 3 apply to join), the Access page's mode.
    pub visibility: Option<u8>,
}

impl ProfilePatch {
    pub fn is_empty(&self) -> bool {
        *self == ProfilePatch::default()
    }

    /// Why this can't be saved, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if self.description.as_deref().is_some_and(|d| d.chars().count() > MAX_DESCRIPTION) {
            return Some("The description can be at most 300 characters long.");
        }
        if self.brand_color_primary.iter().chain(&self.badge_color_primary).chain(&self.badge_color_secondary).any(|c| !valid_hex(c)) {
            return Some("The colour must look like #3D6F8E.");
        }
        if let Some(t) = &self.tag
            && !t.trim().is_empty() // an empty tag takes the tag away
            && let Some(why) = tag_problem(t)
        {
            return Some(why);
        }
        if self.traits.as_ref().is_some_and(|t| t.len() > MAX_TRAITS) {
            return Some("A profile lists at most 5 traits.");
        }
        if self.game_application_ids.as_ref().is_some_and(|g| g.len() > MAX_GAMES) {
            return Some("A profile lists at most 5 games.");
        }
        self.traits.iter().flatten().find_map(Trait::problem)
    }

    /// The request body: changed fields only, traits numbered in their order.
    pub fn body(&self) -> Value {
        let mut m = Map::new();
        if let Some(d) = &self.description {
            m.insert("description".into(), json!(d.trim()));
        }
        if let Some(c) = &self.brand_color_primary {
            m.insert("brand_color_primary".into(), json!(c));
        }
        if let Some(g) = &self.game_application_ids {
            m.insert("game_application_ids".into(), json!(g));
        }
        if let Some(t) = self.tag.as_deref().map(str::trim) {
            m.insert("tag".into(), if t.is_empty() { Value::Null } else { json!(t) });
        }
        for (key, v) in [("badge_color_primary", &self.badge_color_primary), ("badge_color_secondary", &self.badge_color_secondary)] {
            if let Some(v) = v {
                m.insert(key.into(), json!(v.trim()));
            }
        }
        if let Some(v) = self.visibility {
            m.insert("visibility".into(), json!(v));
        }
        if let Some(t) = &self.traits {
            let list: Vec<Value> = t
                .iter()
                .enumerate()
                .map(|(i, t)| json!({ "emoji_id": t.emoji_id, "emoji_name": t.emoji_name, "emoji_animated": t.emoji_animated, "label": t.label.trim(), "position": i }))
                .collect();
            m.insert("traits".into(), Value::Array(list));
        }
        Value::Object(m)
    }
}

/// Why `tag` can't be a server tag, if it can't: 1 to 4 letters or numbers.
pub fn tag_problem(tag: &str) -> Option<&'static str> {
    let t = tag.trim();
    if t.is_empty() || t.chars().count() > MAX_TAG || !t.chars().all(char::is_alphanumeric) {
        Some("A tag has up to 4 letters or numbers.")
    } else {
        None
    }
}

/// "#rrggbb".
pub fn valid_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

impl ApiClient {
    /// `GET /guilds/{g}/profile` for the editor. 404 -> an empty profile (none yet).
    pub async fn edit_profile(&self, guild_id: Id) -> Result<Profile, ApiError> {
        let url = Self::url(&["guilds", &guild_id.to_string(), "profile"]);
        match self.send_coded(Method::GET, url, None, &[]).await {
            Ok(resp) => {
                let bytes = resp.bytes().await.map_err(net_err)?;
                serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(e.to_string()))
            }
            Err((ApiError::NotFound, _)) => Ok(Profile::default()),
            Err((e, _)) => Err(e),
        }
    }

    /// `PATCH /guilds/{g}/profile` with the changed fields.
    pub async fn save_profile(&self, guild_id: Id, patch: &ProfilePatch) -> Result<(), ApiError> {
        if let Some(why) = patch.problem() {
            return Err(text(why));
        }
        let url = Self::url(&["guilds", &guild_id.to_string(), "profile"]);
        self.admin(Method::PATCH, url, Some(patch.body()), &[]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_reads_the_documented_shape() {
        let p: Profile = serde_json::from_str(
            r##"{"id":"5","description":"Small, fast tools.","brand_color_primary":"#3d6f8e","game_application_ids":["1","2"],
            "traits":[{"emoji_id":null,"emoji_name":"🦀","emoji_animated":false,"label":"Rust","position":0}],"tag":"CRAB"}"##,
        )
        .unwrap();
        assert_eq!((p.description.as_deref(), p.brand_color_primary.as_deref(), p.game_application_ids.len()), (Some("Small, fast tools."), Some("#3d6f8e"), 2));
        assert_eq!(p.traits, vec![Trait::new("🦀", "Rust")]);
        let none: Profile = serde_json::from_str(r#"{"traits":null,"game_application_ids":null,"description":null}"#).unwrap();
        assert_eq!(none, Profile::default());
    }

    #[test]
    fn a_save_sends_only_what_changed_and_numbers_the_traits() {
        let patch = ProfilePatch { description: Some("  Hello  ".into()), traits: Some(vec![Trait::new("🦀", " Rust "), Trait::new("🎮", "Games")]), ..ProfilePatch::default() };
        let b = patch.body();
        assert_eq!(b["description"], "Hello");
        assert_eq!(b["traits"][1]["position"], 1);
        assert_eq!(b["traits"][0]["label"], "Rust");
        assert!(b.get("brand_color_primary").is_none() && b.get("game_application_ids").is_none());
        assert!(ProfilePatch::default().is_empty() && ProfilePatch::default().body().as_object().unwrap().is_empty());
    }

    #[test]
    fn what_cannot_be_saved_is_named() {
        let p = |f: fn(&mut ProfilePatch)| {
            let mut p = ProfilePatch::default();
            f(&mut p);
            p.problem()
        };
        assert_eq!(p(|p| p.description = Some("x".repeat(301))), Some("The description can be at most 300 characters long."));
        assert!(p(|p| p.brand_color_primary = Some("3d6f8e".into())).is_some());
        assert_eq!(p(|p| p.brand_color_primary = Some("#3D6F8E".into())), None);
        assert!(p(|p| p.traits = Some(vec![Trait::new("🦀", "Rust"); 6])).is_some());
        assert_eq!(p(|p| p.traits = Some(vec![Trait::new("", "Rust")])), Some("Give every trait an emoji."));
        assert_eq!(p(|p| p.traits = Some(vec![Trait::new("🦀", "  ")])), Some("Give every trait a label."));
        assert!(p(|p| p.traits = Some(vec![Trait::new("🦀", &"x".repeat(31))])).is_some());
        assert!(p(|p| p.game_application_ids = Some(vec![Id(1); 6])).is_some());
        assert_eq!(p(|p| p.tag = Some("CRAB".into())), None);
        assert!(p(|p| p.tag = Some("CRABS".into())).is_some() && p(|p| p.tag = Some("C-B".into())).is_some());
        assert!(p(|p| p.badge_color_secondary = Some("red".into())).is_some());
    }

    #[test]
    fn the_tag_and_badge_colours_go_out_trimmed_and_alone() {
        let patch = ProfilePatch { tag: Some(" CRAB ".into()), badge_color_primary: Some("#32a070".into()), ..ProfilePatch::default() };
        let b = patch.body();
        assert_eq!((b["tag"].as_str(), b["badge_color_primary"].as_str()), (Some("CRAB"), Some("#32a070")));
        assert_eq!(b.as_object().unwrap().len(), 2);
    }

    #[test]
    fn the_join_mode_is_its_own_field() {
        let p: Profile = serde_json::from_str(r#"{"visibility":3}"#).unwrap();
        assert_eq!(p.visibility, Some(3));
        let b = ProfilePatch { visibility: Some(2), ..ProfilePatch::default() }.body();
        assert_eq!(b, json!({ "visibility": 2 }));
    }

    #[test]
    fn an_empty_tag_takes_the_tag_away() {
        let patch = ProfilePatch { tag: Some("  ".into()), ..ProfilePatch::default() };
        assert_eq!(patch.problem(), None);
        assert!(patch.body()["tag"].is_null());
    }
}
