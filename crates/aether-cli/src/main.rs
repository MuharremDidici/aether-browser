use aether_cli::{
    cli_help_text, parse_cli_args, resolve_sibling_browser_exe, serve_stdio, CliCommand, CliError,
    CliRuntime,
};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode};

#[cfg(windows)]
fn launched_from_standalone_console() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(process_list: *mut u32, process_count: u32) -> u32;
    }
    let mut pids = [0u32; 2];
    // Returns 1 iff this process is the sole process attached to a newly created console
    // (e.g. double-clicked in Windows Explorer), vs >= 2 when run inside PowerShell/cmd.
    // SAFETY: `pids` is a valid stack buffer of length 2 matching `process_count`.
    let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
    count == 1
}

#[cfg(not(windows))]
fn launched_from_standalone_console() -> bool {
    false
}

fn launch_sibling_browser_or_pause() -> Result<(), CliError> {
    if let Some(browser_exe) = std::env::current_exe()
        .ok()
        .and_then(|exe| resolve_sibling_browser_exe(&exe))
    {
        let mut cmd = Command::new(&browser_exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            cmd.creation_flags(DETACHED_PROCESS);
        }
        cmd.spawn().map_err(|e| {
            CliError::Io(format!("failed to launch {}: {e}", browser_exe.display()))
        })?;
        return Ok(());
    }

    print!("{}", cli_help_text());
    println!("\nNo sibling aether-browser.exe found next to aether.exe.");
    print!("Press Enter to exit...");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    Ok(())
}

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
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.is_empty() && launched_from_standalone_console() {
        return launch_sibling_browser_or_pause();
    }

    let invocation = parse_cli_args(raw_args)?;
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
