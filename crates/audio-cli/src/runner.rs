use std::fmt::Write as _;

use audio_core::ipc::{IpcRequest, IpcResponse, PresetSummary};
use serde::Serialize;

use crate::cli::{
    parse_args, version_text, CliOutcome, Command, PresetCommand, EXIT_ERROR, EXIT_OK,
    EXIT_UNREACHABLE, EXIT_USAGE, HELP_TEXT,
};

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

pub fn request_for_command(cmd: &Command) -> IpcRequest {
    match cmd {
        Command::Preset(PresetCommand::List { .. })
        | Command::Preset(PresetCommand::Status { .. }) => IpcRequest::ListPresets,
        Command::Preset(PresetCommand::Apply { target }) => {
            IpcRequest::ApplyPreset { id: target.clone() }
        }
        Command::Preset(PresetCommand::Clear) => IpcRequest::ClearActivePreset,
    }
}

pub fn handle_response(cmd: &Command, resp: IpcResponse) -> CliOutput {
    match (cmd, resp) {
        (_, IpcResponse::Error { message }) => CliOutput::err(EXIT_ERROR, format!("{message}\n")),
        (
            Command::Preset(PresetCommand::List { json }),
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
            Command::Preset(PresetCommand::Status { json }),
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
        (Command::Preset(PresetCommand::Apply { target }), IpcResponse::Ok) => {
            CliOutput::ok(format!("Applied preset '{target}'\n"))
        }
        (Command::Preset(PresetCommand::Clear), IpcResponse::Ok) => {
            CliOutput::ok("Cleared active preset\n")
        }
        (_, other) => CliOutput::err(
            EXIT_ERROR,
            format!("Unexpected response from daemon: {other:?}\n"),
        ),
    }
}

pub fn run_with_sender<I, S, F>(args: I, sender: F) -> CliOutput
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    F: FnOnce(&str, &IpcRequest) -> std::io::Result<IpcResponse>,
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

    let req = request_for_command(&config.command);
    match sender(&config.pipe_name, &req) {
        Ok(resp) => handle_response(&config.command, resp),
        Err(err) => CliOutput::err(
            EXIT_UNREACHABLE,
            format!(
                "WinSoundDeck daemon is unreachable at '{}': {err}\nStart WinSoundDeck.exe and try again.\n",
                config.pipe_name
            ),
        ),
    }
}

pub fn run_cli<I, S>(args: I) -> CliOutput
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    run_with_sender(args, audio_core::ipc::send_ipc_request)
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
        let apply = Command::Preset(PresetCommand::Apply {
            target: "speakers".to_string(),
        });
        let ok = handle_response(&apply, IpcResponse::Ok);
        assert_eq!(ok.exit_code, EXIT_OK);
        assert_eq!(ok.stdout, "Applied preset 'speakers'\n");
        assert!(ok.stderr.is_empty());

        let clear = Command::Preset(PresetCommand::Clear);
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
    fn run_with_sender_handles_usage_help_version_and_unreachable() {
        let help = run_with_sender(["--help"], |_, _| panic!("must not call ipc"));
        assert_eq!(help.exit_code, EXIT_OK);
        assert_eq!(help.stdout, HELP_TEXT);

        let ver = run_with_sender(["--version"], |_, _| panic!("must not call ipc"));
        assert_eq!(ver.exit_code, EXIT_OK);
        assert!(ver.stdout.starts_with("winsounddeck-cli "));

        let bad = run_with_sender(["preset", "nope"], |_, _| panic!("must not call ipc"));
        assert_eq!(bad.exit_code, EXIT_USAGE);
        assert!(bad.stdout.is_empty());
        assert!(bad.stderr.contains("--help"));

        let unreachable = run_with_sender(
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
        );
        assert_eq!(unreachable.exit_code, EXIT_UNREACHABLE);
        assert!(unreachable.stdout.is_empty());
        assert!(unreachable.stderr.contains(r"\\.\pipe\missing"));
    }
}
