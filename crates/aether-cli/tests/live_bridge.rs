//! End-to-end integration test verifying authenticated local Named Pipe / Unix socket bridge:
//! - Wrong bearer token is rejected with `-32001`.
//! - `aether --bridge <path> mcp-serve` over stdio lists all 9 tools and roundtrips live calls.

use aether_cli::{BridgeClient, BridgeConfig, MCP_PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

const ERR_UNAUTHORIZED: i64 = -32001;

fn handle_bridge_stream<R: std::io::Read, W: Write>(reader: R, mut writer: W, token: &str) {
    let mut buf_reader = BufReader::new(reader);
    loop {
        let mut line = String::new();
        match buf_reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = serde_json::from_str(trimmed).unwrap_or(Value::Null);
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let got_tok = req.get("token").and_then(|v| v.as_str()).unwrap_or("");
        if got_tok != token {
            let resp = json!({
                "id": id,
                "ok": false,
                "error": { "code": ERR_UNAUTHORIZED, "message": "unauthorized" }
            });
            let _ = writeln!(writer, "{resp}");
            let _ = writer.flush();
            continue;
        }
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let result = match method {
            "tabs_list" => json!([{
                "id": "tab-live-1",
                "workspaceId": "ws-work",
                "url": "http://127.0.0.1:5173/",
                "title": "Live Tab"
            }]),
            "screenshot" => json!({
                "ok": true,
                "tabId": params["tab_id"],
                "format": "png",
                "dataUrl": "data:image/png;base64,iVBORw0KGgo="
            }),
            "navigate" => json!({
                "ok": true,
                "tabId": params["tab_id"],
                "url": params["url"]
            }),
            "click" => json!({
                "ok": true,
                "action": "click",
                "tabId": params["tab_id"],
                "handle": params["handle"]
            }),
            "type" => json!({
                "ok": true,
                "action": "type",
                "tabId": params["tab_id"],
                "handle": params["handle"],
                "text": params["text"]
            }),
            "tidy_tabs" => json!({
                "ok": true,
                "applied": params["apply"],
                "groups": [{ "name": "127.0.0.1", "color": "indigo", "tabIds": ["tab-live-1"] }]
            }),
            other => json!({ "ok": true, "echoMethod": other, "params": params }),
        };
        let resp = json!({ "id": id, "ok": true, "result": result });
        let _ = writeln!(writer, "{resp}");
        let _ = writer.flush();
    }
}

#[cfg(target_os = "windows")]
fn spawn_mock_bridge(
    pipe_path: String,
    token: String,
    shutdown: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;

    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buf_size: u32,
            in_buf_size: u32,
            default_timeout: u32,
            security_attrs: *const c_void,
        ) -> isize;
        fn ConnectNamedPipe(pipe: isize, overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(pipe: isize) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    let wide: Vec<u16> = std::ffi::OsStr::new(&pipe_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    std::thread::spawn(move || {
        while !shutdown.load(Ordering::Acquire) {
            // SAFETY: Valid null-terminated UTF-16 pipe path with null security attrs in local test.
            let h = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    8,
                    64 * 1024,
                    64 * 1024,
                    0,
                    std::ptr::null(),
                )
            };
            if h == INVALID_HANDLE_VALUE || h == 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                continue;
            }
            // SAFETY: Blocks until a client connects or shutdown nudges the pipe.
            let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0;
            if !ok || shutdown.load(Ordering::Acquire) {
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                    let _ = CloseHandle(h);
                }
                continue;
            }
            let tok = token.clone();
            std::thread::spawn(move || {
                // SAFETY: `h` is a uniquely owned connected Win32 pipe handle.
                let file = unsafe { File::from_raw_handle(h as *mut c_void) };
                let writer = file.try_clone().expect("clone pipe handle");
                handle_bridge_stream(file, writer, &tok);
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                }
            });
        }
    })
}

#[cfg(not(target_os = "windows"))]
fn spawn_mock_bridge(
    pipe_path: String,
    token: String,
    shutdown: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    use std::os::unix::net::UnixListener;
    let _ = std::fs::remove_file(&pipe_path);
    let listener = UnixListener::bind(&pipe_path).expect("bind unix mock bridge");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if shutdown.load(Ordering::Acquire) {
                break;
            }
            if let Ok(stream) = stream {
                let tok = token.clone();
                std::thread::spawn(move || {
                    let writer = stream.try_clone().expect("clone socket");
                    handle_bridge_stream(stream, writer, &tok);
                });
            }
        }
    })
}

fn wake_mock_bridge(pipe_path: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_path);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::os::unix::net::UnixStream::connect(pipe_path);
    }
}

#[test]
fn live_named_pipe_bridge_rejects_bad_token_and_serves_stdio_mcp_roundtrip() {
    let tag = Uuid::new_v4().simple().to_string();
    let pipe_path = if cfg!(target_os = "windows") {
        format!(r"\\.\pipe\aether-mcp-test-{}", &tag[..16])
    } else {
        std::env::temp_dir()
            .join(format!("aether-mcp-test-{}.sock", &tag[..16]))
            .to_string_lossy()
            .to_string()
    };
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let shutdown = Arc::new(AtomicBool::new(false));
    let server = spawn_mock_bridge(pipe_path.clone(), token.clone(), Arc::clone(&shutdown));

    // Give listener thread a moment to create the first pipe instance.
    std::thread::sleep(std::time::Duration::from_millis(50));

    let cfg = BridgeConfig {
        version: 1,
        pipe_path: pipe_path.clone(),
        token: token.clone(),
        pid: std::process::id(),
        data_dir: std::env::temp_dir().to_string_lossy().to_string(),
        created_at_ms: 1_700_000_000_000,
    };
    let cfg_path = std::env::temp_dir().join(format!("aether-mcp-bridge-{}.json", &tag[..12]));
    std::fs::write(&cfg_path, serde_json::to_vec(&cfg).unwrap()).unwrap();

    // 1. Direct wrong-token call MUST be rejected with -32001.
    let client = BridgeClient::load_from_path(&cfg_path).unwrap();
    let bad = client
        .call_raw_with_token("deadbeef-wrong-token", "tabs_list", json!({}))
        .expect("wrong-token response received");
    assert!(!bad.ok);
    assert_eq!(bad.error.unwrap().code, ERR_UNAUTHORIZED);

    // 2. Full stdio `aether --bridge <cfg_path> mcp-serve` roundtrip.
    let bin = env!("CARGO_BIN_EXE_aether");
    let mut child = Command::new(bin)
        .arg("--bridge")
        .arg(&cfg_path)
        .arg("mcp-serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aether --bridge mcp-serve");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut lines = stdout.lines();
    let mut send = |req: Value| -> Value {
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
        let line = lines.next().expect("response line").unwrap();
        serde_json::from_str(&line).unwrap()
    };

    let init = send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }));
    assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

    let list = send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 9);

    let tabs = send(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "aether_tabs_list", "arguments": {} }
    }));
    assert_eq!(tabs["result"]["structuredContent"][0]["id"], "tab-live-1");

    let shot = send(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": { "name": "aether_screenshot", "arguments": { "tab_id": "tab-live-1" } }
    }));
    assert_eq!(shot["result"]["structuredContent"]["format"], "png");

    let nav = send(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "aether_navigate",
            "arguments": { "tab_id": "tab-live-1", "url": "http://127.0.0.1:8080/home" }
        }
    }));
    assert_eq!(
        nav["result"]["structuredContent"]["url"],
        "http://127.0.0.1:8080/home"
    );

    let click = send(json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": { "name": "aether_click", "arguments": { "tab_id": "tab-live-1", "handle": "e1" } }
    }));
    assert_eq!(click["result"]["structuredContent"]["action"], "click");

    let typed = send(json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": {
            "name": "aether_type",
            "arguments": { "tab_id": "tab-live-1", "handle": "e2", "text": "hello world" }
        }
    }));
    assert_eq!(typed["result"]["structuredContent"]["text"], "hello world");

    let tidy = send(json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "tools/call",
        "params": { "name": "aether_tidy_tabs", "arguments": { "apply": true } }
    }));
    assert_eq!(tidy["result"]["structuredContent"]["applied"], true);

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());

    shutdown.store(true, Ordering::Release);
    wake_mock_bridge(&pipe_path);
    let _ = server.join();
    let _ = std::fs::remove_file(&cfg_path);
    #[cfg(not(target_os = "windows"))]
    let _ = std::fs::remove_file(&pipe_path);
}
