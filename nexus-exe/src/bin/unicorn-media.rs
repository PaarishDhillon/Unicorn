//! unicorn-media: out-of-process capture+encode helper (Phoenix §3.9).
//!
//! Protocol: length-prefixed JSON headers + binary payloads over a
//! Windows named pipe. Main process sends Hello{version,token} ->
//! Ack{version} (or VersionMismatch), then StartCapture{source,w,h,fps,
//! bitrate,preference}; helper replies AccessUnit{w,h,payload} frames
//! until Stop, then exits on Exit. Any failure is loud in screen.log and
//! the main process falls back to in-process capture.

use std::io::Read;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use unicorn_desktop::services::media_client::{PROTOCOL_VERSION, read_frame, write_frame};
use unicorn_desktop::services::screen::{CaptureSource, H264Encoder, screen_log, start_capture_stream};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, NAMED_PIPE_MODE};
use windows::core::PCWSTR;

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() {
    let token_expected = arg_value("--token").unwrap_or_default();
    let pipe_name = arg_value("--pipe").unwrap_or_else(|| r"\\.\pipe\UnicornMedia-0".to_string());
    screen_log(&format!("media helper starting (pipe={pipe_name})"));

    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            NAMED_PIPE_MODE(0), // PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT
            1,
            1 << 20,
            1 << 20,
            0,
            None,
        )
    };
    if handle.is_invalid() {
        screen_log("media helper CreateNamedPipeW failed (invalid handle)");
        std::process::exit(1);
    }
    unsafe {
        if let Err(e) = ConnectNamedPipe(handle, None) {
            screen_log(&format!("media helper ConnectNamedPipe failed: {e}"));
            std::process::exit(1);
        }
    }
    let file = unsafe { std::fs::File::from_raw_handle(handle.0) };
    let writer = Arc::new(Mutex::new(
        file.try_clone().expect("clone pipe handle"),
    ));
    let mut reader = file;

    // Handshake.
    let (hello, _) = match read_frame(&mut reader) {
        Ok(v) => v,
        Err(e) => {
            screen_log(&format!("media helper handshake read failed: {e}"));
            std::process::exit(1);
        }
    };
    let version = hello.get("version").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let token_ok = hello.get("token").and_then(|v| v.as_str()) == Some(token_expected.as_str());
    if version != PROTOCOL_VERSION || !token_ok {
        let mut w = writer.lock().unwrap();
        let _ = write_frame(&mut *w, &json!({ "type": "version_mismatch" }), &[]);
        screen_log("media helper: version/token mismatch, exiting");
        std::process::exit(2);
    }
    {
        let mut w = writer.lock().unwrap();
        if write_frame(&mut *w, &json!({ "type": "ack", "version": PROTOCOL_VERSION }), &[]).is_err() {
            std::process::exit(1);
        }
    }
    screen_log("media helper handshake ok");

    let mut capture_stop: Option<Arc<AtomicBool>> = None;
    loop {
        let (header, _payload) = match read_frame(&mut reader) {
            Ok(v) => v,
            Err(_) => break,
        };
        match header.get("type").and_then(|v| v.as_str()) {
            Some("start_capture") => {
                let source = parse_source(header.get("source"));
                let fps = header.get("fps").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
                let bitrate = header
                    .get("bitrate_kbps")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(25000) as u32;
                let preference = header
                    .get("preference")
                    .and_then(|v| v.as_str())
                    .unwrap_or("auto")
                    .to_string();
                let stop = Arc::new(AtomicBool::new(false));
                capture_stop = Some(stop.clone());
                let writer_c = writer.clone();
                std::thread::spawn(move || {
                    run_capture(source, fps, bitrate, &preference, stop, writer_c);
                });
                let mut w = writer.lock().unwrap();
                let _ = write_frame(&mut *w, &json!({ "type": "started" }), &[]);
            }
            Some("stop") => {
                if let Some(s) = &capture_stop {
                    s.store(true, Ordering::Relaxed);
                }
            }
            Some("exit") => {
                if let Some(s) = &capture_stop {
                    s.store(true, Ordering::Relaxed);
                }
                break;
            }
            _ => {}
        }
    }
    screen_log("media helper exiting");
}

fn parse_source(v: Option<&Value>) -> Option<CaptureSource> {
    let obj = v?.as_object()?;
    match obj.get("kind").and_then(|x| x.as_str()) {
        Some("display") => obj
            .get("index")
            .and_then(|x| x.as_u64())
            .map(|i| CaptureSource::Display(i as usize)),
        Some("window") => obj
            .get("title")
            .and_then(|x| x.as_str())
            .map(|t| CaptureSource::Window(t.to_string())),
        _ => None,
    }
}

fn run_capture(
    source: Option<CaptureSource>,
    fps: u32,
    bitrate_kbps: u32,
    preference: &str,
    stop: Arc<AtomicBool>,
    writer: Arc<Mutex<std::fs::File>>,
) {
    let frame_rx = start_capture_stream(stop.clone(), source);
    let mut encoder: Option<H264Encoder> = None;
    let started = std::time::Instant::now();
    let mut last_frame = std::time::Instant::now() - Duration::from_secs(1);
    let min_interval = Duration::from_micros(1_000_000 / fps.max(1) as u64);
    while !stop.load(Ordering::Relaxed) {
        match frame_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(mut frame) => {
                while let Ok(next) = frame_rx.try_recv() {
                    frame = next;
                }
                if last_frame.elapsed() < min_interval {
                    continue;
                }
                last_frame = std::time::Instant::now();
                if encoder.is_none() {
                    let w = (frame.width & !1).max(16);
                    let h = (frame.height & !1).max(16);
                    match H264Encoder::new_with_preference(w, h, fps, bitrate_kbps, preference) {
                        Ok(e) => encoder = Some(e),
                        Err(e) => {
                            screen_log(&format!("media helper encoder create failed: {e}"));
                            let mut wr = writer.lock().unwrap();
                            let _ = write_frame(
                                &mut *wr,
                                &json!({ "type": "error", "message": e }),
                                &[],
                            );
                            return;
                        }
                    }
                }
                let (out_w, out_h) = (encoder.as_ref().unwrap().width(), encoder.as_ref().unwrap().height());
                let nv12 = unicorn_desktop::services::screen::rgba_to_nv12(
                    &frame.rgba,
                    frame.width,
                    frame.height,
                    out_w,
                    out_h,
                );
                let t = (started.elapsed().as_micros() / 10) as i64;
                if let Some(enc) = encoder.as_mut() {
                    match enc.encode(&nv12, t) {
                        Ok(samples) => {
                            for s in samples {
                                let mut wr = writer.lock().unwrap();
                                let res = write_frame(
                                    &mut *wr,
                                    &json!({ "type": "access_unit", "width": out_w, "height": out_h }),
                                    &s,
                                );
                                if res.is_err() {
                                    return;
                                }
                            }
                        }
                        Err(e) => {
                            screen_log(&format!("media helper encode failed: {e}"));
                        }
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    screen_log("media helper capture stopped");
}
