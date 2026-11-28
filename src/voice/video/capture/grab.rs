//! One frame of a monitor or window for the Go Live picker's thumbnail: a short Windows Graphics
//! Capture session that stops at its first frame (or after `WAIT`: a minimized window sends none).

use super::super::{ScreenSource, thumb};
use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

/// How long one source may take to give its frame.
const WAIT: Duration = Duration::from_millis(600);

type Grabbed = (u32, u32, Vec<u8>);

pub(super) fn frame(source: ScreenSource) -> Result<Grabbed, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    let control = match source {
        ScreenSource::Monitor(h) => start(Monitor::from_raw_hmonitor(h as usize as *mut c_void), tx)?,
        ScreenSource::Window(h) => {
            let window = Window::from_raw_hwnd(h as usize as *mut c_void);
            if !window.is_valid() {
                return Err("That window is gone.".into());
            }
            start(window, tx)?
        }
        ScreenSource::Device(_) => return Err("A device has no thumbnail.".into()),
    };
    let grabbed = rx.recv_timeout(WAIT).map_err(|_| "No picture of that source.".to_string());
    let _ = control.stop();
    grabbed
}

fn start<T>(item: T, tx: mpsc::SyncSender<Grabbed>) -> Result<windows_capture::capture::CaptureControl<One, String>, String>
where
    T: TryInto<windows_capture::settings::GraphicsCaptureItemType> + Send + 'static,
{
    let supported = |check: fn() -> Result<bool, windows_capture::graphics_capture_api::Error>| check().unwrap_or(false);
    let settings = Settings::new(
        item,
        CursorCaptureSettings::Default,
        if supported(GraphicsCaptureApi::is_border_settings_supported) { DrawBorderSettings::WithoutBorder } else { DrawBorderSettings::Default },
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        tx,
    );
    One::start_free_threaded(settings).map_err(|e| {
        eprintln!("video: thumbnail capture did not start: {e}");
        "No picture of that source.".to_string()
    })
}

/// Sends the first frame, shrunk, and ends the session.
struct One {
    tx: mpsc::SyncSender<Grabbed>,
}

impl GraphicsCaptureApiHandler for One {
    type Flags = mpsc::SyncSender<Grabbed>;
    type Error = String;

    fn new(ctx: Context<Self::Flags>) -> Result<One, String> {
        Ok(One { tx: ctx.flags })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), String> {
        let mut buffer = frame.buffer().map_err(|e| e.to_string())?;
        let (w, h, stride) = (buffer.width(), buffer.height(), buffer.row_pitch() as usize);
        if let Some(thumb) = thumb::shrink_bgra(w, h, stride, buffer.as_raw_buffer()) {
            let _ = self.tx.try_send(thumb);
        }
        control.stop();
        Ok(())
    }
}
