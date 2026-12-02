//! Go Live application audio (the picker's Sound switch): the sound of the shared window's process
//! tree (or, for a screen, everything except Rustcord's own sound, so the call is not echoed back)
//! is read as 48 kHz stereo, cut into 20 ms frames, Opus-encoded and handed to the Go Live
//! connection's `Captured` queue; its sender announces it with op 5 flag 2 (soundshare).
//!
//! `pump` is the platform-free part (framing, encoding, the pause after silence) and is what the
//! tests drive with a synthetic source; `wasapi` (Windows process loopback) is the only real source.
//! Nothing here starts on its own: `start` runs on the user's Go Live with Sound on, and dropping
//! the `AppAudio` ends the thread.

#[cfg(windows)]
mod wasapi;

use super::ScreenSource;
use crate::voice::audio::{CHANNELS, Captured, FRAME_SAMPLES, SILENCE_FRAME};
use opus_rs::{Application, OpusEncoder};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

/// Whose sound is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// A process and its children (the shared window's).
    Tree(u32),
    /// Everything but Rustcord's own sound (a shared screen).
    AllButMe,
}

/// The sound a source can share; None for a capture card (it carries its own picture only).
pub fn scope_of(source: ScreenSource) -> Option<Scope> {
    match source {
        #[cfg(windows)]
        // My own window: its tree is the call's sound too.
        ScreenSource::Window(hwnd) => wasapi::window_process(hwnd).map(|p| if p == std::process::id() { Scope::AllButMe } else { Scope::Tree(p) }),
        ScreenSource::Monitor(_) => Some(Scope::AllButMe),
        _ => None,
    }
}

/// Whether this build can share application audio at all (the picker's Sound switch).
pub const SUPPORTED: bool = cfg!(windows);
/// The disabled switch's tooltip off Windows.
pub const NO_SOUND: &str = if cfg!(target_os = "macos") { "Sharing sound isn't available on macOS yet." } else { "Sharing sound isn't available on Linux yet." };

/// Below this peak a frame counts as silence (about -66 dBFS).
const LOUD: f32 = 0.0005;
/// Silence this long ends the transmission (5 silence frames, then `Captured::End`), like the mic.
const HOLD: Duration = Duration::from_millis(300);
const TRAILING_SILENCE: usize = 5;
/// Stereo at 128 kbit/s: music and game sound, not a voice.
const BITRATE: i32 = 128_000;
/// Opus packets stay under this (opus-rs caps them at 1276 bytes).
const MAX_PACKET: usize = 1276;

/// A running sound share; dropping it stops the thread.
pub struct AppAudio {
    stopped: std::sync::Arc<AtomicBool>,
}

impl Drop for AppAudio {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// Where the sound comes from: one blocking read of at most ~100 ms, appending 48 kHz interleaved
/// stereo to `out` (nothing appended = nothing played meanwhile). `Err` = the source is gone.
pub(in crate::voice) trait Pcm {
    fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String>;
}

/// Start sharing `scope` into `tx` (a Go Live connection's `captured` queue). Returns at once; the
/// device opens on the thread, and a source that cannot open or that stops calls `failed` once.
pub fn start(scope: Scope, tx: mpsc::Sender<Captured>, failed: impl FnOnce(String) + Send + 'static) -> Result<AppAudio, String> {
    #[cfg(not(windows))]
    {
        let _ = (scope, tx, failed);
        Err(NO_SOUND.into())
    }
    #[cfg(windows)]
    {
        let stopped = std::sync::Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        std::thread::Builder::new()
            .name("rustcord-app-audio".into())
            .spawn(move || {
                let result = wasapi::Loopback::open(scope).and_then(|pcm| pump(pcm, &tx, &flag));
                if let Err(reason) = result
                    && !flag.load(Ordering::Acquire)
                {
                    failed(reason);
                }
            })
            .map_err(|_| "Could not start sharing sound.".to_string())?;
        Ok(AppAudio { stopped })
    }
}

/// Reads until `stopped` (or the queue's receiver is gone), framing and sending what comes.
pub(in crate::voice) fn pump(mut pcm: impl Pcm, tx: &mpsc::Sender<Captured>, stopped: &AtomicBool) -> Result<(), String> {
    let mut framer = Framer::new()?;
    let (mut got, open) = (Vec::new(), std::cell::Cell::new(true));
    let mut send = |c: Captured| {
        // A full queue drops the newest frame (the transport is behind); a closed one ends the share.
        if matches!(tx.try_send(c), Err(TrySendError::Closed(_))) {
            open.set(false);
        }
    };
    while open.get() && !stopped.load(Ordering::Acquire) {
        got.clear();
        if let Err(e) = pcm.read(&mut got) {
            // Tell the stream the transmission ended before the share does.
            if framer.talking {
                framer.end(&mut send);
            }
            return Err(e);
        }
        let now = Instant::now();
        framer.feed(&got, now, &mut send);
        framer.tick(now, &mut send);
    }
    if framer.talking {
        framer.end(&mut send);
    }
    Ok(())
}

/// Cuts the stream into 20 ms Opus frames and decides when the share is talking.
struct Framer {
    enc: OpusEncoder,
    pending: Vec<f32>,
    talking: bool,
    last_loud: Instant,
}

impl Framer {
    fn new() -> Result<Framer, String> {
        let mut enc = OpusEncoder::new(crate::voice::audio::SAMPLE_RATE as i32, CHANNELS, Application::Audio).map_err(|_| "Could not start the sound encoder.".to_string())?;
        enc.bitrate_bps = BITRATE;
        Ok(Framer { enc, pending: Vec::new(), talking: false, last_loud: Instant::now() })
    }

    fn feed(&mut self, samples: &[f32], now: Instant, out: &mut impl FnMut(Captured)) {
        const FRAME: usize = FRAME_SAMPLES * CHANNELS;
        self.pending.extend_from_slice(samples);
        let mut used = 0;
        while self.pending.len() - used >= FRAME {
            let frame = &self.pending[used..used + FRAME];
            used += FRAME;
            if frame.iter().any(|s| s.abs() > LOUD) {
                (self.last_loud, self.talking) = (now, true);
            }
            if self.talking {
                let mut buf = [0u8; MAX_PACKET];
                if let Ok(n) = self.enc.encode(frame, FRAME_SAMPLES, &mut buf) {
                    out(Captured::Frame(buf[..n].to_vec()));
                }
            }
        }
        self.pending.drain(..used);
    }

    /// Silence for `HOLD`, or nothing arriving at all: the transmission ends.
    fn tick(&mut self, now: Instant, out: &mut impl FnMut(Captured)) {
        if self.talking && now.saturating_duration_since(self.last_loud) > HOLD {
            self.end(out);
        }
    }

    fn end(&mut self, out: &mut impl FnMut(Captured)) {
        for _ in 0..TRAILING_SILENCE {
            out(Captured::Frame(SILENCE_FRAME.to_vec()));
        }
        out(Captured::End);
        (self.talking, self.pending) = (false, Vec::new());
    }
}

/// Interleaved 16-bit stereo to the f32 the encoder takes.
#[cfg_attr(not(windows), allow(dead_code, reason = "the only source is Windows' loopback"))]
fn from_i16(src: &[i16], out: &mut Vec<f32>) {
    out.extend(src.iter().map(|&s| f32::from(s) / 32768.0));
}

/// A synthetic source for tests: `frames` of a 440 Hz tone, then silence.
#[cfg(test)]
pub(in crate::voice) struct Tone {
    pub frames: usize,
    pub sent: usize,
    pub phase: usize,
}

#[cfg(test)]
impl Pcm for Tone {
    fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(5));
        let loud = self.sent < self.frames;
        self.sent += 1;
        for _ in 0..FRAME_SAMPLES {
            let s = if loud { 0.5 * (self.phase as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() } else { 0.0 };
            self.phase += 1;
            out.extend([s, s]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(frames: usize, silent_reads: usize) -> Vec<Captured> {
        let (tx, mut rx) = mpsc::channel(256);
        let stopped = AtomicBool::new(false);
        let mut tone = Tone { frames, sent: 0, phase: 0 };
        let mut framer = Framer::new().unwrap();
        let mut out = Vec::new();
        let mut now = Instant::now();
        let mut buf = Vec::new();
        for _ in 0..frames + silent_reads {
            buf.clear();
            tone.read(&mut buf).unwrap();
            now += Duration::from_millis(20);
            framer.feed(&buf, now, &mut |c| out.push(c));
            framer.tick(now, &mut |c| out.push(c));
        }
        // The pump itself: stops on request and ends an open transmission.
        stopped.store(true, Ordering::Release);
        pump(Tone { frames: 1, sent: 0, phase: 0 }, &tx, &stopped).unwrap();
        assert!(rx.try_recv().is_err(), "a stopped pump sends nothing");
        out
    }

    #[test]
    fn a_tone_is_framed_then_the_pause_ends_it() {
        let out = collect(10, 40);
        let frames = out.iter().take_while(|c| matches!(c, Captured::Frame(f) if f.as_slice() != SILENCE_FRAME)).count();
        assert!(frames >= 10, "every loud frame is sent: {frames}");
        assert_eq!(out.iter().filter(|c| **c == Captured::End).count(), 1, "one End");
        assert_eq!(out.last(), Some(&Captured::End));
        let silence = out.iter().filter(|c| **c == Captured::Frame(SILENCE_FRAME.to_vec())).count();
        assert_eq!(silence, TRAILING_SILENCE);
    }

    #[test]
    fn a_read_error_ends_the_open_transmission() {
        struct Dies(Tone, usize);
        impl Pcm for Dies {
            fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
                self.1 += 1;
                if self.1 > 5 { Err("gone".into()) } else { self.0.read(out) }
            }
        }
        let (tx, mut rx) = mpsc::channel(256);
        let r = pump(Dies(Tone { frames: 10, sent: 0, phase: 0 }, 0), &tx, &AtomicBool::new(false));
        assert_eq!(r, Err("gone".to_string()));
        let mut last = None;
        while let Ok(c) = rx.try_recv() {
            last = Some(c);
        }
        assert_eq!(last, Some(Captured::End));
    }

    #[test]
    fn silence_alone_sends_nothing() {
        assert!(collect(0, 30).is_empty());
    }

    #[test]
    fn pcm_converts_to_unit_range() {
        let mut out = Vec::new();
        from_i16(&[i16::MIN, 0, 16384], &mut out);
        assert_eq!(out, [-1.0, 0.0, 0.5]);
    }

    #[test]
    fn sources_and_scopes() {
        assert_eq!(scope_of(ScreenSource::Monitor(1)), Some(Scope::AllButMe));
        assert_eq!(scope_of(ScreenSource::Device(1)), None);
    }
}
