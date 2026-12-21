use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = audio_cli::run_cli(args);
    if !output.stdout.is_empty() {
        let _ = std::io::stdout().write_all(output.stdout.as_bytes());
    }
    if !output.stderr.is_empty() {
        let _ = std::io::stderr().write_all(output.stderr.as_bytes());
    }
    std::process::exit(output.exit_code);
}
