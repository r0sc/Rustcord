//! Lyrics for SpotifyControls: LRCLIB (lrclib.net, free, no key, no account) and the LRC format it
//! answers in. Asked only while the lyrics view is open, once per song: its title, first artist,
//! album and length go there, nothing else (no token, no Discord or Spotify id). The answers stay
//! in memory for the last few songs. Under test and in offline mode nothing leaves the machine.

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One synced line: when it starts and its text (empty: an instrumental break).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lyrics {
    Synced(Vec<Line>),
    Plain(Vec<String>),
    Instrumental,
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Loading,
    Ready(Arc<Lyrics>),
    Failed(String),
}

/// What LRCLIB is asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

impl Song {
    fn key(&self) -> String {
        format!("{}\n{}\n{}", self.title, self.artist, self.duration_ms / 1000)
    }
}

const HOST: &str = "https://lrclib.net/api";
/// Songs whose answer is kept.
const KEPT: usize = 8;
const MAX_BODY: usize = 1 << 20;

/// `[mm:ss.xx]`, `[mm:ss.xxx]`, `[mm:ss]` or `[mm:ss:xx]` in milliseconds.
fn stamp(tag: &str) -> Option<u64> {
    let (m, rest) = tag.split_once(':')?;
    let (s, frac) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let num = |t: &str| (!t.is_empty() && t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse::<u64>().ok()).flatten();
    let (m, s) = (num(m)?, num(s)?);
    let frac_ms = match frac.len() {
        0 => 0,
        1 => num(frac)? * 100,
        2 => num(frac)? * 10,
        _ => num(frac)?,
    };
    (s < 60).then_some(m * 60_000 + s * 1000 + frac_ms)
}

/// The lines of an LRC text in time order. Several stamps on one line repeat it; tags such as
/// `[ar:…]` are skipped and `[offset:±ms]` moves every line (positive: earlier).
pub fn parse_lrc(text: &str) -> Vec<Line> {
    let mut offset = 0i64;
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            match stamp(tag) {
                Some(ms) => stamps.push(ms),
                None => {
                    if let Some(o) = tag.strip_prefix("offset:") {
                        offset = o.trim().parse().unwrap_or(0);
                    }
                }
            }
            rest = after;
        }
        out.extend(stamps.into_iter().map(|at_ms| Line { at_ms, text: rest.trim().to_owned() }));
    }
    for l in &mut out {
        l.at_ms = (l.at_ms as i64 - offset).max(0) as u64;
    }
    out.sort_by_key(|l| l.at_ms);
    out
}

/// `lines` with an instrumental break in front when the first line comes after 3 s (the view
/// shows its dots filling up until the singing starts).
pub fn with_intro(mut lines: Vec<Line>) -> Vec<Line> {
    if lines.first().is_some_and(|l| l.at_ms >= 3_000) {
        lines.insert(0, Line { at_ms: 0, text: String::new() });
    }
    lines
}

/// The line that is sung at `pos_ms`: the last one that started; None before the first.
pub fn line_at(lines: &[Line], pos_ms: u64) -> Option<usize> {
    lines.partition_point(|l| l.at_ms <= pos_ms).checked_sub(1)
}

/// The lyrics of one LRCLIB record.
fn of_record(v: &Value) -> Lyrics {
    let text = |k: &str| v[k].as_str().map(str::trim).filter(|t| !t.is_empty());
    if v["instrumental"] == true {
        return Lyrics::Instrumental;
    }
    if let Some(lines) = text("syncedLyrics").map(parse_lrc).filter(|l| l.iter().any(|l| !l.text.is_empty())) {
        return Lyrics::Synced(with_intro(lines));
    }
    match text("plainLyrics") {
        Some(t) => Lyrics::Plain(t.lines().map(|l| l.trim().to_owned()).collect()),
        None => Lyrics::Missing,
    }
}

/// The best search hit for a song of `duration_s`: within 3 s of it, synced ones first.
fn best(list: &[Value], duration_s: f64) -> Option<&Value> {
    let near = |v: &&Value| v["duration"].as_f64().is_some_and(|d| (d - duration_s).abs() <= 3.0);
    let synced = |v: &&Value| v["syncedLyrics"].as_str().is_some_and(|t| !t.trim().is_empty());
    list.iter().filter(near).find(synced).or_else(|| list.iter().find(near))
}

fn enc(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// `/api/get` (an exact match) and `/api/search` (when that has none).
fn urls(s: &Song) -> (String, String) {
    let (t, a) = (enc(&s.title), enc(&s.artist));
    (format!("{HOST}/get?track_name={t}&artist_name={a}&album_name={}&duration={}", enc(&s.album), (s.duration_ms + 500) / 1000), format!("{HOST}/search?track_name={t}&artist_name={a}"))
}

// ----- the answers kept, and the fetch

static KEPT_ANSWERS: Mutex<Vec<(String, Found)>> = Mutex::new(Vec::new());

fn kept() -> std::sync::MutexGuard<'static, Vec<(String, Found)>> {
    KEPT_ANSWERS.lock().unwrap_or_else(|e| e.into_inner())
}

fn put(key: &str, f: Found) {
    let mut k = kept();
    k.retain(|(x, _)| x != key);
    if k.len() >= KEPT {
        k.remove(0);
    }
    k.push((key.to_owned(), f));
}

/// The lyrics of `song`; the first ask starts the one fetch (a thread of its own).
pub fn for_song(ctx: &egui::Context, song: &Song) -> Found {
    let key = song.key();
    if let Some((_, f)) = kept().iter().find(|(k, _)| *k == key) {
        return f.clone();
    }
    if cfg!(test) || crate::config::offline_mode() {
        let f = Found::Failed("Lyrics aren't looked up offline.".into());
        put(&key, f.clone());
        return f;
    }
    put(&key, Found::Loading);
    let (ctx, owned, k) = (ctx.clone(), song.clone(), key.clone());
    let spawned = std::thread::Builder::new().name("rustcord-lyrics".into()).spawn(move || {
        put(&k, fetch(&owned).map_or_else(Found::Failed, |l| Found::Ready(Arc::new(l))));
        ctx.request_repaint_after_for(Duration::from_millis(1), egui::ViewportId::ROOT);
    });
    if spawned.is_err() {
        let f = Found::Failed("Couldn't look for lyrics. Try again.".into());
        put(&key, f.clone());
        return f;
    }
    Found::Loading
}

/// The answer kept for `song`, without asking for it (RUSTCORD_DUMP).
pub fn peek(song: &Song) -> Option<Found> {
    let key = song.key();
    kept().iter().find(|(k, _)| *k == key).map(|(_, f)| f.clone())
}

/// Forgets a failed answer, so the next ask fetches again (Try again).
pub fn retry(song: &Song) {
    kept().retain(|(k, _)| *k != song.key());
}

fn fetch(song: &Song) -> Result<Lyrics, String> {
    const UNREACHABLE: &str = "Couldn't reach LRCLIB. Check your connection, then try again.";
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| UNREACHABLE.to_owned())?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent(concat!("Rustcord/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| UNREACHABLE.to_owned())?;
        let get = |url: String| {
            let client = client.clone();
            async move {
                let mut r = client.get(url).send().await.map_err(|_| UNREACHABLE.to_owned())?;
                let status = r.status().as_u16();
                let mut body = Vec::new();
                while let Some(chunk) = r.chunk().await.map_err(|_| UNREACHABLE.to_owned())? {
                    if body.len() + chunk.len() > MAX_BODY {
                        break;
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok::<_, String>((status, serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null)))
            }
        };
        let (exact, search) = urls(song);
        match get(exact).await? {
            (200, v) => return Ok(of_record(&v)),
            (404, _) => {}
            (s, _) => return Err(format!("LRCLIB answered with an error ({s}).")),
        }
        match get(search).await? {
            (200, Value::Array(list)) => Ok(best(&list, song.duration_ms as f64 / 1000.0).map_or(Lyrics::Missing, of_record)),
            (s, _) => Err(format!("LRCLIB answered with an error ({s}).")),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lrc_lines_parse_in_time_order() {
        let text = "[ar:The Lifetimes]\n[ti:Borrow Checker Blues]\n[00:12.50]First line\n[00:05.1] Earlier one \n\n[01:02.345][02:10.00]Chorus\n[00:20.00]\nnot a line\n[xx:yy]nope\n[00:30:25]colon form";
        let lines = parse_lrc(text);
        let got: Vec<(u64, &str)> = lines.iter().map(|l| (l.at_ms, l.text.as_str())).collect();
        assert_eq!(got, [(5_100, "Earlier one"), (12_500, "First line"), (20_000, ""), (30_250, "colon form"), (62_345, "Chorus"), (130_000, "Chorus")]);
    }

    #[test]
    fn an_offset_moves_every_line() {
        let lines = parse_lrc("[offset:+500]\n[00:01.00]a\n[00:00.20]b");
        assert_eq!(lines.iter().map(|l| l.at_ms).collect::<Vec<_>>(), [0, 500], "positive offset: earlier, never below zero");
        assert_eq!(parse_lrc("[offset:-250]\n[00:01.00]a")[0].at_ms, 1_250);
        assert!(parse_lrc("").is_empty() && parse_lrc("[00:61.00]bad seconds").is_empty());
    }

    #[test]
    fn the_current_line_is_the_last_one_that_started() {
        let lines = parse_lrc("[00:05.00]a\n[00:10.00]b\n[00:15.00]c");
        assert_eq!(line_at(&lines, 0), None, "before the first");
        assert_eq!(line_at(&lines, 5_000), Some(0), "on its start");
        assert_eq!(line_at(&lines, 9_999), Some(0));
        assert_eq!(line_at(&lines, 10_000), Some(1));
        assert_eq!(line_at(&lines, 600_000), Some(2), "after the last");
        assert_eq!(line_at(&[], 1_000), None);
        let late = with_intro(parse_lrc("[00:12.00]late"));
        assert_eq!((late.len(), late[0].text.as_str(), line_at(&late, 500)), (2, "", Some(0)), "a break before a late first line");
        let early = parse_lrc("[00:02.00]soon");
        assert_eq!(with_intro(early.clone()), early, "an early first line needs none");
    }

    #[test]
    fn a_record_gives_synced_then_plain_lyrics() {
        let synced = json!({"instrumental": false, "syncedLyrics": "[00:01.00]hi", "plainLyrics": "hi"});
        assert_eq!(of_record(&synced), Lyrics::Synced(vec![Line { at_ms: 1_000, text: "hi".into() }]));
        assert!(matches!(of_record(&json!({"syncedLyrics": "[00:30.00]late"})), Lyrics::Synced(l) if l.len() == 2));
        assert_eq!(of_record(&json!({"syncedLyrics": "", "plainLyrics": "one\n two"})), Lyrics::Plain(vec!["one".into(), "two".into()]));
        assert_eq!(of_record(&json!({"instrumental": true, "plainLyrics": "x"})), Lyrics::Instrumental);
        assert_eq!(of_record(&json!({"syncedLyrics": null, "plainLyrics": null})), Lyrics::Missing);
        let list = [json!({"duration": 100.0, "syncedLyrics": "[00:01.00]x"}), json!({"duration": 221.0}), json!({"duration": 219.5, "syncedLyrics": "[00:01.00]y"})];
        assert_eq!(best(&list, 220.0), Some(&list[2]), "near and synced first");
        assert_eq!(best(&list[..2], 220.0), Some(&list[1]));
        assert_eq!(best(&list[..1], 220.0), None, "another song's length");
    }

    #[test]
    fn only_the_song_goes_into_the_request() {
        let s = Song { title: "Rock & Roll?".into(), artist: "Ferris".into(), album: "Ownership".into(), duration_ms: 220_600 };
        let (get, search) = urls(&s);
        assert_eq!(get, "https://lrclib.net/api/get?track_name=Rock%20%26%20Roll%3F&artist_name=Ferris&album_name=Ownership&duration=221");
        assert_eq!(search, "https://lrclib.net/api/search?track_name=Rock%20%26%20Roll%3F&artist_name=Ferris");
        // Tests never reach the network.
        let ctx = egui::Context::default();
        assert!(matches!(for_song(&ctx, &s), Found::Failed(_)));
    }
}
