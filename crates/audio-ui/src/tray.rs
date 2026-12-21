use std::sync::{Arc, Mutex};
use std::time::Duration;

use audio_core::ipc::{
    send_ipc_request_with_timeout, IpcRequest, IpcResponse, PresetSummary, DEFAULT_PIPE_NAME,
};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager};

use crate::daemon_ipc::ipc_call;
use crate::window_state::{
    capture_window_state, save_window_state, show_main_window, window_state_path, WindowState,
};

pub type TrayPresetSnapshot = (Option<String>, Vec<PresetSummary>);

const TRAY_SYNC_INTERVAL: Duration = Duration::from_secs(2);
const TRAY_POLL_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct TrayPresetCache(Mutex<Option<TrayPresetSnapshot>>);

pub(crate) fn should_update_tray_menu(
    cached: &Option<TrayPresetSnapshot>,
    next: &Option<TrayPresetSnapshot>,
) -> bool {
    cached != next
}

pub fn build_tray_menu_with_presets(
    app: &AppHandle,
    preset_data: Option<TrayPresetSnapshot>,
) -> tauri::Result<Menu<tauri::Wry>> {
    let open_item = MenuItem::with_id(app, "open", "Open WinSoundDeck", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let mut items: Vec<Box<dyn tauri::menu::IsMenuItem<tauri::Wry>>> = vec![Box::new(open_item)];

    if let Some((active_preset_id, presets)) = preset_data {
        if !presets.is_empty() {
            items.push(Box::new(PredefinedMenuItem::separator(app)?));
            for p in presets {
                let is_active = active_preset_id.as_deref() == Some(p.id.as_str());
                let label = if is_active {
                    format!("✓ {}", p.name)
                } else {
                    p.name
                };
                let item =
                    MenuItem::with_id(app, format!("preset:{}", p.id), label, true, None::<&str>)?;
                items.push(Box::new(item));
            }
        }
    }

    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(quit_item));

    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        items.iter().map(|b| b.as_ref()).collect();
    Menu::with_items(app, &refs)
}

fn fetch_preset_snapshot() -> Option<TrayPresetSnapshot> {
    match send_ipc_request_with_timeout(
        DEFAULT_PIPE_NAME,
        &IpcRequest::ListPresets,
        TRAY_POLL_TIMEOUT,
    ) {
        Ok(IpcResponse::Presets {
            active_preset_id,
            presets,
        }) => Some((active_preset_id, presets)),
        _ => None,
    }
}

pub fn refresh_tray_menu(app: &AppHandle) {
    let next = fetch_preset_snapshot();
    let Some(tray) = app.tray_by_id("main-tray") else {
        return;
    };
    let cache = app.state::<TrayPresetCache>();
    let changed = cache
        .0
        .lock()
        .map(|cached| should_update_tray_menu(&cached, &next))
        .unwrap_or(true);
    if !changed {
        return;
    }
    if let Ok(menu) = build_tray_menu_with_presets(app, next.clone()) {
        if tray.set_menu(Some(menu)).is_ok() {
            if let Ok(mut cached) = cache.0.lock() {
                *cached = next;
            }
        }
    }
}

pub fn spawn_tray_sync_loop(app: AppHandle) {
    std::thread::spawn(move || {
        crate::daemon_ipc::ensure_daemon_running();
        refresh_tray_menu(&app);
        loop {
            std::thread::sleep(TRAY_SYNC_INTERVAL);
            refresh_tray_menu(&app);
        }
    });
}

pub fn setup_tray(app: &mut App, win_state: Arc<Mutex<Option<WindowState>>>) -> tauri::Result<()> {
    let menu = build_tray_menu_with_presets(app.handle(), None)?;
    let mut tray_builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("WinSoundDeck");
    if let Some(icon) = app.default_window_icon().cloned() {
        tray_builder = tray_builder.icon(icon);
    }
    tray_builder
        .on_menu_event(move |app, event| {
            let id = event.id.as_ref();
            if id == "open" {
                show_main_window(app);
            } else if id == "quit" {
                if let Some(win) = app.get_webview_window("main") {
                    if let Some(st) = capture_window_state(&win) {
                        save_window_state(&window_state_path(), &st);
                    } else if let Ok(guard) = win_state.lock() {
                        if let Some(st) = *guard {
                            save_window_state(&window_state_path(), &st);
                        }
                    }
                    let _ = win.hide();
                }
                let handle = app.clone();
                std::thread::spawn(move || {
                    let _ = send_ipc_request_with_timeout(
                        DEFAULT_PIPE_NAME,
                        &IpcRequest::Shutdown,
                        Duration::from_millis(500),
                    );
                    handle.exit(0);
                });
            } else if let Some(preset_id) = id.strip_prefix("preset:") {
                let preset_id = preset_id.to_string();
                let handle = app.clone();
                std::thread::spawn(move || {
                    let _ = ipc_call(IpcRequest::ApplyPreset { id: preset_id });
                    refresh_tray_menu(&handle);
                });
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: &str, name: &str) -> PresetSummary {
        PresetSummary {
            id: id.to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn should_update_tray_menu_detects_only_real_changes_and_offline_reset() {
        let initial = Some((
            Some("a".to_string()),
            vec![summary("a", "Alpha"), summary("b", "Beta")],
        ));
        let mut cache: Option<TrayPresetSnapshot> = None;
        assert!(!should_update_tray_menu(&cache, &None));
        assert!(should_update_tray_menu(&cache, &initial));

        cache = initial.clone();
        assert!(!should_update_tray_menu(&cache, &initial));

        // Daemon went offline -> rebuild menu with None to clear stale presets.
        assert!(should_update_tray_menu(&cache, &None));

        let active_changed = Some((
            Some("b".to_string()),
            vec![summary("a", "Alpha"), summary("b", "Beta")],
        ));
        assert!(should_update_tray_menu(&cache, &active_changed));

        let active_cleared = Some((None, vec![summary("a", "Alpha"), summary("b", "Beta")]));
        assert!(should_update_tray_menu(&cache, &active_cleared));

        let renamed = Some((
            Some("a".to_string()),
            vec![summary("a", "Alpha 2"), summary("b", "Beta")],
        ));
        assert!(should_update_tray_menu(&cache, &renamed));

        let reordered = Some((
            Some("a".to_string()),
            vec![summary("b", "Beta"), summary("a", "Alpha")],
        ));
        assert!(should_update_tray_menu(&cache, &reordered));

        let emptied = Some((None, Vec::new()));
        assert!(should_update_tray_menu(&cache, &emptied));
    }
}
