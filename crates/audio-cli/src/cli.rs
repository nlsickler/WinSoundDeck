use audio_core::ipc::DEFAULT_PIPE_NAME;

pub const EXIT_OK: i32 = 0;
pub const EXIT_ERROR: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_UNREACHABLE: i32 = 3;

pub const HELP_TEXT: &str = "\
winsounddeck-cli - Control WinSoundDeck presets and daemon from the command line

USAGE:
    winsounddeck-cli [OPTIONS] <COMMAND>
    winsounddeck-cli [OPTIONS] --uri <winsounddeck://...>

COMMANDS:
    preset list [--json]            List configured presets and active state
    preset apply <id-or-name>       Apply a preset by ID or case-insensitive name
    preset clear                    Deactivate the currently active preset
    preset status [--json]          Show the currently active preset
    daemon start                    Start WinSoundDeck daemon if not already running
    daemon stop                     Stop WinSoundDeck daemon if running
    daemon status [--json]          Show WinSoundDeck daemon running status
    uri register                    Register HKCU\\Software\\Classes\\winsounddeck handler
    uri unregister                  Remove HKCU\\Software\\Classes\\winsounddeck handler
    uri status [--json]             Show URI handler registration status

OPTIONS:
    --uri <winsounddeck://...>      Execute a winsounddeck:// preset URI
    --no-autostart                  Do not auto-start WinSoundDeck daemon when unreachable
    --pipe <pipe_name>              Override the daemon named pipe path
    -h, --help                      Print help information
    -V, --version                   Print version information
";

pub fn version_text() -> String {
    format!("winsounddeck-cli {}\n", env!("CARGO_PKG_VERSION"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetCommand {
    List { json: bool },
    Apply { target: String },
    Clear,
    Status { json: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonCommand {
    Start,
    Stop,
    Status { json: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UriCommand {
    Register,
    Unregister,
    Status { json: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Preset(PresetCommand),
    Daemon(DaemonCommand),
    Uri(UriCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliConfig {
    pub command: Command,
    pub pipe_name: String,
    pub no_autostart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliOutcome {
    Run(CliConfig),
    Help,
    Version,
}

fn validate_pipe_name(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("Option '--pipe' requires a non-empty pipe name".to_string());
    }
    Ok(trimmed.to_string())
}

fn parse_preset_command(positionals: &[String], json: bool) -> Result<PresetCommand, String> {
    let Some(subcommand) = positionals.first().map(String::as_str) else {
        return Err(
            "Missing subcommand for 'preset' (expected: list, apply, clear, or status)".to_string(),
        );
    };
    let rest = &positionals[1..];
    match subcommand {
        "list" => {
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'preset list'"));
            }
            Ok(PresetCommand::List { json })
        }
        "status" => {
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'preset status'"));
            }
            Ok(PresetCommand::Status { json })
        }
        "clear" => {
            if json {
                return Err("Option '--json' is not supported for 'preset clear'".to_string());
            }
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'preset clear'"));
            }
            Ok(PresetCommand::Clear)
        }
        "apply" => {
            if json {
                return Err("Option '--json' is not supported for 'preset apply'".to_string());
            }
            let Some(target) = rest.first() else {
                return Err("Missing preset ID or name for 'preset apply'".to_string());
            };
            if target.trim().is_empty() {
                return Err("Preset ID or name cannot be empty".to_string());
            }
            if let Some(extra) = rest.get(1) {
                return Err(format!("Unexpected argument '{extra}' for 'preset apply'"));
            }
            Ok(PresetCommand::Apply {
                target: target.clone(),
            })
        }
        other => Err(format!(
            "Unknown 'preset' subcommand '{other}' (expected: list, apply, clear, or status)"
        )),
    }
}

fn parse_daemon_command(positionals: &[String], json: bool) -> Result<DaemonCommand, String> {
    let Some(subcommand) = positionals.first().map(String::as_str) else {
        return Err(
            "Missing subcommand for 'daemon' (expected: start, stop, or status)".to_string(),
        );
    };
    let rest = &positionals[1..];
    match subcommand {
        "start" => {
            if json {
                return Err("Option '--json' is not supported for 'daemon start'".to_string());
            }
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'daemon start'"));
            }
            Ok(DaemonCommand::Start)
        }
        "stop" => {
            if json {
                return Err("Option '--json' is not supported for 'daemon stop'".to_string());
            }
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'daemon stop'"));
            }
            Ok(DaemonCommand::Stop)
        }
        "status" => {
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'daemon status'"));
            }
            Ok(DaemonCommand::Status { json })
        }
        other => Err(format!(
            "Unknown 'daemon' subcommand '{other}' (expected: start, stop, or status)"
        )),
    }
}

fn parse_uri_command(positionals: &[String], json: bool) -> Result<UriCommand, String> {
    let Some(subcommand) = positionals.first().map(String::as_str) else {
        return Err(
            "Missing subcommand for 'uri' (expected: register, unregister, or status)".to_string(),
        );
    };
    let rest = &positionals[1..];
    match subcommand {
        "register" => {
            if json {
                return Err("Option '--json' is not supported for 'uri register'".to_string());
            }
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'uri register'"));
            }
            Ok(UriCommand::Register)
        }
        "unregister" => {
            if json {
                return Err("Option '--json' is not supported for 'uri unregister'".to_string());
            }
            if let Some(extra) = rest.first() {
                return Err(format!(
                    "Unexpected argument '{extra}' for 'uri unregister'"
                ));
            }
            Ok(UriCommand::Unregister)
        }
        "status" => {
            if let Some(extra) = rest.first() {
                return Err(format!("Unexpected argument '{extra}' for 'uri status'"));
            }
            Ok(UriCommand::Status { json })
        }
        other => Err(format!(
            "Unknown 'uri' subcommand '{other}' (expected: register, unregister, or status)"
        )),
    }
}

pub fn parse_args<I, S>(args: I) -> Result<CliOutcome, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut iter = args.into_iter().map(Into::into);
    let mut pipe_name = DEFAULT_PIPE_NAME.to_string();
    let mut no_autostart = false;
    let mut json = false;
    let mut uri_arg: Option<String> = None;
    let mut positionals: Vec<String> = Vec::new();
    let mut end_of_options = false;

    while let Some(arg) = iter.next() {
        if end_of_options {
            positionals.push(arg);
            continue;
        }
        match arg.as_str() {
            "--" => {
                end_of_options = true;
            }
            "-h" | "--help" => return Ok(CliOutcome::Help),
            "-V" | "--version" => return Ok(CliOutcome::Version),
            "--no-autostart" => {
                no_autostart = true;
            }
            "--json" => {
                json = true;
            }
            "--uri" => {
                if uri_arg.is_some() {
                    return Err("Option '--uri' can only be specified once".to_string());
                }
                let value = iter
                    .next()
                    .ok_or_else(|| "Option '--uri' requires a value".to_string())?;
                uri_arg = Some(value);
            }
            s if s.starts_with("--uri=") => {
                if uri_arg.is_some() {
                    return Err("Option '--uri' can only be specified once".to_string());
                }
                uri_arg = Some(s["--uri=".len()..].to_string());
            }
            "--pipe" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "Option '--pipe' requires a value".to_string())?;
                pipe_name = validate_pipe_name(&value)?;
            }
            s if s.starts_with("--pipe=") => {
                let value = &s["--pipe=".len()..];
                pipe_name = validate_pipe_name(value)?;
            }
            s if s.starts_with('-') && s.len() > 1 => {
                return Err(format!("Unknown option '{s}'"));
            }
            _ => {
                positionals.push(arg);
            }
        }
    }

    if let Some(raw_uri) = uri_arg {
        if !positionals.is_empty() {
            return Err("Option '--uri' cannot be combined with positional commands".to_string());
        }
        if json {
            return Err("Option '--json' is not supported with '--uri'".to_string());
        }
        let preset_cmd = crate::uri::parse_uri(&raw_uri)?;
        return Ok(CliOutcome::Run(CliConfig {
            command: Command::Preset(preset_cmd),
            pipe_name,
            no_autostart,
        }));
    }

    let Some(group) = positionals.first().map(String::as_str) else {
        return Err("Missing command (expected: preset, daemon, or uri)".to_string());
    };

    let command = match group {
        "preset" => Command::Preset(parse_preset_command(&positionals[1..], json)?),
        "daemon" => Command::Daemon(parse_daemon_command(&positionals[1..], json)?),
        "uri" => Command::Uri(parse_uri_command(&positionals[1..], json)?),
        other => {
            return Err(format!(
                "Unknown command '{other}' (expected: preset, daemon, or uri)"
            ));
        }
    };

    Ok(CliOutcome::Run(CliConfig {
        command,
        pipe_name,
        no_autostart,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<CliOutcome, String> {
        parse_args(args.iter().copied())
    }

    #[test]
    fn parses_preset_list_human_and_json() {
        assert_eq!(
            parse(&["preset", "list"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::List { json: false }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["preset", "list", "--json"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::List { json: true }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn parses_preset_apply_including_unicode_and_spaces() {
        assert_eq!(
            parse(&["preset", "apply", "speakers"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Apply {
                    target: "speakers".to_string(),
                }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["preset", "apply", "🎧 Audio"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Apply {
                    target: "🎧 Audio".to_string(),
                }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn parses_preset_clear_and_status() {
        assert_eq!(
            parse(&["preset", "clear"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Clear),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["preset", "status"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Status { json: false }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["preset", "status", "--json"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Status { json: true }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn accepts_global_flags_before_and_after_subcommands() {
        let custom = r"\\.\pipe\custom";
        assert_eq!(
            parse(&[
                "--no-autostart",
                "--pipe",
                custom,
                "preset",
                "list",
                "--json"
            ]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::List { json: true }),
                pipe_name: custom.to_string(),
                no_autostart: true,
            }))
        );
        assert_eq!(
            parse(&["preset", "status", "--pipe", custom, "--no-autostart"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Status { json: false }),
                pipe_name: custom.to_string(),
                no_autostart: true,
            }))
        );
        assert_eq!(
            parse(&["preset", "clear", &format!("--pipe={custom}")]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Clear),
                pipe_name: custom.to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn parses_help_and_version() {
        assert_eq!(parse(&["-h"]), Ok(CliOutcome::Help));
        assert_eq!(parse(&["--help"]), Ok(CliOutcome::Help));
        assert_eq!(parse(&["preset", "--help"]), Ok(CliOutcome::Help));
        assert_eq!(parse(&["-V"]), Ok(CliOutcome::Version));
        assert_eq!(parse(&["--version"]), Ok(CliOutcome::Version));
        assert!(version_text().starts_with("winsounddeck-cli "));
    }

    #[test]
    fn supports_double_dash_for_apply_target_starting_with_dash() {
        assert_eq!(
            parse(&["preset", "apply", "--", "-weird"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Apply {
                    target: "-weird".to_string(),
                }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn parses_uri_flag_and_uri_management_subcommands() {
        assert_eq!(
            parse(&["--uri", "winsounddeck://preset/apply/%F0%9F%8E%A7%20Desk"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Apply {
                    target: "🎧 Desk".to_string(),
                }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["--no-autostart", "--uri=winsounddeck://preset/clear"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Preset(PresetCommand::Clear),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: true,
            }))
        );
        assert_eq!(
            parse(&["uri", "register"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Uri(UriCommand::Register),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["uri", "unregister"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Uri(UriCommand::Unregister),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["uri", "status"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Uri(UriCommand::Status { json: false }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["uri", "status", "--json"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Uri(UriCommand::Status { json: true }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn parses_daemon_subcommands() {
        assert_eq!(
            parse(&["daemon", "start"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Daemon(DaemonCommand::Start),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["daemon", "stop"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Daemon(DaemonCommand::Stop),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["daemon", "status"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Daemon(DaemonCommand::Status { json: false }),
                pipe_name: DEFAULT_PIPE_NAME.to_string(),
                no_autostart: false,
            }))
        );
        assert_eq!(
            parse(&["daemon", "status", "--json", "--pipe", r"\\.\pipe\custom"]),
            Ok(CliOutcome::Run(CliConfig {
                command: Command::Daemon(DaemonCommand::Status { json: true }),
                pipe_name: r"\\.\pipe\custom".to_string(),
                no_autostart: false,
            }))
        );
    }

    #[test]
    fn rejects_invalid_arguments() {
        let invalid_cases: &[&[&str]] = &[
            &[],
            &["preset"],
            &["daemon"],
            &["daemon", "bogus"],
            &["daemon", "start", "--json"],
            &["daemon", "start", "extra"],
            &["daemon", "stop", "--json"],
            &["daemon", "stop", "extra"],
            &["daemon", "status", "extra"],
            &["uri"],
            &["uri", "bogus"],
            &["uri", "register", "--json"],
            &["uri", "register", "extra"],
            &["uri", "unregister", "--json"],
            &["uri", "unregister", "extra"],
            &["uri", "status", "extra"],
            &["--uri"],
            &["--uri="],
            &["--uri", "http://bad"],
            &["--uri", "winsounddeck://preset/clear", "preset", "list"],
            &["--uri", "winsounddeck://preset/clear", "--json"],
            &[
                "--uri",
                "winsounddeck://preset/clear",
                "--uri",
                "winsounddeck://preset/clear",
            ],
            &["unknown"],
            &["preset", "bogus"],
            &["preset", "apply"],
            &["preset", "apply", "   "],
            &["preset", "apply", "a", "b"],
            &["preset", "apply", "a", "--json"],
            &["preset", "clear", "--json"],
            &["preset", "clear", "extra"],
            &["preset", "list", "extra"],
            &["preset", "status", "extra"],
            &["--pipe"],
            &["--pipe", "   ", "preset", "list"],
            &["--pipe="],
            &["--unknown", "preset", "list"],
            &["--json"],
        ];
        for case in invalid_cases {
            assert!(
                parse(case).is_err(),
                "expected error for args {case:?}, got Ok"
            );
        }
    }
}
