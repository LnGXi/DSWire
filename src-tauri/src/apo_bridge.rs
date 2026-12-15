use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

/// Default Equalizer APO configuration file path on Windows.
pub const DEFAULT_APO_CONFIG_PATH: &str = r"C:\Program Files\EqualizerAPO\config\config.txt";

const SETTINGS_FILE_NAME: &str = "dswire_settings.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSettings {
    apo_config_path: String,
    #[serde(default)]
    apo_enabled: bool,
    #[serde(default = "default_gain_db")]
    apo_gain_db: f32,
}

fn default_gain_db() -> f32 {
    6.0
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            apo_config_path: DEFAULT_APO_CONFIG_PATH.to_string(),
            apo_enabled: false,
            apo_gain_db: default_gain_db(),
        }
    }
}

/// Snapshot of Equalizer APO bridge configuration returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApoStatus {
    pub config_path: String,
    pub path_exists: bool,
    pub enabled: bool,
    pub gain_db: f32,
    pub mute_test: bool,
}

struct ApoInner {
    settings_file: Option<PathBuf>,
    config_path: PathBuf,
    enabled: bool,
    gain_db: f32,
    mute_test: bool,
    last_written: Option<String>,
}

/// Managed Tauri state for Equalizer APO 3/4-channel native boost bridge.
pub struct ApoBridgeState {
    inner: Mutex<ApoInner>,
}

impl ApoBridgeState {
    pub fn load(app: &AppHandle) -> Self {
        let settings_file = app
            .path()
            .app_config_dir()
            .ok()
            .map(|dir| dir.join(SETTINGS_FILE_NAME));

        let persisted = settings_file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<PersistedSettings>(&raw).ok())
            .unwrap_or_default();

        let config_path = if persisted.apo_config_path.trim().is_empty() {
            detect_default_apo_path()
        } else {
            PathBuf::from(&persisted.apo_config_path)
        };

        Self {
            inner: Mutex::new(ApoInner {
                settings_file,
                config_path,
                enabled: persisted.apo_enabled,
                gain_db: persisted.apo_gain_db.clamp(0.0, 12.0),
                mute_test: false,
                last_written: None,
            }),
        }
    }
}

fn detect_default_apo_path() -> PathBuf {
    let candidates = [
        DEFAULT_APO_CONFIG_PATH,
        r"C:\Program Files (x86)\EqualizerAPO\config\config.txt",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(DEFAULT_APO_CONFIG_PATH)
}

fn persist_settings(inner: &ApoInner) {
    let Some(ref path) = inner.settings_file else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = PersistedSettings {
        apo_config_path: inner.config_path.to_string_lossy().to_string(),
        apo_enabled: inner.enabled,
        apo_gain_db: inner.gain_db,
    };
    if let Ok(json) = serde_json::to_string_pretty(&payload) {
        let _ = fs::write(path, json);
    }
}

/// Formats the standard 3-line Equalizer APO configuration targeting DualSense Ch 3/4 (RL RR).
pub fn format_apo_config(enabled: bool, gain_db: f32, mute_test: bool) -> String {
    let clamped_gain = if gain_db.is_finite() {
        gain_db.clamp(0.0, 12.0)
    } else {
        0.0
    };

    let preamp_line = if mute_test {
        "Preamp: -60.0 dB".to_string()
    } else if enabled {
        format!("Preamp: +{clamped_gain:.1} dB")
    } else {
        "Preamp: 0.0 dB".to_string()
    };

    format!("Device: Wireless Controller\nChannel: RL RR\n{preamp_line}\n")
}

fn write_apo_file(path: &Path, content: &str) -> Result<(), String> {
    match fs::write(path, content) {
        Ok(()) => Ok(()),
        Err(err) => match err.kind() {
            ErrorKind::PermissionDenied => Err(format!(
                "没有权限写入 Equalizer APO 配置文件（{}）。请右键以管理员身份运行 DSWire，或为 EqualizerAPO\\config 目录授予当前用户写入权限。",
                path.display()
            )),
            ErrorKind::NotFound => Err(format!(
                "未找到配置文件路径（{}）。请确认已安装 Equalizer APO，或点击右侧按钮重新选择 config.txt。",
                path.display()
            )),
            _ => Err(format!(
                "写入 Equalizer APO 配置文件失败（{}）：{err}",
                path.display()
            )),
        },
    }
}

fn build_status(inner: &ApoInner) -> ApoStatus {
    ApoStatus {
        config_path: inner.config_path.to_string_lossy().to_string(),
        path_exists: inner.config_path.exists(),
        enabled: inner.enabled,
        gain_db: inner.gain_db,
        mute_test: inner.mute_test,
    }
}

#[tauri::command]
pub fn get_apo_config(state: State<'_, ApoBridgeState>) -> Result<ApoStatus, String> {
    let guard = state
        .inner
        .lock()
        .map_err(|_| "APO 状态锁异常".to_string())?;
    Ok(build_status(&guard))
}

#[tauri::command]
pub fn set_apo_config_path(
    state: State<'_, ApoBridgeState>,
    path: String,
) -> Result<ApoStatus, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("配置文件路径不能为空".to_string());
    }

    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "APO 状态锁异常".to_string())?;
    guard.config_path = PathBuf::from(trimmed);
    guard.last_written = None;
    persist_settings(&guard);
    Ok(build_status(&guard))
}

#[tauri::command]
pub fn apply_apo_gain(
    state: State<'_, ApoBridgeState>,
    enabled: bool,
    gain_db: f32,
    mute_test: bool,
) -> Result<ApoStatus, String> {
    let safe_gain = if gain_db.is_finite() {
        gain_db.clamp(0.0, 12.0)
    } else {
        0.0
    };

    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "APO 状态锁异常".to_string())?;

    let content = format_apo_config(enabled, safe_gain, mute_test);
    if guard.last_written.as_deref() != Some(content.as_str()) {
        write_apo_file(&guard.config_path, &content)?;
        guard.last_written = Some(content);
    }

    guard.enabled = enabled;
    guard.gain_db = safe_gain;
    guard.mute_test = mute_test;
    persist_settings(&guard);

    tracing::info!(
        path = %guard.config_path.display(),
        enabled,
        gain_db = safe_gain,
        mute_test,
        "Updated Equalizer APO config"
    );

    Ok(build_status(&guard))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_standard_three_line_apo_config() {
        let enabled = format_apo_config(true, 6.5, false);
        assert_eq!(
            enabled,
            "Device: Wireless Controller\nChannel: RL RR\nPreamp: +6.5 dB\n"
        );

        let disabled = format_apo_config(false, 9.0, false);
        assert_eq!(
            disabled,
            "Device: Wireless Controller\nChannel: RL RR\nPreamp: 0.0 dB\n"
        );

        let muted = format_apo_config(true, 9.0, true);
        assert_eq!(
            muted,
            "Device: Wireless Controller\nChannel: RL RR\nPreamp: -60.0 dB\n"
        );
    }
}
