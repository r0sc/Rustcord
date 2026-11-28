//! The user's own sound files (Settings > Notifications > Custom sounds): WAV (PCM 8 / 16 / 24 /
//! 32 bit or 32 bit float, also in the extensible form), Ogg Opus, Ogg Vorbis and MP3, decoded here with what is
//! already in the tree. The format is read from the content, not the extension. A file over 5 MB
//! is refused, and only its first 10 s play (the last 10 ms fade out). Read and decoded locally.
//! The soundboard (`voice::soundboard`) decodes the sounds it fetches with `decode`.

use crate::plugins::voice_messages::files::{le16, le32};
use std::path::Path;

pub(crate) struct Pcm {
    pub rate: u32,
    /// 1 or 2; `samples` are interleaved.
    pub channels: usize,
    pub samples: Vec<f32>,
}

pub(crate) const MAX_BYTES: u64 = 5 * 1024 * 1024;
const MAX_SECS: usize = 10;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    TooBig,
    Unreadable,
}

pub(crate) fn load(path: &Path) -> Result<Pcm, Fail> {
    if std::fs::metadata(path).map_err(|_| Fail::Unreadable)?.len() > MAX_BYTES {
        return Err(Fail::TooBig);
    }
    decode(&std::fs::read(path).map_err(|_| Fail::Unreadable)?)
}

/// The sound in `bytes` (the format read from them), cut to 10 s.
pub(crate) fn decode(bytes: &[u8]) -> Result<Pcm, Fail> {
    let pcm = if bytes.starts_with(b"OggS") {
        // The first packet names the codec: Opus has its own head, Vorbis starts with 0x01 "vorbis".
        if bytes.windows(8).take(64).any(|w| w == b"OpusHead") { opus(bytes) } else { vorbis(bytes) }
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        wav(bytes)
    } else if bytes.starts_with(b"ID3") || bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0 {
        mp3(bytes)
    } else {
        None
    };
    let mut pcm = pcm.ok_or(Fail::Unreadable)?;
    cut(&mut pcm);
    Ok(pcm)
}

/// RIFF chunks: `fmt ` (format 1 PCM, 3 float, 0xFFFE extensible with one of those) and `data`.
/// A chunk running past the end of the file is a broken file. The first two channels are kept.
fn wav(b: &[u8]) -> Option<Pcm> {
    let (mut at, mut fmt, mut data) = (12, None, None);
    while at + 8 <= b.len() {
        let size = le32(b, at + 4)? as usize;
        let body = b.get(at + 8..at + 8 + size)?;
        match &b[at..at + 4] {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    let (fmt, data) = (fmt?, data?);
    let (channels, rate, bits) = (usize::from(le16(fmt, 2)?), le32(fmt, 4)?, usize::from(le16(fmt, 14)?));
    let tag = match le16(fmt, 0)? {
        0xFFFE => le16(fmt, 24)?,
        t => t,
    };
    let float = tag == 3;
    if !(float && bits == 32 || tag == 1 && matches!(bits, 8 | 16 | 24 | 32)) || channels == 0 || !(8_000..=192_000).contains(&rate) {
        return None;
    }
    let width = bits / 8;
    let used = channels.min(2);
    let sample = |s: &[u8]| match (float, bits) {
        (true, _) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        (_, 8) => (f32::from(s[0]) - 128.0) / 128.0,
        (_, 16) => f32::from(i16::from_le_bytes([s[0], s[1]])) / 32_768.0,
        (_, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
        _ => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
    };
    // One frame more than the cap, so `cut` knows to fade.
    let frames = rate as usize * MAX_SECS + 1;
    let samples: Vec<f32> = data.chunks_exact(width * channels).take(frames).flat_map(|f| f.chunks_exact(width).take(used).map(sample)).collect();
    (!samples.is_empty()).then_some(Pcm { rate, channels: used, samples })
}

/// The Opus packets of the Ogg stream (as the voice message player reads them), 48 kHz stereo,
/// minus the pre-skip.
fn opus(b: &[u8]) -> Option<Pcm> {
    let (packets, _) = crate::plugins::voice_messages::ogg_packets(b).ok()?;
    let head = packets.first().filter(|p| p.starts_with(b"OpusHead") && p.len() >= 19)?;
    let mut skip = usize::from(le16(head, 10)?);
    let mut dec = opus_rs::OpusDecoder::new(48_000, 2).ok()?;
    let (mut samples, mut buf) = (Vec::new(), vec![0f32; 5760 * 2]);
    for p in packets.iter().skip(2) {
        let n = dec.decode(p, 5760, &mut buf).ok()?;
        let start = skip.min(n);
        skip -= start;
        samples.extend_from_slice(&buf[2 * start..2 * n]);
        if samples.len() > 2 * 48_000 * MAX_SECS {
            break;
        }
    }
    (!samples.is_empty()).then_some(Pcm { rate: 48_000, channels: 2, samples })
}

/// MP3 frames through symphonia (the first two channels), up to one frame more than the cap.
fn mp3(b: &[u8]) -> Option<Pcm> {
    use symphonia_core::codecs::audio::AudioDecoderOptions;
    use symphonia_core::formats::FormatOptions;
    let mss = symphonia_core::io::MediaSourceStream::new(Box::new(std::io::Cursor::new(b.to_vec())), Default::default());
    let reader = symphonia_bundle_mp3::MpaReader::try_new(mss, FormatOptions::default()).ok()?;
    let params = audio_params(&reader)?;
    let dec = symphonia_bundle_mp3::MpaDecoder::try_new(&params.0, &AudioDecoderOptions::default()).ok()?;
    packets(reader, dec, params.1)
}

/// Ogg Vorbis through symphonia, the same way.
fn vorbis(b: &[u8]) -> Option<Pcm> {
    use symphonia_core::codecs::audio::AudioDecoderOptions;
    use symphonia_core::formats::FormatOptions;
    let mss = symphonia_core::io::MediaSourceStream::new(Box::new(std::io::Cursor::new(b.to_vec())), Default::default());
    let reader = symphonia_format_ogg::OggReader::try_new(mss, FormatOptions::default()).ok()?;
    let params = audio_params(&reader)?;
    let dec = symphonia_codec_vorbis::VorbisDecoder::try_new(&params.0, &AudioDecoderOptions::default()).ok()?;
    packets(reader, dec, params.1)
}

/// The first track's audio parameters and id.
fn audio_params(reader: &dyn symphonia_core::formats::FormatReader) -> Option<(symphonia_core::codecs::audio::AudioCodecParameters, u32)> {
    use symphonia_core::codecs::CodecParameters;
    let track = reader.tracks().first()?;
    let CodecParameters::Audio(params) = track.codec_params.clone()? else { return None };
    Some((params, track.id))
}

/// Decodes the packets of track `id` into interleaved samples, at most one packet past the cap.
fn packets(mut reader: impl symphonia_core::formats::FormatReader, mut dec: impl symphonia_core::codecs::audio::AudioDecoder, id: u32) -> Option<Pcm> {
    let (mut rate, mut channels, mut samples, mut chunk) = (0, 0, Vec::new(), Vec::<f32>::new());
    // An end without a clean last packet or a damaged frame ends the sound there.
    while let Ok(Some(packet)) = reader.next_packet() {
        if packet.track_id != id {
            continue;
        }
        let Ok(buf) = dec.decode(&packet) else { continue };
        let ch = buf.spec().channels().count();
        if channels == 0 {
            (rate, channels) = (buf.spec().rate(), ch.min(2));
        }
        if ch == 0 || ch > 2 || buf.spec().rate() != rate {
            break; // the stream changed format mid-way: the rest is not played
        }
        buf.copy_to_vec_interleaved(&mut chunk);
        samples.extend_from_slice(&chunk);
        if samples.len() > channels * rate as usize * MAX_SECS {
            break;
        }
    }
    ((8_000..=192_000).contains(&rate) && !samples.is_empty()).then_some(Pcm { rate, channels, samples })
}

/// At most 10 s; a cut sound fades over its last 10 ms.
fn cut(p: &mut Pcm) {
    let frames = p.rate as usize * MAX_SECS;
    if p.samples.len() <= frames * p.channels {
        return;
    }
    p.samples.truncate(frames * p.channels);
    let fade = p.rate as usize / 100;
    for (i, frame) in p.samples.chunks_exact_mut(p.channels).skip(frames - fade).enumerate() {
        let gain = (fade - 1 - i) as f32 / fade as f32;
        frame.iter_mut().for_each(|s| *s *= gain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A RIFF/WAVE file: `fmt ` with `tag`, `channels`, `rate`, `bits`, then `data`.
    fn wave(tag: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend(tag.to_le_bytes());
        fmt.extend(channels.to_le_bytes());
        fmt.extend(rate.to_le_bytes());
        fmt.extend((rate * u32::from(channels) * u32::from(bits / 8)).to_le_bytes());
        fmt.extend((channels * bits / 8).to_le_bytes());
        fmt.extend(bits.to_le_bytes());
        let mut b = b"RIFF".to_vec();
        b.extend((4 + 8 + fmt.len() + 8 + data.len()).to_le_bytes()[..4].to_vec());
        b.extend(b"WAVEfmt ");
        b.extend((fmt.len() as u32).to_le_bytes());
        b.extend(fmt);
        b.extend(b"data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b
    }

    #[test]
    fn wav_pcm16_mono_and_float_stereo_decode() {
        let pcm = wav(&wave(1, 1, 44_100, 16, &[0x00, 0x40, 0x00, 0xC0])).unwrap();
        assert_eq!((pcm.rate, pcm.channels), (44_100, 1));
        assert_eq!(pcm.samples, vec![0.5, -0.5]);
        let floats: Vec<u8> = [0.25f32, -0.25, 1.0, 0.0].iter().flat_map(|f| f.to_le_bytes()).collect();
        let pcm = wav(&wave(3, 2, 48_000, 32, &floats)).unwrap();
        assert_eq!((pcm.rate, pcm.channels, pcm.samples.len()), (48_000, 2, 4));
        assert_eq!(&pcm.samples[..2], &[0.25, -0.25]);
        // 24 bit, and more than two channels keep the first two.
        let pcm = wav(&wave(1, 3, 8_000, 24, &[0, 0, 0x40, 1, 2, 3, 4, 5, 6])).unwrap();
        assert_eq!((pcm.channels, pcm.samples.len(), pcm.samples[0]), (2, 2, 0.5));
        assert!(pcm.samples[1] > 0.0);
    }

    #[test]
    fn wav_rejects_other_formats_and_truncated_chunks() {
        assert!(wav(&wave(7, 1, 8_000, 8, &[1, 2, 3])).is_none(), "mu-law");
        assert!(wav(&wave(1, 1, 1_000, 16, &[0, 0])).is_none(), "rate out of range");
        let mut b = wave(1, 1, 44_100, 16, &[0, 1, 2, 3]);
        let n = b.len();
        b[n - 8] = 200; // the data chunk claims more than the file holds
        assert!(wav(&b).is_none());
        assert_eq!(load(Path::new("no such file.wav")).err(), Some(Fail::Unreadable));
    }

    /// Ogg pages of one packet each (packets under 255 bytes), serial 1.
    fn ogg(packets: &[Vec<u8>], last_granule: u64) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            assert!(p.len() < 255);
            out.extend(b"OggS");
            out.extend([0, if i == 0 { 2 } else { 0 }]);
            out.extend((if i + 1 == packets.len() { last_granule } else { 0 }).to_le_bytes());
            out.extend(1u32.to_le_bytes());
            out.extend((i as u32).to_le_bytes());
            out.extend([0u8; 4]);
            out.extend([1, p.len() as u8]);
            out.extend(p);
        }
        out
    }

    #[test]
    fn ogg_opus_decodes() {
        let mut head = b"OpusHead".to_vec();
        head.extend([1, 2]);
        head.extend(312u16.to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend([0, 0, 0]);
        let mut enc = opus_rs::OpusEncoder::new(48_000, 2, opus_rs::Application::Audio).unwrap();
        let mut packets = vec![head, b"OpusTagsxxxx".to_vec()];
        for f in 0..25 {
            let pcm: Vec<f32> = (0..960).flat_map(|i| [(((f * 960 + i) as f32) * 0.05).sin() * 0.5; 2]).collect();
            let mut out = [0u8; 250];
            let n = enc.encode(&pcm, 960, &mut out).unwrap();
            packets.push(out[..n].to_vec());
        }
        let pcm = opus(&ogg(&packets, 25 * 960)).expect("decodes");
        let frames = pcm.samples.len() / 2;
        assert_eq!((pcm.rate, pcm.channels), (48_000, 2));
        assert!((24_000 - 312 - 960..=24_000).contains(&frames), "{frames}");
        assert!(pcm.samples.iter().any(|s| s.abs() > 0.1), "not silence");
        assert!(opus(b"OggS but nothing else follows here, just padding bytes").is_none());
    }

    /// MPEG-1 layer III, 128 kbit/s, 44.1 kHz frames of silence (417 bytes each).
    fn silent_mp3(frames: usize) -> Vec<u8> {
        (0..frames).flat_map(|_| [0xFF, 0xFB, 0x90, 0x00].into_iter().chain(std::iter::repeat_n(0, 413))).collect()
    }

    #[test]
    fn mp3_decodes_and_the_format_is_read_from_the_bytes() {
        let pcm = decode(&silent_mp3(12)).expect("mp3");
        assert_eq!(pcm.rate, 44_100);
        assert!(pcm.channels >= 1 && pcm.samples.len() >= 1152 * 10 * pcm.channels);
        let wav = wave(1, 1, 8_000, 16, &[0, 0, 0, 0]);
        assert_eq!(decode(&wav).unwrap().channels, 1);
        assert_eq!(decode(b"some text that is no sound at all").err(), Some(Fail::Unreadable));
        assert_eq!(decode(&[0xFF, 0xFB, 0x90, 0, 1, 2, 3, 4]).err(), Some(Fail::Unreadable), "a header with no frame");
    }

    /// No Vorbis file is checked in (an encoder is not part of the tree): `RUSTCORD_TEST_VORBIS=<a
    /// small .ogg>` runs the decode on one; it is the only way this test checks anything.
    #[test]
    fn ogg_vorbis_decodes_and_is_told_from_opus() {
        let Some(bytes) = std::env::var_os("RUSTCORD_TEST_VORBIS").and_then(|p| std::fs::read(p).ok()) else { return };
        assert!(bytes.windows(7).any(|w| w == b"vorbis"));
        let pcm = decode(&bytes).expect("vorbis");
        assert!(pcm.channels >= 1 && !pcm.samples.is_empty() && (8_000..=192_000).contains(&pcm.rate));
        assert!(pcm.samples.iter().any(|s| s.abs() > 0.001), "not silence");
        // Cut anywhere in the headers or the audio: no panic, no sound.
        for n in [5, 40, 200] {
            assert!(decode(&bytes[..n.min(bytes.len())]).is_err());
        }
    }

    #[test]
    fn long_sounds_stop_at_10_s_with_a_fade() {
        let mut pcm = Pcm { rate: 8_000, channels: 1, samples: vec![1.0; 8_000 * 12] };
        cut(&mut pcm);
        assert_eq!(pcm.samples.len(), 80_000);
        assert_eq!(pcm.samples[0], 1.0);
        assert!(pcm.samples[79_999].abs() < 0.02 && pcm.samples[79_919] > 0.5);
        let mut short = Pcm { rate: 8_000, channels: 1, samples: vec![1.0; 800] };
        cut(&mut short);
        assert_eq!(short.samples.last(), Some(&1.0), "short sounds are untouched");
    }

    #[test]
    fn files_over_5_mb_are_refused() {
        let path = std::env::temp_dir().join(format!("rustcord-big-sound-{}.wav", std::process::id()));
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(MAX_BYTES + 1).unwrap();
        drop(f);
        let got = load(&path).err();
        let _ = std::fs::remove_file(&path);
        assert_eq!(got, Some(Fail::TooBig));
    }
}
