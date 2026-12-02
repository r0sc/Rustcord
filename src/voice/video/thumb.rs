//! The Go Live picker's thumbnails: one small picture per monitor and window, grabbed one at a
//! time while the picker is open (`VideoCommand::Thumbnails`, answered by writing here, the UI
//! reads `get`). Local only: nothing is sent, nothing is kept after the picker closes (`clear`).
//! Capture devices have none (opening a capture card or a camera just to list it would light it).
//!
//! Offline mode (and every unit test) never captures: `grab_one` makes a synthetic test pattern, so a
//! screenshot run never shows the owner's real windows.

use super::{ScreenSource, capture};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// The box a thumbnail fits in (16:9).
pub const WIDTH: u32 = 240;
pub const HEIGHT: u32 = 135;
/// Sources grabbed per request: what one page of the picker shows.
pub const MAX_PER_REQUEST: usize = 9;

/// One thumbnail, tightly packed RGBA. `seq` grows with every grab (a texture reloads when it changes).
#[derive(Debug, PartialEq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

static STORE: LazyLock<Mutex<HashMap<ScreenSource, Arc<Thumb>>>> = LazyLock::new(Mutex::default);
static SEQ: AtomicU64 = AtomicU64::new(1);
/// Grows with every `clear`: a grab that started before one is dropped when it lands, not shown.
static EPOCH: AtomicU64 = AtomicU64::new(0);

/// The latest thumbnail of a source, if one was grabbed since the picker opened.
pub fn get(source: ScreenSource) -> Option<Arc<Thumb>> {
    STORE.lock().unwrap_or_else(PoisonError::into_inner).get(&source).cloned()
}

/// The picker closed: drop every picture.
pub fn clear() {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    EPOCH.fetch_add(1, Ordering::AcqRel);
    store.clear();
}

/// Stores a grab that started in `epoch`; false (dropped) when the picker was cleared since.
fn put(epoch: u64, source: ScreenSource, width: u32, height: u32, rgba: Vec<u8>) -> bool {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    if EPOCH.load(Ordering::Acquire) != epoch {
        return false;
    }
    store.insert(source, Arc::new(Thumb { width, height, rgba, seq: SEQ.fetch_add(1, Ordering::Relaxed) }));
    true
}

static WAKE: Mutex<Option<egui::Context>> = Mutex::new(None);

/// The UI to redraw when a grab finishes (the picker sets it with every request).
pub fn wake_with(ctx: &egui::Context) {
    *WAKE.lock().unwrap_or_else(PoisonError::into_inner) = Some(ctx.clone());
}

static BUSY: AtomicBool = AtomicBool::new(false);

/// `VideoCommand::Thumbnails`: grabs on a blocking thread, unless the last request is still running
/// (the picker asks again soon enough).
pub fn request(sources: Vec<ScreenSource>) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let epoch = EPOCH.load(Ordering::Acquire);
    tokio::task::spawn_blocking(move || {
        refresh_in(epoch, &sources);
        BUSY.store(false, Ordering::Release);
        if let Some(ctx) = WAKE.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            ctx.request_repaint();
        }
    });
}

/// Grabs a picture of each source (blocking: call it from `spawn_blocking`). A source that gives no
/// frame (a minimized window, one that closed) keeps its last picture, or none.
#[cfg(test)]
pub fn refresh(sources: &[ScreenSource]) {
    refresh_in(EPOCH.load(Ordering::Acquire), sources);
}

fn refresh_in(epoch: u64, sources: &[ScreenSource]) {
    for &source in sources.iter().take(MAX_PER_REQUEST) {
        if EPOCH.load(Ordering::Acquire) != epoch {
            return;
        }
        if let Some((w, h, rgba)) = grab_one(source) {
            put(epoch, source, w, h, rgba);
        }
    }
}

fn grab_one(source: ScreenSource) -> Option<(u32, u32, Vec<u8>)> {
    match source {
        ScreenSource::Device(_) => None,
        _ if cfg!(test) || crate::config::offline_mode() => Some(test_pattern(source)),
        _ => capture::grab(source).ok(),
    }
}

/// The size a `width` x `height` picture is shrunk to: inside the box, same proportions.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn fit(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let scale = (WIDTH as f32 / width as f32).min(HEIGHT as f32 / height as f32).min(1.0);
    (((width as f32 * scale).round() as u32).max(1), ((height as f32 * scale).round() as u32).max(1))
}

/// A BGRA frame (`stride` bytes per row) shrunk into the box as RGBA: each output pixel is the
/// mean of 2 x 2 samples spread over its source area. None for an empty or short frame.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn shrink_bgra(width: u32, height: u32, stride: usize, data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h) = fit(width, height);
    if w == 0 || stride < width as usize * 4 || data.len() < stride * (height as usize - 1) + width as usize * 4 {
        return None;
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let sx = (((x as f32 + dx) * width as f32 / w as f32) as usize).min(width as usize - 1);
                let sy = (((y as f32 + dy) * height as f32 / h as f32) as usize).min(height as usize - 1);
                let px = &data[sy * stride + sx * 4..][..3];
                (sum[0], sum[1], sum[2]) = (sum[0] + u32::from(px[2]), sum[1] + u32::from(px[1]), sum[2] + u32::from(px[0]));
            }
            out.extend_from_slice(&[(sum[0] / 4) as u8, (sum[1] / 4) as u8, (sum[2] / 4) as u8, 255]);
        }
    }
    Some((w, h, out))
}

/// The synthetic source of offline runs: a desktop with two windows, tinted by the source so the
/// cards differ (a monitor is bluer, a window greener).
pub fn test_pattern(source: ScreenSource) -> (u32, u32, Vec<u8>) {
    let (n, tint) = match source {
        ScreenSource::Monitor(n) => (n, [20u8, 40, 90]),
        ScreenSource::Window(n) => (n, [20u8, 80, 50]),
        ScreenSource::Device(n) => (n, [90u8, 40, 40]),
    };
    let (w, h) = (WIDTH, HEIGHT);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let inside = |l: f32, t: f32, r: f32, b: f32| fx > l && fx < r && fy > t && fy < b;
            let shade = (n % 5) as f32 * 0.04;
            let rgb = if fy > 0.93 {
                [24, 24, 30]
            } else if inside(0.08 + shade, 0.1, 0.55 + shade, 0.7) {
                if fy < 0.17 { [60, 64, 80] } else { [235, 235, 240] }
            } else if inside(0.45, 0.3, 0.9, 0.85) {
                if fy < 0.37 { [50, 50, 56] } else { [30, 30, 36] }
            } else {
                [tint[0] + (60.0 * fx) as u8, tint[1] + (50.0 * fy) as u8, tint[2] + 50]
            };
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit_the_box_and_keep_their_proportions() {
        assert_eq!(fit(2560, 1440), (240, 135));
        assert_eq!(fit(1920, 1200), (216, 135), "taller than 16:9: the height limits");
        assert_eq!(fit(100, 50), (100, 50), "never enlarged");
        assert_eq!(fit(3, 1000), (1, 135));
        assert_eq!(fit(0, 5), (0, 0));
    }

    #[test]
    fn shrinking_swaps_blue_and_red_and_respects_the_stride() {
        // 4 x 2 BGRA with 4 bytes of row padding: left half pure blue, right half pure red.
        let (w, h, stride) = (4u32, 2u32, 20usize);
        let mut data = vec![0u8; stride * h as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let px = if x < 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
                data[y * stride + x * 4..][..4].copy_from_slice(&px);
            }
        }
        let (tw, th, rgba) = shrink_bgra(w, h, stride, &data).unwrap();
        assert_eq!((tw, th, rgba.len()), (4, 2, 32), "small pictures are not enlarged");
        assert_eq!(&rgba[..4], &[0, 0, 255, 255], "blue stays blue after BGRA to RGBA");
        assert_eq!(&rgba[12..16], &[255, 0, 0, 255]);
        assert!(shrink_bgra(w, h, stride, &data[..10]).is_none(), "a short frame");
        assert!(shrink_bgra(0, h, stride, &data).is_none());
    }

    #[test]
    fn a_big_frame_is_averaged_down() {
        // 480 x 270, every other column white: the mean is grey.
        let (w, h) = (480usize, 270usize);
        let mut data = vec![0u8; w * h * 4];
        for (i, px) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if i % 2 == 0 { 255 } else { 0 };
            *px = [v, v, v, 255];
        }
        let (tw, th, rgba) = shrink_bgra(w as u32, h as u32, w * 4, &data).unwrap();
        assert_eq!((tw, th), (240, 135));
        let mid = &rgba[((th / 2 * tw + tw / 2) * 4) as usize..][..3];
        assert!(mid.iter().all(|&c| (100..160).contains(&c)), "{mid:?}");
    }

    #[test]
    fn refresh_stores_a_picture_per_monitor_and_window_but_none_for_devices() {
        let (m, w, d) = (ScreenSource::Monitor(900_001), ScreenSource::Window(900_002), ScreenSource::Device(900_003));
        refresh(&[m, w, d]);
        let (tm, tw) = (get(m).unwrap(), get(w).unwrap());
        assert_eq!((tm.width, tm.height, tm.rgba.len()), (WIDTH, HEIGHT, (WIDTH * HEIGHT * 4) as usize));
        assert_ne!(tm.rgba, tw.rgba, "the cards differ");
        assert!(get(d).is_none(), "a capture device is never opened for a picture");
        let before = tm.seq;
        refresh(&[m]);
        assert!(get(m).unwrap().seq > before, "a new grab is a new sequence number");
    }

    #[test]
    fn a_grab_that_lands_after_clear_is_dropped() {
        let s = ScreenSource::Window(920_001);
        // A grab from before a `clear` carries an older epoch (not cleared here: other tests share the store).
        let stale = EPOCH.load(Ordering::Acquire).wrapping_sub(1);
        assert!(!put(stale, s, 2, 2, vec![0; 16]), "the picker closed while the grab ran");
        refresh_in(stale, &[s]);
        assert!(get(s).is_none(), "nothing from before the clear is shown");
        assert!(put(EPOCH.load(Ordering::Acquire), s, 2, 2, vec![0; 16]));
        assert!(get(s).is_some());
    }

    #[test]
    fn a_request_grabs_at_most_one_page() {
        let sources: Vec<_> = (0..20).map(|n| ScreenSource::Window(910_000 + n)).collect();
        refresh(&sources);
        let got = sources.iter().filter(|s| get(**s).is_some()).count();
        assert_eq!(got, MAX_PER_REQUEST);
    }
}
