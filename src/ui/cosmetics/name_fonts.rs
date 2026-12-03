//! The display-name fonts (docs/COSMETICS_NOTES.md §7): twelve faces besides the default one.
//! Discord's web app serves them as WOFF2 files named by hash. Rustcord never bundles or commits
//! one: the first styled name that needs a font starts one background fetch (not offline, not
//! more than once a week; a failed lookup does not count as one), which finds the faces in the web app's
//! stylesheets by family name, keeps the original files in the cache folder
//! (`fonts/name-styles/<hash>.woff2` and `manifest.json`) and decodes them in memory at every
//! start (the way gg sans is handled, `theme/fonts.rs`). Until a face is ready the name draws as
//! before (8Bit and Mainframe in the monospace face, the others in the UI font).
//!
//! Discord's stylesheet names the faces with its UI names (Sakura, Jellybean, Modern, Medieval,
//! 8Bit, Vampyre, Tempo, Monkey Bars, Mainframe, Headbang, Journal, Pricedown; css337, Dec 2026).
//! They match exactly after normalizing; the public names (Zilla Slab, ...) are only a fallback.
//! A lookup that finds none does not count as the weekly check.
//!
//! The faces reach egui through a `FontProvider`, so they survive `set_fonts` (theme changes) and
//! need no change in the theme code: `FontFamily::Name("dn<id>")` is only handed out once the
//! face is decoded and valid (epaint panics on a font it cannot parse).

use crate::theme::fonts::{css_faces, file, plain_hash};
use egui::{FontData, FontFamily, FontInsert};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// One display-name font: its id, its Discord stylesheet family and the public font's name (both
/// normalized, see `normalized`), the weight it is shown in and Discord's letter spacing in em.
pub struct NameFont {
    pub id: u32,
    family: &'static str,
    public: &'static str,
    weight: u16,
    pub spacing: f32,
}

const fn nf(id: u32, family: &'static str, public: &'static str, weight: u16, spacing: f32) -> NameFont {
    NameFont { id, family, public, weight, spacing }
}

/// The picker order of COSMETICS_NOTES §7 without the default face (11, the UI font), then 17
/// (Pricedown, a campaign font the picker does not offer).
pub const FONTS: [NameFont; 12] = [
    nf(12, "tempo", "zillaslab", 600, 0.03),
    nf(3, "sakura", "cherrybomb", 400, 0.04),
    nf(4, "jellybean", "chicle", 400, 0.0),
    nf(6, "modern", "museomoderno", 500, 0.01),
    nf(7, "medieval", "neocastel", 400, 0.02),
    nf(8, "8bit", "pixelify", 400, 0.02),
    nf(10, "vampyre", "sinistre", 400, 0.01),
    nf(13, "monkeybars", "playpen", 700, 0.0),
    nf(14, "mainframe", "orbitron", 700, 0.03),
    nf(15, "headbang", "newrocker", 400, 0.0),
    nf(16, "journal", "kalam", 700, 0.0),
    nf(17, "pricedown", "pricedown", 700, 0.0),
];

/// Discord's letter spacing of a font in em (0 for the default face and unknown ids).
pub fn spacing_em(id: u32) -> f32 {
    FONTS.iter().find(|f| f.id == id).map_or(0.0, |f| f.spacing)
}

const ORIGIN: &str = "https://discord.com";
/// A name-style font is 20-100 KB as WOFF2.
const MAX_WOFF2: usize = 2 * 1024 * 1024;
/// Stylesheets looked at, newest last, for the faces.
const SHEETS: usize = 8;
/// Without a missing cached file, the stylesheets are not looked at again for this long.
const RECHECK: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Default)]
struct State {
    started: bool,
    /// Decoded faces by font id.
    faces: HashMap<u32, FontData>,
    /// The stylesheets were last looked at (unix seconds).
    checked: Option<u64>,
    fetching: bool,
    /// One fetch per run.
    tried: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the picker says about a font.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Availability {
    Ready,
    Fetching,
    Missing,
}

pub fn availability(id: u32) -> Availability {
    let s = state();
    if s.faces.contains_key(&id) {
        Availability::Ready
    } else if s.fetching {
        Availability::Fetching
    } else {
        Availability::Missing
    }
}

/// The family a font draws in, once its face is ready; the first ask of a run loads the cache and
/// may start the fetch. None: use the stand-in.
pub fn family(ctx: &egui::Context, id: u32) -> Option<FontFamily> {
    FONTS.iter().find(|f| f.id == id)?;
    start(ctx);
    let mut s = state();
    if s.faces.contains_key(&id) {
        return Some(family_of(id));
    }
    // Unit tests neither read the real cache nor go to the network.
    if !cfg!(test) && !s.fetching && !s.tried && !crate::config::offline_mode() && due(s.checked, now_secs()) {
        s.tried = true;
        s.fetching = spawn(ctx.clone());
    }
    None
}

fn family_of(id: u32) -> FontFamily {
    FontFamily::Name(format!("dn{id}").into())
}

/// Once per run: the provider egui asks for these families, and the cached faces.
fn start(ctx: &egui::Context) {
    let mut s = state();
    if std::mem::replace(&mut s.started, true) {
        return;
    }
    let (mut faces, checked) = if cfg!(test) { (HashMap::new(), None) } else { load_cache(&dir()) };
    demo_faces(&mut faces);
    s.faces = faces;
    s.checked = checked;
    drop(s);
    ctx.add_font_provider(std::sync::Arc::new(Provider));
}

/// Hands egui the face of a `dn<id>` family.
struct Provider;

impl egui::epaint::text::FontProvider for Provider {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        let FontFamily::Name(name) = family else { return Vec::new() };
        let Some(id) = name.strip_prefix("dn").and_then(|n| n.parse::<u32>().ok()) else { return Vec::new() };
        state().faces.get(&id).map(|data| FontInsert::new(&format!("dn-{id}"), data.clone(), Vec::new())).into_iter().collect()
    }
}

/// Test hook `RUSTCORD_NAV_DEMO=namefonts` (offline only): stock Windows fonts stand in for some
/// faces, so the provider path and the picker show without a download. Nothing is cached.
fn demo_faces(faces: &mut HashMap<u32, FontData>) {
    if !crate::config::offline_mode() || !super::super::sidebar::nav_demo("namefonts") {
        return;
    }
    let Some(root) = std::env::var_os("WINDIR") else { return };
    for (id, file) in [(12, "georgia.ttf"), (3, "comic.ttf"), (4, "impact.ttf"), (14, "consola.ttf"), (16, "segoesc.ttf"), (17, "ariblk.ttf")] {
        if let Some(data) = std::fs::read(Path::new(&root).join("Fonts").join(file)).ok().and_then(|b| decode(&b)) {
            faces.insert(id, data);
        }
    }
}

/// Test hook (same switch as `demo_faces`): the fixture's people wear display-name styles, so
/// every effect shows offline: me font 17 toon C32AFF, Alice neon, Bob pop, Cara gummy, dan_ops prism.
pub fn demo_style(user: crate::model::Id) -> Option<crate::model::NameStyle> {
    if !crate::config::offline_mode() || !super::super::sidebar::nav_demo("namefonts") {
        return None;
    }
    let (font, effect, colors): (u32, u32, &[u32]) = match user.0.checked_sub(1_565_443_437_363_200_000)? {
        1 => (17, 4, &[0xC32AFF]),
        2 => (14, 3, &[]),
        3 => (3, 5, &[0x0FCF86]),
        4 => (12, 8, &[0xE9A9D5, 0xA9DDF0, 0xB9A7EE, 0xB9EACB]),
        5 => (16, 7, &[0xFE9242, 0x35ED7E, 0xFFE047, 0xFF4CD2, 0x5865F2]),
        _ => return None,
    };
    Some(crate::model::NameStyle { font_id: Some(font), effect_id: Some(effect), colors: colors.to_vec() })
}

fn dir() -> PathBuf {
    crate::config::paths().cache_dir.join("fonts").join("name-styles")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether the stylesheets are worth another look.
fn due(checked: Option<u64>, now: u64) -> bool {
    checked.is_none_or(|t| now.saturating_sub(t) >= RECHECK.as_secs())
}

/// When the stylesheets were last looked at, if that lookup found fonts: an empty one (or none)
/// is not a check, so a manifest written by an older build with no fonts is due again.
fn checked(m: &Manifest) -> Option<u64> {
    (m.checked > 0 && !m.fonts.is_empty()).then_some(m.checked)
}

/// `manifest.json`: (font id, asset hash) of what was found, and when the stylesheets were looked at.
#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    checked: u64,
    fonts: Vec<(u32, String)>,
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    let m: Manifest = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).ok()?).ok()?;
    Some(Manifest { fonts: m.fonts.into_iter().filter(|(id, h)| FONTS.iter().any(|f| f.id == *id) && plain_hash(h)).collect(), ..m })
}

/// The cached faces the manifest lists (a missing or undecodable file is skipped) and when the
/// stylesheets were last looked at.
fn load_cache(dir: &Path) -> (HashMap<u32, FontData>, Option<u64>) {
    let Some(m) = read_manifest(dir) else { return (HashMap::new(), None) };
    let faces = m.fonts.iter().filter_map(|(id, hash)| Some((*id, decode(&std::fs::read(dir.join(file(hash))).ok()?)?))).collect();
    (faces, checked(&m))
}

/// WOFF2 (or a plain sfnt) to a font epaint can parse, with a Latin `A`: nothing else may reach it.
fn decode(bytes: &[u8]) -> Option<FontData> {
    use skrifa::MetadataProvider;
    let ttf = crate::theme::fonts::to_sfnt(bytes, true)?;
    let font = skrifa::FontRef::new(&ttf).ok()?;
    font.charmap().map('A').is_some_and(|g| g.to_u32() != 0).then(|| FontData::from_owned(ttf))
}

/// The fetch on a thread of its own; false if it could not start.
fn spawn(ctx: egui::Context) -> bool {
    let run = move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let found = rt.ok().and_then(|rt| rt.block_on(fetch(&dir())));
        let mut s = state();
        s.fetching = false;
        if let Some((faces, checked)) = found {
            s.checked = Some(checked);
            let grew = faces.keys().any(|id| !s.faces.contains_key(id));
            s.faces.extend(faces);
            drop(s);
            if grew {
                // Asks the providers for their families again, then draws the names anew.
                ctx.add_font_provider(std::sync::Arc::new(Provider));
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        }
    };
    std::thread::Builder::new().name("rc-name-fonts".into()).spawn(run).is_ok()
}

/// The missing listed files by hash, then (when due) a look at the stylesheets for the fonts
/// still lacking. Everything found is cached; the manifest is written last.
async fn fetch(dir: &Path) -> Option<(HashMap<u32, FontData>, u64)> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().ok()?;
    let mut manifest = read_manifest(dir).unwrap_or_default();
    let mut faces: HashMap<u32, FontData> = HashMap::new();
    for (id, hash) in &manifest.fonts {
        let cached = std::fs::read(dir.join(file(hash))).ok().and_then(|b| decode(&b));
        let face = match cached {
            Some(f) => Some(f),
            None => download(&http, dir, hash).await,
        };
        faces.extend(face.map(|f| (*id, f)));
    }
    let now = now_secs();
    let lacking = FONTS.iter().any(|f| !faces.contains_key(&f.id));
    if lacking && due(checked(&manifest), now) {
        let found = rediscover(&http).await;
        for (id, hash) in found.iter().flatten() {
            if faces.contains_key(id) {
                continue;
            }
            if let Some(f) = download(&http, dir, hash).await {
                faces.insert(*id, f);
                manifest.fonts.retain(|(i, _)| i != id);
                manifest.fonts.push((*id, hash.clone()));
            }
        }
        // A failed or empty lookup (no network, no face found) is not a check: it is tried again at the next start.
        if found.as_ref().is_some_and(|f| !f.is_empty()) {
            manifest.checked = now;
        }
        if let Ok(json) = serde_json::to_vec(&manifest)
            && let Err(e) = crate::config::write_atomic(&dir.join("manifest.json"), &json)
        {
            eprintln!("rustcord: name-style font manifest not saved: {e}");
        }
    }
    Some((faces, if manifest.checked > 0 { manifest.checked } else { now }))
}

/// `GET https://discord.com/assets/<hash>.woff2`, kept as is (the original file) once it decodes.
async fn download(http: &reqwest::Client, dir: &Path, hash: &str) -> Option<FontData> {
    let resp = http.get(format!("{ORIGIN}/assets/{}", file(hash))).send().await.ok()?;
    if !resp.status().is_success() || resp.content_length().is_some_and(|l| l > MAX_WOFF2 as u64) {
        return None;
    }
    let bytes = resp.bytes().await.ok().filter(|b| b.len() <= MAX_WOFF2)?;
    let face = decode(&bytes)?;
    if let Err(e) = crate::config::write_atomic(&dir.join(file(hash)), &bytes) {
        eprintln!("rustcord: name-style font cache write failed: {e}");
    }
    Some(face)
}

/// (font id, hash) found in the web app's newest stylesheets; None when the page or every sheet
/// could not be loaded.
async fn rediscover(http: &reqwest::Client) -> Option<Vec<(u32, String)>> {
    let html = http.get(format!("{ORIGIN}/app")).send().await.ok()?.text().await.ok()?;
    let sheets: Vec<&str> = html.split("<link href=\"").skip(1).filter_map(|s| s.split('"').next()).filter(|h| h.starts_with("/assets/") && h.ends_with(".css")).collect();
    let mut found: Vec<(u32, String)> = Vec::new();
    let mut loaded = false;
    for css in sheets.iter().rev().take(SHEETS) {
        let Some(body) = async { http.get(format!("{ORIGIN}{css}")).send().await.ok()?.text().await.ok() }.await else { continue };
        loaded = true;
        for (id, hash) in faces_in_css(&body) {
            if !found.iter().any(|(i, _)| *i == id) {
                found.push((id, hash));
            }
        }
        if found.len() == FONTS.len() {
            break;
        }
    }
    loaded.then_some(found)
}

/// Lowercase letters and digits of a family name, accents of Latin vowels folded: "Néo-Castel" -> "neocastel".
fn normalized(family: &str) -> String {
    family
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'á' | 'à' | 'â' | 'ä' => 'a',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            c => c,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Whether a `unicode-range` value (`U+0000-00FF,U+0131`) covers `c`; no range covers everything.
fn covers(range: Option<&str>, c: u32) -> bool {
    let Some(range) = range else { return true };
    range.split(',').any(|part| {
        let Some(body) = part.trim().strip_prefix("U+").or_else(|| part.trim().strip_prefix("u+")) else { return false };
        let hex = |s: &str, fill: char| u32::from_str_radix(&s.replace('?', &fill.to_string()), 16).ok();
        match body.split_once('-') {
            Some((a, b)) => hex(a, '0').zip(hex(b, 'f')).is_some_and(|(lo, hi)| (lo..=hi).contains(&c)),
            None => hex(body, '0').zip(hex(body, 'f')).is_some_and(|(lo, hi)| (lo..=hi).contains(&c)),
        }
    })
}

/// For each font, the hash of its best upright face in `css`: the family is the font's Discord
/// name (else the public name is contained in it), the file is `/assets/<hash>.woff2`, the face
/// covers a Latin `A`, and the weight is the nearest to the one the font is shown in.
fn faces_in_css(css: &str) -> Vec<(u32, String)> {
    let mut best: HashMap<u32, ((u8, u16), String)> = HashMap::new();
    for face in css_faces(css) {
        if face.style.is_some_and(|s| s.trim() != "normal") || !covers(face.range, 'A' as u32) {
            continue;
        }
        let family = normalized(face.family);
        let weight: u16 = face.weight.and_then(|w| w.split_whitespace().next()?.parse().ok()).unwrap_or(400);
        for f in FONTS.iter() {
            let rank = if family == f.family { 0 } else if family.contains(f.public) { 1 } else { continue };
            let score = (rank, weight.abs_diff(f.weight));
            if best.get(&f.id).is_none_or(|(s, _)| score < *s) {
                best.insert(f.id, (score, face.hash.to_owned()));
            }
        }
    }
    let mut out: Vec<(u32, String)> = best.into_iter().map(|(id, (_, h))| (id, h)).collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_names_match_without_case_spaces_or_accents() {
        assert_eq!(normalized("\"Zilla Slab\""), "zillaslab");
        assert_eq!(normalized("Néo-Castel"), "neocastel");
        assert_eq!(normalized("DN Pixelify Sans"), "dnpixelifysans");
    }

    #[test]
    fn the_stylesheet_gives_each_font_its_nearest_latin_face() {
        let css = concat!(
            "a{}@font-face{font-family:Zilla Slab;font-style:normal;font-weight:400;src:url(\"/assets/aaaaaaaa11111111.woff2\") format(\"woff2\")}",
            "@font-face{font-family:Zilla Slab;font-style:normal;font-weight:600;src:url(\"/assets/bbbbbbbb22222222.woff2\") format(\"woff2\")}",
            "@font-face{font-family:Zilla Slab;font-style:italic;font-weight:600;src:url(\"/assets/cccccccc33333333.woff2\") format(\"woff2\")}",
            "@font-face{font-family:\"Orbitron\";font-weight:400 900;unicode-range:U+0400-045F;src:url(/assets/dddddddd44444444.woff2) format(\"woff2\")}",
            "@font-face{font-family:\"Orbitron\";font-weight:400 900;unicode-range:U+0000-00FF,U+0131;src:url(/assets/eeeeeeee55555555.woff2) format(\"woff2\")}",
            "@font-face{font-family:gg sans;font-style:normal;font-weight:400;src:url(\"/assets/66d715454104d24e.woff2\") format(\"woff2\")}",
            "@font-face{font-family:Kalam;font-weight:700;src:url(\"/assets/../../evil.woff2\") format(\"woff2\")}",
            "@font-face{font-family:Chicle;font-weight:400;src:url(\"https://evil.test/x.woff2\") format(\"woff2\")}",
        );
        assert_eq!(faces_in_css(css), vec![(12, "bbbbbbbb22222222".to_owned()), (14, "eeeeeeee55555555".to_owned())]);
    }

    #[test]
    fn unicode_ranges() {
        let a = 'A' as u32;
        assert!(covers(None, a) && covers(Some("U+0000-00FF,U+0131"), a) && covers(Some("u+41"), a) && covers(Some("U+4?"), a));
        assert!(!covers(Some("U+0400-045F"), a) && !covers(Some("U+4A-FF"), a) && !covers(Some("nonsense"), a));
    }

    #[test]
    fn the_stylesheets_are_looked_at_once_a_week() {
        assert!(due(None, 5));
        assert!(!due(Some(1_000), 1_000 + RECHECK.as_secs() - 1));
        assert!(due(Some(1_000), 1_000 + RECHECK.as_secs()));
        assert!(!due(Some(1_000), 10), "a clock that went back does not make it due");
    }

    #[test]
    fn nothing_that_is_not_a_font_reaches_egui() {
        assert!(decode(b"").is_none());
        assert!(decode(b"wOF2 not really").is_none());
        assert!(decode(b"<html>404</html>").is_none());
    }

    #[test]
    fn the_cache_lists_only_what_decodes() {
        let dir = std::env::temp_dir().join(format!("rc-name-fonts-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load_cache(&dir).0.is_empty() && load_cache(&dir).1.is_none(), "no manifest yet");
        // One listed file is missing, one is garbage, one id is not a font of ours, one hash is unsafe.
        std::fs::write(dir.join(file("badbadbad0")), b"not a font").unwrap();
        let m = Manifest { checked: 42, fonts: vec![(12, "gonegone01".into()), (3, "badbadbad0".into()), (99, "abcdefgh12".into()), (14, "../../etc".into())] };
        std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        let (faces, checked) = load_cache(&dir);
        assert!(faces.is_empty());
        assert_eq!(checked, Some(42));
        assert_eq!(read_manifest(&dir).unwrap().fonts.len(), 2, "unknown ids and unsafe hashes are dropped");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_font_has_a_safe_key() {
        assert!(FONTS.iter().all(|f| plain_hash(&format!("abcdefgh{}", f.id))));
    }

    #[test]
    fn discord_family_names_find_all_twelve() {
        let rule = |fam: &str, w: u16, h: &str| format!("@font-face{{font-family:{fam};font-style:normal;font-weight:{w};src:url(\"/assets/{h}.woff2\") format(\"woff2\")}}");
        let real = [
            ("Sakura", 400, "33d4f12a85e1f736"),
            ("Jellybean", 400, "e6f5f44abb520735"),
            ("Modern", 500, "c560709c3470bb66"),
            ("Medieval", 400, "52b541f86401a5b6"),
            ("\"8Bit\"", 400, "69c735ca5c604de7"),
            ("Vampyre", 400, "8f20cb550d739cea"),
            ("Tempo", 600, "27b34a77ba5d693e"),
            ("Monkey Bars", 700, "45ef50dce38a931a"),
            ("Mainframe", 700, "4841dace333e9054"),
            ("Headbang", 400, "c00df4f25667809b"),
            ("Journal", 700, "aa59ae54ce7e540a"),
            ("Pricedown", 700, "a7bafac436428e6c"),
        ];
        let mut css = rule("Zilla Slab", 600, "bbbbbbbb22222222");
        for (f, w, h) in real {
            css.push_str(&rule(f, w, h));
        }
        let got = faces_in_css(&css);
        let want: Vec<(u32, String)> = [(3, "33d4f12a85e1f736"), (4, "e6f5f44abb520735"), (6, "c560709c3470bb66"), (7, "52b541f86401a5b6"), (8, "69c735ca5c604de7"), (10, "8f20cb550d739cea"), (12, "27b34a77ba5d693e"), (13, "45ef50dce38a931a"), (14, "4841dace333e9054"), (15, "c00df4f25667809b"), (16, "aa59ae54ce7e540a"), (17, "a7bafac436428e6c")]
            .map(|(i, h)| (i, h.to_owned()))
            .to_vec();
        assert_eq!(got, want);
    }

    #[test]
    fn an_empty_lookup_is_not_a_check() {
        assert_eq!(checked(&Manifest { checked: 1000, fonts: vec![] }), None);
        assert!(due(checked(&Manifest { checked: 1000, fonts: vec![] }), 1001));
        assert_eq!(checked(&Manifest { checked: 1000, fonts: vec![(3, "abcdefgh12".into())] }), Some(1000));
        let dir = std::env::temp_dir().join(format!("rc-name-fonts-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), br#"{"checked":1000,"fonts":[]}"#).unwrap();
        assert_eq!(load_cache(&dir).1, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn letter_spacing_is_discords() {
        assert_eq!(spacing_em(3), 0.04);
        assert_eq!(spacing_em(11), 0.0);
    }
}
