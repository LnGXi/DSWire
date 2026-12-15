use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hidapi::{BusType, HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

/// Sony USB Vendor ID.
pub const SONY_VID: u16 = 0x054C;
/// DualSense Wireless Controller USB Product ID.
pub const PID_DUALSENSE: u16 = 0x0CE6;
/// DualSense Edge Wireless Controller USB Product ID.
pub const PID_DUALSENSE_EDGE: u16 = 0x0DF2;

/// USB Input Report ID for DualSense / DualSense Edge.
const USB_INPUT_REPORT_ID: u8 = 0x01;
/// Target emit interval (~60 Hz) to keep UI smooth without saturating Tauri IPC.
const EMIT_INTERVAL: Duration = Duration::from_millis(16);

/// Real-time read-only state of a wired USB DualSense / DualSense Edge controller.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControllerState {
    pub connected: bool,
    pub device_name: Option<String>,
    pub product_id: Option<u16>,
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    pub l2: u8,
    pub r2: u8,
    /// 0..=7 = 8 directions (N, NE, E, SE, S, SW, W, NW), 8 = centered.
    pub dpad: u8,
    pub square: bool,
    pub cross: bool,
    pub circle: bool,
    pub triangle: bool,
    pub l1: bool,
    pub r1: bool,
    pub create: bool,
    pub options: bool,
    pub l3: bool,
    pub r3: bool,
    pub ps: bool,
    pub touchpad: bool,
    pub mute: bool,
}

impl Default for ControllerState {
    fn default() -> Self {
        Self::disconnected()
    }
}

impl ControllerState {
    pub fn disconnected() -> Self {
        Self {
            connected: false,
            device_name: None,
            product_id: None,
            lx: 128,
            ly: 128,
            rx: 128,
            ry: 128,
            l2: 0,
            r2: 0,
            dpad: 8,
            square: false,
            cross: false,
            circle: false,
            triangle: false,
            l1: false,
            r1: false,
            create: false,
            options: false,
            l3: false,
            r3: false,
            ps: false,
            touchpad: false,
            mute: false,
        }
    }
}

/// Shared Tauri managed state holding the latest controller snapshot.
pub struct HidReaderState {
    latest: Arc<Mutex<ControllerState>>,
    stop_flag: Arc<AtomicBool>,
}

impl HidReaderState {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(ControllerState::disconnected())),
            stop_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn snapshot(&self) -> ControllerState {
        self.latest
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| ControllerState::disconnected())
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
    }

    /// Spawns the read-only USB HID polling thread.
    ///
    /// **Safety Guarantee:** This thread strictly calls `read_timeout` and NEVER sends any
    /// HID Output Report or Feature Report, ensuring zero interference with native game haptics
    /// and adaptive triggers.
    pub fn start_polling(&self, app: AppHandle) {
        let latest = Arc::clone(&self.latest);
        let stop_flag = Arc::clone(&self.stop_flag);

        let _ = thread::Builder::new()
            .name("dswire-hid-reader".to_string())
            .spawn(move || {
                run_hid_loop(app, latest, stop_flag);
            });
    }
}

/// Parses a wired DualSense USB Input Report (`0x01`, 64 bytes) into [`ControllerState`].
pub fn parse_usb_input_report(
    buf: &[u8],
    device_name: &str,
    product_id: u16,
) -> Option<ControllerState> {
    if buf.len() < 11 || buf[0] != USB_INPUT_REPORT_ID {
        return None;
    }

    let b8 = buf[8];
    let b9 = buf[9];
    let b10 = buf[10];

    let raw_dpad = b8 & 0x0F;
    let dpad = if raw_dpad <= 7 { raw_dpad } else { 8 };

    Some(ControllerState {
        connected: true,
        device_name: Some(device_name.to_string()),
        product_id: Some(product_id),
        lx: buf[1],
        ly: buf[2],
        rx: buf[3],
        ry: buf[4],
        l2: buf[5],
        r2: buf[6],
        dpad,
        square: (b8 & 0x10) != 0,
        cross: (b8 & 0x20) != 0,
        circle: (b8 & 0x40) != 0,
        triangle: (b8 & 0x80) != 0,
        l1: (b9 & 0x01) != 0,
        r1: (b9 & 0x02) != 0,
        create: (b9 & 0x10) != 0,
        options: (b9 & 0x20) != 0,
        l3: (b9 & 0x40) != 0,
        r3: (b9 & 0x80) != 0,
        ps: (b10 & 0x01) != 0,
        touchpad: (b10 & 0x02) != 0,
        mute: (b10 & 0x04) != 0,
    })
}

fn friendly_name_for_pid(pid: u16) -> &'static str {
    match pid {
        PID_DUALSENSE_EDGE => "DualSense Edge",
        _ => "DualSense",
    }
}

/// Attempts to open a wired USB DualSense / DualSense Edge in shared read-only fashion.
fn try_open_wired_dualsense(api: &mut HidApi) -> Option<(HidDevice, String, u16)> {
    if api.refresh_devices().is_err() {
        return None;
    }

    // Prefer USB HID gamepad interface (usage_page 0x01, usage 0x05) and exclude Bluetooth.
    let mut fallback: Option<(std::ffi::CString, u16)> = None;

    for info in api.device_list() {
        if info.vendor_id() != SONY_VID {
            continue;
        }
        let pid = info.product_id();
        if pid != PID_DUALSENSE && pid != PID_DUALSENSE_EDGE {
            continue;
        }
        if matches!(info.bus_type(), BusType::Bluetooth) {
            continue;
        }
        let path_str = info.path().to_string_lossy().to_ascii_lowercase();
        if path_str.contains("bthenum") || path_str.contains("bluetooth") {
            continue;
        }

        let is_gamepad = info.usage_page() == 0x0001 && info.usage() == 0x0005;
        if is_gamepad {
            if let Ok(dev) = api.open_path(info.path()) {
                return Some((dev, friendly_name_for_pid(pid).to_string(), pid));
            }
        } else if fallback.is_none() {
            fallback = Some((info.path().to_owned(), pid));
        }
    }

    if let Some((path, pid)) = fallback {
        if let Ok(dev) = api.open_path(path.as_c_str()) {
            return Some((dev, friendly_name_for_pid(pid).to_string(), pid));
        }
    }

    None
}

fn update_and_emit(
    app: &AppHandle,
    latest: &Arc<Mutex<ControllerState>>,
    state: ControllerState,
) {
    if let Ok(mut guard) = latest.lock() {
        *guard = state.clone();
    }
    let _ = app.emit("controller-state", &state);
}

fn run_hid_loop(
    app: AppHandle,
    latest: Arc<Mutex<ControllerState>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut api = match HidApi::new() {
        Ok(a) => a,
        Err(err) => {
            tracing::error!(error = %err, "Failed to initialize hidapi; HID monitor disabled");
            return;
        }
    };

    let mut buf = [0u8; 64];
    let mut last_emitted_disconnected = false;

    while !stop_flag.load(Ordering::Relaxed) {
        let Some((device, device_name, pid)) = try_open_wired_dualsense(&mut api) else {
            if !last_emitted_disconnected {
                update_and_emit(&app, &latest, ControllerState::disconnected());
                last_emitted_disconnected = true;
            }
            thread::sleep(Duration::from_millis(800));
            continue;
        };

        tracing::info!(
            device = %device_name,
            pid = format!("0x{pid:04X}"),
            "Wired USB DualSense connected (read-only HID monitor)"
        );
        last_emitted_disconnected = false;

        // Emit initial connected neutral state immediately before first packet arrives.
        let mut current = ControllerState {
            connected: true,
            device_name: Some(device_name.clone()),
            product_id: Some(pid),
            ..ControllerState::disconnected()
        };
        update_and_emit(&app, &latest, current.clone());

        let mut last_emit = Instant::now();
        let mut dirty = false;

        while !stop_flag.load(Ordering::Relaxed) {
            match device.read_timeout(&mut buf, 16) {
                Ok(n) if n >= 11 => {
                    if let Some(parsed) = parse_usb_input_report(&buf[..n], &device_name, pid) {
                        if parsed != current {
                            current = parsed;
                            dirty = true;
                        }
                    }

                    // Drain any queued reports non-blockingly so we always show the freshest state.
                    while let Ok(m) = device.read_timeout(&mut buf, 0) {
                        if m == 0 {
                            break;
                        }
                        if m >= 11 {
                            if let Some(parsed) =
                                parse_usb_input_report(&buf[..m], &device_name, pid)
                            {
                                if parsed != current {
                                    current = parsed;
                                    dirty = true;
                                }
                            }
                        }
                    }

                    if dirty && last_emit.elapsed() >= EMIT_INTERVAL {
                        update_and_emit(&app, &latest, current.clone());
                        last_emit = Instant::now();
                        dirty = false;
                    }
                }
                Ok(_) => {
                    // Timeout with no new packet — flush pending state if needed.
                    if dirty && last_emit.elapsed() >= EMIT_INTERVAL {
                        update_and_emit(&app, &latest, current.clone());
                        last_emit = Instant::now();
                        dirty = false;
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        device = %device_name,
                        error = %err,
                        "Wired DualSense disconnected; awaiting reconnection"
                    );
                    update_and_emit(&app, &latest, ControllerState::disconnected());
                    last_emitted_disconnected = true;
                    break;
                }
            }
        }
    }
}

#[tauri::command]
pub fn get_controller_state(state: State<'_, HidReaderState>) -> ControllerState {
    state.snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dualsense_usb_report_0x01_fields_accurately() {
        let mut report = [0u8; 64];
        report[0] = 0x01; // Report ID
        report[1] = 200;  // LX
        report[2] = 40;   // LY
        report[3] = 10;   // RX
        report[4] = 250;  // RY
        report[5] = 128;  // L2
        report[6] = 255;  // R2
        // D-pad = 2 (East) + Square(0x10) + Cross(0x20) + Triangle(0x80)
        report[8] = 0x02 | 0x10 | 0x20 | 0x80;
        // L1(0x01) + Options(0x20) + L3(0x40)
        report[9] = 0x01 | 0x20 | 0x40;
        // PS(0x01) + Touchpad(0x02) + Mute(0x04)
        report[10] = 0x01 | 0x02 | 0x04;

        let parsed =
            parse_usb_input_report(&report, "DualSense", PID_DUALSENSE).expect("valid report");
        assert!(parsed.connected);
        assert_eq!(parsed.lx, 200);
        assert_eq!(parsed.ly, 40);
        assert_eq!(parsed.rx, 10);
        assert_eq!(parsed.ry, 250);
        assert_eq!(parsed.l2, 128);
        assert_eq!(parsed.r2, 255);
        assert_eq!(parsed.dpad, 2);
        assert!(parsed.square);
        assert!(parsed.cross);
        assert!(!parsed.circle);
        assert!(parsed.triangle);
        assert!(parsed.l1);
        assert!(!parsed.r1);
        assert!(!parsed.create);
        assert!(parsed.options);
        assert!(parsed.l3);
        assert!(!parsed.r3);
        assert!(parsed.ps);
        assert!(parsed.touchpad);
        assert!(parsed.mute);
    }

    #[test]
    fn rejects_non_usb_report_id() {
        let mut report = [0u8; 64];
        report[0] = 0x31; // Bluetooth extended report
        assert!(parse_usb_input_report(&report, "DualSense", PID_DUALSENSE).is_none());
    }
}
