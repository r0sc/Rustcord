//! Audio files in chat (mp3, flac, wav, Ogg Opus, Ogg Vorbis, m4a with AAC): one file plays at a time on a
//! worker thread that fetches the file (the image cache and host list, no token, at most
//! 32 MiB), decodes it a little ahead of the speaker, and obeys pause, seek and volume from the
//! UI. The format is read from the bytes, not the name. A file that cannot be decoded says so in
//! the card. Nothing here starts by itself: playing is one click on the card.

use crate::media::audio::AudioOut;
use crate::media::{mp4, net};
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use symphonia_core::codecs::CodecParameters;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::errors::Error as SymError;
use symphonia_core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia_core::io::MediaSourceStream;
use symphonia_core::packet::PacketRef;
use symphonia_core::units::Time;

/// Larger files are not played (a 20 minute 256 kbit/s mp3 is 38 MB, so most songs still do).
pub const MAX_BYTES: u64 = 32 << 20;
const NONE: u64 = u64::MAX;
/// Seconds of sound kept queued at the speaker.
const AHEAD_MS: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mp3,
    Flac,
    Wav,
    Opus,
    Vorbis,
    M4a,
}

/// The format of a file's first bytes; None for anything else (AAC in ADTS, ...).
pub fn sniff(b: &[u8]) -> Option<Format> {
    if b.starts_with(b"fLaC") {
        Some(Format::Flac)
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        Some(Format::Wav)
    } else if b.starts_with(b"OggS") {
        // The first packet names the codec: Opus has its own head, Vorbis starts with 0x01 "vorbis".
        let head = b.get(..64.min(b.len())).unwrap_or_default();
        if head.windows(8).any(|w| w == b"OpusHead") {
            Some(Format::Opus)
        } else {
            head.windows(7).any(|w| w == b"\x01vorbis").then_some(Format::Vorbis)
        }
    } else if b.len() > 12 && &b[4..8] == b"ftyp" {
        Some(Format::M4a)
    } else if b.starts_with(b"ID3") || (b.len() > 2 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0) {
        Some(Format::Mp3)
    } else {
        None
    }
}

/// Whether an attachment looks like one of the audio formats (by type or extension).
pub fn is_audio(content_type: Option<&str>, filename: &str) -> bool {
    let f = filename.to_ascii_lowercase();
    let by_name = [".mp3", ".flac", ".wav", ".ogg", ".opus", ".m4a"].iter().any(|e| f.ends_with(e));
    by_name || content_type.is_some_and(|c| ["audio/mpeg", "audio/mp3", "audio/flac", "audio/x-flac", "audio/wav", "audio/x-wav", "audio/wave", "audio/ogg", "audio/opus", "audio/mp4", "audio/x-m4a", "audio/m4a"].contains(&c))
}

/// A decoder: interleaved f32 chunks, seekable.
trait Source: Send {
    fn rate(&self) -> u32;
    fn total_ms(&self) -> Option<u64>;
    /// The next chunk into `out` (replacing it) and its channel count; None at the end.
    fn next(&mut self, out: &mut Vec<f32>) -> Result<Option<usize>, String>;
    fn seek(&mut self, ms: u64) -> Result<(), String>;
}

fn open(bytes: Vec<u8>) -> Result<Box<dyn Source>, String> {
    let format = sniff(&bytes).ok_or("Rustcord can't play this audio format.")?;
    Ok(match format {
        Format::Wav => Box::new(Wav::new(bytes)?),
        Format::Opus => Box::new(OpusFile::new(&bytes)?),
        Format::M4a => Box::new(M4a::new(bytes)?),
        Format::Mp3 | Format::Flac | Format::Vorbis => Box::new(Sym::new(bytes, format)?),
    })
}

// ----- WAV

struct Wav {
    bytes: Vec<u8>,
    start: usize,
    end: usize,
    at: usize,
    rate: u32,
    channels: usize,
    bits: usize,
    float: bool,
}

/// Little-endian reads that give None past the end (the sound file decoder, `sounds/file.rs`, uses them too).
pub(crate) fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Wav {
    fn new(bytes: Vec<u8>) -> Result<Wav, String> {
        let bad = || "This WAV file can't be read.".to_owned();
        let (mut at, mut fmt, mut data) = (12usize, None, None);
        while at + 8 <= bytes.len() {
            let size = le32(&bytes, at + 4).ok_or_else(bad)? as usize;
            // A data chunk may claim more than the file holds (a stream): play what is there.
            let end = (at + 8).saturating_add(size).min(bytes.len());
            match &bytes[at..at + 4] {
                b"fmt " => fmt = Some((at + 8, end)),
                b"data" => data = Some((at + 8, end)),
                _ => {}
            }
            at = end + (size & 1);
        }
        let ((f0, f1), (start, end)) = fmt.zip(data).ok_or_else(bad)?;
        let fmt = &bytes[f0..f1];
        let (channels, rate, bits) = (usize::from(le16(fmt, 2).ok_or_else(bad)?), le32(fmt, 4).ok_or_else(bad)?, usize::from(le16(fmt, 14).ok_or_else(bad)?));
        let tag = match le16(fmt, 0).ok_or_else(bad)? {
            0xFFFE => le16(fmt, 24).ok_or_else(bad)?,
            t => t,
        };
        let float = tag == 3;
        if !(float && bits == 32 || tag == 1 && matches!(bits, 8 | 16 | 24 | 32)) || channels == 0 || !(8_000..=192_000).contains(&rate) {
            return Err("Rustcord can't play this kind of WAV file.".into());
        }
        Ok(Wav { bytes, start, end, at: start, rate, channels, bits, float })
    }

    fn frame_bytes(&self) -> usize {
        self.bits / 8 * self.channels
    }
}

impl Source for Wav {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn total_ms(&self) -> Option<u64> {
        Some((self.end - self.start) as u64 / self.frame_bytes() as u64 * 1000 / u64::from(self.rate))
    }

    fn next(&mut self, out: &mut Vec<f32>) -> Result<Option<usize>, String> {
        let width = self.bits / 8;
        let frames = ((self.end - self.at) / self.frame_bytes()).min(4096);
        if frames == 0 {
            return Ok(None);
        }
        out.clear();
        for s in self.bytes[self.at..self.at + frames * self.frame_bytes()].chunks_exact(width) {
            out.push(match (self.float, self.bits) {
                (true, _) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                (_, 8) => (f32::from(s[0]) - 128.0) / 128.0,
                (_, 16) => f32::from(i16::from_le_bytes([s[0], s[1]])) / 32_768.0,
                (_, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                _ => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
            });
        }
        self.at += frames * self.frame_bytes();
        Ok(Some(self.channels))
    }

    fn seek(&mut self, ms: u64) -> Result<(), String> {
        let frame = (ms * u64::from(self.rate) / 1000) as usize;
        self.at = (self.start + frame.saturating_mul(self.frame_bytes())).min(self.end);
        Ok(())
    }
}

// ----- Ogg Opus

struct OpusFile {
    packets: Vec<Vec<u8>>,
    next: usize,
    pre_skip: usize,
    skip: usize,
    total: u64,
    dec: opus_rs::OpusDecoder,
}

impl OpusFile {
    fn new(bytes: &[u8]) -> Result<OpusFile, String> {
        let (packets, granule) = super::ogg_packets(bytes)?;
        let head = packets.first().filter(|p| p.starts_with(b"OpusHead") && p.len() >= 19).ok_or("Not an Opus file")?;
        let pre_skip = usize::from(le16(head, 10).unwrap_or(0));
        let dec = opus_rs::OpusDecoder::new(48_000, 2).map_err(|_| "Opus decoder")?;
        Ok(OpusFile { packets, next: 2, pre_skip, skip: pre_skip, total: granule.saturating_sub(pre_skip as u64) * 1000 / 48_000, dec })
    }
}

impl Source for OpusFile {
    fn rate(&self) -> u32 {
        48_000
    }

    fn total_ms(&self) -> Option<u64> {
        Some(self.total)
    }

    fn next(&mut self, out: &mut Vec<f32>) -> Result<Option<usize>, String> {
        loop {
            let Some(p) = self.packets.get(self.next) else { return Ok(None) };
            self.next += 1;
            out.clear();
            out.resize(5760 * 2, 0.0);
            // A damaged packet is a short gap, not the end.
            let Ok(n) = self.dec.decode(p, 5760, out) else { continue };
            let start = self.skip.min(n);
            self.skip -= start;
            out.truncate(2 * n);
            out.drain(..2 * start);
            if !out.is_empty() {
                return Ok(Some(2));
            }
        }
    }

    /// Voice messages and music alike use 20 ms packets: a packet is 20 ms.
    fn seek(&mut self, ms: u64) -> Result<(), String> {
        self.next = (2 + (ms / 20) as usize).min(self.packets.len());
        self.skip = if ms == 0 { self.pre_skip } else { 0 };
        self.dec = opus_rs::OpusDecoder::new(48_000, 2).map_err(|_| "Opus decoder".to_owned())?;
        Ok(())
    }
}

// ----- AAC in MP4 (m4a)

struct M4a {
    bytes: Vec<u8>,
    samples: Vec<mp4::S>,
    timescale: u64,
    at: usize,
    rate: u32,
    dec: symphonia_codec_aac::AacDecoder,
}

const AAC_RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

impl M4a {
    fn new(bytes: Vec<u8>) -> Result<M4a, String> {
        let unsupported = || "Rustcord can't play this audio format.".to_owned();
        let len = bytes.len() as u64;
        mp4::check_boxes(&mut Cursor::new(&bytes), len).map_err(|_| unsupported())?;
        let parsed = re_mp4::Mp4::read_bytes(&bytes).map_err(|_| unsupported())?;
        let mut found = None;
        for t in parsed.tracks().values() {
            if let (Some(re_mp4::TrackKind::Audio), re_mp4::StsdBoxContent::Mp4a(m)) = (t.kind, &t.trak(&parsed).mdia.minf.stbl.stsd.contents) {
                let d = m.esds.as_ref().map(|e| &e.es_desc.dec_config.dec_specific);
                if let Some(asc) = d.and_then(|d| mp4::lc_asc(d.profile, d.freq_index, d.chan_conf)) {
                    let samples: Vec<mp4::S> = t.samples.iter().map(|s| mp4::S { offset: s.offset, size: u32::try_from(s.size).unwrap_or(u32::MAX), sync: s.is_sync, cts: s.composition_timestamp, dur: s.duration }).collect();
                    found = Some((samples, t.timescale.max(1), asc));
                    break;
                }
            }
        }
        let (samples, timescale, asc) = found.ok_or_else(unsupported)?;
        let rate = AAC_RATES[usize::from((asc[0] & 7) << 1 | asc[1] >> 7).min(12)];
        let mut params = AudioCodecParameters::new();
        params.for_codec(symphonia_core::codecs::audio::well_known::CODEC_ID_AAC).with_extra_data(Box::new(asc));
        let dec = symphonia_codec_aac::AacDecoder::try_new(&params, &AudioDecoderOptions::default()).map_err(|_| unsupported())?;
        Ok(M4a { bytes, samples, timescale, at: 0, rate, dec })
    }
}

impl Source for M4a {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn total_ms(&self) -> Option<u64> {
        let end = self.samples.iter().map(|s| s.cts + s.dur as i64).max()?;
        Some(end.max(0) as u64 * 1000 / self.timescale)
    }

    fn next(&mut self, out: &mut Vec<f32>) -> Result<Option<usize>, String> {
        while let Some(s) = self.samples.get(self.at).copied() {
            self.at += 1;
            let data = usize::try_from(s.offset).ok().and_then(|o| self.bytes.get(o..o.checked_add(s.size as usize)?)).ok_or("This file is cut short.")?;
            // A broken packet is a short gap.
            if let Ok(buf) = self.dec.decode_ref(&PacketRef::new(0, s.cts.into(), s.dur.into(), data)) {
                let ch = buf.spec().channels().count();
                buf.copy_to_vec_interleaved(out);
                return Ok(Some(ch));
            }
        }
        Ok(None)
    }

    fn seek(&mut self, ms: u64) -> Result<(), String> {
        self.at = mp4::audio_index_for(&self.samples, (ms * self.timescale / 1000) as i64);
        self.dec.reset();
        Ok(())
    }
}

// ----- MP3 and FLAC through symphonia

struct Sym {
    reader: Box<dyn FormatReader>,
    dec: Box<dyn AudioDecoder>,
    track: u32,
    rate: u32,
    total: Option<u64>,
}

impl Sym {
    fn new(bytes: Vec<u8>, format: Format) -> Result<Sym, String> {
        let unsupported = |_: SymError| "Rustcord can't play this audio file.".to_owned();
        let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let reader: Box<dyn FormatReader> = match format {
            Format::Flac => Box::new(symphonia_bundle_flac::FlacReader::try_new(mss, FormatOptions::default()).map_err(unsupported)?),
            Format::Vorbis => Box::new(symphonia_format_ogg::OggReader::try_new(mss, FormatOptions::default()).map_err(unsupported)?),
            _ => Box::new(symphonia_bundle_mp3::MpaReader::try_new(mss, FormatOptions::default()).map_err(unsupported)?),
        };
        let track = reader.tracks().first().ok_or("This file has no sound.")?;
        let Some(CodecParameters::Audio(params)) = track.codec_params.clone() else { return Err("This file has no sound.".into()) };
        let rate = params.sample_rate.unwrap_or(44_100);
        let total = track.num_frames.map(|n| n * 1000 / u64::from(rate.max(1)));
        let id = track.id;
        let dec: Box<dyn AudioDecoder> = match format {
            Format::Flac => Box::new(symphonia_bundle_flac::FlacDecoder::try_new(&params, &AudioDecoderOptions::default()).map_err(unsupported)?),
            Format::Vorbis => Box::new(symphonia_codec_vorbis::VorbisDecoder::try_new(&params, &AudioDecoderOptions::default()).map_err(unsupported)?),
            _ => Box::new(symphonia_bundle_mp3::MpaDecoder::try_new(&params, &AudioDecoderOptions::default()).map_err(unsupported)?),
        };
        Ok(Sym { reader, dec, track: id, rate, total })
    }
}

impl Source for Sym {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn total_ms(&self) -> Option<u64> {
        self.total
    }

    fn next(&mut self, out: &mut Vec<f32>) -> Result<Option<usize>, String> {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(None),
                // The end of a file without a clean last packet.
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(format!("This file can't be read: {e}")),
            };
            if packet.track_id != self.track {
                continue;
            }
            match self.dec.decode(&packet) {
                Ok(buf) => {
                    let ch = buf.spec().channels().count();
                    self.rate = buf.spec().rate();
                    buf.copy_to_vec_interleaved(out);
                    return Ok(Some(ch));
                }
                // A damaged frame is a short gap.
                Err(SymError::DecodeError(_)) => {}
                Err(e) => return Err(format!("This file can't be played: {e}")),
            }
        }
    }

    fn seek(&mut self, ms: u64) -> Result<(), String> {
        let time = Time::try_from_secs_f64(ms as f64 / 1000.0).ok_or("Can't seek there.")?;
        let track_id = Some(self.track);
        let to = |time| SeekTo::Time { time, track_id };
        // A rough jump first; a file without an index (a bare mp3, or the reader at its end) is
        // searched from the start instead.
        self.reader.seek(SeekMode::Coarse, to(time)).or_else(|_| self.reader.seek(SeekMode::Accurate, to(time))).map_err(|_| "This file can't be searched.".to_owned())?;
        self.dec.reset();
        Ok(())
    }
}

// ----- the one playing file

/// What the card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    Playing,
    Paused,
    Ended,
}

/// Shared with the UI.
struct Ctl {
    id: u64,
    stop: AtomicBool,
    paused: AtomicBool,
    /// Milliseconds to jump to, `NONE` when none is asked.
    seek: AtomicU64,
    /// f32 bits, 0.0 to 1.0.
    volume: AtomicU32,
    pos_ms: AtomicU64,
    total_ms: AtomicU64,
    phase: AtomicU8,
    error: Mutex<Option<String>>,
    /// When its card was last drawn (`now_ms`): a card that is gone (other channel) ends the sound.
    seen: AtomicU64,
}

const UNSEEN_MS: u64 = 1500;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The card of `id` was drawn just now.
pub fn seen(id: u64) {
    if let Some(c) = current(id) {
        c.seen.store(now_ms(), Relaxed);
    }
}

static NOW: Mutex<Option<Arc<Ctl>>> = Mutex::new(None);

/// A snapshot for the card of attachment `id`: None when it is not the one loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub phase: Phase,
    pub pos_ms: u64,
    pub total_ms: u64,
    pub error: Option<String>,
}

fn current(id: u64) -> Option<Arc<Ctl>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|c| c.id == id)
}

pub fn status(id: u64) -> Option<Status> {
    let c = current(id)?;
    let phase = match c.phase.load(Relaxed) {
        0 => Phase::Loading,
        1 => Phase::Playing,
        2 => Phase::Paused,
        _ => Phase::Ended,
    };
    let error = c.error.lock().ok().and_then(|e| e.clone());
    Some(Status { phase, pos_ms: c.pos_ms.load(Relaxed), total_ms: c.total_ms.load(Relaxed), error })
}

/// Stops the file that plays, if any (another sound starts, or the app closes).
pub fn stop() {
    if let Some(c) = NOW.lock().unwrap_or_else(|e| e.into_inner()).take() {
        c.stop.store(true, Relaxed);
    }
}

/// The play button: starts `id` (stopping any other sound), or pauses / resumes it, or plays it
/// again from the start once it ended or failed.
pub fn toggle(id: u64, url: &str, output: Option<&str>, volume: f32) {
    if let Some(c) = current(id) {
        let phase = status(id).map(|s| s.phase);
        match phase {
            Some(Phase::Playing | Phase::Loading) => return c.paused.store(true, Relaxed),
            Some(Phase::Paused) => return c.paused.store(false, Relaxed),
            _ => {}
        }
    }
    super::stop();
    stop();
    let c = Arc::new(Ctl {
        id,
        stop: AtomicBool::new(false),
        paused: AtomicBool::new(false),
        seek: AtomicU64::new(NONE),
        volume: AtomicU32::new(volume.to_bits()),
        pos_ms: AtomicU64::new(0),
        total_ms: AtomicU64::new(0),
        phase: AtomicU8::new(0),
        error: Mutex::new(None),
        seen: AtomicU64::new(now_ms()),
    });
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(c.clone());
    let (url, output) = (url.to_owned(), output.map(str::to_owned));
    let spawned = std::thread::Builder::new().name("rustcord-audio-file".into()).spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&c, &url, output.as_deref())));
        let err = match result {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(_) => Some("This file can't be played.".to_owned()),
        };
        if let Some(e) = err {
            *c.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            c.phase.store(3, Relaxed);
        }
    });
    if spawned.is_err() {
        stop();
    }
}

/// Jumps the loaded file `id` to `ms`.
pub fn seek(id: u64, ms: u64) {
    if let Some(c) = current(id) {
        c.seek.store(ms, Relaxed);
        c.pos_ms.store(ms, Relaxed);
    }
}

/// The volume of whatever plays, 0.0 to 1.0.
pub fn set_volume(v: f32) {
    if let Some(c) = NOW.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        c.volume.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
    }
}

fn read_all(url: &str) -> Result<Vec<u8>, String> {
    let (mut r, total) = net::open(url).map_err(|_| "The file didn't load. Check your connection.".to_owned())?;
    if total > MAX_BYTES {
        return Err("This file is too large to play here.".into());
    }
    let mut bytes = Vec::with_capacity(total as usize);
    r.read_to_end(&mut bytes).map_err(|_| "The file didn't load. Check your connection.".to_owned())?;
    Ok(bytes)
}

fn run(c: &Ctl, url: &str, output: Option<&str>) -> Result<(), String> {
    let bytes = read_all(url)?;
    if c.stop.load(Relaxed) {
        return Ok(());
    }
    let mut src = open(bytes)?;
    c.total_ms.store(src.total_ms().unwrap_or(0), Relaxed);
    let mut out = AudioOut::open(output, src.rate())?;
    let (mut base, mut pcm, mut ended, mut running) = (0u64, Vec::new(), false, true);
    let target = out.rate() as usize * AHEAD_MS / 1000;
    loop {
        if c.stop.load(Relaxed) {
            return Ok(());
        }
        let jump = c.seek.swap(NONE, Relaxed);
        if jump != NONE {
            src.seek(jump)?;
            out.clear();
            (base, ended) = (jump, false);
        }
        out.set_volume(f32::from_bits(c.volume.load(Relaxed)));
        let played = base + out.played_frames() * 1000 / u64::from(out.rate().max(1));
        let total = c.total_ms.load(Relaxed);
        c.pos_ms.store(if total > 0 { played.min(total) } else { played }, Relaxed);
        if c.paused.load(Relaxed) {
            if running {
                out.run(false);
                running = false;
            }
            c.phase.store(2, Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(40));
            continue;
        }
        if now_ms().saturating_sub(c.seen.load(Relaxed)) > UNSEEN_MS {
            return Ok(());
        }
        if !running {
            out.run(true);
            running = true;
        }
        c.phase.store(1, Relaxed);
        if ended {
            if out.queued_frames() == 0 {
                c.pos_ms.store(if total > 0 { total } else { played }, Relaxed);
                c.phase.store(3, Relaxed);
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        } else if out.queued_frames() > target {
            std::thread::sleep(std::time::Duration::from_millis(20));
        } else {
            match src.next(&mut pcm)? {
                Some(ch) => out.push(&pcm, ch),
                None => ended = true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that use the one playing file (`NOW`) take turns; in parallel they stop each other's.
    static ONE_PLAYER: Mutex<()> = Mutex::new(());

    #[test]
    fn a_voice_message_or_video_stop_ends_the_file() {
        let _turn = ONE_PLAYER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let c = Arc::new(Ctl { id: 7, stop: AtomicBool::new(false), paused: AtomicBool::new(false), seek: AtomicU64::new(NONE), volume: AtomicU32::new(0), pos_ms: AtomicU64::new(0), total_ms: AtomicU64::new(0), phase: AtomicU8::new(1), error: Mutex::new(None), seen: AtomicU64::new(now_ms()) });
        *NOW.lock().unwrap() = Some(c.clone());
        seen(7);
        super::super::stop();
        assert!(c.stop.load(Relaxed) && status(7).is_none());
    }

    /// A RIFF/WAVE of 16-bit mono PCM.
    fn wave(rate: u32, samples: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut b = b"RIFF".to_vec();
        b.extend((36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1, 0, 1, 0]);
        b.extend(rate.to_le_bytes());
        b.extend((rate * 2).to_le_bytes());
        b.extend([2, 0, 16, 0]);
        b.extend(b"data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b
    }

    /// Everything a source plays, as (frames, first sample).
    fn drain(s: &mut dyn Source) -> (usize, f32) {
        let (mut frames, mut first, mut buf) = (0, None, Vec::new());
        while let Some(ch) = s.next(&mut buf).unwrap() {
            first.get_or_insert(buf[0]);
            frames += buf.len() / ch;
        }
        (frames, first.unwrap_or(0.0))
    }

    #[test]
    fn formats_are_read_from_the_bytes() {
        assert_eq!(sniff(b"fLaC\0\0\0\"rest of it"), Some(Format::Flac));
        assert_eq!(sniff(b"ID3\x04\0\0\0\0\0\0rest of it"), Some(Format::Mp3));
        assert_eq!(sniff(&[0xFF, 0xFB, 0x90, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some(Format::Mp3));
        assert_eq!(sniff(&wave(8000, &[0; 4])), Some(Format::Wav));
        assert_eq!(sniff(b"OggS\0\x02\0\0\0\0\0\0\0\0\x01vorbis\0\0\0\0"), Some(Format::Vorbis));
        assert_eq!(sniff(b"OggS\0\x02\0\0\0\0\0\0\0\0OpusHead\x01\x02"), Some(Format::Opus));
        assert_eq!(sniff(b"OggS\0\x02\0\0\0\0\0\0\0\0Speex   "), None);
        assert_eq!(sniff(b"\0\0\0\x20ftypM4A rest of the box"), Some(Format::M4a));
        let mut opus = b"OggS".to_vec();
        opus.extend([0; 22]);
        opus.extend(b"\x01\x13OpusHead");
        assert_eq!(sniff(&opus), Some(Format::Opus));
        assert_eq!(sniff(b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x1e\x01vorbis"), Some(Format::Vorbis));
        assert_eq!(sniff(b"just some text, not sound"), None);
        assert!(is_audio(None, "Song.MP3") && is_audio(Some("audio/mpeg"), "x") && !is_audio(Some("video/mp4"), "clip.mp4"));
    }

    #[test]
    fn a_wav_plays_through_and_seeks() {
        let samples: Vec<i16> = (0..8000).map(|i| (i % 100) as i16 * 100).collect();
        let mut w = open(wave(8000, &samples)).unwrap();
        assert_eq!((w.rate(), w.total_ms()), (8000, Some(1000)));
        assert_eq!(drain(&mut *w).0, 8000);
        w.seek(500).unwrap();
        let (frames, first) = drain(&mut *w);
        assert_eq!(frames, 4000);
        assert!((first - f32::from(samples[4000]) / 32768.0).abs() < 1e-6, "the sample at half time");
        w.seek(5_000_000).unwrap();
        assert_eq!(drain(&mut *w).0, 0, "past the end plays nothing");
    }

    #[test]
    fn a_broken_wav_is_refused_in_words() {
        assert!(open(b"RIFF\x04\0\0\0WAVE and then nothing".to_vec()).err().is_some_and(|e| e.contains("WAV")));
        assert!(open(b"nothing like sound".to_vec()).err().is_some_and(|e| e.contains("can't play")));
    }

    /// MPEG-1 layer III, 128 kbit/s, 44.1 kHz frames of silence (417 bytes each).
    fn silent_mp3(frames: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for _ in 0..frames {
            b.extend([0xFF, 0xFB, 0x90, 0x00]);
            b.extend(vec![0u8; 413]);
        }
        b
    }

    #[test]
    fn an_mp3_decodes_silence_frame_by_frame() {
        let mut s = open(silent_mp3(12)).unwrap();
        assert_eq!(s.rate(), 44_100);
        let (frames, _) = drain(&mut *s);
        assert!(frames >= 1152 * 10, "{frames} frames out of 12 x 1152");
        s.seek(0).unwrap();
        assert!(drain(&mut *s).0 >= 1152 * 10, "plays again after a seek to the start");
    }

    fn crc8(data: &[u8]) -> u8 {
        data.iter().fold(0u8, |mut c, b| {
            c ^= b;
            for _ in 0..8 {
                c = if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 };
            }
            c
        })
    }

    fn crc16(data: &[u8]) -> u16 {
        data.iter().fold(0u16, |mut c, b| {
            c ^= u16::from(*b) << 8;
            for _ in 0..8 {
                c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 };
            }
            c
        })
    }

    /// A mono 16-bit 44.1 kHz FLAC of `blocks` frames of 4096 verbatim samples (a ramp).
    fn flac(blocks: usize) -> Vec<u8> {
        let mut b = b"fLaC".to_vec();
        b.extend([0x80, 0, 0, 34]);
        b.extend(4096u16.to_be_bytes());
        b.extend(4096u16.to_be_bytes());
        b.extend([0; 6]);
        // 44100 Hz (20 bits), 1 channel (3), 16 bits per sample (5), total samples (36).
        let total = (blocks * 4096) as u64;
        let packed = (44_100u64 << 44) | (15u64 << 36) | total;
        b.extend(packed.to_be_bytes());
        b.extend([0; 16]);
        for n in 0..blocks {
            let mut f = vec![0xFF, 0xF8, 0xC9, 0x08, n as u8];
            f.push(crc8(&f));
            f.push(0x02);
            for i in 0..4096usize {
                f.extend((((n * 4096 + i) % 2000) as i16 - 1000).to_be_bytes());
            }
            f.extend(crc16(&f).to_be_bytes());
            b.extend(f);
        }
        b
    }

    #[test]
    fn a_flac_decodes_and_seeks() {
        let mut s = open(flac(4)).unwrap();
        assert_eq!(s.rate(), 44_100);
        assert_eq!(s.total_ms(), Some(4 * 4096 * 1000 / 44_100));
        let (frames, first) = drain(&mut *s);
        assert_eq!(frames, 4 * 4096);
        assert!((first + 1000.0 / 32768.0).abs() < 1e-6, "{first}");
        s.seek(150).unwrap();
        let (rest, _) = drain(&mut *s);
        assert!((4096..4 * 4096).contains(&rest), "a seek to 150 ms skips whole frames: {rest}");
    }

    #[test]
    fn the_aac_track_of_the_video_fixture_plays_as_an_m4a() {
        let bytes = include_bytes!("../../../tests/fixtures/media/demo.mp4").to_vec();
        let mut s = open(bytes).unwrap();
        let total = s.total_ms().unwrap();
        assert!((2900..=3100).contains(&total), "{total} ms");
        let (frames, _) = drain(&mut *s);
        let secs = frames as f64 / f64::from(s.rate());
        assert!((secs - 3.0).abs() < 0.1, "{secs} s");
        s.seek(1500).unwrap();
        let rest = drain(&mut *s).0 as f64 / f64::from(s.rate());
        assert!((1.4..1.7).contains(&rest), "{rest} s left after half");
    }

    #[test]
    fn toggling_without_a_runtime_fails_in_words_and_stops_cleanly() {
        let _turn = ONE_PLAYER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        toggle(77, "https://cdn.discordapp.com/attachments/1/1/x.mp3", None, 1.0);
        // The worker cannot read the file in a test (no runtime): it ends with the error shown.
        for _ in 0..100 {
            if status(77).is_some_and(|s| s.error.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let s = status(77).unwrap();
        assert!(s.error.is_some() && s.phase == Phase::Ended, "{s:?}");
        assert_eq!(status(78), None, "another file has no status");
        stop();
        assert_eq!(status(77), None);
    }
}
