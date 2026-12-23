//! Authenticated local IPC client connecting `aether` CLI / `aether mcp-serve` to a live
//! running `aether-browser` instance via `<data_dir>/mcp-bridge.json`.

use crate::CliError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const MCP_BRIDGE_FILE_NAME: &str = "mcp-bridge.json";

/// Discovery metadata emitted by a running `aether-browser` instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeConfig {
    pub version: u32,
    pub pipe_path: String,
    pub token: String,
    pub pid: u32,
    #[serde(default)]
    pub data_dir: String,
    #[serde(default)]
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BridgeErrorPayload {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BridgeResponse {
    #[allow(dead_code)]
    pub id: Value,
    pub ok: bool,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<BridgeErrorPayload>,
}

/// Resolves the path to `mcp-bridge.json` when live bridge mode should be used.
///
/// Precedence:
/// 1. Explicit `--bridge <path>` flag.
/// 2. `AETHER_MCP_BRIDGE` environment variable.
/// 3. If offline `--state` / `AETHER_STATE_FILE` was explicitly requested, returns `Ok(None)`.
/// 4. Auto-discover `<default_data_dir>/mcp-bridge.json` if present on disk.
pub fn resolve_bridge_config_path(
    explicit_bridge: Option<&str>,
    offline_state_requested: bool,
) -> Option<PathBuf> {
    if let Some(p) = explicit_bridge.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(p));
    }
    if let Ok(env_p) = std::env::var("AETHER_MCP_BRIDGE") {
        let trimmed = env_p.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    if offline_state_requested {
        return None;
    }
    let default_path =
        aether_core::storage::StorageManager::default_data_dir().join(MCP_BRIDGE_FILE_NAME);
    default_path.is_file().then_some(default_path)
}

/// Authenticated client talking line-delimited JSON to the live local Named Pipe / Unix socket.
#[derive(Debug, Clone)]
pub struct BridgeClient {
    config: BridgeConfig,
}

impl BridgeClient {
    pub fn from_config(config: BridgeConfig) -> Self {
        Self { config }
    }

    pub fn load_from_path(path: &Path) -> Result<Self, CliError> {
        let raw = std::fs::read_to_string(path).map_err(|e| {
            CliError::Io(format!(
                "failed to read MCP bridge config '{}': {e}",
                path.display()
            ))
        })?;
        let config: BridgeConfig = serde_json::from_str(&raw).map_err(|e| {
            CliError::Io(format!(
                "invalid MCP bridge config '{}': {e}",
                path.display()
            ))
        })?;
        if config.pipe_path.trim().is_empty() || config.token.trim().is_empty() {
            return Err(CliError::Io(format!(
                "incomplete MCP bridge config '{}': missing pipePath or token",
                path.display()
            )));
        }
        Ok(Self { config })
    }

    pub fn config(&self) -> &BridgeConfig {
        &self.config
    }

    /// Sends a live authenticated RPC request and returns the raw [`BridgeResponse`].
    pub fn call_raw(&self, method: &str, params: Value) -> Result<BridgeResponse, CliError> {
        self.call_raw_with_token(&self.config.token, method, params)
    }

    /// Sends a request using an explicit bearer token (useful for auth-rejection tests).
    pub fn call_raw_with_token(
        &self,
        token: &str,
        method: &str,
        params: Value,
    ) -> Result<BridgeResponse, CliError> {
        let id = Uuid::new_v4().to_string();
        let req_line = json!({
            "token": token,
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();

        let resp_line = send_line_over_local_ipc(&self.config.pipe_path, &req_line)?;
        serde_json::from_str::<BridgeResponse>(&resp_line)
            .map_err(|e| CliError::Io(format!("invalid MCP bridge response JSON: {e}")))
    }

    /// Sends a request and maps bridge errors cleanly into [`Result<Value, BridgeErrorPayload>`].
    pub fn call(&self, method: &str, params: Value) -> Result<Value, BridgeErrorPayload> {
        match self.call_raw(method, params) {
            Ok(resp) if resp.ok => Ok(resp.result.unwrap_or(Value::Null)),
            Ok(resp) => Err(resp.error.unwrap_or(BridgeErrorPayload {
                code: -32603,
                message: "unknown bridge error".to_string(),
                data: None,
            })),
            Err(err) => Err(BridgeErrorPayload {
                code: -32603,
                message: err.to_string(),
                data: None,
            }),
        }
    }
}

#[cfg(target_os = "windows")]
fn send_line_over_local_ipc(pipe_path: &str, req_line: &str) -> Result<String, CliError> {
    let mut last_err = None;
    let mut pipe_opt = None;
    for attempt in 0..10 {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_path)
        {
            Ok(f) => {
                pipe_opt = Some(f);
                break;
            }
            Err(e) => {
                let code = e.raw_os_error();
                last_err = Some(e);
                if matches!(code, Some(2 | 231)) && attempt < 9 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    continue;
                }
                break;
            }
        }
    }
    let mut pipe = pipe_opt.ok_or_else(|| {
        CliError::Io(format!(
            "failed to connect to MCP bridge '{pipe_path}': {}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown error".to_string())
        ))
    })?;
    writeln!(pipe, "{req_line}")
        .map_err(|e| CliError::Io(format!("failed writing to MCP bridge: {e}")))?;
    pipe.flush()
        .map_err(|e| CliError::Io(format!("failed flushing MCP bridge: {e}")))?;
    let mut reader = BufReader::new(pipe);
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .map_err(|e| CliError::Io(format!("failed reading MCP bridge response: {e}")))?;
    if n == 0 {
        return Err(CliError::Io(
            "MCP bridge closed connection before replying".to_string(),
        ));
    }
    Ok(line)
}

#[cfg(not(target_os = "windows"))]
fn send_line_over_local_ipc(pipe_path: &str, req_line: &str) -> Result<String, CliError> {
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(pipe_path).map_err(|e| {
        CliError::Io(format!(
            "failed to connect to MCP bridge '{pipe_path}': {e}"
        ))
    })?;
    writeln!(stream, "{req_line}")
        .map_err(|e| CliError::Io(format!("failed writing to MCP bridge: {e}")))?;
    stream
        .flush()
        .map_err(|e| CliError::Io(format!("failed flushing MCP bridge: {e}")))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .map_err(|e| CliError::Io(format!("failed reading MCP bridge response: {e}")))?;
    if n == 0 {
        return Err(CliError::Io(
            "MCP bridge closed connection before replying".to_string(),
        ));
    }
    Ok(line)
}
