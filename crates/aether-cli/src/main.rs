use aether_cli::{cli_help_text, parse_cli_args, serve_stdio, CliCommand, CliError, CliRuntime};
use std::io;
use std::path::Path;
use std::process::ExitCode;

fn load_runtime(state_path: Option<&str>) -> Result<CliRuntime, CliError> {
    if let Some(path) = state_path {
        return CliRuntime::load_from_path(Path::new(path));
    }
    if let Ok(env_path) = std::env::var("AETHER_STATE_FILE") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            return CliRuntime::load_from_path(Path::new(trimmed));
        }
    }
    Ok(CliRuntime::default())
}

fn run() -> Result<(), CliError> {
    let invocation = parse_cli_args(std::env::args().skip(1))?;
    match invocation.command {
        CliCommand::Help => {
            print!("{}", cli_help_text());
            Ok(())
        }
        CliCommand::Version => {
            println!("aether {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        CliCommand::McpServe => {
            let mut runtime = load_runtime(invocation.state_path.as_deref())?;
            let stdin = io::stdin();
            let stdout = io::stdout();
            serve_stdio(&mut runtime, stdin.lock(), stdout.lock())
        }
        other => {
            let mut runtime = load_runtime(invocation.state_path.as_deref())?;
            let output = runtime.execute_cli(other)?;
            let pretty =
                serde_json::to_string_pretty(&output).map_err(|e| CliError::Io(e.to_string()))?;
            println!("{pretty}");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
