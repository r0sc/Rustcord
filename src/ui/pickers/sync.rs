//! The account side of the picker's lists: favourite GIFs, favourite emoji and "Frequently used" emoji follow the
//! account through the frecency settings proto (`api::settings_proto::frecency`). A star or a
//! pick changes the local list at once and queues one write; `tick` sends the queue (stars
//! at once, picks after `USES_DELAY` in one request, like the official client's batching) and
//! takes the account's lists back into the settings when they change (another device, the echo).
//! Before the account's list has arrived (it comes with the first update of proto 2) the local
//! list stands alone.

use super::{MAX_FREQUENT, UiCx, custom_text};
use crate::state::AppState;
use crate::api::settings_proto::{self as proto, EMOJI_FRECENCY, FAVORITE_EMOJIS, FAVORITE_EMOJIS_WRITABLE, FAVORITE_GIFS, SettingValue};
use crate::backend::{AccountCommand, AccountOp, Command, OpKind};
use crate::config::MAX_FAVORITE_GIFS;
use crate::model::{GifItem, Id};
use crate::state::account::OpState;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Emoji uses are sent together this long after the first one.
const USES_DELAY: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Queue {
    /// Stars (Some) and unstars (None) by page url, in click order.
    gifs: Vec<(String, Option<GifItem>)>,
    /// Emoji used since the last write: local key and its count now.
    uses: Vec<(String, u32)>,
    first_use: Option<Instant>,
    /// Fingerprints of the account lists already merged into the settings.
    seen: (u64, u64, u64),
    /// A change of the favourite emoji not written yet: the whole list, local keys.
    fav: Option<Vec<String>>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { gifs: Vec::new(), uses: Vec::new(), first_use: None, seen: (0, 0, 0), fav: None });

fn queue() -> std::sync::MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A star was set (`g` Some) or removed (None) on `url`: one write to come.
pub(in crate::ui) fn queue_gif(url: &str, g: Option<GifItem>) {
    let mut q = queue();
    q.gifs.retain(|(u, _)| u != url);
    q.gifs.push((url.to_owned(), g));
}

/// `key` (unicode emoji or `<:name:id>`) was used and has `count` uses now.
pub(in crate::ui) fn queue_use(key: &str, count: u32) {
    let mut q = queue();
    q.first_use.get_or_insert_with(Instant::now);
    match q.uses.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = count,
        None => q.uses.push((key.to_owned(), count)),
    }
}

/// Most favourite emoji one account keeps here (the web client's own cap is not known).
pub(in crate::ui) const MAX_FAVOURITES: usize = 100;

/// Favourite emoji (local keys): the list stands in while the account has none. `tick` loads it
/// from `Settings::favorite_emoji` once; `toggle_favourite` saves it there.
static LOCAL_FAVS: Mutex<Vec<String>> = Mutex::new(Vec::new());

static SEEDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn local_favs() -> std::sync::MutexGuard<'static, Vec<String>> {
    LOCAL_FAVS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The picker's key of one string of the account's `FavoriteEmojis`: the unicode emoji itself, or
/// `<:name:id>` of a custom emoji (`custom` finds it by id; None = not one of mine).
fn local_key(s: &str, custom: impl Fn(u64) -> Option<String>) -> Option<String> {
    match s.parse::<u64>() {
        Ok(id) => custom(id),
        Err(_) => emojis::get(s).map(|_| s.to_owned()),
    }
}

fn custom_key(state: &AppState) -> impl Fn(u64) -> Option<String> + '_ {
    move |id| state.guilds.iter().flat_map(|g| &g.emojis).find(|e| e.id.0 == id).map(custom_text)
}

fn account_favourites(state: &AppState) -> Vec<String> {
    state.account.settings.proto.get(&FAVORITE_EMOJIS).map(|b| proto::read_favorite_emojis(b)).unwrap_or_default()
}

/// The favourite emoji to show (local keys, in order): what is queued, else the account's, else
/// this run's own list.
pub(in crate::ui) fn favourites(state: &AppState) -> Vec<String> {
    if !FAVORITE_EMOJIS_WRITABLE {
        return local_favs().clone();
    }
    if let Some(list) = queue().fav.clone() {
        return list;
    }
    let account: Vec<String> = account_favourites(state).iter().filter_map(|s| local_key(s, custom_key(state))).collect();
    if account.is_empty() { local_favs().clone() } else { account }
}

/// Stars `key` (unicode emoji or `<:name:id>`) or takes the star off: one write to come. False
/// when it is not a favourite now (also when the list is full and `key` could not join).
pub(in crate::ui) fn toggle_favourite(state: &AppState, settings: &mut crate::config::Settings, key: &str) -> bool {
    seed(settings);
    let mut list = favourites(state);
    let was = list.iter().any(|k| k == key);
    let on = match list.iter().position(|k| k == key) {
        Some(i) => {
            list.remove(i);
            false
        }
        None if list.len() < MAX_FAVOURITES => {
            list.push(key.to_owned());
            true
        }
        None => false,
    };
    // A star taken off stays off when the account's list (read, never written) still has it.
    let removed = &mut settings.favorite_emoji_removed;
    removed.retain(|k| k != key);
    if was {
        removed.push(key.to_owned());
        removed.drain(..removed.len().saturating_sub(MAX_FAVOURITES * 2));
    }
    settings.favorite_emoji = list.clone();
    *local_favs() = list.clone();
    if FAVORITE_EMOJIS_WRITABLE {
        queue().fav = Some(list);
    }
    on
}

/// Loads the saved list into this run's, once (before the first star, however early).
fn seed(settings: &crate::config::Settings) {
    if !SEEDED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let mut mine = local_favs();
        *mine = merge_favs(&mine, settings.favorite_emoji.clone());
    }
}

/// `mine` first, then the account's favourites it lacks (at most `MAX_FAVOURITES`).
fn merge_favs(mine: &[String], account: Vec<String>) -> Vec<String> {
    let mut out = mine.to_vec();
    out.extend(account.into_iter().filter(|k| !mine.contains(k)));
    out.truncate(MAX_FAVOURITES);
    out
}

/// The write of `list` (local keys) as field 5.1: the strings of `list`, then those of the
/// account's current field (`current`) this client does not know (an emoji of a server I am not
/// in), so another device's favourites are not dropped.
pub(super) fn fav_values(current: &[u8], list: &[String], custom: impl Fn(u64) -> Option<String>) -> Vec<(Vec<u32>, SettingValue)> {
    let mut strings: Vec<String> = list.iter().filter_map(|k| proto::emoji_key(k)).collect();
    let unknown: Vec<String> = proto::read_favorite_emojis(current).into_iter().filter(|s| local_key(s, &custom).is_none()).collect();
    strings.extend(unknown.into_iter().filter(|s| !strings.contains(s)).collect::<Vec<_>>());
    vec![(vec![1], SettingValue::Strs(strings))]
}

/// Test hook (`RUSTCORD_OFFLINE=1 RUSTCORD_MSG_DEMO=emoji-fav`): once, three emoji are favourites.
pub(super) fn demo(state: &AppState) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if std::env::var_os("RUSTCORD_OFFLINE").is_some() && super::super::messages::demo("emoji-fav") {
        ONCE.call_once(|| {
            for e in ["🔥", "👍", "😀"] {
                toggle_favourite(state, &mut crate::config::Settings::default(), e);
            }
        });
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn hash(b: Option<&Vec<u8>>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

/// A write to proto field `top` is still on its way.
fn busy(cx: &UiCx<'_>, top: u32) -> bool {
    cx.state.account.ops.get(&AccountOp { kind: OpKind::SetSetting, target: Some(Id(u64::from(top))) }) == Some(&OpState::Pending)
}

fn save(cx: &mut UiCx<'_>, top: u32, values: Vec<(Vec<u32>, SettingValue)>) {
    let cmd = AccountCommand::SetSetting { top, values: values.clone() };
    if cx.state.account.begin(cmd.op()) {
        cx.state.account.settings.set_local(top, &values);
        cx.cmd.send(Command::Account(cmd));
    }
}

/// The writes of `gifs` on top of the account's current field 2 (`current`).
pub(super) fn gif_values(current: &[u8], gifs: &[(String, Option<GifItem>)]) -> Vec<(Vec<u32>, SettingValue)> {
    let mut order = proto::next_order(current);
    gifs.iter()
        .map(|(url, g)| {
            let value = g.as_ref().map(|g| {
                let media = if g.src.is_empty() { &g.preview } else { &g.src };
                order += 1;
                proto::favorite_gif(g, media, order - 1)
            });
            (vec![1], SettingValue::StrEntry { key: url.clone(), value })
        })
        .collect()
}

/// The writes of `uses` on top of the account's current field 6 (`current`).
pub(super) fn use_values(current: &[u8], uses: &[(String, u32)], now_ms: u64) -> Vec<(Vec<u32>, SettingValue)> {
    let old = proto::read_map(current);
    uses.iter()
        .filter_map(|(local, count)| {
            let key = proto::emoji_key(local)?;
            let prev = old.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_slice());
            Some((vec![1], SettingValue::StrEntry { value: Some(proto::bumped_item(prev, *count, now_ms)), key }))
        })
        .collect()
}

/// The local "Frequently used" list with the account's counts merged in (`account`: local key and
/// total uses): the higher count of each, most used first, at most `MAX_FREQUENT`.
pub(super) fn merge_frequent(local: &[(String, u32)], account: Vec<(String, u32)>) -> Vec<(String, u32)> {
    let mut all = local.to_vec();
    for (key, n) in account {
        match all.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = slot.1.max(n),
            None => all.push((key, n)),
        }
    }
    all.sort_by_key(|x| std::cmp::Reverse(x.1));
    all.truncate(MAX_FREQUENT);
    all
}

/// The account's favourites in front, each with the local picture of the same GIF when there is
/// one (the account stores no still preview), then the local-only ones (not yet written, or the
/// account sent a partial list); at most `MAX_FAVORITE_GIFS`.
pub(super) fn merge_gifs(local: &[GifItem], account: Vec<GifItem>) -> Vec<GifItem> {
    let mut out: Vec<GifItem> = account.into_iter().map(|g| local.iter().find(|l| l.url == g.url).cloned().unwrap_or(g)).collect();
    let extra: Vec<GifItem> = local.iter().filter(|l| !out.iter().any(|g| g.url == l.url)).cloned().collect();
    out.extend(extra);
    out.truncate(MAX_FAVORITE_GIFS);
    out
}

/// Called every frame the composer is drawn: sends what is queued and takes the account's lists.
pub(in crate::ui) fn tick(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    seed(cx.settings);
    let mut q = queue();
    let field = |cx: &UiCx<'_>, top| cx.state.account.settings.proto.get(&top).cloned();
    if !q.gifs.is_empty() && !busy(cx, FAVORITE_GIFS) {
        let values = gif_values(&field(cx, FAVORITE_GIFS).unwrap_or_default(), &q.gifs);
        q.gifs.clear();
        save(cx, FAVORITE_GIFS, values);
        // `set_local` rewrote the field: that echo is mine, not the account's list.
        q.seen.0 = hash(field(cx, FAVORITE_GIFS).as_ref());
    }
    if let Some(list) = q.fav.clone().filter(|_| !busy(cx, FAVORITE_EMOJIS)) {
        let values = fav_values(&field(cx, FAVORITE_EMOJIS).unwrap_or_default(), &list, custom_key(cx.state));
        q.fav = None;
        save(cx, FAVORITE_EMOJIS, values);
        q.seen.2 = hash(field(cx, FAVORITE_EMOJIS).as_ref());
    }
    if let Some(first) = q.first_use {
        let due = USES_DELAY.saturating_sub(first.elapsed());
        if !due.is_zero() {
            ctx.request_repaint_after(due);
        } else {
            if busy(cx, EMOJI_FRECENCY) {
                ctx.request_repaint_after(Duration::from_secs(1));
            } else {
                let values = use_values(&field(cx, EMOJI_FRECENCY).unwrap_or_default(), &q.uses, now_ms());
                q.uses.clear();
                q.first_use = None;
                save(cx, EMOJI_FRECENCY, values);
                q.seen.1 = hash(field(cx, EMOJI_FRECENCY).as_ref());
            }
        }
    }
    // The account's lists come back: only when they changed and nothing of mine is on its way.
    let gifs = field(cx, FAVORITE_GIFS);
    let emoji = field(cx, EMOJI_FRECENCY);
    let favs = field(cx, FAVORITE_EMOJIS);
    let seen = (hash(gifs.as_ref()), hash(emoji.as_ref()), hash(favs.as_ref()));
    if seen == q.seen || !q.gifs.is_empty() || !q.uses.is_empty() || q.fav.is_some() {
        return;
    }
    let mut changed = false;
    if let Some(bytes) = gifs.filter(|_| seen.0 != q.seen.0) {
        let merged = merge_gifs(&cx.settings.favorite_gifs, proto::read_favorite_gifs(&bytes));
        if merged.iter().map(|g| &g.url).ne(cx.settings.favorite_gifs.iter().map(|g| &g.url)) {
            cx.settings.favorite_gifs = merged;
            changed = true;
        }
    }
    if let Some(bytes) = emoji.filter(|_| seen.1 != q.seen.1) {
        let account = proto::read_map(&bytes)
            .into_iter()
            .filter_map(|(key, item)| {
                let local = match key.parse::<u64>() {
                    Ok(id) => cx.state.guilds.iter().flat_map(|g| &g.emojis).find(|e| e.id.0 == id).map(custom_text)?,
                    Err(_) => emojis::get(&key).map(|_| key)?,
                };
                Some((local, proto::read_item(&item).0))
            })
            .collect();
        let merged = merge_frequent(&cx.settings.frequent_emoji, account);
        if merged != cx.settings.frequent_emoji {
            cx.settings.frequent_emoji = merged;
            changed = true;
        }
    }
    // The account's favourites join this run's list: any type-2 update (also the echo of my own
    // write) brings field 5, so replacing the list would drop the stars made since.
    if let Some(bytes) = favs.filter(|_| seen.2 != q.seen.2) {
        let account: Vec<String> = proto::read_favorite_emojis(&bytes).iter().filter_map(|s| local_key(s, custom_key(cx.state))).filter(|k| !cx.settings.favorite_emoji_removed.contains(k)).collect();
        let mut mine = local_favs();
        *mine = merge_favs(&mine, account);
        if cx.settings.favorite_emoji != *mine {
            cx.settings.favorite_emoji = mine.clone();
            changed = true;
        }
    }
    q.seen = seen;
    drop(q);
    if changed && let Err(e) = cx.settings.save() {
        cx.view.toast(format!("Could not save settings: {e}"), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gif(url: &str, preview: &str) -> GifItem {
        GifItem { url: url.into(), src: preview.into(), preview: preview.into(), ..Default::default() }
    }

    #[test]
    fn account_favourites_join_the_starred_ones() {
        let mine = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(merge_favs(&mine, vec!["b".into(), "c".into()]), ["a", "b", "c"]);
    }

    #[test]
    fn account_lists_merge_into_the_local_ones() {
        let local = vec![("👍".to_owned(), 5), ("<:a:1>".to_owned(), 2)];
        let got = merge_frequent(&local, vec![("<:a:1>".into(), 9), ("🔥".into(), 3)]);
        assert_eq!(got, [("<:a:1>".to_owned(), 9), ("👍".to_owned(), 5), ("🔥".to_owned(), 3)]);
        let many: Vec<_> = (0..40).map(|i| (format!("k{i}"), i)).collect();
        assert_eq!(merge_frequent(&[], many).len(), MAX_FREQUENT);

        let merged = merge_gifs(&[gif("u1", "still1")], vec![gif("u2", ""), gif("u1", "")]);
        assert_eq!(merged.iter().map(|g| (g.url.as_str(), g.preview.as_str())).collect::<Vec<_>>(), [("u2", ""), ("u1", "still1")]);
        let kept = merge_gifs(&[gif("a", ""), gif("b", ""), gif("c", "")], vec![gif("d", "")]);
        assert_eq!(kept.iter().map(|g| g.url.as_str()).collect::<Vec<_>>(), ["d", "a", "b", "c"]);
    }


    #[test]
    fn favourite_emoji_write_the_whole_list_and_keep_what_this_client_cannot_show() {
        use proto::{read_favorite_emojis, set_in};
        let custom = |id: u64| (id == 42).then(|| "<:wave:42>".to_owned());
        // Another device starred a custom emoji of a server this client does not know (7), and 🔥.
        let mut field = Vec::new();
        for s in ["7", "🔥"] {
            field = set_in(&field, &[1], &SettingValue::Strs(read_favorite_emojis(&field).into_iter().chain([s.to_owned()]).collect())).unwrap();
        }
        let values = fav_values(&field, &["<:wave:42>".to_owned(), "👍".to_owned()], custom);
        let written = set_in(&field, &values[0].0, &values[0].1).unwrap();
        assert_eq!(read_favorite_emojis(&written), ["42", "👍", "7"], "the 🔥 the user removed is gone, the unknown 7 stays");
        let none = fav_values(&[], &[], custom);
        assert!(read_favorite_emojis(&set_in(&field, &none[0].0, &none[0].1).unwrap()).is_empty(), "an empty list clears the field");
        assert_eq!(local_key("42", custom).as_deref(), Some("<:wave:42>"));
        assert_eq!((local_key("43", custom), local_key("🔥", custom).as_deref(), local_key("nope", custom)), (None, Some("🔥"), None));
    }

    #[test]
    fn starring_an_emoji_keeps_it_in_this_runs_list_in_order_up_to_the_cap() {
        let s = AppState::default();
        let mut st = crate::config::Settings::default();
        assert!(toggle_favourite(&s, &mut st, "🔥") && toggle_favourite(&s, &mut st, "👍"));
        assert_eq!(st.favorite_emoji, ["🔥", "👍"], "saved in the settings for the next start");
        assert_eq!(favourites(&s), ["🔥", "👍"]);
        assert!(!toggle_favourite(&s, &mut st, "🔥"), "a second star takes it off");
        assert_eq!(favourites(&s), ["👍"]);
        assert_eq!(st.favorite_emoji_removed, ["🔥"], "the account's own 🔥 is not merged back in");
        assert!(toggle_favourite(&s, &mut st, "🔥") && st.favorite_emoji_removed.is_empty(), "starred again: no longer held back");
        toggle_favourite(&s, &mut st, "🔥");
        for i in 0..MAX_FAVOURITES {
            toggle_favourite(&s, &mut st, &format!("<:e{i}:{i}>"));
        }
        assert_eq!(favourites(&s).len(), MAX_FAVOURITES, "the list stops at its cap");
        *local_favs() = Vec::new();
    }
    #[test]
    fn writes_build_one_entry_per_item_on_top_of_the_account_field() {
        use proto::{read_favorite_gifs, read_item, read_map, set_in};
        let mut field = Vec::new();
        let first = gif_values(&field, &[("u1".into(), Some(gif("u1", "https://m/1.gif")))]);
        field = set_in(&field, &first[0].0, &first[0].1).unwrap();
        let more = gif_values(&field, &[("u2".into(), Some(gif("u2", "https://m/2.gif"))), ("u1".into(), None)]);
        for (p, v) in &more {
            field = set_in(&field, p, v).unwrap();
        }
        assert_eq!(read_favorite_gifs(&field).iter().map(|g| g.url.as_str()).collect::<Vec<_>>(), ["u2"]);

        let uses = use_values(&[], &[("<:a:42>".into(), 3), ("👍".into(), 1), ("<:bad:x>".into(), 1)], 1_000);
        assert_eq!(uses.len(), 2, "an unusable key is dropped");
        let mut f = Vec::new();
        for (p, v) in &uses {
            f = set_in(&f, p, v).unwrap();
        }
        let map = read_map(&f);
        assert_eq!(map.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["42", "👍"]);
        assert_eq!(read_item(&map[0].1).0, 3);
    }
}
