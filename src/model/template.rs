//! A server template as the Add a server dialog previews it (`GET /guilds/templates/{code}`): its
//! name, description, how often it was used, who made it and the channels and roles it sets up.
//! The template a server offers in its own settings stays in `api::guild_admin`.

use super::{null_default, Id, User};
use serde::Deserialize;

/// One channel line of the preview, in the order the new server shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateChannel {
    pub name: String,
    /// 0 text, 2 voice, 4 category (others as Discord numbers them).
    pub kind: u8,
    /// Sits under a category.
    pub nested: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplatePreview {
    pub code: String,
    pub name: String,
    pub description: Option<String>,
    pub usage_count: u32,
    /// The creator's display name.
    pub creator: Option<String>,
    /// Roles it creates (the @everyone role not counted).
    pub roles: usize,
    pub channels: Vec<TemplateChannel>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wire {
    code: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
    description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    usage_count: u32,
    creator: Option<User>,
    serialized_source_guild: Source,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Source {
    #[serde(deserialize_with = "null_default")]
    roles: Vec<RoleWire>,
    #[serde(deserialize_with = "null_default")]
    channels: Vec<ChannelWire>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RoleWire {
    #[serde(deserialize_with = "null_default")]
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ChannelWire {
    id: Id,
    #[serde(rename = "type", deserialize_with = "null_default")]
    kind: u8,
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    position: i64,
    parent_id: Option<Id>,
}

impl TemplatePreview {
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let w: Wire = serde_json::from_slice(bytes)?;
        Ok(Self {
            code: w.code,
            name: w.name,
            description: w.description.map(|d| d.trim().to_owned()).filter(|d| !d.is_empty()),
            usage_count: w.usage_count,
            creator: w.creator.map(|u| u.display_name().to_owned()),
            roles: w.serialized_source_guild.roles.iter().filter(|r| r.name != "@everyone").count(),
            channels: outline(w.serialized_source_guild.channels),
        })
    }

    pub fn text_channels(&self) -> usize {
        self.channels.iter().filter(|c| !matches!(c.kind, 2 | 4 | 13)).count()
    }

    pub fn voice_channels(&self) -> usize {
        self.channels.iter().filter(|c| matches!(c.kind, 2 | 13)).count()
    }
}

/// Channels without a category first, then each category with its channels, all by position.
fn outline(mut all: Vec<ChannelWire>) -> Vec<TemplateChannel> {
    all.sort_by_key(|c| c.position);
    let line = |c: &ChannelWire, nested| TemplateChannel { name: c.name.clone(), kind: c.kind, nested };
    let categories: Vec<Id> = all.iter().filter(|c| c.kind == 4).map(|c| c.id).collect();
    let under = |c: &&ChannelWire| c.kind != 4 && c.parent_id.is_some_and(|p| categories.contains(&p));
    let mut out: Vec<TemplateChannel> = all.iter().filter(|c| c.kind != 4 && !under(c)).map(|c| line(c, false)).collect();
    for cat in all.iter().filter(|c| c.kind == 4) {
        out.push(line(cat, false));
        out.extend(all.iter().filter(|c| under(c) && c.parent_id == Some(cat.id)).map(|c| line(c, true)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &[u8] = br#"{"code":"hzmaFmdU","name":"Study group","description":" Notes and calls ","usage_count":1204,
        "creator":{"id":"5","username":"ana","global_name":"Ana"},"source_guild_id":"9",
        "serialized_source_guild":{"name":"Study group",
          "roles":[{"id":"0","name":"@everyone"},{"id":"1","name":"Tutor"}],
          "channels":[
            {"id":"3","type":0,"name":"general-chat","position":2,"parent_id":"1"},
            {"id":"1","type":4,"name":"Text channels","position":0,"parent_id":null},
            {"id":"2","type":4,"name":"Voice channels","position":1,"parent_id":null},
            {"id":"4","type":2,"name":"Room one","position":3,"parent_id":"2"},
            {"id":"5","type":0,"name":"welcome","position":0,"parent_id":null}]}}"#;

    #[test]
    fn the_preview_reads_the_template_and_orders_its_channels() {
        let p = TemplatePreview::parse(SAMPLE).unwrap();
        assert_eq!((p.code.as_str(), p.name.as_str(), p.description.as_deref(), p.usage_count), ("hzmaFmdU", "Study group", Some("Notes and calls"), 1204));
        assert_eq!((p.creator.as_deref(), p.roles, p.text_channels(), p.voice_channels()), (Some("Ana"), 1, 2, 1));
        let names: Vec<(&str, bool)> = p.channels.iter().map(|c| (c.name.as_str(), c.nested)).collect();
        assert_eq!(names, [("welcome", false), ("Text channels", false), ("general-chat", true), ("Voice channels", false), ("Room one", true)]);
    }

    #[test]
    fn a_bare_answer_is_an_empty_preview() {
        let p = TemplatePreview::parse(b"{}").unwrap();
        assert_eq!((p.name.as_str(), p.roles, p.channels.len(), p.description), ("", 0, 0, None));
        assert!(TemplatePreview::parse(b"nope").is_err());
    }
}
