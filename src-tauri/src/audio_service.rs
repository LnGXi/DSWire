use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::RingBuffer;
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter, State};

use crate::audio::capture::{resolve_target_process, spawn_capture_thread};
use crate::audio::dsp::{
    set_runtime_live_params, take_diag_snapshot, DEFAULT_SUSTAIN, DEFAULT_TEXTURE,
};
use crate::audio::output::spawn_output_thread;
use crate::device::check_dualsense_health;
use crate::profile::{
    DspConfig, DEFAULT_COMPRESS, DEFAULT_GAIN, DEFAULT_LPF_HZ, MAX_GAIN, TARGET_SAMPLE_RATE,
};

/// Ring buffer capacity: ~80 ms of stereo 48 kHz float audio.
const RING_BUFFER_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize / 12) * 2;

/// Common Windows background/system executables filtered out of the process picker.
const IGNORED_SYSTEM_PROCESSES: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "memory compression",
    "idle",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "winlogon.exe",
    "dwm.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "conhost.exe",
    "dllhost.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "searchindexer.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "textinputhost.exe",
    "applicationframehost.exe",
    "wmiprvse.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "logonui.exe",
    "smartscreen.exe",
    "backgroundtaskhost.exe",
    "compattelrunner.exe",
    "tiworker.exe",
    "trustedinstaller.exe",
    "mousocoreworker.exe",
    "wuauclt.exe",
    "phoneexperiencehost.exe",
    "widgets.exe",
    "widgetservice.exe",
    "dswire.exe",
];

/// Live-tunable DSP parameters for Phase 1 low-frequency haptics boost.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioBoostParams {
    pub gain: f32,
    pub lpf: f32,
    pub compress: f32,
    pub sustain: f32,
    pub texture: f32,
}

impl Default for AudioBoostParams {
    fn default() -> Self {
        Self {
            gain: DEFAULT_GAIN,
            lpf: DEFAULT_LPF_HZ,
            compress: DEFAULT_COMPRESS,
            sustain: DEFAULT_SUSTAIN,
            texture: DEFAULT_TEXTURE,
        }
    }
}

impl AudioBoostParams {
    pub fn sanitize(&mut self) {
        if !self.gain.is_finite() {
            self.gain = DEFAULT_GAIN;
        }
        self.gain = self.gain.clamp(0.0, MAX_GAIN);

        if !self.lpf.is_finite() {
            self.lpf = DEFAULT_LPF_HZ;
        }
        self.lpf = self.lpf.clamp(60.0, 400.0);

        if !self.compress.is_finite() {
            self.compress = DEFAULT_COMPRESS;
        }
        self.compress = self.compress.clamp(0.0, 1.0);

        if !self.sustain.is_finite() {
            self.sustain = DEFAULT_SUSTAIN;
        }
        self.sustain = self.sustain.clamp(0.0, 1.0);

        if !self.texture.is_finite() {
            self.texture = DEFAULT_TEXTURE;
        }
        self.texture = self.texture.clamp(0.0, 2.0);
    }
}

/// Process entry returned to the frontend process dropdown.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessInfo {
    pub name: String,
    pub pid: u32,
    pub memory_mb: u64,
}

/// Real-time peak metering payload pushed every ~100 ms via `audio-telemetry`.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct AudioTelemetry {
    pub low_peak: f32,
    pub out_peak: f32,
}

/// Current state of the audio boost service.
#[derive(Debug, Clone, Serialize)]
pub struct AudioBoostStatus {
    pub running: bool,
    pub process_name: Option<String>,
    pub pid: Option<u32>,
    pub device_name: Option<String>,
    pub params: AudioBoostParams,
}

struct ActiveSession {
    process_name: String,
    pid: u32,
    device_name: String,
    running: Arc<AtomicBool>,
    capture_handle: Option<JoinHandle<anyhow::Result<()>>>,
    output_handle: Option<JoinHandle<anyhow::Result<()>>>,
    telemetry_handle: Option<JoinHandle<()>>,
}

impl ActiveSession {
    fn stop_and_join(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.capture_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.output_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.telemetry_handle.take() {
            let _ = h.join();
        }
    }
}

struct AudioServiceInner {
    params: AudioBoostParams,
    session: Option<ActiveSession>,
}

/// Managed Tauri state wrapping the Phase 1 WASAPI low-frequency boost engine.
pub struct AudioServiceState {
    inner: Mutex<AudioServiceInner>,
}

impl AudioServiceState {
    pub fn new() -> Self {
        let defaults = AudioBoostParams::default();
        set_runtime_live_params(
            defaults.gain,
            defaults.lpf,
            defaults.compress,
            defaults.sustain,
            defaults.texture,
        );
        Self {
            inner: Mutex::new(AudioServiceInner {
                params: defaults,
                session: None,
            }),
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(mut session) = guard.session.take() {
                session.stop_and_join();
            }
        }
    }
}

fn build_status(inner: &AudioServiceInner) -> AudioBoostStatus {
    match &inner.session {
        Some(s) if s.running.load(Ordering::Relaxed) => AudioBoostStatus {
            running: true,
            process_name: Some(s.process_name.clone()),
            pid: Some(s.pid),
            device_name: Some(s.device_name.clone()),
            params: inner.params,
        },
        _ => AudioBoostStatus {
            running: false,
            process_name: None,
            pid: None,
            device_name: None,
            params: inner.params,
        },
    }
}

#[tauri::command]
pub fn list_running_processes() -> Vec<ProcessInfo> {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);

    // Deduplicate by lowercase process name, accumulating memory and keeping the largest PID.
    let mut grouped: HashMap<String, (String, u32, u64, u64)> = HashMap::new();

    for (pid, proc_info) in sys.processes() {
        let name = proc_info.name().to_string_lossy().trim().to_string();
        if name.is_empty() {
            continue;
        }
        let lower = name.to_ascii_lowercase();

        if IGNORED_SYSTEM_PROCESSES.contains(&lower.as_str()) {
            continue;
        }

        // On Windows, keep standard desktop `.exe` executables only.
        #[cfg(windows)]
        if !lower.ends_with(".exe") {
            continue;
        }

        let mem_bytes = proc_info.memory();
        let pid_u32 = pid.as_u32();

        grouped
            .entry(lower)
            .and_modify(|entry| {
                entry.2 = entry.2.saturating_add(mem_bytes);
                if mem_bytes > entry.3 {
                    entry.1 = pid_u32;
                    entry.3 = mem_bytes;
                }
            })
            .or_insert((name, pid_u32, mem_bytes, mem_bytes));
    }

    let mut list: Vec<ProcessInfo> = grouped
        .into_values()
        .map(|(name, pid, total_bytes, _)| ProcessInfo {
            name,
            pid,
            memory_mb: total_bytes / (1024 * 1024),
        })
        .collect();

    list.sort_by(|a, b| {
        b.memory_mb
            .cmp(&a.memory_mb)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    list.truncate(80);
    list
}

#[tauri::command]
pub fn get_audio_status(state: State<'_, AudioServiceState>) -> Result<AudioBoostStatus, String> {
    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "音频服务状态锁异常".to_string())?;
    // Clean up if background workers exited on their own (e.g. game closed or USB unplugged).
    if let Some(ref session) = guard.session {
        if !session.running.load(Ordering::Relaxed) {
            if let Some(mut dead) = guard.session.take() {
                dead.stop_and_join();
            }
        }
    }
    Ok(build_status(&guard))
}

#[tauri::command]
pub fn update_dsp_params(
    state: State<'_, AudioServiceState>,
    mut params: AudioBoostParams,
) -> Result<AudioBoostParams, String> {
    params.sanitize();
    set_runtime_live_params(
        params.gain,
        params.lpf,
        params.compress,
        params.sustain,
        params.texture,
    );

    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "音频服务状态锁异常".to_string())?;
    guard.params = params;
    Ok(params)
}

#[tauri::command]
pub fn start_audio_boost(
    app: AppHandle,
    state: State<'_, AudioServiceState>,
    process_name: String,
    mut params: AudioBoostParams,
) -> Result<AudioBoostStatus, String> {
    let trimmed = process_name.trim();
    if trimmed.is_empty() {
        return Err("请先选择要捕获的目标游戏进程。".to_string());
    }

    params.sanitize();

    // Stop any previous session cleanly before starting a new one.
    {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "音频服务状态锁异常".to_string())?;
        if let Some(mut old) = guard.session.take() {
            old.stop_and_join();
        }
        guard.params = params;
    }

    set_runtime_live_params(
        params.gain,
        params.lpf,
        params.compress,
        params.sustain,
        params.texture,
    );
    let _ = take_diag_snapshot();

    // 1. Verify wired USB 4-channel DualSense endpoint
    let endpoint = check_dualsense_health(None).map_err(|e| format!("{e:#}"))?;
    let device_name = endpoint.name.clone();

    // 2. Resolve target process PID
    let target = resolve_target_process(Some(trimmed), None).map_err(|e| format!("{e:#}"))?;

    // 3. Build DSP config and start lock-free ring buffer pipeline
    let mut dsp_cfg = DspConfig {
        lpf_hz: params.lpf,
        compress: params.compress,
        gain: params.gain,
        ..DspConfig::default()
    };
    dsp_cfg.sanitize();

    let running = Arc::new(AtomicBool::new(true));
    let (producer, consumer) = RingBuffer::<f32>::new(RING_BUFFER_SAMPLES);

    let output_handle = spawn_output_thread(endpoint, dsp_cfg, consumer, Arc::clone(&running))
        .map_err(|e| format!("{e:#}"))?;

    let capture_handle = match spawn_capture_thread(target.pid, producer, Arc::clone(&running)) {
        Ok(h) => h,
        Err(err) => {
            running.store(false, Ordering::SeqCst);
            let _ = output_handle.join();
            return Err(format!("{err:#}"));
        }
    };

    // 4. Spawn ~100ms telemetry emitter thread
    let telemetry_running = Arc::clone(&running);
    let app_clone = app.clone();
    let telemetry_handle = thread::Builder::new()
        .name("dswire-telemetry".to_string())
        .spawn(move || {
            while telemetry_running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
                if !telemetry_running.load(Ordering::Relaxed) {
                    break;
                }
                let diag = take_diag_snapshot();
                let _ = app_clone.emit(
                    "audio-telemetry",
                    AudioTelemetry {
                        low_peak: diag.low_peak,
                        out_peak: diag.out_peak,
                    },
                );
            }
            let _ = app_clone.emit(
                "audio-telemetry",
                AudioTelemetry {
                    low_peak: 0.0,
                    out_peak: 0.0,
                },
            );
        })
        .ok();

    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "音频服务状态锁异常".to_string())?;
    guard.session = Some(ActiveSession {
        process_name: target.name,
        pid: target.pid,
        device_name,
        running,
        capture_handle: Some(capture_handle),
        output_handle: Some(output_handle),
        telemetry_handle,
    });

    Ok(build_status(&guard))
}

#[tauri::command]
pub fn stop_audio_boost(
    app: AppHandle,
    state: State<'_, AudioServiceState>,
) -> Result<AudioBoostStatus, String> {
    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "音频服务状态锁异常".to_string())?;

    if let Some(mut session) = guard.session.take() {
        session.stop_and_join();
    }

    let _ = app.emit(
        "audio-telemetry",
        AudioTelemetry {
            low_peak: 0.0,
            out_peak: 0.0,
        },
    );

    Ok(build_status(&guard))
}
