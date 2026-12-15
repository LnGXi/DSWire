mod audio;
mod device;
mod profile;

use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use clap::Parser;
use rtrb::RingBuffer;
use tracing_subscriber::EnvFilter;

use crate::audio::capture::{resolve_target_process, spawn_capture_thread};
use crate::audio::dsp::{
    set_runtime_dual_band_params, take_diag_snapshot, DualBandParams, DEFAULT_SUSTAIN,
    DEFAULT_TEXTURE, DEFAULT_TEX_THRESH,
};
use crate::audio::output::spawn_output_thread;
use crate::device::{check_dualsense_health, list_render_endpoints, print_render_endpoints};
use crate::profile::{DspConfig, Profile, TARGET_SAMPLE_RATE};

/// Ring buffer capacity: ~80 ms of stereo 48 kHz float audio (capture bounds backlog to ~40 ms).
const RING_BUFFER_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize / 12) * 2;

const DEFAULT_GAIN: f32 = 0.50;
const DEFAULT_LPF_HZ: f32 = 180.0;
const DEFAULT_COMPRESS: f32 = 0.65;

/// DSWire — Wired-only (USB) DualSense dual-band hybrid haptics engine for Windows 10/11.
#[derive(Debug, Parser)]
#[command(
    name = "dswire",
    version,
    about = "Wired-only USB DualSense dual-band hybrid haptics engine (WASAPI Process Loopback -> 4ch Shared Mode Ch3/4)"
)]
struct Cli {
    /// Target game executable name to capture via WASAPI Process Loopback (e.g., tlou-ii.exe).
    #[arg(short = 'p', long = "process", value_name = "EXE", conflicts_with = "pid")]
    process: Option<String>,

    /// Target process ID to capture via WASAPI Process Loopback.
    #[arg(long = "pid", value_name = "PID", conflicts_with = "process")]
    pid: Option<u32>,

    /// Optional TOML profile path (defaults to built-in dual-band preset).
    #[arg(long = "profile", value_name = "PATH")]
    profile: Option<PathBuf>,

    /// Band 1 low-frequency trunk gain multiplier (0.0 to 2.0; default 0.50).
    #[arg(long = "gain", value_name = "FLOAT")]
    gain: Option<f32>,

    /// Band 1 low-pass filter cutoff frequency in Hz (default 180.0).
    #[arg(long = "lpf", value_name = "HZ")]
    lpf: Option<f32>,

    /// Band 1 high-pass filter cutoff frequency in Hz (mandatory >= 20 Hz for VCM protection; default 20).
    #[arg(long = "hpf", value_name = "HZ")]
    hpf: Option<f32>,

    /// Band 1 dynamics compressor intensity (0.0 = bypass, 1.0 = max; default 0.65).
    #[arg(long = "compress", value_name = "FLOAT")]
    compress: Option<f32>,

    /// Band 1 steady-state (sustained BGM) gain floor (0.0 to 1.0; default 0.05).
    #[arg(long = "sustain", value_name = "FLOAT")]
    sustain: Option<f32>,

    /// Band 2 mid-high texture 72 Hz synthesis gain (0.0 to 2.0; default 0.50).
    #[arg(long = "texture", value_name = "FLOAT")]
    texture: Option<f32>,

    /// Band 2 mid-high transient spike noise floor threshold (default 0.0025).
    #[arg(long = "tex-thresh", value_name = "FLOAT")]
    tex_thresh: Option<f32>,

    /// Optional substring filter to select a specific non-Bluetooth 4-channel playback device.
    #[arg(long = "device", value_name = "NAME")]
    device: Option<String>,

    /// List all Windows audio playback endpoints with DualSense readiness status and exit.
    #[arg(long = "list-devices")]
    list_devices: bool,

    /// Run DualSense USB 4-channel health diagnostics and exit.
    #[arg(long = "check-device")]
    check_device: bool,

    /// Send a short synthetic Left/Right/Both 72 Hz test pulse to DualSense Ch3/4 and exit.
    #[arg(long = "test-pulse")]
    test_pulse: bool,

    /// Enable verbose debug logging.
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,
}

fn init_logging(verbose: bool) {
    let default_level = if verbose { "debug" } else { "info" };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("dswire={default_level}")));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

fn build_effective_config(cli: &Cli) -> Result<(Profile, DualBandParams)> {
    let mut profile = if let Some(ref path) = cli.profile {
        Profile::load_from_path(path)?
    } else {
        let mut p = Profile::default();
        p.dsp.lpf_hz = DEFAULT_LPF_HZ;
        p.dsp.compress = DEFAULT_COMPRESS;
        p.dsp.gain = DEFAULT_GAIN;
        p
    };

    if let Some(gain) = cli.gain {
        profile.dsp.gain = gain;
    }
    if let Some(lpf) = cli.lpf {
        profile.dsp.lpf_hz = lpf;
    }
    if let Some(hpf) = cli.hpf {
        profile.dsp.hpf_hz = hpf;
    }
    if let Some(compress) = cli.compress {
        profile.dsp.compress = compress;
    }
    profile.dsp.sanitize();

    let mut dual_band = DualBandParams {
        sustain: cli.sustain.unwrap_or(DEFAULT_SUSTAIN),
        texture: cli.texture.unwrap_or(DEFAULT_TEXTURE),
        tex_thresh: cli.tex_thresh.unwrap_or(DEFAULT_TEX_THRESH),
    };
    dual_band.sanitize();

    Ok((profile, dual_band))
}

fn run_test_pulse(device_filter: Option<&str>) -> Result<()> {
    let endpoint = check_dualsense_health(device_filter)?;
    println!(
        "Running DualSense Ch3/4 VCM test pulse on \"{}\" (Left -> Right -> Both @ 72 Hz)...",
        endpoint.name
    );

    // Configure clean low-band passthrough so the 72 Hz pulse is felt crisply without gating.
    set_runtime_dual_band_params(DualBandParams {
        sustain: 1.0,
        texture: 0.0,
        tex_thresh: DEFAULT_TEX_THRESH,
    });
    let mut test_dsp = DspConfig {
        lpf_hz: 180.0,
        compress: 0.0,
        gain: 0.80,
        ..DspConfig::default()
    };
    test_dsp.sanitize();

    let running = Arc::new(AtomicBool::new(true));
    let (mut producer, consumer) = RingBuffer::<f32>::new(RING_BUFFER_SAMPLES);
    let output_handle = spawn_output_thread(endpoint, test_dsp, consumer, Arc::clone(&running))?;

    // Segments: (duration_ms, left_amp, right_amp)
    let segments: &[(u32, f32, f32)] = &[
        (250, 0.75, 0.0),  // Left VCM (Ch 3)
        (200, 0.0, 0.0),   // Gap
        (250, 0.0, 0.75),  // Right VCM (Ch 4)
        (200, 0.0, 0.0),   // Gap
        (350, 0.75, 0.75), // Both VCMs (Ch 3 + Ch 4)
        (150, 0.0, 0.0),   // Clean release tail
    ];

    let mut sample_idx: u64 = 0;
    for &(dur_ms, amp_l, amp_r) in segments {
        let total_frames = (TARGET_SAMPLE_RATE as u64 * dur_ms as u64) / 1_000;
        for f in 0..total_frames {
            if !running.load(Ordering::Relaxed) {
                break;
            }
            // 10 ms fade-in / fade-out envelope to prevent clicks
            let fade_frames = (TARGET_SAMPLE_RATE / 100) as u64;
            let env = if f < fade_frames {
                f as f32 / fade_frames as f32
            } else if f + fade_frames > total_frames {
                (total_frames - f) as f32 / fade_frames as f32
            } else {
                1.0
            };
            let carrier = (TAU * 72.0 * (sample_idx as f32) / (TARGET_SAMPLE_RATE as f32)).sin();
            let l = amp_l * env * carrier;
            let r = amp_r * env * carrier;

            while producer.slots() < 2 && running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(2));
            }
            if !running.load(Ordering::Relaxed) {
                break;
            }
            let _ = producer.push(l);
            let _ = producer.push(r);
            sample_idx += 1;
        }
    }

    // Let remaining buffered frames play out before stopping.
    thread::sleep(Duration::from_millis(100));
    running.store(false, Ordering::SeqCst);

    let output_res = output_handle
        .join()
        .map_err(|_| anyhow::anyhow!("Output thread panicked during test pulse"))?;
    output_res?;

    println!("Test pulse complete.");
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    if cli.list_devices {
        let endpoints = list_render_endpoints()?;
        print_render_endpoints(&endpoints);
        return Ok(());
    }

    if cli.check_device {
        let endpoint = check_dualsense_health(cli.device.as_deref())?;
        let mask_info = endpoint
            .channel_mask
            .map(|m| format!(" (mask 0x{m:X})"))
            .unwrap_or_default();
        println!(
            "DualSense health check PASSED:\n  Device:      {}\n  Channels:    {} (Quadraphonic{})\n  Sample Rate: {} Hz\n  Endpoint ID: {}",
            endpoint.name, endpoint.channels, mask_info, endpoint.sample_rate, endpoint.id
        );
        return Ok(());
    }

    if cli.test_pulse {
        return run_test_pulse(cli.device.as_deref());
    }

    if cli.process.is_none() && cli.pid.is_none() {
        bail!(
            "Missing target process. Specify `--process <name.exe>` or `--pid <PID>`, \
             or run `--list-devices` / `--test-pulse`.\n\
             Example:\n  dswire.exe --process tlou-ii.exe --gain 0.50 --lpf 180 --compress 0.65 --sustain 0.05 --texture 0.50 --tex-thresh 0.0025"
        );
    }

    let (profile, dual_band) = build_effective_config(&cli)?;
    set_runtime_dual_band_params(dual_band);
    let _ = take_diag_snapshot();

    // Step 1: Verify wired USB DualSense playback endpoint is active and 4-channel (Quadraphonic)
    let endpoint = check_dualsense_health(cli.device.as_deref())?;
    tracing::info!(
        device = %endpoint.name,
        channels = endpoint.channels,
        sample_rate = endpoint.sample_rate,
        "DualSense USB 4-channel health check passed"
    );

    // Step 2: Resolve target game process PID
    let target = resolve_target_process(cli.process.as_deref(), cli.pid)?;
    tracing::info!(
        process = %target.name,
        pid = target.pid,
        hpf_hz = profile.dsp.hpf_hz,
        lpf_hz = profile.dsp.lpf_hz,
        compress = profile.dsp.compress,
        gain = profile.dsp.gain,
        sustain = dual_band.sustain,
        texture = dual_band.texture,
        tex_thresh = dual_band.tex_thresh,
        limiter_ceiling = profile.dsp.limiter_ceiling,
        "Starting DSWire Dual-Band Hybrid Haptics overlay"
    );

    // Step 3: Set up graceful Ctrl+C shutdown flag
    let running = Arc::new(AtomicBool::new(true));
    {
        let running_ctrlc = Arc::clone(&running);
        ctrlc::set_handler(move || {
            if running_ctrlc.swap(false, Ordering::SeqCst) {
                eprintln!("\nCtrl+C received — stopping DualSense haptics stream cleanly...");
            }
        })
        .context("Failed to register Ctrl+C signal handler")?;
    }

    // Step 4: Wire lock-free SPSC ring buffer between WASAPI Process Loopback capture and 4-ch output
    let (producer, consumer) = RingBuffer::<f32>::new(RING_BUFFER_SAMPLES);

    let output_handle = spawn_output_thread(
        endpoint,
        profile.dsp.clone(),
        consumer,
        Arc::clone(&running),
    )?;

    let capture_handle = match spawn_capture_thread(target.pid, producer, Arc::clone(&running)) {
        Ok(h) => h,
        Err(err) => {
            running.store(false, Ordering::SeqCst);
            let _ = output_handle.join();
            return Err(err);
        }
    };

    println!(
        "DSWire active: [{} (PID {})] -> DualSense Ch3/4 | HPF {:.0}Hz | LPF {:.0}Hz | Comp {:.2} | Gain {:.2} | Sustain {:.2} | Texture {:.2} (thresh {:.4}) | Limiter <= {:.2}",
        target.name,
        target.pid,
        profile.dsp.hpf_hz,
        profile.dsp.lpf_hz,
        profile.dsp.compress,
        profile.dsp.gain,
        dual_band.sustain,
        dual_band.texture,
        dual_band.tex_thresh,
        profile.dsp.limiter_ceiling
    );
    println!("Press Ctrl+C to stop.");

    // Wait cleanly until Ctrl+C or either audio worker signals termination, printing 1s diagnostics
    let mut last_diag = Instant::now();
    while running.load(Ordering::Relaxed) {
        if capture_handle.is_finished() || output_handle.is_finished() {
            running.store(false, Ordering::SeqCst);
            break;
        }
        if last_diag.elapsed() >= Duration::from_secs(1) {
            let diag = take_diag_snapshot();
            println!(
                "[DIAG] low_peak={:.3} | tex_spike={:.3} | out_peak={:.3}",
                diag.low_peak, diag.tex_spike, diag.out_peak
            );
            last_diag = Instant::now();
        }
        thread::sleep(Duration::from_millis(50));
    }

    let capture_res = capture_handle
        .join()
        .map_err(|_| anyhow::anyhow!("Capture thread panicked"))?;
    let output_res = output_handle
        .join()
        .map_err(|_| anyhow::anyhow!("Output thread panicked"))?;

    capture_res?;
    output_res?;

    tracing::info!("DSWire shut down cleanly");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_dual_band_parameters_and_defaults() {
        let cli = Cli::try_parse_from(["dswire.exe", "--process", "tlou-ii.exe"])
            .expect("CLI should parse minimal command");
        let (profile, dual_band) = build_effective_config(&cli).expect("config should build");
        assert_eq!(profile.dsp.hpf_hz, 20.0);
        assert_eq!(profile.dsp.lpf_hz, 180.0);
        assert!((profile.dsp.compress - 0.65).abs() < 1e-6);
        assert!((profile.dsp.gain - 0.50).abs() < 1e-6);
        assert!((dual_band.sustain - 0.05).abs() < 1e-6);
        assert!((dual_band.texture - 0.50).abs() < 1e-6);
        assert!((dual_band.tex_thresh - 0.0025).abs() < 1e-6);

        let cli_full = Cli::try_parse_from([
            "dswire.exe",
            "--pid",
            "39844",
            "--gain",
            "0.4",
            "--lpf",
            "160",
            "--compress",
            "0.7",
            "--sustain",
            "0.08",
            "--texture",
            "0.85",
            "--tex-thresh",
            "0.003",
        ])
        .expect("CLI should parse all dual-band overrides");
        let (p2, db2) = build_effective_config(&cli_full).expect("config should build");
        assert_eq!(cli_full.pid, Some(39844));
        assert!((p2.dsp.gain - 0.4).abs() < 1e-6);
        assert!((p2.dsp.lpf_hz - 160.0).abs() < 1e-6);
        assert!((p2.dsp.compress - 0.7).abs() < 1e-6);
        assert!((db2.sustain - 0.08).abs() < 1e-6);
        assert!((db2.texture - 0.85).abs() < 1e-6);
        assert!((db2.tex_thresh - 0.003).abs() < 1e-6);
    }

    #[test]
    fn cli_parses_list_devices_and_test_pulse() {
        let list = Cli::try_parse_from(["dswire.exe", "--list-devices"]).unwrap();
        assert!(list.list_devices);

        let pulse = Cli::try_parse_from(["dswire.exe", "--test-pulse"]).unwrap();
        assert!(pulse.test_pulse);
    }
}
