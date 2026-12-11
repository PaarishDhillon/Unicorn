//! Out-of-process media helper client (Phoenix §3.9 staged version).
//!
//! Spawns `unicorn-media.exe` beside this executable, talks over a
//! Windows named pipe with length-prefixed JSON headers + binary
//! payloads, and forwards encoded access units into the screen writer
//! pump. ANY failure (missing helper, handshake timeout, version
//! mismatch) falls back to the in-process capture/encode path — the
//! helper must never be able to hang or break screen sharing.
//!
//! Audio (WASAPI loopback) stays in-process in v1; only capture+encode
//! (the CPU-heavy part) moves across the pipe. Env
//! `UNICORN_MEDIA_INPROCESS=1` forces the in-process path.

use std::io::{Read, Write};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use std::os::windows::io::FromRawHandle;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING,
};
use windows::core::PCWSTR;

pub const PROTOCOL_VERSION: u32 = 1;

fn gen_token_hex() -> Result<String, String> {
    let mut buf = [0u8; 32];
    unsafe {
        use windows::Win32::Security::Cryptography::BCRYPT_USE_SYSTEM_PREFERRED_RNG;
        let st = windows::Win32::Security::Cryptography::BCryptGenRandom(
            None,
            &mut buf,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        );
        if st.0 < 0 {
            return Err(format!("BCryptGenRandom failed: 0x{:08X}", st.0 as u32));
        }
    }
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn helper_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let plain = dir.join("unicorn-media.exe");
    if plain.exists() {
        return Some(plain);
    }
    // Staged builds (unicorn-desktop-<tag>.exe) look for a matching
    // unicorn-media-<tag>.exe sibling.
    let stem = exe.file_stem()?.to_string_lossy().to_string();
    if let Some(tag) = stem.strip_prefix("unicorn-desktop") {
        let cand = dir.join(format!("unicorn-media{tag}.exe"));
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

pub fn write_frame<W: Write>(w: &mut W, header: &Value, payload: &[u8]) -> Result<(), String> {
    let mut h = header.clone();
    h["payload_len"] = json!(payload.len());
    let hbytes = serde_json::to_vec(&h).map_err(|e| e.to_string())?;
    w.write_all(&(hbytes.len() as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(&hbytes).map_err(|e| e.to_string())?;
    if !payload.is_empty() {
        w.write_all(payload).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

pub fn read_frame<R: Read>(r: &mut R) -> Result<(Value, Vec<u8>), String> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf).map_err(|e| e.to_string())?;
    let hlen = u32::from_le_bytes(len_buf) as usize;
    if hlen == 0 || hlen > 1_000_000 {
        return Err(format!("bad header len {hlen}"));
    }
    let mut hbytes = vec![0u8; hlen];
    r.read_exact(&mut hbytes).map_err(|e| e.to_string())?;
    let header: Value = serde_json::from_slice(&hbytes).map_err(|e| e.to_string())?;
    let plen = header
        .get("payload_len")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let mut payload = vec![0u8; plen];
    if plen > 0 {
        r.read_exact(&mut payload).map_err(|e| e.to_string())?;
    }
    Ok((header, payload))
}

pub struct MediaClient {
    child: Child,
    writer: Arc<Mutex<std::fs::File>>,
    stop_flag: Arc<AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl MediaClient {
    /// Spawn the helper and handshake. `au_tx` receives (w,h,data) AUs.
    /// Returns Err on any failure (caller falls back to in-process).
    pub fn start(
        au_tx: tokio::sync::mpsc::UnboundedSender<(u32, u32, Vec<u8>)>,
        source_json: Value,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_kbps: u32,
        preference: &str,
    ) -> Result<Self, String> {
        if std::env::var_os("UNICORN_MEDIA_INPROCESS").is_some() {
            return Err("in-process forced by env".into());
        }
        let exe = helper_path().ok_or("unicorn-media helper not found beside app")?;
        let token = gen_token_hex()?;
        let pipe_name = format!(r"\\.\pipe\UnicornMedia-{}", std::process::id());
        let mut child = Command::new(&exe)
            .arg("--token")
            .arg(&token)
            .arg("--pipe")
            .arg(&pipe_name)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn helper: {e}"))?;

        // Connect with retry (helper creates the pipe asynchronously).
        let wide: Vec<u16> = pipe_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut file: Option<std::fs::File> = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    0x8000_0000u32 | 0x4000_0000u32, // GENERIC_READ | GENERIC_WRITE
                    FILE_SHARE_MODE(3), // READ | WRITE
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    None,
                )
            };
            match handle {
                Ok(h) => {
                    file = Some(unsafe { std::fs::File::from_raw_handle(h.0) });
                    break;
                }
                Err(_) => {
                    if child.try_wait().map(|s| s.is_some()).unwrap_or(false) {
                        let _ = child.kill();
                        return Err("helper exited during startup".into());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        let Some(mut file) = file else {
            let _ = child.kill();
            return Err("pipe connect timed out".into());
        };

        // Handshake on a cloned handle with a bounded wait: run the read
        // in a thread and recv_timeout the ack.
        let mut reader_file = file
            .try_clone()
            .map_err(|e| format!("clone pipe handle: {e}"))?;
        write_frame(
            &mut file,
            &json!({
                "type": "hello",
                "version": PROTOCOL_VERSION,
                "token": token,
            }),
            &[],
        )
        .map_err(|e| format!("hello write: {e}"))?;
        let (ack_tx, ack_rx) =
            std::sync::mpsc::channel::<Result<(Value, Vec<u8>), String>>();
        let ack_reader = std::thread::spawn(move || {
            let _ = ack_tx.send(read_frame(&mut reader_file));
        });
        let ack = match ack_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok((h, _))) => h,
            Ok(Err(e)) => {
                let _ = child.kill();
                return Err(format!("handshake read: {e}"));
            }
            Err(_) => {
                let _ = child.kill();
                return Err("handshake timed out".into());
            }
        };
        let _ = ack_reader.join();
        match ack.get("type").and_then(|v| v.as_str()) {
            Some("ack") => {}
            Some("version_mismatch") => {
                let _ = child.kill();
                return Err("helper protocol version mismatch".into());
            }
            other => {
                let _ = child.kill();
                return Err(format!("unexpected handshake reply: {other:?}"));
            }
        }

        let writer = Arc::new(Mutex::new(file));
        // Start capture in the helper.
        {
            let mut w = writer.lock().unwrap();
            write_frame(
                &mut *w,
                &json!({
                    "type": "start_capture",
                    "source": source_json,
                    "width": width,
                    "height": height,
                    "fps": fps,
                    "bitrate_kbps": bitrate_kbps,
                    "preference": preference,
                }),
                &[],
            )
            .map_err(|e| format!("start_capture write: {e}"))?;
        }

        // Reader thread: AccessUnit frames -> enc channel. Uses a fresh
        // cloned handle (the ack thread's handle was dropped with it;
        // clone again from the writer file).
        let stop_flag = Arc::new(AtomicBool::new(false));
        let reader_file = {
            let w = writer.lock().unwrap();
            w.try_clone().map_err(|e| e.to_string())?
        };
        let stop_r = stop_flag.clone();
        let reader = std::thread::spawn(move || {
            let mut r = reader_file;
            while !stop_r.load(Ordering::Relaxed) {
                match read_frame(&mut r) {
                    Ok((h, payload)) => match h.get("type").and_then(|v| v.as_str()) {
                        Some("access_unit") => {
                            let wdt = h.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                            let hgt = h.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                            if au_tx.send((wdt, hgt, payload)).is_err() {
                                break;
                            }
                        }
                        Some("error") => {
                            crate::services::screen::screen_log(&format!(
                                "media helper error: {}",
                                h.get("message").and_then(|v| v.as_str()).unwrap_or("?")
                            ));
                        }
                        _ => {}
                    },
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            child,
            writer,
            stop_flag,
            reader: Some(reader),
        })
    }

    /// Restart capture inside the same helper process with new params
    /// (stop + start_capture frames; reader thread keeps running).
    pub fn restart_capture(
        &self,
        source_json: Value,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_kbps: u32,
        preference: &str,
    ) -> Result<(), String> {
        let mut w = self.writer.lock().unwrap();
        write_frame(&mut *w, &json!({ "type": "stop" }), &[])?;
        write_frame(
            &mut *w,
            &json!({
                "type": "start_capture",
                "source": source_json,
                "width": width,
                "height": height,
                "fps": fps,
                "bitrate_kbps": bitrate_kbps,
                "preference": preference,
            }),
            &[],
        )
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut w) = self.writer.lock() {
            let _ = write_frame(&mut *w, &json!({ "type": "stop" }), &[]);
            let _ = write_frame(&mut *w, &json!({ "type": "exit" }), &[]);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

impl Drop for MediaClient {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let _ = self.child.kill();
    }
}
