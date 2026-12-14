use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::Result;
use rtrb::Producer;

/// Resolved target process metadata for WASAPI Process Loopback capture.
#[derive(Debug, Clone)]
pub struct TargetProcess {
    pub pid: u32,
    pub name: String,
}

/// Supported decoded capture sample formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSampleFormat {
    Float32,
    Pcm16,
}

/// Stateful stereo linear resampler targeting 48 kHz.
/// When `in_rate == out_rate`, operates as a zero-overhead passthrough.
#[derive(Debug, Clone)]
pub struct StereoResampler {
    in_rate: u32,
    out_rate: u32,
    step: f64,
    phase: f64,
    prev_frame: [f32; 2],
    has_prev: bool,
}

impl StereoResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let in_rate = in_rate.max(1);
        let out_rate = out_rate.max(1);
        Self {
            in_rate,
            out_rate,
            step: (in_rate as f64) / (out_rate as f64),
            phase: 0.0,
            prev_frame: [0.0, 0.0],
            has_prev: false,
        }
    }

    /// Processes interleaved stereo input frames (`[L, R, L, R, ...]`) and emits
    /// resampled `[L, R]` pairs via `emit`.
    pub fn process<F>(&mut self, stereo_in: &[f32], mut emit: F)
    where
        F: FnMut([f32; 2]),
    {
        let num_frames = stereo_in.len() / 2;
        if num_frames == 0 {
            return;
        }

        if self.in_rate == self.out_rate {
            for &frame in stereo_in.as_chunks::<2>().0 {
                emit(frame);
            }
            return;
        }

        // Handle continuity across packet boundaries using the last sample of the previous packet.
        if !self.has_prev {
            self.prev_frame = [stereo_in[0], stereo_in[1]];
            self.has_prev = true;
            self.phase = 0.0;
        }

        let total_span = num_frames as f64;
        while self.phase < total_span {
            let idx = self.phase.floor() as isize;
            let frac = (self.phase - (idx as f64)) as f32;

            let a = if idx <= 0 {
                self.prev_frame
            } else {
                let i = ((idx - 1) as usize).min(num_frames - 1) * 2;
                [stereo_in[i], stereo_in[i + 1]]
            };

            let b = {
                let i = (idx.max(0) as usize).min(num_frames - 1) * 2;
                [stereo_in[i], stereo_in[i + 1]]
            };

            let out_l = a[0] + (b[0] - a[0]) * frac;
            let out_r = a[1] + (b[1] - a[1]) * frac;
            emit([out_l, out_r]);

            self.phase += self.step;
        }

        self.phase -= total_span;
        let last = (num_frames - 1) * 2;
        self.prev_frame = [stereo_in[last], stereo_in[last + 1]];
    }
}

/// Decodes raw captured bytes into interleaved stereo `f32` samples (`[L, R, ...]`).
pub fn decode_to_stereo_f32(
    raw: &[u8],
    num_frames: usize,
    channels: usize,
    format: CaptureSampleFormat,
    out: &mut Vec<f32>,
) {
    out.clear();
    if num_frames == 0 || channels == 0 {
        return;
    }
    out.reserve(num_frames * 2);

    match format {
        CaptureSampleFormat::Float32 => {
            let bytes_per_frame = channels * 4;
            let available_frames = (raw.len() / bytes_per_frame).min(num_frames);
            for frame_idx in 0..available_frames {
                let base = frame_idx * bytes_per_frame;
                let l = f32::from_le_bytes([
                    raw[base],
                    raw[base + 1],
                    raw[base + 2],
                    raw[base + 3],
                ]);
                let r = if channels >= 2 {
                    f32::from_le_bytes([
                        raw[base + 4],
                        raw[base + 5],
                        raw[base + 6],
                        raw[base + 7],
                    ])
                } else {
                    l
                };
                out.push(if l.is_finite() { l } else { 0.0 });
                out.push(if r.is_finite() { r } else { 0.0 });
            }
        }
        CaptureSampleFormat::Pcm16 => {
            let bytes_per_frame = channels * 2;
            let available_frames = (raw.len() / bytes_per_frame).min(num_frames);
            const INV_I16_MAX: f32 = 1.0 / 32768.0;
            for frame_idx in 0..available_frames {
                let base = frame_idx * bytes_per_frame;
                let l = i16::from_le_bytes([raw[base], raw[base + 1]]) as f32 * INV_I16_MAX;
                let r = if channels >= 2 {
                    i16::from_le_bytes([raw[base + 2], raw[base + 3]]) as f32 * INV_I16_MAX
                } else {
                    l
                };
                out.push(l);
                out.push(r);
            }
        }
    }
}

/// Normalizes executable names for case-insensitive matching with or without `.exe`.
pub fn process_names_match(candidate: &str, query: &str) -> bool {
    let cand = candidate.trim().to_ascii_lowercase();
    let q = query.trim().to_ascii_lowercase();
    if cand == q {
        return true;
    }
    let cand_stem = cand.strip_suffix(".exe").unwrap_or(&cand);
    let q_stem = q.strip_suffix(".exe").unwrap_or(&q);
    cand_stem == q_stem
}

/// Resolves a target process PID from either `--pid` or `--process <name.exe>`.
#[cfg(windows)]
pub fn resolve_target_process(
    process_name: Option<&str>,
    pid: Option<u32>,
) -> Result<TargetProcess> {
    win_impl::resolve_target_process_windows(process_name, pid)
}

#[cfg(not(windows))]
pub fn resolve_target_process(
    _process_name: Option<&str>,
    _pid: Option<u32>,
) -> Result<TargetProcess> {
    anyhow::bail!("Process lookup is only supported on Windows 10/11.")
}

/// Spawns the WASAPI per-PID Process Loopback capture thread.
///
/// Audio is automatically decoded and resampled to 48 kHz stereo `f32` and pushed
/// as interleaved `[L, R]` samples into `producer`.
#[cfg(windows)]
pub fn spawn_capture_thread(
    target_pid: u32,
    producer: Producer<f32>,
    running: Arc<AtomicBool>,
) -> Result<JoinHandle<Result<()>>> {
    win_impl::spawn_capture_thread_windows(target_pid, producer, running)
}

#[cfg(not(windows))]
pub fn spawn_capture_thread(
    _target_pid: u32,
    _producer: Producer<f32>,
    _running: Arc<AtomicBool>,
) -> Result<JoinHandle<Result<()>>> {
    anyhow::bail!("WASAPI Process Loopback capture is only supported on Windows 10/11.")
}

#[cfg(windows)]
mod win_impl {
    use std::collections::HashSet;
    use std::mem::{size_of, ManuallyDrop};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};

    use anyhow::{anyhow, bail, Context, Result};
    use rtrb::Producer;
    use windows::core::{implement, Interface, HRESULT, IUnknown, PCWSTR, PROPVARIANT};
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, INVALID_HANDLE_VALUE, RPC_E_CHANGED_MODE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Media::Audio::{
        ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
        IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
        IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
        AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        WAVEFORMATEX, WAVE_FORMAT_PCM,
    };
    use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, IAgileObject, IAgileObject_Impl, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent,
        WaitForSingleObject,
    };
    use windows::Win32::System::Variant::VT_BLOB;

    use super::{
        decode_to_stereo_f32, process_names_match, CaptureSampleFormat, StereoResampler,
        TargetProcess,
    };
    use crate::profile::TARGET_SAMPLE_RATE;

    /// Maximum queued stereo samples (~40 ms @ 48 kHz) before dropping oldest/overflow samples
    /// so loopback latency stays tight.
    const MAX_BACKLOG_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize / 25) * 2;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Owned Win32 kernel handle.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn init_mta() -> Result<Self> {
            // SAFETY: Per-thread COM initialization.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(Self(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(windows::core::Error::from(hr))
                    .context("Failed to initialize COM on capture thread")
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Matches successful CoInitializeEx on the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct MmcssGuard(Option<HANDLE>);

    impl MmcssGuard {
        fn enter_pro_audio() -> Self {
            let task_name: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
            let mut task_index: u32 = 0;
            // SAFETY: Valid null-terminated UTF-16 task name and valid out pointer.
            let handle = unsafe {
                AvSetMmThreadCharacteristicsW(PCWSTR(task_name.as_ptr()), &mut task_index).ok()
            };
            Self(handle)
        }
    }

    impl Drop for MmcssGuard {
        fn drop(&mut self) {
            if let Some(handle) = self.0 {
                // SAFETY: Handle returned by AvSetMmThreadCharacteristicsW on this thread.
                unsafe {
                    let _ = AvRevertMmThreadCharacteristics(handle);
                }
            }
        }
    }

    struct ProcessSnapshotEntry {
        pid: u32,
        parent_pid: u32,
        exe_name: String,
    }

    fn snapshot_processes() -> Result<Vec<ProcessSnapshotEntry>> {
        // SAFETY: Standard Win32 Toolhelp32 process enumeration.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
                .context("Failed to snapshot running Windows processes")?;
            if snap == INVALID_HANDLE_VALUE {
                bail!("CreateToolhelp32Snapshot returned INVALID_HANDLE_VALUE");
            }
            let _guard = HandleGuard(snap);

            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            let mut list = Vec::new();
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let nul_pos = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
                    list.push(ProcessSnapshotEntry {
                        pid: entry.th32ProcessID,
                        parent_pid: entry.th32ParentProcessID,
                        exe_name,
                    });
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            Ok(list)
        }
    }

    pub fn resolve_target_process_windows(
        process_name: Option<&str>,
        pid: Option<u32>,
    ) -> Result<TargetProcess> {
        let processes = snapshot_processes()?;

        if let Some(target_pid) = pid {
            if target_pid == 0 {
                bail!("Invalid PID 0. Provide a valid running application PID.");
            }
            if let Some(found) = processes.iter().find(|p| p.pid == target_pid) {
                return Ok(TargetProcess {
                    pid: found.pid,
                    name: found.exe_name.clone(),
                });
            }
            bail!(
                "No running process found with PID {target_pid}. Make sure the target game/app is running."
            );
        }

        let query = process_name.ok_or_else(|| {
            anyhow!("Either --process <name.exe> or --pid <PID> must be provided.")
        })?;

        let matches: Vec<&ProcessSnapshotEntry> = processes
            .iter()
            .filter(|p| process_names_match(&p.exe_name, query))
            .collect();

        if matches.is_empty() {
            bail!(
                "Process '{query}' is not currently running.\n\
                 Start the game first, or check its exact executable name / PID in Task Manager and retry."
            );
        }

        // Prefer the root-most matching process (whose parent is not also in the match set),
        // because PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE captures the target and all children.
        let matched_pids: HashSet<u32> = matches.iter().map(|p| p.pid).collect();
        let chosen = matches
            .iter()
            .copied()
            .find(|p| !matched_pids.contains(&p.parent_pid))
            .unwrap_or(matches[0]);

        if matches.len() > 1 {
            let pid_list: Vec<String> = matches.iter().map(|p| p.pid.to_string()).collect();
            tracing::info!(
                process = %chosen.exe_name,
                selected_pid = chosen.pid,
                all_matching_pids = %pid_list.join(", "),
                "Multiple matching processes found; targeting root process with process-tree loopback"
            );
        }

        Ok(TargetProcess {
            pid: chosen.pid,
            name: chosen.exe_name.clone(),
        })
    }

    /// Wrapper allowing a COM MTA-activated `IAudioClient` to cross from the agile
    /// activation callback thread back to the MTA capture thread.
    struct SendAudioClient(IAudioClient);

    // SAFETY: Both the capture thread and the Process Loopback activation callback operate
    // in the Multi-Threaded Apartment (MTA), where raw IAudioClient pointers are agile.
    unsafe impl Send for SendAudioClient {}

    #[derive(Default)]
    struct ActivationOutcome {
        result: Option<Result<SendAudioClient>>,
    }

    #[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
    struct LoopbackActivationHandler {
        event: HANDLE,
        outcome: Arc<Mutex<ActivationOutcome>>,
    }

    impl IAgileObject_Impl for LoopbackActivationHandler_Impl {}

    impl IActivateAudioInterfaceCompletionHandler_Impl for LoopbackActivationHandler_Impl {
        fn ActivateCompleted(
            &self,
            activate_operation: Option<&IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            let res = (|| -> Result<SendAudioClient> {
                let op = activate_operation.ok_or_else(|| {
                    anyhow!("ActivateCompleted received null IActivateAudioInterfaceAsyncOperation")
                })?;

                let mut hr = HRESULT(0);
                let mut activated: Option<IUnknown> = None;
                // SAFETY: Valid out-pointers for GetActivateResult.
                unsafe {
                    op.GetActivateResult(&mut hr, &mut activated)
                        .context("IActivateAudioInterfaceAsyncOperation::GetActivateResult failed")?;
                }
                if hr.is_err() {
                    return Err(windows::core::Error::from(hr)).context(
                        "WASAPI Process Loopback activation failed (requires Windows 10 Build 20348+ / Windows 11)",
                    );
                }

                let unknown = activated.ok_or_else(|| {
                    anyhow!("ActivateAudioInterfaceAsync succeeded without returning an IAudioClient")
                })?;
                let client: IAudioClient = unknown
                    .cast()
                    .context("Failed to cast activated audio interface to IAudioClient")?;
                Ok(SendAudioClient(client))
            })();

            if let Ok(mut guard) = self.outcome.lock() {
                guard.result = Some(res);
            }
            // SAFETY: Event handle remains valid until caller waits on it and drops it.
            unsafe {
                let _ = SetEvent(self.event);
            }
            Ok(())
        }
    }

    fn activate_process_loopback_client(target_pid: u32) -> Result<IAudioClient> {
        // SAFETY: Win32 event creation, stack-pinned activation params kept alive until wait completes.
        unsafe {
            let completion_event = CreateEventW(None, false, false, None)
                .context("Failed to create Process Loopback activation event")?;
            let _event_guard = HandleGuard(completion_event);

            let outcome = Arc::new(Mutex::new(ActivationOutcome::default()));
            let handler: IActivateAudioInterfaceCompletionHandler = LoopbackActivationHandler {
                event: completion_event,
                outcome: Arc::clone(&outcome),
            }
            .into();

            let mut activation_params = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                    ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                        TargetProcessId: target_pid,
                        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                    },
                },
            };

            // Construct a VT_BLOB PROPVARIANT pointing to our stack-pinned AUDIOCLIENT_ACTIVATION_PARAMS.
            // Wrapped in ManuallyDrop so PROPVARIANT::drop does NOT call CoTaskMemFree on stack memory.
            let mut raw_pv: windows::core::imp::PROPVARIANT = std::mem::zeroed();
            raw_pv.Anonymous.Anonymous.vt = VT_BLOB.0;
            raw_pv.Anonymous.Anonymous.Anonymous.blob = windows::core::imp::BLOB {
                cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                pBlobData: (&mut activation_params as *mut AUDIOCLIENT_ACTIVATION_PARAMS) as *mut u8,
            };
            let propvariant = ManuallyDrop::new(PROPVARIANT::from_raw(raw_pv));

            let _async_op = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&*propvariant as *const PROPVARIANT),
                &handler,
            )
            .context(
                "ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK) failed. \
                 Ensure you are running Windows 10 21H2+ (Build 20348+) or Windows 11.",
            )?;

            let wait = WaitForSingleObject(completion_event, 5_000);
            if wait != WAIT_OBJECT_0 {
                bail!(
                    "Timed out waiting for WASAPI Process Loopback activation (wait=0x{:08x})",
                    wait.0
                );
            }

            let mut guard = outcome
                .lock()
                .map_err(|_| anyhow!("Activation outcome mutex poisoned"))?;
            let wrapped = guard
                .result
                .take()
                .ok_or_else(|| anyhow!("Process Loopback activation completed without a result"))??;
            Ok(wrapped.0)
        }
    }

    fn build_waveformat(sample_rate: u32, channels: u16, format: CaptureSampleFormat) -> WAVEFORMATEX {
        let (tag, bits_per_sample) = match format {
            CaptureSampleFormat::Float32 => (WAVE_FORMAT_IEEE_FLOAT as u16, 32u16),
            CaptureSampleFormat::Pcm16 => (WAVE_FORMAT_PCM as u16, 16u16),
        };
        let block_align = channels * (bits_per_sample / 8);
        WAVEFORMATEX {
            wFormatTag: tag,
            nChannels: channels,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * (block_align as u32),
            nBlockAlign: block_align,
            wBitsPerSample: bits_per_sample,
            cbSize: 0,
        }
    }

    fn init_loopback_client(
        client: &IAudioClient,
    ) -> Result<(u32, u16, CaptureSampleFormat)> {
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        let candidates = [
            (TARGET_SAMPLE_RATE, 2u16, CaptureSampleFormat::Float32),
            (TARGET_SAMPLE_RATE, 2u16, CaptureSampleFormat::Pcm16),
            (44_100u32, 2u16, CaptureSampleFormat::Float32),
            (44_100u32, 2u16, CaptureSampleFormat::Pcm16),
        ];

        let mut last_err = None;
        for (rate, ch, fmt) in candidates {
            let wf = build_waveformat(rate, ch, fmt);
            // SAFETY: Valid WAVEFORMATEX pointer passed to IAudioClient::Initialize.
            match unsafe {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &wf, None)
            } {
                Ok(()) => return Ok((rate, ch, fmt)),
                Err(err) => {
                    tracing::debug!(
                        sample_rate = rate,
                        channels = ch,
                        ?fmt,
                        error = %err,
                        "Process Loopback Initialize attempt rejected; trying fallback format"
                    );
                    last_err = Some(err);
                }
            }
        }

        Err(last_err
            .map(anyhow::Error::from)
            .unwrap_or_else(|| anyhow!("No candidate capture format succeeded")))
        .context("Failed to initialize WASAPI Process Loopback IAudioClient")
    }

    pub fn spawn_capture_thread_windows(
        target_pid: u32,
        mut producer: Producer<f32>,
        running: Arc<AtomicBool>,
    ) -> Result<JoinHandle<Result<()>>> {
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);

        let handle = thread::Builder::new()
            .name("dswire-capture".to_string())
            .spawn(move || -> Result<()> {
                let _com = match ComGuard::init_mta() {
                    Ok(g) => g,
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("{e:#}")));
                        return Err(e);
                    }
                };
                let _mmcss = MmcssGuard::enter_pro_audio();

                let setup = (|| -> Result<(IAudioClient, IAudioCaptureClient, HandleGuard, u32, u16, CaptureSampleFormat)> {
                    let client = activate_process_loopback_client(target_pid)?;
                    let (sample_rate, channels, sample_fmt) = init_loopback_client(&client)?;

                    // SAFETY: Event creation and registration on initialized IAudioClient.
                    let event = unsafe {
                        CreateEventW(None, false, false, None)
                            .context("Failed to create WASAPI capture event")?
                    };
                    let event_guard = HandleGuard(event);

                    unsafe {
                        client
                            .SetEventHandle(event)
                            .context("Failed to bind capture event handle to IAudioClient")?;
                    }

                    // SAFETY: Valid service request on initialized IAudioClient.
                    let capture_client: IAudioCaptureClient = unsafe {
                        client
                            .GetService()
                            .context("Failed to obtain IAudioCaptureClient")?
                    };

                    // SAFETY: Start audio loopback stream.
                    unsafe {
                        client
                            .Start()
                            .context("Failed to start WASAPI Process Loopback stream")?;
                    }

                    Ok((client, capture_client, event_guard, sample_rate, channels, sample_fmt))
                })();

                let (client, capture_client, event_guard, sample_rate, channels, sample_fmt) =
                    match setup {
                        Ok(s) => {
                            tracing::info!(
                                pid = target_pid,
                                sample_rate = s.3,
                                channels = s.4,
                                format = ?s.5,
                                resample_to_hz = TARGET_SAMPLE_RATE,
                                "WASAPI Process Loopback capture started"
                            );
                            let _ = ready_tx.send(Ok(()));
                            s
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(anyhow!("{e:#}")));
                            return Err(e);
                        }
                    };

                let mut resampler = StereoResampler::new(sample_rate, TARGET_SAMPLE_RATE);
                let mut decode_buf: Vec<f32> = Vec::with_capacity(4096);
                let bytes_per_frame = (channels as usize)
                    * match sample_fmt {
                        CaptureSampleFormat::Float32 => 4,
                        CaptureSampleFormat::Pcm16 => 2,
                    };

                while running.load(Ordering::Relaxed) {
                    // SAFETY: Valid capture event handle; 100 ms timeout keeps Ctrl+C shutdown responsive.
                    let wait = unsafe { WaitForSingleObject(event_guard.0, 100) };
                    if wait != WAIT_OBJECT_0 && wait != WAIT_TIMEOUT {
                        tracing::warn!(wait_code = wait.0, "Unexpected capture wait status");
                    }

                    loop {
                        // SAFETY: Querying available packet size on active IAudioCaptureClient.
                        let packet_frames = match unsafe { capture_client.GetNextPacketSize() } {
                            Ok(n) => n,
                            Err(err) => {
                                tracing::error!(error = %err, "GetNextPacketSize failed");
                                running.store(false, Ordering::Relaxed);
                                break;
                            }
                        };

                        if packet_frames == 0 {
                            break;
                        }

                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut num_frames: u32 = 0;
                        let mut flags: u32 = 0;

                        // SAFETY: Valid out-pointers for GetBuffer, paired with ReleaseBuffer below.
                        let get_res = unsafe {
                            capture_client.GetBuffer(
                                &mut data_ptr,
                                &mut num_frames,
                                &mut flags,
                                None,
                                None,
                            )
                        };
                        if let Err(err) = get_res {
                            tracing::error!(error = %err, "IAudioCaptureClient::GetBuffer failed");
                            running.store(false, Ordering::Relaxed);
                            break;
                        }

                        let frames = num_frames as usize;
                        let is_silent =
                            (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null();

                        if is_silent {
                            decode_buf.clear();
                            decode_buf.resize(frames * 2, 0.0);
                        } else {
                            // SAFETY: WASAPI guarantees `data_ptr` is valid for `frames * bytes_per_frame` bytes
                            // until ReleaseBuffer is called.
                            let raw_slice = unsafe {
                                std::slice::from_raw_parts(data_ptr, frames * bytes_per_frame)
                            };
                            decode_to_stereo_f32(
                                raw_slice,
                                frames,
                                channels as usize,
                                sample_fmt,
                                &mut decode_buf,
                            );
                        }

                        // SAFETY: Release the captured WASAPI buffer promptly before DSP/queue work finishes.
                        if let Err(err) = unsafe { capture_client.ReleaseBuffer(num_frames) } {
                            tracing::error!(error = %err, "IAudioCaptureClient::ReleaseBuffer failed");
                        }

                        // Push resampled 48 kHz stereo frames to the lock-free ring buffer.
                        // Keep latency bounded if consumer is temporarily slower.
                        resampler.process(&decode_buf, |[l, r]| {
                            let slots = producer.slots();
                            let cap = producer.buffer().capacity();
                            let queued = cap.saturating_sub(slots);
                            if queued + 2 <= MAX_BACKLOG_SAMPLES && slots >= 2 {
                                let _ = producer.push(l);
                                let _ = producer.push(r);
                            }
                        });
                    }
                }

                // SAFETY: Stop loopback stream cleanly on shutdown.
                unsafe {
                    let _ = client.Stop();
                }
                tracing::info!("WASAPI Process Loopback capture stopped");
                Ok(())
            })
            .context("Failed to spawn capture thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(handle),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                bail!("Capture thread exited unexpectedly during initialization")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_passthrough_at_48khz() {
        let mut resampler = StereoResampler::new(48_000, 48_000);
        let input = [0.1f32, -0.1, 0.25, -0.25, 0.5, -0.5];
        let mut out = Vec::new();
        resampler.process(&input, |frame| out.push(frame));
        assert_eq!(out, vec![[0.1, -0.1], [0.25, -0.25], [0.5, -0.5]]);
    }

    #[test]
    fn resampler_upsamples_44100_to_48000_accurately() {
        let mut resampler = StereoResampler::new(44_100, 48_000);
        // 1 second of 44.1 kHz audio should yield ~48,000 stereo frames
        let mut input = Vec::with_capacity(44_100 * 2);
        for i in 0..44_100 {
            let t = i as f32 / 44_100.0;
            let s = (2.0 * std::f32::consts::PI * 100.0 * t).sin();
            input.push(s);
            input.push(-s);
        }
        let mut out_count = 0usize;
        for chunk in input.chunks(882) {
            resampler.process(chunk, |[l, r]| {
                assert!((l + r).abs() < 1e-5);
                out_count += 1;
            });
        }
        assert!(
            (out_count as isize - 48_000).abs() <= 4,
            "expected ~48000 output frames, got {out_count}"
        );
    }

    #[test]
    fn decode_pcm16_and_float32_stereo() {
        let mut out = Vec::new();
        let pcm16: [i16; 4] = [16384, -16384, 0, 32767];
        let raw_pcm: Vec<u8> = pcm16.iter().flat_map(|s| s.to_le_bytes()).collect();
        decode_to_stereo_f32(&raw_pcm, 2, 2, CaptureSampleFormat::Pcm16, &mut out);
        assert_eq!(out.len(), 4);
        assert!((out[0] - 0.5).abs() < 1e-4);
        assert!((out[1] + 0.5).abs() < 1e-4);

        let f32s: [f32; 4] = [0.25, -0.75, f32::NAN, f32::INFINITY];
        let raw_f32: Vec<u8> = f32s.iter().flat_map(|s| s.to_le_bytes()).collect();
        decode_to_stereo_f32(&raw_f32, 2, 2, CaptureSampleFormat::Float32, &mut out);
        assert_eq!(out, vec![0.25, -0.75, 0.0, 0.0]);
    }

    #[test]
    fn process_name_matching_handles_case_and_exe_suffix() {
        assert!(process_names_match("tlou-ii.exe", "tlou-ii.exe"));
        assert!(process_names_match("TLOU-II.EXE", "tlou-ii"));
        assert!(process_names_match("tlou-ii.exe", "TLOU-II"));
        assert!(!process_names_match("tlou-i.exe", "tlou-ii.exe"));
    }
}
