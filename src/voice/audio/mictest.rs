//! Mic test (Settings > Voice & Video > "Let's check"): the microphone through the same noise
//! suppression and input volume the call uses, straight to the speaker, with no call. One
//! "rustcord-mictest" thread owns both devices from `start` until the handle is dropped; nothing
//! is opened otherwise. The loop's maths (`Loopback`) has no device in it and is unit tested.

use super::dsp::{self, Denoiser};
use super::{Events, FRAME_SAMPLES, INPUT_GAIN, Meter, NOISE_ON, OUTPUT_GAIN, TICK, apply_output, boost_thread, device};
use crate::voice::{VoiceEvent, VoiceEvents};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc as std_mpsc;

/// What the voice page shows: a test is running (or was just asked for).
static TESTING: AtomicBool = AtomicBool::new(false);
/// Which test owns `TESTING`: a stopped test's late exit must not clear a newer one's flag.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// A test is running. Read by the voice page and `ui::call::sync` (which stops it once the page is left).
pub fn testing() -> bool {
    TESTING.load(Relaxed)
}

/// The UI's side of a click: the page shows the new state at once, before the voice task has
/// handled the command (which sets or clears it too).
pub fn set_testing(on: bool) {
    TESTING.store(on, Relaxed);
}

/// A running test; dropping it ends the thread and releases both devices.
pub struct MicTest {
    _stop: std_mpsc::Sender<()>,
}

impl MicTest {
    /// Opens the devices on the test thread and plays the microphone back until dropped.
    /// A device that fails to open ends the test with `VoiceEvent::Error` and calls `failed`
    /// (so the owner can drop its handle: a dead test must not keep the call muted).
    pub fn start(input: Option<String>, output: Option<String>, events: VoiceEvents, failed: impl FnOnce() + Send + 'static) -> MicTest {
        let generation = GENERATION.fetch_add(1, Relaxed) + 1;
        TESTING.store(true, Relaxed);
        let (stop_tx, stop) = std_mpsc::channel::<()>();
        let (ev_tx, ev_rx) = std_mpsc::channel();
        let ui = events.clone();
        let forward = std::thread::Builder::new().name("rustcord-mictest-ev".into()).spawn(move || ev_rx.iter().for_each(|e| events.send(e)));
        let spawned = std::thread::Builder::new().name("rustcord-mictest".into()).spawn(move || {
            boost_thread();
            let opened = run(input.as_deref(), output.as_deref(), &Events(ev_tx), &stop);
            finish(opened, generation, failed);
            // The meter drops to 0 and the page redraws its button.
            ui.send(VoiceEvent::LocalLevel(0.0));
        });
        if spawned.is_err() || forward.is_err() {
            TESTING.store(false, Relaxed);
        }
        MicTest { _stop: stop_tx }
    }
}

#[cfg(test)]
impl MicTest {
    /// A handle with no thread behind it: what the owner holds after a failed start.
    pub fn dead() -> MicTest {
        MicTest { _stop: std_mpsc::channel().0 }
    }
}

/// The test ended on purpose (stopped, page left): its flag goes with it.
pub fn stopped() {
    GENERATION.fetch_add(1, Relaxed);
    TESTING.store(false, Relaxed);
}

/// The thread's end: a test that is still the current one clears the flag, and one that never
/// got its devices tells its owner.
fn finish(opened: bool, generation: u32, failed: impl FnOnce()) {
    if GENERATION.load(Relaxed) == generation {
        TESTING.store(false, Relaxed);
        if !opened {
            failed();
        }
    }
}

/// False when a device would not open.
fn run(input: Option<&str>, output: Option<&str>, events: &Events, stop: &std_mpsc::Receiver<()>) -> bool {
    let host = cpal::default_host();
    let (mut input, mut output) = match (device::Input::open(&host, input, events), device::Output::open(&host, output, events)) {
        (Ok(i), Ok(o)) => (i, o),
        (i, o) => {
            for e in [i.err(), o.err()].into_iter().flatten() {
                events.send(VoiceEvent::Error(e));
            }
            return false;
        }
    };
    let (mut lb, mut stereo) = (Loopback::default(), Vec::new());
    while matches!(stop.recv_timeout(TICK), Err(std_mpsc::RecvTimeoutError::Timeout)) {
        input.read(&mut lb.pending);
        let gains = Gains {
            noise: NOISE_ON.load(Relaxed),
            input: f32::from_bits(INPUT_GAIN.load(Relaxed)),
            output: f32::from_bits(OUTPUT_GAIN.load(Relaxed)),
        };
        stereo.clear();
        if let Some(level) = lb.drain(gains, &mut stereo) {
            events.send(VoiceEvent::LocalLevel(level));
        }
        // Whole 20 ms frames; the speaker takes each when it has room (else it is dropped, the delay stays bounded).
        for frame in stereo.as_chunks::<{ FRAME_SAMPLES * 2 }>().0 {
            output.write(frame);
        }
    }
    true
}

/// The settings the loop reads for every pass.
#[derive(Clone, Copy)]
struct Gains {
    noise: bool,
    input: f32,
    /// The call's output volume: the test sounds as loud as the call will.
    output: f32,
}

/// Microphone samples in, stereo frames for the speaker out.
#[derive(Default)]
struct Loopback {
    /// 48 kHz mono not yet cut into frames.
    pending: Vec<f32>,
    denoise: Denoiser,
    meter: Meter,
}

impl Loopback {
    /// Cuts `pending` into 20 ms frames, runs each through noise suppression (when on) and the
    /// input volume, and appends it to `stereo` (both channels the same, output volume applied,
    /// clipped). Returns the meter level when it moved.
    fn drain(&mut self, g: Gains, stereo: &mut Vec<f32>) -> Option<f32> {
        let mut level = None;
        let mut frame = [0.0; FRAME_SAMPLES];
        let mut used = 0;
        while self.pending.len() - used >= FRAME_SAMPLES {
            frame.copy_from_slice(&self.pending[used..used + FRAME_SAMPLES]);
            used += FRAME_SAMPLES;
            if g.noise {
                self.denoise.process(&mut frame);
            } else {
                self.denoise.idle();
            }
            dsp::apply_volume(&mut frame, g.input);
            level = self.meter.add(dsp::db(&frame), false).or(level);
            let start = stereo.len();
            stereo.extend(frame.iter().flat_map(|s| [*s, *s]));
            apply_output(&mut stereo[start..], g.output);
            dsp::clip(&mut stereo[start..]);
        }
        self.pending.drain(..used);
        level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Gains = Gains { noise: false, input: 1.0, output: 1.0 };

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..n).map(|i| amp * (i as f32 * 0.2).sin()).collect()
    }

    #[test]
    fn whole_frames_go_out_and_the_rest_waits() {
        let mut lb = Loopback::default();
        let mut out = Vec::new();
        lb.pending = tone(FRAME_SAMPLES * 2 + 100, 0.3);
        lb.drain(PLAIN, &mut out);
        assert_eq!(out.len(), FRAME_SAMPLES * 2 * 2, "two frames, both channels");
        assert_eq!(lb.pending.len(), 100);
        assert!(out.as_chunks::<2>().0.iter().all(|c| c[0] == c[1]), "a mono mic plays on both sides");
        assert_eq!(out[2], 0.3 * 0.2f32.sin());
    }

    #[test]
    fn volumes_apply_and_the_speaker_never_clips() {
        let mut lb = Loopback::default();
        let (mut quiet, mut loud) = (Vec::new(), Vec::new());
        lb.pending = vec![0.2; FRAME_SAMPLES];
        lb.drain(Gains { output: 0.5, ..PLAIN }, &mut quiet);
        assert!((quiet[0] - 0.1).abs() < 1e-6, "the output volume scales it");
        lb.pending = vec![0.9; FRAME_SAMPLES];
        lb.drain(Gains { input: 4.0, output: 2.0, ..PLAIN }, &mut loud);
        assert!(loud.iter().all(|s| (-1.0..=1.0).contains(s)));
    }

    #[test]
    fn the_level_follows_the_microphone() {
        let mut lb = Loopback::default();
        let mut out = Vec::new();
        // 200 ms of loud sound, then of near silence: one coarse step up, one down.
        lb.pending = vec![0.5; FRAME_SAMPLES * 10];
        let up = lb.drain(PLAIN, &mut out).expect("a first level");
        assert!(up > 0.9, "-6 dB is near the top of the meter: {up}");
        lb.pending = vec![0.0001; FRAME_SAMPLES * 10];
        let down = lb.drain(PLAIN, &mut out).expect("it dropped");
        assert!(down < up - 0.3);
    }

    #[test]
    fn noise_suppression_starts_silent_and_can_be_left_out() {
        let (mut on, mut off) = (Loopback::default(), Loopback::default());
        let (mut a, mut b) = (Vec::new(), Vec::new());
        on.pending = tone(FRAME_SAMPLES, 0.3);
        off.pending = tone(FRAME_SAMPLES, 0.3);
        on.drain(Gains { noise: true, ..PLAIN }, &mut a);
        off.drain(PLAIN, &mut b);
        assert!(a[..20].iter().all(|s| *s == 0.0), "RNNoise's first block is silenced");
        assert!(b.iter().any(|s| s.abs() > 0.2), "without it the mic passes unchanged");
    }

    #[test]
    fn a_test_that_could_not_open_tells_its_owner_once_and_a_replaced_one_stays_quiet() {
        let called = std::cell::Cell::new(0);
        let generation = GENERATION.fetch_add(1, Relaxed) + 1;
        finish(true, generation, || called.set(called.get() + 1));
        assert_eq!(called.get(), 0, "an opened test that ended on its own is not a failure");
        finish(false, generation, || called.set(called.get() + 1));
        assert_eq!(called.get(), 1);
        GENERATION.fetch_add(1, Relaxed);
        finish(false, generation, || called.set(called.get() + 1));
        assert_eq!(called.get(), 1, "a newer test owns the state now");
    }

    #[test]
    fn a_stopped_test_clears_the_flag() {
        TESTING.store(true, Relaxed);
        stopped();
        assert!(!testing());
    }
}
