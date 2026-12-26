//! Authenticated local IPC bridge (`Named Pipe` on Windows, Unix domain socket on non-Windows)
//! allowing `aether` CLI and `aether mcp-serve` to control a live running `aether-browser`
//! instance with a per-session 256-bit CSPRNG bearer token.

use aether_core::models::now_millis;
use aether_core::storage::{harden_sensitive_file, write_bytes_atomic};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub use aether_pilot::{McpBridgeConfig, McpBridgeResponse, MCP_BRIDGE_FILE_NAME};
pub const MCP_BRIDGE_VERSION: u32 = 1;
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(75);
const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Error codes shared with `aether-cli`.
pub const BRIDGE_ERR_UNAUTHORIZED: i64 = -32001;
pub(crate) const BRIDGE_ERR_POLICY_DENIED: i64 = -32003;
pub(crate) const BRIDGE_ERR_NOT_FOUND: i64 = -32005;
pub(crate) const BRIDGE_ERR_INVALID_PARAMS: i64 = -32602;
pub(crate) const BRIDGE_ERR_INTERNAL: i64 = -32603;

/// Wire request envelope sent as a single JSON line by `aether-cli`.
#[derive(Debug, Clone, Deserialize)]
struct WireBridgeRequest {
    #[serde(default)]
    token: String,
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Authenticated bridge request forwarded to the browser main loop (`UserEvent::McpBridgeRequest`).
#[derive(Debug)]
pub struct McpBridgeRequest {
    pub id: Value,
    pub method: String,
    pub params: Value,
    pub responder: Sender<McpBridgeResponse>,
}

/// RAII handle owning the live local MCP bridge listener and discovery file.
///
/// Dropping this handle stops the listener thread cleanly and removes `<data_dir>/mcp-bridge.json`
/// if it still belongs to this bridge instance.
pub struct McpBridgeHandle {
    config: McpBridgeConfig,
    config_path: PathBuf,
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl McpBridgeHandle {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn config(&self) -> &McpBridgeConfig {
        &self.config
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn shutdown(&mut self) {
        if !self.shutdown.swap(true, Ordering::AcqRel) {
            wake_listener(&self.config.pipe_path);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        remove_config_if_owned(&self.config_path, &self.config.token);
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.config.pipe_path);
        }
    }
}

impl Drop for McpBridgeHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Generates a true 256-bit (32-byte) OS CSPRNG bearer token encoded as 64 lowercase hex
/// characters inside a `Zeroizing<String>`.
pub fn generate_bearer_token() -> aether_vault::Zeroizing<String> {
    aether_vault::generate_hex_token_256()
}

/// Constant-time byte-slice comparison preventing timing side channels on bearer token verification.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    aether_core::crypto_util::constant_time_eq(a, b)
}

/// Computes the deterministic per-user, per-profile pipe/socket path for `data_dir`.
///
/// Windows embeds a SHA-256 tag of the current user's SID alongside the canonical `data_dir`
/// to prevent predictable pipe squatting by other local users. Non-Windows places the socket
/// inside a dedicated per-user `0o700` directory containing the UID/user tag.
pub fn bridge_pipe_path_for_data_dir(data_dir: &Path) -> String {
    let canon = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let normalized = canon.to_string_lossy().to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    let hash_hex = format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    );
    #[cfg(target_os = "windows")]
    {
        let user_scope = current_user_sid_string()
            .unwrap_or_else(|| std::env::var("USERNAME").unwrap_or_else(|_| "unknown".to_string()));
        let sid_digest = Sha256::digest(format!("aether-mcp-sid:{user_scope}").as_bytes());
        let sid_hex = format!(
            "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            sid_digest[0],
            sid_digest[1],
            sid_digest[2],
            sid_digest[3],
            sid_digest[4],
            sid_digest[5]
        );
        format!(r"\\.\pipe\aether-mcp-{sid_hex}-{hash_hex}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let uid_tag = current_unix_uid_string().unwrap_or_else(|| "unresolvable".to_string());
        let base_dir = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
        let sock_dir = base_dir.join(format!("aether-mcp-{uid_tag}"));
        sock_dir
            .join(format!("aether-mcp-{uid_tag}-{hash_hex}.sock"))
            .to_string_lossy()
            .to_string()
    }
}

#[cfg(not(target_os = "windows"))]
fn current_unix_uid_string() -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = std::fs::metadata("/proc/self") {
            return Some(meta.uid().to_string());
        }
        // Fallback to `/usr/bin/id -u` (never spoofable `$UID` / `$USER` env vars).
        if let Ok(out) = std::process::Command::new("/usr/bin/id").arg("-u").output() {
            if out.status.success() {
                if let Ok(raw) = std::str::from_utf8(&out.stdout) {
                    let trimmed = raw.trim();
                    if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
    }
    None
}

fn write_bridge_config(path: &Path, config: &McpBridgeConfig) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(config)
        .map_err(|e| format!("Failed to serialize mcp-bridge.json: {e}"))?;
    write_bytes_atomic(path, &bytes)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    harden_sensitive_file(path).map_err(|err| {
        let _ = std::fs::remove_file(path);
        format!(
            "Refusing to expose mcp-bridge.json without hardened ACL on {}: {err}",
            path.display()
        )
    })?;
    Ok(())
}

fn remove_config_if_owned(path: &Path, expected_token: &str) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return;
    };
    let Ok(parsed) = serde_json::from_str::<McpBridgeConfig>(&raw) else {
        return;
    };
    if parsed.pid == std::process::id()
        && constant_time_eq(parsed.token.as_bytes(), expected_token.as_bytes())
    {
        let _ = std::fs::remove_file(path);
    }
}

fn process_wire_line<F>(raw_line: &str, expected_token: &str, dispatch: &F) -> McpBridgeResponse
where
    F: Fn(McpBridgeRequest) -> Result<(), String>,
{
    let trimmed = raw_line.trim();
    if trimmed.is_empty() {
        return McpBridgeResponse::err(
            Value::Null,
            BRIDGE_ERR_INVALID_PARAMS,
            "Empty bridge request",
            None,
        );
    }
    let req: WireBridgeRequest = match serde_json::from_str(trimmed) {
        Ok(r) => r,
        Err(e) => {
            return McpBridgeResponse::err(
                Value::Null,
                BRIDGE_ERR_INVALID_PARAMS,
                format!("Invalid bridge request JSON: {e}"),
                None,
            );
        }
    };
    if req.token.is_empty() || !constant_time_eq(req.token.as_bytes(), expected_token.as_bytes()) {
        return McpBridgeResponse::err(
            req.id,
            BRIDGE_ERR_UNAUTHORIZED,
            "Unauthorized: invalid or missing MCP bridge bearer token",
            None,
        );
    }
    let (tx, rx) = mpsc::channel();
    let id = req.id.clone();
    let bridge_req = McpBridgeRequest {
        id: req.id,
        method: req.method,
        params: req.params,
        responder: tx,
    };
    if let Err(err) = dispatch(bridge_req) {
        return McpBridgeResponse::err(id, BRIDGE_ERR_INTERNAL, err, None);
    }
    match rx.recv_timeout(REQUEST_TIMEOUT) {
        Ok(resp) => resp,
        Err(_) => McpBridgeResponse::err(
            id,
            BRIDGE_ERR_INTERNAL,
            "Timed out waiting for Aether Browser to respond",
            None,
        ),
    }
}

/// Starts the authenticated local MCP bridge server bound to `data_dir`.
///
/// Wave 2 wires `dispatch` to `proxy.send_event(UserEvent::McpBridgeRequest(req))`.
pub fn start_mcp_bridge<F>(data_dir: &Path, dispatch: F) -> Result<McpBridgeHandle, String>
where
    F: Fn(McpBridgeRequest) -> Result<(), String> + Send + Sync + 'static,
{
    #[cfg(target_os = "windows")]
    if current_user_sid_string().is_none() {
        return Err("Refusing to start MCP bridge without resolvable current user SID".to_string());
    }
    #[cfg(not(target_os = "windows"))]
    if current_unix_uid_string().is_none() {
        return Err("Refusing to start MCP bridge without resolvable current Unix UID".to_string());
    }
    let _ = std::fs::create_dir_all(data_dir);
    let config_path = data_dir.join(MCP_BRIDGE_FILE_NAME);
    let pipe_path = bridge_pipe_path_for_data_dir(data_dir);
    let token = generate_bearer_token();
    let config = McpBridgeConfig {
        version: MCP_BRIDGE_VERSION,
        pipe_path: pipe_path.clone(),
        token: (*token).clone(),
        pid: std::process::id(),
        data_dir: data_dir.to_string_lossy().to_string(),
        created_at_ms: now_millis(),
    };
    let shutdown = Arc::new(AtomicBool::new(false));
    let dispatch = Arc::new(dispatch);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let worker = spawn_listener(pipe_path, token, Arc::clone(&shutdown), dispatch, ready_tx)?;
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            shutdown.store(true, Ordering::Release);
            let _ = worker.join();
            return Err(err);
        }
        Err(_) => {
            shutdown.store(true, Ordering::Release);
            return Err("Timed out waiting for MCP bridge pipe initialization".to_string());
        }
    }
    write_bridge_config(&config_path, &config)?;

    Ok(McpBridgeHandle {
        config,
        config_path,
        shutdown,
        worker: Some(worker),
    })
}

#[cfg(target_os = "windows")]
pub(crate) struct CurrentUserPipeSecurity {
    _user_buf: Box<[usize]>,
    _acl_buf: Box<[usize]>,
    pub(crate) sd: Box<windows::Win32::Security::SECURITY_DESCRIPTOR>,
    pub(crate) sa: windows::Win32::Security::SECURITY_ATTRIBUTES,
}

#[cfg(target_os = "windows")]
fn format_sid_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 8 {
        return None;
    }
    let revision = bytes[0];
    let sub_count = bytes[1] as usize;
    let needed = 8usize.checked_add(sub_count.checked_mul(4)?)?;
    if bytes.len() < needed {
        return None;
    }
    let mut authority: u64 = 0;
    for &b in &bytes[2..8] {
        authority = (authority << 8) | u64::from(b);
    }
    let mut out = format!("S-{revision}-{authority}");
    for i in 0..sub_count {
        let off = 8 + i * 4;
        let sub = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        out.push('-');
        out.push_str(&sub.to_string());
    }
    Some(out)
}

#[cfg(target_os = "windows")]
pub(crate) fn current_user_sid_string() -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetLengthSid, GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: Queries the current process token SID and formats its validated byte representation.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let user_words = (needed as usize).div_ceil(std::mem::size_of::<usize>());
        let mut user_buf = vec![0usize; user_words];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            Some(user_buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }
        let token_user = &*(user_buf.as_ptr().cast::<TOKEN_USER>());
        let user_sid: PSID = token_user.User.Sid;
        if user_sid.0.is_null() {
            return None;
        }
        let sid_len = GetLengthSid(user_sid) as usize;
        if sid_len == 0 {
            return None;
        }
        let sid_slice = std::slice::from_raw_parts(user_sid.0.cast::<u8>(), sid_len);
        format_sid_bytes(sid_slice)
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn build_current_user_only_pipe_security() -> Option<CurrentUserPipeSecurity> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, SetSecurityDescriptorDacl, TokenUser, ACCESS_ALLOWED_ACE,
        ACL, ACL_REVISION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    // SAFETY: Queries the current process token SID and builds a user-only DACL backed by
    // heap buffers owned by the returned `CurrentUserPipeSecurity`.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let user_words = (needed as usize).div_ceil(std::mem::size_of::<usize>());
        let mut user_buf = vec![0usize; user_words];
        if GetTokenInformation(
            token,
            TokenUser,
            Some(user_buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .is_err()
        {
            let _ = CloseHandle(token);
            return None;
        }
        let _ = CloseHandle(token);

        let user_buf = user_buf.into_boxed_slice();
        let token_user = &*(user_buf.as_ptr().cast::<TOKEN_USER>());
        let user_sid: PSID = token_user.User.Sid;
        if user_sid.0.is_null() {
            return None;
        }
        let sid_len = GetLengthSid(user_sid) as usize;
        if sid_len == 0 {
            return None;
        }
        let acl_size = (std::mem::size_of::<ACL>() + std::mem::size_of::<ACCESS_ALLOWED_ACE>()
            - std::mem::size_of::<u32>()
            + sid_len
            + 3)
            & !3usize;
        let acl_words = acl_size.div_ceil(std::mem::size_of::<usize>());
        let mut acl_buf = vec![0usize; acl_words].into_boxed_slice();
        let acl_ptr = acl_buf.as_mut_ptr().cast::<ACL>();
        if InitializeAcl(acl_ptr, acl_size as u32, ACL_REVISION).is_err() {
            return None;
        }
        if AddAccessAllowedAce(acl_ptr, ACL_REVISION, FILE_ALL_ACCESS.0, user_sid).is_err() {
            return None;
        }
        let mut sd = Box::new(SECURITY_DESCRIPTOR::default());
        let sd_ptr: *mut SECURITY_DESCRIPTOR = &mut *sd;
        let psd = PSECURITY_DESCRIPTOR(sd_ptr.cast());
        if InitializeSecurityDescriptor(psd, SECURITY_DESCRIPTOR_REVISION).is_err() {
            return None;
        }
        if SetSecurityDescriptorDacl(psd, true, Some(acl_ptr), false).is_err() {
            return None;
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd_ptr.cast(),
            bInheritHandle: false.into(),
        };
        Some(CurrentUserPipeSecurity {
            _user_buf: user_buf,
            _acl_buf: acl_buf,
            sd,
            sa,
        })
    }
}

#[cfg(target_os = "windows")]
fn spawn_listener<F>(
    pipe_path: String,
    token: aether_vault::Zeroizing<String>,
    shutdown: Arc<AtomicBool>,
    dispatch: Arc<F>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) -> Result<JoinHandle<()>, String>
where
    F: Fn(McpBridgeRequest) -> Result<(), String> + Send + Sync + 'static,
{
    use std::fs::File;
    use std::os::windows::io::FromRawHandle;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
    };
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    std::thread::Builder::new()
        .name("aether-mcp-bridge".into())
        .spawn(move || {
            let pipe_h = HSTRING::from(&pipe_path);
            let Some(mut pipe_sec) = build_current_user_only_pipe_security() else {
                // Fail closed: never fall back to a default/permissive pipe DACL.
                let _ = ready_tx.send(Err(
                    "Refusing to start MCP bridge pipe without current-user DACL".to_string(),
                ));
                return;
            };
            pipe_sec.sa.lpSecurityDescriptor =
                (&mut *pipe_sec.sd as *mut windows::Win32::Security::SECURITY_DESCRIPTOR).cast();
            let sa_ptr = Some(&pipe_sec.sa as *const windows::Win32::Security::SECURITY_ATTRIBUTES);
            let mut ready_tx = Some(ready_tx);
            let mut is_first_instance = true;

            while !shutdown.load(Ordering::Acquire) {
                let open_mode = if is_first_instance {
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    PIPE_ACCESS_DUPLEX
                };
                // SAFETY: `pipe_h` is valid UTF-16 and `sa_ptr` references live `pipe_sec`.
                let h = unsafe {
                    CreateNamedPipeW(
                        &pipe_h,
                        open_mode,
                        PIPE_TYPE_BYTE
                            | PIPE_READMODE_BYTE
                            | PIPE_WAIT
                            | PIPE_REJECT_REMOTE_CLIENTS,
                        16,
                        64 * 1024,
                        64 * 1024,
                        0,
                        sa_ptr,
                    )
                };
                if h.is_invalid() || h == INVALID_HANDLE_VALUE {
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(Err(format!("CreateNamedPipeW failed for {pipe_path}")));
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                is_first_instance = false;
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(Ok(()));
                }
                // SAFETY: `h` is a valid newly created named pipe instance.
                let connected = match unsafe { ConnectNamedPipe(h, None) } {
                    Ok(()) => true,
                    Err(_) => {
                        // SAFETY: Reads thread-local last error from `ConnectNamedPipe`.
                        unsafe { GetLastError() == ERROR_PIPE_CONNECTED }
                    }
                };
                if !connected || shutdown.load(Ordering::Acquire) {
                    // SAFETY: Closes or disconnects the owned pipe handle cleanly.
                    unsafe {
                        let _ = DisconnectNamedPipe(h);
                        let _ = CloseHandle(h);
                    }
                    continue;
                }
                let raw_handle = h.0 as isize;
                let expected_tok = aether_vault::Zeroizing::new((*token).clone());
                let disp = Arc::clone(&dispatch);
                let spawn_res = std::thread::Builder::new()
                    .name("aether-mcp-client".into())
                    .spawn(move || {
                        struct PipeDisconnectGuard {
                            handle: isize,
                            read_file: Option<File>,
                            write_file: Option<File>,
                        }
                        impl Drop for PipeDisconnectGuard {
                            fn drop(&mut self) {
                                // Disconnect BEFORE dropping `File` handles so the raw Win32 handle
                                // stays valid for `DisconnectNamedPipe` (zero use-after-close).
                                // SAFETY: `self.read_file` still owns the live pipe handle until taken below.
                                unsafe {
                                    let _ =
                                        DisconnectNamedPipe(windows::Win32::Foundation::HANDLE(
                                            self.handle as *mut core::ffi::c_void,
                                        ));
                                }
                                let _ = self.write_file.take();
                                let _ = self.read_file.take();
                            }
                        }
                        let handle_ptr = raw_handle as *mut core::ffi::c_void;
                        // SAFETY: `handle_ptr` is a uniquely owned connected Win32 pipe handle.
                        let file = unsafe { File::from_raw_handle(handle_ptr) };
                        let Ok(write_file) = file.try_clone() else {
                            let _guard = PipeDisconnectGuard {
                                handle: raw_handle,
                                read_file: Some(file),
                                write_file: None,
                            };
                            return;
                        };
                        let guard = PipeDisconnectGuard {
                            handle: raw_handle,
                            read_file: Some(file),
                            write_file: Some(write_file),
                        };
                        if let (Some(reader_ref), Some(writer_ref)) =
                            (guard.read_file.as_ref(), guard.write_file.as_ref())
                        {
                            let timed_reader = WinPipeTimedReader {
                                file: reader_ref,
                                handle: raw_handle,
                                timeout: CLIENT_READ_TIMEOUT,
                            };
                            serve_stream(timed_reader, writer_ref, &expected_tok, &*disp);
                        }
                    });
                if let Err(err) = spawn_res {
                    eprintln!("[aether-mcp-bridge] failed to spawn client thread: {err}");
                    // SAFETY: closes the owned pipe handle on thread spawn failure.
                    unsafe {
                        let _ = DisconnectNamedPipe(h);
                        let _ = CloseHandle(h);
                    }
                }
            }
        })
        .map_err(|e| format!("Failed to spawn MCP bridge thread: {e}"))
}

#[cfg(target_os = "windows")]
struct WinPipeTimedReader<'a> {
    file: &'a std::fs::File,
    handle: isize,
    timeout: Duration,
}

#[cfg(target_os = "windows")]
impl std::io::Read for WinPipeTimedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Pipes::PeekNamedPipe;
        let deadline = std::time::Instant::now() + self.timeout;
        loop {
            let mut avail = 0u32;
            // SAFETY: `self.file` keeps the pipe handle valid for the duration of this borrow.
            let peek_ok = unsafe {
                PeekNamedPipe(
                    HANDLE(self.handle as *mut core::ffi::c_void),
                    None,
                    0,
                    None,
                    Some(&mut avail),
                    None,
                )
            };
            if peek_ok.is_err() {
                return Ok(0);
            }
            if avail > 0 {
                let mut f = self.file;
                return f.read(buf);
            }
            if std::time::Instant::now() >= deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "MCP bridge client idle read timeout",
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn spawn_listener<F>(
    pipe_path: String,
    token: aether_vault::Zeroizing<String>,
    shutdown: Arc<AtomicBool>,
    dispatch: Arc<F>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) -> Result<JoinHandle<()>, String>
where
    F: Fn(McpBridgeRequest) -> Result<(), String> + Send + Sync + 'static,
{
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicUsize;

    const MAX_UNIX_BRIDGE_CLIENTS: usize = 16;

    struct ClientSlotGuard(Arc<AtomicUsize>);
    impl Drop for ClientSlotGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    let sock_path = Path::new(&pipe_path);
    if let Some(parent) = sock_path.parent() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
            if let Ok(meta) = std::fs::symlink_metadata(parent) {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    let msg = format!(
                        "Refusing to bind MCP socket in non-directory or symlink path {}",
                        parent.display()
                    );
                    let _ = ready_tx.send(Err(msg.clone()));
                    return Err(msg);
                }
                if let Ok(self_meta) = std::fs::metadata("/proc/self") {
                    if meta.uid() != self_meta.uid() {
                        let msg = format!(
                            "Refusing to bind MCP socket in directory owned by another user: {}",
                            parent.display()
                        );
                        let _ = ready_tx.send(Err(msg.clone()));
                        return Err(msg);
                    }
                }
            } else {
                if let Err(e) = std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                {
                    let msg = format!(
                        "Failed to create 0700 MCP socket dir {}: {e}",
                        parent.display()
                    );
                    let _ = ready_tx.send(Err(msg.clone()));
                    return Err(msg);
                }
            }
            if let Err(e) = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            {
                let msg = format!(
                    "Failed to enforce 0700 on MCP socket dir {}: {e}",
                    parent.display()
                );
                let _ = ready_tx.send(Err(msg.clone()));
                return Err(msg);
            }
        }
        #[cfg(not(unix))]
        if let Err(e) = std::fs::create_dir_all(parent) {
            let msg = format!("Failed to create MCP socket dir {}: {e}", parent.display());
            let _ = ready_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    }
    let _ = std::fs::remove_file(&pipe_path);
    let listener = match UnixListener::bind(&pipe_path) {
        Ok(l) => l,
        Err(e) => {
            let msg = format!("Failed to bind MCP Unix socket {pipe_path}: {e}");
            let _ = ready_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };
    if let Err(err) = harden_sensitive_file(sock_path) {
        let _ = std::fs::remove_file(&pipe_path);
        let msg = format!("Refusing to serve MCP Unix socket without hardened permissions: {err}");
        let _ = ready_tx.send(Err(msg.clone()));
        return Err(msg);
    }
    let _ = ready_tx.send(Ok(()));

    let active_clients = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("aether-mcp-bridge".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                if stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT)).is_err() {
                    drop(stream);
                    continue;
                }
                if active_clients
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        (n < MAX_UNIX_BRIDGE_CLIENTS).then_some(n + 1)
                    })
                    .is_err()
                {
                    drop(stream);
                    continue;
                }
                let slot_guard = ClientSlotGuard(Arc::clone(&active_clients));
                let expected_tok = aether_vault::Zeroizing::new((*token).clone());
                let disp = Arc::clone(&dispatch);
                if let Err(err) = std::thread::Builder::new()
                    .name("aether-mcp-client".into())
                    .spawn(move || {
                        let _slot = slot_guard;
                        let Ok(writer) = stream.try_clone() else {
                            return;
                        };
                        serve_stream(stream, writer, &expected_tok, &*disp);
                    })
                {
                    eprintln!("[aether-mcp-bridge] failed to spawn Unix client thread: {err}");
                }
            }
        })
        .map_err(|e| format!("Failed to spawn MCP bridge thread: {e}"))
}

fn serve_stream<R, W, F>(reader: R, mut writer: W, expected_token: &str, dispatch: &F)
where
    R: std::io::Read,
    W: Write,
    F: Fn(McpBridgeRequest) -> Result<(), String>,
{
    use std::io::Read as _;

    let mut buf_reader = BufReader::new(reader);
    loop {
        let mut raw_buf = Vec::new();
        // Bound bytes read from the pipe BEFORE growing the buffer to prevent memory exhaustion.
        let read_res = buf_reader
            .by_ref()
            .take(MAX_REQUEST_BYTES as u64 + 1)
            .read_until(b'\n', &mut raw_buf);
        let Ok(n) = read_res else {
            break;
        };
        if n == 0 {
            break;
        }
        if raw_buf.len() > MAX_REQUEST_BYTES {
            let err_resp = McpBridgeResponse::err(
                Value::Null,
                BRIDGE_ERR_INVALID_PARAMS,
                "Bridge request exceeds maximum size",
                None,
            );
            if let Ok(encoded) = serde_json::to_string(&err_resp) {
                let _ = writeln!(writer, "{encoded}");
                let _ = writer.flush();
            }
            break;
        }
        let Ok(line) = String::from_utf8(raw_buf) else {
            let err_resp = McpBridgeResponse::err(
                Value::Null,
                BRIDGE_ERR_INVALID_PARAMS,
                "Bridge request must be valid UTF-8",
                None,
            );
            if let Ok(encoded) = serde_json::to_string(&err_resp) {
                let _ = writeln!(writer, "{encoded}");
                let _ = writer.flush();
            }
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let resp = process_wire_line(&line, expected_token, dispatch);
        let Ok(encoded) = serde_json::to_string(&resp) else {
            break;
        };
        if writeln!(writer, "{encoded}").is_err() || writer.flush().is_err() {
            break;
        }
    }
}

#[cfg(target_os = "windows")]
fn wake_listener(pipe_path: &str) {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
        OPEN_EXISTING, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT,
    };
    let pipe_h = HSTRING::from(pipe_path);
    // SAFETY: Opens and immediately closes the local bridge pipe to unblock `ConnectNamedPipe`.
    unsafe {
        if let Ok(h) = CreateFileW(
            &pipe_h,
            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            None,
        ) {
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn wake_listener(pipe_path: &str) {
    let _ = std::os::unix::net::UnixStream::connect(pipe_path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs::OpenOptions;
    use uuid::Uuid;

    fn send_raw_line(pipe_path: &str, payload: &str) -> McpBridgeResponse {
        let mut last_err = None;
        let mut opened = None;
        for _ in 0..20 {
            match OpenOptions::new().read(true).write(true).open(pipe_path) {
                Ok(f) => {
                    opened = Some(f);
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        let mut f = opened.unwrap_or_else(|| panic!("open bridge pipe: {:?}", last_err));
        writeln!(f, "{payload}").unwrap();
        f.flush().unwrap();
        let mut reader = BufReader::new(f);
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).unwrap();
        serde_json::from_str(&resp_line).unwrap()
    }

    #[test]
    fn constant_time_eq_and_token_generation() {
        let t1 = generate_bearer_token();
        let t2 = generate_bearer_token();
        assert_eq!(t1.len(), 64);
        assert_eq!(t2.len(), 64);
        assert!(t1.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(&*t1, &*t2);
        assert!(constant_time_eq(t1.as_bytes(), t1.as_bytes()));
        assert!(!constant_time_eq(t1.as_bytes(), t2.as_bytes()));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        // Regression test: 256-byte NUL suffix must NOT collide under length truncation (`as u8`).
        let base = vec![0x41u8; 64];
        let mut with_256_nuls = base.clone();
        with_256_nuls.extend(std::iter::repeat_n(0u8, 256));
        assert!(!constant_time_eq(&base, &with_256_nuls));
    }

    #[test]
    fn serve_stream_bounds_oversized_lines_before_full_allocation() {
        let oversized = vec![b'a'; MAX_REQUEST_BYTES + 4096];
        let mut out = Vec::new();
        serve_stream(oversized.as_slice(), &mut out, "tok", &|_req| Ok(()));
        let resp: McpBridgeResponse = serde_json::from_slice(&out).expect("valid error JSON");
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, BRIDGE_ERR_INVALID_PARAMS);
    }

    #[test]
    fn bridge_server_rejects_bad_token_roundtrips_valid_and_cleans_up_on_drop() {
        let dir = std::env::temp_dir().join(format!("aether-mcp-bridge-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let handle = start_mcp_bridge(&dir, |req| {
            let reply = json!({
                "method": req.method,
                "echo": req.params,
            });
            let _ = req.responder.send(McpBridgeResponse::ok(req.id, reply));
            Ok(())
        })
        .expect("start bridge");

        let cfg = handle.config().clone();
        assert!(handle.config_path().is_file());
        assert_eq!(cfg.version, MCP_BRIDGE_VERSION);
        assert_eq!(cfg.token.len(), 64);

        // Wrong token rejected
        let bad = send_raw_line(
            &cfg.pipe_path,
            &json!({
                "token": "0000000000000000000000000000000000000000000000000000000000000000",
                "id": 1,
                "method": "tabs_list",
                "params": {}
            })
            .to_string(),
        );
        assert!(!bad.ok);
        assert_eq!(bad.error.unwrap().code, BRIDGE_ERR_UNAUTHORIZED);

        // Missing token rejected
        let missing = send_raw_line(
            &cfg.pipe_path,
            &json!({ "id": 2, "method": "tabs_list", "params": {} }).to_string(),
        );
        assert!(!missing.ok);
        assert_eq!(missing.error.unwrap().code, BRIDGE_ERR_UNAUTHORIZED);

        // Valid token succeeds
        let ok = send_raw_line(
            &cfg.pipe_path,
            &json!({
                "token": cfg.token,
                "id": 3,
                "method": "tabs_list",
                "params": { "workspace_id": "ws-work" }
            })
            .to_string(),
        );
        assert!(ok.ok);
        let result = ok.result.unwrap();
        assert_eq!(result["method"], "tabs_list");
        assert_eq!(result["echo"]["workspace_id"], "ws-work");

        let cfg_path = handle.config_path().to_path_buf();
        drop(handle);
        assert!(
            !cfg_path.exists(),
            "mcp-bridge.json must be removed on Drop"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
