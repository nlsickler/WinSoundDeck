#![windows_subsystem = "windows"]

use std::os::windows::process::CommandExt;
use std::process::Command;

use audio_cli::autostart::CREATE_NO_WINDOW;

pub fn extract_uri_arg(args: &[String]) -> Result<&str, String> {
    match args {
        [single] => {
            if let Some(val) = single.strip_prefix("--uri=") {
                if val.trim().is_empty() {
                    return Err("Option '--uri' requires a non-empty URI".to_string());
                }
                Ok(val)
            } else if single.starts_with('-') {
                Err(format!("Unexpected option '{single}'"))
            } else if single.trim().is_empty() {
                Err("URI argument cannot be empty".to_string())
            } else {
                Ok(single)
            }
        }
        [flag, value] if flag == "--uri" => {
            if value.trim().is_empty() {
                return Err("Option '--uri' requires a non-empty URI".to_string());
            }
            Ok(value)
        }
        _ => Err("Expected a single URI argument (or --uri <uri>)".to_string()),
    }
}

pub fn format_cli_failure_log(uri: &str, code: i32, stderr: &[u8]) -> String {
    let detail = String::from_utf8_lossy(stderr).trim().to_string();
    if detail.is_empty() {
        format!("winsounddeck-cli exited with code {code} for URI '{uri}'")
    } else {
        format!("winsounddeck-cli exited with code {code} for URI '{uri}': {detail}")
    }
}

fn main() {
    audio_core::logging::init_logging("winsounddeck-uri");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let uri = match extract_uri_arg(&args) {
        Ok(uri) => uri,
        Err(err) => {
            audio_core::log_error!("Invalid arguments: {err}");
            std::process::exit(audio_cli::EXIT_USAGE);
        }
    };

    let cli_exe = match std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("winsounddeck-cli.exe")))
    {
        Some(path) => path,
        None => {
            audio_core::log_error!("Failed to locate sibling winsounddeck-cli.exe");
            std::process::exit(audio_cli::EXIT_ERROR);
        }
    };

    let output = match Command::new(&cli_exe)
        .args(["--uri", uri])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(output) => output,
        Err(err) => {
            audio_core::log_error!(
                "Failed to spawn '{}' --uri '{uri}': {err}",
                cli_exe.display()
            );
            std::process::exit(audio_cli::EXIT_ERROR);
        }
    };

    let code = output.status.code().unwrap_or(audio_cli::EXIT_ERROR);
    if code != 0 {
        audio_core::log_error!("{}", format_cli_failure_log(uri, code, &output.stderr));
    }
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::{extract_uri_arg, format_cli_failure_log};

    #[test]
    fn formats_cli_failure_log_with_and_without_stderr() {
        assert_eq!(
            format_cli_failure_log("winsounddeck://preset/apply/missing", 1, b""),
            "winsounddeck-cli exited with code 1 for URI 'winsounddeck://preset/apply/missing'"
        );
        assert_eq!(
            format_cli_failure_log("winsounddeck://preset/apply/missing", 1, b"   \r\n\t "),
            "winsounddeck-cli exited with code 1 for URI 'winsounddeck://preset/apply/missing'"
        );
        assert_eq!(
            format_cli_failure_log(
                "winsounddeck://preset/apply/missing",
                1,
                b"Error: Preset 'missing' not found\r\n"
            ),
            "winsounddeck-cli exited with code 1 for URI 'winsounddeck://preset/apply/missing': Error: Preset 'missing' not found"
        );
    }

    #[test]
    fn extracts_raw_and_flagged_uri_args() {
        let raw = vec!["winsounddeck://preset/apply/speakers".to_string()];
        assert_eq!(
            extract_uri_arg(&raw),
            Ok("winsounddeck://preset/apply/speakers")
        );

        let flagged = vec![
            "--uri".to_string(),
            "winsounddeck://preset/clear".to_string(),
        ];
        assert_eq!(extract_uri_arg(&flagged), Ok("winsounddeck://preset/clear"));

        let eq = vec!["--uri=winsounddeck://preset/clear".to_string()];
        assert_eq!(extract_uri_arg(&eq), Ok("winsounddeck://preset/clear"));

        assert!(extract_uri_arg(&[]).is_err());
        assert!(extract_uri_arg(&["--uri".to_string()]).is_err());
        assert!(extract_uri_arg(&["--uri=".to_string()]).is_err());
        assert!(extract_uri_arg(&["--bad".to_string()]).is_err());
        assert!(extract_uri_arg(&["a".to_string(), "b".to_string()]).is_err());
    }
}
