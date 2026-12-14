mod audio;
mod device;
mod profile;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::Parser;
use rtrb::RingBuffer;
use tracing_subscriber::EnvFilter;

use crate::audio::capture::{resolve_target_process, spawn_capture_thread};
use crate::audio::output::spawn_output_thread;
use crate::device::{check_dualsense_health, list_render_endpoints, print_render_endpoints};
use crate::profile::{Profile, TARGET_SAMPLE_RATE};

/// Ring buffer capacity: ~80 ms of stereo 48 kHz float audio (capture bounds backlog to ~40 ms).
const RING_BUFFER_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize / 12) * 2;

/// DSWire — Wired-only (USB) DualSense haptics overlay engine for Windows 10/11 (Phase 1 CLI).
#[derive(Debug, Parser)]
#[command(
    name = "dswire",
    version,
    about = "Wired-only USB DualSense haptics overlay engine (WASAPI Process Loopback -> 4ch Shared Mode Ch3/4)"
)]
struct Cli {
    /// Target game executable name to capture via WASAPI Process Loopback (e.g., tlou-ii.exe).
    #[arg(short = 'p', long = "process", value_name = "EXE", conflicts_with = "pid")]
    process: Option<String>,

    /// Target process ID to capture via WASAPI Process Loopback.
    #[arg(long = "pid", value_name = "PID", conflicts_with = "process")]
    pid: Option<u32>,

    /// Optional TOML profile path (defaults to built-in overlay preset).
    #[arg(long = "profile", value_name = "PATH")]
    profile: Option<PathBuf>,

    /// Output overlay gain multiplier (0.0 to 2.0; default 0.35 for hybrid native overlay).
    #[arg(long = "gain", value_name = "FLOAT")]
    gain: Option<f32>,

    /// Low-pass filter cutoff frequency in Hz (160–220 Hz recommended; default 180).
    #[arg(long = "lpf", value_name = "HZ")]
    lpf: Option<f32>,

    /// High-pass filter cutoff frequency in Hz (mandatory >= 20 Hz for VCM protection; default 20).
    #[arg(long = "hpf", value_name = "HZ")]
    hpf: Option<f32>,

    /// Dynamics compressor intensity (0.0 = bypass, 1.0 = max detail boost & peak control; default 0.6).
    #[arg(long = "compress", value_name = "FLOAT")]
    compress: Option<f32>,

    /// Optional substring filter to select a specific non-Bluetooth 4-channel playback device.
    #[arg(long = "device", value_name = "NAME")]
    device: Option<String>,

    /// List all Windows audio playback endpoints with DualSense readiness status and exit.
    #[arg(long = "list-devices")]
    list_devices: bool,

    /// Run DualSense USB 4-channel health diagnostics and exit.
    #[arg(long = "check-device")]
    check_device: bool,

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

fn build_effective_profile(cli: &Cli) -> Result<Profile> {
    let mut profile = if let Some(ref path) = cli.profile {
        Profile::load_from_path(path)?
    } else {
        Profile::default()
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
    Ok(profile)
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

    if cli.process.is_none() && cli.pid.is_none() {
        bail!(
            "Missing target process. Specify `--process <name.exe>` or `--pid <PID>`, \
             or run `--list-devices` to inspect audio devices.\n\
             Example:\n  dswire.exe --process tlou-ii.exe --gain 0.4 --lpf 180 --compress 0.6"
        );
    }

    let profile = build_effective_profile(&cli)?;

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
        limiter_ceiling = profile.dsp.limiter_ceiling,
        "Starting DSWire Phase 1 haptics overlay"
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
        "DSWire active: [{} (PID {})] -> DualSense Ch3/4 | HPF {:.0} Hz | LPF {:.0} Hz | Compress {:.2} | Gain {:.2} | Limiter <= {:.2}",
        target.name,
        target.pid,
        profile.dsp.hpf_hz,
        profile.dsp.lpf_hz,
        profile.dsp.compress,
        profile.dsp.gain,
        profile.dsp.limiter_ceiling
    );
    println!("Press Ctrl+C to stop.");

    // Wait cleanly until Ctrl+C or either audio worker signals termination
    while running.load(Ordering::Relaxed) {
        if capture_handle.is_finished() || output_handle.is_finished() {
            running.store(false, Ordering::SeqCst);
            break;
        }
        thread::sleep(Duration::from_millis(100));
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
    fn cli_parses_spec_phase1_command() {
        let cli = Cli::try_parse_from([
            "dswire.exe",
            "--process",
            "tlou-ii.exe",
            "--gain",
            "0.4",
            "--lpf",
            "180",
            "--compress",
            "0.6",
        ])
        .expect("CLI should parse spec command");

        assert_eq!(cli.process.as_deref(), Some("tlou-ii.exe"));
        assert_eq!(cli.gain, Some(0.4));
        assert_eq!(cli.lpf, Some(180.0));
        assert_eq!(cli.compress, Some(0.6));

        let profile = build_effective_profile(&cli).expect("profile should build");
        assert_eq!(profile.dsp.hpf_hz, 20.0);
        assert_eq!(profile.dsp.lpf_hz, 180.0);
        assert!((profile.dsp.gain - 0.4).abs() < 1e-6);
        assert!((profile.dsp.compress - 0.6).abs() < 1e-6);
    }

    #[test]
    fn cli_parses_list_devices_and_pid() {
        let list = Cli::try_parse_from(["dswire.exe", "--list-devices"]).unwrap();
        assert!(list.list_devices);

        let by_pid = Cli::try_parse_from(["dswire.exe", "--pid", "12345"]).unwrap();
        assert_eq!(by_pid.pid, Some(12345));
    }
}
