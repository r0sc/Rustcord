//! Pure audio logic (no devices, no threads): level, voice gate, silence trailer, speaking
//! indicator, jitter buffer, resampling, mixing and the Opus settings.

use super::{CHANNELS, FRAME_SAMPLES, MAX_INPUT_VOLUME, SAMPLE_RATE, SILENCE_FRAME};
use opus_rs::{Application, OpusEncoder};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Silence frames sent after the last voice frame (VOICE_NOTES §2.8).
const TRAILING_SILENCE: u8 = 5;
/// Voice-activity hangover in 20 ms frames (300 ms).
const HANGOVER_FRAMES: u8 = 15;
/// Packets buffered before a stream starts playing (60 ms), and the most a stream that waited
/// for late packets starts with (200 ms).
const PREFILL: u8 = 3;
const MAX_DEPTH: u8 = 10;
/// Packets kept past the depth (a burst after a stall) before the oldest is dropped.
const SLACK: usize = 2;
/// Frames played without a wait before the depth drops one packet again (10 s).
const CALM_FRAMES: u16 = 500;
/// Frames concealed on an empty buffer before a stream counts as finished (100 ms).
const MAX_LOST: u8 = 5;
/// Speaking turns off this long after the last non-silence packet (VOICE_NOTES §2.9).
const SPEAKING_HOLD: Duration = Duration::from_millis(250);
/// Encoder output buffer (opus-rs caps packets at 1276 bytes).
const MAX_PACKET: usize = 1276;

/// Above this a boosted sample bends toward full scale instead of clipping (-6 dBFS).
const KNEE: f32 = 0.5;

/// Input volume (percent) as a gain: the square of the fraction, so 200 % is +12 dB, 50 % -12 dB, 100 % exactly 1.
pub fn volume_gain(percent: u16) -> f32 {
    let v = f32::from(percent.min(MAX_INPUT_VOLUME)) / 100.0;
    v * v
}

/// One sample bent toward full scale past `KNEE` (tanh), so a boost never clips.
fn soft_limit(s: f32) -> f32 {
    if s.abs() > KNEE { s.signum() * (KNEE + (1.0 - KNEE) * ((s.abs() - KNEE) / (1.0 - KNEE)).tanh()) } else { s }
}

/// Applies the input gain; above 1 a soft limiter (tanh past KNEE) keeps every sample within +-1. Gain 1: untouched.
pub fn apply_volume(samples: &mut [f32], gain: f32) {
    if gain == 1.0 {
        return;
    }
    for s in samples {
        *s *= gain;
        if gain > 1.0 {
            *s = soft_limit(*s);
        }
    }
}

/// Level the automatic gain control steers speech to (dBFS RMS).
const AGC_TARGET_DB: f32 = -20.0;
/// Frames quieter than this (dBFS) are room noise, not speech: the gain is left alone.
const AGC_FLOOR_DB: f32 = -60.0;
/// ... and speech is at least this far over the measured noise floor.
const AGC_OVER_FLOOR_DB: f32 = 15.0;
/// Gain range of the control (+24 dB .. -20 dB).
const AGC_MIN_GAIN: f32 = 0.1;
const AGC_MAX_GAIN: f32 = 16.0;

/// Push-to-talk gate: open while the key is held and for the release delay after it.
#[derive(Default)]
pub struct PttGate {
    until: Option<Instant>,
}

impl PttGate {
    /// The key is down at `now`.
    pub fn held(&mut self, now: Instant, release: Duration) {
        self.until = Some(now + release);
    }

    pub fn open(&self, now: Instant) -> bool {
        self.until.is_some_and(|t| now < t)
    }
}

/// Automatic gain control: levels the voice toward `AGC_TARGET_DB`. The gain follows the speech
/// level slowly upward (a quiet speaker is raised over about a second) and quickly downward (a
/// shout is caught within a few frames); it only adapts while the gate is open and the frame is
/// above the noise, and is ramped across each frame (no steps). A soft limiter follows.
pub struct Agc {
    gain: f32,
}

impl Default for Agc {
    fn default() -> Self {
        Agc { gain: 1.0 }
    }
}

impl Agc {
    /// Levels one frame whose level (before this call) is `db`; `speech` = the gate is open.
    pub fn process(&mut self, frame: &mut [f32], db: f32, speech: bool) {
        let before = self.gain;
        if speech {
            let want = 10f32.powf((AGC_TARGET_DB - db) / 20.0).clamp(AGC_MIN_GAIN, AGC_MAX_GAIN);
            let rate = if want < self.gain { 0.4 } else { 0.03 };
            self.gain += (want - self.gain) * rate;
        }
        let n = frame.len().max(1) as f32;
        for (i, s) in frame.iter_mut().enumerate() {
            *s = soft_limit(*s * (before + (self.gain - before) * (i + 1) as f32 / n));
        }
    }
}

/// Noise suppression (RNNoise through `nnnoiseless`, standing in for the official client's Krisp):
/// takes non-voice sound out of the microphone. It works on 10 ms blocks of 48 kHz mono, so a
/// 20 ms frame is two blocks. Its first block is fade-in garbage by design and is silenced.
pub struct Denoiser {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    first: bool,
}

impl Default for Denoiser {
    fn default() -> Self {
        Denoiser { state: nnnoiseless::DenoiseState::new(), first: true }
    }
}

impl Denoiser {
    /// RNNoise reads samples on the 16-bit scale.
    const SCALE: f32 = 32768.0;

    /// Switched off: the next time it runs it starts fresh (and silent for its first block), not from stale state.
    pub fn idle(&mut self) {
        if !self.first {
            *self = Self::default();
        }
    }

    pub fn process(&mut self, frame: &mut [f32; FRAME_SAMPLES]) {
        const BLOCK: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
        let (mut input, mut output) = ([0.0; BLOCK], [0.0; BLOCK]);
        for block in frame.as_chunks_mut::<BLOCK>().0 {
            for (i, s) in input.iter_mut().zip(block.iter()) {
                *i = s * Self::SCALE;
            }
            self.state.process_frame(&mut output, &input);
            for (s, o) in block.iter_mut().zip(output) {
                *s = if self.first { 0.0 } else { (o / Self::SCALE).clamp(-1.0, 1.0) };
            }
            self.first = false;
        }
    }
}

/// dBFS of a block of samples, floored at -100.
pub fn db(samples: &[f32]) -> f32 {
    let mean_sq = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    (10.0 * mean_sq.log10()).max(-100.0)
}

/// dBFS as the 0..=1 level the UI shows: the scale of the -100..=0 dB threshold slider.
pub fn level(db: f32) -> f32 {
    ((db + 100.0) / 100.0).clamp(0.0, 1.0)
}

/// Voice-activity gate (RMS threshold with hangover).
pub struct Vad {
    hang: u8,
    /// Noise floor estimate (dBFS) for the automatic threshold; None until the first frame.
    floor: Option<f32>,
    /// Lowest level of each of the last `MIN_WINDOWS` half seconds (minimum statistics), and of
    /// the half second running now.
    mins: [f32; MIN_WINDOWS],
    cur_min: f32,
    cur_frames: u8,
}

impl Default for Vad {
    fn default() -> Self {
        Vad { hang: 0, floor: None, mins: [f32::INFINITY; MIN_WINDOWS], cur_min: f32::INFINITY, cur_frames: 0 }
    }
}

/// Automatic threshold: this far above the noise floor, kept within sensible bounds.
const AUTO_MARGIN_DB: f32 = 10.0;
const AUTO_MIN_DB: f32 = -70.0;
const AUTO_MAX_DB: f32 = -30.0;
/// The floor drops fast to a quieter level (a quiet moment shows the real floor) and rises
/// slowly toward the lowest level of the last `MIN_WINDOWS` half seconds: speech has pauses
/// that keep that minimum at the room noise, a steady fan (however loud) does not.
const FLOOR_DOWN: f32 = 0.3;
const FLOOR_UP: f32 = 0.05;
const MIN_WINDOWS: usize = 6;
const MIN_WINDOW_FRAMES: u8 = 25;

impl Vad {
    /// One 20 ms frame: open at or above the threshold and for `HANGOVER_FRAMES` frames after.
    pub fn open(&mut self, db: f32, threshold_db: f32) -> bool {
        if db >= threshold_db {
            self.hang = HANGOVER_FRAMES;
            true
        } else if self.hang > 0 {
            self.hang -= 1;
            true
        } else {
            false
        }
    }

    /// Follows the noise floor; call once per frame in every input mode (the gain control uses it too).
    // shortcut: a single-statistic floor (no spectral voice detection); speech without a pause
    // for 3 s raises the floor and shuts the automatic gate; the manual slider fixes it.
    pub fn track(&mut self, db: f32) {
        let floor = self.floor.get_or_insert(db.clamp(AUTO_MIN_DB - AUTO_MARGIN_DB, AUTO_MAX_DB - AUTO_MARGIN_DB));
        self.cur_min = self.cur_min.min(db);
        self.cur_frames += 1;
        if self.cur_frames >= MIN_WINDOW_FRAMES {
            self.mins.rotate_left(1);
            self.mins[MIN_WINDOWS - 1] = self.cur_min;
            (self.cur_min, self.cur_frames) = (f32::INFINITY, 0);
        }
        let lowest = self.mins.iter().fold(self.cur_min, |m, &x| m.min(x));
        if db < *floor {
            *floor += (db - *floor) * FLOOR_DOWN;
        } else if lowest > *floor {
            *floor += (lowest - *floor) * FLOOR_UP;
        }
    }

    /// The noise floor (dBFS) after `track`.
    pub fn floor_db(&self) -> f32 {
        self.floor.unwrap_or(-100.0)
    }

    /// `open` with the threshold chosen from the noise floor ("automatically determine input
    /// sensitivity"), after `track`. Returns the gate and the threshold used.
    pub fn open_auto(&mut self, db: f32) -> (bool, f32) {
        let threshold = (self.floor_db() + AUTO_MARGIN_DB).clamp(AUTO_MIN_DB, AUTO_MAX_DB);
        (self.open(db, threshold), threshold)
    }
}

/// Speech for the gain control: at or over the gate's threshold (not merely in its hangover) and
/// clearly above the noise floor, so pauses never raise the gain.
pub fn agc_speech(db: f32, threshold_db: f32, floor_db: f32) -> bool {
    db >= threshold_db && db > floor_db + AGC_OVER_FLOOR_DB && db > AGC_FLOOR_DB
}

/// What the capture side sends for one 20 ms frame.
#[derive(Debug, PartialEq)]
pub enum Tx {
    Voice,
    Silence,
    End,
    Nothing,
}

/// Ends every transmission with the silence frames and `End`.
#[derive(Default)]
pub struct Trailer {
    talking: bool,
    silence_left: u8,
}

impl Trailer {
    /// Between the first voice frame and `End`.
    pub fn talking(&self) -> bool {
        self.talking
    }

    pub fn next(&mut self, open: bool) -> Tx {
        if open {
            (self.talking, self.silence_left) = (true, TRAILING_SILENCE);
            Tx::Voice
        } else if !self.talking {
            Tx::Nothing
        } else if self.silence_left > 0 {
            self.silence_left -= 1;
            Tx::Silence
        } else {
            self.talking = false;
            Tx::End
        }
    }
}

/// Speaking indicator of a remote stream: on with a non-silence packet, off with a silence
/// frame or after `SPEAKING_HOLD` without voice. Holds the time of the last voice packet.
#[derive(Default)]
pub struct Speaking(Option<Instant>);

impl Speaking {
    pub fn is_on(&self) -> bool {
        self.0.is_some()
    }

    /// A packet arrived; `Some(state)` when the indicator changed.
    pub fn packet(&mut self, voice: bool, now: Instant) -> Option<bool> {
        let was = self.0.is_some();
        self.0 = voice.then_some(now);
        (was != voice).then_some(voice)
    }

    /// True when the indicator just timed out.
    pub fn expired(&mut self, now: Instant) -> bool {
        let expired = self.0.is_some_and(|t| now.duration_since(t) > SPEAKING_HOLD);
        if expired {
            self.0 = None;
        }
        expired
    }
}

/// Next 20 ms of a stream.
#[derive(Debug, PartialEq)]
pub enum Pop {
    /// Nothing to play (not started, or finished).
    Idle,
    Frame(Vec<u8>),
    /// Missing: conceal (FEC from `Jitter::fec` when it has the next packet, else PLC).
    Lost,
}

/// Per-SSRC jitter buffer ordered by RTP sequence number (u16 wraparound). A stream starts
/// playing once `depth` packets wait. A late packet is waited for (concealed meanwhile, the stream
/// plays that much later from then on) instead of being dropped when it comes, and the next talk
/// spurt starts with that much more prefill; `CALM_FRAMES` without a wait take one packet off
/// again. At most `depth + SLACK` packets wait, so the delay stays bounded.
pub struct Jitter {
    buf: VecDeque<(u16, Vec<u8>)>,
    /// Sequence number to play next; None while idle.
    next: Option<u16>,
    /// Frames concealed in a row on an empty buffer, waiting for `next`.
    lost: u8,
    /// Prefill in packets, PREFILL..=MAX_DEPTH.
    depth: u8,
    calm: u16,
    /// The last frame played was the silence frame that ends a talk spurt.
    ended: bool,
}

impl Default for Jitter {
    fn default() -> Self {
        Self { buf: VecDeque::new(), next: None, lost: 0, depth: PREFILL, calm: 0, ended: false }
    }
}

/// `a` comes before `b` in u16 wraparound order.
fn before(a: u16, b: u16) -> bool {
    a != b && b.wrapping_sub(a) < 0x8000
}

impl Jitter {
    /// False when the packet came after its slot was played or concealed (it is dropped).
    pub fn push(&mut self, seq: u16, opus: Vec<u8>) -> bool {
        if self.next.is_some_and(|next| before(seq, next)) {
            return false;
        }
        let at = self.buf.iter().position(|&(s, _)| !before(s, seq)).unwrap_or(self.buf.len());
        if self.buf.get(at).is_some_and(|&(s, _)| s == seq) {
            return true; // duplicate
        }
        self.buf.insert(at, (seq, opus));
        if self.buf.len() > usize::from(self.depth) + SLACK
            && let Some((oldest, _)) = self.buf.pop_front()
            && self.next.is_some()
        {
            self.next = Some(oldest.wrapping_add(1));
        }
        true
    }

    pub fn pop(&mut self) -> Pop {
        let next = match (self.next, self.buf.front()) {
            (Some(next), _) => next,
            (None, Some(&(first, _))) if self.buf.len() >= usize::from(self.depth) => first,
            (None, _) => return Pop::Idle,
        };
        match self.buf.front() {
            Some(&(s, _)) => {
                let waited = std::mem::take(&mut self.lost);
                if waited > 0 {
                    (self.depth, self.calm) = ((self.depth + waited).min(MAX_DEPTH), 0);
                } else if s != next {
                    // A gap: conceal it (FEC from `s`), then go on with the packets we have.
                    self.next = Some(s);
                    return Pop::Lost;
                }
                // (After a wait, frames missing before `s` were concealed already.)
                self.next = Some(s.wrapping_add(1));
                self.calm += 1;
                if self.calm >= CALM_FRAMES {
                    (self.depth, self.calm) = (self.depth.saturating_sub(1).max(PREFILL), 0);
                }
                let opus = self.buf.pop_front().map(|(_, p)| p).unwrap_or_default();
                self.ended = opus == SILENCE_FRAME;
                Pop::Frame(opus)
            }
            // Empty after the closing silence frame: the spurt is over, nothing is late.
            None if self.ended || self.lost >= MAX_LOST => {
                (self.next, self.lost) = (None, 0);
                Pop::Idle
            }
            // Empty mid-spurt: `next` is late, not lost. Conceal and keep waiting for it.
            None => {
                self.lost += 1;
                Pop::Lost
            }
        }
    }

    /// After `Pop::Lost`: the following packet, whose in-band FEC can rebuild the lost frame.
    pub fn fec(&self) -> Option<&[u8]> {
        let next = self.next?;
        self.buf.front().filter(|(s, _)| *s == next).map(|(_, p)| p.as_slice())
    }
}

/// Streaming linear resampler for 1 or 2 interleaved channels.
/// shortcut: linear interpolation (no anti-aliasing filter); fine for voice between 44.1 and
/// 48 kHz, use rubato if devices at other rates sound bad.
pub struct Resampler {
    /// Input frames per output frame.
    step: f64,
    /// Position of the next output frame; 0.0 = `prev`, 1.0 = the first new input frame.
    pos: f64,
    prev: [f32; 2],
    channels: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        Self { step: f64::from(from) / f64::from(to), pos: 0.0, prev: [0.0; 2], channels: channels.clamp(1, 2) }
    }

    /// Appends `input` (interleaved), converted to the target rate, to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let ch = self.channels;
        let n = input.len() / ch;
        if n == 0 {
            return;
        }
        while self.pos < n as f64 {
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            for c in 0..ch {
                let a = if i == 0 { self.prev[c] } else { input[(i - 1) * ch + c] };
                out.push(a + (input[i * ch + c] - a) * t);
            }
            self.pos += self.step;
        }
        self.pos -= n as f64;
        self.prev[..ch].copy_from_slice(&input[(n - 1) * ch..n * ch]);
    }
}

/// Stereo frames to `channels` interleaved device channels: mono gets the average, channels
/// past the first two stay silent.
pub fn upmix(stereo: &[f32], channels: usize, out: &mut Vec<f32>) {
    for f in stereo.as_chunks::<2>().0 {
        if channels <= 1 {
            out.push((f[0] + f[1]) * 0.5);
        } else {
            out.extend_from_slice(f);
            out.extend(std::iter::repeat_n(0.0, channels - 2));
        }
    }
}

/// Adds `src` into `mix`.
pub fn mix_into(mix: &mut [f32], src: &[f32]) {
    for (m, s) in mix.iter_mut().zip(src) {
        *m += s;
    }
}

/// Clamps the mix to ±1.0.
pub fn clip(mix: &mut [f32]) {
    for m in mix {
        *m = m.clamp(-1.0, 1.0);
    }
}

/// What the send encoder runs at: Discord's default until the UI says the channel's bitrate
/// (`set_bitrate`, every pass while in a call).
static BITRATE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(DEFAULT_BITRATE);
pub const DEFAULT_BITRATE: u32 = 64_000;

/// The voice channel's bitrate in bit/s, kept within what Opus takes (8 to 384 kbit/s); the
/// encoder follows it from the next frame.
pub fn set_bitrate(bps: u32) {
    BITRATE.store(bps.clamp(8_000, 384_000), std::sync::atomic::Ordering::Relaxed);
}

/// The send encoder: 48 kHz stereo, VOIP, the channel's bitrate (64 kbit/s by default), in-band FEC for ~15 % loss.
pub fn encoder() -> Result<OpusEncoder, &'static str> {
    let mut enc = OpusEncoder::new(SAMPLE_RATE as i32, CHANNELS, Application::Voip)?;
    (enc.bitrate_bps, enc.use_inband_fec, enc.packet_loss_perc) = (BITRATE.load(std::sync::atomic::Ordering::Relaxed) as i32, true, 15);
    Ok(enc)
}

/// One 20 ms mono frame as a stereo Opus packet (the mic is duplicated to both channels).
pub fn encode(enc: &mut OpusEncoder, mono: &[f32; FRAME_SAMPLES]) -> Option<Vec<u8>> {
    let want = BITRATE.load(std::sync::atomic::Ordering::Relaxed) as i32;
    if enc.bitrate_bps != want {
        enc.bitrate_bps = want;
    }
    let mut stereo = [0.0; FRAME_SAMPLES * CHANNELS];
    for (pair, &s) in stereo.as_chunks_mut::<CHANNELS>().0.iter_mut().zip(mono) {
        *pair = [s; CHANNELS];
    }
    let mut out = [0u8; MAX_PACKET];
    let n = enc.encode(&stereo, FRAME_SAMPLES, &mut out).ok()?;
    Some(out[..n].to_vec())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_encoder_follows_the_channels_bitrate_within_opus_limits() {
        use std::sync::atomic::Ordering::Relaxed;
        // The setting is shared with the other encoder tests, which never read the bitrate.
        let mut enc = super::encoder().unwrap();
        super::set_bitrate(24_000);
        super::encode(&mut enc, &[0.0; super::FRAME_SAMPLES]);
        assert_eq!(enc.bitrate_bps, 24_000, "a running encoder follows");
        super::set_bitrate(1_000_000);
        assert_eq!(super::BITRATE.load(Relaxed), 384_000);
        super::set_bitrate(100);
        assert_eq!(super::BITRATE.load(Relaxed), 8_000);
        super::set_bitrate(super::DEFAULT_BITRATE);
    }

    use super::*;
    use opus_rs::OpusDecoder;

    /// Fan-like rumble: xorshift white noise through a one-pole low-pass, about `db` dBFS RMS before it.
    fn rumble(seed: &mut u32, lp: &mut f32, db: f32) -> [f32; FRAME_SAMPLES] {
        let amp = 10f32.powf(db / 20.0) * 3f32.sqrt();
        std::array::from_fn(|_| {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 17;
            *seed ^= *seed << 5;
            *lp += 0.05 * ((*seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp - *lp);
            *lp * 4.0
        })
    }

    #[test]
    fn noise_suppression_takes_rumble_down_and_stays_in_range() {
        let (mut d, mut seed, mut lp) = (Denoiser::default(), 0x1234_5678, 0.0);
        let mut first = rumble(&mut seed, &mut lp, -30.0);
        d.process(&mut first);
        assert!(first[..480].iter().all(|s| *s == 0.0), "the first block is silenced");
        let mut last = (0.0, 0.0);
        for _ in 0..100 {
            let mut f = rumble(&mut seed, &mut lp, -30.0);
            last.0 = db(&f);
            d.process(&mut f);
            assert!(f.iter().all(|s| s.abs() <= 1.0));
            last.1 = db(&f);
        }
        assert!(last.1 < last.0 - 30.0, "rumble at {:.1} dB came out at {:.1} dB", last.0, last.1);
    }

    #[test]
    fn noise_suppression_starts_fresh_after_being_off() {
        let (mut d, mut seed, mut lp) = (Denoiser::default(), 0x9e37_79b9, 0.0);
        let mut f = rumble(&mut seed, &mut lp, -30.0);
        d.process(&mut f);
        d.process(&mut f);
        d.idle();
        let mut g = rumble(&mut seed, &mut lp, -30.0);
        d.process(&mut g);
        assert!(g[..480].iter().all(|s| *s == 0.0), "the block after switching on again is silenced, no click");
    }

    #[test]
    fn input_volume_gain() {
        assert_eq!([0, 50, 100, 200, 999].map(volume_gain), [0.0, 0.25, 1.0, 4.0, 4.0]);
        assert!((20.0 * volume_gain(200).log10() - 12.04).abs() < 0.01);
    }

    fn tone(db: f32, frame: usize) -> Vec<f32> {
        let amp = 10f32.powf(db / 20.0) * std::f32::consts::SQRT_2;
        (0..FRAME_SAMPLES).map(|i| amp * ((frame * FRAME_SAMPLES + i) as f32 * 0.07).sin()).collect()
    }

    #[test]
    fn agc_raises_quiet_speech_and_lowers_loud_speech_to_the_target() {
        for start in [-38.0, -6.0] {
            let mut agc = Agc::default();
            let mut out = Vec::new();
            for n in 0..200 {
                let mut f = tone(start, n);
                let db = db(&f);
                agc.process(&mut f, db, true);
                out = f;
            }
            assert!((db(&out) - AGC_TARGET_DB).abs() < 1.5, "{start} dB ended at {} dB", db(&out));
            assert!(out.iter().all(|s| s.abs() <= 1.0));
        }
    }

    #[test]
    fn agc_leaves_the_gain_alone_in_noise_and_while_the_gate_is_shut() {
        let mut agc = Agc::default();
        for n in 0..100 {
            let mut quiet = tone(-70.0, n);
            agc.process(&mut quiet, -70.0, agc_speech(-70.0, -80.0, -80.0));
            let mut closed = tone(-30.0, n);
            agc.process(&mut closed, -30.0, false);
        }
        assert_eq!(agc.gain, 1.0);
    }

    #[test]
    fn agc_does_not_raise_room_noise_in_the_pauses() {
        let (mut vad, mut agc) = (Vad::default(), Agc::default());
        let run = |vad: &mut Vad, agc: &mut Agc, db_level: f32, frames: usize| {
            for n in 0..frames {
                let mut f = tone(db_level, n);
                let d = db(&f);
                vad.track(d);
                // The gate is open (hangover or held push-to-talk key): the threshold is -70 dB.
                agc.process(&mut f, d, agc_speech(d, -70.0, vad.floor_db()));
            }
        };
        run(&mut vad, &mut agc, -55.0, 100);
        run(&mut vad, &mut agc, -20.0, 100);
        let speech_gain = agc.gain;
        run(&mut vad, &mut agc, -55.0, 150);
        assert!((agc.gain - speech_gain).abs() < 1e-6, "{} -> {}", speech_gain, agc.gain);
    }

    /// Runs the automatic gate over `frames` frames of a constant level; returns the last decision.
    fn auto(vad: &mut Vad, db: f32, frames: usize) -> (bool, f32) {
        (0..frames)
            .map(|_| {
                vad.track(db);
                vad.open_auto(db)
            })
            .last()
            .unwrap()
    }

    #[test]
    fn auto_sensitivity_opens_for_speech_over_the_room_noise() {
        let mut vad = Vad::default();
        let (open, threshold) = auto(&mut vad, -62.0, 100);
        assert!(!open && (threshold + 52.0).abs() < 1.0, "threshold {threshold}");
        assert!(auto(&mut vad, -30.0, 1).0, "speech 30 dB over the noise opens it");
        assert!(!auto(&mut vad, -62.0, 40).0, "and it shuts again after the hangover");
    }

    #[test]
    fn auto_sensitivity_follows_a_noisier_room_but_not_speech_with_pauses() {
        let mut vad = Vad::default();
        auto(&mut vad, -62.0, 100);
        // Ten seconds of speech at -25 dB with a 100 ms pause every second: the floor stays put.
        for _ in 0..10 {
            auto(&mut vad, -25.0, 45);
            auto(&mut vad, -62.0, 5);
        }
        let (open, threshold) = auto(&mut vad, -25.0, 1);
        assert!(open && threshold < -45.0, "threshold {threshold}");
        auto(&mut vad, -62.0, 50);
        // A fan switches on at -45 dB: the gate opens at first, then the floor catches up and it shuts.
        assert!(auto(&mut vad, -45.0, 1).0);
        assert!(!auto(&mut vad, -45.0, 400).0, "the new floor is learned");
    }

    #[test]
    fn auto_sensitivity_learns_a_fan_more_than_20_db_over_the_floor() {
        let mut vad = Vad::default();
        auto(&mut vad, -65.0, 100);
        assert!(auto(&mut vad, -44.0, 1).0);
        assert!(!auto(&mut vad, -44.0, 500).0, "10 s later the fan is the floor");
    }

    #[test]
    fn push_to_talk_stays_open_for_the_release_delay() {
        let (t0, mut gate) = (Instant::now(), PttGate::default());
        let ms = Duration::from_millis;
        assert!(!gate.open(t0), "never pressed");
        gate.held(t0, ms(1500));
        assert!(gate.open(t0 + ms(1499)) && !gate.open(t0 + ms(1500)));
        gate.held(t0 + ms(1400), ms(1500));
        assert!(gate.open(t0 + ms(2899)), "a new press restarts the delay");
        gate.held(t0, ms(0));
        assert!(!gate.open(t0), "0 ms closes with the key");
    }

    #[test]
    fn full_volume_is_bit_exact() {
        let src: Vec<f32> = (0..960).map(|i| (i as f32 * 0.37).sin() * 1.3).collect();
        let mut out = src.clone();
        apply_volume(&mut out, volume_gain(100));
        assert_eq!(src.iter().map(|s| s.to_bits()).collect::<Vec<_>>(), out.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn boost_never_exceeds_full_scale() {
        let xs: Vec<f32> = (-2000..=2000).map(|i| i as f32 * 0.001).collect();
        let mut ys = xs.clone();
        apply_volume(&mut ys, 4.0);
        assert!(ys.iter().all(|y| y.abs() <= 1.0));
        assert!(ys.windows(2).all(|w| w[0] <= w[1]));
        for (x, y) in xs.iter().zip(&ys) {
            if (x * 4.0).abs() <= KNEE {
                assert_eq!(*y, x * 4.0);
            }
        }
        let mut k = [(KNEE + 1e-4) / 4.0];
        apply_volume(&mut k, 4.0);
        assert!((k[0] - KNEE).abs() < 1e-3);
        let mut big = [1e6, -1e6, f32::MAX];
        apply_volume(&mut big, 4.0);
        assert!(big.iter().all(|y| y.abs() <= 1.0));
        let mut q = [0.8];
        apply_volume(&mut q, volume_gain(50));
        assert!((q[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn level_in_db() {
        assert_eq!(db(&[0.0; 960]), -100.0);
        assert_eq!(db(&[]), -100.0);
        assert!((db(&[1.0, -1.0]) - 0.0).abs() < 1e-4);
        assert!((db(&[0.1; 4]) + 20.0).abs() < 1e-3);
        assert_eq!((level(-100.0), level(-50.0), level(3.0)), (0.0, 0.5, 1.0));
    }

    #[test]
    fn vad_hangover() {
        let mut vad = Vad::default();
        assert!(!vad.open(-60.0, -50.0));
        assert!(vad.open(-40.0, -50.0));
        for _ in 0..HANGOVER_FRAMES {
            assert!(vad.open(-90.0, -50.0), "held open for 300 ms");
        }
        assert!(!vad.open(-90.0, -50.0));
        assert!(vad.open(-50.0, -50.0), "the threshold itself opens");
    }

    #[test]
    fn trailer_sends_five_silence_frames_then_end() {
        let mut t = Trailer::default();
        assert_eq!(t.next(false), Tx::Nothing);
        assert_eq!(t.next(true), Tx::Voice);
        let tail: Vec<Tx> = (0..7).map(|_| t.next(false)).collect();
        assert_eq!(tail, [Tx::Silence, Tx::Silence, Tx::Silence, Tx::Silence, Tx::Silence, Tx::End, Tx::Nothing]);

        assert_eq!(t.next(true), Tx::Voice);
        assert_eq!(t.next(false), Tx::Silence);
        assert_eq!(t.next(true), Tx::Voice, "voice again inside the trailer: no End");
        assert!(t.talking());
    }

    #[test]
    fn speaking_indicator() {
        let t0 = Instant::now();
        let mut s = Speaking::default();
        assert_eq!(s.packet(false, t0), None);
        assert_eq!(s.packet(true, t0), Some(true));
        assert_eq!(s.packet(true, t0 + Duration::from_millis(20)), None);
        assert!(!s.expired(t0 + Duration::from_millis(200)));
        assert!(s.expired(t0 + Duration::from_millis(300)));
        assert!(!s.is_on());
        assert_eq!(s.packet(true, t0), Some(true));
        assert_eq!(s.packet(false, t0), Some(false), "a silence frame ends it");
    }

    fn frame(seq: u16) -> Pop {
        Pop::Frame(vec![seq as u8])
    }

    fn push(j: &mut Jitter, seqs: &[u16]) {
        for &s in seqs {
            j.push(s, vec![s as u8]);
        }
    }

    #[test]
    fn jitter_orders_and_drops() {
        let mut j = Jitter::default();
        push(&mut j, &[2, 1]);
        assert_eq!(j.pop(), Pop::Idle, "prefill");
        push(&mut j, &[3, 3]);
        assert_eq!((j.pop(), j.pop()), (frame(1), frame(2)));
        push(&mut j, &[1, 2]);
        assert_eq!(j.pop(), frame(3), "late packets are dropped, duplicates too");

        // A gap is concealed once, with the next packet available for FEC.
        push(&mut j, &[5, 6]);
        assert_eq!(j.pop(), Pop::Lost);
        assert_eq!(j.fec(), Some(&[5u8][..]));
        assert_eq!((j.pop(), j.pop()), (frame(5), frame(6)));

        // Underrun: concealed up to MAX_LOST frames, then idle until the next prefill.
        for _ in 0..MAX_LOST {
            assert_eq!(j.pop(), Pop::Lost);
            assert_eq!(j.fec(), None);
        }
        assert_eq!(j.pop(), Pop::Idle);
        push(&mut j, &[20, 21, 22]);
        assert_eq!(j.pop(), frame(20));
    }

    #[test]
    fn jitter_is_bounded_and_wraps() {
        let mut j = Jitter::default();
        push(&mut j, &[65533, 65534, 65535, 0, 1, 2, 3]);
        assert_eq!(j.buf.len(), usize::from(PREFILL) + SLACK);
        let played: Vec<Pop> = (0..5).map(|_| j.pop()).collect();
        assert_eq!(played, [frame(65535), frame(0), frame(1), frame(2), frame(3)]);

        // Overflow while playing skips ahead instead of stalling.
        push(&mut j, &[4, 5, 6, 7, 8, 9]);
        assert_eq!(j.pop(), frame(5));
    }


    /// Simulated receive path (ms clock): packets every 20 ms with `base` ms of jitter and a stall of
    /// `spike` ms about every `every` packets (later packets queue behind it, then arrive in a burst),
    /// the audio thread ticking every 15.6 ms (measured on Windows) and refilling the speaker ring to 40 ms,
    /// the device taking 10 ms every 10 ms. Returns (concealed frames, packets never played: late
    /// or trimmed, ring dry-outs while playing, mean ms from arrival to playout) for one minute of
    /// speech.
    fn simulate(base: u32, spike: u32, every: u32) -> (u32, u32, u32, f64) {
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut rand = move |n: u32| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % u64::from(n.max(1))) as u32
        };
        let mut arrivals = Vec::new();
        let (mut last, mut stall) = (0, 0u32);
        for i in 0..3000u32 {
            if spike > 0 && rand(every) == 0 {
                stall = spike / 2 + rand(spike / 2);
            }
            let at = (i * 20 + rand(base + 1) + stall).max(last);
            stall = stall.saturating_sub(20);
            last = at;
            arrivals.push((at, i as u16));
        }
        let mut j = Jitter::default();
        let (mut ring, mut playing) = (0.0f64, false);
        let (mut concealed, mut dry, mut waited, mut played) = (0, 0, 0.0, 0u32);
        let mut arrived_at = std::collections::HashMap::new();
        let (mut next_pkt, mut next_tick, mut t) = (0usize, 3.0f64, 0u32);
        while t < 61_000 {
            if t % 10 == 0 {
                ring -= 10.0;
                if ring < 0.0 {
                    if playing {
                        dry += 1;
                    }
                    ring = 0.0;
                }
            }
            if f64::from(t) >= next_tick {
                next_tick += 15.6;
                while next_pkt < arrivals.len() && arrivals[next_pkt].0 <= t {
                    let seq = arrivals[next_pkt].1;
                    arrived_at.insert(seq, t);
                    j.push(seq, vec![1]);
                    next_pkt += 1;
                }
                let mut wrote = false;
                while ring < 40.0 {
                    let seq = j.next.or(j.buf.front().map(|f| f.0));
                    match j.pop() {
                        Pop::Idle => break,
                        Pop::Lost => concealed += 1,
                        Pop::Frame(_) => {
                            if let Some(at) = seq.and_then(|s| arrived_at.get(&s)) {
                                waited += f64::from(t - at) + ring;
                                played += 1;
                            }
                        }
                    }
                    ring += 20.0;
                    wrote = true;
                }
                playing = wrote || ring > 0.0;
            }
            t += 1;
        }
        (concealed, arrivals.len() as u32 - played, dry, waited / f64::from(played.max(1)))
    }

    /// Before the buffer waited for late packets: wifi 29 concealed / 24 dropped / 39 ms, bad
    /// 62 / 53 / 87 ms (5 of the concealed frames are the end of the stream).
    #[test]
    fn jitter_rides_out_network_stalls() {
        let profiles = [("calm 0-8 ms", 8, 0, 1, 5, 60.0), ("wifi 0-15 ms, 30-80 ms stall / 5 s", 15, 80, 250, 12, 120.0), ("bad 0-25 ms, 60-150 ms stall / 3 s", 25, 150, 150, 20, 200.0)];
        for (name, base, spike, every, max_concealed, max_ms) in profiles {
            let (c, dropped, dry, ms) = simulate(base, spike, every);
            eprintln!("{name}: concealed {c}, never played {dropped}, dry-outs {dry}, delay {ms:.0} ms (per minute)");
            assert!(c <= max_concealed && dropped <= 2 && dry == 0 && ms < max_ms, "{name}");
        }
    }

    #[test]
    fn jitter_waits_for_late_packets_and_starts_later_next_time() {
        let mut j = Jitter::default();
        push(&mut j, &[1, 2, 3]);
        assert_eq!((j.pop(), j.pop(), j.pop()), (frame(1), frame(2), frame(3)));
        assert_eq!((j.pop(), j.pop()), (Pop::Lost, Pop::Lost), "4 is late: concealed while waiting");
        assert!(j.push(4, vec![4]), "and played when it comes, not dropped");
        assert_eq!(j.pop(), frame(4));
        assert_eq!(j.depth, PREFILL + 2);

        // Waiting for 5, then 6 comes: 5 was lost, its slot is concealed already.
        assert_eq!(j.pop(), Pop::Lost);
        push(&mut j, &[6]);
        assert_eq!(j.pop(), frame(6));
        assert!(!j.push(5, vec![5]), "too late now");

        // The closing silence frame ends the spurt at once; the next one starts with 6 packets.
        j.push(7, SILENCE_FRAME.to_vec());
        assert_eq!((j.pop(), j.pop()), (Pop::Frame(SILENCE_FRAME.to_vec()), Pop::Idle));
        push(&mut j, &[10, 11, 12, 13, 14]);
        assert_eq!(j.pop(), Pop::Idle);
        push(&mut j, &[15]);
        assert_eq!(j.pop(), frame(10));

        // Calm for CALM_FRAMES frames: one packet less.
        for seq in 16..16 + CALM_FRAMES {
            j.push(seq, vec![0]);
            assert!(matches!(j.pop(), Pop::Frame(_)));
        }
        assert_eq!(j.depth, PREFILL + 2);
    }

    #[test]
    fn resampler_rates() {
        let mut out = Vec::new();
        let mut same = Resampler::new(48_000, 48_000, 1);
        same.process(&[0.1, 0.2, 0.3], &mut out);
        same.process(&[0.4], &mut out);
        assert_eq!(out, [0.0, 0.1, 0.2, 0.3], "1:1 is exact, one sample late");

        let mut up = Resampler::new(44_100, 48_000, 2);
        out.clear();
        for _ in 0..100 {
            up.process(&[0.5; 882], &mut out); // 10 ms stereo chunks
        }
        assert!((out.len() as i64 / 2 - 48_000).abs() <= 1, "{} frames for 1 s", out.len() / 2);
        assert!(out[4..].iter().all(|&s| (s - 0.5).abs() < 1e-6), "a constant stays constant");
    }

    #[test]
    fn upmix_to_device_channels() {
        let mut out = Vec::new();
        upmix(&[0.2, 0.4], 1, &mut out);
        upmix(&[0.2, 0.4], 2, &mut out);
        upmix(&[0.2, 0.4], 4, &mut out);
        assert_eq!(out, [0.3, 0.2, 0.4, 0.2, 0.4, 0.0, 0.0]);
    }

    #[test]
    fn mixer_clips() {
        let mut mix = [0.0; 4];
        mix_into(&mut mix, &[0.8, -0.7, 0.2, 0.5]);
        mix_into(&mut mix, &[0.8, -0.6, 0.3, -0.5]);
        clip(&mut mix);
        assert_eq!(mix, [1.0, -1.0, 0.5, 0.0]);
    }

    #[test]
    fn opus_round_trip() {
        let mut enc = encoder().unwrap();
        let mut dec = OpusDecoder::new(48_000, 2).unwrap();
        let mut pcm = vec![0.0; 5760 * 2];
        let mut last = 0.0;
        for f in 0..10 {
            let tone: [f32; FRAME_SAMPLES] = std::array::from_fn(|i| {
                0.5 * (2.0 * std::f32::consts::PI * 440.0 * (f * FRAME_SAMPLES + i) as f32 / 48_000.0).sin()
            });
            let packet = encode(&mut enc, &tone).unwrap();
            assert!(packet.len() < 400, "64 kbit/s is ~160 bytes per frame, got {}", packet.len());
            assert_eq!(dec.decode(&packet, 5760, &mut pcm), Ok(FRAME_SAMPLES));
            last = db(&pcm[..FRAME_SAMPLES * 2]);
        }
        assert!((last - db(&[0.5 / std::f32::consts::SQRT_2])).abs() < 3.0, "tone level survives: {last} dB");

        // Loss concealment and the silence frame decode to 20 ms.
        assert_eq!(dec.decode(&[], FRAME_SAMPLES, &mut pcm), Ok(FRAME_SAMPLES));
        for _ in 0..3 {
            assert_eq!(dec.decode(&SILENCE_FRAME, 5760, &mut pcm), Ok(FRAME_SAMPLES));
        }
        assert!(db(&pcm[..FRAME_SAMPLES * 2]) < -60.0);
    }
}
