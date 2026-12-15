use std::f64::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering};

use biquad::{Biquad, Coefficients, DirectForm2Transposed, ToHertz, Type, Q_BUTTERWORTH_F64};

use crate::profile::{DspConfig, HARD_LIMITER_CEILING, MIN_HPF_HZ};

const SOFT_KNEE_DB: f32 = 6.0;
const NOISE_FLOOR_RAMP_DB: f32 = 12.0;

/// Band 1 transient gate ratio: when `env_fast <= env_slow * 1.35`, signal is treated as
/// sustained BGM and attenuated down to `sustain`.
const LOW_SUSTAIN_RATIO: f32 = 1.35;
/// Band 2 bandpass edges (650 Hz – 2400 Hz) to isolate footsteps & crisp transients away from BGM bass.
const TEX_BP_LOW_HZ: f64 = 650.0;
const TEX_BP_HIGH_HZ: f64 = 2_400.0;
/// Band 2 transient spike threshold multiplier (`tex_fast - tex_slow * 1.55`).
const TEX_SPIKE_RATIO: f32 = 1.55;
/// Band 2 pure sine carrier frequency in Hz (no harmonics, no raw high-frequency leakage).
const TEX_CARRIER_HZ: f64 = 72.0;

pub const DEFAULT_SUSTAIN: f32 = 0.05;
pub const DEFAULT_TEXTURE: f32 = 0.50;
pub const DEFAULT_TEX_THRESH: f32 = 0.0025;

/// Runtime configuration for the Dual-Band Hybrid Haptics extensions.
#[derive(Debug, Clone, Copy)]
pub struct DualBandParams {
    /// Band 1 steady-state (sustained BGM) gain floor (`0.0..=1.0`, default `0.05`).
    pub sustain: f32,
    /// Band 2 72 Hz texture synthesis gain (`0.0..=2.0`, default `0.50`).
    pub texture: f32,
    /// Band 2 transient spike noise floor threshold (default `0.0025`).
    pub tex_thresh: f32,
}

impl Default for DualBandParams {
    fn default() -> Self {
        Self {
            sustain: DEFAULT_SUSTAIN,
            texture: DEFAULT_TEXTURE,
            tex_thresh: DEFAULT_TEX_THRESH,
        }
    }
}

impl DualBandParams {
    pub fn sanitize(&mut self) {
        if !self.sustain.is_finite() {
            self.sustain = DEFAULT_SUSTAIN;
        }
        self.sustain = self.sustain.clamp(0.0, 1.0);

        if !self.texture.is_finite() {
            self.texture = DEFAULT_TEXTURE;
        }
        self.texture = self.texture.clamp(0.0, 2.0);

        if !self.tex_thresh.is_finite() {
            self.tex_thresh = DEFAULT_TEX_THRESH;
        }
        self.tex_thresh = self.tex_thresh.clamp(0.0, 0.5);
    }
}

/// Lock-free runtime parameter store shared between `main.rs` and `output.rs` without
/// altering other modules' signatures.
static RT_SUSTAIN_BITS: AtomicU32 = AtomicU32::new(DEFAULT_SUSTAIN.to_bits());
static RT_TEXTURE_BITS: AtomicU32 = AtomicU32::new(DEFAULT_TEXTURE.to_bits());
static RT_TEX_THRESH_BITS: AtomicU32 = AtomicU32::new(DEFAULT_TEX_THRESH.to_bits());

/// Sets the dual-band parameters used by subsequent [`DspPipeline::new`] calls.
pub fn set_runtime_dual_band_params(mut params: DualBandParams) {
    params.sanitize();
    RT_SUSTAIN_BITS.store(params.sustain.to_bits(), Ordering::Relaxed);
    RT_TEXTURE_BITS.store(params.texture.to_bits(), Ordering::Relaxed);
    RT_TEX_THRESH_BITS.store(params.tex_thresh.to_bits(), Ordering::Relaxed);
}

fn load_runtime_dual_band_params() -> DualBandParams {
    let mut params = DualBandParams {
        sustain: f32::from_bits(RT_SUSTAIN_BITS.load(Ordering::Relaxed)),
        texture: f32::from_bits(RT_TEXTURE_BITS.load(Ordering::Relaxed)),
        tex_thresh: f32::from_bits(RT_TEX_THRESH_BITS.load(Ordering::Relaxed)),
    };
    params.sanitize();
    params
}

/// Per-second peak diagnostics snapshot printed by `main.rs`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiagSnapshot {
    pub low_peak: f32,
    pub tex_spike: f32,
    pub out_peak: f32,
}

static DIAG_LOW_PEAK_BITS: AtomicU32 = AtomicU32::new(0);
static DIAG_TEX_SPIKE_BITS: AtomicU32 = AtomicU32::new(0);
static DIAG_OUT_PEAK_BITS: AtomicU32 = AtomicU32::new(0);

#[inline]
fn atomic_max_f32(slot: &AtomicU32, val: f32) {
    if !val.is_finite() || val <= 0.0 {
        return;
    }
    let mut cur_bits = slot.load(Ordering::Relaxed);
    loop {
        let cur = f32::from_bits(cur_bits);
        if val <= cur {
            return;
        }
        match slot.compare_exchange_weak(
            cur_bits,
            val.to_bits(),
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return,
            Err(next) => cur_bits = next,
        }
    }
}

/// Atomically reads and resets the accumulated peak diagnostics for the last interval.
pub fn take_diag_snapshot() -> DiagSnapshot {
    DiagSnapshot {
        low_peak: f32::from_bits(DIAG_LOW_PEAK_BITS.swap(0, Ordering::Relaxed)),
        tex_spike: f32::from_bits(DIAG_TEX_SPIKE_BITS.swap(0, Ordering::Relaxed)),
        out_peak: f32::from_bits(DIAG_OUT_PEAK_BITS.swap(0, Ordering::Relaxed)),
    }
}

/// Simple one-pole attack/release envelope follower.
#[derive(Debug, Clone, Copy)]
struct EnvelopeFollower {
    attack_coeff: f32,
    release_coeff: f32,
    value: f32,
}

impl EnvelopeFollower {
    fn new(sample_rate: u32, attack_ms: f32, release_ms: f32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        Self {
            attack_coeff: (-1.0 / (attack_ms.max(0.1) * 0.001 * sr)).exp(),
            release_coeff: (-1.0 / (release_ms.max(0.1) * 0.001 * sr)).exp(),
            value: 0.0,
        }
    }

    fn with_initial(mut self, initial: f32) -> Self {
        self.value = initial;
        self
    }

    #[inline]
    fn step(&mut self, input: f32) -> f32 {
        let coeff = if input > self.value {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.value = coeff * self.value + (1.0 - coeff) * input;
        self.value
    }
}

/// Real-time Dual-Band Hybrid Haptics DSP pipeline driving DualSense VCM actuators (Ch 3 & Ch 4).
///
/// - **Band 1 (Low-Frequency Trunk):** 20 Hz HPF -> 4th-order LPF (default 180 Hz) ->
///   fast/slow transient gate (crushes sustained BGM to `sustain`, passes impacts) ->
///   dynamics compressor -> `gain`.
/// - **Band 2 (Mid-High Texture Down-Synthesis):** independent L/R 650–2400 Hz bandpass ->
///   fast/slow transient spike detector -> `tex_thresh` noise gate & `powf(1.2)` curve ->
///   smoothed envelope (4 ms / 45 ms) modulating a pure **72 Hz sine carrier** * `texture`.
/// - **Safety Output:** `Band 1 + Band 2` -> mandatory `0.95 * (x / 0.95).tanh()` soft limiter.
pub struct DspPipeline {
    // Band 1: Low-frequency trunk filters
    hpf_l: DirectForm2Transposed<f64>,
    hpf_r: DirectForm2Transposed<f64>,
    lpf1_l: DirectForm2Transposed<f64>,
    lpf1_r: DirectForm2Transposed<f64>,
    lpf2_l: DirectForm2Transposed<f64>,
    lpf2_r: DirectForm2Transposed<f64>,
    // Band 1: Sustain/BGM suppressor envelopes & compressor
    low_env_fast: EnvelopeFollower,
    low_env_slow: EnvelopeFollower,
    low_gate_env: EnvelopeFollower,
    sustain: f32,
    compressor: StereoDynamicsCompressor,
    gain: f32,

    // Band 2: Mid-high 650-2400 Hz bandpass filters (independent L/R)
    tex_hp_l: DirectForm2Transposed<f64>,
    tex_hp_r: DirectForm2Transposed<f64>,
    tex_lp_l: DirectForm2Transposed<f64>,
    tex_lp_r: DirectForm2Transposed<f64>,
    // Band 2: Per-channel transient detectors & smoothers
    tex_fast_l: EnvelopeFollower,
    tex_fast_r: EnvelopeFollower,
    tex_slow_l: EnvelopeFollower,
    tex_slow_r: EnvelopeFollower,
    tex_out_env_l: EnvelopeFollower,
    tex_out_env_r: EnvelopeFollower,
    tex_thresh: f32,
    texture: f32,
    carrier_phase: f64,
    carrier_phase_inc: f64,

    // Output limiter & diagnostics
    limiter_ceiling: f32,
    record_diag: bool,
}

impl DspPipeline {
    /// Constructs a new dual-band DSP pipeline for the given sample rate (normally 48,000 Hz),
    /// loading the runtime dual-band parameters configured by `main.rs`.
    pub fn new(sample_rate: u32, config: DspConfig) -> Self {
        let dual_band = load_runtime_dual_band_params();
        Self::build(sample_rate, config, dual_band, true)
    }

    /// Constructs a pipeline with explicit [`DualBandParams`] without touching global state.
    #[cfg(test)]
    pub fn new_with_params(
        sample_rate: u32,
        config: DspConfig,
        dual_band: DualBandParams,
    ) -> Self {
        Self::build(sample_rate, config, dual_band, false)
    }

    fn build(
        sample_rate: u32,
        mut config: DspConfig,
        mut dual_band: DualBandParams,
        record_diag: bool,
    ) -> Self {
        config.sanitize();
        dual_band.sanitize();

        let sr_u32 = sample_rate.max(8_000);
        let fs = (sr_u32 as f64).hz();
        let nyquist_margin = (sr_u32 as f64) * 0.45;

        // Band 1: Mandatory >= 20 Hz HPF + configurable LPF (f64 precision)
        let hpf_hz = config.hpf_hz.max(MIN_HPF_HZ) as f64;
        let lpf_hz = (config.lpf_hz as f64).clamp(hpf_hz + 10.0, nyquist_margin);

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

        // Band 2: 650 Hz – 2400 Hz bandpass (cascaded 2nd-order Butterworth HPF + LPF)
        let tex_hp_hz = TEX_BP_LOW_HZ.min(nyquist_margin * 0.5);
        let tex_lp_hz = TEX_BP_HIGH_HZ.clamp(tex_hp_hz + 100.0, nyquist_margin);

        let tex_hp_coeffs = Coefficients::<f64>::from_params(
            Type::HighPass,
            fs,
            tex_hp_hz.hz(),
            Q_BUTTERWORTH_F64,
        )
        .expect("texture HPF coefficients must be valid");

        let tex_lp_coeffs = Coefficients::<f64>::from_params(
            Type::LowPass,
            fs,
            tex_lp_hz.hz(),
            Q_BUTTERWORTH_F64,
        )
        .expect("texture LPF coefficients must be valid");

        let compressor = StereoDynamicsCompressor::new(sr_u32, &config);

        Self {
            hpf_l: DirectForm2Transposed::<f64>::new(hpf_coeffs),
            hpf_r: DirectForm2Transposed::<f64>::new(hpf_coeffs),
            lpf1_l: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            lpf1_r: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            lpf2_l: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            lpf2_r: DirectForm2Transposed::<f64>::new(lpf_coeffs),
            low_env_fast: EnvelopeFollower::new(sr_u32, 5.0, 30.0),
            low_env_slow: EnvelopeFollower::new(sr_u32, 150.0, 500.0),
            low_gate_env: EnvelopeFollower::new(sr_u32, 3.0, 40.0).with_initial(dual_band.sustain),
            sustain: dual_band.sustain,
            compressor,
            gain: config.gain,

            tex_hp_l: DirectForm2Transposed::<f64>::new(tex_hp_coeffs),
            tex_hp_r: DirectForm2Transposed::<f64>::new(tex_hp_coeffs),
            tex_lp_l: DirectForm2Transposed::<f64>::new(tex_lp_coeffs),
            tex_lp_r: DirectForm2Transposed::<f64>::new(tex_lp_coeffs),
            tex_fast_l: EnvelopeFollower::new(sr_u32, 2.0, 18.0),
            tex_fast_r: EnvelopeFollower::new(sr_u32, 2.0, 18.0),
            tex_slow_l: EnvelopeFollower::new(sr_u32, 120.0, 350.0),
            tex_slow_r: EnvelopeFollower::new(sr_u32, 120.0, 350.0),
            tex_out_env_l: EnvelopeFollower::new(sr_u32, 4.0, 45.0),
            tex_out_env_r: EnvelopeFollower::new(sr_u32, 4.0, 45.0),
            tex_thresh: dual_band.tex_thresh,
            texture: dual_band.texture,
            carrier_phase: 0.0,
            carrier_phase_inc: TAU * TEX_CARRIER_HZ / (sr_u32 as f64),

            limiter_ceiling: config.limiter_ceiling.min(HARD_LIMITER_CEILING),
            record_diag,
        }
    }

    /// Processes a single stereo frame `[left, right]` and returns the safe VCM actuator frame
    /// destined for DualSense Channels 3 (Back Left) and 4 (Back Right).
    #[inline]
    pub fn process_frame(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let in_l = sanitize_sample(frame[0]) as f64;
        let in_r = sanitize_sample(frame[1]) as f64;

        // =====================================================================
        // Band 1: Low-Frequency Trunk (20Hz HPF -> LPF -> BGM Sustain Gate -> Comp -> Gain)
        // =====================================================================
        let hp_l = self.hpf_l.run(in_l);
        let hp_r = self.hpf_r.run(in_r);

        let lp_l = self.lpf2_l.run(self.lpf1_l.run(hp_l)) as f32;
        let lp_r = self.lpf2_r.run(self.lpf1_r.run(hp_r)) as f32;

        let low_abs = lp_l.abs().max(lp_r.abs());
        let env_fast = self.low_env_fast.step(low_abs);
        let env_slow = self.low_env_slow.step(low_abs);

        let low_gate = if self.sustain >= 0.9999 {
            1.0
        } else {
            let steady_thresh = env_slow * LOW_SUSTAIN_RATIO;
            let target_gate = if env_fast <= steady_thresh || env_fast <= 1e-6 {
                self.sustain
            } else {
                // Smoothly open from `sustain` to 1.0 as transient rises above 1.35x slow envelope
                let excess = env_fast - steady_thresh;
                let span = (env_slow * 0.65).max(1e-4);
                let open = smoothstep(excess / span);
                self.sustain + (1.0 - self.sustain) * open
            };
            self.low_gate_env.step(target_gate)
        };

        let [comp_l, comp_r] = self.compressor.process([lp_l, lp_r]);
        let band1_l = comp_l * low_gate * self.gain;
        let band1_r = comp_r * low_gate * self.gain;

        // =====================================================================
        // Band 2: Mid-High Texture Down-Synthesis (650–2400 Hz -> 72 Hz Pure Sine)
        // =====================================================================
        let bp_l = self.tex_lp_l.run(self.tex_hp_l.run(in_l)) as f32;
        let bp_r = self.tex_lp_r.run(self.tex_hp_r.run(in_r)) as f32;

        let tex_fast_l = self.tex_fast_l.step(bp_l.abs());
        let tex_slow_l = self.tex_slow_l.step(bp_l.abs());
        let tex_fast_r = self.tex_fast_r.step(bp_r.abs());
        let tex_slow_r = self.tex_slow_r.step(bp_r.abs());

        let spike_l = (tex_fast_l - tex_slow_l * TEX_SPIKE_RATIO).max(0.0);
        let spike_r = (tex_fast_r - tex_slow_r * TEX_SPIKE_RATIO).max(0.0);

        let raw_l = ((spike_l - self.tex_thresh) * 10.0).clamp(0.0, 1.0);
        let raw_r = ((spike_r - self.tex_thresh) * 10.0).clamp(0.0, 1.0);

        let shaped_l = raw_l.powf(1.2);
        let shaped_r = raw_r.powf(1.2);

        let smooth_tex_l = self.tex_out_env_l.step(shaped_l);
        let smooth_tex_r = self.tex_out_env_r.step(shaped_r);

        let carrier = self.carrier_phase.sin() as f32;
        self.carrier_phase += self.carrier_phase_inc;
        if self.carrier_phase >= TAU {
            self.carrier_phase -= TAU;
        }

        let band2_l = smooth_tex_l * carrier * self.texture;
        let band2_r = smooth_tex_r * carrier * self.texture;

        // =====================================================================
        // Mix & Mandatory Soft Limiter (0.95 * tanh(x / 0.95))
        // =====================================================================
        let out_l = soft_limit(band1_l + band2_l, self.limiter_ceiling);
        let out_r = soft_limit(band1_r + band2_r, self.limiter_ceiling);

        if self.record_diag {
            atomic_max_f32(&DIAG_LOW_PEAK_BITS, low_abs);
            atomic_max_f32(&DIAG_TEX_SPIKE_BITS, spike_l.max(spike_r));
            atomic_max_f32(&DIAG_OUT_PEAK_BITS, out_l.abs().max(out_r.abs()));
        }

        [out_l, out_r]
    }
}

/// Stereo-linked upward/downward dynamics compressor.
///
/// - Below `threshold_db` (above `noise_floor_db`): applies smooth upward boost so subtle
///   details and dialogue chest resonance register cleanly on the VCMs.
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
        self.smoothed_gain = self.gain_smooth_coeff * self.smoothed_gain
            + (1.0 - self.gain_smooth_coeff) * target_gain_lin;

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

    fn band1_only_params(sustain: f32) -> DualBandParams {
        DualBandParams {
            sustain,
            texture: 0.0,
            tex_thresh: DEFAULT_TEX_THRESH,
        }
    }

    fn sine_rms(dsp: &mut DspPipeline, freq_hz: f32, amp: f32, frames: usize) -> f32 {
        let mut sum_sq = 0.0_f64;
        let skip = frames / 2;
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
        let mut dsp = DspPipeline::new_with_params(SR, cfg, band1_only_params(1.0));
        let mut last = [0.0f32; 2];
        for _ in 0..24_000 {
            last = dsp.process_frame([1.0, -1.0]);
        }
        assert!(last[0].abs() < 1e-3, "DC not removed on L: {}", last[0]);
        assert!(last[1].abs() < 1e-3, "DC not removed on R: {}", last[1]);
    }

    #[test]
    fn band1_lpf_passes_low_band_and_rejects_harsh_treble() {
        let cfg = DspConfig {
            hpf_hz: 20.0,
            lpf_hz: 180.0,
            compress: 0.0,
            gain: 1.0,
            ..DspConfig::default()
        };
        let mut dsp_low = DspPipeline::new_with_params(SR, cfg.clone(), band1_only_params(1.0));
        let mut dsp_high = DspPipeline::new_with_params(SR, cfg, band1_only_params(1.0));

        let low_rms = sine_rms(&mut dsp_low, 80.0, 0.3, 24_000);
        let high_rms = sine_rms(&mut dsp_high, 4_000.0, 0.3, 24_000);

        assert!(low_rms > 0.15, "80 Hz passband too weak: {low_rms}");
        assert!(
            high_rms < 0.001,
            "4 kHz treble should be heavily attenuated, got {high_rms}"
        );
    }

    #[test]
    fn band1_crushes_sustained_bgm_but_passes_transient_impact() {
        let cfg = DspConfig {
            hpf_hz: 20.0,
            lpf_hz: 180.0,
            compress: 0.0,
            gain: 1.0,
            ..DspConfig::default()
        };
        let mut dsp = DspPipeline::new_with_params(SR, cfg, band1_only_params(0.05));

        // 1. Feed 1.5 seconds of steady 80 Hz BGM bass -> should settle to ~5% sustain
        let mut bgm_peak = 0.0f32;
        for i in 0..72_000 {
            let s = 0.4 * (2.0 * PI * 80.0 * (i as f32) / (SR as f32)).sin();
            let [l, _] = dsp.process_frame([s, s]);
            if i >= 60_000 {
                bgm_peak = bgm_peak.max(l.abs());
            }
        }
        assert!(
            bgm_peak < 0.04,
            "sustained BGM should be crushed near sustain=0.05, got peak={bgm_peak}"
        );

        // 2. Now hit with a sudden 1.0 amplitude impact burst (80 ms) -> gate should open wide
        let mut impact_peak = 0.0f32;
        for i in 0..3_840 {
            let s = 0.9 * (2.0 * PI * 80.0 * (i as f32) / (SR as f32)).sin();
            let [l, _] = dsp.process_frame([s, s]);
            impact_peak = impact_peak.max(l.abs());
        }
        assert!(
            impact_peak > 0.35,
            "transient impact should pass strongly, got peak={impact_peak}"
        );
    }

    #[test]
    fn band2_synthesizes_72hz_stereo_footstep_and_ignores_steady_tone() {
        let cfg = DspConfig {
            hpf_hz: 20.0,
            lpf_hz: 180.0,
            compress: 0.0,
            gain: 0.0, // isolate Band 2 completely
            ..DspConfig::default()
        };
        let params = DualBandParams {
            sustain: 0.05,
            texture: 0.50,
            tex_thresh: 0.0025,
        };
        let mut dsp = DspPipeline::new_with_params(SR, cfg, params);

        // 1. Sustained 1200 Hz tone for 1.5s -> spike should settle to ~0
        let mut steady_peak = 0.0f32;
        for i in 0..72_000 {
            let s = 0.25 * (2.0 * PI * 1200.0 * (i as f32) / (SR as f32)).sin();
            let [l, r] = dsp.process_frame([s, s]);
            if i >= 60_000 {
                steady_peak = steady_peak.max(l.abs().max(r.abs()));
            }
        }
        assert!(
            steady_peak < 0.01,
            "Band 2 must ignore steady mid-high tones, got peak={steady_peak}"
        );

        // 2. Silence gap so envelopes settle, then a crisp LEFT-only 1500 Hz footstep tap (20 ms)
        for _ in 0..48_000 {
            dsp.process_frame([0.0, 0.0]);
        }

        let mut left_peak = 0.0f32;
        let mut right_peak = 0.0f32;
        let mut zero_crossings = 0usize;
        let mut prev_l = 0.0f32;
        // 20 ms tap + 80 ms ring-out = 100 ms (4800 samples)
        for i in 0..4_800 {
            let tap = if i < 960 {
                0.35 * (2.0 * PI * 1500.0 * (i as f32) / (SR as f32)).sin()
            } else {
                0.0
            };
            let [l, r] = dsp.process_frame([tap, 0.0]);
            left_peak = left_peak.max(l.abs());
            right_peak = right_peak.max(r.abs());
            if i > 0 && ((prev_l <= 0.0 && l > 0.0) || (prev_l >= 0.0 && l < 0.0)) {
                zero_crossings += 1;
            }
            prev_l = l;
        }

        assert!(
            left_peak > 0.08,
            "Band 2 should trigger strong 72 Hz tap on Left channel, got {left_peak}"
        );
        assert!(
            right_peak < 1e-6,
            "Band 2 must preserve L/R separation, got Right={right_peak}"
        );
        // 72 Hz over 0.1 s has ~14.4 zero-crossings (vs 300 for 1500 Hz), proving pure low-freq synthesis
        assert!(
            (8..=22).contains(&zero_crossings),
            "expected ~72 Hz carrier (~14 zero crossings in 100 ms), got {zero_crossings}"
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

        let quiet_amp = 0.016;
        let quiet_bypass = sine_rms(
            &mut DspPipeline::new_with_params(SR, bypass_cfg.clone(), band1_only_params(1.0)),
            90.0,
            quiet_amp,
            24_000,
        );
        let quiet_comp = sine_rms(
            &mut DspPipeline::new_with_params(SR, comp_cfg.clone(), band1_only_params(1.0)),
            90.0,
            quiet_amp,
            24_000,
        );
        assert!(
            quiet_comp > quiet_bypass * 1.4,
            "expected upward boost on quiet signal: comp={quiet_comp}, bypass={quiet_bypass}"
        );

        let loud_amp = 0.9;
        let loud_bypass = sine_rms(
            &mut DspPipeline::new_with_params(SR, bypass_cfg, band1_only_params(1.0)),
            90.0,
            loud_amp,
            24_000,
        );
        let loud_comp = sine_rms(
            &mut DspPipeline::new_with_params(SR, comp_cfg, band1_only_params(1.0)),
            90.0,
            loud_amp,
            24_000,
        );
        assert!(
            loud_comp < loud_bypass * 0.75,
            "expected downward attenuation on loud signal: comp={loud_comp}, bypass={loud_bypass}"
        );
    }

    #[test]
    fn compressor_keeps_silence_below_noise_floor_quiet() {
        let mut dsp = DspPipeline::new_with_params(SR, DspConfig::default(), DualBandParams::default());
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
        let params = DualBandParams {
            sustain: 1.0,
            texture: 2.0,
            tex_thresh: 0.0,
        };
        let mut dsp = DspPipeline::new_with_params(SR, cfg, params);
        for i in 0..4_800 {
            let s = 10.0 * (2.0 * PI * 60.0 * (i as f32) / (SR as f32)).sin()
                + 5.0 * (2.0 * PI * 1500.0 * (i as f32) / (SR as f32)).sin();
            let [l, r] = dsp.process_frame([s, -s]);
            assert!(l.is_finite() && l.abs() <= HARD_LIMITER_CEILING);
            assert!(r.is_finite() && r.abs() <= HARD_LIMITER_CEILING);
        }

        let [l, r] = dsp.process_frame([f32::NAN, f32::INFINITY]);
        assert!(l.is_finite() && l.abs() <= HARD_LIMITER_CEILING);
        assert!(r.is_finite() && r.abs() <= HARD_LIMITER_CEILING);
    }
}
