//! The account side of the picker's lists: favourite GIFs and "Frequently used" emoji follow the
//! account through the frecency settings proto (`api::settings_proto::frecency`). A star or a
//! pick changes the local list at once and queues one write; `tick` sends the queue (stars
//! at once, picks after `USES_DELAY` in one request, like the official client's batching) and
//! takes the account's lists back into the settings when they change (another device, the echo).
//! Before the account's list has arrived (it comes with the first update of proto 2) the local
//! list stands alone.

use super::{MAX_FREQUENT, UiCx, custom_text};
use crate::api::settings_proto::{self as proto, EMOJI_FRECENCY, FAVORITE_GIFS, SettingValue};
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
    seen: (u64, u64),
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { gifs: Vec::new(), uses: Vec::new(), first_use: None, seen: (0, 0) });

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
    let mut q = queue();
    let field = |cx: &UiCx<'_>, top| cx.state.account.settings.proto.get(&top).cloned();
    if !q.gifs.is_empty() && !busy(cx, FAVORITE_GIFS) {
        let values = gif_values(&field(cx, FAVORITE_GIFS).unwrap_or_default(), &q.gifs);
        q.gifs.clear();
        save(cx, FAVORITE_GIFS, values);
        // `set_local` rewrote the field: that echo is mine, not the account's list.
        q.seen.0 = hash(field(cx, FAVORITE_GIFS).as_ref());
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
    let seen = (hash(gifs.as_ref()), hash(emoji.as_ref()));
    if seen == q.seen || !q.gifs.is_empty() || !q.uses.is_empty() {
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
