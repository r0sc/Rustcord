//! H.264 on Windows through Media Foundation transforms: the hardware ones first
//! (`MFT_ENUM_FLAG_HARDWARE`: NVENC, Quick Sync, AMF and the GPU decoders), run by `codec::Encoder`
//! and `codec::Decoder` when Voice & Video > Hardware acceleration is on. Anything that goes
//! wrong (no transform, a refused type, an error mid-call, a transform that stops answering)
//! is an `Err` and the caller carries on with openh264: a call never loses its video to this.
//!
//! Hardware MFTs are asynchronous (events say when they want input and have output), the
//! software ones synchronous; `Mft` hides the difference. Pictures go in and out as system
//! memory NV12 (no Direct3D buffers), low-latency, Constrained-Baseline-compatible (no B-frames).

mod dxva;

use super::I420;
use openh264::formats::YUVSource;
use crate::voice::video::{EncodedFrame, SendLimits};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode, ICodecAPI, IMFActivate, IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFTransform,
    MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, MEError, METransformHaveOutput, METransformNeedInput, MF_E_NO_EVENTS_AVAILABLE, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_EVENT_FLAG_NO_WAIT, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK,
    MF_VERSION, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup, MFT_CATEGORY_VIDEO_DECODER,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_FRIENDLY_NAME_Attribute,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_END_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO,
    MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoInterlace_Progressive, eAVEncCommonRateControlMode_CBR, eAVEncH264VProfile_Base,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface};

/// How long an async transform may stay silent before it counts as broken.
const STALL: Duration = Duration::from_millis(1500);
/// How long an encode waits for its picture to come out (a low-latency encoder needs a few
/// milliseconds; a later one is taken up by the next call).
const ENCODE_WAIT: Duration = Duration::from_millis(40);
/// A decode never waits for its output (one thread decodes every video in turn: a decoder that holds a
/// frame must not stall the others); what is not out yet is collected by the next call.
const DECODE_WAIT: Duration = Duration::ZERO;
const NAL_IDR: u8 = 5;
const NAL_SPS: u8 = 7;
const NAL_AUD: u8 = 9;
const NAL_PPS: u8 = 8;

/// Which transforms to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// GPU transforms (asynchronous), what Hardware acceleration is for.
    Hardware,
    /// Windows' own synchronous ones: the tests run the same code through them on machines
    /// without a hardware transform.
    #[cfg_attr(not(test), allow(dead_code, reason = "tests only"))]
    Software,
}

/// MFStartup / MFShutdown around a transform's life (reference counted by Media Foundation).
struct Mf;

impl Mf {
    fn start() -> Result<Mf, String> {
        // SAFETY: plain init calls; a thread that is already in another apartment keeps it (the error is ignored on purpose).
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| format!("Media Foundation did not start: {e}"))?;
        }
        Ok(Mf)
    }
}

impl Drop for Mf {
    fn drop(&mut self) {
        // SAFETY: balances the MFStartup of `start`.
        let _ = unsafe { MFShutdown() };
    }
}

fn err(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// The transforms of `category` that take `input` and give `output`, best first.
fn enumerate(category: GUID, kind: Kind, input: GUID, output: GUID) -> Vec<(IMFActivate, String)> {
    let flags = MFT_ENUM_FLAG_SORTANDFILTER.0 | if kind == Kind::Hardware { MFT_ENUM_FLAG_HARDWARE.0 } else { MFT_ENUM_FLAG_SYNCMFT.0 };
    let (i, o) = (MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: input }, MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: output });
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut n = 0u32;
    // SAFETY: MFTEnumEx fills `list` with `n` activation objects in CoTaskMem memory; each is moved out once and the array freed.
    unsafe {
        if MFTEnumEx(category, MFT_ENUM_FLAG(flags), Some(&raw const i), Some(&raw const o), &raw mut list, &raw mut n).is_err() || list.is_null() {
            return Vec::new();
        }
        let found = (0..n as usize).filter_map(|k| std::ptr::read(list.add(k))).map(|a| (a.clone(), friendly_name(&a))).collect();
        CoTaskMemFree(Some(list.cast()));
        found
    }
}

fn friendly_name(a: &IMFActivate) -> String {
    let mut text = windows::core::PWSTR::null();
    let mut len = 0u32;
    // SAFETY: the string is CoTaskMem memory, freed below.
    unsafe {
        if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &raw mut text, &raw mut len).is_err() || text.is_null() {
            return "H.264 transform".into();
        }
        let name = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        name
    }
}

/// The friendly names of the hardware H.264 encoder and decoder Windows would pick (None = no
/// such transform). Loads GPU drivers on the first call: run it off the UI thread.
pub fn hardware_names() -> (Option<String>, Option<String>) {
    let Ok(_mf) = Mf::start() else { return (None, None) };
    let first = |c, i, o| enumerate(c, Kind::Hardware, i, o).into_iter().next().map(|(_, n)| n);
    let decoder = first(MFT_CATEGORY_VIDEO_DECODER, MFVideoFormat_H264, MFVideoFormat_NV12).or_else(dxva::name);
    (first(MFT_CATEGORY_VIDEO_ENCODER, MFVideoFormat_NV12, MFVideoFormat_H264), decoder)
}

/// One transform and the bookkeeping of its asynchronous protocol.
struct Mft {
    t: IMFTransform,
    events: Option<IMFMediaEventGenerator>,
    need_input: u32,
    have_output: u32,
    provides_samples: bool,
    out_size: u32,
    name: String,
    act: IMFActivate,
    _mf: Mf,
}

// SAFETY: a transform made by `Mft::open` lives in the multithreaded apartment (free-threaded
// proxies), and one owner (a capture or receive thread) uses it at a time.
unsafe impl Send for Mft {}

impl Drop for Mft {
    fn drop(&mut self) {
        // SAFETY: plain COM calls; failures are ignored (the transform is going away). Without the
        // shutdown an encoder session on the GPU can outlive the object (NVENC allows only a few).
        unsafe {
            let _ = self.t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.act.ShutdownObject();
        }
    }
}

/// What one `ProcessOutput` gave.
enum Out {
    Sample(IMFSample),
    NeedInput,
    /// The output type changed: negotiate it again (`MF_E_TRANSFORM_STREAM_CHANGE`).
    Changed,
}

impl Mft {
    fn open(act: &IMFActivate, name: String) -> Result<Mft, String> {
        let mf = Mf::start()?;
        // SAFETY: COM calls on the transform just created; every out-pointer is a local.
        unsafe {
            let t: IMFTransform = act.ActivateObject().map_err(err("Could not start the transform"))?;
            let mut events = None;
            if let Ok(attrs) = t.GetAttributes()
                && attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0
            {
                attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).map_err(err("Could not unlock the transform"))?;
                events = Some(t.cast::<IMFMediaEventGenerator>().map_err(err("The transform has no events"))?);
            }
            Ok(Mft { t, events, need_input: 0, have_output: 0, provides_samples: false, out_size: 0, name, act: act.clone(), _mf: mf })
        }
    }

    /// Start streaming (after the types are set).
    fn begin(&mut self) -> Result<(), String> {
        // SAFETY: plain COM calls.
        unsafe {
            self.t.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).map_err(err("Could not start streaming"))?;
            self.t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).map_err(err("Could not start streaming"))?;
        }
        Ok(())
    }

    fn refresh_stream_info(&mut self) -> Result<(), String> {
        // SAFETY: plain COM call.
        let info = unsafe { self.t.GetOutputStreamInfo(0) }.map_err(err("Could not read the output stream"))?;
        self.provides_samples = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
        self.out_size = info.cbSize;
        Ok(())
    }

    /// Take in the events an async transform has queued (none for a synchronous one).
    fn pump(&mut self) -> Result<(), String> {
        let Some(gen_) = &self.events else { return Ok(()) };
        loop {
            // SAFETY: plain COM call.
            match unsafe { gen_.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(MF_EVENT_FLAG_NO_WAIT.0)) } {
                Ok(ev) => match unsafe { ev.GetType() }.map_err(err("Bad event"))? {
                    t if t == METransformNeedInput.0 as u32 => self.need_input += 1,
                    t if t == METransformHaveOutput.0 as u32 => self.have_output += 1,
                    t if t == MEError.0 as u32 => return Err(format!("{} reported an error.", self.name)),
                    _ => {}
                },
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(()),
                Err(e) => return Err(format!("{}: {e}", self.name)),
            }
        }
    }

    /// Give it one input sample (an async transform first has to ask for it).
    fn feed(&mut self, sample: &IMFSample) -> Result<(), String> {
        if self.events.is_some() {
            let deadline = Instant::now() + STALL;
            loop {
                self.pump()?;
                if self.need_input > 0 {
                    self.need_input -= 1;
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(format!("{} stopped answering.", self.name));
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        // SAFETY: plain COM call.
        unsafe { self.t.ProcessInput(0, sample, 0) }.map_err(err("The transform refused a picture"))
    }

    fn process_output(&mut self) -> Result<Out, String> {
        let mut buf = [MFT_OUTPUT_DATA_BUFFER::default()];
        if !self.provides_samples {
            buf[0].pSample = ManuallyDrop::new(Some(new_sample(&vec![0; self.out_size.max(1 << 20) as usize], 0, 0)?));
            // `new_sample` sized the buffer; an empty current length is what a transform expects.
            if let Some(s) = buf[0].pSample.as_ref() {
                // SAFETY: plain COM calls on the sample just made.
                unsafe { s.GetBufferByIndex(0).and_then(|b| b.SetCurrentLength(0)).map_err(err("Output buffer"))? };
            }
        }
        let mut status = 0u32;
        // SAFETY: one output buffer; the sample and event collection it holds are taken back below so they are released.
        let r = unsafe { self.t.ProcessOutput(0, &mut buf, &raw mut status) };
        let sample = unsafe { ManuallyDrop::take(&mut buf[0].pSample) };
        drop(unsafe { ManuallyDrop::take(&mut buf[0].pEvents) });
        match r {
            Ok(()) => Ok(sample.map_or(Out::NeedInput, Out::Sample)),
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(Out::NeedInput),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => Ok(Out::Changed),
            Err(e) => Err(format!("{}: {e}", self.name)),
        }
    }

    /// Collect finished samples. A synchronous transform answers at once; an async one is given
    /// `wait` for its first output. The bool is true when the output type changed (negotiate and
    /// call again).
    fn drain(&mut self, wait: Duration) -> Result<(Vec<IMFSample>, bool), String> {
        let mut out = Vec::new();
        let deadline = Instant::now() + wait;
        loop {
            if self.events.is_some() {
                self.pump()?;
                if self.have_output == 0 {
                    if !out.is_empty() || Instant::now() >= deadline {
                        return Ok((out, false));
                    }
                    std::thread::sleep(Duration::from_micros(300));
                    continue;
                }
                self.have_output -= 1;
            }
            match self.process_output()? {
                Out::Sample(s) => out.push(s),
                Out::NeedInput if self.events.is_none() => return Ok((out, false)),
                Out::NeedInput => {}
                Out::Changed => return Ok((out, true)),
            }
        }
    }
}

fn media_type(subtype: GUID, size: (u32, u32), fps: u32) -> Result<IMFMediaType, String> {
    // SAFETY: plain COM calls on the new type.
    unsafe {
        let ty = MFCreateMediaType().map_err(err("media type"))?;
        let set = |r: windows::core::Result<()>| r.map_err(err("media type"));
        set(ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video))?;
        set(ty.SetGUID(&MF_MT_SUBTYPE, &subtype))?;
        set(ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32))?;
        if size.0 > 0 {
            set(ty.SetUINT64(&MF_MT_FRAME_SIZE, pack(size.0, size.1)))?;
            set(ty.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)))?;
            set(ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)))?;
        }
        Ok(ty)
    }
}

fn pack(hi: u32, lo: u32) -> u64 {
    u64::from(hi) << 32 | u64::from(lo)
}

fn unpack(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

/// A sample holding `data`, at `time` for `duration` (100 ns units).
fn new_sample(data: &[u8], time: i64, duration: i64) -> Result<IMFSample, String> {
    // SAFETY: the buffer is locked only for the copy; `len` fits the allocation.
    unsafe {
        let len = u32::try_from(data.len()).map_err(|_| "Picture too large".to_string())?;
        let buf = MFCreateMemoryBuffer(len).map_err(err("buffer"))?;
        let mut p = std::ptr::null_mut();
        buf.Lock(&raw mut p, None, None).map_err(err("buffer"))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        buf.Unlock().map_err(err("buffer"))?;
        buf.SetCurrentLength(len).map_err(err("buffer"))?;
        let s = MFCreateSample().map_err(err("sample"))?;
        s.AddBuffer(&buf).map_err(err("sample"))?;
        s.SetSampleTime(time).map_err(err("sample"))?;
        s.SetSampleDuration(duration).map_err(err("sample"))?;
        Ok(s)
    }
}

/// The bytes and the time (100 ns) of a finished sample.
fn read_sample(s: &IMFSample) -> Result<(Vec<u8>, i64), String> {
    // SAFETY: Lock gives a pointer valid until Unlock, `len` bytes long.
    unsafe {
        let buf = s.ConvertToContiguousBuffer().map_err(err("sample"))?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
        buf.Lock(&raw mut p, None, Some(&raw mut len)).map_err(err("sample"))?;
        let bytes = std::slice::from_raw_parts(p, len as usize).to_vec();
        buf.Unlock().map_err(err("sample"))?;
        Ok((bytes, s.GetSampleTime().unwrap_or(0)))
    }
}

// --- Annex-B helpers ---------------------------------------------------------------------

/// `(start of payload, length of its start code)` of every NAL unit.
fn nal_starts(b: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            let long = i > 0 && b[i - 1] == 0;
            out.push((i + 3, if long { 4 } else { 3 }));
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

/// The NAL units of an Annex-B stream, each with its own 4-byte start code, without access unit delimiters.
pub(super) fn normalize_annexb(b: &[u8]) -> Vec<u8> {
    let starts = nal_starts(b);
    let mut out = Vec::with_capacity(b.len() + starts.len());
    for (k, &(at, _)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(b.len(), |&(next, code)| next - code);
        if b.get(at).is_none_or(|h| h & 31 == NAL_AUD) {
            continue; // access unit delimiters (some encoders add them) carry nothing the receivers need
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&b[at..end]);
    }
    out
}

/// NAL unit types in order (of a normalized stream or any Annex-B one).
pub(super) fn nal_types(b: &[u8]) -> Vec<u8> {
    nal_starts(b).iter().filter_map(|&(at, _)| b.get(at).map(|h| h & 31)).collect()
}

/// The SPS and PPS units of `b`, 4-byte start codes.
fn parameter_sets(b: &[u8]) -> Vec<u8> {
    let starts = nal_starts(b);
    let mut out = Vec::new();
    for (k, &(at, _)) in starts.iter().enumerate() {
        if matches!(b[at] & 31, NAL_SPS | NAL_PPS) {
            let end = starts.get(k + 1).map_or(b.len(), |&(next, code)| next - code);
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(&b[at..end]);
        }
    }
    out
}

/// One encoded access unit as the transport wants it: 4-byte start codes, and SPS/PPS (from
/// `header`, kept up to date from the stream) in front of every IDR that lacks them.
pub(super) fn finish_frame(b: &[u8], header: &mut Vec<u8>) -> (Vec<u8>, bool) {
    let mut data = normalize_annexb(b);
    let types = nal_types(&data);
    let keyframe = types.contains(&NAL_IDR);
    if types.contains(&NAL_SPS) {
        *header = parameter_sets(&data);
    } else if keyframe && !header.is_empty() {
        data.splice(0..0, header.iter().copied());
    }
    (data, keyframe)
}

// --- Pixel layout ---------------------------------------------------------------------

/// A picture's planes into one NV12 buffer (Y, then interleaved U/V).
pub(super) fn yuv_to_nv12(src: &impl YUVSource, out: &mut Vec<u8>) {
    let (w, h) = src.dimensions();
    let (ys, us, vs) = src.strides();
    out.clear();
    for r in 0..h {
        out.extend_from_slice(&src.y()[r * ys..][..w]);
    }
    for r in 0..h / 2 {
        let (u, v) = (&src.u()[r * us..][..w / 2], &src.v()[r * vs..][..w / 2]);
        out.extend(u.iter().zip(v).flat_map(|(&u, &v)| [u, v]));
    }
}

/// A decoded NV12 surface (`stride` bytes per row, `plane_rows` rows before the chroma plane) as
/// the visible `size` in `dst` (I420).
fn nv12_to_i420(data: &[u8], stride: usize, plane_rows: usize, (x0, y0): (usize, usize), dst: &mut I420) {
    let (w, h) = (dst.width, dst.height);
    let (y_out, u_out, v_out) = dst.planes_mut();
    for row in 0..h {
        y_out[row * w..][..w].copy_from_slice(&data[(y0 + row) * stride + x0..][..w]);
    }
    let uv = &data[stride * plane_rows..];
    for row in 0..h / 2 {
        for x in 0..w / 2 {
            let at = (y0 / 2 + row) * stride + x0 + 2 * x;
            u_out[row * (w / 2) + x] = uv[at];
            v_out[row * (w / 2) + x] = uv[at + 1];
        }
    }
}

// --- Encoder ---------------------------------------------------------------------------

pub struct MfEncoder {
    m: Mft,
    api: Option<ICodecAPI>,
    size: (u32, u32),
    fps: u32,
    start: Option<Instant>,
    header: Vec<u8>,
    ready: VecDeque<EncodedFrame>,
    nv12: Vec<u8>,
}

// SAFETY: as for `Mft`: the ICodecAPI is the same free-threaded object, used by the one owner.
unsafe impl Send for MfEncoder {}

impl MfEncoder {
    /// An encoder for `width × height` (even) from the first transform of `kind` that accepts it.
    pub fn new(width: u32, height: u32, limits: SendLimits, kind: Kind) -> Result<MfEncoder, String> {
        let _probe = Mf::start()?;
        let mut last = "No hardware H.264 encoder.".to_string();
        for (act, name) in enumerate(MFT_CATEGORY_VIDEO_ENCODER, kind, MFVideoFormat_NV12, MFVideoFormat_H264) {
            match Self::open(&act, name, width, height, limits) {
                Ok(e) => return Ok(e),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    #[cfg(test)]
    pub fn name(&self) -> &str {
        &self.m.name
    }

    fn open(act: &IMFActivate, name: String, w: u32, h: u32, limits: SendLimits) -> Result<MfEncoder, String> {
        let fps = limits.fps.clamp(1, 60);
        let mut m = Mft::open(act, name)?;
        // The encoder's settings go in before the types: some encoders read rate control only then.
        let api = m.t.cast::<ICodecAPI>().ok();
        if let Some(api) = &api {
            let set = |key: &GUID, v: VARIANT| {
                // SAFETY: plain COM call; a setting the encoder lacks is skipped.
                let _ = unsafe { api.SetValue(key, &v) };
            };
            set(&CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32));
            set(&CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(limits.max_bitrate));
            set(&CODECAPI_AVEncMPVGOPSize, VARIANT::from(fps * super::KEYFRAME_SECS));
            set(&CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
            set(&CODECAPI_AVLowLatencyMode, VARIANT::from(true));
        }
        let out = media_type(MFVideoFormat_H264, (w, h), fps)?;
        // SAFETY: plain COM calls on the transform and types made here.
        unsafe {
            out.SetUINT32(&MF_MT_AVG_BITRATE, limits.max_bitrate).map_err(err("bitrate"))?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32).map_err(err("profile"))?;
            m.t.SetOutputType(0, &out, 0).map_err(err("The encoder refused the output type"))?;
        }
        let input = media_type(MFVideoFormat_NV12, (w, h), fps)?;
        // SAFETY: plain COM call.
        unsafe { m.t.SetInputType(0, &input, 0) }.map_err(err("The encoder refused NV12 input"))?;
        m.refresh_stream_info()?;
        m.begin()?;
        Ok(MfEncoder { m, api, size: (w, h), fps, start: None, header: Vec::new(), ready: VecDeque::new(), nv12: Vec::new() })
    }

    /// Encode one picture of the encoder's size. Ok(None) = no picture came out yet (it shows up
    /// with a later call).
    pub fn encode(&mut self, picture: &impl YUVSource, keyframe: bool, captured: Instant) -> Result<Option<EncodedFrame>, String> {
        if picture.dimensions() != (self.size.0 as usize, self.size.1 as usize) {
            return Err("The picture size changed.".into());
        }
        let start = *self.start.get_or_insert(captured);
        let hns = i64::try_from(captured.saturating_duration_since(start).as_nanos() / 100).unwrap_or(i64::MAX);
        if keyframe && let Some(api) = &self.api {
            // SAFETY: plain COM call; an encoder without it still makes its own keyframes.
            let _ = unsafe { api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32)) };
        }
        // One frame waiting is the most the queue may hold: after a late output (a busy GPU) this
        // call hands it out and leaves the picture, so a hiccup never adds delay for the rest of the call.
        if !self.ready.is_empty() {
            return Ok(self.ready.pop_front());
        }
        yuv_to_nv12(picture, &mut self.nv12);
        let sample = new_sample(&self.nv12, hns, 10_000_000 / i64::from(self.fps))?;
        self.m.feed(&sample)?;
        let (samples, changed) = self.m.drain(ENCODE_WAIT)?;
        if changed {
            return Err("The encoder changed its output.".into());
        }
        for s in samples {
            let (bytes, time) = read_sample(&s)?;
            if bytes.is_empty() {
                continue;
            }
            if self.header.is_empty()
                && let Ok(t) = unsafe { self.m.t.GetOutputCurrentType(0) }
            {
                self.header = sequence_header(&t);
            }
            let (annexb, key) = finish_frame(&bytes, &mut self.header);
            let at = start + Duration::from_nanos(u64::try_from(time).unwrap_or(0) * 100);
            self.ready.push_back(EncodedFrame { annexb, keyframe: key, captured: at });
        }
        Ok(self.ready.pop_front())
    }
}

/// SPS and PPS of an output type (`MF_MT_MPEG_SEQUENCE_HEADER`), 4-byte start codes; empty when it has none.
fn sequence_header(t: &IMFMediaType) -> Vec<u8> {
    // SAFETY: plain COM calls; the buffer is sized by GetBlobSize.
    unsafe {
        let Ok(n) = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else { return Vec::new() };
        let mut blob = vec![0u8; n as usize];
        if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None).is_err() {
            return Vec::new();
        }
        parameter_sets(&blob)
    }
}

// --- Decoder ---------------------------------------------------------------------------

/// Where the picture sits in the decoder's NV12 surface.
struct Geometry {
    coded: (u32, u32),
    stride: usize,
    /// Visible area (x, y, width, height) from the display aperture; the whole surface without one.
    crop: (u32, u32, u32, u32),
}

pub struct MfDecoder {
    m: Mft,
    /// Visible size, row stride and rows before the chroma plane of the current output type.
    out: Option<Geometry>,
    pts: i64,
    picture: Option<I420>,
    /// Windows' decoder on the graphics card (DXVA) instead of a hardware transform.
    gpu: Option<dxva::Gpu>,
}

impl MfDecoder {
    pub fn new(kind: Kind) -> Result<MfDecoder, String> {
        let _probe = Mf::start()?;
        let mut last = "No hardware H.264 decoder.".to_string();
        for (act, name) in enumerate(MFT_CATEGORY_VIDEO_DECODER, kind, MFVideoFormat_H264, MFVideoFormat_NV12) {
            match Self::open(&act, name, None) {
                Ok(d) => return Ok(d),
                Err(e) => last = e,
            }
        }
        // No decoder transform of the card's own (AMD, NVIDIA list none): Windows' decoder on the card.
        if kind == Kind::Hardware
            && let Some((act, name)) = enumerate(MFT_CATEGORY_VIDEO_DECODER, Kind::Software, MFVideoFormat_H264, MFVideoFormat_NV12).into_iter().next()
        {
            match dxva::Gpu::new().and_then(|g| Self::open(&act, name, Some(g))) {
                Ok(d) => return Ok(d),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    #[cfg(test)]
    pub fn name(&self) -> &str {
        &self.m.name
    }

    #[cfg(test)]
    pub fn on_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    fn open(act: &IMFActivate, name: String, gpu: Option<dxva::Gpu>) -> Result<MfDecoder, String> {
        let m = Mft::open(act, name)?;
        if let Some(g) = &gpu {
            g.attach(&m.t)?;
        }
        // SAFETY: plain COM calls.
        unsafe {
            if let Ok(attrs) = m.t.GetAttributes() {
                let _ = attrs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
            let input = media_type(MFVideoFormat_H264, (0, 0), 30)?;
            m.t.SetInputType(0, &input, 0).map_err(err("The decoder refused H.264 input"))?;
        }
        let mut d = MfDecoder { m, out: None, pts: 0, picture: None, gpu };
        // Some decoders only list their output types after the first SPS: `Changed` retries then.
        let _ = d.negotiate();
        d.m.begin()?;
        Ok(d)
    }

    /// Pick NV12 as the output type and read the picture size and stride from it.
    fn negotiate(&mut self) -> Result<(), String> {
        // SAFETY: plain COM calls.
        unsafe {
            let t = &self.m.t;
            let mut chosen = None;
            for k in 0.. {
                let Ok(ty) = t.GetOutputAvailableType(0, k) else { break };
                if ty.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|g| g == MFVideoFormat_NV12) {
                    chosen = Some(ty);
                    break;
                }
            }
            let ty = chosen.ok_or("The decoder has no NV12 output.")?;
            t.SetOutputType(0, &ty, 0).map_err(err("The decoder refused NV12 output"))?;
            let cur = t.GetOutputCurrentType(0).map_err(err("output type"))?;
            let (w, h) = unpack(cur.GetUINT64(&MF_MT_FRAME_SIZE).map_err(err("output size"))?);
            let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(0, |s| (s as i32).unsigned_abs() as usize);
            let mut area = [0u8; 16];
            let crop = match cur.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None) {
                // MFVideoArea: two MFOffsets (fraction u16, value i16) and the SIZE.
                Ok(()) => {
                    let n = |at: usize| i32::from_le_bytes([area[at], area[at + 1], area[at + 2], area[at + 3]]);
                    let off = |at: usize| u32::from(i16::from_le_bytes([area[at + 2], area[at + 3]]).max(0) as u16) & !1;
                    (off(0), off(4), n(8).max(0) as u32 & !1, n(12).max(0) as u32 & !1)
                }
                Err(_) => (0, 0, w & !1, h & !1),
            };
            self.out = Some(Geometry { coded: (w, h), stride: stride.max(w as usize), crop });
        }
        self.m.refresh_stream_info()
    }

    /// Decode one access unit (Annex-B). Ok(None) = no picture yet; the I420 is the visible picture, valid until the next call.
    pub fn decode(&mut self, annexb: &[u8]) -> Result<Option<&I420>, String> {
        let sample = new_sample(annexb, self.pts, 333_333)?;
        self.pts += 333_333;
        self.m.feed(&sample)?;
        let mut last = None;
        for _ in 0..4 {
            let (samples, changed) = self.m.drain(DECODE_WAIT)?;
            if let Some(s) = samples.into_iter().last() {
                last = Some(s);
            }
            if !changed {
                break;
            }
            self.negotiate()?;
        }
        let Some(s) = last else { return Ok(None) };
        let Some(Geometry { coded, stride, crop: (x0, y0, w, h) }) = self.out else { return Err("The decoder gave a picture before its size.".into()) };
        let (data, stride, plane_rows) = match &mut self.gpu {
            Some(g) => g.read(&s)?,
            None => {
                let (data, _) = read_sample(&s)?;
                // The chroma plane starts after the padded luma rows: whatever the buffer holds beyond the luma.
                let rows = (data.len() * 2 / (3 * stride)).max(coded.1 as usize);
                (data, stride, rows)
            }
        };
        if w < 2 || h < 2 || x0 + w > coded.0 || y0 + h > coded.1 {
            return Err("The decoder reported an empty or odd picture area.".into());
        }
        let (w, h) = (w as usize, h as usize);
        if stride < coded.0 as usize || data.len() < stride * plane_rows + stride * (coded.1 as usize / 2 - 1) + coded.0 as usize {
            return Err("The decoder's picture is shorter than its size.".into());
        }
        if self.picture.as_ref().is_none_or(|p| p.dimensions() != (w, h)) {
            self.picture = Some(I420::new(w as u32, h as u32));
        }
        let pic = self.picture.as_mut().ok_or("no picture")?;
        nv12_to_i420(&data, stride, plane_rows, (x0 as usize, y0 as usize), pic);
        Ok(Some(&*pic))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annexb_is_normalized_and_completed() {
        // A 3-byte start code, an SPS, a PPS with a 4-byte one, then an IDR: the SPS and PPS are remembered.
        let stream = [0, 0, 0, 1, 0x09, 0xF0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 9, 9];
        let mut header = Vec::new();
        let (data, key) = finish_frame(&stream, &mut header);
        assert_eq!(data, [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9, 9]);
        assert_eq!(nal_types(&data), [7, 8, 5]);
        assert!(key);
        assert_eq!(header, [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3]);
        // A later IDR without parameter sets gets them in front; a P frame stays as it is.
        let (data, key) = finish_frame(&[0, 0, 0, 1, 0x65, 7], &mut header);
        assert_eq!((nal_types(&data), key), (vec![7, 8, 5], true));
        let (data, key) = finish_frame(&[0, 0, 1, 0x41, 7], &mut header);
        assert_eq!((data, key), (vec![0, 0, 0, 1, 0x41, 7], false));
    }

    #[test]
    fn nv12_and_i420_convert_both_ways() {
        let mut pic = I420::new(4, 2);
        for (i, b) in pic.data.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut nv12 = Vec::new();
        yuv_to_nv12(&pic, &mut nv12);
        assert_eq!(nv12, [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 9, 11]);
        // With a stride of 6 and a padded plane of 3 rows.
        let mut padded = vec![0u8; 6 * 3 * 3 / 2];
        for r in 0..2 {
            padded[r * 6..r * 6 + 4].copy_from_slice(&nv12[r * 4..r * 4 + 4]);
        }
        padded[18..22].copy_from_slice(&nv12[8..12]);
        let mut back = I420::new(4, 2);
        nv12_to_i420(&padded, 6, 3, (0, 0), &mut back);
        assert_eq!(back.data, pic.data);
    }

    /// Encode a moving picture and decode it again, through the transforms of `kind`; None when
    /// there are none on this machine.
    fn round_trip(enc_kind: Kind, dec_kind: Kind, (w, h): (u32, u32)) -> Option<(String, usize)> {
        use crate::voice::video::{PixelFormat, RawFrame};
        let limits = SendLimits { max_width: w, max_height: h, fps: 30, max_bitrate: 2_000_000 };
        let mut enc = match MfEncoder::new(w, h, limits, enc_kind) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("skipped ({enc_kind:?} encoder): {e}");
                return None;
            }
        };
        let mut dec = match MfDecoder::new(dec_kind) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skipped ({dec_kind:?} decoder): {e}");
                return None;
            }
        };
        let mut pic = I420::new(w, h);
        let t0 = Instant::now();
        let mut shown = 0;
        let mut keyframes = 0;
        for n in 0..45u32 {
            // A bright box on grey moving to the right.
            let bgra: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let (x, y) = (i % w, i / w);
                    let on = x >= 10 + n * 4 && x < 10 + n * 4 + w / 4 && y >= h / 4 && y < h / 2;
                    if on { [40, 200, 240, 255] } else { [90, 90, 90, 255] }
                })
                .collect();
            super::super::to_i420(&RawFrame { width: w, height: h, stride: w as usize * 4, format: PixelFormat::Bgra, data: &bgra }, &mut pic);
            let frame = enc.encode(&pic, n == 0, t0 + Duration::from_millis(u64::from(n) * 33)).unwrap();
            if let Some(f) = frame {
                assert_eq!(&f.annexb[..4], [0, 0, 0, 1]);
                keyframes += usize::from(f.keyframe);
                if f.keyframe {
                    assert!(nal_types(&f.annexb).contains(&NAL_SPS), "every IDR carries its SPS");
                }
                if let Some(out) = dec.decode(&f.annexb).unwrap() {
                    assert_eq!(out.dimensions(), (w as usize, h as usize));
                    // The box (cyan: bright luma) is where it should be in the last pictures.
                    // The box (cyan: bright luma) shows somewhere in the late pictures, whatever the decoder's delay.
                    if n >= 40 {
                        let (lo, hi) = out.data[..w as usize * h as usize].iter().fold((255u8, 0u8), |(lo, hi), &p| (lo.min(p), hi.max(p)));
                        assert!(hi > lo + 30, "flat picture: luma {lo}..{hi}");
                    }
                    shown += 1;
                }
            }
        }
        assert!(keyframes >= 1);
        Some((format!("{} -> {}{}", enc.name(), dec.name(), if dec.on_gpu() { " (decoded on the GPU through DXVA)" } else { "" }), shown))
    }

    #[test]
    fn software_transforms_round_trip_through_the_same_code() {
        for size in [(320, 180), (640, 360)] {
            if let Some((names, shown)) = round_trip(Kind::Software, Kind::Software, size) {
                eprintln!("{names}: {shown} pictures at {size:?}");
                assert!(shown >= 20, "{names} showed only {shown} of 45 pictures");
            }
        }
    }

    /// Hardware encoder into Windows' software decoder, then Windows' software encoder into the
    /// hardware decoder: each hardware half is proven against a reference where it exists.
    #[test]
    fn hardware_transforms_round_trip_where_present() {
        for (enc, dec) in [(Kind::Hardware, Kind::Software), (Kind::Software, Kind::Hardware), (Kind::Hardware, Kind::Hardware)] {
            if let Some((names, shown)) = round_trip(enc, dec, (640, 360)) {
                eprintln!("{names}: {shown} pictures");
                // Windows' software encoder delivers 29 of the 45 itself (as in the software test).
                let least = if enc == Kind::Hardware { 30 } else { 20 };
                assert!(shown >= least, "{names} showed only {shown} of 45 pictures");
            }
        }
    }
}
