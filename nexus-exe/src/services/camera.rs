//! Webcam capture via nokhwa (Phoenix §3.4b): enumerate devices, capture
//! 720p30 RGB frames on a dedicated thread, hand `CapturedFrame`s (RGBA8)
//! to the shared screen encode machinery. Mirror flip happens here in the
//! RGB->RGBA conversion (cheap per-row reversal at 720p).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nokhwa::utils::{CameraFormat, FrameFormat, RequestedFormat, RequestedFormatType};
use nokhwa::Camera;

use crate::services::screen::{CapturedFrame, screen_log};

/// List webcams as (position, display name) for the settings dropdown.
pub fn list_cameras() -> Vec<(usize, String)> {
    let Some(backend) = nokhwa::native_api_backend() else {
        return Vec::new();
    };
    match nokhwa::query(backend) {
        Ok(infos) => infos
            .iter()
            .enumerate()
            .map(|(i, info)| (i, info.human_name().to_string()))
            .collect(),
        Err(e) => {
            screen_log(&format!("camera query failed: {e}"));
            Vec::new()
        }
    }
}

/// Start capturing a camera on a background thread. `device_name` empty =
/// first camera. Frames drop-on-full (real-time policy, same as screen).
#[allow(clippy::too_many_arguments)]
pub fn start_camera_stream(
    stop: Arc<AtomicBool>,
    device_name: String,
    mirror: bool,
    width: u32,
    height: u32,
    fps: u32,
) -> std::sync::mpsc::Receiver<CapturedFrame> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<CapturedFrame>(8);
    std::thread::spawn(move || {
        let Some(backend) = nokhwa::native_api_backend() else {
            screen_log("camera: no native backend available");
            return;
        };
        let infos = match nokhwa::query(backend) {
            Ok(infos) => infos,
            Err(e) => {
                screen_log(&format!("camera query failed: {e}"));
                return;
            }
        };
        if infos.is_empty() {
            screen_log("camera: no cameras found");
            return;
        }
        let info = if device_name.is_empty() {
            &infos[0]
        } else {
            infos
                .iter()
                .find(|i| i.human_name() == device_name)
                .unwrap_or(&infos[0])
        };
        screen_log(&format!("camera starting: {}", info.human_name()));
        let format = RequestedFormat::new::<nokhwa::pixel_format::RgbFormat>(
            RequestedFormatType::Closest(CameraFormat::new_from(
                width.max(16),
                height.max(16),
                FrameFormat::MJPEG,
                fps.max(1),
            )),
        );
        let mut camera = match Camera::new(info.index().clone(), format) {
            Ok(c) => c,
            Err(e) => {
                screen_log(&format!("camera open failed: {e}"));
                return;
            }
        };
        if let Err(e) = camera.open_stream() {
            screen_log(&format!("camera open_stream failed: {e}"));
            return;
        }
        while !stop.load(Ordering::Relaxed) {
            match camera.frame() {
                Ok(buf) => {
                    let res = buf.resolution();
                    let (w, h) = (res.width_x, res.height_y);
                    if w == 0 || h == 0 {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    let rgb = match buf.decode_image::<nokhwa::pixel_format::RgbFormat>() {
                        Ok(img) => img.into_raw(),
                        Err(e) => {
                            screen_log(&format!("camera decode failed: {e}"));
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                    };
                    let rgba = rgb_to_rgba(&rgb, w as usize, h as usize, mirror);
                    let frame = CapturedFrame {
                        width: w,
                        height: h,
                        rgba,
                    };
                    // Drop-on-full (real-time policy); exit if receiver gone.
                    if matches!(
                        tx.try_send(frame),
                        Err(std::sync::mpsc::TrySendError::Disconnected(_))
                    ) {
                        break;
                    }
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        screen_log("camera capture stopped");
    });
    rx
}

fn rgb_to_rgba(rgb: &[u8], w: usize, h: usize, mirror: bool) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let sx = if mirror { w - 1 - x } else { x };
            let si = (y * w + sx) * 3;
            let di = (y * w + x) * 4;
            if si + 2 < rgb.len() {
                out[di] = rgb[si];
                out[di + 1] = rgb[si + 1];
                out[di + 2] = rgb[si + 2];
                out[di + 3] = 255;
            }
        }
    }
    out
}
