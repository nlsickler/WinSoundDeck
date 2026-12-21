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
