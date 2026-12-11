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
pub fn screen_log(message: &str) {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let dir = std::path::PathBuf::from(appdata).join("Unicorn");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let log_path = dir.join("screen.log");
    // Rotate: keep diagnostic logs bounded (shares log packet counters).
    let oversized = std::fs::metadata(&log_path)
        .map(|m| m.len() > 2_000_000)
        .unwrap_or(false);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    if oversized {
        opts.write(true).truncate(true);
    }
    if let Ok(mut file) = opts.open(&log_path) {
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

struct ThumbCapture {
    tx: std::sync::mpsc::SyncSender<CapturedFrame>,
}

impl GraphicsCaptureApiHandler for ThumbCapture {
    type Flags = std::sync::mpsc::SyncSender<CapturedFrame>;
    type Error = Box<dyn StdError + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { tx: ctx.flags })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if let Ok(mut buffer) = frame.buffer() {
            let (width, height) = (buffer.width(), buffer.height());
            if let Ok(bytes) = buffer.as_nopadding_buffer() {
                let _ = self.tx.try_send(CapturedFrame {
                    width,
                    height,
                    rgba: bytes.to_vec(),
                });
            }
        }
        capture_control.stop();
        Ok(())
    }
}

/// Best-effort one-frame thumbnail for a picker source. Blocks the
/// calling (background) thread up to ~900ms; None on any failure.
pub fn capture_thumbnail(source: &CaptureSource) -> Option<CapturedFrame> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<CapturedFrame>(1);

    match source {
        CaptureSource::Display(idx) => {
            let monitor = Monitor::from_index(*idx).ok()?;
            let settings = Settings::new(
                monitor,
                CursorCaptureSettings::Default,
                DrawBorderSettings::Default,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                tx,
            );
            std::thread::spawn(move || {
                let _ = ThumbCapture::start(settings);
            });
        }
        CaptureSource::Window(title) => {
            let window = windows_capture::window::Window::from_name(title).ok()?;
            let settings = Settings::new(
                window,
                CursorCaptureSettings::Default,
                DrawBorderSettings::Default,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                tx,
            );
            std::thread::spawn(move || {
                let _ = ThumbCapture::start(settings);
            });
        }
    }
    rx.recv_timeout(std::time::Duration::from_millis(900)).ok()
}

// ---- Continuous capture for screen sharing ----

pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    /// Interleaved RGBA8, tightly packed (no row padding).
    pub rgba: Vec<u8>,
}

struct ContinuousCapture {
    tx: std::sync::mpsc::SyncSender<CapturedFrame>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl GraphicsCaptureApiHandler for ContinuousCapture {
    type Flags = (
        std::sync::mpsc::SyncSender<CapturedFrame>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    );
    type Error = Box<dyn StdError + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            tx: ctx.flags.0,
            stop: ctx.flags.1,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.stop.load(std::sync::atomic::Ordering::Relaxed) {
            capture_control.stop();
            return Ok(());
        }
        let mut buffer = match frame.buffer() {
            Ok(b) => b,
            Err(e) => {
                screen_log(&format!("continuous frame.buffer() failed: {e}"));
                return Ok(());
            }
        };
        let (width, height) = (buffer.width(), buffer.height());
        let rgba = match buffer.as_nopadding_buffer() {
            Ok(bytes) => bytes.to_vec(),
            Err(e) => {
                screen_log(&format!("continuous as_nopadding_buffer failed: {e}"));
                return Ok(());
            }
        };
        // TrySend: drop frames when the encoder falls behind (real-time).
        match self.tx.try_send(CapturedFrame {
            width,
            height,
            rgba,
        }) {
            Ok(()) => {}
            Err(std::sync::mpsc::TrySendError::Full(_)) => {}
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => capture_control.stop(),
        }
        Ok(())
    }
}

/// Capture source selected in the GoLive picker.
#[derive(Clone, Debug, PartialEq)]
pub enum CaptureSource {
    /// Index into `Monitor::enumerate()` (resolved at capture start).
    Display(usize),
    /// Window title (resolved via `Window::from_name` at capture start).
    Window(String),
}

/// Enumerate monitors as (index, name, width, height) for the picker.
pub fn list_monitors() -> Vec<(usize, String, u32, u32)> {
    Monitor::enumerate()
        .map(|ms| {
            ms.iter()
                .enumerate()
                .map(|(i, m)| {
                    (
                        i,
                        m.name()
                            .unwrap_or_else(|_| format!("Display {}", i + 1)),
                        m.width().unwrap_or(0),
                        m.height().unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Start capturing the chosen source continuously on a background
/// thread. Frames arrive on the returned receiver until `stop` is set
/// (checked per frame) or the receiver is dropped.
pub fn start_capture_stream(
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    source: Option<CaptureSource>,
) -> std::sync::mpsc::Receiver<CapturedFrame> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<CapturedFrame>(8);
    std::thread::spawn(move || {
        let run_monitor = |tx, stop, display_index: Option<usize>| {
            let monitor = match display_index {
                Some(idx) => match Monitor::from_index(idx) {
                    Ok(m) => m,
                    Err(e) => {
                        screen_log(&format!(
                            "Monitor::from_index({idx}) failed ({e}); falling back to primary"
                        ));
                        match Monitor::primary() {
                            Ok(m) => m,
                            Err(e2) => {
                                screen_log(&format!("continuous Monitor::primary failed: {e2}"));
                                return;
                            }
                        }
                    }
                },
                None => match Monitor::primary() {
                    Ok(m) => m,
                    Err(e) => {
                        screen_log(&format!("continuous Monitor::primary failed: {e}"));
                        return;
                    }
                },
            };
            let settings = Settings::new(
                monitor,
                CursorCaptureSettings::Default,
                DrawBorderSettings::Default,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                (tx, stop),
            );
            match display_index {
                Some(idx) => screen_log(&format!("continuous capture starting (display {idx})")),
                None => screen_log("continuous capture starting (primary display)"),
            }
            match ContinuousCapture::start(settings) {
                Ok(()) => screen_log("continuous capture finished"),
                Err(e) => screen_log(&format!("continuous capture failed: {e}")),
            }
        };
        match &source {
            Some(CaptureSource::Window(title)) => {
                use windows_capture::window::Window as CaptureWindow;
                match CaptureWindow::from_name(title) {
                    Ok(window) => {
                        let settings = Settings::new(
                            window,
                            CursorCaptureSettings::Default,
                            DrawBorderSettings::Default,
                            SecondaryWindowSettings::Default,
                            MinimumUpdateIntervalSettings::Default,
                            DirtyRegionSettings::Default,
                            ColorFormat::Rgba8,
                            (tx, stop),
                        );
                        screen_log(&format!("continuous capture starting (window: {title})"));
                        match ContinuousCapture::start(settings) {
                            Ok(()) => screen_log("continuous capture finished"),
                            Err(e) => screen_log(&format!("continuous window capture failed: {e}")),
                        }
                    }
                    Err(e) => {
                        screen_log(&format!(
                            "window '{title}' not found ({e}); falling back to primary display"
                        ));
                        run_monitor(tx, stop, None);
                    }
                }
            }
            Some(CaptureSource::Display(idx)) => run_monitor(tx, stop, Some(*idx)),
            None => run_monitor(tx, stop, None),
        }
    });
    rx
}

/// Convert an RGBA8 frame to NV12 at the requested output size
/// (nearest-neighbor scale, BT.601 limited range, 2x2-averaged chroma).
pub fn rgba_to_nv12(rgba: &[u8], src_w: u32, src_h: u32, out_w: u32, out_h: u32) -> Vec<u8> {
    // Integer BT.601 limited-range conversion (matches the previous float
    // coefficients): Y=(66R+129G+25B)>>8+16, U=(-38R-75G+112B)>>8+128,
    // V=(112R-94G-18B)>>8+128. Fast path when src==out (the native case)
    // avoids per-pixel divisions entirely.
    let mut nv12 = vec![0u8; (out_w * out_h * 3 / 2) as usize];
    let (sw, sh) = (src_w as usize, src_h as usize);
    let (ow, oh) = (out_w as usize, out_h as usize);
    let native = src_w == out_w && src_h == out_h;

    #[inline]
    fn luma(r: u32, g: u32, b: u32) -> u8 {
        (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16).min(255) as u8
    }
    #[inline]
    fn chroma(r: u32, g: u32, b: u32) -> (u8, u8) {
        let u = (((-38i32 * r as i32 - 75 * g as i32 + 112 * b as i32 + 128) >> 8) + 128)
            .clamp(0, 255) as u8;
        let v = (((112i32 * r as i32 - 94 * g as i32 - 18 * b as i32 + 128) >> 8) + 128)
            .clamp(0, 255) as u8;
        (u, v)
    }

    if native {
        for y in 0..oh {
            let row = y * sw * 4;
            let yrow = y * ow;
            debug_assert!(row + sw * 4 <= rgba.len());
            for x in 0..ow {
                let i = row + x * 4;
                nv12[yrow + x] = luma(rgba[i] as u32, rgba[i + 1] as u32, rgba[i + 2] as u32);
            }
        }
        let uv_start = ow * oh;
        for y in (0..oh).step_by(2) {
            for x in (0..ow).step_by(2) {
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for dy in 0..2 {
                    if y + dy >= oh {
                        continue;
                    }
                    let row = (y + dy) * sw * 4;
                    for dx in 0..2 {
                        if x + dx >= ow {
                            continue;
                        }
                        let i = row + (x + dx) * 4;
                        r += rgba[i] as u32;
                        g += rgba[i + 1] as u32;
                        b += rgba[i + 2] as u32;
                    }
                }
                let (u, v) = chroma(r >> 2, g >> 2, b >> 2);
                let idx = uv_start + (y / 2) * ow + x;
                nv12[idx] = u;
                nv12[idx + 1] = v;
            }
        }
        return nv12;
    }

    // Scaled path: nearest-neighbor source lookup (integer math).
    for y in 0..oh {
        let sy = ((y as u64 * sh as u64) / oh as u64).min(sh as u64 - 1) as usize;
        let srow = sy * sw * 4;
        let yrow = y * ow;
        for x in 0..ow {
            let sx = ((x as u64 * sw as u64) / ow as u64).min(sw as u64 - 1) as usize;
            let i = srow + sx * 4;
            if i + 2 < rgba.len() {
                nv12[yrow + x] =
                    luma(rgba[i] as u32, rgba[i + 1] as u32, rgba[i + 2] as u32);
            }
        }
    }
    let uv_start = ow * oh;
    for y in (0..oh).step_by(2) {
        for x in (0..ow).step_by(2) {
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for dy in 0..2 {
                if y + dy >= oh {
                    continue;
                }
                let sy = (((y + dy) as u64 * sh as u64) / oh as u64).min(sh as u64 - 1) as usize;
                for dx in 0..2 {
                    if x + dx >= ow {
                        continue;
                    }
                    let sx = (((x + dx) as u64 * sw as u64) / ow as u64).min(sw as u64 - 1) as usize;
                    let i = (sy * sw + sx) * 4;
                    if i + 2 < rgba.len() {
                        r += rgba[i] as u32;
                        g += rgba[i + 1] as u32;
                        b += rgba[i + 2] as u32;
                    }
                }
            }
            let (u, v) = chroma(r >> 2, g >> 2, b >> 2);
            let idx = uv_start + (y / 2) * ow + x;
            nv12[idx] = u;
            nv12[idx + 1] = v;
        }
    }
    nv12
}

// ---- MediaFoundation H.264 encoder ----

use windows::Win32::Media::MediaFoundation::*;
use windows::core::GUID;

pub struct H264Encoder {
    transform: IMFTransform,
    width: u32,
    height: u32,
    out_sample: IMFSample,
    first_logged: bool,
    frame_duration_100ns: i64,
}

fn mf_err(context: &str, e: windows::core::Error) -> String {
    format!("{context}: {e} (0x{:08X})", e.code().0 as u32)
}

/// Initialise one encoder MFT (activate -> types -> streaming + output sample).
unsafe fn init_encoder(
    activate: &IMFActivate,
    width: u32,
    height: u32,
    fps: u32,
    bitrate_kbps: u32,
) -> Result<(IMFTransform, IMFSample, u32), String> {
    let transform: IMFTransform = activate
        .ActivateObject()
        .map_err(|e| mf_err("ActivateObject(IMFTransform)", e))?;

    let pack = |a: u32, b: u32| -> u64 { ((a as u64) << 32) | b as u64 };

    let in_type = MFCreateMediaType().map_err(|e| mf_err("MFCreateMediaType(in)", e))?;
    in_type
        .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
        .map_err(|e| mf_err("in major type", e))?;
    in_type
        .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
        .map_err(|e| mf_err("in subtype NV12", e))?;
    in_type
        .SetUINT32(&MF_MT_INTERLACE_MODE, 2) // MFInterlaceProgressive
        .map_err(|e| mf_err("in interlace", e))?;
    in_type
        .SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
        .map_err(|e| mf_err("in frame size", e))?;
    in_type
        .SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))
        .map_err(|e| mf_err("in frame rate", e))?;
    in_type
        .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
        .map_err(|e| mf_err("in pixel aspect", e))?;
    in_type
        .SetUINT32(&MF_MT_DEFAULT_STRIDE, width)
        .map_err(|e| mf_err("in stride", e))?;
    let out_type =
        MFCreateMediaType().map_err(|e| mf_err("MFCreateMediaType(out)", e))?;
    out_type
        .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
        .map_err(|e| mf_err("out major type", e))?;
    out_type
        .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
        .map_err(|e| mf_err("out subtype H264", e))?;
    out_type
        .SetUINT32(&MF_MT_INTERLACE_MODE, 2)
        .map_err(|e| mf_err("out interlace", e))?;
    out_type
        .SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
        .map_err(|e| mf_err("out frame size", e))?;
    out_type
        .SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))
        .map_err(|e| mf_err("out frame rate", e))?;
    if bitrate_kbps > 0 {
        out_type
            .SetUINT32(&MF_MT_AVG_BITRATE, bitrate_kbps * 1000)
            .map_err(|e| mf_err("out avg bitrate", e))?;
    }
    out_type
        .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
        .map_err(|e| mf_err("out pixel aspect", e))?;
    // Ask for High profile at level 5.2 with a keyframe at least
    // every ~2s. The default (no profile attr) made this MFT emit
    // Main profile, and Chrome's negotiated variant for a Main
    // offer was level 3.1 — decoders dropped the 1440p stream as
    // over-level (black video despite a connected PC).
    let _ = out_type.SetUINT32(&MF_MT_VIDEO_PROFILE, 100);
    let _ = out_type.SetUINT32(&MF_MT_VIDEO_LEVEL, 52);
    let _ = out_type.SetUINT32(
        &MF_MT_MAX_KEYFRAME_SPACING,
        fps.max(1).saturating_mul(2),
    );
    // Some MFTs (incl. this machine's) reject SetInputType before an
    // output type exists (0xC00D6D60) — set output first.
    if let Err(e) = transform.SetOutputType(0, &out_type, 0) {
        screen_log(&format!(
            "SetOutputType with profile attrs failed ({e}); retrying plain"
        ));
        let plain =
            MFCreateMediaType().map_err(|e| mf_err("MFCreateMediaType(out2)", e))?;
        plain
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| mf_err("out2 major type", e))?;
        plain
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
            .map_err(|e| mf_err("out2 subtype H264", e))?;
        plain
            .SetUINT32(&MF_MT_INTERLACE_MODE, 2)
            .map_err(|e| mf_err("out2 interlace", e))?;
        plain
            .SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
            .map_err(|e| mf_err("out2 frame size", e))?;
        plain
            .SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))
            .map_err(|e| mf_err("out2 frame rate", e))?;
        if bitrate_kbps > 0 {
            plain
                .SetUINT32(&MF_MT_AVG_BITRATE, bitrate_kbps * 1000)
                .map_err(|e| mf_err("out2 avg bitrate", e))?;
        }
        plain
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
            .map_err(|e| mf_err("out2 pixel aspect", e))?;
        transform
            .SetOutputType(0, &plain, 0)
            .map_err(|e| mf_err("SetOutputType(H264) retry", e))?;
    }
    transform
        .SetInputType(0, &in_type, 0)
        .map_err(|e| mf_err("SetInputType(NV12)", e))?;

    let info = transform
        .GetOutputStreamInfo(0)
        .map_err(|e| mf_err("GetOutputStreamInfo", e))?;

    transform
        .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
        .map_err(|e| mf_err("ProcessMessage(BEGIN_STREAMING)", e))?;

    let out_sample = MFCreateSample().map_err(|e| mf_err("MFCreateSample(out)", e))?;
    let out_buffer = MFCreateMemoryBuffer(info.cbSize.max(1024))
        .map_err(|e| mf_err("MFCreateMemoryBuffer(out)", e))?;
    out_sample
        .AddBuffer(&out_buffer)
        .map_err(|e| mf_err("out AddBuffer", e))?;

    screen_log(&format!(
        "H264 encoder ready {width}x{height} out_buffer={} bytes",
        info.cbSize
    ));
    Ok((transform, out_sample, info.cbSize))
}

impl H264Encoder {
    pub fn new(width: u32, height: u32, fps: u32, bitrate_kbps: u32) -> Result<Self, String> {
        Self::new_with_preference(width, height, fps, bitrate_kbps, "auto")
    }

    /// Create an encoder trying candidates in preference order
    /// (hardware first for "auto"/"hardware", software for "software";
    /// async MFTs skipped this phase), falling through on init failure.
    pub fn new_with_preference(
        width: u32,
        height: u32,
        fps: u32,
        bitrate_kbps: u32,
        preference: &str,
    ) -> Result<Self, String> {
        unsafe {
            MFStartup(MF_VERSION, 0).map_err(|e| mf_err("MFStartup", e))?;

            let candidates = crate::services::encoder_probe::enumerate_encoders();
            if candidates.is_empty() {
                return Err("no H.264 encoder MFT found on this system".to_string());
            }
            let infos: Vec<crate::services::encoder_probe::EncoderCandidate> =
                candidates.iter().map(|(_, c)| c.clone()).collect();
            let order =
                crate::services::encoder_probe::order_candidates(&infos, preference);
            let mut last_err = String::new();
            for &idx in &order {
                let (activate, cand) = &candidates[idx];
                if cand.async_mft {
                    screen_log(&format!("skipping async encoder {}", cand.name));
                    continue;
                }
                match init_encoder(activate, width, height, fps, bitrate_kbps) {
                    Ok((transform, out_sample, _cb_size)) => {
                        screen_log(&format!(
                            "using encoder: {} ({})",
                            cand.name,
                            if cand.hardware { "hw" } else { "sw" }
                        ));
                        return Ok(Self {
                            transform,
                            width,
                            height,
                            out_sample,
                            first_logged: false,
                            frame_duration_100ns: 10_000_000 / fps.max(1) as i64,
                        });
                    }
                    Err(e) => {
                        screen_log(&format!(
                            "encoder {} init failed ({e}); trying next",
                            cand.name
                        ));
                        last_err = e;
                    }
                }
            }
            return Err(format!("no usable H.264 encoder MFT ({last_err})"));
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Encode one NV12 frame; returns any completed access units
    /// (Annex B byte strings) produced by the encoder.
    pub fn encode(&mut self, nv12: &[u8], time_100ns: i64) -> Result<Vec<Vec<u8>>, String> {
        unsafe {
            let sample = MFCreateSample().map_err(|e| mf_err("MFCreateSample(in)", e))?;
            let buffer = MFCreateMemoryBuffer(nv12.len() as u32)
                .map_err(|e| mf_err("MFCreateMemoryBuffer(in)", e))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buffer
                .Lock(&mut ptr, None, None)
                .map_err(|e| mf_err("in buffer Lock", e))?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, nv12.len());
            let _ = buffer.Unlock();
            buffer
                .SetCurrentLength(nv12.len() as u32)
                .map_err(|e| mf_err("in SetCurrentLength", e))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| mf_err("in AddBuffer", e))?;
            sample
                .SetSampleTime(time_100ns)
                .map_err(|e| mf_err("SetSampleTime", e))?;
            sample
                .SetSampleDuration(self.frame_duration_100ns)
                .map_err(|e| mf_err("SetSampleDuration", e))?;

            match self.transform.ProcessInput(0, &sample, 0) {
                Ok(()) => {}
                Err(e) => {
                    let mut outputs = self.drain()?;
                    if e.code() == windows::core::HRESULT(0xC00D36B5u32 as i32) {
                        // MF_E_NOTACCEPTING: drained above, retry once.
                        self.transform
                            .ProcessInput(0, &sample, 0)
                            .map_err(|e2| mf_err("ProcessInput retry", e2))?;
                    } else {
                        return Err(mf_err("ProcessInput", e));
                    }
                    outputs.extend(self.drain()?);
                    return Ok(outputs);
                }
            }
            self.drain()
        }
    }

    fn drain(&mut self) -> Result<Vec<Vec<u8>>, String> {
        unsafe {
        let mut outputs: Vec<Vec<u8>> = Vec::new();
        loop {
            // Reset current length on the reusable output buffer.
            let contiguous = self
                .out_sample
                .ConvertToContiguousBuffer()
                .map_err(|e| mf_err("out ConvertToContiguousBuffer(reset)", e))?;
            contiguous
                .SetCurrentLength(0)
                .map_err(|e| mf_err("out SetCurrentLength(0)", e))?;

            let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: std::mem::ManuallyDrop::new(Some(self.out_sample.clone())),
                dwStatus: 0,
                pEvents: std::mem::ManuallyDrop::new(None),
            }];
            let mut status: u32 = 0;
            let result = self.transform.ProcessOutput(0, &mut buffers, &mut status);
            // Release our clone of the sample (MFT does not retain it).
            let taken = std::mem::replace(
                &mut buffers[0].pSample,
                std::mem::ManuallyDrop::new(None),
            );
            drop(std::mem::ManuallyDrop::into_inner(taken));
            match result {
                Ok(()) => {
                    // S_OK means a sample WAS produced into out_sample.
                    // dwStatus bit0 (MFT_OUTPUT_DATA_BUFFER_INCOMPLETE) means
                    // more output is already queued; status==0 is a complete
                    // sample. (Previously inverted: complete samples were
                    // discarded and the encoder appeared to emit nothing.)
                    let incomplete = status & 1 != 0;
                    let buffer = match self.out_sample.ConvertToContiguousBuffer() {
                        Ok(b) => b,
                        Err(e) => return Err(mf_err("out ConvertToContiguousBuffer", e)),
                    };
                    let len = buffer
                        .GetCurrentLength()
                        .map_err(|e| mf_err("out GetCurrentLength", e))? as usize;
                    let mut ptr: *mut u8 = std::ptr::null_mut();
                    buffer
                        .Lock(&mut ptr, None, None)
                        .map_err(|e| mf_err("out Lock", e))?;
                    let data = std::slice::from_raw_parts(ptr, len).to_vec();
                    let _ = buffer.Unlock();
                    if !self.first_logged && !data.is_empty() {
                        self.first_logged = true;
                        screen_log(&format!(
                            "H264 first access unit {} bytes ({}x{})",
                            data.len(),
                            self.width,
                            self.height
                        ));
                    }
                    if !data.is_empty() {
                        outputs.push(data);
                    }
                    if !incomplete {
                        break;
                    }
                    // Incomplete: loop again for queued output.
                }
                Err(e) => {
                    if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                        break;
                    }
                    return Err(mf_err("ProcessOutput", e));
                }
            }
        }
        Ok(outputs)
        }
    }
}

/// Nearest-neighbor downscale of an RGBA8 frame to `out_w` width
/// (height keeps aspect). Used for the cheap own-share preview.
pub fn downscale_rgba_nearest(rgba: &[u8], width: u32, height: u32, out_w: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let ow = (out_w as usize).min(w).max(2);
    let oh = ((h * ow / w.max(1)) as u32).max(2) as usize;
    let mut out = vec![0u8; ow * oh * 4];
    for y in 0..oh {
        let sy = (y * h / oh).min(h - 1);
        for x in 0..ow {
            let sx = (x * w / ow).min(w - 1);
            let si = (sy * w + sx) * 4;
            let di = (y * ow + x) * 4;
            if si + 3 < rgba.len() {
                out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
            }
        }
    }
    out
}

/// Shared NV12 -> RGBA8 conversion core (BT.601 limited, fixed-point
/// integer math — roughly 2-3x faster than the f32 loop and autovectorizes).
/// Samples the source planes nearest-neighbor into an ow x oh frame.
fn nv12_convert(nv12: &[u8], width: u32, height: u32, ow: usize, oh: usize) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut rgba = vec![0u8; ow * oh * 4];
    let uv_start = w * h;
    let clamp = |v: i32| ((v + 128) >> 8).clamp(0, 255) as u8;
    for y in 0..oh {
        let sy = (y * h / oh).min(h - 1);
        let uv_row = uv_start + (sy / 2) * w;
        for x in 0..ow {
            let sx = (x * w / ow).min(w - 1);
            let yy = nv12[sy * w + sx] as i32 - 16;
            let uv_idx = uv_row + (sx & !1);
            let u = nv12.get(uv_idx).copied().unwrap_or(128) as i32 - 128;
            let v = nv12.get(uv_idx + 1).copied().unwrap_or(128) as i32 - 128;
            let t = yy * 298;
            let i = (y * ow + x) * 4;
            rgba[i] = clamp(t + 409 * v);
            rgba[i + 1] = clamp(t - 100 * u - 208 * v);
            rgba[i + 2] = clamp(t + 516 * u);
            rgba[i + 3] = 255;
        }
    }
    rgba
}

/// NV12 -> RGBA8 capped at `max_w` output width (nearest-neighbor sample of
/// the source planes). Returns (rgba, out_w, out_h).
pub fn nv12_to_rgba_scaled(
    nv12: &[u8],
    width: u32,
    height: u32,
    max_w: u32,
) -> (Vec<u8>, u32, u32) {
    if width <= max_w {
        return (nv12_convert(nv12, width, height, width as usize, height as usize), width, height);
    }
    let ow = (max_w as usize) & !1;
    let oh = ((((height as usize) * ow / width as usize) as u32) & !1).max(2) as usize;
    let rgba = nv12_convert(nv12, width, height, ow, oh);
    (rgba, ow as u32, oh as u32)
}

/// Convert NV12 (BT.601 limited) to tightly packed RGBA8.
pub fn nv12_to_rgba(nv12: &[u8], width: u32, height: u32) -> Vec<u8> {
    nv12_convert(nv12, width, height, width as usize, height as usize)
}

pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// MediaFoundation H.264 decoder (Annex B access units in, NV12 out).
pub struct H264Decoder {
    transform: IMFTransform,
    output_configured: bool,
    out_sample: Option<IMFSample>,
    width: u32,
    height: u32,
}

impl H264Decoder {
    pub fn new() -> Result<Self, String> {
        unsafe {
            MFStartup(MF_VERSION, 0).map_err(|e| mf_err("MFStartup(decoder)", e))?;
            let input_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let output_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_NV12,
            };
            let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count: u32 = 0;
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_DECODER,
                MFT_ENUM_FLAG_SORTANDFILTER_APPROVED_ONLY,
                Some(&input_info),
                Some(&output_info),
                &mut activates,
                &mut count,
            )
            .map_err(|e| mf_err("MFTEnumEx(H264 decoder)", e))?;
            if count == 0 || activates.is_null() {
                return Err("no H.264 decoder MFT found on this system".to_string());
            }
            let activate: IMFActivate = (*activates)
                .clone()
                .ok_or_else(|| "decoder activate is null".to_string())?;
            windows::Win32::System::Com::CoTaskMemFree(Some(activates as *const core::ffi::c_void));
            let transform: IMFTransform = activate
                .ActivateObject()
                .map_err(|e| mf_err("ActivateObject(decoder)", e))?;

            let in_type = MFCreateMediaType().map_err(|e| mf_err("MFCreateMediaType(dec-in)", e))?;
            in_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| mf_err("dec-in major", e))?;
            in_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| mf_err("dec-in subtype", e))?;
            transform
                .SetInputType(0, &in_type, 0)
                .map_err(|e| mf_err("decoder SetInputType(H264)", e))?;
            screen_log(&format!("H264 decoder ready ({count} enumerated)"));
            Ok(Self {
                transform,
                output_configured: false,
                out_sample: None,
                width: 0,
                height: 0,
            })
        }
    }

    fn configure_output(&mut self) -> Result<(), String> {
        unsafe {
            // Find an NV12 output type the decoder offers.
            let mut index = 0u32;
            loop {
                let media_type = match self.transform.GetOutputAvailableType(0, index) {
                    Ok(t) => t,
                    Err(e) => {
                        return Err(mf_err(
                            &format!("GetOutputAvailableType({index})"),
                            e,
                        ))
                    }
                };
                let subtype = media_type
                    .GetGUID(&MF_MT_SUBTYPE)
                    .map_err(|e| mf_err("out subtype", e))?;
                if subtype == MFVideoFormat_NV12 {
                    let packed = media_type
                        .GetUINT64(&MF_MT_FRAME_SIZE)
                        .map_err(|e| mf_err("out frame size", e))?;
                    self.width = (packed >> 32) as u32;
                    self.height = (packed & 0xFFFF_FFFF) as u32;
                    self.transform
                        .SetOutputType(0, &media_type, 0)
                        .map_err(|e| mf_err("decoder SetOutputType(NV12)", e))?;
                    let info = self
                        .transform
                        .GetOutputStreamInfo(0)
                        .map_err(|e| mf_err("decoder GetOutputStreamInfo", e))?;
                    let sample =
                        MFCreateSample().map_err(|e| mf_err("MFCreateSample(dec-out)", e))?;
                    let buffer = MFCreateMemoryBuffer(info.cbSize.max(1024))
                        .map_err(|e| mf_err("MFCreateMemoryBuffer(dec-out)", e))?;
                    sample
                        .AddBuffer(&buffer)
                        .map_err(|e| mf_err("dec-out AddBuffer", e))?;
                    self.out_sample = Some(sample);
                    self.transform
                        .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                        .map_err(|e| mf_err("decoder BEGIN_STREAMING", e))?;
                    self.output_configured = true;
                    screen_log(&format!(
                        "H264 decoder output {}x{} buffer={}",
                        self.width, self.height, info.cbSize
                    ));
                    return Ok(());
                }
                index += 1;
                if index > 16 {
                    return Err("decoder offers no NV12 output type".to_string());
                }
            }
        }
    }

    /// Feed one Annex B access unit; returns any decoded frames.
    pub fn decode(&mut self, au: &[u8]) -> Result<Vec<DecodedFrame>, String> {
        unsafe {
            let sample = MFCreateSample().map_err(|e| mf_err("MFCreateSample(dec-in)", e))?;
            let buffer = MFCreateMemoryBuffer(au.len() as u32)
                .map_err(|e| mf_err("MFCreateMemoryBuffer(dec-in)", e))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buffer
                .Lock(&mut ptr, None, None)
                .map_err(|e| mf_err("dec-in Lock", e))?;
            std::ptr::copy_nonoverlapping(au.as_ptr(), ptr, au.len());
            let _ = buffer.Unlock();
            buffer
                .SetCurrentLength(au.len() as u32)
                .map_err(|e| mf_err("dec-in SetCurrentLength", e))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| mf_err("dec-in AddBuffer", e))?;
            sample.SetSampleTime(0).map_err(|e| mf_err("dec SetSampleTime", e))?;
            sample
                .SetSampleDuration(333_333)
                .map_err(|e| mf_err("dec SetSampleDuration", e))?;

            match self.transform.ProcessInput(0, &sample, 0) {
                Ok(()) => {}
                Err(e)
                    if e.code() == windows::core::HRESULT(0xC00D36B5u32 as i32)
                        || e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT =>
                {
                    // Need to drain/configure first; fall through to output.
                    let _ = e;
                }
                Err(e) => return Err(mf_err("decoder ProcessInput", e)),
            }

            if !self.output_configured {
                // SPS/PPS may be needed before the decoder can offer types.
                match self.configure_output() {
                    Ok(()) => {}
                    Err(e) => {
                        screen_log(&format!("decoder output not ready yet: {e}"));
                        return Ok(Vec::new());
                    }
                }
            }
            self.drain()
        }
    }

    fn drain(&mut self) -> Result<Vec<DecodedFrame>, String> {
        unsafe {
            let mut frames = Vec::new();
            let Some(out_sample) = self.out_sample.clone() else {
                return Ok(frames);
            };
            loop {
                let contiguous = out_sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| mf_err("dec-out ConvertToContiguousBuffer(reset)", e))?;
                contiguous
                    .SetCurrentLength(0)
                    .map_err(|e| mf_err("dec-out SetCurrentLength(0)", e))?;
                let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(Some(out_sample.clone())),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status: u32 = 0;
                let result = self.transform.ProcessOutput(0, &mut buffers, &mut status);
                let taken = std::mem::replace(
                    &mut buffers[0].pSample,
                    std::mem::ManuallyDrop::new(None),
                );
                drop(std::mem::ManuallyDrop::into_inner(taken));
                match result {
                    Ok(()) => {
                        // S_OK = a frame was produced. Bit0 (INCOMPLETE)
                        // means more frames are queued; status==0 is one
                        // complete frame. (Previously inverted, discarding
                        // every decoded frame.)
                        let incomplete = status & 1 != 0;
                        if status & 256 != 0 {
                            // Format change: reconfigure output type.
                            if let Err(e) = self.reconfigure_output() {
                                return Err(e);
                            }
                            break;
                        }
                        if self.width == 0 || self.height == 0 {
                            break;
                        }
                        let buffer = out_sample
                            .ConvertToContiguousBuffer()
                            .map_err(|e| mf_err("dec-out ConvertToContiguousBuffer", e))?;
                        let len = buffer
                            .GetCurrentLength()
                            .map_err(|e| mf_err("dec-out GetCurrentLength", e))? as usize;
                        let mut ptr: *mut u8 = std::ptr::null_mut();
                        buffer
                            .Lock(&mut ptr, None, None)
                            .map_err(|e| mf_err("dec-out Lock", e))?;
                        let nv12 = std::slice::from_raw_parts(ptr, len).to_vec();
                        let _ = buffer.Unlock();
                        let expected = (self.width * self.height * 3 / 2) as usize;
                        if nv12.len() < expected {
                            screen_log(&format!(
                                "decoder frame short: {} < {expected}",
                                nv12.len()
                            ));
                            break;
                        }
                        let (rgba, fw, fh) =
                            nv12_to_rgba_scaled(&nv12, self.width, self.height, 2560);
                        frames.push(DecodedFrame {
                            width: fw,
                            height: fh,
                            rgba,
                        });
                        if !incomplete {
                            break;
                        }
                    }
                    Err(e) => {
                        if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                            break;
                        }
                        if e.code() == windows::core::HRESULT(0xC00D6D61u32 as i32) {
                            // MF_E_STREAM_CHANGED: renegotiate the output
                            // type from the stream. Break: the next decode()
                            // re-drains with the freshly configured sample.
                            self.reconfigure_output()?;
                            break;
                        }
                        return Err(mf_err("decoder ProcessOutput", e));
                    }
                }
            }
            Ok(frames)
        }
    }

    fn reconfigure_output(&mut self) -> Result<(), String> {
        self.output_configured = false;
        self.out_sample = None;
        self.width = 0;
        self.height = 0;
        self.configure_output()
    }
}

impl Drop for H264Decoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = MFShutdown();
        }
    }
}

#[cfg(test)]
mod encoder_tests {
    use super::*;

    fn nal_types(data: &[u8]) -> Vec<u8> {
        let mut types = Vec::new();
        let mut i = 0;
        while i + 3 < data.len() {
            let sc = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
                3
            } else if i + 4 <= data.len()
                && data[i] == 0
                && data[i + 1] == 0
                && data[i + 2] == 0
                && data[i + 3] == 1
            {
                4
            } else {
                i += 1;
                continue;
            };
            if i + sc < data.len() {
                types.push(data[i + sc] & 0x1F);
            }
            i += sc + 1;
        }
        types
    }

    fn gray_nv12(w: u32, h: u32) -> Vec<u8> {
        let mut nv12 = vec![128u8; (w * h * 3 / 2) as usize];
        for i in 0..(w * h) as usize {
            nv12[i] = 90;
        }
        nv12
    }

    #[test]
    fn encoder_emits_sps_pps_before_idr() {
        let (w, h) = (320u32, 240u32);
        let mut enc = H264Encoder::new(w, h, 30, 2000).expect("encoder create");
        let nv12 = gray_nv12(w, h);
        let mut all: Vec<Vec<u8>> = Vec::new();
        // MF encoders buffer ~17 frames before first output; feed 60.
        for f in 0..60 {
            all.extend(enc.encode(&nv12, f * 333_333).expect("encode"));
        }
        assert!(!all.is_empty(), "encoder produced no output in 60 frames");
        let all_types: Vec<u8> = nal_types(&all.concat());
        assert!(
            all_types.contains(&7) && all_types.contains(&8) && all_types.contains(&5),
            "missing SPS/PPS/IDR in encoder output, NAL types: {all_types:?}"
        );
    }

    #[test]
    fn encoder_decoder_round_trip() {
        let (w, h) = (320u32, 240u32);
        let mut enc = H264Encoder::new(w, h, 30, 2000).expect("encoder create");
        let mut dec = H264Decoder::new().expect("decoder create");
        let nv12 = gray_nv12(w, h);
        let mut decoded_any = false;
        for f in 0..60 {
            for au in enc.encode(&nv12, f * 333_333).expect("encode") {
                let frames = dec.decode(&au).expect("decode");
                if !frames.is_empty() {
                    decoded_any = true;
                }
            }
        }
        assert!(decoded_any, "decoder produced no frames from encoder output");
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = MFShutdown();
        }
    }
}


/// WASAPI loopback capture of the default render endpoint: system audio
/// the user hears, re-emitted as stereo f32 frames at 48 kHz sliced into
/// 20 ms chunks (1920 samples). Used to send system audio alongside a
/// screen share (direct WebRTC peers only; the relay carries video only).
pub fn start_loopback_capture(
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> std::sync::mpsc::Receiver<Vec<f32>> {
    use std::collections::VecDeque;
    use std::sync::atomic::Ordering;
    let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<f32>>(64);
    std::thread::spawn(move || {
        use windows::Win32::Media::Audio::*;
        use windows::Win32::System::Com::*;

        #[derive(Clone, Copy, Debug, PartialEq)]
        enum SampleKind {
            Float32,
            Float64,
            Pcm16,
            Pcm32,
            Pcm24,
        }

        unsafe fn run(
            stop: &std::sync::atomic::AtomicBool,
            tx: &std::sync::mpsc::SyncSender<Vec<f32>>,
        ) -> Result<(), String> {
            // CLSID_MMDeviceEnumerator {BCDE0395-E52F-467C-8E3D-C4579291692E}
            let clsid = windows::core::GUID {
                data1: 0xBCDE0395,
                data2: 0xE52F,
                data3: 0x467C,
                data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
            };
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            let com_ok = hr.is_ok();
            let result: Result<(), String> = (|| {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&clsid, None, CLSCTX_ALL)
                        .map_err(|e| format!("CoCreateInstance MMDeviceEnumerator: {e}"))?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))?;
                let client: IAudioClient = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|e| format!("Activate IAudioClient: {e}"))?;
                let mixfmt = client
                    .GetMixFormat()
                    .map_err(|e| format!("GetMixFormat: {e}"))?;
                let (channels, rate, kind) = {
                    let tag = (*mixfmt).wFormatTag;
                    let ch = (*mixfmt).nChannels as usize;
                    let r = (*mixfmt).nSamplesPerSec;
                    let bits = (*mixfmt).wBitsPerSample;
                    let kind = if tag == 0xFFFE && (*mixfmt).cbSize >= 22 {
                        // WAVE_FORMAT_EXTENSIBLE: SubFormat GUID at offset 24.
                        let sub = std::ptr::read_unaligned(
                            mixfmt.add(24) as *const windows::core::GUID
                        );
                        match sub.data1 {
                            3 => SampleKind::Float32,
                            _ => match bits {
                                32 => SampleKind::Float64,
                                24 => SampleKind::Pcm24,
                                _ => SampleKind::Pcm16,
                            },
                        }
                    } else {
                        match (tag, bits) {
                            (3, 32) => SampleKind::Float32,
                            (3, 64) => SampleKind::Float64,
                            (_, 32) => SampleKind::Pcm32,
                            (_, 24) => SampleKind::Pcm24,
                            _ => SampleKind::Pcm16,
                        }
                    };
                    (ch.max(1), r.max(1), kind)
                };
                let init = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    1_000_000,
                    0,
                    mixfmt,
                    None,
                );
                CoTaskMemFree(Some(mixfmt as *const std::ffi::c_void));
                init.map_err(|e| format!("IAudioClient::Initialize(loopback): {e}"))?;
                let capture: IAudioCaptureClient = client
                    .GetService()
                    .map_err(|e| format!("GetService IAudioCaptureClient: {e}"))?;
                client
                    .Start()
                    .map_err(|e| format!("IAudioClient::Start: {e}"))?;
                screen_log(&format!(
                    "loopback capture starting rate={rate} channels={channels} kind={kind:?}"
                ));

                let bytes_per_sample = match kind {
                    SampleKind::Float32 | SampleKind::Pcm32 => 4usize,
                    SampleKind::Float64 => 8,
                    SampleKind::Pcm24 => 3,
                    SampleKind::Pcm16 => 2,
                };
                let frame_bytes = channels * bytes_per_sample;
                let mut pending: VecDeque<(f32, f32)> = VecDeque::new();
                let mut outbuf: Vec<f32> = Vec::with_capacity(1920);
                let step = rate as f64 / 48_000.0;
                let mut pos: f64 = 0.0;
                let mut packets: u64 = 0;
                let mut first_packet = true;

                let sample_at = |raw: &[u8], idx: usize| -> f32 {
                    let o = idx * bytes_per_sample;
                    match kind {
                        SampleKind::Float32 => f32::from_le_bytes([
                            raw[o],
                            raw[o + 1],
                            raw[o + 2],
                            raw[o + 3],
                        ]),
                        SampleKind::Float64 => f64::from_le_bytes([
                            raw[o],
                            raw[o + 1],
                            raw[o + 2],
                            raw[o + 3],
                            raw[o + 4],
                            raw[o + 5],
                            raw[o + 6],
                            raw[o + 7],
                        ]) as f32,
                        SampleKind::Pcm16 => {
                            i16::from_le_bytes([raw[o], raw[o + 1]]) as f32 / 32768.0
                        }
                        SampleKind::Pcm32 => {
                            i32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]])
                                as f32
                                / 2147483648.0
                        }
                        SampleKind::Pcm24 => {
                            let v = (raw[o] as i32)
                                | ((raw[o + 1] as i32) << 8)
                                | ((raw[o + 2] as i32) << 16);
                            let v = if v & 0x800000 != 0 { v - 0x1000000 } else { v };
                            v as f32 / 8388608.0
                        }
                    }
                };

                while !stop.load(Ordering::Relaxed) {
                    let packet_frames = match capture.GetNextPacketSize() {
                        Ok(n) => n as usize,
                        Err(_) => {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                            continue;
                        }
                    };
                    if packet_frames == 0 {
                        std::thread::sleep(std::time::Duration::from_millis(3));
                        continue;
                    }
                    let mut data_ptr: *mut u8 = std::ptr::null_mut();
                    let mut frames_to_read: u32 = 0;
                    let mut flags: u32 = 0;
                    if capture
                        .GetBuffer(
                            &mut data_ptr,
                            &mut frames_to_read,
                            &mut flags,
                            None,
                            None,
                        )
                        .is_err()
                    {
                        continue;
                    }
                    let frames = frames_to_read as usize;
                    if first_packet {
                        first_packet = false;
                        screen_log(&format!(
                            "loopback first packet frames={frames} silent={}",
                            flags & 2 != 0
                        ));
                    }
                    let silent = flags & 2 != 0; // AUDCLNT_BUFFERFLAGS_SILENT
                    if !data_ptr.is_null() && frames > 0 {
                        let raw = std::slice::from_raw_parts(
                            data_ptr,
                            frames * frame_bytes,
                        );
                        for f in 0..frames {
                            if silent {
                                pending.push_back((0.0, 0.0));
                            } else {
                                let base = f * channels;
                                let l = sample_at(raw, base);
                                let r = if channels >= 2 {
                                    sample_at(raw, base + 1)
                                } else {
                                    l
                                };
                                pending.push_back((l, r));
                            }
                        }
                    }
                    let _ = capture.ReleaseBuffer(frames_to_read);
                    packets += 1;
                    if packets % 250 == 0 {
                        screen_log(&format!("loopback packets={packets}"));
                    }

                    // Resample (linear) to 48 kHz stereo, slice 20 ms frames.
                    let mut send_failed = false;
                    while (pos as usize + 1) < pending.len() {
                        let i = pos as usize;
                        let frac = (pos - i as f64) as f32;
                        let (l0, r0) = pending[i];
                        let (l1, r1) = pending[i + 1];
                        outbuf.push(l0 + (l1 - l0) * frac);
                        outbuf.push(r0 + (r1 - r0) * frac);
                        pos += step;
                        if outbuf.len() >= 1920 {
                            let chunk: Vec<f32> = outbuf.drain(..1920).collect();
                            if tx.send(chunk).is_err() {
                                send_failed = true;
                                break;
                            }
                        }
                    }
                    if send_failed {
                        break;
                    }
                    let drop_n = pos as usize;
                    if drop_n > 0 {
                        pending.drain(..drop_n.min(pending.len()));
                        pos -= drop_n as f64;
                    }
                    // Bound the backlog if the consumer stalls.
                    if pending.len() > 48_000 * 2 {
                        pending.clear();
                        pos = 0.0;
                    }
                }
                let _ = client.Stop();
                Ok(())
            })();
            if com_ok {
                CoUninitialize();
            }
            result
        }

        match unsafe { run(&stop, &tx) } {
            Ok(()) => screen_log("loopback capture stopped"),
            Err(e) => screen_log(&format!("loopback capture failed: {e}")),
        }
    });
    rx
}
