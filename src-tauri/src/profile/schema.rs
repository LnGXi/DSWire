use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Target audio sample rate for DualSense USB haptics (48 kHz).
pub const TARGET_SAMPLE_RATE: u32 = 48_000;

/// Mandatory minimum high-pass filter cutoff (Hz) to strip DC offset and protect VCM actuators.
pub const MIN_HPF_HZ: f32 = 20.0;

/// Mandatory maximum soft-limiter ceiling to prevent VCM hard-clipping and overheating.
pub const HARD_LIMITER_CEILING: f32 = 0.95;

/// Maximum permitted output gain multiplier.
pub const MAX_GAIN: f32 = 2.0;

/// Verified Phase 1 sweet-spot defaults for DualSense low-frequency haptics boost.
pub const DEFAULT_GAIN: f32 = 1.0;
pub const DEFAULT_LPF_HZ: f32 = 175.0;
pub const DEFAULT_COMPRESS: f32 = 0.55;

/// Top-level DSWire profile configuration loaded from TOML.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub description: String,
    pub dsp: DspConfig,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "Default Overlay".to_string(),
            description: "Phase 1 verified sweet-spot low-frequency boost for wired USB DualSense"
                .to_string(),
            dsp: DspConfig::default(),
        }
    }
}

impl Profile {
    /// Loads and validates a TOML profile from disk.
    #[allow(dead_code)]
    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path_ref = path.as_ref();
        let raw = fs::read_to_string(path_ref)
            .with_context(|| format!("Failed to read profile file: {}", path_ref.display()))?;
        let mut profile: Self = toml::from_str(&raw)
            .with_context(|| format!("Failed to parse TOML profile: {}", path_ref.display()))?;
        profile.dsp.sanitize();
        Ok(profile)
    }
}

/// DSP pipeline configuration for DualSense VCM haptics channels (Ch 3 & Ch 4).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DspConfig {
    /// High-pass filter cutoff frequency in Hz (enforced >= 20.0 Hz).
    pub hpf_hz: f32,
    /// Low-pass filter cutoff frequency in Hz (default 175.0 Hz).
    pub lpf_hz: f32,
    /// Normalized dynamics compression intensity (0.0 = bypass, 1.0 = full; default 0.55).
    pub compress: f32,
    /// Downward compression threshold in dBFS (default -20.0 dB).
    pub threshold_db: f32,
    /// Downward compression ratio at full compression (default 4.0).
    pub ratio: f32,
    /// Maximum upward boost in dB for quiet details (default 12.0 dB).
    pub upward_boost_db: f32,
    /// Noise floor in dBFS below which upward boost tapers to 0 dB (default -56.0 dB).
    pub noise_floor_db: f32,
    /// Envelope attack time in milliseconds (default 5.0 ms).
    pub attack_ms: f32,
    /// Envelope release time in milliseconds (default 85.0 ms).
    pub release_ms: f32,
    /// Output gain multiplier (0.0 to 2.0, default 1.0).
    pub gain: f32,
    /// Soft limiter ceiling (enforced within (0.0, 0.95]).
    pub limiter_ceiling: f32,
}

impl Default for DspConfig {
    fn default() -> Self {
        Self {
            hpf_hz: MIN_HPF_HZ,
            lpf_hz: DEFAULT_LPF_HZ,
            compress: DEFAULT_COMPRESS,
            threshold_db: -20.0,
            ratio: 4.0,
            upward_boost_db: 12.0,
            noise_floor_db: -56.0,
            attack_ms: 5.0,
            release_ms: 85.0,
            gain: DEFAULT_GAIN,
            limiter_ceiling: HARD_LIMITER_CEILING,
        }
    }
}

impl DspConfig {
    /// Clamps all DSP parameters to safe hardware and numerical bounds.
    ///
    /// Enforces mandatory DualSense VCM safety constraints:
    /// - `hpf_hz >= 20.0` (DC offset removal)
    /// - `limiter_ceiling <= 0.95` (soft-limiter protection)
    /// - `gain` in `[0.0, 2.0]`
    pub fn sanitize(&mut self) {
        if !self.hpf_hz.is_finite() {
            self.hpf_hz = MIN_HPF_HZ;
        }
        self.hpf_hz = self.hpf_hz.clamp(MIN_HPF_HZ, 120.0);

        if !self.lpf_hz.is_finite() {
            self.lpf_hz = DEFAULT_LPF_HZ;
        }
        // Keep LPF strictly above HPF and well below Nyquist (24 kHz)
        let min_lpf = (self.hpf_hz + 20.0).max(40.0);
        self.lpf_hz = self.lpf_hz.clamp(min_lpf, 1_000.0);

        if !self.compress.is_finite() {
            self.compress = DEFAULT_COMPRESS;
        }
        self.compress = self.compress.clamp(0.0, 1.0);

        if !self.threshold_db.is_finite() {
            self.threshold_db = -20.0;
        }
        self.threshold_db = self.threshold_db.clamp(-48.0, -3.0);

        if !self.ratio.is_finite() {
            self.ratio = 4.0;
        }
        self.ratio = self.ratio.clamp(1.0, 20.0);

        if !self.upward_boost_db.is_finite() {
            self.upward_boost_db = 12.0;
        }
        self.upward_boost_db = self.upward_boost_db.clamp(0.0, 18.0);

        if !self.noise_floor_db.is_finite() {
            self.noise_floor_db = -56.0;
        }
        self.noise_floor_db = self
            .noise_floor_db
            .clamp(-80.0, (self.threshold_db - 6.0).max(-80.0));

        if !self.attack_ms.is_finite() {
            self.attack_ms = 5.0;
        }
        self.attack_ms = self.attack_ms.clamp(0.5, 100.0);

        if !self.release_ms.is_finite() {
            self.release_ms = 85.0;
        }
        self.release_ms = self.release_ms.clamp(10.0, 1_000.0);

        if !self.gain.is_finite() {
            self.gain = DEFAULT_GAIN;
        }
        self.gain = self.gain.clamp(0.0, MAX_GAIN);

        if !self.limiter_ceiling.is_finite() {
            self.limiter_ceiling = HARD_LIMITER_CEILING;
        }
        self.limiter_ceiling = self.limiter_ceiling.clamp(0.1, HARD_LIMITER_CEILING);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dsp_uses_verified_sweet_spot() {
        let cfg = DspConfig::default();
        assert_eq!(cfg.hpf_hz, 20.0);
        assert_eq!(cfg.lpf_hz, 175.0);
        assert!((cfg.compress - 0.55).abs() < 1e-6);
        assert!((cfg.gain - 1.0).abs() < 1e-6);
        assert!((cfg.limiter_ceiling - 0.95).abs() < 1e-6);
    }

    #[test]
    fn default_profile_toml_parses_cleanly() {
        let toml_text = include_str!("../../../profiles/default.toml");
        let mut profile: Profile = toml::from_str(toml_text).expect("valid default.toml");
        profile.dsp.sanitize();
        assert!(profile.dsp.hpf_hz >= MIN_HPF_HZ);
        assert!(profile.dsp.limiter_ceiling <= HARD_LIMITER_CEILING);
    }

    #[test]
    fn sanitize_enforces_hardware_safety_bounds() {
        let mut cfg = DspConfig {
            hpf_hz: 5.0,
            lpf_hz: 10.0,
            compress: 5.0,
            gain: 9.0,
            limiter_ceiling: 1.5,
            ..DspConfig::default()
        };
        cfg.sanitize();
        assert!(cfg.hpf_hz >= MIN_HPF_HZ);
        assert!(cfg.lpf_hz >= cfg.hpf_hz + 20.0);
        assert!(cfg.compress <= 1.0);
        assert!(cfg.gain <= MAX_GAIN);
        assert!(cfg.limiter_ceiling <= HARD_LIMITER_CEILING);
    }
}
