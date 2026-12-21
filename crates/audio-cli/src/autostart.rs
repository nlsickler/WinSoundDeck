use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use audio_core::ipc::{IpcRequest, IpcResponse};

pub const UI_EXE_ENV: &str = "WINSOUNDDECK_UI_EXE";
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(100);
pub const DEFAULT_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

pub fn resolve_ui_exe_with(
    env_override: Option<&str>,
    current_exe: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(raw) = env_override {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    let dir = current_exe.and_then(Path::parent).ok_or_else(|| {
        "Could not determine directory of winsounddeck-cli.exe to locate WinSoundDeck.exe"
            .to_string()
    })?;

    let installed = dir.join("WinSoundDeck.exe");
    if installed.exists() {
        return Ok(installed);
    }

    let portable = dir.join("WinSoundDeck-portable.exe");
    if portable.exists() {
        return Ok(portable);
    }

    Err(format!(
        "Could not find WinSoundDeck.exe or WinSoundDeck-portable.exe in '{}'",
        dir.display()
    ))
}

pub fn resolve_ui_exe() -> Result<PathBuf, String> {
    let env_override = std::env::var(UI_EXE_ENV).ok();
    let current_exe = std::env::current_exe().ok();
    resolve_ui_exe_with(env_override.as_deref(), current_exe.as_deref())
}

pub fn poll_for_pong<F>(
    pipe_name: &str,
    timeout: Duration,
    poll_interval: Duration,
    ping: &mut F,
) -> Result<(), String>
where
    F: FnMut(&str, &IpcRequest) -> std::io::Result<IpcResponse>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if matches!(ping(pipe_name, &IpcRequest::Ping), Ok(IpcResponse::Pong)) {
            return Ok(());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "WinSoundDeck daemon pipe '{pipe_name}' did not respond within {:.1}s after auto-start.",
                timeout.as_secs_f64()
            ));
        }
        let remaining = deadline.saturating_duration_since(now);
        std::thread::sleep(poll_interval.min(remaining));
    }
}

pub fn spawn_minimized(ui_exe: &Path) -> Result<(), String> {
    Command::new(ui_exe)
        .arg("--minimized")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed to start '{}' --minimized: {e}", ui_exe.display()))?;
    Ok(())
}

pub fn default_autostart(pipe_name: &str) -> Result<(), String> {
    let ui_exe = resolve_ui_exe()?;
    spawn_minimized(&ui_exe)?;
    poll_for_pong(
        pipe_name,
        DEFAULT_WAIT_TIMEOUT,
        DEFAULT_POLL_INTERVAL,
        &mut audio_core::ipc::send_ipc_request,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_ui_exe_prefers_env_override_then_installed_then_portable() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("wsd_autostart_{}_{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cli_exe = dir.join("winsounddeck-cli.exe");
        let installed = dir.join("WinSoundDeck.exe");
        let portable = dir.join("WinSoundDeck-portable.exe");

        // Env override wins even when blank/missing siblings exist.
        assert_eq!(
            resolve_ui_exe_with(Some(r" C:\custom\MyUI.exe "), Some(&cli_exe)),
            Ok(PathBuf::from(r"C:\custom\MyUI.exe"))
        );

        // No sibling found -> error.
        assert!(resolve_ui_exe_with(Some("   "), Some(&cli_exe)).is_err());
        assert!(resolve_ui_exe_with(None, Some(&cli_exe)).is_err());
        assert!(resolve_ui_exe_with(None, None).is_err());

        // Portable fallback works when only WinSoundDeck-portable.exe exists.
        std::fs::write(&portable, b"").unwrap();
        assert_eq!(
            resolve_ui_exe_with(None, Some(&cli_exe)),
            Ok(portable.clone())
        );

        // WinSoundDeck.exe takes precedence over portable.
        std::fs::write(&installed, b"").unwrap();
        assert_eq!(resolve_ui_exe_with(None, Some(&cli_exe)), Ok(installed));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_for_pong_retries_until_ready_and_errors_on_timeout() {
        let mut attempts = 0;
        let ok = poll_for_pong(
            r"\\.\pipe\test",
            Duration::from_millis(200),
            Duration::from_millis(10),
            &mut |_, req| {
                assert!(matches!(req, IpcRequest::Ping));
                attempts += 1;
                if attempts < 3 {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "not ready",
                    ))
                } else {
                    Ok(IpcResponse::Pong)
                }
            },
        );
        assert_eq!(ok, Ok(()));
        assert_eq!(attempts, 3);

        let err = poll_for_pong(
            r"\\.\pipe\never",
            Duration::from_millis(30),
            Duration::from_millis(10),
            &mut |_, _| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "still down",
                ))
            },
        );
        assert!(err.is_err());
        assert!(err.unwrap_err().contains(r"\\.\pipe\never"));
    }
}
