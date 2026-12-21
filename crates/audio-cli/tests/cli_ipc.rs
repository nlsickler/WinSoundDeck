use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use audio_core::ipc::{serve_named_pipe_concurrent, IpcRequest, IpcResponse, PresetSummary};

static PIPE_COUNTER: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
struct MockPresetState {
    active_preset_id: Option<String>,
    presets: Vec<PresetSummary>,
}

impl MockPresetState {
    fn new() -> Self {
        Self {
            active_preset_id: Some("speakers".to_string()),
            presets: vec![
                PresetSummary {
                    id: "speakers".to_string(),
                    name: "Speakers".to_string(),
                },
                PresetSummary {
                    id: "audio".to_string(),
                    name: "🔈 Audio".to_string(),
                },
                PresetSummary {
                    id: "audio-2".to_string(),
                    name: "🎧 Audio".to_string(),
                },
                PresetSummary {
                    id: "dup-1".to_string(),
                    name: "Gaming".to_string(),
                },
                PresetSummary {
                    id: "dup-2".to_string(),
                    name: "gaming".to_string(),
                },
            ],
        }
    }

    fn resolve<'a>(&'a self, target: &str) -> Result<&'a PresetSummary, String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("Preset target cannot be empty".to_string());
        }
        if let Some(exact) = self.presets.iter().find(|p| p.id == trimmed) {
            return Ok(exact);
        }
        let needle = trimmed.to_lowercase();
        let matches: Vec<&PresetSummary> = self
            .presets
            .iter()
            .filter(|p| p.name.trim().to_lowercase() == needle)
            .collect();
        match matches.as_slice() {
            [] => Err(format!("Preset '{trimmed}' not found")),
            [single] => Ok(*single),
            many => {
                let ids = many
                    .iter()
                    .map(|p| p.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(format!(
                    "Preset name '{trimmed}' is ambiguous (matches IDs: {ids}). Specify a preset ID instead."
                ))
            }
        }
    }
}

struct MockServer {
    pipe_name: String,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MockServer {
    fn start() -> Self {
        let id = PIPE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pipe_name = format!(
            r"\\.\pipe\winsounddeck-cli-test-{}-{id}",
            std::process::id()
        );
        let server_pipe = pipe_name.clone();
        let state = Arc::new(Mutex::new(MockPresetState::new()));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        let thread = std::thread::spawn(move || {
            let _ = ready_tx.send(());
            let state_h = Arc::clone(&state);
            serve_named_pipe_concurrent(
                &server_pipe,
                2,
                || Ok(()),
                move |_, req| {
                    let mut guard = state_h.lock().expect("mock state lock");
                    match req {
                        IpcRequest::Ping => (IpcResponse::Pong, false),
                        IpcRequest::ListPresets => (
                            IpcResponse::Presets {
                                active_preset_id: guard.active_preset_id.clone(),
                                presets: guard.presets.clone(),
                            },
                            false,
                        ),
                        IpcRequest::ApplyPreset { id } => match guard.resolve(&id) {
                            Ok(preset) => {
                                guard.active_preset_id = Some(preset.id.clone());
                                (IpcResponse::Ok, false)
                            }
                            Err(message) => (IpcResponse::Error { message }, false),
                        },
                        IpcRequest::ClearActivePreset => {
                            guard.active_preset_id = None;
                            (IpcResponse::Ok, false)
                        }
                        IpcRequest::Shutdown => (IpcResponse::Ok, true),
                        other => (
                            IpcResponse::Error {
                                message: format!("Unsupported mock request: {other:?}"),
                            },
                            false,
                        ),
                    }
                },
            )
            .expect("mock named pipe server");
        });

        ready_rx.recv().expect("mock server ready");
        Self {
            pipe_name,
            thread: Some(thread),
        }
    }

    fn run_cli(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
            .arg("--pipe")
            .arg(&self.pipe_name)
            .args(args)
            .output()
            .expect("run winsounddeck-cli")
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        let _ = audio_core::ipc::send_ipc_request_with_timeout(
            &self.pipe_name,
            &IpcRequest::Shutdown,
            std::time::Duration::from_secs(2),
        );
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[test]
fn cli_binary_exercises_list_apply_status_clear_and_error_exit_codes() {
    let server = MockServer::start();

    // 1. Human list
    let list = server.run_cli(&["preset", "list"]);
    assert_eq!(list.status.code(), Some(0));
    let list_out = String::from_utf8(list.stdout).unwrap();
    assert!(list_out.contains("* speakers  Speakers"));
    assert!(list_out.contains("  audio-2  🎧 Audio"));

    // 2. JSON list
    let list_json = server.run_cli(&["preset", "list", "--json"]);
    assert_eq!(list_json.status.code(), Some(0));
    let parsed_list: serde_json::Value =
        serde_json::from_slice(&list_json.stdout).expect("valid json");
    assert_eq!(parsed_list["active_preset_id"], "speakers");
    assert_eq!(parsed_list["presets"].as_array().unwrap().len(), 5);

    // 3. Apply by emoji name (case-insensitive)
    let apply_emoji = server.run_cli(&["preset", "apply", "🎧 audio"]);
    assert_eq!(apply_emoji.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(apply_emoji.stdout).unwrap(),
        "Applied preset '🎧 audio'\n"
    );

    // 4. Re-applying active preset is idempotent
    let apply_again = server.run_cli(&["preset", "apply", "audio-2"]);
    assert_eq!(apply_again.status.code(), Some(0));

    // 5. Status JSON reflects updated active preset
    let status_json = server.run_cli(&["preset", "status", "--json"]);
    assert_eq!(status_json.status.code(), Some(0));
    let parsed_status: serde_json::Value =
        serde_json::from_slice(&status_json.stdout).expect("valid json");
    assert_eq!(parsed_status["active_preset_id"], "audio-2");
    assert_eq!(parsed_status["active_preset_name"], "🎧 Audio");

    // 6. Ambiguous name returns exit code 1 with IDs
    let ambiguous = server.run_cli(&["preset", "apply", "GAMING"]);
    assert_eq!(ambiguous.status.code(), Some(1));
    let amb_err = String::from_utf8(ambiguous.stderr).unwrap();
    assert!(amb_err.contains("dup-1"));
    assert!(amb_err.contains("dup-2"));

    // 7. Missing preset returns exit code 1
    let missing = server.run_cli(&["preset", "apply", "does-not-exist"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8(missing.stderr)
        .unwrap()
        .contains("not found"));

    // 8. Clear active preset
    let clear = server.run_cli(&["preset", "clear"]);
    assert_eq!(clear.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(clear.stdout).unwrap(),
        "Cleared active preset\n"
    );

    // 9. Status human confirms cleared
    let status_none = server.run_cli(&["preset", "status"]);
    assert_eq!(status_none.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(status_none.stdout).unwrap(),
        "Active preset: none\n"
    );
}

#[test]
fn cli_binary_reports_help_version_usage_and_unreachable_exit_codes() {
    let help = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .arg("--help")
        .output()
        .expect("run --help");
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8(help.stdout).unwrap().contains("USAGE:"));

    let version = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .arg("--version")
        .output()
        .expect("run --version");
    assert_eq!(version.status.code(), Some(0));
    assert!(String::from_utf8(version.stdout)
        .unwrap()
        .starts_with("winsounddeck-cli "));

    let usage = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .args(["preset", "unknown"])
        .output()
        .expect("run invalid args");
    assert_eq!(usage.status.code(), Some(2));
    assert!(!usage.stderr.is_empty());

    let unreachable_pipe = format!(
        r"\\.\pipe\winsounddeck-cli-missing-{}-{}",
        std::process::id(),
        PIPE_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let unreachable = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .args([
            "--pipe",
            &unreachable_pipe,
            "--no-autostart",
            "preset",
            "status",
        ])
        .output()
        .expect("run unreachable pipe");
    assert_eq!(unreachable.status.code(), Some(3));
    assert!(String::from_utf8(unreachable.stderr)
        .unwrap()
        .contains("unreachable"));
}

#[test]
fn cli_binary_executes_uri_commands_and_rejects_malformed_uris() {
    let server = MockServer::start();

    let apply_emoji =
        server.run_cli(&["--uri", "winsounddeck://preset/apply/%F0%9F%8E%A7%20Audio"]);
    assert_eq!(apply_emoji.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(apply_emoji.stdout).unwrap(),
        "Applied preset '🎧 Audio'\n"
    );

    let status_json = server.run_cli(&["preset", "status", "--json"]);
    assert_eq!(status_json.status.code(), Some(0));
    let parsed: serde_json::Value =
        serde_json::from_slice(&status_json.stdout).expect("valid json");
    assert_eq!(parsed["active_preset_id"], "audio-2");

    let clear = server.run_cli(&["--uri=winsounddeck://preset/clear"]);
    assert_eq!(clear.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(clear.stdout).unwrap(),
        "Cleared active preset\n"
    );

    let status_none = server.run_cli(&["preset", "status"]);
    assert_eq!(status_none.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(status_none.stdout).unwrap(),
        "Active preset: none\n"
    );

    let bad_uri = server.run_cli(&["--uri", "winsounddeck://preset/apply/%ZZ"]);
    assert_eq!(bad_uri.status.code(), Some(2));
    assert!(!bad_uri.stderr.is_empty());
}

fn write_mock_daemon_files(
    dir: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let marker_path = dir.join("launched_args.txt");
    let spawns_path = dir.join("spawn_count.txt");
    let script_path = dir.join("mock_daemon.ps1");
    let cmd_path = dir.join("mock_daemon.cmd");

    let ps_script = r#"param([string]$PipeArg)
$pipeName = $PipeArg -replace '^\\\\\.\\pipe\\', ''
if ([string]::IsNullOrWhiteSpace($pipeName)) {
    exit 1
}
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$pipe = New-Object System.IO.Pipes.NamedPipeServerStream($pipeName, [System.IO.Pipes.PipeDirection]::InOut, 1, [System.IO.Pipes.PipeTransmissionMode]::Byte, [System.IO.Pipes.PipeOptions]::Asynchronous)
try {
    for ($i = 0; $i -lt 50; $i++) {
        $task = $pipe.WaitForConnectionAsync()
        if (-not $task.Wait(10000)) {
            break
        }
        $reader = New-Object System.IO.StreamReader($pipe, $utf8NoBom, $false, 1024, $true)
        $writer = New-Object System.IO.StreamWriter($pipe, $utf8NoBom, 1024, $true)
        $writer.NewLine = "`n"
        $writer.AutoFlush = $true
        $line = $reader.ReadLine()
        $shouldStop = $false
        if ($line -match 'ping') {
            $writer.WriteLine('{"type":"pong"}')
        } elseif ($line -match 'apply_preset') {
            $writer.WriteLine('{"type":"ok"}')
        } elseif ($line -match 'shutdown') {
            $writer.WriteLine('{"type":"ok"}')
            $shouldStop = $true
        } else {
            $writer.WriteLine('{"type":"error","message":"unexpected"}')
        }
        $pipe.WaitForPipeDrain()
        $pipe.Disconnect()
        if ($shouldStop) {
            break
        }
    }
} finally {
    $pipe.Dispose()
}
"#;
    std::fs::write(&script_path, ps_script).expect("write mock daemon ps1");

    let cmd_script = format!(
        "@echo off\r\necho %*>\"{}\"\r\necho spawned>>\"{}\"\r\nif not \"%~1\"==\"--pipe\" exit /b 2\r\npowershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\" -PipeArg \"%~2\"\r\n",
        marker_path.display(),
        spawns_path.display(),
        script_path.display()
    );
    std::fs::write(&cmd_path, cmd_script).expect("write mock daemon cmd");
    (cmd_path, marker_path, spawns_path)
}

#[test]
fn cli_binary_autostarts_daemon_headless_with_pipe_and_retries_command() {
    let id = PIPE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let full_pipe = format!(
        r"\\.\pipe\winsounddeck-cli-auto-{}-{id}",
        std::process::id()
    );

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("wsd_auto_test_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let (cmd_path, marker_path, _) = write_mock_daemon_files(&dir);

    // First verify --no-autostart does NOT launch the mock daemon and exits with 3.
    let no_auto = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .env("WINSOUNDDECK_DAEMON_EXE", &cmd_path)
        .args([
            "--pipe",
            &full_pipe,
            "--no-autostart",
            "preset",
            "apply",
            "speakers",
        ])
        .output()
        .expect("run --no-autostart");
    assert_eq!(no_auto.status.code(), Some(3));
    assert!(
        !marker_path.exists(),
        "must not spawn daemon when --no-autostart is set"
    );

    // Now run without --no-autostart: CLI spawns mock daemon headless with --pipe, polls Ping, retries ApplyPreset.
    let auto = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .env("WINSOUNDDECK_DAEMON_EXE", &cmd_path)
        .args(["--pipe", &full_pipe, "preset", "apply", "speakers"])
        .output()
        .expect("run with autostart");

    let _ = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .args(["--pipe", &full_pipe, "daemon", "stop"])
        .output();

    let marker = std::fs::read_to_string(&marker_path).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        auto.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&auto.stdout),
        String::from_utf8_lossy(&auto.stderr)
    );
    assert_eq!(
        String::from_utf8(auto.stdout).unwrap(),
        "Applied preset 'speakers'\n"
    );
    assert_eq!(marker.trim(), format!("--pipe {full_pipe}"));
}

#[test]
fn cli_binary_daemon_start_status_and_stop_are_idempotent() {
    let id = PIPE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let full_pipe = format!(
        r"\\.\pipe\winsounddeck-cli-lifecycle-{}-{id}",
        std::process::id()
    );

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("wsd_lifecycle_test_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let (cmd_path, _, spawns_path) = write_mock_daemon_files(&dir);

    // 1. Status when stopped (human + JSON), never auto-starts.
    let status_stopped = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .env("WINSOUNDDECK_DAEMON_EXE", &cmd_path)
        .args(["--pipe", &full_pipe, "daemon", "status", "--json"])
        .output()
        .expect("daemon status stopped");
    assert_eq!(status_stopped.status.code(), Some(0));
    let parsed_stopped: serde_json::Value =
        serde_json::from_slice(&status_stopped.stdout).expect("valid json");
    assert_eq!(parsed_stopped["running"], false);
    assert_eq!(parsed_stopped["pipe"], full_pipe);
    assert!(!spawns_path.exists(), "status must not spawn daemon");

    // 2. First daemon start launches the mock daemon.
    let start_1 = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .env("WINSOUNDDECK_DAEMON_EXE", &cmd_path)
        .args(["--pipe", &full_pipe, "daemon", "start"])
        .output()
        .expect("daemon start 1");
    assert_eq!(
        start_1.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&start_1.stdout),
        String::from_utf8_lossy(&start_1.stderr)
    );
    assert_eq!(
        String::from_utf8(start_1.stdout).unwrap(),
        "Started WinSoundDeck daemon\n"
    );

    // 3. Second daemon start is idempotent and does not spawn another process.
    let start_2 = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .env("WINSOUNDDECK_DAEMON_EXE", &cmd_path)
        .args(["--pipe", &full_pipe, "daemon", "start"])
        .output()
        .expect("daemon start 2");
    assert_eq!(start_2.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(start_2.stdout).unwrap(),
        "WinSoundDeck daemon is already running\n"
    );
    let spawns = std::fs::read_to_string(&spawns_path).unwrap_or_default();
    assert_eq!(spawns.lines().count(), 1, "must only spawn once");

    // 4. Status when running reports running: true.
    let status_running = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .args(["--pipe", &full_pipe, "daemon", "status", "--json"])
        .output()
        .expect("daemon status running");
    assert_eq!(status_running.status.code(), Some(0));
    let parsed_running: serde_json::Value =
        serde_json::from_slice(&status_running.stdout).expect("valid json");
    assert_eq!(parsed_running["running"], true);
    assert_eq!(parsed_running["pipe"], full_pipe);

    // 5. Stop cleanly shuts down mock daemon and waits for pipe teardown.
    let stop_1 = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .args(["--pipe", &full_pipe, "daemon", "stop"])
        .output()
        .expect("daemon stop 1");
    assert_eq!(stop_1.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(stop_1.stdout).unwrap(),
        "Stopped WinSoundDeck daemon\n"
    );

    // 6. Immediate status --json reports running: false (no race).
    let status_after_stop = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .args(["--pipe", &full_pipe, "daemon", "status", "--json"])
        .output()
        .expect("daemon status after stop");
    assert_eq!(status_after_stop.status.code(), Some(0));
    let parsed_after: serde_json::Value =
        serde_json::from_slice(&status_after_stop.stdout).expect("valid json");
    assert_eq!(parsed_after["running"], false);

    // 7. Second stop is idempotent and does not auto-start.
    let stop_2 = Command::new(env!("CARGO_BIN_EXE_winsounddeck-cli"))
        .env("WINSOUNDDECK_DAEMON_EXE", &cmd_path)
        .args(["--pipe", &full_pipe, "daemon", "stop"])
        .output()
        .expect("daemon stop 2");
    assert_eq!(stop_2.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(stop_2.stdout).unwrap(),
        "WinSoundDeck daemon is already stopped\n"
    );
    let spawns_after = std::fs::read_to_string(&spawns_path).unwrap_or_default();
    assert_eq!(
        spawns_after.lines().count(),
        1,
        "stop must not spawn daemon"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
