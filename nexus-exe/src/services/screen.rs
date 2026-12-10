//! Screen capture spike (step 1 of screen sharing).
//!
//! Goal: prove Windows.Graphics.Capture works from this GPUI binary —
//! grab the primary monitor, save the first frame as a PNG under
//! `%APPDATA%\Unicorn\spike-frame.png`, and log the outcome to
//! `%APPDATA%\Unicorn\screen.log`. Encoding (MediaFoundation H.264) and
//! WebRTC video transport are later spike steps; parked GPUI<->web voice
//! ICE issues may affect video transport the same way audio was affected.

use std::error::Error as StdError;
use std::io::Write as _;

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::{Frame, ImageFormat};
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

/// Append a diagnostic line to %APPDATA%\Unicorn\screen.log (best-effort).
fn screen_log(message: &str) {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let dir = std::path::PathBuf::from(appdata).join("Unicorn");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("screen.log"))
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[{secs}] {message}");
    }
}

fn spike_png_path() -> std::path::PathBuf {
    let appdata = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    appdata.join("Unicorn").join("spike-frame.png")
}

struct SpikeCapture;

impl GraphicsCaptureApiHandler for SpikeCapture {
    type Flags = ();
    type Error = Box<dyn StdError + Send + Sync>;

    fn new(_ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        screen_log("capture handler created");
        Ok(Self)
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let path = spike_png_path();
        match frame.buffer() {
            Ok(mut buffer) => {
                let (w, h) = (buffer.width(), buffer.height());
                match buffer.save_as_image(&path, ImageFormat::Png) {
                    Ok(()) => {
                        screen_log(&format!(
                            "first frame saved {w}x{h} -> {}",
                            path.display()
                        ));
                        capture_control.stop();
                    }
                    Err(e) => screen_log(&format!("save_as_image failed: {e}")),
                }
            }
            Err(e) => screen_log(&format!("frame.buffer() failed: {e}")),
        }
        Ok(())
    }
}

/// Capture a single frame of the primary monitor on a background thread
/// and save it as a PNG (spike only; non-blocking for the UI).
pub fn capture_one_frame_spike() {
    std::thread::spawn(move || {
        screen_log("capture_one_frame_spike requested");
        let monitor = match Monitor::primary() {
            Ok(m) => m,
            Err(e) => {
                screen_log(&format!("Monitor::primary failed: {e}"));
                return;
            }
        };
        let settings = Settings::new(
            monitor,
            CursorCaptureSettings::Default,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Rgba8,
            (),
        );
        // `start` blocks this thread until capture ends (the handler
        // stops itself after the first frame in this spike).
        screen_log("starting capture (blocks until first frame)");
        match SpikeCapture::start(settings) {
            Ok(()) => screen_log("capture finished cleanly"),
            Err(e) => screen_log(&format!("capture start/run failed: {e}")),
        }
    });
}
