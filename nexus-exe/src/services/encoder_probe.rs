//! H.264 encoder MFT enumeration + hardware classification (Phoenix §3.3).
//!
//! The previous code silently used the first approved encoder, which on
//! many systems is the software MFT. This module enumerates *all*
//! approved NV12->H264 encoder MFTs, reads friendly names, classifies
//! hardware by name heuristics, and orders candidates by preference
//! (async MFTs last — the synchronous ProcessInput path cannot drive
//! them this phase). `H264Encoder::new_with_preference` then tries
//! candidates in that order and falls through on init failure.

use windows::Win32::Media::MediaFoundation::*;
use windows::core::Interface as _;

#[derive(Clone, Debug)]
pub struct EncoderCandidate {
    pub name: String,
    pub hardware: bool,
    pub async_mft: bool,
}

/// Hardware heuristic from the MFT friendly name.
pub fn classify_hardware(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("nvidia")
        || n.contains("nvenc")
        || n.contains("intel")
        || n.contains("quicksync")
        || n.contains("qsv")
        || n.contains("amd")
        || n.contains("amf")
        || n.contains("radeon")
}

/// Order candidate indices by preference. "software" prefers non-hw;
/// anything else ("auto"/"hardware") prefers hw. Async MFTs always last
/// (skipped by the sync init path unless nothing else works).
pub fn order_candidates(cands: &[EncoderCandidate], preference: &str) -> Vec<usize> {
    let want_hw = preference != "software";
    let mut idx: Vec<usize> = (0..cands.len()).collect();
    idx.sort_by_key(|&i| {
        let c = &cands[i];
        let hw_rank = if want_hw {
            !c.hardware
        } else {
            c.hardware
        };
        (c.async_mft, hw_rank)
    });
    idx
}

fn activate_name(activate: &IMFActivate) -> String {
    unsafe {
        let len = activate
            .GetStringLength(&MFT_FRIENDLY_NAME_Attribute)
            .unwrap_or(0);
        if len == 0 {
            return "<unnamed>".to_string();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let mut written: u32 = 0;
        if activate
            .GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut written))
            .is_err()
        {
            return "<unnamed>".to_string();
        }
        String::from_utf16_lossy(&buf[..(written as usize).min(buf.len())])
    }
}

/// Enumerate all approved NV12->H264 encoder MFTs with metadata.
/// Call from a background thread (COM enumeration is not instant).
pub fn enumerate_encoders() -> Vec<(IMFActivate, EncoderCandidate)> {
    unsafe {
        if MFStartup(MF_VERSION, 0).is_err() {
            crate::services::screen::screen_log("encoder probe: MFStartup failed");
            return Vec::new();
        }
        let input_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let output_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count: u32 = 0;
        if MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_SORTANDFILTER_APPROVED_ONLY,
            Some(&input_info),
            Some(&output_info),
            &mut activates,
            &mut count,
        )
        .is_err()
        {
            crate::services::screen::screen_log("encoder probe: MFTEnumEx failed");
            return Vec::new();
        }
        if count == 0 || activates.is_null() {
            return Vec::new();
        }
        let mut out: Vec<(IMFActivate, EncoderCandidate)> = Vec::new();
        for i in 0..count as isize {
            let Some(activate) = (*activates.offset(i)).clone() else {
                continue;
            };
            let name = activate_name(&activate);
            let async_mft = activate.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0;
            let hardware = classify_hardware(&name);
            out.push((
                activate,
                EncoderCandidate {
                    name,
                    hardware,
                    async_mft,
                },
            ));
        }
        windows::Win32::System::Com::CoTaskMemFree(Some(activates as *const core::ffi::c_void));
        for (_, c) in &out {
            crate::services::screen::screen_log(&format!(
                "encoder candidate: {} ({}{})",
                c.name,
                if c.hardware { "hw" } else { "sw" },
                if c.async_mft { ", async" } else { "" }
            ));
        }
        out
    }
}

/// One-line summary for Settings + a test-encode sanity check of the
/// preferred encoder at 320x180. Runs on a background thread.
pub fn probe_summary() -> String {
    let cands: Vec<EncoderCandidate> = enumerate_encoders()
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    if cands.is_empty() {
        return "no H.264 encoder MFTs found".to_string();
    }
    let order = order_candidates(&cands, "auto");
    let names: Vec<String> = cands
        .iter()
        .map(|c| {
            format!(
                "{} ({}{})",
                c.name,
                if c.hardware { "hw" } else { "sw" },
                if c.async_mft { ", async" } else { "" }
            )
        })
        .collect();
    // Test-encode through the preferred encoder (320x180 black, 30 frames
    // to cover MFT latency). Failure is reported, not fatal.
    let test = crate::services::screen::H264Encoder::new_with_preference(320, 180, 30, 2000, "auto")
        .and_then(|mut enc| {
            let nv12 = vec![16u8; (320 * 180 * 3 / 2) as usize];
            let mut produced = 0usize;
            for f in 0..30 {
                produced += enc.encode(&nv12, f * 333_333)?.len();
            }
            if produced == 0 {
                Err("test encode produced no access units".to_string())
            } else {
                Ok(produced)
            }
        });
    let chosen = order.first().and_then(|&i| cands.get(i));
    let chosen_name = chosen.map(|c| c.name.clone()).unwrap_or_default();
    match test {
        Ok(n) => format!(
            "chosen: {chosen_name}; test-encode ok ({n} AUs); all: {}",
            names.join(", ")
        ),
        Err(e) => format!(
            "chosen: {chosen_name}; test-encode FAILED ({e}); all: {}",
            names.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_table() {
        assert!(classify_hardware("NVIDIA GeForce RTX 4070"));
        assert!(classify_hardware("Intel(R) QuickSync Video H.264 Encoder"));
        assert!(classify_hardware("AMD AMF"));
        assert!(classify_hardware("Radeon RX 7800"));
        assert!(!classify_hardware("Microsoft H.264 Encoder"));
        assert!(!classify_hardware("OpenH264 Video Codec"));
    }

    #[test]
    fn ordering_hw_first_async_last() {
        let cands = vec![
            EncoderCandidate {
                name: "sw".into(),
                hardware: false,
                async_mft: false,
            },
            EncoderCandidate {
                name: "hw async".into(),
                hardware: true,
                async_mft: true,
            },
            EncoderCandidate {
                name: "hw".into(),
                hardware: true,
                async_mft: false,
            },
        ];
        assert_eq!(order_candidates(&cands, "auto"), vec![2, 0, 1]);
        assert_eq!(order_candidates(&cands, "software"), vec![0, 2, 1]);
    }
}
