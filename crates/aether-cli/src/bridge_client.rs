//! Authenticated local IPC client connecting `aether` CLI / `aether mcp-serve` to a live
//! running `aether-browser` instance via `<data_dir>/mcp-bridge.json`.

use crate::CliError;
pub use aether_pilot::mcp::{
    McpBridgeConfig as BridgeConfig, McpBridgeError as BridgeErrorPayload,
    McpBridgeResponse as BridgeResponse, MCP_BRIDGE_FILE_NAME,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

/// Maximum permitted byte length for a single line-delimited MCP bridge response (8 MiB).
pub const MAX_BRIDGE_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const BRIDGE_IO_TIMEOUT: Duration = Duration::from_secs(75);

/// Checks whether a local OS process `pid` appears to be alive.
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        use core::ffi::c_void;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;

        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(
                desired_access: u32,
                inherit_handle: i32,
                process_id: u32,
            ) -> *mut c_void;
            fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
            fn CloseHandle(object: *mut c_void) -> i32;
        }

        // SAFETY: Requests query-only rights for `pid`; non-null handle is closed before returning.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let mut exit_code: u32 = 0;
        // SAFETY: `handle` is valid and `exit_code` is a writable stack `u32`.
        let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) } != 0;
        // SAFETY: `handle` is owned exclusively by this function and closed once.
        unsafe {
            let _ = CloseHandle(handle);
        }
        ok && exit_code == STILL_ACTIVE
    }
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "linux")))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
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
    config_path: Option<PathBuf>,
}

impl BridgeClient {
    pub fn from_config(config: BridgeConfig) -> Self {
        Self {
            config,
            config_path: None,
        }
    }

    pub fn load_from_path(path: &Path) -> Result<Self, CliError> {
        let config = Self::read_config_file(path)?;
        Ok(Self {
            config,
            config_path: Some(path.to_path_buf()),
        })
    }

    fn read_config_file(path: &Path) -> Result<BridgeConfig, CliError> {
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
        if !is_process_alive(config.pid) {
            return Err(CliError::Io(format!(
                "stale MCP bridge config '{}': owning browser pid {} is not running",
                path.display(),
                config.pid
            )));
        }
        Ok(config)
    }

    /// Reloads `mcp-bridge.json` when the browser process restarted or rotated its bridge file.
    pub fn reload_if_needed(&mut self) -> Result<bool, CliError> {
        let Some(path) = self.config_path.clone() else {
            return if is_process_alive(self.config.pid) {
                Ok(false)
            } else {
                Err(CliError::Io(format!(
                    "MCP bridge pid {} is no longer running",
                    self.config.pid
                )))
            };
        };
        let fresh = Self::read_config_file(&path)?;
        if fresh != self.config {
            self.config = fresh;
            return Ok(true);
        }
        Ok(false)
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
        let resp: BridgeResponse = serde_json::from_str(&resp_line)
            .map_err(|e| CliError::Io(format!("invalid MCP bridge response JSON: {e}")))?;
        if resp.id != Value::String(id.clone()) {
            return Err(CliError::Io(format!(
                "MCP bridge response id mismatch: expected '{id}', got {}",
                resp.id
            )));
        }
        Ok(resp)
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

fn read_bounded_line<R: Read>(reader: R) -> Result<String, CliError> {
    let mut limited = BufReader::new(reader).take((MAX_BRIDGE_RESPONSE_BYTES + 1) as u64);
    let mut buf = Vec::new();
    let n = limited
        .read_until(b'\n', &mut buf)
        .map_err(|e| CliError::Io(format!("failed reading MCP bridge response: {e}")))?;
    if n == 0 {
        return Err(CliError::Io(
            "MCP bridge closed connection before replying".to_string(),
        ));
    }
    if buf.len() > MAX_BRIDGE_RESPONSE_BYTES {
        return Err(CliError::Io(format!(
            "MCP bridge response exceeded maximum size ({MAX_BRIDGE_RESPONSE_BYTES} bytes)"
        )));
    }
    String::from_utf8(buf)
        .map_err(|e| CliError::Io(format!("MCP bridge response is not valid UTF-8: {e}")))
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

    use core::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[link(name = "kernel32")]
    extern "system" {
        fn CancelIoEx(file: *mut c_void, overlapped: *mut c_void) -> i32;
    }

    let pipe = Arc::new(pipe);
    let reader_pipe = Arc::clone(&pipe);
    let cancelled = Arc::new(AtomicBool::new(false));
    let reader_cancelled = Arc::clone(&cancelled);
    let (tx, rx) = std::sync::mpsc::channel();
    let join_handle = std::thread::spawn(move || {
        if reader_cancelled.load(Ordering::SeqCst) {
            return;
        }
        let _ = tx.send(read_bounded_line(&*reader_pipe));
    });

    match rx.recv_timeout(BRIDGE_IO_TIMEOUT) {
        Ok(result) => {
            let _ = join_handle.join();
            result
        }
        Err(_) => {
            cancelled.store(true, Ordering::SeqCst);
            // Retry `CancelIoEx` briefly in case the worker thread had not yet entered `ReadFile`.
            while !join_handle.is_finished() {
                // SAFETY: `pipe` stays alive via `Arc` on this thread until `join_handle.join()` completes.
                unsafe {
                    let _ =
                        CancelIoEx(pipe.as_raw_handle().cast::<c_void>(), core::ptr::null_mut());
                }
                if rx.recv_timeout(Duration::from_millis(25)).is_ok() {
                    break;
                }
            }
            let _ = join_handle.join();
            Err(CliError::Io(
                "timed out waiting for MCP bridge response".to_string(),
            ))
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn send_line_over_local_ipc(pipe_path: &str, req_line: &str) -> Result<String, CliError> {
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(pipe_path).map_err(|e| {
        CliError::Io(format!(
            "failed to connect to MCP bridge '{pipe_path}': {e}"
        ))
    })?;
    stream
        .set_read_timeout(Some(BRIDGE_IO_TIMEOUT))
        .map_err(|e| CliError::Io(format!("failed setting MCP read timeout: {e}")))?;
    stream
        .set_write_timeout(Some(BRIDGE_IO_TIMEOUT))
        .map_err(|e| CliError::Io(format!("failed setting MCP write timeout: {e}")))?;
    writeln!(stream, "{req_line}")
        .map_err(|e| CliError::Io(format!("failed writing to MCP bridge: {e}")))?;
    stream
        .flush()
        .map_err(|e| CliError::Io(format!("failed flushing MCP bridge: {e}")))?;
    read_bounded_line(stream)
}
