//! Audio engine: cpal capture and playback, Opus (opus-rs) encode/decode, per-SSRC jitter
//! buffers, mixing, mute/deafen, input volume, voice activity and push-to-talk.
//!
//! OWNERSHIP: audio engineer. Keep the pub items' signatures (mod.rs and transport.rs use
//! them); add private helpers freely. Spec: VOICE_NOTES §2.8 (send), §2.9 (receive).
//!
//! Threads: one "rustcord-audio" std thread owns the cpal streams (not every cpal backend's
//! `Stream` is `Send`) and does Opus encode/decode + mixing every 10 ms; cpal callbacks only
//! convert and copy samples through lock-free bounded rings (`device::Ring`), never block and
//! never allocate. Received packets reach the thread through a bounded queue (`Playback`).
//! The audio thread and the cpal callbacks run boosted (`boost_thread`) and never touch the UI:
//! their events go through the "rustcord-audio-ev" thread (an egui repaint request takes the
//! UI's lock, which a busy UI pass can hold).
//! Push-to-talk polls `GetAsyncKeyState` (windows-sys `Win32_UI_Input_KeyboardAndMouse`) every
//! 10 ms on that thread; on Linux / macOS it reads the key as the focused window saw it.
//!
//! Memory bounds: capture queue `CAPTURE_QUEUE` frames, received queue `PACKET_QUEUE`
//! packets, jitter ≤ 12 per SSRC (`dsp::Jitter`), mic ring 200 ms, output ring ≤ 100 ms; a
//! decoder is dropped with its SSRC or after `STREAM_IDLE` without packets.

mod device;
mod dsp;
mod duck;
mod mictest;
mod oneshot;

pub use mictest::{MicTest, set_testing as set_mic_testing, stopped as mic_test_stopped, testing as mic_testing};

use super::{InputMode, VoiceEvent, VoiceEvents};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use crate::model::Id;
use dsp::{Agc, Jitter, Pop, PttGate, Speaking, Trailer, Tx, Vad};
use opus_rs::{OpusDecoder, OpusEncoder};
use oneshot::{Sent, Shots};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Discord voice format: 48 kHz, 2 channels (a mono mic is duplicated), 20 ms frames.
pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// Samples per channel in one 20 ms frame (RTP timestamp step).
pub const FRAME_SAMPLES: usize = 960;
/// Capture -> transport queue, in frames (200 ms). When full, the newest frame is dropped.
pub const CAPTURE_QUEUE: usize = 10;
/// Opus silence; sent 5 times before `Captured::End` (DAVE passes it through unencrypted).
pub const SILENCE_FRAME: [u8; 3] = [0xF8, 0xFF, 0xFE];

/// Audio thread period: push-to-talk poll, capture drain, playback refill.
const TICK: Duration = Duration::from_millis(10);
/// Received packets waiting for the audio thread; more are dropped.
const PACKET_QUEUE: usize = 64;
/// Decode scratch per channel: the longest Opus packet (120 ms).
const MAX_DECODE: usize = 5760;
/// A remote stream without packets this long is dropped with its decoder.
const STREAM_IDLE: Duration = Duration::from_secs(10);
/// `VoiceEvent::LocalLevel` every 10 frames (200 ms).
const LEVEL_FRAMES: u8 = 10;
/// Smallest level change (5 dB) worth an event: each one repaints the whole UI.
// shortcut: no "meter shown" flag; when the voice settings meter exists, report only while it is open.
const LEVEL_STEP: f32 = 0.05;

/// Settings the engine runs with. The manager sends a complete new one on every change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioConfig {
    /// cpal device names; None = the system default.
    pub input: Option<String>,
    pub output: Option<String>,
    pub mode: InputMode,
    /// Never transmit (self mute, deafen, server mute or stage suppress). Going muted while
    /// transmitting still ends with the silence frames and `Captured::End`.
    pub muted: bool,
    /// Play nothing (self or server deafen); packets are still decoded or dropped cheaply.
    pub deafened: bool,
}

/// Capture side output, in order.
#[derive(Debug, PartialEq)]
pub enum Captured {
    /// One 20 ms Opus frame (48 kHz stereo, VOIP, FEC on, 64 kbit/s), not yet E2EE-encrypted.
    Frame(Vec<u8>),
    /// Transmission stopped (after the 5 silence frames): the transport sends op 5 speaking 0.
    End,
    /// The priority-speaker key went down or up: op 5 carries flag 4 for the frames that follow.
    Priority(bool),
}

/// The audio half the transport works with.
pub struct MediaLink {
    /// Frames to send; `None` from `recv` = the audio engine is gone.
    pub captured: mpsc::Receiver<Captured>,
    pub playback: Playback,
}

/// UDP task -> audio thread.
enum Packet {
    Opus { user_id: Id, ssrc: u32, seq: u16, opus: Vec<u8>, stream: bool },
    Remove(u32),
    /// Op 5 of that SSRC says it speaks as a priority speaker (flag 4), or no longer does.
    Priority(u32, bool),
    /// A soundboard sound (48 kHz stereo, interleaved) and its gain.
    Sound(std::sync::Arc<[f32]>, f32),
    /// My own sound for the microphone (FakeNitro), the same format.
    Mine(std::sync::Arc<[f32]>, f32),
}

/// Receive path into the engine. Cheap to clone, `Send + Sync`; methods never block (called
/// from the UDP task).
#[derive(Clone)]
pub struct Playback {
    tx: std_mpsc::SyncSender<Packet>,
    /// What this handle pushes is a watched Go Live's audio (its own volume and mute, `levels`).
    stream: bool,
}

impl Playback {
    /// This handle for the audio of a watched Go Live stream.
    pub fn as_stream(&self) -> Self {
        Self { tx: self.tx.clone(), stream: true }
    }

    /// One received Opus frame, already transport- and E2EE-decrypted. `seq`/`timestamp` are
    /// the RTP fields (u16 wraparound ordering in the jitter buffer). Emits
    /// `VoiceEvent::Speaking` for `user_id` when its activity starts/stops (~250 ms rule).
    pub fn push(&self, user_id: Id, ssrc: u32, seq: u16, _timestamp: u32, opus: &[u8]) {
        // Full queue (audio thread behind): drop, the jitter buffer conceals it.
        let _ = self.tx.try_send(Packet::Opus { user_id, ssrc, seq, opus: opus.to_vec(), stream: self.stream });
    }

    /// Op 5 speaking flags of `ssrc`: whether it is a priority speaker (everyone else is lowered while it talks).
    pub fn set_priority(&self, ssrc: u32, on: bool) {
        let _ = self.tx.try_send(Packet::Priority(ssrc, on));
    }

    /// A soundboard sound to mix into the call, `gain` 0.0..=1.0. Dropped while deafened, with no
    /// speaker, or when the queue is full.
    pub fn play_sound(&self, pcm: std::sync::Arc<[f32]>, gain: f32) {
        let _ = self.tx.try_send(Packet::Sound(pcm, gain));
    }

    /// FakeNitro: my sound mixed into what the microphone sends, replacing the one still playing,
    /// and played here like any sound. While it plays frames go out even with push-to-talk up or the
    /// voice gate closed (then without my voice); a mute stops it. Dropped when the queue is full.
    pub fn send_sound(&self, pcm: std::sync::Arc<[f32]>, gain: f32) {
        let _ = self.tx.try_send(Packet::Mine(pcm, gain));
    }

    /// The SSRC is gone (op 13 client disconnect): drop its buffer and decoder.
    pub fn remove(&self, ssrc: u32) {
        let _ = self.tx.try_send(Packet::Remove(ssrc));
    }
}

/// A running engine for one call. Dropping it stops capture and playback, closes the devices
/// and ends the audio thread.
pub struct Audio {
    /// Dropping it ends the audio thread (within one tick).
    config: std_mpsc::Sender<AudioConfig>,
}

impl Audio {
    /// Start capture and playback for one call. Returns at once (the audio thread opens the
    /// devices); device errors arrive as `VoiceEvent::Error` and the call continues without
    /// that direction. `me` is used for my own `VoiceEvent::Speaking`; `VoiceEvent::LocalLevel`
    /// at most ~5 per second, only on a 5 % change.
    pub fn start(cfg: AudioConfig, me: Id, events: VoiceEvents) -> (Audio, MediaLink) {
        let (frames, captured) = mpsc::channel(CAPTURE_QUEUE);
        let (packets, packet_rx) = std_mpsc::sync_channel(PACKET_QUEUE);
        let (config, config_rx) = std_mpsc::channel();
        let (ev_tx, ev_rx) = std_mpsc::channel();
        let ev = events.clone();
        // Ends once the engine and its cpal streams dropped their senders.
        let forward = std::thread::Builder::new().name("rustcord-audio-ev".into()).spawn(move || ev_rx.iter().for_each(|e| events.send(e)));
        let spawned = std::thread::Builder::new().name("rustcord-audio".into()).spawn(move || {
            boost_thread();
            Engine::new(cfg, me, Events(ev_tx), frames).run(config_rx, packet_rx);
        });
        if spawned.is_err() || forward.is_err() {
            ev.send(VoiceEvent::Error("Could not start audio.".into()));
        }
        (Audio { config }, MediaLink { captured, playback: Playback { tx: packets, stream: false } })
    }

    /// Apply a new config: mute/deafen/mode at once; devices re-opened only when the names
    /// changed (the `MediaLink` stays valid).
    pub fn set_config(&self, cfg: AudioConfig) {
        let _ = self.config.send(cfg);
    }
}

/// `(inputs, outputs)` device names of the default cpal host. Blocking (WASAPI): call it
/// from `spawn_blocking`.
pub fn list_devices() -> (Vec<String>, Vec<String>) {
    device::list(&cpal::default_host())
}

/// Whether the push-to-talk key is held (global; the key still reaches other apps).
#[cfg(windows)]
fn key_down(vk: u16) -> bool {
    // SAFETY: GetAsyncKeyState only reads the global key state; any key code is valid.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(vk)) < 0 }
}

/// Linux, macOS: the key as the window last saw it (`set_ptt_held`; no global key state).
#[cfg(not(windows))]
fn key_down(_vk: u16) -> bool {
    PTT_HELD.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(windows))]
static PTT_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Linux, macOS: the push-to-talk key is held in the focused Rustcord window (set each pass by
/// `user_settings::logic`; false while the window is in the background).
#[cfg(not(windows))]
pub fn set_ptt_held(held: bool) {
    PTT_HELD.store(held, std::sync::atomic::Ordering::Relaxed);
}

/// Input volume slider maximum (percent; Settings > Voice & Video).
pub const MAX_INPUT_VOLUME: u16 = 200;

/// Input gain as f32 bits, read for every captured frame so a change applies at once (also mid-call).
static INPUT_GAIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

/// Microphone volume in percent (clamped to `MAX_INPUT_VOLUME`), from now on.
pub fn set_input_volume(percent: u16) {
    INPUT_GAIN.store(dsp::volume_gain(percent).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Automatic gain control on/off (Settings > Voice & Video > Advanced), read for every frame.
static AGC_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_agc(on: bool) {
    AGC_ON.store(on, Relaxed);
}

pub use dsp::DEFAULT_BITRATE;

/// The call's voice channel bitrate (bit/s) for the send encoder, from the channel and the server's boost tier.
pub fn set_bitrate(bps: u32) {
    dsp::set_bitrate(bps);
}

/// Noise suppression on/off (Settings > Voice & Video, the voice panel's button), read for every frame.
/// On until the saved choice says otherwise.
static NOISE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_noise_suppression(on: bool) {
    NOISE_ON.store(on, Relaxed);
}

/// Automatic input sensitivity on/off (voice activity only), read for every frame.
static AUTO_SENS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_auto_sensitivity(on: bool) {
    AUTO_SENS.store(on, Relaxed);
}

/// Attenuation settings, packed by `duck::pack` (0 = off), read for every tick.
static ATTENUATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Lowers other applications (Windows) by `percent` while I speak and/or others speak.
pub fn set_attenuation(percent: u8, when_i_speak: bool, when_others_speak: bool) {
    ATTENUATION.store(duck::pack(percent, when_i_speak, when_others_speak), Relaxed);
}

/// At startup: puts back the volumes a crashed run left lowered (Windows).
pub fn recover_ducking() {
    duck::recover();
}

/// What my permissions in the connected channel allow: voice activity (Use Voice Activity) and
/// speaking at all (Speak). Set by `ui::call::sync`; both open until a channel says otherwise.
static VAD_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static SPEAK_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_input_permissions(vad: bool, speak: bool) {
    VAD_ALLOWED.store(vad, Relaxed);
    SPEAK_ALLOWED.store(speak, Relaxed);
}

/// Whether the input gate `open` may open the mic: without Use Voice Activity only push to talk
/// does, as Discord makes such a channel push to talk.
fn gate_allowed(mode: InputMode, vad_allowed: bool, open: bool) -> bool {
    open && (vad_allowed || matches!(mode, InputMode::PushToTalk { .. }))
}

/// The Push to Talk (Priority) key (virtual-key code, 0 = none) and whether I may use it here (the
/// Priority Speaker permission in the connected server channel, set by `ui::call::sync`).
static PRIORITY_KEY: AtomicU32 = AtomicU32::new(0);
static PRIORITY_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_priority_key(vk: u16) {
    PRIORITY_KEY.store(u32::from(vk), Relaxed);
}

pub fn priority_key() -> u16 {
    PRIORITY_KEY.load(Relaxed) as u16
}

pub fn set_priority_allowed(allowed: bool) {
    PRIORITY_ALLOWED.store(allowed, Relaxed);
}

/// The key to watch: set and allowed.
fn priority_vk() -> Option<u16> {
    watched(priority_key(), PRIORITY_ALLOWED.load(Relaxed))
}

fn watched(key: u16, allowed: bool) -> Option<u16> {
    Some(key).filter(|&vk| vk != 0 && allowed)
}

/// Whether the priority key is held (global key state on Windows).
#[cfg(windows)]
fn priority_down(vk: u16) -> bool {
    key_down(vk)
}

/// Linux, macOS: the key as the focused window last saw it (`set_priority_held`, as push to talk).
#[cfg(not(windows))]
fn priority_down(_vk: u16) -> bool {
    PRIORITY_HELD.load(Relaxed)
}

#[cfg(not(windows))]
static PRIORITY_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Linux, macOS: the priority key is held in the focused Rustcord window (set each pass by
/// `user_settings::logic`; false while the window is in the background).
#[cfg(not(windows))]
pub fn set_priority_held(held: bool) {
    PRIORITY_HELD.store(held, Relaxed);
}

/// Push to mute: a key (virtual-key code, 0 = none) and the modifiers held with it, packed as
/// `mods << 16 | vk`. While the chord is held nothing is sent, in any input mode (Settings >
/// Keybinds). Like push to talk it reads the key state, so the keys still reach other apps.
static MUTE_CHORD: AtomicU32 = AtomicU32::new(0);

/// Modifier bits of `set_mute_chord`.
pub const CHORD_CTRL: u8 = 1;
pub const CHORD_SHIFT: u8 = 2;
pub const CHORD_ALT: u8 = 4;

pub fn set_mute_chord(vk: u16, mods: u8) {
    MUTE_CHORD.store(u32::from(mods) << 16 | u32::from(vk), Relaxed);
}

/// The chord, when one is set.
fn mute_chord() -> Option<(u16, u8)> {
    let v = MUTE_CHORD.load(Relaxed);
    Some((v as u16, (v >> 16) as u8)).filter(|c| c.0 != 0)
}

/// The key and every modifier of the chord are down, per `down`.
#[cfg_attr(not(windows), allow(dead_code))]
fn chord_down(vk: u16, mods: u8, down: impl Fn(u16) -> bool) -> bool {
    [(CHORD_CTRL, 0x11), (CHORD_SHIFT, 0x10), (CHORD_ALT, 0x12)].into_iter().all(|(bit, key)| mods & bit == 0 || down(key)) && down(vk)
}

/// Whether the push to mute chord is held (global key state on Windows).
#[cfg(windows)]
fn mute_down(vk: u16, mods: u8) -> bool {
    chord_down(vk, mods, key_down)
}

/// Linux, macOS: the chord as the focused window last saw it (`set_mute_held`).
#[cfg(not(windows))]
fn mute_down(_vk: u16, _mods: u8) -> bool {
    MUTE_HELD.load(Relaxed)
}

#[cfg(not(windows))]
static MUTE_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Linux, macOS: the push to mute chord is held in the focused Rustcord window (set each pass by
/// `user_settings::app`; false while the window is in the background).
#[cfg(not(windows))]
pub fn set_mute_held(held: bool) {
    MUTE_HELD.store(held, Relaxed);
}

/// Everyone else's volume while a priority speaker talks (-6 dB).
const PRIORITY_DUCK: f32 = 0.5;

/// Push-to-talk release delay slider maximum (ms; Settings > Voice & Video).
pub const MAX_PTT_RELEASE_MS: u16 = 2000;

/// Push-to-talk stays open this long (ms) after the key is released (20: just the poll jitter).
static PTT_RELEASE_MS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(20);

pub fn set_ptt_release(ms: u16) {
    // At least one tick: the key's gate opens until `now + delay`, so a delay of 0 would never open.
    PTT_RELEASE_MS.store(u32::from(ms.clamp(TICK.as_millis() as u16, MAX_PTT_RELEASE_MS)), Relaxed);
}

/// Output volume slider maximum (percent; Settings > Voice & Video, the headphone menu).
pub const MAX_OUTPUT_VOLUME: u16 = 200;

/// Output gain as f32 bits, read for every mixed frame so a change applies at once (also mid-call).
static OUTPUT_GAIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

/// Output volume in percent (clamped to `MAX_OUTPUT_VOLUME`) of the voice mix and of stream audio, from now on.
pub fn set_output_volume(percent: u16) {
    OUTPUT_GAIN.store(dsp::volume_gain(percent.min(MAX_OUTPUT_VOLUME)).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The output volume as a plain factor (0.0 ..= 2.0) for stream audio, which has its own volume on top.
pub fn output_factor() -> f32 {
    f32::from_bits(OUTPUT_GAIN.load(std::sync::atomic::Ordering::Relaxed)).sqrt()
}

/// Scales the mixed frame by the output gain (the caller clips); gain 1 leaves it untouched.
fn apply_output(mix: &mut [f32], gain: f32) {
    if gain != 1.0 {
        mix.iter_mut().for_each(|s| *s *= gain);
    }
}

/// Events of the audio thread and the cpal callbacks, handed to the UI by "rustcord-audio-ev".
#[derive(Clone)]
struct Events(std_mpsc::Sender<VoiceEvent>);

impl Events {
    fn send(&self, ev: VoiceEvent) {
        let _ = self.0.send(ev);
    }
}

/// MMCSS "Pro Audio" for the calling thread (the audio thread, each cpal callback thread), else
/// time-critical priority. With every core busy (a game) a normal thread waited 64 ms (median)
/// for its 10 ms tick, longer than the 40 ms the speaker ring holds; boosted 16 ms (measured).
// shortcut: Windows only; cpal's `realtime` feature (audio_thread_priority) for Linux/macOS if they stutter.
#[cfg(windows)]
fn boost_thread() {
    use windows_sys::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
    let mut task = 0;
    // SAFETY: a static NUL-terminated name and a valid out pointer; the registration lasts as
    // long as the thread. SetThreadPriority takes the current thread's pseudo handle.
    unsafe {
        if AvSetMmThreadCharacteristicsW(windows_sys::w!("Pro Audio"), &mut task).is_null() {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        }
    }
}

#[cfg(not(windows))]
fn boost_thread() {}

/// Since Rustcord started (Settings > Advanced, ClientDiagnostics): the speaker ran dry while
/// someone talked, packets that came after their slot (dropped), frames concealed (lost or late).
static UNDERRUNS: AtomicU32 = AtomicU32::new(0);
static LATE: AtomicU32 = AtomicU32::new(0);
static CONCEALED: AtomicU32 = AtomicU32::new(0);

/// `(underruns, late packets, concealed frames)` since start.
pub fn stats() -> (u32, u32, u32) {
    (UNDERRUNS.load(Relaxed), LATE.load(Relaxed), CONCEALED.load(Relaxed))
}

fn count(c: &AtomicU32) {
    c.fetch_add(1, Relaxed);
}

/// One remote SSRC.
struct Remote {
    user_id: Id,
    jitter: Jitter,
    /// Created on the first frame played.
    decoder: Option<OpusDecoder>,
    speaking: Speaking,
    last_packet: Instant,
    /// A watched stream's audio, not the person's voice.
    stream: bool,
}

/// The input level the UI shows: the peak of 200 ms, reported only when it moved a step.
struct Meter {
    frames: u8,
    peak: f32,
    sent: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Meter { frames: 0, peak: -100.0, sent: -1.0 }
    }
}

impl Meter {
    /// One 20 ms frame at `db`; the new level (0 while `muted`) when 200 ms passed and it moved by `LEVEL_STEP`.
    fn add(&mut self, db: f32, muted: bool) -> Option<f32> {
        self.peak = self.peak.max(db);
        self.frames += 1;
        if self.frames < LEVEL_FRAMES {
            return None;
        }
        let level = if muted { 0.0 } else { dsp::level(self.peak) };
        (self.frames, self.peak) = (0, -100.0);
        ((level - self.sent).abs() >= LEVEL_STEP).then(|| {
            self.sent = level;
            level
        })
    }
}

/// Everything the audio thread owns.
struct Engine {
    cfg: AudioConfig,
    me: Id,
    events: Events,
    captured: mpsc::Sender<Captured>,
    host: cpal::Host,
    input: Option<device::Input>,
    output: Option<device::Output>,
    encoder: Option<OpusEncoder>,
    vad: Vad,
    agc: Agc,
    denoise: dsp::Denoiser,
    duck: duck::Ducker,
    trailer: Trailer,
    ptt: PttGate,
    /// The priority key's gate, and what the transport was last told.
    priority: PttGate,
    priority_sent: bool,
    /// The push to mute chord is held: nothing is sent.
    push_muted: bool,
    /// SSRCs whose op 5 says priority.
    priority_ssrcs: HashSet<u32>,
    /// 48 kHz mono not yet cut into frames.
    pending: Vec<f32>,
    meter: Meter,
    streams: HashMap<u32, Remote>,
    /// Soundboard sounds being played.
    shots: Shots,
    /// My sound going out through the microphone (FakeNitro).
    sent: Sent,
    decoded: Vec<f32>,
    mix: Vec<f32>,
    /// The speaker ring held audio after the last refill (empty now = it ran dry).
    playing: bool,
}

impl Engine {
    fn new(cfg: AudioConfig, me: Id, events: Events, captured: mpsc::Sender<Captured>) -> Self {
        let encoder = dsp::encoder().map_err(|_| events.send(VoiceEvent::Error("Could not start the voice encoder.".into()))).ok();
        Self {
            cfg,
            me,
            events,
            captured,
            host: cpal::default_host(),
            input: None,
            output: None,
            encoder,
            vad: Vad::default(),
            agc: Agc::default(),
            denoise: dsp::Denoiser::default(),
            duck: duck::Ducker::new(),
            trailer: Trailer::default(),
            ptt: PttGate::default(),
            priority: PttGate::default(),
            priority_sent: false,
            push_muted: false,
            priority_ssrcs: HashSet::new(),
            pending: Vec::new(),
            meter: Meter::default(),
            streams: HashMap::new(),
            shots: Shots::default(),
            sent: Sent::default(),
            decoded: vec![0.0; MAX_DECODE * CHANNELS],
            mix: vec![0.0; FRAME_SAMPLES * CHANNELS],
            playing: false,
        }
    }

    fn run(mut self, config: std_mpsc::Receiver<AudioConfig>, packets: std_mpsc::Receiver<Packet>) {
        self.open_input();
        self.open_output();
        loop {
            match config.recv_timeout(TICK) {
                Ok(cfg) => self.set_config(cfg),
                Err(std_mpsc::RecvTimeoutError::Timeout) => {}
                Err(std_mpsc::RecvTimeoutError::Disconnected) => return, // `Audio` dropped
            }
            let now = Instant::now();
            for p in packets.try_iter() {
                self.on_packet(p, now);
            }
            self.capture(now);
            self.play();
            self.expire(now);
            self.attenuate(now);
        }
    }

    fn set_config(&mut self, cfg: AudioConfig) {
        let (new_input, new_output) = (cfg.input != self.cfg.input, cfg.output != self.cfg.output);
        if cfg.deafened && !self.cfg.deafened {
            for r in self.streams.values_mut() {
                r.jitter = Jitter::default();
            }
            self.shots.clear();
        }
        self.cfg = cfg;
        if new_input {
            self.open_input();
        }
        if new_output {
            self.open_output();
        }
    }

    fn open_input(&mut self) {
        self.input = None; // release the old device first
        match device::Input::open(&self.host, self.cfg.input.as_deref(), &self.events) {
            Ok(input) => self.input = Some(input),
            Err(e) => self.events.send(VoiceEvent::Error(e)),
        }
    }

    fn open_output(&mut self) {
        self.output = None;
        match device::Output::open(&self.host, self.cfg.output.as_deref(), &self.events) {
            Ok(output) => self.output = Some(output),
            Err(e) => self.events.send(VoiceEvent::Error(e)),
        }
    }

    fn speaking(&self, user_id: Id, speaking: bool) {
        self.events.send(VoiceEvent::Speaking { user_id, speaking });
    }

    /// Other apps get quieter while I or somebody else speaks (the settings pick which).
    fn attenuate(&mut self, now: Instant) {
        let others = !self.cfg.deafened && self.streams.values().any(|r| r.speaking.is_on());
        self.duck.update(now, duck::wanted(ATTENUATION.load(Relaxed), self.trailer.talking(), others));
    }

    // ---- send path ----

    fn capture(&mut self, now: Instant) {
        let Some(input) = &mut self.input else { return };
        input.read(&mut self.pending);
        if let InputMode::PushToTalk { vk } = self.cfg.mode
            && key_down(vk)
        {
            self.ptt.held(now, Duration::from_millis(u64::from(PTT_RELEASE_MS.load(Relaxed))));
        }
        self.push_muted = mute_chord().is_some_and(|(vk, mods)| mute_down(vk, mods));
        if let Some(vk) = priority_vk()
            && priority_down(vk)
        {
            self.priority.held(now, Duration::from_millis(u64::from(PTT_RELEASE_MS.load(Relaxed))));
        }
        let gain = f32::from_bits(INPUT_GAIN.load(std::sync::atomic::Ordering::Relaxed));
        let mut frame = [0.0; FRAME_SAMPLES];
        let mut used = 0;
        while self.pending.len() - used >= FRAME_SAMPLES {
            frame.copy_from_slice(&self.pending[used..used + FRAME_SAMPLES]);
            used += FRAME_SAMPLES;
            // Before the gain: RNNoise expects the level the microphone gave. The gate and the meter see the cleaned voice.
            if NOISE_ON.load(Relaxed) {
                self.denoise.process(&mut frame);
            } else {
                self.denoise.idle();
            }
            dsp::apply_volume(&mut frame, gain);
            self.on_frame(&frame, now);
        }
        self.pending.drain(..used);
    }

    fn on_frame(&mut self, mono: &[f32; FRAME_SAMPLES], now: Instant) {
        let db = dsp::db(mono);
        self.report_level(db);
        self.vad.track(db);
        let (gate, threshold) = match self.cfg.mode {
            InputMode::VoiceActivity { .. } if AUTO_SENS.load(Relaxed) => self.vad.open_auto(db),
            InputMode::VoiceActivity { threshold_db } => (self.vad.open(db, threshold_db), threshold_db),
            InputMode::PushToTalk { .. } => (self.ptt.open(now), f32::NEG_INFINITY),
        };
        let gate = gate_allowed(self.cfg.mode, VAD_ALLOWED.load(Relaxed), gate);
        // The priority key is a push-to-talk key of its own: it opens the mic and marks the voice as priority.
        let can_send = !self.cfg.muted && !self.push_muted && SPEAK_ALLOWED.load(Relaxed);
        // A mute cuts my sound short, here too.
        if !can_send && self.sent.playing() {
            self.sent.stop();
            self.shots.stop_mine();
        }
        let priority = can_send && priority_vk().is_some() && self.priority.open(now);
        // A sound of mine (FakeNitro) holds the microphone open to its end; my voice only goes along when the gate is open too.
        let voice = gate || priority;
        let open = can_send && (voice || self.sent.playing());
        if priority != self.priority_sent {
            self.priority_sent = priority;
            self.send(Captured::Priority(priority));
        }
        let was_talking = self.trailer.talking();
        match self.trailer.next(open) {
            Tx::Voice => {
                if !was_talking {
                    self.speaking(self.me, true);
                }
                // The gate and the level meter see the voice as the mic gives it; only what is sent is levelled.
                let mut leveled = *mono;
                if AGC_ON.load(Relaxed) {
                    self.agc.process(&mut leveled, db, dsp::agc_speech(db, threshold, self.vad.floor_db()));
                }
                if !voice {
                    leveled = [0.0; FRAME_SAMPLES];
                }
                self.sent.mix_into(&mut leveled);
                if let Some(opus) = self.encoder.as_mut().and_then(|enc| dsp::encode(enc, &leveled)) {
                    self.send(Captured::Frame(opus));
                }
            }
            Tx::Silence => self.send(Captured::Frame(SILENCE_FRAME.to_vec())),
            Tx::End => {
                self.send(Captured::End);
                self.speaking(self.me, false);
            }
            Tx::Nothing => {}
        }
    }

    /// Full queue (transport behind or not connected yet): the newest frame is dropped.
    fn send(&self, c: Captured) {
        let _ = self.captured.try_send(c);
    }

    /// Peak level of the last 200 ms, only when it moved by `LEVEL_STEP`; 0 while muted.
    fn report_level(&mut self, db: f32) {
        if let Some(level) = self.meter.add(db, self.cfg.muted) {
            self.events.send(VoiceEvent::LocalLevel(level));
        }
    }

    // ---- receive path ----

    fn on_packet(&mut self, p: Packet, now: Instant) {
        match p {
            Packet::Priority(ssrc, on) => {
                if on {
                    self.priority_ssrcs.insert(ssrc);
                } else {
                    self.priority_ssrcs.remove(&ssrc);
                }
            }
            Packet::Remove(ssrc) => {
                self.priority_ssrcs.remove(&ssrc);
                if let Some(r) = self.streams.remove(&ssrc)
                    && r.speaking.is_on()
                {
                    self.speaking(r.user_id, false);
                }
            }
            Packet::Sound(pcm, gain) => {
                if !self.cfg.deafened && self.output.is_some() {
                    self.shots.add(pcm, gain);
                }
            }
            // The picker let it through; a mute since then wins.
            Packet::Mine(..) if self.cfg.muted => {}
            Packet::Mine(..) if self.input.is_none() => self.events.send(VoiceEvent::Error("No microphone is open to play the sound through.".into())),
            Packet::Mine(pcm, gain) => {
                self.sent.start(pcm.clone(), gain);
                if !self.cfg.deafened && self.output.is_some() {
                    self.shots.add_mine(pcm, gain);
                }
            }
            Packet::Opus { user_id, ssrc, seq, opus, stream } => {
                let playing = !self.cfg.deafened && self.output.is_some();
                let r = self.streams.entry(ssrc).or_insert_with(|| Remote {
                    user_id,
                    jitter: Jitter::default(),
                    decoder: None,
                    speaking: Speaking::default(),
                    last_packet: now,
                    stream,
                });
                (r.user_id, r.last_packet) = (user_id, now);
                if let Some(speaking) = r.speaking.packet(opus != SILENCE_FRAME, now) {
                    self.events.send(VoiceEvent::Speaking { user_id, speaking });
                }
                // Deafened or no speaker: dropped cheaply, nothing would pull the buffer.
                if playing && !r.jitter.push(seq, opus) {
                    count(&LATE);
                }
            }
        }
    }

    fn play(&mut self) {
        let Some(out) = self.output.as_mut().filter(|_| !self.cfg.deafened) else {
            self.playing = false;
            return;
        };
        let dry = out.is_empty();
        for i in 0..3 {
            if !out.wants_more() || !mix_frame(&mut self.streams, &mut self.shots, &self.priority_ssrcs, &mut self.decoded, &mut self.mix) {
                break;
            }
            if i == 0 && dry && self.playing {
                count(&UNDERRUNS);
            }
            out.write(&self.mix);
        }
        self.playing = !out.is_empty();
    }

    /// Speaking timeouts; forgets streams that went quiet long ago.
    fn expire(&mut self, now: Instant) {
        let events = &self.events;
        self.streams.retain(|_, r| {
            if r.speaking.expired(now) {
                events.send(VoiceEvent::Speaking { user_id: r.user_id, speaking: false });
            }
            now.duration_since(r.last_packet) < STREAM_IDLE
        });
    }
}

/// Somebody who is a priority speaker (op 5 flag 4) is talking now: the others are lowered.
fn priority_speaking(streams: &HashMap<u32, Remote>, priority: &HashSet<u32>) -> bool {
    priority.iter().any(|ssrc| streams.get(ssrc).is_some_and(|r| r.speaking.is_on()))
}

/// Mixes the next 20 ms of every playing stream and soundboard sound into `mix` (48 kHz stereo,
/// clipped). False when nothing is playing.
fn mix_frame(streams: &mut HashMap<u32, Remote>, shots: &mut Shots, priority: &HashSet<u32>, decoded: &mut [f32], mix: &mut [f32]) -> bool {
    mix.fill(0.0);
    let mut playing = false;
    let ducked = priority_speaking(streams, priority);
    for (ssrc, r) in streams.iter_mut() {
        let pop = r.jitter.pop();
        match pop {
            Pop::Idle => continue,
            Pop::Lost => count(&CONCEALED),
            Pop::Frame(_) => {}
        }
        playing = true;
        if r.decoder.is_none() {
            r.decoder = OpusDecoder::new(SAMPLE_RATE as i32, CHANNELS).ok();
        }
        let Some(dec) = r.decoder.as_mut() else { continue };
        let n = match (&pop, r.jitter.fec()) {
            (Pop::Frame(opus), _) => dec.decode(opus, MAX_DECODE, decoded),
            (_, Some(next)) => dec.decode_fec(next, FRAME_SAMPLES, decoded),
            _ => dec.decode(&[], FRAME_SAMPLES, decoded), // packet loss concealment
        };
        // shortcut: only the first 20 ms of a longer packet plays; Discord clients send 20 ms.
        if let Ok(n) = n {
            let pcm = &mut decoded[..n.min(FRAME_SAMPLES) * CHANNELS];
            // The person's or stream's own volume and mute (`levels`, VolumeBooster); the mix is clipped below.
            let own = if r.stream { crate::voice::levels::factor(r.user_id, true) } else { crate::plugins::voice::gain(r.user_id) };
            let gain = own * if ducked && !priority.contains(ssrc) { PRIORITY_DUCK } else { 1.0 };
            if gain != 1.0 {
                pcm.iter_mut().for_each(|s| *s *= gain);
            }
            dsp::mix_into(mix, pcm);
        }
    }
    playing |= shots.mix_into(mix);
    apply_output(mix, f32::from_bits(OUTPUT_GAIN.load(std::sync::atomic::Ordering::Relaxed)));
    dsp::clip(mix);
    playing
}

/// Test hooks for the transport's offline loopback test (no devices).
#[cfg(test)]
pub(super) mod test_hooks {
    use super::*;

    /// Encodes 20 ms mono frames like the capture path does.
    pub fn encoder() -> impl FnMut(&[f32; FRAME_SAMPLES]) -> Vec<u8> {
        let mut enc = dsp::encoder().unwrap();
        move |mono| dsp::encode(&mut enc, mono).unwrap()
    }

    /// A `Playback` and a speaker that plays what it received through the real jitter
    /// buffers, decoders and mixer: one 20 ms stereo frame per call, None while silent.
    pub fn speaker() -> (Playback, impl FnMut() -> Option<Vec<f32>>) {
        let (tx, rx) = std_mpsc::sync_channel(PACKET_QUEUE);
        let (mut streams, mut shots) = (HashMap::new(), Shots::default());
        let (mut decoded, mut mix) = (vec![0.0; MAX_DECODE * CHANNELS], vec![0.0; FRAME_SAMPLES * CHANNELS]);
        let speaker = move || {
            for p in rx.try_iter() {
                match p {
                    Packet::Opus { user_id, ssrc, seq, opus, .. } => {
                        let r = streams.entry(ssrc).or_insert_with(|| tests::remote(user_id.0));
                        r.jitter.push(seq, opus);
                    }
                    Packet::Sound(pcm, gain) => _ = shots.add(pcm, gain),
                    _ => {}
                }
            }
            mix_frame(&mut streams, &mut shots, &HashSet::new(), &mut decoded, &mut mix).then(|| mix.clone())
        };
        (Playback { tx, stream: false }, speaker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn remote(user: u64) -> Remote {
        Remote { user_id: Id(user), jitter: Jitter::default(), decoder: None, speaking: Speaking::default(), last_packet: Instant::now(), stream: false }
    }

    #[test]
    fn output_gain_scales_the_mix() {
        let mut m = [0.2, -0.4];
        apply_output(&mut m, dsp::volume_gain(100));
        assert_eq!(m, [0.2, -0.4]);
        apply_output(&mut m, dsp::volume_gain(50));
        assert_eq!(m, [0.05, -0.1]);
        apply_output(&mut m, dsp::volume_gain(0));
        assert_eq!(m, [0.0, -0.0]);
    }

    #[test]
    fn a_soundboard_sound_is_mixed_with_the_voices_and_scaled_by_the_output_volume() {
        let (playback, mut speaker) = test_hooks::speaker();
        assert!(speaker().is_none(), "silent without a sound");
        playback.play_sound(vec![0.25; FRAME_SAMPLES * CHANNELS * 2].into(), 0.5);
        let frame = speaker().expect("the sound plays");
        assert!(frame.iter().all(|&s| (s - 0.125).abs() < 1e-6), "{:?}", &frame[..2]);
        assert!(speaker().is_some() && speaker().is_none(), "two frames long, then silent");
    }

    #[test]
    fn mixes_streams_and_conceals_loss() {
        let mut enc = dsp::encoder().unwrap();
        let loud = [0.6; FRAME_SAMPLES];
        let mut streams = HashMap::from([(1, remote(10)), (2, remote(20))]);
        for seq in 0..3 {
            let opus = dsp::encode(&mut enc, &loud).unwrap();
            streams.get_mut(&1).unwrap().jitter.push(seq, opus.clone());
            streams.get_mut(&2).unwrap().jitter.push(seq, opus);
        }
        let (mut decoded, mut mix) = (vec![0.0; MAX_DECODE * CHANNELS], vec![0.0; FRAME_SAMPLES * CHANNELS]);
        for _ in 0..3 {
            assert!(mix_frame(&mut streams, &mut Shots::default(), &HashSet::new(), &mut decoded, &mut mix));
            assert!(mix.iter().all(|s| (-1.0..=1.0).contains(s)), "clipped");
        }
        assert!(mix_frame(&mut streams, &mut Shots::default(), &HashSet::new(), &mut decoded, &mut mix), "an underrun is concealed");
        assert!(streams.values().all(|r| r.decoder.is_some()));

        let mut quiet = HashMap::from([(3, remote(30))]);
        assert!(!mix_frame(&mut quiet, &mut Shots::default(), &HashSet::new(), &mut decoded, &mut mix), "nothing buffered: nothing plays");
        assert!(mix.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_priority_speaker_lowers_everyone_else() {
        let tone: Vec<f32> = (0..FRAME_SAMPLES).map(|i| 0.3 * (i as f32 * 0.13).sin()).collect();
        let tone: [f32; FRAME_SAMPLES] = tone.try_into().unwrap();
        let (mut decoded, mut mix) = (vec![0.0; MAX_DECODE * CHANNELS], vec![0.0; FRAME_SAMPLES * CHANNELS]);
        // Two streams (SSRC 1 and 2) playing the same tone; the energy of the fourth mixed frame.
        let mut energy = |priority: &HashSet<u32>, talking: bool| {
            let mut enc = dsp::encoder().unwrap();
            let mut streams = HashMap::from([(1, remote(10)), (2, remote(20))]);
            for (ssrc, r) in &mut streams {
                for seq in 0..6 {
                    r.jitter.push(seq, dsp::encode(&mut enc, &tone).unwrap());
                }
                if talking || *ssrc == 1 {
                    r.speaking.packet(true, Instant::now());
                }
            }
            for _ in 0..4 {
                assert!(mix_frame(&mut streams, &mut Shots::default(), priority, &mut decoded, &mut mix));
            }
            mix.iter().map(|s| s.abs()).sum::<f32>()
        };
        let plain = energy(&HashSet::new(), true);
        assert!(plain > 50.0, "the tone is audible: {plain}");
        // Stream 2 marked priority and talking: stream 1 is halved, stream 2 stays.
        let ducked = energy(&HashSet::from([2]), true);
        assert!((ducked / plain - 0.75).abs() < 0.03, "{ducked} vs {plain}");
        // Marked but silent (no voice packet lately): nobody is lowered.
        let idle = energy(&HashSet::from([2]), false);
        assert!((idle / plain - 1.0).abs() < 0.03, "{idle} vs {plain}");
    }

    #[test]
    fn a_zero_release_delay_still_opens_the_gate() {
        set_ptt_release(0);
        assert_eq!(PTT_RELEASE_MS.load(Relaxed), 10);
        set_ptt_release(5000);
        assert_eq!(PTT_RELEASE_MS.load(Relaxed), u32::from(MAX_PTT_RELEASE_MS));
        set_ptt_release(20);
    }

    #[test]
    fn push_to_mute_needs_the_key_and_every_modifier_of_its_chord() {
        let held = |keys: &'static [u16]| move |k: u16| keys.contains(&k);
        assert!(chord_down(0x4D, 0, held(&[0x4D])), "a bare key");
        assert!(!chord_down(0x4D, 0, held(&[])));
        assert!(chord_down(0x4D, CHORD_CTRL | CHORD_SHIFT, held(&[0x11, 0x10, 0x4D])));
        assert!(!chord_down(0x4D, CHORD_CTRL | CHORD_SHIFT, held(&[0x11, 0x4D])), "Shift missing");
        assert!(!chord_down(0x4D, CHORD_ALT, held(&[0x12])), "only the modifier");
        set_mute_chord(0, CHORD_CTRL);
        assert_eq!(mute_chord(), None, "no key, no chord");
        set_mute_chord(0x4D, CHORD_ALT);
        assert_eq!(mute_chord(), Some((0x4D, CHORD_ALT)));
        set_mute_chord(0, 0);
    }

    #[test]
    fn a_held_push_to_mute_closes_the_mic_whatever_the_mode() {
        let (ev_tx, _ev_rx) = std_mpsc::channel();
        let (tx, mut rx) = mpsc::channel(8);
        let mut e = Engine::new(AudioConfig::default(), Id(1), Events(ev_tx), tx);
        SPEAK_ALLOWED.store(true, Relaxed);
        let loud = [0.5f32; FRAME_SAMPLES];
        let mut sent = |e: &mut Engine| {
            let now = Instant::now();
            for _ in 0..30 {
                e.on_frame(&loud, now);
            }
            std::iter::from_fn(|| rx.try_recv().ok()).filter(|c| matches!(c, Captured::Frame(_))).count()
        };
        assert!(sent(&mut e) > 0, "voice activity sends a loud frame");
        e.push_muted = true;
        e.trailer = Trailer::default();
        let after = sent(&mut e);
        assert_eq!(after, 0, "held: nothing is sent");
    }

    #[test]
    fn my_sound_opens_the_mic_through_push_to_talk_to_its_end_and_a_mute_stops_it() {
        let (ev_tx, ev_rx) = std_mpsc::channel();
        let (tx, mut rx) = mpsc::channel(64);
        let ptt = AudioConfig { mode: InputMode::PushToTalk { vk: 0x56 }, ..AudioConfig::default() };
        let mut e = Engine::new(ptt, Id(1), Events(ev_tx), tx);
        SPEAK_ALLOWED.store(true, Relaxed);
        // A silent sound with the key up: the frames go out, but my voice stays home.
        let tone: Vec<f32> = (0..FRAME_SAMPLES).map(|i| 0.3 * (i as f32 * 0.13).sin()).collect();
        let tone: [f32; FRAME_SAMPLES] = tone.try_into().unwrap();
        e.sent.start(vec![0.0; FRAME_SAMPLES * CHANNELS].into(), 1.0);
        e.on_frame(&tone, Instant::now());
        let Ok(Captured::Frame(opus)) = rx.try_recv() else { panic!("the sound's frame goes out") };
        let (mut dec, mut pcm) = (OpusDecoder::new(SAMPLE_RATE as i32, CHANNELS).unwrap(), vec![0.0; MAX_DECODE * CHANNELS]);
        let n = dec.decode(&opus, MAX_DECODE, &mut pcm).unwrap();
        assert!(dsp::db(&pcm[..n * CHANNELS]) < -60.0, "no voice in it");
        let quiet = [0.0f32; FRAME_SAMPLES];
        let mut voiced = |e: &mut Engine, n| {
            let now = Instant::now();
            for _ in 0..n {
                e.on_frame(&quiet, now);
            }
            std::iter::from_fn(|| rx.try_recv().ok()).filter(|c| matches!(c, Captured::Frame(f) if *f != SILENCE_FRAME)).count()
        };
        assert_eq!(voiced(&mut e, 3), 0, "the key is up: nothing goes out");
        let three_frames: std::sync::Arc<[f32]> = vec![0.5; FRAME_SAMPLES * CHANNELS * 3].into();
        e.sent.start(three_frames.clone(), 1.0);
        assert_eq!(voiced(&mut e, 10), 3, "the sound goes out to its end, then the key rules again");
        e.sent.start(three_frames.clone(), 1.0);
        e.cfg.muted = true;
        assert_eq!(voiced(&mut e, 10), 0, "muted: nothing, and the sound is dropped");
        e.cfg.muted = false;
        assert_eq!(voiced(&mut e, 10), 0, "it does not come back after the mute");
        // Through the queue: no microphone open is said, a mute ignores it.
        ev_rx.try_iter().for_each(drop); // the speaking events so far
        e.on_packet(Packet::Mine(three_frames.clone(), 1.0), Instant::now());
        assert!(matches!(ev_rx.try_recv(), Ok(VoiceEvent::Error(_))) && !e.sent.playing());
        e.cfg.muted = true;
        e.on_packet(Packet::Mine(three_frames, 1.0), Instant::now());
        assert!(ev_rx.try_recv().is_err() && !e.sent.playing());
    }

    #[test]
    fn priority_key_needs_the_permission() {
        assert_eq!(watched(0x56, false), None, "no permission in this channel");
        assert_eq!(watched(0x56, true), Some(0x56));
        assert_eq!(watched(0, true), None, "no key set");
    }

    #[test]
    fn level_reports_coarse_steps_and_zero_while_muted() {
        let (ev_tx, ev_rx) = std_mpsc::channel();
        let mut e = Engine::new(AudioConfig::default(), Id(1), Events(ev_tx), mpsc::channel(1).0);
        let report = |e: &mut Engine, db| (0..LEVEL_FRAMES).for_each(|_| e.report_level(db));
        report(&mut e, -50.0); // 0.5
        report(&mut e, -48.0); // 0.52: below the step
        report(&mut e, -40.0); // 0.6
        e.cfg.muted = true;
        report(&mut e, -10.0);
        report(&mut e, -10.0);
        let levels: Vec<f32> = ev_rx.try_iter().filter_map(|ev| if let VoiceEvent::LocalLevel(l) = ev { Some(l) } else { None }).collect();
        assert_eq!(levels, [0.5, 0.6, 0.0]);
    }

    #[test]
    fn voice_activity_needs_its_permission_and_push_to_talk_does_not() {
        let (va, ptt) = (InputMode::VoiceActivity { threshold_db: -50.0 }, InputMode::PushToTalk { vk: 0x56 });
        assert!(gate_allowed(va, true, true) && !gate_allowed(va, true, false));
        assert!(!gate_allowed(va, false, true), "no Use Voice Activity: voice activity stays closed");
        assert!(gate_allowed(ptt, false, true), "push to talk still opens it");
    }
}
