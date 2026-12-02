//! The one real source of application audio: WASAPI process loopback (Windows 10 2004 and later),
//! activated with `ActivateAudioInterfaceAsync` on the virtual device `VAD\Process_Loopback`, in
//! "include" mode for a window's process tree or "exclude" mode for Rustcord's own tree.
//! Live-only: it opens the sound of whatever is shared, so nothing in the tests or the offline
//! demo ever reaches it.

use super::{Pcm, Scope, from_i16};
use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::{Interface, Ref, implement};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// How long the loopback may take to activate.
const ACTIVATE_WAIT: Duration = Duration::from_secs(5);
/// A read waits this long for sound (the pump then checks its stop flag).
const READ_WAIT_MS: u32 = 50;
/// Shared-mode buffer, in 100 ns units (20 ms).
const BUFFER: i64 = 200_000;
const UNAVAILABLE: &str = "Sharing sound needs Windows 10 version 2004 or later.";

/// The process that owns a window; None when it is gone.
pub(super) fn window_process(hwnd: u64) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: a stale HWND only makes the call fail (pid stays 0).
    unsafe { GetWindowThreadProcessId(HWND(hwnd as usize as *mut c_void), Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// Signals the activating thread when Windows is done.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _op: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx of `open`.
        unsafe { CoUninitialize() }
    }
}

/// An open loopback of one scope, 48 kHz 16-bit stereo (Windows converts from the mix format).
pub(super) struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: *mut c_void,
    scratch: Vec<i16>,
    _com: Com,
}

// SAFETY: the loopback lives on the one capture thread it is created on; the event handle is only
// waited on and closed there.
unsafe impl Send for Loopback {}

impl Loopback {
    pub(super) fn open(scope: Scope) -> Result<Loopback, String> {
        // SAFETY: per-thread COM, balanced by `Com`'s drop (only built when this succeeded).
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|_| UNAVAILABLE.to_string())?;
        let com = Com;
        let (pid, mode) = match scope {
            Scope::Tree(pid) => (pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE),
            Scope::AllButMe => (std::process::id(), PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE),
        };
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, ..Default::default() };
        params.Anonymous.ProcessLoopbackParams.TargetProcessId = pid;
        params.Anonymous.ProcessLoopbackParams.ProcessLoopbackMode = mode;
        let prop = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 { blob: BLOB { cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pBlobData: (&raw mut params).cast() } },
                }),
            },
        };
        let (done_tx, done) = mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Done(done_tx).into();
        // SAFETY: `prop` and `params` outlive the call; the handler is agile (windows-rs adds IAgileObject).
        let op = unsafe { ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&prop), &handler) }.map_err(|_| UNAVAILABLE.to_string())?;
        done.recv_timeout(ACTIVATE_WAIT).map_err(|_| UNAVAILABLE.to_string())?;
        let (mut result, mut unknown) = (windows::core::HRESULT(0), None);
        // SAFETY: both out parameters are valid for the call.
        unsafe { op.GetActivateResult(&mut result, &mut unknown) }.map_err(|_| UNAVAILABLE.to_string())?;
        result.ok().map_err(|_| UNAVAILABLE.to_string())?;
        let client: IAudioClient = unknown.ok_or_else(|| UNAVAILABLE.to_string())?.cast().map_err(|_| UNAVAILABLE.to_string())?;

        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: `format` is a valid WAVEFORMATEX for the call.
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &format, None) }.map_err(|_| "Could not open that app's sound.".to_string())?;
        // SAFETY: an unnamed auto-reset event; closed in Drop.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            return Err("Could not open that app's sound.".into());
        }
        let mut loopback = Loopback { capture: unsafe { client.GetService() }.map_err(|_| "Could not open that app's sound.".to_string())?, client, event, scratch: Vec::new(), _com: com };
        // SAFETY: the event outlives the client (Drop stops the client first).
        unsafe { loopback.client.SetEventHandle(HANDLE(event)) }.map_err(|_| "Could not open that app's sound.".to_string())?;
        // SAFETY: the client is initialized.
        unsafe { loopback.client.Start() }.map_err(|_| "Could not open that app's sound.".to_string())?;
        loopback.scratch.reserve(4096);
        Ok(loopback)
    }
}

impl Pcm for Loopback {
    fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        // SAFETY: a valid event handle; the wait ends at the timeout at the latest.
        unsafe { WaitForSingleObject(self.event, READ_WAIT_MS) };
        loop {
            // SAFETY: the client is started; the buffer pointer is read only until ReleaseBuffer.
            unsafe {
                let packet = self.capture.GetNextPacketSize().map_err(|_| "That app's sound stopped.".to_string())?;
                if packet == 0 {
                    return Ok(());
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).map_err(|_| "That app's sound stopped.".to_string())?;
                let samples = frames as usize * 2;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.resize(out.len() + samples, 0.0);
                } else {
                    self.scratch.clear();
                    self.scratch.extend_from_slice(std::slice::from_raw_parts(data.cast::<i16>(), samples));
                    from_i16(&self.scratch, out);
                }
                self.capture.ReleaseBuffer(frames).map_err(|_| "That app's sound stopped.".to_string())?;
            }
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: stops the started client, then closes the event it signalled.
        unsafe {
            let _ = self.client.Stop();
            CloseHandle(self.event);
        }
    }
}
