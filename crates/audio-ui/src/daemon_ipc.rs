//! Async Tauri-to-daemon named-pipe client, error logging, and sidecar process launcher.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use audio_core::ipc::{send_ipc_request, IpcRequest, IpcResponse, DEFAULT_PIPE_NAME};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn ipc_request_label(req: &IpcRequest) -> &'static str {
    match req {
        IpcRequest::Ping => "Ping",
        IpcRequest::GetStatus => "GetStatus",
        IpcRequest::GetPeaks => "GetPeaks",
        IpcRequest::ListPresets => "ListPresets",
        IpcRequest::ApplyPreset { .. } => "ApplyPreset",
        IpcRequest::SaveCurrentAsPreset { .. } => "SaveCurrentAsPreset",
        IpcRequest::DeletePreset { .. } => "DeletePreset",
        IpcRequest::RenamePreset { .. } => "RenamePreset",
        IpcRequest::ReorderPresets { .. } => "ReorderPresets",
        IpcRequest::ClearActivePreset => "ClearActivePreset",
        IpcRequest::SetEndpointVolume { .. } => "SetEndpointVolume",
        IpcRequest::SetEndpointMute { .. } => "SetEndpointMute",
        IpcRequest::SetSessionMute { .. } => "SetSessionMute",
        IpcRequest::RouteApp { .. } => "RouteApp",
        IpcRequest::StartLoopback { .. } => "StartLoopback",
        IpcRequest::StopLoopback { .. } => "StopLoopback",
        IpcRequest::SetAppOutputVolume { .. } => "SetAppOutputVolume",
        IpcRequest::SetAppPinned { .. } => "SetAppPinned",
        IpcRequest::ClearUnpinnedApps => "ClearUnpinnedApps",
        IpcRequest::SetEndpointAllowed { .. } => "SetEndpointAllowed",
        IpcRequest::ForgetEndpoint { .. } => "ForgetEndpoint",
        IpcRequest::ForgetOfflineEndpoints => "ForgetOfflineEndpoints",
        IpcRequest::SetDefaultEndpoint { .. } => "SetDefaultEndpoint",
        IpcRequest::SetIncludeDisconnected { .. } => "SetIncludeDisconnected",
        IpcRequest::Shutdown => "Shutdown",
    }
}

pub fn ipc_call(req: IpcRequest) -> Result<IpcResponse, String> {
    let label = ipc_request_label(&req);
    let resp = send_ipc_request(DEFAULT_PIPE_NAME, &req).map_err(|e| {
        let msg = e.to_string();
        if matches!(req, IpcRequest::GetPeaks) {
            audio_core::log_debug!("IPC {label} transport failed: {msg}");
        } else {
            audio_core::log_error!("IPC {label} transport failed: {msg}");
        }
        msg
    })?;
    match resp {
        IpcResponse::Error { message } => {
            audio_core::log_error!("IPC {label} returned error: {message}");
            Err(message)
        }
        other => Ok(other),
    }
}

pub async fn ipc_call_async(req: IpcRequest) -> Result<IpcResponse, String> {
    tauri::async_runtime::spawn_blocking(move || ipc_call(req))
        .await
        .map_err(|e| format!("IPC task failed: {e}"))?
}

pub fn daemon_launch_command(current_exe: Option<&Path>) -> (PathBuf, &'static [&'static str]) {
    #[cfg(feature = "portable")]
    {
        let exe = current_exe
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("WinSoundDeck.exe"));
        (exe, &["--daemon"])
    }
    #[cfg(not(feature = "portable"))]
    {
        let daemon_path = current_exe
            .and_then(|p| p.parent().map(|dir| dir.join("winsounddeck-daemon.exe")))
            .unwrap_or_else(|| PathBuf::from("winsounddeck-daemon.exe"));
        (daemon_path, &[])
    }
}

pub fn ensure_daemon_running() {
    if matches!(
        send_ipc_request(DEFAULT_PIPE_NAME, &IpcRequest::Ping),
        Ok(IpcResponse::Pong)
    ) {
        return;
    }

    let current_exe = std::env::current_exe().ok();
    let (daemon_path, args) = daemon_launch_command(current_exe.as_deref());

    if Command::new(daemon_path)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
    {
        for _ in 0..20 {
            if matches!(
                send_ipc_request(DEFAULT_PIPE_NAME, &IpcRequest::Ping),
                Ok(IpcResponse::Pong)
            ) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::daemon_launch_command;
    use std::path::Path;

    #[test]
    fn daemon_launch_command_matches_build_mode() {
        let exe = Path::new("C:\\Apps\\WinSoundDeck.exe");
        let (path, args) = daemon_launch_command(Some(exe));
        #[cfg(feature = "portable")]
        {
            assert_eq!(path, exe);
            assert_eq!(args, &["--daemon"]);
            let (fallback, fb_args) = daemon_launch_command(None);
            assert_eq!(fallback, Path::new("WinSoundDeck.exe"));
            assert_eq!(fb_args, &["--daemon"]);
        }
        #[cfg(not(feature = "portable"))]
        {
            assert_eq!(path, Path::new("C:\\Apps\\winsounddeck-daemon.exe"));
            assert!(args.is_empty());
            let (fallback, fb_args) = daemon_launch_command(None);
            assert_eq!(fallback, Path::new("winsounddeck-daemon.exe"));
            assert!(fb_args.is_empty());
        }
    }
}
