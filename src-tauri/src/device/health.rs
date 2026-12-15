use std::fmt;

use anyhow::{bail, Result};

use crate::profile::TARGET_SAMPLE_RATE;

/// Expected Sony USB Vendor ID for DualSense controllers.
pub const SONY_VID_STR: &str = "vid_054c";
/// Expected USB Product IDs for DualSense (`0x0CE6`) and DualSense Edge (`0x0DF2`).
pub const DUALSENSE_PID_STRS: [&str; 2] = ["pid_0ce6", "pid_0df2"];

/// Expected channel count for DualSense USB haptics (Ch 1-2 Speaker/Jack, Ch 3-4 VCM L/R).
pub const DUALSENSE_REQUIRED_CHANNELS: u16 = 4;

/// Windows WASAPI audio endpoint state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum EndpointState {
    Active,
    Disabled,
    NotPresent,
    Unplugged,
    Unknown(u32),
}

impl fmt::Display for EndpointState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Active => write!(f, "Active"),
            Self::Disabled => write!(f, "Disabled"),
            Self::NotPresent => write!(f, "NotPresent"),
            Self::Unplugged => write!(f, "Unplugged"),
            Self::Unknown(v) => write!(f, "Unknown(0x{v:08x})"),
        }
    }
}

/// Metadata collected for a Windows WASAPI audio render endpoint.
#[derive(Debug, Clone)]
pub struct RenderEndpointInfo {
    pub id: String,
    pub name: String,
    #[allow(dead_code)]
    pub device_desc: String,
    #[allow(dead_code)]
    pub instance_id: Option<String>,
    pub enumerator: Option<String>,
    pub state: EndpointState,
    pub channels: Option<u16>,
    pub sample_rate: Option<u32>,
    pub bits_per_sample: Option<u16>,
    pub channel_mask: Option<u32>,
    pub is_bluetooth: bool,
    pub is_usb_dualsense_vid_pid: bool,
    pub is_dualsense_name: bool,
}

impl RenderEndpointInfo {
    /// Returns true if this endpoint looks like a wired USB DualSense playback device.
    pub fn is_dualsense_candidate(&self) -> bool {
        if self.is_bluetooth {
            return false;
        }
        self.is_usb_dualsense_vid_pid || self.is_dualsense_name
    }

    /// Priority score used to pick the best DualSense candidate when multiple exist.
    fn selection_score(&self) -> u32 {
        let mut score = 0;
        if self.state == EndpointState::Active {
            score += 100;
        }
        if self.channels == Some(DUALSENSE_REQUIRED_CHANNELS) {
            score += 50;
        }
        if self.sample_rate == Some(TARGET_SAMPLE_RATE) {
            score += 20;
        }
        if self.is_usb_dualsense_vid_pid {
            score += 15;
        }
        if self.name.to_ascii_lowercase().contains("dualsense") {
            score += 10;
        }
        score
    }
}

/// Verified DualSense USB 4-channel playback endpoint ready for Shared Mode output.
#[derive(Debug, Clone)]
pub struct DualSenseEndpoint {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub channel_mask: Option<u32>,
}

/// Classifies endpoint strings to detect DualSense naming, USB VID/PID, and Bluetooth transport.
pub fn classify_endpoint_strings(
    name: &str,
    device_desc: &str,
    instance_id: Option<&str>,
    enumerator: Option<&str>,
) -> (bool, bool, bool) {
    let name_lc = name.to_ascii_lowercase();
    let desc_lc = device_desc.to_ascii_lowercase();
    let inst_lc = instance_id.unwrap_or_default().to_ascii_lowercase();
    let enum_lc = enumerator.unwrap_or_default().to_ascii_lowercase();

    let is_bluetooth = name_lc.contains("bluetooth")
        || desc_lc.contains("bluetooth")
        || inst_lc.contains("bthenum")
        || inst_lc.contains("bthhfenum")
        || inst_lc.contains("bth\\")
        || enum_lc.contains("bthenum")
        || enum_lc.contains("bth");

    let has_vid = inst_lc.contains(SONY_VID_STR);
    let has_pid = DUALSENSE_PID_STRS.iter().any(|pid| inst_lc.contains(pid));
    let is_usb_dualsense_vid_pid = has_vid && has_pid;

    let is_dualsense_name = name_lc.contains("dualsense")
        || desc_lc.contains("dualsense")
        || name_lc.contains("wireless controller")
        || desc_lc.contains("wireless controller");

    (is_bluetooth, is_usb_dualsense_vid_pid, is_dualsense_name)
}

/// Formats and prints all discovered render endpoints for `--list-devices`.
pub fn print_render_endpoints(endpoints: &[RenderEndpointInfo]) {
    if endpoints.is_empty() {
        println!("No Windows audio playback endpoints found.");
        return;
    }

    println!("Detected Windows audio playback endpoints ({}):", endpoints.len());
    println!("{:-<96}", "");
    for (idx, ep) in endpoints.iter().enumerate() {
        let mask_str = ep
            .channel_mask
            .map(|m| format!(", mask 0x{m:X}"))
            .unwrap_or_default();
        let fmt_str = match (ep.channels, ep.sample_rate, ep.bits_per_sample) {
            (Some(ch), Some(sr), Some(bits)) => {
                format!("{ch}ch @ {sr} Hz ({bits}-bit{mask_str})")
            }
            (Some(ch), Some(sr), None) => format!("{ch}ch @ {sr} Hz{mask_str}"),
            _ => "format unavailable (not active)".to_string(),
        };
        let bus_str = ep
            .enumerator
            .as_deref()
            .map(|e| format!(" | Bus: {e}"))
            .unwrap_or_default();

        let mut tags = Vec::new();
        if ep.is_dualsense_candidate() {
            if ep.channels == Some(DUALSENSE_REQUIRED_CHANNELS)
                && ep.state == EndpointState::Active
            {
                tags.push("DUALSENSE-READY");
            } else {
                tags.push("DUALSENSE");
            }
        }
        if ep.is_bluetooth {
            tags.push("BLUETOOTH-IGNORED");
        }
        let tag_str = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(", "))
        };

        println!(
            "  [{idx}] {name}{tag_str}\n      State: {state:<10} | MixFormat: {fmt_str}{bus_str}\n      ID: {id}",
            name = ep.name,
            state = ep.state,
            id = ep.id,
        );
    }
    println!("{:-<96}", "");
}

/// Evaluates discovered render endpoints and verifies that a wired USB DualSense
/// is active and configured for 4-channel (Quadraphonic) audio output.
pub fn validate_dualsense_endpoints(
    endpoints: &[RenderEndpointInfo],
    device_filter: Option<&str>,
) -> Result<DualSenseEndpoint> {
    let mut candidates: Vec<&RenderEndpointInfo> = if let Some(filter) = device_filter {
        let needle = filter.to_ascii_lowercase();
        endpoints
            .iter()
            .filter(|ep| {
                !ep.is_bluetooth
                    && (ep.name.to_ascii_lowercase().contains(&needle)
                        || ep.id.to_ascii_lowercase().contains(&needle))
            })
            .collect()
    } else {
        endpoints
            .iter()
            .filter(|ep| ep.is_dualsense_candidate())
            .collect()
    };

    if candidates.is_empty() {
        let bt_dualsense = endpoints
            .iter()
            .any(|ep| ep.is_bluetooth && ep.is_dualsense_name);
        if bt_dualsense {
            bail!(
                "DualSense was only detected over Bluetooth. DSWire is wired-only (USB).\n\
                 Action:\n\
                 1. Disconnect Bluetooth or connect your DualSense / DualSense Edge via a USB data cable.\n\
                 2. Verify the USB DualSense audio device appears under `dswire.exe --list-devices`."
            );
        }
        if let Some(filter) = device_filter {
            bail!(
                "No non-Bluetooth audio playback device matched filter '{filter}'.\n\
                 Run `dswire.exe --list-devices` to see available endpoints."
            );
        }
        bail!(
            "No wired USB DualSense playback endpoint found (looking for \"DualSense\" / \"Wireless Controller\", VID 0x054C, PID 0x0CE6 or 0x0DF2).\n\
             Action:\n\
             1. Plug your DualSense or DualSense Edge directly into the PC via a USB data cable (charge-only cables do not expose audio).\n\
             2. Check Device Manager -> Sound, video and game controllers -> DualSense Wireless Controller.\n\
             3. Run `dswire.exe --list-devices` to inspect all detected playback endpoints."
        );
    }

    candidates.sort_by_key(|ep| std::cmp::Reverse(ep.selection_score()));
    let best = candidates[0];

    match best.state {
        EndpointState::Active => {}
        EndpointState::Disabled => {
            bail!(
                "DualSense playback endpoint \"{}\" was found, but it is DISABLED in Windows.\n\
                 Action:\n\
                 1. Press Win+R, run `mmsys.cpl`, and open the Playback tab.\n\
                 2. Right-click inside the device list -> enable \"Show Disabled Devices\".\n\
                 3. Right-click \"{}\" -> Enable.\n\
                 4. (Optional) Keep your headphones/speakers as the Default Device so game audio stays on your headphones.",
                best.name,
                best.name
            );
        }
        EndpointState::Unplugged | EndpointState::NotPresent => {
            bail!(
                "DualSense playback endpoint \"{}\" is currently {}.\n\
                 Action:\n\
                 1. Reconnect the DualSense via USB-C data cable directly to a motherboard USB port.\n\
                 2. Wait 2 seconds and retry.",
                best.name,
                best.state
            );
        }
        EndpointState::Unknown(code) => {
            bail!(
                "DualSense playback endpoint \"{}\" is in an unexpected Windows state (0x{code:08x}).\n\
                 Reconnect the controller via USB and run `dswire.exe --list-devices`.",
                best.name
            );
        }
    }

    let channels = best.channels.unwrap_or(0);
    if channels != DUALSENSE_REQUIRED_CHANNELS {
        bail!(
            "DualSense endpoint \"{}\" is active, but Windows reports {channels} channel(s) instead of 4 channels (Quadraphonic)!\n\
             Refusing to output haptics because writing to a 2-channel endpoint would route rumble into the controller speaker/headphone jack instead of the VCM actuators (Channels 3 & 4).\n\
             Action:\n\
             1. Press Win+R, run `mmsys.cpl` -> Playback tab -> select \"{}\".\n\
             2. Click \"Configure\" -> select \"Quadraphonic\" -> Next -> Finish.\n\
             3. Ensure the controller is connected via USB (not Bluetooth) and no virtual surround/APO software forces 2-channel stereo.",
            best.name,
            best.name
        );
    }

    let sample_rate = best.sample_rate.unwrap_or(TARGET_SAMPLE_RATE);
    if sample_rate != TARGET_SAMPLE_RATE {
        tracing::warn!(
            endpoint = %best.name,
            reported_hz = sample_rate,
            expected_hz = TARGET_SAMPLE_RATE,
            "DualSense endpoint mix format sample rate differs from 48000 Hz; Shared Mode will adapt automatically"
        );
    }

    Ok(DualSenseEndpoint {
        id: best.id.clone(),
        name: best.name.clone(),
        channels,
        sample_rate,
        channel_mask: best.channel_mask,
    })
}

/// Lists all Windows audio playback (render) endpoints.
#[cfg(windows)]
pub fn list_render_endpoints() -> Result<Vec<RenderEndpointInfo>> {
    win_impl::list_render_endpoints_windows()
}

/// Runs startup health checks and returns the verified 4-channel USB DualSense endpoint.
#[cfg(windows)]
pub fn check_dualsense_health(device_filter: Option<&str>) -> Result<DualSenseEndpoint> {
    let endpoints = list_render_endpoints()?;
    validate_dualsense_endpoints(&endpoints, device_filter)
}

#[cfg(not(windows))]
pub fn list_render_endpoints() -> Result<Vec<RenderEndpointInfo>> {
    bail!("WASAPI audio endpoint enumeration is only supported on Windows 10/11.")
}

#[cfg(not(windows))]
pub fn check_dualsense_health(_device_filter: Option<&str>) -> Result<DualSenseEndpoint> {
    bail!("DualSense WASAPI health check is only supported on Windows 10/11.")
}

#[cfg(windows)]
mod win_impl {
    use anyhow::{Context, Result};
    use windows::Win32::Devices::FunctionDiscovery::{
        PKEY_Device_DeviceDesc, PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName,
        PKEY_Device_InstanceId,
    };
    use windows::Win32::Media::Audio::{
        eRender, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE,
        DEVICE_STATEMASK_ALL, DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED,
        DEVICE_STATE_NOTPRESENT, DEVICE_STATE_UNPLUGGED, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};

    use super::{classify_endpoint_strings, EndpointState, RenderEndpointInfo};

    struct ComGuard(bool);

    impl ComGuard {
        fn init_mta() -> Result<Self> {
            // SAFETY: Standard per-thread COM initialization.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            // S_OK or S_FALSE both require a balanced CoUninitialize; RPC_E_CHANGED_MODE does not.
            if hr.is_ok() {
                Ok(Self(true))
            } else if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(windows::core::Error::from(hr))
                    .context("Failed to initialize COM for audio device enumeration")
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Paired with a successful CoInitializeEx on the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn read_prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
        // SAFETY: Valid IPropertyStore and static PROPERTYKEY.
        let val = unsafe { store.GetValue(key).ok()? };
        if val.is_empty() {
            return None;
        }
        let s = val.to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn map_device_state(state: DEVICE_STATE) -> EndpointState {
        if state == DEVICE_STATE_ACTIVE {
            EndpointState::Active
        } else if state == DEVICE_STATE_DISABLED {
            EndpointState::Disabled
        } else if state == DEVICE_STATE_NOTPRESENT {
            EndpointState::NotPresent
        } else if state == DEVICE_STATE_UNPLUGGED {
            EndpointState::Unplugged
        } else {
            EndpointState::Unknown(state.0)
        }
    }

    fn query_mix_format(device: &IMMDevice) -> (Option<u16>, Option<u32>, Option<u16>, Option<u32>) {
        // SAFETY: Activating IAudioClient on an active IMMDevice and reading its CoTaskMem-allocated mix format.
        unsafe {
            let Ok(client) = device.Activate::<IAudioClient>(CLSCTX_ALL, None) else {
                return (None, None, None, None);
            };
            let Ok(fmt_ptr) = client.GetMixFormat() else {
                return (None, None, None, None);
            };
            if fmt_ptr.is_null() {
                return (None, None, None, None);
            }

            let fmt = std::ptr::read_unaligned(fmt_ptr);
            let channels = fmt.nChannels;
            let sample_rate = fmt.nSamplesPerSec;
            let bits = fmt.wBitsPerSample;

            let channel_mask = if fmt.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE
                && fmt.cbSize >= 22
            {
                let ext = std::ptr::read_unaligned(fmt_ptr as *const WAVEFORMATEXTENSIBLE);
                Some(ext.dwChannelMask)
            } else {
                None
            };

            CoTaskMemFree(Some(fmt_ptr as *const core::ffi::c_void));
            (Some(channels), Some(sample_rate), Some(bits), channel_mask)
        }
    }

    pub fn list_render_endpoints_windows() -> Result<Vec<RenderEndpointInfo>> {
        let _com = ComGuard::init_mta()?;

        // SAFETY: Standard MMDeviceEnumerator COM calls on initialized MTA thread.
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .context("Failed to create Windows MMDeviceEnumerator")?;

            let collection = enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))
                .context("Failed to enumerate Windows audio render endpoints")?;

            let count = collection
                .GetCount()
                .context("Failed to query audio endpoint count")?;

            let mut results = Vec::with_capacity(count as usize);

            for idx in 0..count {
                let Ok(device) = collection.Item(idx) else {
                    continue;
                };

                let id = match device.GetId() {
                    Ok(pwstr) => {
                        let s = pwstr.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
                        s
                    }
                    Err(_) => continue,
                };

                let state = device
                    .GetState()
                    .map(map_device_state)
                    .unwrap_or(EndpointState::Unknown(0));

                let (name, device_desc, instance_id, enumerator_name) =
                    match device.OpenPropertyStore(STGM_READ) {
                        Ok(store) => {
                            let friendly = read_prop_string(&store, &PKEY_Device_FriendlyName);
                            let desc = read_prop_string(&store, &PKEY_Device_DeviceDesc)
                                .unwrap_or_default();
                            let inst = read_prop_string(&store, &PKEY_Device_InstanceId);
                            let enum_name = read_prop_string(&store, &PKEY_Device_EnumeratorName);
                            let display_name = friendly
                                .or_else(|| {
                                    if desc.is_empty() {
                                        None
                                    } else {
                                        Some(desc.clone())
                                    }
                                })
                                .unwrap_or_else(|| "<Unnamed Audio Device>".to_string());
                            (display_name, desc, inst, enum_name)
                        }
                        Err(_) => (
                            "<Inaccessible Audio Device>".to_string(),
                            String::new(),
                            None,
                            None,
                        ),
                    };

                let (channels, sample_rate, bits_per_sample, channel_mask) =
                    if state == EndpointState::Active {
                        query_mix_format(&device)
                    } else {
                        (None, None, None, None)
                    };

                let (is_bluetooth, is_usb_dualsense_vid_pid, is_dualsense_name) =
                    classify_endpoint_strings(
                        &name,
                        &device_desc,
                        instance_id.as_deref(),
                        enumerator_name.as_deref(),
                    );

                results.push(RenderEndpointInfo {
                    id,
                    name,
                    device_desc,
                    instance_id,
                    enumerator: enumerator_name,
                    state,
                    channels,
                    sample_rate,
                    bits_per_sample,
                    channel_mask,
                    is_bluetooth,
                    is_usb_dualsense_vid_pid,
                    is_dualsense_name,
                });
            }

            Ok(results)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_endpoint(
        name: &str,
        state: EndpointState,
        channels: Option<u16>,
        is_bt: bool,
    ) -> RenderEndpointInfo {
        let (bt_flag, vid_pid, ds_name) = classify_endpoint_strings(
            name,
            name,
            if is_bt {
                Some("BTHENUM\\DEV_1234")
            } else {
                Some("USB\\VID_054C&PID_0CE6\\0001")
            },
            if is_bt { Some("BTHENUM") } else { Some("USB") },
        );
        RenderEndpointInfo {
            id: format!("{{0.0.0.00000000}}.{{{name}}}"),
            name: name.to_string(),
            device_desc: name.to_string(),
            instance_id: None,
            enumerator: None,
            state,
            channels,
            sample_rate: Some(48_000),
            bits_per_sample: Some(32),
            channel_mask: Some(0x33),
            is_bluetooth: bt_flag,
            is_usb_dualsense_vid_pid: vid_pid,
            is_dualsense_name: ds_name,
        }
    }

    #[test]
    fn accepts_active_4ch_usb_dualsense() {
        let eps = vec![mock_endpoint(
            "Speakers (DualSense Wireless Controller)",
            EndpointState::Active,
            Some(4),
            false,
        )];
        let ep = validate_dualsense_endpoints(&eps, None).expect("should pass");
        assert_eq!(ep.channels, 4);
        assert_eq!(ep.sample_rate, 48_000);
    }

    #[test]
    fn rejects_disabled_dualsense_with_actionable_hint() {
        let eps = vec![mock_endpoint(
            "Speakers (DualSense Wireless Controller)",
            EndpointState::Disabled,
            None,
            false,
        )];
        let err = validate_dualsense_endpoints(&eps, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("DISABLED"));
        assert!(err.contains("mmsys.cpl"));
    }

    #[test]
    fn rejects_2ch_dualsense_to_protect_speaker() {
        let eps = vec![mock_endpoint(
            "Speakers (DualSense Wireless Controller)",
            EndpointState::Active,
            Some(2),
            false,
        )];
        let err = validate_dualsense_endpoints(&eps, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Quadraphonic"));
    }

    #[test]
    fn rejects_bluetooth_dualsense() {
        let eps = vec![mock_endpoint(
            "DualSense Wireless Controller Bluetooth",
            EndpointState::Active,
            Some(2),
            true,
        )];
        let err = validate_dualsense_endpoints(&eps, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Bluetooth"));
    }
}
