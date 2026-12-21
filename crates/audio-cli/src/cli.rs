use audio_core::ipc::DEFAULT_PIPE_NAME;

pub const EXIT_OK: i32 = 0;
pub const EXIT_ERROR: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_UNREACHABLE: i32 = 3;

pub const HELP_TEXT: &str = "\
winsounddeck-cli - Control WinSoundDeck presets from the command line

USAGE:
    winsounddeck-cli [OPTIONS] <COMMAND>

COMMANDS:
    preset list [--json]            List configured presets and active state
    preset apply <id-or-name>       Apply a preset by ID or case-insensitive name
    preset clear                    Deactivate the currently active preset
    preset status [--json]          Show the currently active preset

OPTIONS:
    --no-autostart                  Do not auto-start WinSoundDeck when unreachable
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
pub enum Command {
    Preset(PresetCommand),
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

pub fn parse_args<I, S>(args: I) -> Result<CliOutcome, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut iter = args.into_iter().map(Into::into);
    let mut pipe_name = DEFAULT_PIPE_NAME.to_string();
    let mut no_autostart = false;
    let mut json = false;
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

    let Some(group) = positionals.first().map(String::as_str) else {
        return Err("Missing command (expected: preset)".to_string());
    };

    let command = match group {
        "preset" => Command::Preset(parse_preset_command(&positionals[1..], json)?),
        other => {
            return Err(format!("Unknown command '{other}' (expected: preset)"));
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
    fn rejects_invalid_arguments() {
        let invalid_cases: &[&[&str]] = &[
            &[],
            &["preset"],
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
