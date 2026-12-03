//! Creating a server from a template (servers-001): the template link or code the user typed, its
//! preview (`GET /guilds/templates/{code}`, only on the user's Continue click) and the server
//! made from it (`POST /guilds/templates/{code}`, only on their Create click).

use super::*;
use crate::model::TemplatePreview;

const INVALID_TEMPLATE: &str = "This template is invalid or has expired.";

/// The code of a template link (`discord.new/CODE`, `discord.com/template/CODE`,
/// `discordapp.com/template/CODE`, with or without `https://` / `www.`) or a bare code; None for
/// anything else.
pub fn template_code(text: &str) -> Option<&str> {
    let t = text.trim();
    let rest = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let code = match ["discord.new/", "discord.com/template/", "discordapp.com/template/"].iter().find_map(|p| rest.strip_prefix(p)) {
        Some(path) => &path[..path.find(['/', '?', '#']).unwrap_or(path.len())],
        None if t.contains(['/', ':', '.', ' ']) => return None,
        None => t,
    };
    valid_template(code).then_some(code)
}

fn valid_template(code: &str) -> bool {
    (2..=64).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn template_path(code: &str) -> Result<Url, ApiError> {
    if valid_template(code) { Ok(ApiClient::url(&["guilds", "templates", code])) } else { Err(local(INVALID_TEMPLATE)) }
}

fn template_readable(e: (ApiError, Option<u64>)) -> ApiError {
    match e {
        (ApiError::NotFound, _) | (_, Some(10057)) => local(INVALID_TEMPLATE),
        e => readable(e),
    }
}

impl ApiClient {
    /// `GET /guilds/templates/{code}`; 404 / 10057 -> "This template is invalid or has expired."
    pub async fn resolve_template(&self, code: &str) -> Result<TemplatePreview, ApiError> {
        let resp = self.send_coded(Method::GET, template_path(code)?, None, &[]).await.map_err(template_readable)?;
        let bytes = resp.bytes().await.map_err(net_err)?;
        TemplatePreview::parse(&bytes).map_err(|e| ApiError::Decode(e.to_string()))
    }

    /// `POST /guilds/templates/{code} {"name","icon": data URI | null}` (name 2-100) -> the new
    /// guild's id; GUILD_CREATE follows. 30001 -> readable text.
    pub async fn create_guild_from_template(&self, code: &str, name: &str, icon: Option<PathBuf>) -> Result<Id, ApiError> {
        let name = guild_name(name)?;
        let icon = match icon {
            Some(path) => Some(image_data_uri(path, ImageKind::GuildIcon).await?),
            None => None,
        };
        let body = json!({ "name": name, "icon": icon });
        id_of(self.send_coded(Method::POST, template_path(code)?, Some(body), &[]).await.map_err(template_readable)?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_links_and_bare_codes_give_their_code() {
        for ok in ["hzmaFmdU", " hzmaFmdU ", "https://discord.new/hzmaFmdU", "discord.new/hzmaFmdU", "http://www.discord.new/hzmaFmdU?x=1", "https://discord.com/template/hzmaFmdU", "discordapp.com/template/hzmaFmdU/"] {
            assert_eq!(template_code(ok), Some("hzmaFmdU"), "{ok}");
        }
        for bad in ["", "a", "two words", "https://example.com/hzmaFmdU", "https://discord.gg/hzmaFmdU", "discord.new/", "ab/cd"] {
            assert_eq!(template_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_code_never_makes_a_request_url() {
        assert_eq!(template_path("abc12").unwrap().path(), "/api/v9/guilds/templates/abc12");
        assert!(template_path("../x").is_err() && template_path("").is_err());
    }
}
