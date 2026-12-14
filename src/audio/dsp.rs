use biquad::{Biquad, Coefficients, DirectForm2Transposed, ToHertz, Type, Q_BUTTERWORTH_F64};

use crate::profile::{DspConfig, HARD_LIMITER_CEILING, MIN_HPF_HZ};

const SOFT_KNEE_DB: f32 = 6.0;
const NOISE_FLOOR_RAMP_DB: f32 = 12.0;

/// Real-time stereo DSP pipeline driving DualSense VCM actuators (Channels 3 & 4).
///
/// Signal chain (mandatory hardware safety enforced at both ends):
/// 1. Input NaN/Inf sanitization
/// 2. 20 Hz High-Pass Filter in `f64` precision (mandatory DC offset removal to protect VCM coils)
/// 3. Configurable Low-Pass Filter in `f64` precision (default 180 Hz, 4th-order roll-off)
/// 4. Linked-stereo Upward/Downward Dynamics Compressor (lifts quiet footsteps/dialogue, tames explosions)
/// 5. Gain (`0.0` to `2.0`, default `0.35` for native hybrid overlay)
/// 6. Mandatory `tanh` Soft Limiter clamped strictly within `[-0.95, 0.95]`
pub struct DspPipeline {
    hpf_l: DirectForm2Transposed<f64>,
    hpf_r: DirectForm2Transposed<f64>,
    lpf1_l: DirectForm2Transposed<f64>,
    lpf1_r: DirectForm2Transposed<f64>,
    lpf2_l: DirectForm2Transposed<f64>,
    lpf2_r: DirectForm2Transposed<f64>,
    compressor: StereoDynamicsCompressor,
    gain: f32,
    limiter_ceiling: f32,
}

impl DspPipeline {
    /// Constructs a new DSP pipeline for the given sample rate (normally 48,000 Hz).
    pub fn new(sample_rate: u32, mut config: DspConfig) -> Self {
        config.sanitize();

        let fs = (sample_rate.max(8_000) as f64).hz();
        let hpf_hz = config.hpf_hz.max(MIN_HPF_HZ) as f64;
        let nyquist_margin = (sample_rate as f64) * 0.45;
        let lpf_hz = (config.lpf_hz as f64).clamp(hpf_hz + 10.0, nyquist_margin);

        // Use f64 coefficients/state to avoid catastrophic cancellation at 20 Hz / 48 kHz.
        let hpf_coeffs = Coefficients::<f64>::from_params(
            Type::HighPass,
            fs,
            hpf_hz.hz(),
            Q_BUTTERWORTH_F64,
        )
        .expect("sanitized HPF parameters must always yield valid biquad coefficients");

        let lpf_coeffs = Coefficients::<f64>::from_params(
            Type::LowPass,
            fs,
            lpf_hz.hz(),
            Q_BUTTERWORTH_F64,
        )
        .expect("sanitized LPF parameters must always yield valid biquad coefficients");

        let compressor = StereoDynamicsCompressor::new(sample_rate, &config);

        Self {
            hpf_l: DirectForm2Transposed::<f64>::new(hpf_coeffs),
            hpf_r: DirectForm2Transposed::<f64>::new(hpf_coeffs),
            lpf1_l: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            lpf1_r: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            lpf2_l: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            lpf2_r: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            compressor,
            gain: config.gain,
            limiter_ceiling: config.limiter_ceiling.min(HARD_LIMITER_CEILING),
        }
    }

    /// Processes a single stereo frame `[left, right]` and returns the safe VCM actuator frame
    /// destined for DualSense Channels 3 (Back Left) and 4 (Back Right).
    #[inline]
    pub fn process_frame(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let in_l = sanitize_sample(frame[0]) as f64;
        let in_r = sanitize_sample(frame[1]) as f64;

        // Stage 1: Mandatory >= 20 Hz HPF (DC removal)
        let hp_l = self.hpf_l.run(in_l);
        let hp_r = self.hpf_r.run(in_r);

        // Stage 2: Configurable 4th-order LPF (preserves footsteps/voice resonance, cuts treble)
        let lp_l = self.lpf2_l.run(self.lpf1_l.run(hp_l)) as f32;
        let lp_r = self.lpf2_r.run(self.lpf1_r.run(hp_r)) as f32;

        // Stage 3: Stereo-linked Upward/Downward Dynamics Compressor
        let [comp_l, comp_r] = self.compressor.process([lp_l, lp_r]);

        // Stage 4: Output overlay gain
        let gained_l = comp_l * self.gain;
        let gained_r = comp_r * self.gain;

        // Stage 5: Mandatory smooth tanh soft limiter bounded strictly to [-0.95, 0.95]
        [
            soft_limit(gained_l, self.limiter_ceiling),
            soft_limit(gained_r, self.limiter_ceiling),
        ]
    }
}

/// Stereo-linked upward/downward dynamics compressor.
///
/// - Below `threshold_db` (above `noise_floor_db`): applies smooth upward boost so subtle
///   footsteps and dialogue chest resonance register cleanly on the VCMs.
/// - Below `noise_floor_db`: smoothly tapers upward boost to 0 dB so silence stays quiet.
/// - Above `threshold_db`: applies soft-knee downward compression to tame loud explosions.
struct StereoDynamicsCompressor {
    compress: f32,
    threshold_db: f32,
    effective_ratio: f32,
    max_upward_boost_db: f32,
    noise_floor_db: f32,
    attack_coeff: f32,
    release_coeff: f32,
    gain_smooth_coeff: f32,
    envelope: f32,
    smoothed_gain: f32,
}

impl StereoDynamicsCompressor {
    fn new(sample_rate: u32, cfg: &DspConfig) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let attack_coeff = (-1.0 / (cfg.attack_ms * 0.001 * sr)).exp();
        let release_coeff = (-1.0 / (cfg.release_ms * 0.001 * sr)).exp();
        let gain_smooth_coeff = (-1.0 / (0.002 * sr)).exp(); // 2 ms click-free gain smoothing

        let compress = cfg.compress.clamp(0.0, 1.0);
        let effective_ratio = 1.0 + (cfg.ratio - 1.0) * compress;
        let max_upward_boost_db = cfg.upward_boost_db * compress;

        Self {
            compress,
            threshold_db: cfg.threshold_db,
            effective_ratio,
            max_upward_boost_db,
            noise_floor_db: cfg.noise_floor_db,
            attack_coeff,
            release_coeff,
            gain_smooth_coeff,
            envelope: 0.0,
            smoothed_gain: 1.0,
        }
    }

    #[inline]
    fn process(&mut self, frame: [f32; 2]) -> [f32; 2] {
        if self.compress <= 1e-5 {
            return frame;
        }

        let peak = frame[0].abs().max(frame[1].abs());
        let coeff = if peak > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = coeff * self.envelope + (1.0 - coeff) * peak;

        let target_gain_db = self.compute_gain_db(self.envelope);
        let target_gain_lin = db_to_linear(target_gain_db);
        self.smoothed_gain =
            self.gain_smooth_coeff * self.smoothed_gain + (1.0 - self.gain_smooth_coeff) * target_gain_lin;

        [frame[0] * self.smoothed_gain, frame[1] * self.smoothed_gain]
    }

    #[inline]
    fn compute_gain_db(&self, env: f32) -> f32 {
        if env <= 1e-6 {
            return 0.0;
        }

        let env_db = 20.0 * env.log10();
        let half_knee = SOFT_KNEE_DB * 0.5;

        // 1. Soft-knee downward compression above threshold_db
        let downward_db = if env_db <= self.threshold_db - half_knee {
            0.0
        } else if env_db >= self.threshold_db + half_knee {
            (self.threshold_db - env_db) * (1.0 - 1.0 / self.effective_ratio)
        } else {
            let x = env_db - self.threshold_db + half_knee;
            -(1.0 - 1.0 / self.effective_ratio) * (x * x) / (2.0 * SOFT_KNEE_DB)
        };

        // 2. Smooth upward detail boost between noise_floor_db and threshold_db
        let upward_db = if env_db <= self.noise_floor_db || env_db >= self.threshold_db {
            0.0
        } else {
            let ramp_top = (self.noise_floor_db + NOISE_FLOOR_RAMP_DB).min(self.threshold_db);
            let floor_gate = if env_db < ramp_top && ramp_top > self.noise_floor_db {
                smoothstep((env_db - self.noise_floor_db) / (ramp_top - self.noise_floor_db))
            } else {
                1.0
            };

            let span = (self.threshold_db - self.noise_floor_db).max(1.0);
            let closeness_below_thresh = ((self.threshold_db - env_db) / span).clamp(0.0, 1.0);
            // Boost quiet details smoothly while tapering to 0 dB right at threshold_db
            self.max_upward_boost_db * floor_gate * closeness_below_thresh.sqrt()
        };

        downward_db + upward_db
    }
}

#[inline]
fn sanitize_sample(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

#[inline]
fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db * 0.05)
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Mandatory VCM soft limiter: smooth `tanh` saturation bounded strictly within `[-0.95, 0.95]`.
#[inline]
pub fn soft_limit(x: f32, ceiling: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let c = ceiling.clamp(0.1, HARD_LIMITER_CEILING);
    (c * (x / c).tanh()).clamp(-HARD_LIMITER_CEILING, HARD_LIMITER_CEILING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    const SR: u32 = 48_000;

    fn sine_rms(dsp: &mut DspPipeline, freq_hz: f32, amp: f32, frames: usize) -> f32 {
        let mut sum_sq = 0.0_f64;
        let skip = frames / 2; // let IIR and envelope settle
        for i in 0..frames {
            let s = amp * (2.0 * PI * freq_hz * (i as f32) / (SR as f32)).sin();
            let [l, _] = dsp.process_frame([s, s]);
            if i >= skip {
                sum_sq += (l as f64) * (l as f64);
            }
        }
        (sum_sq / ((frames - skip) as f64)).sqrt() as f32
    }

    #[test]
    fn hpf_strips_dc_offset_to_protect_vcm() {
        let cfg = DspConfig {
            hpf_hz: 20.0,
            lpf_hz: 180.0,
            compress: 0.0,
            gain: 1.0,
            ..DspConfig::default()
        };
        let mut dsp = DspPipeline::new(SR, cfg);
        let mut last = [0.0f32; 2];
        // Feed constant +1.0 DC for 0.5 seconds (24,000 samples)
        for _ in 0..24_000 {
            last = dsp.process_frame([1.0, -1.0]);
        }
        assert!(last[0].abs() < 1e-3, "DC not removed on L: {}", last[0]);
        assert!(last[1].abs() < 1e-3, "DC not removed on R: {}", last[1]);
    }

    #[test]
    fn lpf_passes_footstep_band_and_rejects_harsh_treble() {
        let cfg = DspConfig {
            hpf_hz: 20.0,
            lpf_hz: 180.0,
            compress: 0.0,
            gain: 1.0,
            ..DspConfig::default()
        };
        let mut dsp_low = DspPipeline::new(SR, cfg.clone());
        let mut dsp_high = DspPipeline::new(SR, cfg);

        let low_rms = sine_rms(&mut dsp_low, 80.0, 0.3, 24_000);
        let high_rms = sine_rms(&mut dsp_high, 4_000.0, 0.3, 24_000);

        assert!(low_rms > 0.15, "80 Hz passband too weak: {low_rms}");
        assert!(
            high_rms < 0.001,
            "4 kHz treble should be heavily attenuated, got {high_rms}"
        );
    }

    #[test]
    fn compressor_boosts_quiet_details_and_restrains_loud_explosions() {
        let bypass_cfg = DspConfig {
            compress: 0.0,
            gain: 0.5,
            ..DspConfig::default()
        };
        let comp_cfg = DspConfig {
            compress: 0.8,
            gain: 0.5,
            ..DspConfig::default()
        };

        // Quiet micro-detail (~ -36 dBFS, e.g. footsteps / soft dialogue)
        let quiet_amp = 0.016;
        let quiet_bypass = sine_rms(&mut DspPipeline::new(SR, bypass_cfg.clone()), 90.0, quiet_amp, 24_000);
        let quiet_comp = sine_rms(&mut DspPipeline::new(SR, comp_cfg.clone()), 90.0, quiet_amp, 24_000);
        assert!(
            quiet_comp > quiet_bypass * 1.4,
            "expected upward boost on quiet signal: comp={quiet_comp}, bypass={quiet_bypass}"
        );

        // Loud explosion (~ -1 dBFS)
        let loud_amp = 0.9;
        let loud_bypass = sine_rms(&mut DspPipeline::new(SR, bypass_cfg), 90.0, loud_amp, 24_000);
        let loud_comp = sine_rms(&mut DspPipeline::new(SR, comp_cfg), 90.0, loud_amp, 24_000);
        assert!(
            loud_comp < loud_bypass * 0.75,
            "expected downward attenuation on loud signal: comp={loud_comp}, bypass={loud_bypass}"
        );
    }

    #[test]
    fn compressor_keeps_silence_below_noise_floor_quiet() {
        let mut dsp = DspPipeline::new(SR, DspConfig::default());
        for _ in 0..4_800 {
            let [l, r] = dsp.process_frame([0.0, 0.0]);
            assert_eq!(l, 0.0);
            assert_eq!(r, 0.0);
        }
    }

    #[test]
    fn soft_limiter_never_exceeds_ceiling_even_at_200_percent_gain() {
        let cfg = DspConfig {
            compress: 1.0,
            gain: 2.0,
            limiter_ceiling: 0.95,
            ..DspConfig::default()
        };
        let mut dsp = DspPipeline::new(SR, cfg);
        for i in 0..4_800 {
            let s = 10.0 * (2.0 * PI * 60.0 * (i as f32) / (SR as f32)).sin();
            let [l, r] = dsp.process_frame([s, -s]);
            assert!(l.is_finite() && l.abs() <= HARD_LIMITER_CEILING);
            assert!(r.is_finite() && r.abs() <= HARD_LIMITER_CEILING);
        }

        // NaN / Infinity safety check
        let [l, r] = dsp.process_frame([f32::NAN, f32::INFINITY]);
        assert!(l.is_finite() && l.abs() <= HARD_LIMITER_CEILING);
        assert!(r.is_finite() && r.abs() <= HARD_LIMITER_CEILING);
    }
}
