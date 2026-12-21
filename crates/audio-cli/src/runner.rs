use std::fmt::Write as _;
use std::time::{Duration, Instant};

use audio_core::ipc::{IpcRequest, IpcResponse, PresetSummary};
use serde::Serialize;

use crate::autostart::default_autostart;
use crate::cli::{
    parse_args, version_text, CliOutcome, Command, DaemonCommand, PresetCommand, UriCommand,
    EXIT_ERROR, EXIT_OK, EXIT_UNREACHABLE, EXIT_USAGE, HELP_TEXT,
};
use crate::registry::{
    query_uri_handler, register_uri_handler, unregister_uri_handler, DEFAULT_URI_REG_SUBKEY,
};

const DAEMON_STOP_POLL_INTERVAL: Duration = Duration::from_millis(25);
const DAEMON_STOP_WAIT_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliOutput {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            exit_code: EXIT_OK,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }

    pub fn err(exit_code: i32, stderr: impl Into<String>) -> Self {
        Self {
            exit_code,
            stdout: String::new(),
            stderr: stderr.into(),
        }
    }
}

#[derive(Serialize)]
struct PresetListJson<'a> {
    active_preset_id: Option<&'a str>,
    presets: &'a [PresetSummary],
}

#[derive(Serialize)]
struct PresetStatusJson<'a> {
    active_preset_id: Option<&'a str>,
    active_preset_name: Option<&'a str>,
}

#[derive(Serialize)]
struct DaemonStatusJson<'a> {
    running: bool,
    pipe: &'a str,
}

#[derive(Serialize)]
struct UriStatusJson<'a> {
    registered: bool,
    subkey: &'static str,
    command: Option<&'a str>,
}

fn to_pretty_json_line<T: Serialize>(value: &T) -> String {
    let mut json = serde_json::to_string_pretty(value).expect("serialize CLI JSON output");
    json.push('\n');
    json
}

pub fn format_preset_list_human(
    active_preset_id: Option<&str>,
    presets: &[PresetSummary],
) -> String {
    if presets.is_empty() {
        return "No presets configured.\n".to_string();
    }
    let mut out = String::new();
    for preset in presets {
        let marker = if active_preset_id == Some(preset.id.as_str()) {
            '*'
        } else {
            ' '
        };
        let _ = writeln!(out, "{marker} {}  {}", preset.id, preset.name);
    }
    out
}

pub fn format_preset_list_json(
    active_preset_id: Option<&str>,
    presets: &[PresetSummary],
) -> String {
    to_pretty_json_line(&PresetListJson {
        active_preset_id,
        presets,
    })
}

fn find_active_preset_name<'a>(
    active_preset_id: Option<&str>,
    presets: &'a [PresetSummary],
) -> Option<&'a str> {
    active_preset_id.and_then(|id| presets.iter().find(|p| p.id == id).map(|p| p.name.as_str()))
}

pub fn format_preset_status_human(
    active_preset_id: Option<&str>,
    presets: &[PresetSummary],
) -> String {
    let Some(id) = active_preset_id else {
        return "Active preset: none\n".to_string();
    };
    match find_active_preset_name(Some(id), presets) {
        Some(name) => format!("Active preset: {name} ({id})\n"),
        None => format!("Active preset: {id}\n"),
    }
}

pub fn format_preset_status_json(
    active_preset_id: Option<&str>,
    presets: &[PresetSummary],
) -> String {
    let active_preset_name = find_active_preset_name(active_preset_id, presets);
    to_pretty_json_line(&PresetStatusJson {
        active_preset_id,
        active_preset_name,
    })
}

pub fn format_daemon_status_human(running: bool, pipe_name: &str) -> String {
    let state = if running { "running" } else { "stopped" };
    format!("Daemon status: {state} ({pipe_name})\n")
}

pub fn format_daemon_status_json(running: bool, pipe_name: &str) -> String {
    to_pretty_json_line(&DaemonStatusJson {
        running,
        pipe: pipe_name,
    })
}

pub fn format_uri_status_human(command: Option<&str>) -> String {
    match command {
        Some(cmd) => format!("Registered: HKCU\\{DEFAULT_URI_REG_SUBKEY}\nCommand: {cmd}\n"),
        None => format!("Not registered: HKCU\\{DEFAULT_URI_REG_SUBKEY}\n"),
    }
}

pub fn format_uri_status_json(command: Option<&str>) -> String {
    to_pretty_json_line(&UriStatusJson {
        registered: command.is_some(),
        subkey: DEFAULT_URI_REG_SUBKEY,
        command,
    })
}

pub fn request_for_command(cmd: &PresetCommand) -> IpcRequest {
    match cmd {
        PresetCommand::List { .. } | PresetCommand::Status { .. } => IpcRequest::ListPresets,
        PresetCommand::Apply { target } => IpcRequest::ApplyPreset { id: target.clone() },
        PresetCommand::Clear => IpcRequest::ClearActivePreset,
    }
}

pub fn handle_response(cmd: &PresetCommand, resp: IpcResponse) -> CliOutput {
    match (cmd, resp) {
        (_, IpcResponse::Error { message }) => CliOutput::err(EXIT_ERROR, format!("{message}\n")),
        (
            PresetCommand::List { json },
            IpcResponse::Presets {
                active_preset_id,
                presets,
            },
        ) => {
            let text = if *json {
                format_preset_list_json(active_preset_id.as_deref(), &presets)
            } else {
                format_preset_list_human(active_preset_id.as_deref(), &presets)
            };
            CliOutput::ok(text)
        }
        (
            PresetCommand::Status { json },
            IpcResponse::Presets {
                active_preset_id,
                presets,
            },
        ) => {
            let text = if *json {
                format_preset_status_json(active_preset_id.as_deref(), &presets)
            } else {
                format_preset_status_human(active_preset_id.as_deref(), &presets)
            };
            CliOutput::ok(text)
        }
        (PresetCommand::Apply { target }, IpcResponse::Ok) => {
            CliOutput::ok(format!("Applied preset '{target}'\n"))
        }
        (PresetCommand::Clear, IpcResponse::Ok) => CliOutput::ok("Cleared active preset\n"),
        (_, other) => CliOutput::err(
            EXIT_ERROR,
            format!("Unexpected response from daemon: {other:?}\n"),
        ),
    }
}

fn poll_for_stopped<F>(pipe_name: &str, timeout: Duration, poll_interval: Duration, ping: &mut F)
where
    F: FnMut(&str, &IpcRequest) -> std::io::Result<IpcResponse>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if ping(pipe_name, &IpcRequest::Ping).is_err() {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let remaining = deadline.saturating_duration_since(now);
        std::thread::sleep(poll_interval.min(remaining));
    }
}

fn handle_daemon_command<F, A>(
    cmd: &DaemonCommand,
    pipe_name: &str,
    sender: &mut F,
    autostart: A,
) -> CliOutput
where
    F: FnMut(&str, &IpcRequest) -> std::io::Result<IpcResponse>,
    A: FnOnce(&str) -> Result<(), String>,
{
    match cmd {
        DaemonCommand::Status { json } => {
            let running = matches!(sender(pipe_name, &IpcRequest::Ping), Ok(IpcResponse::Pong));
            let text = if *json {
                format_daemon_status_json(running, pipe_name)
            } else {
                format_daemon_status_human(running, pipe_name)
            };
            CliOutput::ok(text)
        }
        DaemonCommand::Start => {
            if matches!(sender(pipe_name, &IpcRequest::Ping), Ok(IpcResponse::Pong)) {
                return CliOutput::ok("WinSoundDeck daemon is already running\n");
            }
            match autostart(pipe_name) {
                Ok(()) => CliOutput::ok("Started WinSoundDeck daemon\n"),
                Err(err) => CliOutput::err(
                    EXIT_UNREACHABLE,
                    format!("Failed to start WinSoundDeck daemon: {err}\n"),
                ),
            }
        }
        DaemonCommand::Stop => match sender(pipe_name, &IpcRequest::Shutdown) {
            Err(_) => CliOutput::ok("WinSoundDeck daemon is already stopped\n"),
            Ok(IpcResponse::Ok) => {
                poll_for_stopped(
                    pipe_name,
                    DAEMON_STOP_WAIT_TIMEOUT,
                    DAEMON_STOP_POLL_INTERVAL,
                    sender,
                );
                CliOutput::ok("Stopped WinSoundDeck daemon\n")
            }
            Ok(IpcResponse::Error { message }) => {
                CliOutput::err(EXIT_ERROR, format!("{message}\n"))
            }
            Ok(other) => CliOutput::err(
                EXIT_ERROR,
                format!("Unexpected response from daemon: {other:?}\n"),
            ),
        },
    }
}

fn handle_uri_command(cmd: &UriCommand) -> CliOutput {
    match cmd {
        UriCommand::Register => {
            let cli_exe = match std::env::current_exe() {
                Ok(path) => path,
                Err(err) => {
                    return CliOutput::err(
                        EXIT_ERROR,
                        format!("Failed to resolve winsounddeck-cli.exe path: {err}\n"),
                    );
                }
            };
            match register_uri_handler(&cli_exe) {
                Ok(command) => CliOutput::ok(format!(
                    "Registered URI handler at HKCU\\{DEFAULT_URI_REG_SUBKEY}\nCommand: {command}\n"
                )),
                Err(err) => CliOutput::err(EXIT_ERROR, format!("{err}\n")),
            }
        }
        UriCommand::Unregister => match unregister_uri_handler() {
            Ok(()) => CliOutput::ok(format!(
                "Unregistered URI handler at HKCU\\{DEFAULT_URI_REG_SUBKEY}\n"
            )),
            Err(err) => CliOutput::err(EXIT_ERROR, format!("{err}\n")),
        },
        UriCommand::Status { json } => match query_uri_handler() {
            Ok(command) => {
                let text = if *json {
                    format_uri_status_json(command.as_deref())
                } else {
                    format_uri_status_human(command.as_deref())
                };
                CliOutput::ok(text)
            }
            Err(err) => CliOutput::err(EXIT_ERROR, format!("{err}\n")),
        },
    }
}

pub fn run_with_backend<I, S, F, A>(args: I, mut sender: F, autostart: A) -> CliOutput
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    F: FnMut(&str, &IpcRequest) -> std::io::Result<IpcResponse>,
    A: FnOnce(&str) -> Result<(), String>,
{
    let config = match parse_args(args) {
        Ok(CliOutcome::Help) => return CliOutput::ok(HELP_TEXT),
        Ok(CliOutcome::Version) => return CliOutput::ok(version_text()),
        Ok(CliOutcome::Run(cfg)) => cfg,
        Err(message) => {
            return CliOutput::err(
                EXIT_USAGE,
                format!("Error: {message}\nRun 'winsounddeck-cli --help' for usage.\n"),
            );
        }
    };

    let preset_cmd = match config.command {
        Command::Preset(preset_cmd) => preset_cmd,
        Command::Daemon(ref daemon_cmd) => {
            return handle_daemon_command(daemon_cmd, &config.pipe_name, &mut sender, autostart);
        }
        Command::Uri(ref uri_cmd) => return handle_uri_command(uri_cmd),
    };

    let req = request_for_command(&preset_cmd);
    match sender(&config.pipe_name, &req) {
        Ok(resp) => handle_response(&preset_cmd, resp),
        Err(initial_err) => {
            if config.no_autostart {
                return CliOutput::err(
                    EXIT_UNREACHABLE,
                    format!(
                        "WinSoundDeck daemon is unreachable at '{}': {initial_err}\nRun 'winsounddeck-cli daemon start' and try again.\n",
                        config.pipe_name
                    ),
                );
            }
            if let Err(start_err) = autostart(&config.pipe_name) {
                return CliOutput::err(
                    EXIT_UNREACHABLE,
                    format!(
                        "WinSoundDeck daemon is unreachable at '{}': {initial_err}\n{start_err}\n",
                        config.pipe_name
                    ),
                );
            }
            match sender(&config.pipe_name, &req) {
                Ok(resp) => handle_response(&preset_cmd, resp),
                Err(retry_err) => CliOutput::err(
                    EXIT_UNREACHABLE,
                    format!(
                        "WinSoundDeck daemon remained unreachable at '{}' after auto-start: {retry_err}\n",
                        config.pipe_name
                    ),
                ),
            }
        }
    }
}

pub fn run_cli<I, S>(args: I) -> CliOutput
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    run_with_backend(args, audio_core::ipc::send_ipc_request, default_autostart)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{PresetCommand, EXIT_OK, EXIT_UNREACHABLE, EXIT_USAGE, HELP_TEXT};

    fn sample_presets() -> Vec<PresetSummary> {
        vec![
            PresetSummary {
                id: "speakers".to_string(),
                name: "Speakers".to_string(),
            },
            PresetSummary {
                id: "audio-2".to_string(),
                name: "🎧 Audio".to_string(),
            },
        ]
    }

    #[test]
    fn formats_preset_list_human() {
        let presets = sample_presets();
        let text = format_preset_list_human(Some("audio-2"), &presets);
        assert_eq!(text, "  speakers  Speakers\n* audio-2  🎧 Audio\n");

        let empty = format_preset_list_human(None, &[]);
        assert_eq!(empty, "No presets configured.\n");
    }

    #[test]
    fn formats_preset_list_json() {
        let presets = sample_presets();
        let json_str = format_preset_list_json(Some("speakers"), &presets);
        let val: serde_json::Value = serde_json::from_str(&json_str).expect("valid json");
        assert_eq!(val["active_preset_id"], "speakers");
        assert_eq!(val["presets"].as_array().unwrap().len(), 2);
        assert_eq!(val["presets"][0]["id"], "speakers");
        assert_eq!(val["presets"][0]["name"], "Speakers");
        assert_eq!(val["presets"][1]["id"], "audio-2");
        assert_eq!(val["presets"][1]["name"], "🎧 Audio");
    }

    #[test]
    fn formats_preset_status_human_and_json() {
        let presets = sample_presets();
        assert_eq!(
            format_preset_status_human(Some("audio-2"), &presets),
            "Active preset: 🎧 Audio (audio-2)\n"
        );
        assert_eq!(
            format_preset_status_human(Some("orphan"), &presets),
            "Active preset: orphan\n"
        );
        assert_eq!(
            format_preset_status_human(None, &presets),
            "Active preset: none\n"
        );

        let active_json: serde_json::Value =
            serde_json::from_str(&format_preset_status_json(Some("audio-2"), &presets))
                .expect("valid json");
        assert_eq!(active_json["active_preset_id"], "audio-2");
        assert_eq!(active_json["active_preset_name"], "🎧 Audio");

        let none_json: serde_json::Value =
            serde_json::from_str(&format_preset_status_json(None, &presets)).expect("valid json");
        assert!(none_json["active_preset_id"].is_null());
        assert!(none_json["active_preset_name"].is_null());
    }

    #[test]
    fn maps_ipc_responses_and_errors_to_exit_codes() {
        let apply = PresetCommand::Apply {
            target: "speakers".to_string(),
        };
        let ok = handle_response(&apply, IpcResponse::Ok);
        assert_eq!(ok.exit_code, EXIT_OK);
        assert_eq!(ok.stdout, "Applied preset 'speakers'\n");
        assert!(ok.stderr.is_empty());

        let clear = PresetCommand::Clear;
        let cleared = handle_response(&clear, IpcResponse::Ok);
        assert_eq!(cleared.exit_code, EXIT_OK);
        assert_eq!(cleared.stdout, "Cleared active preset\n");

        let err = handle_response(
            &apply,
            IpcResponse::Error {
                message: "Preset 'speakers' not found".to_string(),
            },
        );
        assert_eq!(err.exit_code, EXIT_ERROR);
        assert!(err.stdout.is_empty());
        assert!(err.stderr.contains("Preset 'speakers' not found"));

        let unexpected = handle_response(&apply, IpcResponse::Pong);
        assert_eq!(unexpected.exit_code, EXIT_ERROR);
        assert!(unexpected.stderr.contains("Unexpected response"));
    }

    #[test]
    fn formats_uri_status_human_and_json() {
        let cmd = r#""C:\WinSoundDeck\winsounddeck-uri.exe" "%1""#;
        assert!(format_uri_status_human(Some(cmd)).contains(cmd));
        assert!(format_uri_status_human(None).contains("Not registered"));

        let reg_json: serde_json::Value =
            serde_json::from_str(&format_uri_status_json(Some(cmd))).expect("valid json");
        assert_eq!(reg_json["registered"], true);
        assert_eq!(reg_json["subkey"], DEFAULT_URI_REG_SUBKEY);
        assert_eq!(reg_json["command"], cmd);

        let unreg_json: serde_json::Value =
            serde_json::from_str(&format_uri_status_json(None)).expect("valid json");
        assert_eq!(unreg_json["registered"], false);
        assert!(unreg_json["command"].is_null());
    }

    #[test]
    fn run_with_backend_handles_usage_help_version_and_autostart_paths() {
        let help = run_with_backend(
            ["--help"],
            |_, _| panic!("must not call ipc"),
            |_| panic!("must not autostart"),
        );
        assert_eq!(help.exit_code, EXIT_OK);
        assert_eq!(help.stdout, HELP_TEXT);

        let ver = run_with_backend(
            ["--version"],
            |_, _| panic!("must not call ipc"),
            |_| panic!("must not autostart"),
        );
        assert_eq!(ver.exit_code, EXIT_OK);
        assert!(ver.stdout.starts_with("winsounddeck-cli "));

        let bad = run_with_backend(
            ["preset", "nope"],
            |_, _| panic!("must not call ipc"),
            |_| panic!("must not autostart"),
        );
        assert_eq!(bad.exit_code, EXIT_USAGE);
        assert!(bad.stdout.is_empty());
        assert!(bad.stderr.contains("--help"));

        // --no-autostart skips autostart and returns EXIT_UNREACHABLE.
        let unreachable = run_with_backend(
            [
                "--pipe",
                r"\\.\pipe\missing",
                "--no-autostart",
                "preset",
                "status",
            ],
            |pipe, _| {
                assert_eq!(pipe, r"\\.\pipe\missing");
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "pipe missing",
                ))
            },
            |_| panic!("must not autostart when --no-autostart is set"),
        );
        assert_eq!(unreachable.exit_code, EXIT_UNREACHABLE);
        assert!(unreachable.stderr.contains(r"\\.\pipe\missing"));

        // Default autostart retries once after autostart succeeds.
        let mut calls = 0;
        let mut started_pipe = None;
        let retried = run_with_backend(
            [
                "--pipe",
                r"\\.\pipe\auto",
                "--uri",
                "winsounddeck://preset/apply/speakers",
            ],
            |pipe, _| {
                assert_eq!(pipe, r"\\.\pipe\auto");
                calls += 1;
                if calls == 1 {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "not running",
                    ))
                } else {
                    Ok(IpcResponse::Ok)
                }
            },
            |pipe| {
                started_pipe = Some(pipe.to_string());
                Ok(())
            },
        );
        assert_eq!(retried.exit_code, EXIT_OK);
        assert_eq!(retried.stdout, "Applied preset 'speakers'\n");
        assert_eq!(calls, 2);
        assert_eq!(started_pipe.as_deref(), Some(r"\\.\pipe\auto"));

        // Autostart failure returns EXIT_UNREACHABLE with diagnostic message.
        let start_failed = run_with_backend(
            ["--pipe", r"\\.\pipe\fail", "preset", "clear"],
            |_, _| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "not running",
                ))
            },
            |_| Err("Could not find winsounddeck-daemon.exe".to_string()),
        );
        assert_eq!(start_failed.exit_code, EXIT_UNREACHABLE);
        assert!(start_failed
            .stderr
            .contains("Could not find winsounddeck-daemon.exe"));

        // Still unreachable after autostart returns EXIT_UNREACHABLE.
        let still_down = run_with_backend(
            ["--pipe", r"\\.\pipe\still-down", "preset", "clear"],
            |_, _| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "still down",
                ))
            },
            |_| Ok(()),
        );
        assert_eq!(still_down.exit_code, EXIT_UNREACHABLE);
        assert!(still_down.stderr.contains("after auto-start"));
    }

    #[test]
    fn formats_daemon_status_human_and_json() {
        let pipe = r"\\.\pipe\wsd-test";
        assert_eq!(
            format_daemon_status_human(true, pipe),
            format!("Daemon status: running ({pipe})\n")
        );
        assert_eq!(
            format_daemon_status_human(false, pipe),
            format!("Daemon status: stopped ({pipe})\n")
        );

        let running: serde_json::Value =
            serde_json::from_str(&format_daemon_status_json(true, pipe)).expect("valid json");
        assert_eq!(running["running"], true);
        assert_eq!(running["pipe"], pipe);

        let stopped: serde_json::Value =
            serde_json::from_str(&format_daemon_status_json(false, pipe)).expect("valid json");
        assert_eq!(stopped["running"], false);
        assert_eq!(stopped["pipe"], pipe);
    }

    #[test]
    fn run_with_backend_handles_daemon_lifecycle_idempotently() {
        let pipe = r"\\.\pipe\wsd-lifecycle";

        // daemon status never auto-starts and exits 0 whether running or stopped.
        let status_stopped = run_with_backend(
            ["--pipe", pipe, "daemon", "status", "--json"],
            |_, req| {
                assert!(matches!(req, IpcRequest::Ping));
                Err(std::io::Error::new(std::io::ErrorKind::NotFound, "missing"))
            },
            |_| panic!("daemon status must not autostart"),
        );
        assert_eq!(status_stopped.exit_code, EXIT_OK);
        let parsed: serde_json::Value = serde_json::from_str(&status_stopped.stdout).unwrap();
        assert_eq!(parsed["running"], false);
        assert_eq!(parsed["pipe"], pipe);

        let status_running = run_with_backend(
            ["--pipe", pipe, "daemon", "status"],
            |_, req| {
                assert!(matches!(req, IpcRequest::Ping));
                Ok(IpcResponse::Pong)
            },
            |_| panic!("daemon status must not autostart"),
        );
        assert_eq!(status_running.exit_code, EXIT_OK);
        assert_eq!(
            status_running.stdout,
            format!("Daemon status: running ({pipe})\n")
        );

        // daemon start when already running is idempotent and does not spawn.
        let start_already = run_with_backend(
            ["--pipe", pipe, "daemon", "start"],
            |_, _| Ok(IpcResponse::Pong),
            |_| panic!("must not spawn when already running"),
        );
        assert_eq!(start_already.exit_code, EXIT_OK);
        assert_eq!(
            start_already.stdout,
            "WinSoundDeck daemon is already running\n"
        );

        // daemon start when stopped spawns daemon and returns 0.
        let mut started_pipe = None;
        let start_ok = run_with_backend(
            ["--pipe", pipe, "daemon", "start"],
            |_, _| Err(std::io::Error::new(std::io::ErrorKind::NotFound, "missing")),
            |p| {
                started_pipe = Some(p.to_string());
                Ok(())
            },
        );
        assert_eq!(start_ok.exit_code, EXIT_OK);
        assert_eq!(start_ok.stdout, "Started WinSoundDeck daemon\n");
        assert_eq!(started_pipe.as_deref(), Some(pipe));

        // daemon start failure returns EXIT_UNREACHABLE.
        let start_err = run_with_backend(
            ["--pipe", pipe, "daemon", "start"],
            |_, _| Err(std::io::Error::new(std::io::ErrorKind::NotFound, "missing")),
            |_| Err("binary missing".to_string()),
        );
        assert_eq!(start_err.exit_code, EXIT_UNREACHABLE);
        assert!(start_err
            .stderr
            .contains("Failed to start WinSoundDeck daemon"));
        assert!(start_err.stderr.contains("binary missing"));

        // daemon stop when already stopped is idempotent and never auto-starts.
        let stop_already = run_with_backend(
            ["--pipe", pipe, "daemon", "stop"],
            |_, req| {
                assert!(matches!(req, IpcRequest::Shutdown));
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "already stopped",
                ))
            },
            |_| panic!("daemon stop must not autostart"),
        );
        assert_eq!(stop_already.exit_code, EXIT_OK);
        assert_eq!(
            stop_already.stdout,
            "WinSoundDeck daemon is already stopped\n"
        );

        // daemon stop sends Shutdown and waits until Ping fails.
        let mut ping_checks = 0;
        let stop_ok = run_with_backend(
            ["--pipe", pipe, "daemon", "stop"],
            |_, req| match req {
                IpcRequest::Shutdown => Ok(IpcResponse::Ok),
                IpcRequest::Ping => {
                    ping_checks += 1;
                    if ping_checks < 2 {
                        Ok(IpcResponse::Pong)
                    } else {
                        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "stopped"))
                    }
                }
                other => panic!("unexpected request: {other:?}"),
            },
            |_| panic!("daemon stop must not autostart"),
        );
        assert_eq!(stop_ok.exit_code, EXIT_OK);
        assert_eq!(stop_ok.stdout, "Stopped WinSoundDeck daemon\n");
        assert_eq!(ping_checks, 2);

        // daemon stop surfaces daemon error response as EXIT_ERROR.
        let stop_err = run_with_backend(
            ["--pipe", pipe, "daemon", "stop"],
            |_, _| {
                Ok(IpcResponse::Error {
                    message: "shutdown denied".to_string(),
                })
            },
            |_| panic!("daemon stop must not autostart"),
        );
        assert_eq!(stop_err.exit_code, EXIT_ERROR);
        assert!(stop_err.stderr.contains("shutdown denied"));
    }
}
