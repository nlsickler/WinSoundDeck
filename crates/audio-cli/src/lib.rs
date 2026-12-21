pub mod autostart;
pub mod cli;
pub mod registry;
pub mod runner;
pub mod uri;

pub use cli::{
    parse_args, version_text, CliConfig, CliOutcome, Command, DaemonCommand, PresetCommand,
    UriCommand, EXIT_ERROR, EXIT_OK, EXIT_UNREACHABLE, EXIT_USAGE, HELP_TEXT,
};
pub use runner::{
    format_daemon_status_human, format_daemon_status_json, format_preset_list_human,
    format_preset_list_json, format_preset_status_human, format_preset_status_json,
    format_uri_status_human, format_uri_status_json, handle_response, request_for_command, run_cli,
    run_with_backend, CliOutput,
};
