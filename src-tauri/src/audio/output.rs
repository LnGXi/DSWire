use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::Result;
use rtrb::Consumer;

use crate::device::DualSenseEndpoint;
use crate::profile::DspConfig;

/// Speaker channel mask for Quadraphonic output (FL | FR | BL | BR = 0x33).
#[cfg(windows)]
pub const SPEAKER_QUAD_MASK: u32 = 0x0000_0033;

/// Maps a processed stereo VCM pair `[left_vcm, right_vcm]` into a 4-channel DualSense frame:
/// - Channel 1 (Front Left, controller speaker / headphone jack L): `0.0`
/// - Channel 2 (Front Right, controller speaker / headphone jack R): `0.0`
/// - Channel 3 (Back Left, Left VCM actuator): `left_vcm`
/// - Channel 4 (Back Right, Right VCM actuator): `right_vcm`
#[inline]
pub fn map_haptics_to_quad_frame(vcm: [f32; 2]) -> [f32; 4] {
    [0.0, 0.0, vcm[0], vcm[1]]
}

/// Spawns the low-latency 4-channel WASAPI Shared Mode render thread targeting DualSense Ch 3 & 4.
///
/// Every stereo frame pulled from `consumer` passes through [`crate::audio::dsp::DspPipeline`]
/// (20 Hz HPF -> LPF -> Compressor -> Gain -> `tanh` soft limiter) before writing `[0.0, 0.0, L, R]`
/// to the DualSense Quadraphonic Shared Mode buffer.
#[cfg(windows)]
pub fn spawn_output_thread(
    endpoint: DualSenseEndpoint,
    dsp_config: DspConfig,
    consumer: Consumer<f32>,
    running: Arc<AtomicBool>,
) -> Result<JoinHandle<Result<()>>> {
    win_impl::spawn_output_thread_windows(endpoint, dsp_config, consumer, running)
}

#[cfg(not(windows))]
pub fn spawn_output_thread(
    _endpoint: DualSenseEndpoint,
    _dsp_config: DspConfig,
    _consumer: Consumer<f32>,
    _running: Arc<AtomicBool>,
) -> Result<JoinHandle<Result<()>>> {
    anyhow::bail!("WASAPI DualSense Shared Mode output is only supported on Windows 10/11.")
}

#[cfg(windows)]
mod win_impl {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};

    use anyhow::{anyhow, bail, Context, Result};
    use rtrb::Consumer;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, RPC_E_CHANGED_MODE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Media::Audio::{
        IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
        WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
    };
    use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
    use windows::Win32::Media::Multimedia::{
        KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
        WaitForSingleObject,
    };

    use super::{map_haptics_to_quad_frame, SPEAKER_QUAD_MASK};
    use crate::audio::dsp::DspPipeline;
    use crate::device::health::DUALSENSE_REQUIRED_CHANNELS;
    use crate::device::DualSenseEndpoint;
    use crate::profile::{DspConfig, TARGET_SAMPLE_RATE};

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Owned Win32 event handle.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn init_mta() -> Result<Self> {
            // SAFETY: Standard per-thread COM initialization.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(Self(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(windows::core::Error::from(hr))
                    .context("Failed to initialize COM on output thread")
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Matches successful CoInitializeEx on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct MmcssGuard(Option<HANDLE>);

    impl MmcssGuard {
        fn enter_pro_audio() -> Self {
            let task_name: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
            let mut task_index: u32 = 0;
            // SAFETY: Valid null-terminated UTF-16 task name and out pointer.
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

    struct CoTaskMemWaveFormat(*mut WAVEFORMATEX);

    impl Drop for CoTaskMemWaveFormat {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Pointer returned by IAudioClient::GetMixFormat.
                unsafe {
                    CoTaskMemFree(Some(self.0 as *const core::ffi::c_void));
                }
            }
        }
    }

    fn build_quad_float_48k_format() -> WAVEFORMATEXTENSIBLE {
        let channels = DUALSENSE_REQUIRED_CHANNELS;
        let bits_per_sample: u16 = 32;
        let block_align = channels * (bits_per_sample / 8); // 16 bytes per quad f32 frame
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: channels,
                nSamplesPerSec: TARGET_SAMPLE_RATE,
                nAvgBytesPerSec: TARGET_SAMPLE_RATE * (block_align as u32),
                nBlockAlign: block_align,
                wBitsPerSample: bits_per_sample,
                cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: bits_per_sample,
            },
            dwChannelMask: SPEAKER_QUAD_MASK,
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        }
    }

    fn mix_format_is_quad_48k_float(fmt_ptr: *const WAVEFORMATEX) -> bool {
        // SAFETY: Caller guarantees non-null valid WAVEFORMATEX pointer from GetMixFormat.
        unsafe {
            let fmt = std::ptr::read_unaligned(fmt_ptr);
            if fmt.nChannels != DUALSENSE_REQUIRED_CHANNELS
                || fmt.nSamplesPerSec != TARGET_SAMPLE_RATE
                || fmt.wBitsPerSample != 32
            {
                return false;
            }
            if fmt.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT {
                return true;
            }
            if fmt.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE && fmt.cbSize >= 22 {
                let ext = std::ptr::read_unaligned(fmt_ptr as *const WAVEFORMATEXTENSIBLE);
                let subformat = ext.SubFormat;
                return subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
            }
            false
        }
    }

    pub fn spawn_output_thread_windows(
        endpoint: DualSenseEndpoint,
        dsp_config: DspConfig,
        mut consumer: Consumer<f32>,
        running: Arc<AtomicBool>,
    ) -> Result<JoinHandle<Result<()>>> {
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);

        let handle = thread::Builder::new()
            .name("dswire-output".to_string())
            .spawn(move || -> Result<()> {
                let _com = match ComGuard::init_mta() {
                    Ok(g) => g,
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("{e:#}")));
                        return Err(e);
                    }
                };
                let _mmcss = MmcssGuard::enter_pro_audio();

                let setup = (|| -> Result<(IAudioClient, IAudioRenderClient, HandleGuard, u32)> {
                    // SAFETY: Standard WASAPI Shared Mode render initialization on verified DualSense ID.
                    unsafe {
                        let enumerator: IMMDeviceEnumerator =
                            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                                .context("Failed to create MMDeviceEnumerator on output thread")?;

                        let mut id_wide: Vec<u16> = endpoint.id.encode_utf16().collect();
                        id_wide.push(0);

                        let device = enumerator
                            .GetDevice(PCWSTR(id_wide.as_ptr()))
                            .with_context(|| {
                                format!("Failed to open DualSense endpoint '{}'", endpoint.name)
                            })?;

                        let client: IAudioClient = device
                            .Activate(CLSCTX_ALL, None)
                            .context("Failed to activate IAudioClient on DualSense endpoint")?;

                        let mix_ptr = client
                            .GetMixFormat()
                            .context("Failed to query DualSense mix format")?;
                        if mix_ptr.is_null() {
                            bail!("DualSense GetMixFormat returned null");
                        }
                        let _mix_guard = CoTaskMemWaveFormat(mix_ptr);
                        let mix_fmt = std::ptr::read_unaligned(mix_ptr);

                        let mix_channels = mix_fmt.nChannels;
                        if mix_channels != DUALSENSE_REQUIRED_CHANNELS {
                            bail!(
                                "DualSense endpoint '{}' switched to {} channel(s); 4 channels (Quadraphonic) required.",
                                endpoint.name,
                                mix_channels
                            );
                        }

                        if mix_format_is_quad_48k_float(mix_ptr) {
                            client
                                .Initialize(
                                    AUDCLNT_SHAREMODE_SHARED,
                                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                                    0,
                                    0,
                                    mix_ptr,
                                    None,
                                )
                                .context(
                                    "Failed to initialize 4-ch 48kHz Shared Mode WASAPI render stream",
                                )?;
                        } else {
                            let desired = build_quad_float_48k_format();
                            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                            client
                                .Initialize(
                                    AUDCLNT_SHAREMODE_SHARED,
                                    flags,
                                    0,
                                    0,
                                    &desired.Format as *const WAVEFORMATEX,
                                    None,
                                )
                                .context(
                                    "Failed to initialize autoconverted 4-ch 48kHz Shared Mode WASAPI render stream",
                                )?;
                        }

                        let event = CreateEventW(None, false, false, None)
                            .context("Failed to create WASAPI render event")?;
                        let event_guard = HandleGuard(event);

                        client
                            .SetEventHandle(event)
                            .context("Failed to bind render event handle to IAudioClient")?;

                        let buffer_frames = client
                            .GetBufferSize()
                            .context("Failed to query WASAPI render buffer size")?;

                        let render_client: IAudioRenderClient = client
                            .GetService()
                            .context("Failed to obtain IAudioRenderClient")?;

                        // Pre-fill initial Shared Mode buffer with silence before starting.
                        let ptr = render_client
                            .GetBuffer(buffer_frames)
                            .context("Failed to acquire initial WASAPI silence buffer")?;
                        let slice = std::slice::from_raw_parts_mut(
                            ptr as *mut f32,
                            (buffer_frames as usize) * 4,
                        );
                        slice.fill(0.0);
                        render_client
                            .ReleaseBuffer(buffer_frames, 0)
                            .context("Failed to release initial WASAPI silence buffer")?;

                        client
                            .Start()
                            .context("Failed to start DualSense Shared Mode render stream")?;

                        Ok((client, render_client, event_guard, buffer_frames))
                    }
                })();

                let (client, render_client, event_guard, buffer_frames) = match setup {
                    Ok(s) => {
                        tracing::info!(
                            endpoint = %endpoint.name,
                            channels = DUALSENSE_REQUIRED_CHANNELS,
                            sample_rate = TARGET_SAMPLE_RATE,
                            buffer_frames = s.3,
                            "DualSense 4-ch Shared Mode output started (Ch1/2=0.0, Ch3/4=DSP Haptics)"
                        );
                        let _ = ready_tx.send(Ok(()));
                        s
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("{e:#}")));
                        return Err(e);
                    }
                };

                let mut dsp = DspPipeline::new(TARGET_SAMPLE_RATE, dsp_config);

                while running.load(Ordering::Relaxed) {
                    // SAFETY: Valid render event handle; 100 ms timeout keeps Ctrl+C shutdown responsive.
                    let wait = unsafe { WaitForSingleObject(event_guard.0, 100) };
                    if wait != WAIT_OBJECT_0 && wait != WAIT_TIMEOUT {
                        tracing::warn!(wait_code = wait.0, "Unexpected render wait status");
                    }

                    // SAFETY: Standard Shared Mode render padding and buffer writes.
                    let padding = match unsafe { client.GetCurrentPadding() } {
                        Ok(p) => p,
                        Err(err) => {
                            tracing::error!(
                                error = %err,
                                "DualSense render GetCurrentPadding failed (controller unplugged?)"
                            );
                            running.store(false, Ordering::Relaxed);
                            break;
                        }
                    };

                    let frames_available = buffer_frames.saturating_sub(padding);
                    if frames_available == 0 {
                        continue;
                    }

                    // SAFETY: `frames_available <= buffer_frames - padding`, paired with ReleaseBuffer.
                    let buf_ptr = match unsafe { render_client.GetBuffer(frames_available) } {
                        Ok(ptr) => ptr,
                        Err(err) => {
                            tracing::error!(
                                error = %err,
                                "DualSense render GetBuffer failed (controller unplugged?)"
                            );
                            running.store(false, Ordering::Relaxed);
                            break;
                        }
                    };

                    // SAFETY: Shared Mode buffer holds `frames_available * 4` f32 samples.
                    let out_samples = unsafe {
                        std::slice::from_raw_parts_mut(
                            buf_ptr as *mut f32,
                            (frames_available as usize) * 4,
                        )
                    };

                    for quad_frame in out_samples.as_chunks_mut::<4>().0 {
                        let stereo_in = if consumer.slots() >= 2 {
                            let l = consumer.pop().unwrap_or(0.0);
                            let r = consumer.pop().unwrap_or(0.0);
                            [l, r]
                        } else {
                            [0.0, 0.0]
                        };

                        // Every single sample passes through DspPipeline (20 Hz HPF + tanh limiter)
                        // before hitting DualSense VCM actuators on Channels 3 & 4.
                        let vcm = dsp.process_frame(stereo_in);
                        *quad_frame = map_haptics_to_quad_frame(vcm);
                    }

                    // SAFETY: Releases the exact frame count acquired from GetBuffer.
                    if let Err(err) = unsafe { render_client.ReleaseBuffer(frames_available, 0) } {
                        tracing::error!(error = %err, "DualSense render ReleaseBuffer failed");
                        running.store(false, Ordering::Relaxed);
                        break;
                    }
                }

                // SAFETY: Cleanly stop and reset the stream so VCM actuators return immediately to rest.
                unsafe {
                    let _ = client.Stop();
                    let _ = client.Reset();
                }
                tracing::info!("DualSense 4-ch Shared Mode output stopped cleanly");
                Ok(())
            })
            .context("Failed to spawn output thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(handle),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                bail!("Output thread exited unexpectedly during initialization")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quad_channel_mapping_keeps_ch1_ch2_strictly_silent() {
        let quad = map_haptics_to_quad_frame([0.42, -0.37]);
        assert_eq!(quad[0], 0.0, "Ch1 (Front Left / Speaker) must be 0.0");
        assert_eq!(quad[1], 0.0, "Ch2 (Front Right / Speaker) must be 0.0");
        assert_eq!(quad[2], 0.42, "Ch3 (Back Left / Left VCM)");
        assert_eq!(quad[3], -0.37, "Ch4 (Back Right / Right VCM)");
    }
}
