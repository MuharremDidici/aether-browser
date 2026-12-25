use aether_cli::{
    cli_help_text, parse_cli_args, resolve_bridge_config_path, resolve_sibling_browser_exe,
    serve_stdio_with_reloading_bridge, BridgeClient, BridgeErrorPayload, CliCommand, CliError,
    CliRuntime,
};
use aether_pilot::checkpoints::RiskTier;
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

fn map_bridge_error(err: BridgeErrorPayload) -> CliError {
    match err.code {
        -32001 => CliError::Unauthorized(err.message),
        -32003 => {
            let msg = if err.message.contains("ReadOnly") {
                format!(
                    "{} — open Workspaces settings in Aether Browser and set External Agent Policy to 'interactive-with-checkpoints' (or 'autonomous-localhost').",
                    err.message
                )
            } else {
                err.message
            };
            CliError::PolicyDenied(msg)
        }
        -32004 => {
            let tier = err
                .data
                .as_ref()
                .and_then(|d| d.get("tier"))
                .and_then(|v| serde_json::from_value::<RiskTier>(v.clone()).ok())
                .unwrap_or(RiskTier::Tier2MediumConfirm);
            CliError::CheckpointRequired {
                tier,
                reason: err.message,
            }
        }
        -32005 => CliError::NotFound(err.message),
        -32601 => CliError::MethodNotFound(err.message),
        -32602 => CliError::InvalidInput(err.message),
        code => CliError::Io(format!("bridge error ({code}): {}", err.message)),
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
        CliCommand::Tidy {
            workspace_id,
            apply,
        } => {
            let mut obj = json!({ "apply": apply });
            if let Some(ws) = workspace_id {
                obj["workspace_id"] = json!(ws);
            }
            ("tidy_tabs", obj)
        }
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
    client.call(method, params).map_err(map_bridge_error)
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
            let mut bridge = load_bridge_if_selected(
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
            serve_stdio_with_reloading_bridge(
                &mut runtime,
                bridge.as_mut(),
                stdin.lock(),
                stdout.lock(),
            )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_bridge_error_maps_policy_denied_with_readonly_guidance() {
        let err = map_bridge_error(BridgeErrorPayload {
            code: -32003,
            message: "workspace policy is ReadOnly; mutating commands are forbidden".to_string(),
            data: None,
        });
        match err {
            CliError::PolicyDenied(msg) => {
                assert!(msg.contains("ReadOnly"));
                assert!(msg.contains("interactive-with-checkpoints"));
                assert!(msg.contains("autonomous-localhost"));
            }
            other => panic!("expected PolicyDenied, got {other:?}"),
        }

        let blocked = map_bridge_error(BridgeErrorPayload {
            code: -32003,
            message: "external agents are hard-blocked in 'ws-private'".to_string(),
            data: None,
        });
        assert_eq!(
            blocked,
            CliError::PolicyDenied("external agents are hard-blocked in 'ws-private'".to_string())
        );
    }

    #[test]
    fn map_bridge_error_maps_checkpoint_required_tier_and_default() {
        let explicit = map_bridge_error(BridgeErrorPayload {
            code: -32004,
            message: "approval needed".to_string(),
            data: Some(json!({ "tier": "Tier3HardStop" })),
        });
        assert_eq!(
            explicit,
            CliError::CheckpointRequired {
                tier: RiskTier::Tier3HardStop,
                reason: "approval needed".to_string(),
            }
        );

        let fallback = map_bridge_error(BridgeErrorPayload {
            code: -32004,
            message: "confirm navigation".to_string(),
            data: None,
        });
        assert_eq!(
            fallback,
            CliError::CheckpointRequired {
                tier: RiskTier::Tier2MediumConfirm,
                reason: "confirm navigation".to_string(),
            }
        );
    }

    #[test]
    fn map_bridge_error_maps_not_found_invalid_input_and_other() {
        assert_eq!(
            map_bridge_error(BridgeErrorPayload {
                code: -32005,
                message: "tab 't1' not found".to_string(),
                data: None,
            }),
            CliError::NotFound("tab 't1' not found".to_string())
        );

        assert_eq!(
            map_bridge_error(BridgeErrorPayload {
                code: -32602,
                message: "Missing 'url' parameter".to_string(),
                data: None,
            }),
            CliError::InvalidInput("Missing 'url' parameter".to_string())
        );

        assert_eq!(
            map_bridge_error(BridgeErrorPayload {
                code: -32001,
                message: "invalid bearer token".to_string(),
                data: None,
            }),
            CliError::Unauthorized("invalid bearer token".to_string())
        );

        assert_eq!(
            map_bridge_error(BridgeErrorPayload {
                code: -32601,
                message: "method missing".to_string(),
                data: None,
            }),
            CliError::MethodNotFound("method missing".to_string())
        );

        assert_eq!(
            map_bridge_error(BridgeErrorPayload {
                code: -32603,
                message: "internal boom".to_string(),
                data: None,
            }),
            CliError::Io("bridge error (-32603): internal boom".to_string())
        );
    }
}
