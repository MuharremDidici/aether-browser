use aether_cli::{
    cli_help_text, parse_cli_args, resolve_bridge_config_path, resolve_sibling_browser_exe,
    serve_stdio_with_bridge, BridgeClient, CliCommand, CliError, CliRuntime,
};
use serde_json::json;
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

fn has_offline_state(state_path: Option<&str>) -> bool {
    if state_path.is_some_and(|s| !s.trim().is_empty()) {
        return true;
    }
    std::env::var("AETHER_STATE_FILE")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

fn load_bridge_if_selected(
    explicit_bridge: Option<&str>,
    state_path: Option<&str>,
) -> Result<Option<BridgeClient>, CliError> {
    let explicit_set = explicit_bridge.is_some_and(|s| !s.trim().is_empty())
        || std::env::var("AETHER_MCP_BRIDGE")
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
    let Some(path) = resolve_bridge_config_path(explicit_bridge, has_offline_state(state_path))
    else {
        return Ok(None);
    };
    match BridgeClient::load_from_path(&path) {
        Ok(client) => Ok(Some(client)),
        Err(err) if explicit_set => Err(err),
        Err(_) => Ok(None),
    }
}

fn forward_cli_to_bridge(
    client: &BridgeClient,
    command: CliCommand,
) -> Result<serde_json::Value, CliError> {
    let (method, params) = match command {
        CliCommand::TabsList { workspace_id } => (
            "tabs_list",
            match workspace_id {
                Some(ws) => json!({ "workspace_id": ws }),
                None => json!({}),
            },
        ),
        CliCommand::Open {
            url,
            workspace_id,
            little,
        } => {
            let mut obj = json!({ "url": url, "little": little });
            if let Some(ws) = workspace_id {
                obj["workspace_id"] = json!(ws);
            }
            ("open_url", obj)
        }
        CliCommand::AxTree { tab_id } => ("read_ax_tree", json!({ "tab_id": tab_id })),
        CliCommand::RouteTest {
            url,
            workspace_id,
            opener_tab_id,
        } => {
            let mut obj = json!({ "url": url });
            if let Some(ws) = workspace_id {
                obj["workspace_id"] = json!(ws);
            }
            if let Some(op) = opener_tab_id {
                obj["opener_tab_id"] = json!(op);
            }
            ("space_route_test", obj)
        }
        CliCommand::Screenshot { tab_id } => ("screenshot", json!({ "tab_id": tab_id })),
        CliCommand::Navigate { tab_id, url } => {
            ("navigate", json!({ "tab_id": tab_id, "url": url }))
        }
        CliCommand::Click { tab_id, handle } => {
            ("click", json!({ "tab_id": tab_id, "handle": handle }))
        }
        CliCommand::Type {
            tab_id,
            handle,
            text,
        } => (
            "type",
            json!({ "tab_id": tab_id, "handle": handle, "text": text }),
        ),
        CliCommand::Help | CliCommand::Version | CliCommand::McpServe => {
            return Err(CliError::InvalidArgs(
                "meta/serve commands cannot be forwarded".to_string(),
            ));
        }
    };
    client
        .call(method, params)
        .map_err(|e| CliError::Io(format!("bridge error ({}): {}", e.code, e.message)))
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
            let bridge = load_bridge_if_selected(
                invocation.bridge_path.as_deref(),
                invocation.state_path.as_deref(),
            )?;
            let mut runtime = if bridge.is_some() {
                CliRuntime::default()
            } else {
                load_runtime(invocation.state_path.as_deref())?
            };
            let stdin = io::stdin();
            let stdout = io::stdout();
            serve_stdio_with_bridge(&mut runtime, bridge.as_ref(), stdin.lock(), stdout.lock())
        }
        other => {
            let output = if let Some(bridge) = load_bridge_if_selected(
                invocation.bridge_path.as_deref(),
                invocation.state_path.as_deref(),
            )? {
                forward_cli_to_bridge(&bridge, other)?
            } else {
                let mut runtime = load_runtime(invocation.state_path.as_deref())?;
                runtime.execute_cli(other)?
            };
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
