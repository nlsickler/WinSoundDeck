use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use audio_core::icon::extract_exe_icon_data_url;
use audio_core::ipc::{DaemonStatus, IpcRequest, IpcResponse, PeakLevels, PresetSummary};
use audio_core::{DataFlow, DeviceRole};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::daemon_ipc::{ipc_call, ipc_call_async};
use crate::tray::refresh_tray_menu;

#[derive(Serialize)]
pub struct PresetsList {
    active_preset_id: Option<String>,
    presets: Vec<PresetSummary>,
}

#[derive(Default)]
pub struct AppIconCache(Arc<Mutex<HashMap<String, Option<String>>>>);

async fn ipc_and_refresh_tray(app: AppHandle, req: IpcRequest) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || ipc_call(req))
        .await
        .map_err(|e| format!("IPC task failed: {e}"))??;
    tauri::async_runtime::spawn_blocking(move || {
        refresh_tray_menu(&app);
    });
    Ok(())
}

#[tauri::command]
pub async fn get_app_icons(
    paths: Vec<String>,
    cache: tauri::State<'_, AppIconCache>,
) -> Result<HashMap<String, String>, String> {
    let cache = Arc::clone(&cache.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut missing = Vec::new();
        let mut result = HashMap::new();
        if let Ok(guard) = cache.lock() {
            for path in &paths {
                match guard.get(path) {
                    Some(Some(url)) => {
                        result.insert(path.clone(), url.clone());
                    }
                    Some(None) => {}
                    None => missing.push(path.clone()),
                }
            }
        }

        if !missing.is_empty() {
            let extracted: Vec<(String, Option<String>)> = missing
                .into_iter()
                .map(|p| {
                    let url = extract_exe_icon_data_url(&p);
                    (p, url)
                })
                .collect();
            if let Ok(mut guard) = cache.lock() {
                for (p, url) in extracted {
                    if let Some(ref u) = url {
                        result.insert(p.clone(), u.clone());
                    }
                    guard.insert(p, url);
                }
            }
        }

        result
    })
    .await
    .map_err(|e| format!("Icon task failed: {e}"))
}

#[tauri::command]
pub async fn get_status() -> Result<DaemonStatus, String> {
    match ipc_call_async(IpcRequest::GetStatus).await? {
        IpcResponse::Status(status) => Ok(status),
        _ => Err("Unexpected response to GetStatus".to_string()),
    }
}

#[tauri::command]
pub async fn get_peaks() -> Result<PeakLevels, String> {
    match ipc_call_async(IpcRequest::GetPeaks).await? {
        IpcResponse::Peaks(p) => Ok(p),
        other => Err(format!("Unexpected response: {other:?}")),
    }
}

#[tauri::command]
pub async fn list_presets() -> Result<PresetsList, String> {
    match ipc_call_async(IpcRequest::ListPresets).await? {
        IpcResponse::Presets {
            active_preset_id,
            presets,
        } => Ok(PresetsList {
            active_preset_id,
            presets,
        }),
        _ => Err("Unexpected response to ListPresets".to_string()),
    }
}

#[tauri::command]
pub async fn apply_preset(app: AppHandle, id: String) -> Result<(), String> {
    ipc_and_refresh_tray(app, IpcRequest::ApplyPreset { id }).await
}

#[tauri::command]
pub async fn save_current_as_preset(app: AppHandle, name: String) -> Result<(), String> {
    ipc_and_refresh_tray(app, IpcRequest::SaveCurrentAsPreset { name }).await
}

#[tauri::command]
pub async fn delete_preset(app: AppHandle, id: String) -> Result<(), String> {
    ipc_and_refresh_tray(app, IpcRequest::DeletePreset { id }).await
}

#[tauri::command]
pub async fn rename_preset(app: AppHandle, id: String, new_name: String) -> Result<(), String> {
    ipc_and_refresh_tray(app, IpcRequest::RenamePreset { id, new_name }).await
}

#[tauri::command]
pub async fn reorder_presets(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    ipc_and_refresh_tray(app, IpcRequest::ReorderPresets { ids }).await
}

#[tauri::command]
pub async fn clear_active_preset(app: AppHandle) -> Result<(), String> {
    ipc_and_refresh_tray(app, IpcRequest::ClearActivePreset).await
}

async fn ipc_ok(req: IpcRequest) -> Result<(), String> {
    ipc_call_async(req).await.map(|_| ())
}

#[tauri::command]
pub async fn set_endpoint_volume(
    flow: DataFlow,
    endpoint_id: String,
    volume: f32,
) -> Result<(), String> {
    ipc_ok(IpcRequest::SetEndpointVolume {
        flow,
        endpoint_id,
        volume,
    })
    .await
}

#[tauri::command]
pub async fn set_endpoint_mute(
    flow: DataFlow,
    endpoint_id: String,
    muted: bool,
) -> Result<(), String> {
    ipc_ok(IpcRequest::SetEndpointMute {
        flow,
        endpoint_id,
        muted,
    })
    .await
}

#[tauri::command]
pub async fn set_session_mute(
    endpoint_id: String,
    pid: u32,
    app_key: Option<String>,
    muted: bool,
) -> Result<(), String> {
    ipc_ok(IpcRequest::SetSessionMute {
        endpoint_id,
        pid,
        app_key,
        muted,
    })
    .await
}

#[tauri::command]
pub async fn route_app(
    pid: u32,
    app_key: Option<String>,
    flow: DataFlow,
    endpoint_id: String,
) -> Result<(), String> {
    ipc_ok(IpcRequest::RouteApp {
        pid,
        app_key,
        flow,
        endpoint_id,
    })
    .await
}

#[tauri::command]
pub async fn start_loopback(
    pid: u32,
    app_key: Option<String>,
    target_endpoint_id: String,
    volume: f32,
) -> Result<(), String> {
    ipc_ok(IpcRequest::StartLoopback {
        pid,
        app_key,
        target_endpoint_id,
        volume,
    })
    .await
}

#[tauri::command]
pub async fn stop_loopback(
    pid: u32,
    app_key: Option<String>,
    target_endpoint_id: String,
) -> Result<(), String> {
    ipc_ok(IpcRequest::StopLoopback {
        pid,
        app_key,
        target_endpoint_id,
    })
    .await
}

#[tauri::command]
pub async fn set_app_output_volume(
    pid: u32,
    app_key: Option<String>,
    endpoint_id: String,
    volume: f32,
    finalize: bool,
) -> Result<(), String> {
    ipc_ok(IpcRequest::SetAppOutputVolume {
        pid,
        app_key,
        endpoint_id,
        volume,
        finalize,
    })
    .await
}

#[tauri::command]
pub async fn set_app_pinned(pid: u32, app_key: Option<String>, pinned: bool) -> Result<(), String> {
    ipc_ok(IpcRequest::SetAppPinned {
        pid,
        app_key,
        pinned,
    })
    .await
}

#[tauri::command]
pub async fn clear_unpinned_apps() -> Result<(), String> {
    ipc_ok(IpcRequest::ClearUnpinnedApps).await
}

#[tauri::command]
pub async fn set_endpoint_allowed(endpoint_id: String, allowed: bool) -> Result<(), String> {
    ipc_ok(IpcRequest::SetEndpointAllowed {
        endpoint_id,
        allowed,
    })
    .await
}

#[tauri::command]
pub async fn forget_endpoint(endpoint_id: String) -> Result<(), String> {
    ipc_ok(IpcRequest::ForgetEndpoint { endpoint_id }).await
}

#[tauri::command]
pub async fn forget_offline_endpoints() -> Result<(), String> {
    ipc_ok(IpcRequest::ForgetOfflineEndpoints).await
}

#[tauri::command]
pub async fn set_default_endpoint(endpoint_id: String, role: DeviceRole) -> Result<(), String> {
    ipc_ok(IpcRequest::SetDefaultEndpoint { endpoint_id, role }).await
}

#[tauri::command]
pub async fn set_include_disconnected(include: bool) -> Result<(), String> {
    ipc_ok(IpcRequest::SetIncludeDisconnected { include }).await
}

#[tauri::command]
pub async fn start_daemon(app: AppHandle) -> Result<(), String> {
    let started = tauri::async_runtime::spawn_blocking(crate::daemon_ipc::ensure_daemon_running)
        .await
        .map_err(|e| format!("Start daemon task failed: {e}"))?;
    if !started {
        return Err("WinSoundDeck daemon failed to start or respond on named pipe".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        refresh_tray_menu(&app);
    });
    Ok(())
}

#[tauri::command]
pub fn get_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[tauri::command]
pub fn log_ui_error(context: String, message: String) {
    audio_core::log_error!("UI [{context}]: {message}");
}

#[tauri::command]
pub fn open_devtools(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        win.open_devtools();
    }
}
