//! Microphone audio effects: RNNoise denoising + simple AGC.
//!
//! Lives entirely inside the mic pump task (single owner, no locks).
//! The pump produces 20ms / 960-sample mono frames at 48kHz; RNNoise
//! works on 10ms / 480-sample frames in i16-scaled float, so each 20ms
//! frame is split into two halves, denoised with a one-subframe delay
//! (RNNoise's first output frame is a fade-in artifact), and reassembled.
//! AGC is a per-frame RMS normaliser targeting ~-18 dBFS with slow
//! attack/release and a 0.25..4.0 gain clamp. When both effects are off
//! the frame passes through bit-exact (A/B-testable bypass).

use nnnoiseless::DenoiseState;

const SUBFRAME: usize = 480; // DenoiseState::FRAME_SIZE (10ms @ 48kHz)
const FRAME: usize = 960; // pump frame (20ms @ 48kHz)
const AGC_TARGET_RMS: f32 = 0.126; // -18 dBFS
const AGC_MIN_GAIN: f32 = 0.25;
const AGC_MAX_GAIN: f32 = 4.0;

pub struct MicProcessor {
    denoise: Option<Box<DenoiseState<'static>>>,
    prev_out: [f32; SUBFRAME],
    denoise_enabled: bool,
    agc_enabled: bool,
    gain: f32,
}

impl MicProcessor {
    pub fn new() -> Self {
        Self {
            denoise: Some(DenoiseState::new()),
            prev_out: [0.0; SUBFRAME],
            denoise_enabled: true,
            agc_enabled: true,
            gain: 1.0,
        }
    }

    pub fn set_flags(&mut self, denoise: bool, agc: bool) {
        self.denoise_enabled = denoise;
        self.agc_enabled = agc;
        if !agc {
            self.gain = 1.0;
        }
        if denoise && self.denoise.is_none() {
            self.denoise = Some(DenoiseState::new());
            self.prev_out = [0.0; SUBFRAME];
        }
    }

    pub fn denoise_enabled(&self) -> bool {
        self.denoise_enabled
    }

    pub fn agc_enabled(&self) -> bool {
        self.agc_enabled
    }

    /// Process one 20ms mono frame in place. Bit-exact bypass when both
    /// effects are off.
    pub fn process_frame(&mut self, frame: &mut [f32; FRAME]) {
        if self.denoise_enabled {
            self.denoise_frame(frame);
        }
        if self.agc_enabled {
            self.agc_frame(frame);
        }
    }

    fn denoise_frame(&mut self, frame: &mut [f32; FRAME]) {
        let Some(state) = self.denoise.as_mut() else {
            return;
        };
        let mut outbuf = [0.0f32; SUBFRAME];
        for half in 0..2 {
            let mut input = [0.0f32; SUBFRAME];
            for i in 0..SUBFRAME {
                input[i] = (frame[half * SUBFRAME + i] * 32767.0).clamp(-32768.0, 32767.0);
            }
            state.process_frame(&mut outbuf, &input);
            for i in 0..SUBFRAME {
                frame[half * SUBFRAME + i] =
                    (self.prev_out[i] / 32767.0).clamp(-1.0, 1.0);
            }
            self.prev_out = outbuf;
        }
    }

    fn agc_frame(&mut self, frame: &mut [f32; FRAME]) {
        let energy: f32 = frame.iter().map(|s| s * s).sum();
        let rms = (energy / FRAME as f32).sqrt();
        if rms > 1e-4 {
            let desired = (AGC_TARGET_RMS / rms).clamp(AGC_MIN_GAIN, AGC_MAX_GAIN);
            // Slow attack/release: fast enough to tame quiet speech in a
            // few frames, slow enough not to pump on transients.
            let coeff = if desired > self.gain { 0.25 } else { 0.06 };
            self.gain += coeff * (desired - self.gain);
        }
        let g = self.gain.clamp(AGC_MIN_GAIN, AGC_MAX_GAIN);
        if (g - 1.0).abs() > 1e-6 {
            for s in frame.iter_mut() {
                *s = (*s * g).clamp(-1.0, 1.0);
            }
        }
    }
}

impl Default for MicProcessor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(frame: &[f32]) -> f32 {
        (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt()
    }

    fn sine(frame_len: usize, amp: f32, freq: f32) -> Vec<f32> {
        (0..frame_len)
            .map(|i| (i as f32 * freq * 2.0 * std::f32::consts::PI / 48_000.0).sin() * amp)
            .collect()
    }

    #[test]
    fn bypass_is_bit_exact() {
        let mut p = MicProcessor::new();
        p.set_flags(false, false);
        let mut frame = [0.0f32; FRAME];
        frame[..480].copy_from_slice(&sine(480, 0.4, 440.0));
        frame[480..].copy_from_slice(&sine(480, 0.1, 220.0));
        let original = frame;
        p.process_frame(&mut frame);
        assert_eq!(frame, original);
    }

    #[test]
    fn silence_stays_silent() {
        let mut p = MicProcessor::new();
        let mut frame = [0.0f32; FRAME];
        for _ in 0..10 {
            p.process_frame(&mut frame);
        }
        assert!(rms(&frame) < 1e-4, "rms={}", rms(&frame));
    }

    #[test]
    fn sine_passes_through_denoise() {
        let mut p = MicProcessor::new();
        p.set_flags(true, false);
        let src = sine(FRAME * 20, 0.5, 440.0);
        let mut last = [0.0f32; FRAME];
        for chunk in src.chunks_exact(FRAME) {
            last.copy_from_slice(chunk);
            p.process_frame(&mut last);
        }
        let out_rms = rms(&last);
        assert!(out_rms > 0.15, "sine was eaten by denoise: rms={out_rms}");
    }

    #[test]
    fn agc_boosts_quiet_and_clamps() {
        let mut p = MicProcessor::new();
        p.set_flags(false, true);
        // Very quiet sine (rms ~0.007) should be boosted toward target.
        let src = sine(FRAME * 30, 0.01, 440.0);
        let mut last = [0.0f32; FRAME];
        for chunk in src.chunks_exact(FRAME) {
            last.copy_from_slice(chunk);
            p.process_frame(&mut last);
        }
        let out = rms(&last);
        // Input rms ~0.0071, gain clamps at 4x => output caps ~0.028.
        assert!(out > 0.02, "agc did not boost quiet signal: rms={out}");
        assert!(out <= 0.04, "agc overshot clamp: rms={out}");
        // Gain clamp: even near silence, gain never exceeds 4x.
        assert!(p.gain <= AGC_MAX_GAIN);
    }
}
