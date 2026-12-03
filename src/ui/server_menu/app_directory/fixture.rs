//! The offline demo's directory (`RUSTCORD_OFFLINE=1` only): a few made-up apps, answered in place of
//! Discord, so the screens can be looked at without an account. Never used online.

use crate::api::apps::directory::{AppPage, Category, Collection, DirAnswer, DirApp, DirReq, Home, Tag, PAGE};
use crate::model::Id;

const FIRST: u64 = 1_565_443_437_363_200_101;

fn app(n: u64, name: &str, summary: &str, categories: &[&str], tags: &[Tag]) -> DirApp {
    DirApp { id: Id(FIRST + n), name: name.into(), icon: None, summary: Some(summary.into()), categories: categories.iter().map(|c| (*c).to_owned()).collect(), tags: tags.to_vec() }
}

pub(super) fn apps() -> Vec<DirApp> {
    vec![
        app(0, "Tidy", "Keeps the build channel tidy: posts CI results and closes stale threads.", &["Moderation", "Utility"], &[Tag::Partner]),
        app(1, "Tunes", "Plays music from your favourite services in a voice channel, with a shared queue.", &["Music"], &[Tag::Purchases]),
        app(2, "Quizzer", "Runs a trivia night with scores, streaks and a weekly leaderboard.", &["Games", "Fun"], &[]),
        app(3, "Pollster", "Quick polls with live results and a deadline.", &["Utility"], &[Tag::Promoted]),
        app(4, "Ticketer", "Members open a private ticket channel for the moderators.", &["Moderation", "Support"], &[]),
        app(5, "Welcomer", "Greets new members with a message and hands out a first role.", &["Utility", "Social"], &[Tag::Ads]),
        app(6, "Dice roller", "Rolls any dice in chat: d20, advantage, a pool of six.", &["Games"], &[]),
        app(7, "Clip saver", "Keeps the clips people post and lists the most reacted ones each week.", &["Fun", "Social"], &[]),
    ]
}

fn pick(range: std::ops::Range<usize>) -> Vec<DirApp> {
    apps()[range].to_vec()
}

fn home() -> Home {
    let categories = ["Moderation", "Music", "Games", "Fun", "Utility", "Social", "Support"].iter().map(|c| Category { id: c.to_lowercase(), name: (*c).to_owned() }).collect();
    Home {
        collections: vec![
            Collection { name: "Trending this week".into(), description: Some("Apps many servers added lately.".into()), apps: pick(0..6) },
            Collection { name: "For game nights".into(), description: None, apps: pick(1..4) },
        ],
        categories,
    }
}

fn search(query: &str, category: Option<&str>, page: u32) -> DirAnswer {
    let q = query.trim().to_lowercase();
    let hits: Vec<DirApp> = apps()
        .into_iter()
        .filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q) || a.summary.as_deref().is_some_and(|s| s.to_lowercase().contains(&q)))
        .filter(|a| category.is_none_or(|c| a.categories.iter().any(|k| k.to_lowercase() == c)))
        .collect();
    // One page: the demo never has more than a page.
    DirAnswer::Results { apps: hits.into_iter().take(PAGE).collect(), page }
}

fn page(id: Id) -> Option<AppPage> {
    let app = apps().into_iter().find(|a| a.id == id)?;
    let mut public = crate::api::apps::PublicApp { id, name: Some(app.name.clone()), bot_public: Some(true), ..Default::default() };
    public.install_params = Some(crate::api::apps::InstallParams { scopes: Some(vec!["bot".into(), "applications.commands".into()]), permissions: Some("277025770560".into()) });
    public.is_monetized = Some(app.tags.contains(&Tag::Purchases));
    let similar = apps().into_iter().filter(|a| a.id != id && a.categories.iter().any(|c| app.categories.contains(c))).take(3).collect();
    Some(AppPage {
        description: Some(format!("{} It works in any text channel it can read, and every command can be turned off per channel in Server settings > Integrations.", app.summary.clone().unwrap_or_default())),
        screenshots: vec!["https://cdn.discordapp.com/app-assets/demo/one.png".into(), "https://cdn.discordapp.com/app-assets/demo/two.png".into()],
        commands: vec![("tidy".into(), Some("Close threads nobody has written in for a week".into())), ("report".into(), Some("Post the last build result here".into())), ("settings".into(), None)],
        links: vec![("Website", "https://example.com/tidy".into()), ("Terms of service", "https://example.com/terms".into()), ("Privacy policy", "https://example.com/privacy".into())],
        similar,
        app,
        public,
    })
}

/// The answer to `req`, or the error a missing app gives.
pub(super) fn answer(req: &DirReq) -> Result<DirAnswer, String> {
    match req {
        DirReq::Home => Ok(DirAnswer::Home(home())),
        DirReq::Search { query, category, page } => Ok(search(query, category.as_deref(), *page)),
        DirReq::App(id) => page(*id).map(|p| DirAnswer::App(Box::new(p))).ok_or_else(|| "This app is not in the directory.".into()),
    }
}
