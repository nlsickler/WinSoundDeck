use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use audio_core::ipc::{IpcRequest, IpcResponse, DEFAULT_PIPE_NAME};

pub const DAEMON_EXE_ENV: &str = "WINSOUNDDECK_DAEMON_EXE";
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(100);
pub const DEFAULT_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonLaunch {
    pub program: PathBuf,
    pub args: Vec<String>,
}

fn push_pipe_args(args: &mut Vec<String>, pipe_name: &str) {
    if pipe_name != DEFAULT_PIPE_NAME {
        args.push("--pipe".to_string());
        args.push(pipe_name.to_string());
    }
}

pub fn resolve_daemon_launch_with(
    env_override: Option<&str>,
    current_exe: Option<&Path>,
    pipe_name: &str,
) -> Result<DaemonLaunch, String> {
    if let Some(raw) = env_override {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let mut args = Vec::new();
            push_pipe_args(&mut args, pipe_name);
            return Ok(DaemonLaunch {
                program: PathBuf::from(trimmed),
                args,
            });
        }
    }

    let dir = current_exe.and_then(Path::parent).ok_or_else(|| {
        "Could not determine directory of winsounddeck-cli.exe to locate winsounddeck-daemon.exe"
            .to_string()
    })?;

    let daemon = dir.join("winsounddeck-daemon.exe");
    if daemon.exists() {
        let mut args = Vec::new();
        push_pipe_args(&mut args, pipe_name);
        return Ok(DaemonLaunch {
            program: daemon,
            args,
        });
    }

    let portable = dir.join("WinSoundDeck-portable.exe");
    if portable.exists() {
        let mut args = vec!["--daemon".to_string()];
        push_pipe_args(&mut args, pipe_name);
        return Ok(DaemonLaunch {
            program: portable,
            args,
        });
    }

    Err(format!(
        "Could not find winsounddeck-daemon.exe or WinSoundDeck-portable.exe in '{}'",
        dir.display()
    ))
}

pub fn resolve_daemon_launch(pipe_name: &str) -> Result<DaemonLaunch, String> {
    let env_override = std::env::var(DAEMON_EXE_ENV).ok();
    let current_exe = std::env::current_exe().ok();
    resolve_daemon_launch_with(env_override.as_deref(), current_exe.as_deref(), pipe_name)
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

pub fn spawn_daemon(launch: &DaemonLaunch) -> Result<(), String> {
    audio_core::ipc::with_non_inheritable_stdio(|| {
        Command::new(&launch.program)
            .args(&launch.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    })
    .map_err(|e| format!("Failed to start '{}': {e}", launch.program.display()))?;
    Ok(())
}

pub fn default_autostart(pipe_name: &str) -> Result<(), String> {
    let launch = resolve_daemon_launch(pipe_name)?;
    spawn_daemon(&launch)?;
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
    fn resolve_daemon_launch_prefers_env_override_then_daemon_then_portable() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("wsd_autostart_{}_{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cli_exe = dir.join("winsounddeck-cli.exe");
        let daemon = dir.join("winsounddeck-daemon.exe");
        let portable = dir.join("WinSoundDeck-portable.exe");
        let custom_pipe = r"\\.\pipe\wsd-custom-test";

        // Env override wins with default pipe -> no args.
        assert_eq!(
            resolve_daemon_launch_with(
                Some(r" C:\custom\MyDaemon.exe "),
                Some(&cli_exe),
                DEFAULT_PIPE_NAME
            ),
            Ok(DaemonLaunch {
                program: PathBuf::from(r"C:\custom\MyDaemon.exe"),
                args: Vec::new(),
            })
        );

        // Env override with custom pipe appends --pipe <pipe>.
        assert_eq!(
            resolve_daemon_launch_with(
                Some(r"C:\custom\MyDaemon.exe"),
                Some(&cli_exe),
                custom_pipe
            ),
            Ok(DaemonLaunch {
                program: PathBuf::from(r"C:\custom\MyDaemon.exe"),
                args: vec!["--pipe".to_string(), custom_pipe.to_string()],
            })
        );

        // No sibling found -> error naming both candidates.
        let err =
            resolve_daemon_launch_with(Some("   "), Some(&cli_exe), DEFAULT_PIPE_NAME).unwrap_err();
        assert!(err.contains("winsounddeck-daemon.exe"));
        assert!(err.contains("WinSoundDeck-portable.exe"));
        assert!(resolve_daemon_launch_with(None, Some(&cli_exe), DEFAULT_PIPE_NAME).is_err());
        assert!(resolve_daemon_launch_with(None, None, DEFAULT_PIPE_NAME).is_err());

        // Portable fallback launches with --daemon (plus --pipe when custom).
        std::fs::write(&portable, b"").unwrap();
        assert_eq!(
            resolve_daemon_launch_with(None, Some(&cli_exe), DEFAULT_PIPE_NAME),
            Ok(DaemonLaunch {
                program: portable.clone(),
                args: vec!["--daemon".to_string()],
            })
        );
        assert_eq!(
            resolve_daemon_launch_with(None, Some(&cli_exe), custom_pipe),
            Ok(DaemonLaunch {
                program: portable,
                args: vec![
                    "--daemon".to_string(),
                    "--pipe".to_string(),
                    custom_pipe.to_string(),
                ],
            })
        );

        // winsounddeck-daemon.exe takes precedence over portable.
        std::fs::write(&daemon, b"").unwrap();
        assert_eq!(
            resolve_daemon_launch_with(None, Some(&cli_exe), DEFAULT_PIPE_NAME),
            Ok(DaemonLaunch {
                program: daemon.clone(),
                args: Vec::new(),
            })
        );
        assert_eq!(
            resolve_daemon_launch_with(None, Some(&cli_exe), custom_pipe),
            Ok(DaemonLaunch {
                program: daemon,
                args: vec!["--pipe".to_string(), custom_pipe.to_string()],
            })
        );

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
