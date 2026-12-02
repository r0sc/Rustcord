//! Search filters typed in the header's box: `from:`, `mentions:`, `in:`, `has:`, `before:`,
//! `during:`, `after:`, `pinned:` and `author_type:`. They are parsed here, on this device, into the
//! fields of a `SearchQuery`; what is left is the text searched for. A minus in front of a filter
//! (`-has:link`, `has:-link`, `-author_type:bot`) turns it around where Discord allows that.
//! Names are matched against what is already loaded (members and channels); a name nothing
//! matches is an error the user sees, and nothing is sent. Suggestions for the word at the cursor
//! (`suggestions`) list the filter names, then values that fit the filter.
//! Wire notes: `author_type` and the negated `has` values are as the web client sends them; they
//! have not been compared with a live capture.
//! OWNERSHIP: ui-messages implementer.

use crate::backend::SearchQuery;
use crate::model::Id;
use crate::state::AppState;
use crate::ui::autocomplete;
use std::ops::Range;

/// The filters and what each one means.
pub(super) const KEYS: [(&str, &str); 9] = [
    ("from", "Messages from a member"),
    ("mentions", "Messages that mention a member"),
    ("in", "Messages in a channel"),
    ("has", "Images, links, files and more"),
    ("before", "Messages before a date"),
    ("during", "Messages on a date"),
    ("after", "Messages after a date"),
    ("pinned", "Pinned messages"),
    ("author_type", "Sent by a person, a bot or a webhook"),
];
const HAS: [&str; 9] = ["image", "sound", "video", "file", "sticker", "embed", "link", "poll", "snapshot"];
const AUTHOR_TYPES: [&str; 3] = ["user", "bot", "webhook"];
/// Members or channels named in one search, at most.
const MAX_IDS: usize = 25;
const DAY_MS: u64 = 86_400_000;

/// The moment and the time zone that "today" and the day filters are read in.
#[derive(Clone, Copy)]
pub(super) struct Clock {
    /// Unix ms.
    pub now_ms: u64,
    /// Seconds the local day is ahead of UTC.
    pub offset_secs: i32,
}

impl Clock {
    /// Now, in this computer's time zone. shortcut: the offset of now is used for every day, a day
    /// across a clock change is an hour off; upgrade when someone searches across one.
    pub fn local() -> Self {
        use chrono::{Local, Offset};
        Self { now_ms: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64), offset_secs: Local::now().offset().fix().local_minus_utc() }
    }

    /// The local calendar day of now.
    pub fn today(self) -> Option<chrono::NaiveDate> {
        let local = i64::try_from(self.now_ms).ok()? + i64::from(self.offset_secs) * 1000;
        Some(chrono::DateTime::from_timestamp_millis(local)?.date_naive())
    }

    /// Unix ms of the start of local day `day`.
    fn start_of(self, day: chrono::NaiveDate) -> Option<u64> {
        u64::try_from(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis() - i64::from(self.offset_secs) * 1000).ok()
    }
}

/// What names and dates are matched against.
pub(super) struct Env<'a> {
    pub me: Option<Id>,
    /// A member by what the user typed.
    pub user: &'a dyn Fn(&str) -> Result<Id, String>,
    /// A channel of the server by what the user typed.
    pub channel: &'a dyn Fn(&str) -> Result<Id, String>,
    /// Now and the zone, for `today`, `yesterday` and the day bounds.
    pub clock: Clock,
}

/// The byte ranges of the words of `text`, split at spaces except inside quotes (the quotes stay).
pub(super) fn token_spans(text: &str) -> Vec<Range<usize>> {
    let (mut out, mut start, mut quoted) = (Vec::new(), None, false);
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        }
        if c.is_whitespace() && !quoted {
            out.extend(start.take().map(|s| s..i));
        } else {
            start.get_or_insert(i);
        }
    }
    out.extend(start.map(|s| s..text.len()));
    out
}

fn tokens(text: &str) -> Vec<String> {
    token_spans(text).into_iter().map(|r| text[r].to_owned()).collect()
}

/// Whether `token` is a filter (`from:alice`, `-has:link`): the search box draws it as a chip.
pub(super) fn is_filter(token: &str) -> bool {
    filter_of(token).is_some()
}

/// `-key:value` as (minus, key, value) when `key` is a filter.
fn filter_of(token: &str) -> Option<(bool, &'static str, &str)> {
    let (minus, rest) = token.strip_prefix('-').map_or((false, token), |r| (true, r));
    let (key, value) = rest.split_once(':')?;
    let key = KEYS.iter().map(|(k, _)| *k).find(|k| k.eq_ignore_ascii_case(key))?;
    Some((minus, key, value))
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches('"').trim()
}

/// Unix ms of the start of the day `v` names (`2026-11-30`, `today`, `yesterday`).
fn day_start(v: &str, clock: Clock) -> Option<u64> {
    let today = clock.today()?;
    let day = match v.to_lowercase().as_str() {
        "today" => today,
        "yesterday" => today.pred_opt()?,
        other => chrono::NaiveDate::parse_from_str(other, "%Y-%m-%d").ok()?,
    };
    clock.start_of(day)
}

fn push_unique<T: PartialEq>(list: &mut Vec<T>, v: T) -> Result<(), String> {
    if !list.contains(&v) {
        if list.len() >= MAX_IDS {
            return Err(format!("At most {MAX_IDS} per filter"));
        }
        list.push(v);
    }
    Ok(())
}

/// The query for `text`: its filters as fields, the rest as `content`. `Err` says in a few words
/// what is wrong with a filter; the caller shows it and sends nothing.
pub(super) fn parse(text: &str, env: &Env<'_>) -> Result<SearchQuery, String> {
    let mut q = SearchQuery::default();
    let mut free: Vec<String> = Vec::new();
    let toks = tokens(text);
    let mut i = 0;
    while i < toks.len() {
        let Some((minus, key, mut value)) = filter_of(&toks[i]) else {
            free.push(toks[i].clone());
            i += 1;
            continue;
        };
        i += 1;
        // `from: alice`: the value is the next word.
        if unquote(value).is_empty()
            && let Some(next) = toks.get(i).filter(|t| filter_of(t).is_none())
        {
            value = next;
            i += 1;
        }
        let v = unquote(value);
        if v.is_empty() {
            return Err(format!("Add a value after {key}:"));
        }
        match key {
            "from" | "mentions" => {
                if minus {
                    return Err(format!("{key}: can't be turned around"));
                }
                let id = if v.eq_ignore_ascii_case("me") { env.me.ok_or("Not signed in")? } else { (env.user)(v)? };
                push_unique(if key == "from" { &mut q.author_ids } else { &mut q.mentions }, id)?;
            }
            "in" => {
                if minus {
                    return Err("in: can't be turned around".into());
                }
                push_unique(&mut q.channel_ids, (env.channel)(v)?)?;
            }
            "has" | "author_type" => {
                let (list, allowed): (&mut Vec<String>, &[&str]) = if key == "has" { (&mut q.has, &HAS) } else { (&mut q.author_type, &AUTHOR_TYPES) };
                let (inner, name) = v.strip_prefix('-').map_or((false, v), |r| (true, r));
                let name = name.to_lowercase();
                if !allowed.contains(&name.as_str()) {
                    return Err(format!("{key}: takes {}", allowed.join(", ")));
                }
                push_unique(list, format!("{}{name}", if minus != inner { "-" } else { "" }))?;
            }
            "pinned" => {
                let on = match v.to_lowercase().as_str() {
                    "true" | "yes" => true,
                    "false" | "no" => false,
                    _ => return Err("pinned: takes true or false".into()),
                };
                q.pinned = Some(on != minus);
            }
            _ => {
                if minus {
                    return Err(format!("{key}: can't be turned around"));
                }
                let start = day_start(v, env.clock).ok_or_else(|| format!("{key}: takes a date like 2026-11-30, today or yesterday"))?;
                // before: from the start of that day back; after: from its end on; during: that day.
                let (lo, hi) = match key {
                    "before" => (None, Some(start)),
                    "after" => (Some(start + DAY_MS), None),
                    _ => (Some(start), Some(start + DAY_MS)),
                };
                if let Some(lo) = lo.map(Id::from_timestamp_ms) {
                    q.min_id = Some(q.min_id.map_or(lo, |m| m.max(lo)));
                }
                if let Some(hi) = hi.map(Id::from_timestamp_ms) {
                    q.max_id = Some(q.max_id.map_or(hi, |m| m.min(hi)));
                }
            }
        }
    }
    if let (Some(lo), Some(hi)) = (q.min_id, q.max_id)
        && lo >= hi
    {
        return Err("Those dates leave no days between them".into());
    }
    let content = free.join(" ");
    q.content = (!content.is_empty()).then_some(content);
    Ok(q)
}

/// A member of `ch`'s box by what was typed: an id or mention, a username or a shown name. One
/// match, or several of which one is named exactly.
pub(super) fn find_member(state: &AppState, ch: Id, typed: &str) -> Result<Id, String> {
    let t = typed.trim().trim_start_matches('@');
    if let Some(id) = id_in(t) {
        return Ok(id);
    }
    let rows = autocomplete::suggest(state, ch, &format!("@{t}"), &|_| false);
    let id_of = |r: &autocomplete::Row| r.wire.as_deref().and_then(id_in);
    let exact = rows.iter().find(|r| r.label.eq_ignore_ascii_case(t) || r.detail.eq_ignore_ascii_case(t));
    match (exact, rows.len()) {
        (Some(r), _) => id_of(r),
        (None, 1) => id_of(&rows[0]),
        (None, 0) => None,
        (None, _) => return Err(format!("More than one member starts with {t}: type more of the name")),
    }
    .ok_or_else(|| format!("No member named {t} is loaded here"))
}

/// A channel of the open server by name (`general`, `#general`) or mention.
pub(super) fn find_channel(state: &AppState, ch: Id, typed: &str) -> Result<Id, String> {
    if state.channels.get(&ch).is_none_or(|c| c.guild_id.is_none()) {
        return Err("in: works in servers only".into());
    }
    let t = typed.trim().trim_start_matches('#');
    if let Some(id) = id_in(t) {
        return Ok(id);
    }
    let rows = autocomplete::suggest(state, ch, &format!("#{t}"), &|_| false);
    let id_of = |r: &autocomplete::Row| r.wire.as_deref().and_then(id_in);
    let found = rows.iter().find(|r| r.label.eq_ignore_ascii_case(t)).or(if rows.len() == 1 { rows.first() } else { None });
    found.and_then(id_of).ok_or_else(|| format!("No channel named {t} here"))
}

/// An id typed bare or as a mention (`<@1>`, `<#1>`).
fn id_in(t: &str) -> Option<Id> {
    let digits = t.strip_prefix('<').and_then(|r| r.strip_suffix('>')).map_or(t, |inner| inner.trim_start_matches(['@', '#', '!', '&']));
    (digits.len() >= 15 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok().map(Id)).flatten()
}

/// One suggestion: what is shown, a muted word on the right, and the text that replaces the word.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sug {
    pub label: String,
    pub detail: String,
    pub insert: String,
}

fn sug(label: &str, detail: &str, insert: String) -> Sug {
    Sug { label: label.to_owned(), detail: detail.to_owned(), insert }
}

/// Rows in the list: one more than the filter names, so the empty word lists them all.
const MAX_SUGS: usize = 9;

/// The end (char index) of the word that holds char `from`: the first space at or after it.
pub(super) fn word_end(text: &str, from: usize) -> usize {
    from + text.chars().skip(from).take_while(|c| !c.is_whitespace()).count()
}

/// The member name being typed after `from:` or `mentions:` (a minus allowed) in `word`.
pub(super) fn member_value(word: &str) -> Option<String> {
    let (key, value) = word.strip_prefix('-').unwrap_or(word).split_once(':')?;
    (key.eq_ignore_ascii_case("from") || key.eq_ignore_ascii_case("mentions")).then(|| value.trim_matches('"').trim_start_matches('@').trim().to_owned()).filter(|v| !v.is_empty())
}

/// The word the cursor (char index `caret`) is in or at the end of: its char range in `text`.
pub(super) fn word_at(text: &str, caret: usize) -> Range<usize> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    let start = chars[..caret].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    start..caret
}

/// Suggestions for `word` (the text before the cursor in its word): filter names while there is no
/// colon, values after one. `yesterday` and `today` are dates for the day filters. Members and
/// channels come from `members` / `channels` (each asked with what follows the colon).
pub(super) fn suggestions(word: &str, clock: Clock, members: &dyn Fn(&str) -> Vec<Sug>, channels: &dyn Fn(&str) -> Vec<Sug>) -> Vec<Sug> {
    let (minus, rest) = word.strip_prefix('-').map_or((false, word), |r| (true, r));
    let sign = if minus { "-" } else { "" };
    let Some((key, partial)) = rest.split_once(':') else {
        let q = rest.to_lowercase();
        return KEYS.iter().filter(|(k, _)| k.starts_with(&q) && (!minus || matches!(*k, "has" | "author_type" | "pinned"))).map(|(k, d)| sug(&format!("{k}:"), d, format!("{sign}{k}:"))).take(MAX_SUGS).collect();
    };
    let Some(key) = KEYS.iter().map(|(k, _)| *k).find(|k| k.eq_ignore_ascii_case(key)) else { return Vec::new() };
    let q = partial.trim_matches('"').to_lowercase();
    let inner = if q.starts_with('-') { "-" } else { "" };
    let pick = |names: &[&str]| -> Vec<Sug> { names.iter().filter(|n| n.starts_with(q.trim_start_matches('-'))).map(|n| sug(n, "", format!("{sign}{key}:{inner}{n} "))).collect() };
    let mut out = match key {
        "from" | "mentions" => {
            let mut rows = members(&q);
            if "me".starts_with(&q) {
                rows.insert(0, sug("me", "You", String::new()));
            }
            rows.into_iter().map(|r| Sug { insert: if r.insert.is_empty() { format!("{sign}{key}:me ") } else { format!("{sign}{key}:{} ", r.insert) }, ..r }).collect()
        }
        "in" => channels(&q).into_iter().map(|r| Sug { insert: format!("{sign}{key}:{} ", r.insert), ..r }).collect(),
        "has" => pick(&HAS),
        "author_type" => pick(&AUTHOR_TYPES),
        "pinned" => pick(&["true", "false"]),
        _ => {
            let day = |back: u64| clock.today().and_then(|d| d.checked_sub_days(chrono::Days::new(back))).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
            [("today", 0), ("yesterday", 1)].iter().filter(|(n, _)| n.starts_with(&q)).map(|(n, back)| sug(n, &day(*back), format!("{sign}{key}:{} ", day(*back)))).collect()
        }
    };
    // Typing all of a value that is already complete needs no list.
    out.retain(|s| s.insert.trim_end() != word);
    out.truncate(MAX_SUGS);
    out
}

/// The members and channels the box's suggestions draw on, from the loaded state.
pub(super) fn state_suggestions(state: &AppState, ch: Id, word: &str, clock: Clock) -> Vec<Sug> {
    let members = |q: &str| -> Vec<Sug> {
        autocomplete::suggest(state, ch, &format!("@{q}"), &|_| false).into_iter().take(MAX_SUGS).map(|r| Sug { insert: quote_if_spaced(&r.detail), label: r.label, detail: r.detail }).collect()
    };
    let channels = |q: &str| -> Vec<Sug> {
        if state.channels.get(&ch).is_none_or(|c| c.guild_id.is_none()) {
            return Vec::new();
        }
        autocomplete::suggest(state, ch, &format!("#{q}"), &|_| false).into_iter().take(MAX_SUGS).map(|r| Sug { insert: quote_if_spaced(&r.label), label: format!("#{}", r.label), detail: r.detail }).collect()
    };
    suggestions(word, clock, &members, &channels)
}

fn quote_if_spaced(name: &str) -> String {
    if name.chars().any(char::is_whitespace) { format!("\"{name}\"") } else { name.to_owned() }
}

/// Replaces the char range `range` of `text` with `insert`; returns the new cursor position.
pub(super) fn apply(text: &mut String, range: Range<usize>, insert: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = (range.start.min(chars.len()), range.end.min(chars.len()));
    // Text after the cursor stays; a space already there is not doubled.
    let after: String = chars[end..].iter().collect();
    let tail = if insert.ends_with(' ') { after.trim_start_matches(' ') } else { after.as_str() };
    let head: String = chars[..start].iter().collect();
    *text = format!("{head}{insert}{tail}");
    start + insert.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_790_000_000_000;

    fn user(name: &str) -> Result<Id, String> {
        match name {
            "alice" => Ok(Id(100_000_000_000_000_001)),
            "bob" => Ok(Id(100_000_000_000_000_002)),
            _ => Err(format!("No member named {name} is loaded here")),
        }
    }

    fn channel(name: &str) -> Result<Id, String> {
        (name == "general").then_some(Id(200_000_000_000_000_001)).ok_or_else(|| format!("No channel named {name} here"))
    }

    fn p(text: &str) -> Result<SearchQuery, String> {
        parse(text, &Env { me: Some(Id(7)), user: &user, channel: &channel, clock: Clock { now_ms: NOW, offset_secs: 0 } })
    }

    #[test]
    fn plain_text_is_the_content_and_unknown_words_with_a_colon_stay_in_it() {
        let q = p("hello  world https://x.y foo:bar").unwrap();
        assert_eq!(q.content.as_deref(), Some("hello world https://x.y foo:bar"));
        assert!(q.author_ids.is_empty() && q.has.is_empty());
        assert_eq!(p("").unwrap(), SearchQuery::default());
        assert_eq!(p("say \"from: me\" now").unwrap().content.as_deref(), Some("say \"from: me\" now"), "a quoted phrase is text");
    }

    #[test]
    fn members_channels_and_me_become_ids_and_a_space_after_the_colon_is_fine() {
        let q = p("from:alice mentions: bob in:general from:me rust").unwrap();
        assert_eq!(q.author_ids, [Id(100_000_000_000_000_001), Id(7)]);
        assert_eq!(q.mentions, [Id(100_000_000_000_000_002)]);
        assert_eq!(q.channel_ids, [Id(200_000_000_000_000_001)]);
        assert_eq!(q.content.as_deref(), Some("rust"));
        assert_eq!(p("FROM:Alice"), Err("No member named Alice is loaded here".into()), "the name is the member's, the key is not case sensitive");
        assert_eq!(p("from:alice from:alice").unwrap().author_ids.len(), 1, "no doubles");
        assert_eq!(p("from:").unwrap_err(), "Add a value after from:");
        assert_eq!(p("from:zed").unwrap_err(), "No member named zed is loaded here");
        assert_eq!(p("in:nowhere").unwrap_err(), "No channel named nowhere here");
        assert!(p("-from:alice").unwrap_err().contains("can't be turned around"));
        assert_eq!(p("from:100000000000000009").map(|q| q.author_ids[0]), Err("No member named 100000000000000009 is loaded here".into()), "ids are the resolver's business");
    }

    #[test]
    fn has_author_type_and_pinned_take_their_words_and_a_minus() {
        let q = p("has:image -has:link has:-embed author_type:bot -author_type:webhook pinned:true").unwrap();
        assert_eq!(q.has, ["image", "-link", "-embed"]);
        assert_eq!(q.author_type, ["bot", "-webhook"]);
        assert_eq!(q.pinned, Some(true));
        assert_eq!(p("-pinned:true").unwrap().pinned, Some(false));
        assert_eq!(p("pinned:no").unwrap().pinned, Some(false));
        assert!(p("has:cats").unwrap_err().starts_with("has: takes image,"));
        assert_eq!(p("author_type:alien").unwrap_err(), "author_type: takes user, bot, webhook");
        assert_eq!(p("pinned:maybe").unwrap_err(), "pinned: takes true or false");
        assert_eq!(p("-has:-link").unwrap().has, ["link"], "two minuses cancel");
    }

    #[test]
    fn dates_become_snowflake_bounds() {
        let day = |s: &str| day_start(s, Clock { now_ms: NOW, offset_secs: 0 }).unwrap();
        let start = day("2026-11-30");
        assert_eq!(p("before:2026-11-30").unwrap().max_id, Some(Id::from_timestamp_ms(start)));
        assert_eq!(p("after:2026-11-30").unwrap().min_id, Some(Id::from_timestamp_ms(start + DAY_MS)), "after a day means after all of it");
        let during = p("during:2026-11-30").unwrap();
        assert_eq!((during.min_id, during.max_id), (Some(Id::from_timestamp_ms(start)), Some(Id::from_timestamp_ms(start + DAY_MS))));
        assert_eq!(p("during:today").unwrap().min_id, p("after:yesterday").unwrap().min_id);
        // Both bounds: the tighter of each; none left is an error.
        let both = p("after:2026-11-01 before:2026-11-30 during:2026-11-15").unwrap();
        assert_eq!(both.min_id, Some(Id::from_timestamp_ms(day("2026-11-15"))));
        assert_eq!(both.max_id, Some(Id::from_timestamp_ms(day("2026-11-16"))));
        assert_eq!(p("after:2026-12-01 before:2026-11-01").unwrap_err(), "Those dates leave no days between them");
        assert_eq!(p("before:soon").unwrap_err(), "before: takes a date like 2026-11-30, today or yesterday");
        assert_eq!(p("before:2026-13-45").unwrap_err(), "before: takes a date like 2026-11-30, today or yesterday");
        assert!(p("-before:today").is_err());
    }

    #[test]
    fn token_spans_keep_quotes_together_and_tell_filters() {
        let t = "hi from:\"Ann Lee\"  -has:link x:y";
        let words: Vec<&str> = token_spans(t).into_iter().map(|r| &t[r]).collect();
        assert_eq!(words, ["hi", "from:\"Ann Lee\"", "-has:link", "x:y"]);
        assert_eq!(words.iter().map(|w| is_filter(w)).collect::<Vec<_>>(), [false, true, true, false]);
        assert!(token_spans("  ").is_empty() && token_spans("").is_empty());
        assert_eq!(token_spans("é a"), [0..2, 3..4], "byte ranges");
    }

    #[test]
    fn days_are_local_days() {
        // 23:30 UTC on day 20717 is 00:30 on day 20718 one hour east, and still 20717 one hour west.
        let (east, west) = (Clock { now_ms: 20_718 * DAY_MS - 1_800_000, offset_secs: 3600 }, Clock { now_ms: 20_718 * DAY_MS - 1_800_000, offset_secs: -3600 });
        assert_eq!(day_start("today", east), Some(20_718 * DAY_MS - 3_600_000), "the local midnight, an hour before the UTC one");
        assert_eq!(day_start("today", west), Some(20_717 * DAY_MS + 3_600_000));
        assert_eq!(day_start("yesterday", east), Some(20_717 * DAY_MS - 3_600_000));
        assert_eq!(day_start("2026-11-30", east).unwrap() % DAY_MS, 23 * 3_600_000, "a typed date starts at local midnight");
        let dates = suggestions("during:", east, &members, &channels);
        assert_eq!(dates[0].detail, chrono::DateTime::from_timestamp_millis((20_718 * DAY_MS) as i64).unwrap().format("%Y-%m-%d").to_string());
        assert_ne!(dates[0].detail, suggestions("during:", west, &members, &channels)[0].detail);
    }

    #[test]
    fn a_quoted_value_may_hold_spaces() {
        let user = |n: &str| if n == "Ann Lee" { Ok(Id(5)) } else { Err("no".to_owned()) };
        let q = parse("from:\"Ann Lee\" hi", &Env { me: None, user: &user, channel: &channel, clock: Clock { now_ms: NOW, offset_secs: 0 } }).unwrap();
        assert_eq!((q.author_ids, q.content.as_deref()), (vec![Id(5)], Some("hi")));
    }

    fn members(q: &str) -> Vec<Sug> {
        ["alice", "alan"].iter().filter(|n| n.starts_with(q)).map(|n| sug(&n.to_uppercase(), n, (*n).to_owned())).collect()
    }

    fn channels(q: &str) -> Vec<Sug> {
        ["general", "help"].iter().filter(|n| n.starts_with(q)).map(|n| sug(&format!("#{n}"), "Text", (*n).to_owned())).collect()
    }

    fn s(word: &str) -> Vec<(String, String)> {
        suggestions(word, Clock { now_ms: NOW, offset_secs: 0 }, &members, &channels).into_iter().map(|s| (s.label, s.insert)).collect()
    }

    #[test]
    fn suggestions_offer_filter_names_then_their_values() {
        assert_eq!(s("").len(), KEYS.len(), "nothing typed: every filter is listed");
        assert_eq!(s("")[0], ("from:".into(), "from:".into()));
        assert!(s("-").iter().all(|r| ["has:", "author_type:", "pinned:"].contains(&r.0.as_str())));
        assert_eq!(s("fr"), [("from:".into(), "from:".into())]);
        assert_eq!(s("a").iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["after:", "author_type:"]);
        assert!(s("zz").is_empty() && s("zz:").is_empty());
        assert_eq!(s("from:al"), [("ALICE".into(), "from:alice ".into()), ("ALAN".into(), "from:alan ".into())]);
        assert_eq!(s("from:m")[0], ("me".into(), "from:me ".into()));
        assert_eq!(s("in:g"), [("#general".into(), "in:general ".into())]);
        assert_eq!(s("has:i"), [("image".into(), "has:image ".into())]);
        assert_eq!(s("-has:l"), [("link".into(), "-has:link ".into())], "a minus stays");
        assert_eq!(s("has:-l"), [("link".into(), "has:-link ".into())]);
        assert_eq!(s("pinned:t"), [("true".into(), "pinned:true ".into())]);
        assert_eq!(s("-fr"), Vec::<(String, String)>::new(), "from can't be turned around");
        let dates = suggestions("before:", Clock { now_ms: NOW, offset_secs: 0 }, &members, &channels);
        assert_eq!(dates.iter().map(|d| d.label.as_str()).collect::<Vec<_>>(), ["today", "yesterday"]);
        assert!(dates[0].insert.starts_with("before:20") && dates[0].detail.len() == 10);
        assert!(s("has:image").is_empty(), "a finished value needs no list");
    }

    #[test]
    fn a_picked_suggestion_replaces_the_word_and_keeps_the_rest() {
        let mut t = "rust fr more".to_owned();
        let range = word_at(&t, 7);
        assert_eq!(range, 5..7);
        let caret = apply(&mut t, range, "from:");
        assert_eq!((t.as_str(), caret), ("rust from: more", 10));
        let mut t = "from:al x".to_owned();
        let caret = apply(&mut t, 0..7, "from:alice ");
        assert_eq!((t.as_str(), caret), ("from:alice x", 11), "no double space");
        let mut t = "ab".to_owned();
        assert_eq!(apply(&mut t, word_at("ab", 99), "has: "), 5);
        assert_eq!(word_at("a b", 0), 0..0);
        assert_eq!(word_end("from:alxyz b", 7), 10, "the rest of the word");
        assert_eq!(word_end("ab", 2), 2);
        assert_eq!(member_value("-from:\"@Al"), Some("Al".into()));
        assert_eq!(member_value("mentions:"), None);
        assert_eq!(member_value("in:gen"), None);
        assert_eq!(word_at("a bé", 4), 2..4);
    }
}
