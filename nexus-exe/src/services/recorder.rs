//! Local clip recording (Phoenix §3.5 v1, video-only).
//!
//! A dedicated thread owns an `IMFSinkWriter` MP4 writer. Encoded H.264
//! access units tapped from the screen-send pump are written with
//! synthetic per-frame timestamps. Output goes to
//! `%APPDATA%\Unicorn\clips\unicorn-YYYYMMDD-HHMMSS.mp4.tmp` and is
//! renamed on finalize, so killing the app mid-record never corrupts
//! previous clips (the .tmp fragment is simply discarded next run).
//! Audio is intentionally out of v1 (video-only .mp4 that plays
//! everywhere beats broken A/V sync).

use std::path::PathBuf;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::PCWSTR;

pub enum RecorderCmd {
    Au { width: u32, height: u32, data: Vec<u8> },
    Stop,
}

fn clips_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Unicorn")
        .join("clips")
}

/// Format epoch seconds as YYYYMMDD-HHMMSS (UTC; good enough for names).
fn stamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

struct Mp4Writer {
    writer: IMFSinkWriter,
    index: u32,
    tmp_path: PathBuf,
    final_path: PathBuf,
    seq: u64,
    frame_duration: i64,
}

impl Mp4Writer {
    fn create(width: u32, height: u32, fps: u32, bitrate_kbps: u32) -> Result<Self, String> {
        unsafe {
            MFStartup(MF_VERSION, 0).map_err(|e| format!("MFStartup: {e}"))?;
            let dir = clips_dir();
            std::fs::create_dir_all(&dir).map_err(|e| format!("clips dir: {e}"))?;
            let now_s = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let final_path = dir.join(format!("unicorn-{}.mp4", stamp(now_s)));
            let tmp_path = dir.join(format!("unicorn-{}.mp4.tmp", stamp(now_s)));
            let _ = std::fs::remove_file(&tmp_path);
            let wide: Vec<u16> = tmp_path
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(
                PCWSTR(wide.as_ptr()),
                None::<&IMFByteStream>,
                None::<&IMFAttributes>,
            )
            .map_err(|e| format!("MFCreateSinkWriterFromURL: {e}"))?;

            let media_type = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
            let pack = |a: u32, b: u32| -> u64 { ((a as u64) << 32) | b as u64 };
            media_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("major type: {e}"))?;
            media_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| format!("subtype: {e}"))?;
            media_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, 2)
                .map_err(|e| format!("interlace: {e}"))?;
            media_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
                .map_err(|e| format!("frame size: {e}"))?;
            media_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))
                .map_err(|e| format!("frame rate: {e}"))?;
            media_type
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
                .map_err(|e| format!("pixel aspect: {e}"))?;
            if bitrate_kbps > 0 {
                media_type
                    .SetUINT32(&MF_MT_AVG_BITRATE, bitrate_kbps * 1000)
                    .map_err(|e| format!("bitrate: {e}"))?;
            }
            let _ = media_type.SetUINT32(&MF_MT_VIDEO_PROFILE, 100);
            let _ = media_type.SetUINT32(&MF_MT_VIDEO_LEVEL, 52);

            let index = writer
                .AddStream(&media_type)
                .map_err(|e| format!("AddStream: {e}"))?;
            writer
                .SetInputMediaType(index, &media_type, None::<&IMFAttributes>)
                .map_err(|e| format!("SetInputMediaType: {e}"))?;

            Ok(Self {
                writer,
                index,
                tmp_path,
                final_path,
                seq: 0,
                frame_duration: 10_000_000 / fps.max(1) as i64,
            })
        }
    }

    fn write_au(&mut self, data: &[u8]) -> Result<(), String> {
        unsafe {
            let sample = MFCreateSample().map_err(|e| format!("MFCreateSample: {e}"))?;
            let buffer =
                MFCreateMemoryBuffer(data.len() as u32).map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buffer
                .Lock(&mut ptr, None, None)
                .map_err(|e| format!("buffer Lock: {e}"))?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
            let _ = buffer.Unlock();
            buffer
                .SetCurrentLength(data.len() as u32)
                .map_err(|e| format!("SetCurrentLength: {e}"))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| format!("AddBuffer: {e}"))?;
            sample
                .SetSampleTime((self.seq as i64 * self.frame_duration) as i64)
                .map_err(|e| format!("SetSampleTime: {e}"))?;
            sample
                .SetSampleDuration(self.frame_duration)
                .map_err(|e| format!("SetSampleDuration: {e}"))?;
            self.writer
                .WriteSample(self.index, &sample)
                .map_err(|e| format!("WriteSample: {e}"))?;
            self.seq += 1;
            Ok(())
        }
    }

    fn finish(mut self) -> Result<PathBuf, String> {
        unsafe {
            self.writer
                .Finalize()
                .map_err(|e| format!("Finalize: {e}"))?;
        }
        // Drop the writer before renaming (releases the file handle).
        drop(self.writer);
        std::fs::rename(&self.tmp_path, &self.final_path)
            .map_err(|e| format!("rename clip: {e}"))?;
        Ok(self.final_path)
    }
}

/// Spawn the recorder thread. Writer is created lazily on the first AU
/// (so source-native dimensions are honoured). Returns the command
/// sender and a one-shot result receiver (sent on Stop).
pub fn spawn_recorder(
    fps: u32,
    bitrate_kbps: u32,
) -> (
    std::sync::mpsc::Sender<RecorderCmd>,
    std::sync::mpsc::Receiver<Result<PathBuf, String>>,
) {
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<RecorderCmd>();
    let (res_tx, res_rx) = std::sync::mpsc::channel::<Result<PathBuf, String>>();
    std::thread::spawn(move || {
        let mut writer: Option<Mp4Writer> = None;
        let mut result: Result<PathBuf, String> =
            Err("recording stopped before any frame".to_string());
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                RecorderCmd::Au { width, height, data } => {
                    if writer.is_none() {
                        match Mp4Writer::create(width, height, fps, bitrate_kbps) {
                            Ok(w) => writer = Some(w),
                            Err(e) => {
                                crate::services::screen::screen_log(&format!(
                                    "recorder create failed: {e}"
                                ));
                                result = Err(e);
                                break;
                            }
                        }
                    }
                    if let Some(w) = writer.as_mut() {
                        if let Err(e) = w.write_au(&data) {
                            crate::services::screen::screen_log(&format!(
                                "recorder write failed: {e}"
                            ));
                            result = Err(e);
                            break;
                        }
                    }
                }
                RecorderCmd::Stop => {
                    result = match writer.take() {
                        Some(w) => {
                            let r = w.finish();
                            match &r {
                                Ok(p) => crate::services::screen::screen_log(&format!(
                                    "recorder saved {}",
                                    p.display()
                                )),
                                Err(e) => crate::services::screen::screen_log(&format!(
                                    "recorder finish failed: {e}"
                                )),
                            }
                            r
                        }
                        None => Err("recording stopped before any frame".to_string()),
                    };
                    break;
                }
            }
        }
        let _ = res_tx.send(result);
    });
    (cmd_tx, res_rx)
}
