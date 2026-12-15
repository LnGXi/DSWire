mod apo_bridge;
mod audio;
mod audio_service;
mod device;
mod hid_reader;
mod profile;

use tauri::Manager;
use tracing_subscriber::EnvFilter;

use crate::apo_bridge::{apply_apo_gain, get_apo_config, set_apo_config_path, ApoBridgeState};
use crate::audio_service::{
    get_audio_status, list_running_processes, start_audio_boost, stop_audio_boost,
    update_dsp_params, AudioServiceState,
};
use crate::hid_reader::{get_controller_state, HidReaderState};

fn init_logging() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("dswire_lib=info,dswire=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .try_init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle();

            let apo_state = ApoBridgeState::load(handle);
            let audio_state = AudioServiceState::new();
            let hid_state = HidReaderState::new();
            hid_state.start_polling(handle.clone());

            app.manage(apo_state);
            app.manage(audio_state);
            app.manage(hid_state);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(audio) = window.try_state::<AudioServiceState>() {
                    audio.shutdown();
                }
                if let Some(hid) = window.try_state::<HidReaderState>() {
                    hid.stop();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_controller_state,
            get_apo_config,
            set_apo_config_path,
            apply_apo_gain,
            list_running_processes,
            get_audio_status,
            start_audio_boost,
            stop_audio_boost,
            update_dsp_params,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DSWire Tauri application");
}
