//! Self-Hosted Single-Binary Zero-Knowledge Sync v2 & SPAKE2 Pairing Server.
//!
//! Endpoints:
//! - `GET  /health`
//! - `POST /v2/pair/create`               (6-char Crockford Base32, 180s TTL, max 3 failed attempts)
//! - `POST /v2/pair/{room_id}/msg`        (1-RTT opaque SPAKE2 mailbox)
//! - `GET  /v2/pair/{room_id}/msg`
//! - `POST /v2/ns/{ns}/deltas`            (Bearer HMAC capability auth w/ `subtle::ConstantTimeEq`)
//! - `GET  /v2/ns/{ns}/deltas?since_seq=N`
//! - `PUT  /v2/ns/{ns}/checkpoint`        (ETag `If-Match` CAS compaction + delta pruning)
//! - `GET  /v2/ns/{ns}/checkpoint`
//! - `POST /v2/ns/{ns}/send-tab`          (Send-Tab continuity inbox)
//! - `GET  /v2/ns/{ns}/send-tab`

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex, RwLock};
use uuid::Uuid;

use aether_core::sync::{generate_pairing_code, validate_pairing_code};

type HmacSha256 = Hmac<Sha256>;

pub const DEFAULT_PAIR_TTL_SECS: u64 = 180;
pub const DEFAULT_PAIR_MAX_ATTEMPTS: u32 = 3;
pub const DEFAULT_MAX_PAIR_MSG_BYTES: usize = 16 * 1024;
pub const DEFAULT_MAX_DELTA_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_MAX_CHECKPOINT_BYTES: usize = 32 * 1024 * 1024;
pub const DEFAULT_MAX_SEND_TAB_BYTES: usize = 64 * 1024;
pub const DEFAULT_MAX_SEND_TAB_INBOX: usize = 100;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_HEADER_COUNT: usize = 64;
const MAX_PAIR_ROOM_MESSAGES: usize = 16;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Configuration for [`SyncServerState`] and [`spawn_server`].
#[derive(Debug, Clone)]
pub struct SyncServerConfig {
    pub bind_addr: SocketAddr,
    pub data_dir: PathBuf,
    pub pair_ttl_secs: u64,
    pub pair_max_attempts: u32,
    pub max_pair_msg_bytes: usize,
    pub max_delta_bytes: usize,
    pub max_checkpoint_bytes: usize,
    pub max_send_tab_bytes: usize,
    pub max_send_tab_inbox: usize,
    /// Optional closed-instance capability secret. When `Some`, every `/v2/ns/{ns}/*` request
    /// must present `Bearer <hex(HMAC-SHA256(secret, "aether-sync:v2:cap:" || ns))>`.
    pub capability_secret: Option<Vec<u8>>,
}

impl SyncServerConfig {
    pub fn new(bind_addr: SocketAddr, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            bind_addr,
            data_dir: data_dir.into(),
            pair_ttl_secs: DEFAULT_PAIR_TTL_SECS,
            pair_max_attempts: DEFAULT_PAIR_MAX_ATTEMPTS,
            max_pair_msg_bytes: DEFAULT_MAX_PAIR_MSG_BYTES,
            max_delta_bytes: DEFAULT_MAX_DELTA_BYTES,
            max_checkpoint_bytes: DEFAULT_MAX_CHECKPOINT_BYTES,
            max_send_tab_bytes: DEFAULT_MAX_SEND_TAB_BYTES,
            max_send_tab_inbox: DEFAULT_MAX_SEND_TAB_INBOX,
            capability_secret: None,
        }
    }
}

/// Derives a deterministic hex HMAC-SHA256 capability bearer token for closed-instance servers.
pub fn derive_capability_token(secret: &[u8], namespace_id: &str) -> String {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(secret).expect("HMAC-SHA256 accepts any key length");
    mac.update(b"aether-sync:v2:cap:");
    mac.update(namespace_id.as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

fn now_millis_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn validate_path_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg.len() <= 128
        && seg != "."
        && seg != ".."
        && seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn write_bytes_atomic_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("data"),
        Uuid::new_v4().simple()
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_bytes_atomic_sync(path, &bytes)
}

fn load_or_init_pepper(data_dir: &Path) -> std::io::Result<[u8; 32]> {
    let secret_path = data_dir.join("server.secret");
    if let Ok(raw) = fs::read(&secret_path) {
        if raw.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&raw);
            return Ok(key);
        }
    }
    let mut key = [0u8; 32];
    let mut rng_bytes = [0u8; 32];
    let u1 = Uuid::new_v4();
    let u2 = Uuid::new_v4();
    rng_bytes[..16].copy_from_slice(u1.as_bytes());
    rng_bytes[16..].copy_from_slice(u2.as_bytes());
    let digest = Sha256::digest(rng_bytes);
    key.copy_from_slice(&digest);
    write_bytes_atomic_sync(&secret_path, &key)?;
    Ok(key)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairingMessage {
    seq: u64,
    sender_role: String,
    payload_b64: String,
    created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairingRoomRecord {
    room_id: String,
    code_hmac: String,
    failed_attempts: u32,
    max_attempts: u32,
    created_at_ms: u64,
    expires_at_ms: u64,
    locked: bool,
    messages: Vec<PairingMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeltaMeta {
    seq: u64,
    sha256: String,
    bytes: usize,
    created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendTabRecord {
    seq: u64,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_device_id: Option<String>,
    payload: serde_json::Value,
    created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NamespaceMeta {
    namespace_id: String,
    auth_hmac: String,
    head_seq: u64,
    compacted_before_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint_etag: Option<String>,
    checkpoint_bytes: usize,
    send_tab_head_seq: u64,
    deltas: BTreeMap<u64, DeltaMeta>,
    send_tab_inbox: Vec<SendTabRecord>,
}

/// Shared, thread-safe server state backed atomically on `data_dir`.
pub struct SyncServerState {
    config: SyncServerConfig,
    pepper: [u8; 32],
    pair_lock: Mutex<()>,
    ns_locks: RwLock<HashMap<String, Arc<Mutex<()>>>>,
    clock_override: std::sync::atomic::AtomicU64,
}

impl SyncServerState {
    pub fn new(config: SyncServerConfig) -> std::io::Result<Arc<Self>> {
        fs::create_dir_all(config.data_dir.join("pairing"))?;
        fs::create_dir_all(config.data_dir.join("namespaces"))?;
        let pepper = load_or_init_pepper(&config.data_dir)?;
        Ok(Arc::new(Self {
            config,
            pepper,
            pair_lock: Mutex::new(()),
            ns_locks: RwLock::new(HashMap::new()),
            clock_override: std::sync::atomic::AtomicU64::new(0),
        }))
    }

    /// Overrides the server clock for deterministic TTL expiration tests (`0` restores real wall clock).
    pub fn set_test_clock_ms(&self, now_ms: u64) {
        self.clock_override
            .store(now_ms, std::sync::atomic::Ordering::SeqCst);
    }

    fn now_ms(&self) -> u64 {
        let ov = self
            .clock_override
            .load(std::sync::atomic::Ordering::SeqCst);
        if ov > 0 {
            ov
        } else {
            now_millis_epoch()
        }
    }

    fn hmac_hex(&self, msg: &[u8]) -> String {
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.pepper)
            .expect("HMAC-SHA256 accepts 32-byte key");
        mac.update(msg);
        hex_encode(&mac.finalize().into_bytes())
    }

    async fn ns_mutex(&self, ns: &str) -> Arc<Mutex<()>> {
        {
            let guard = self.ns_locks.read().await;
            if let Some(m) = guard.get(ns) {
                return Arc::clone(m);
            }
        }
        let mut guard = self.ns_locks.write().await;
        Arc::clone(
            guard
                .entry(ns.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    fn pairing_path(&self, room_id: &str) -> PathBuf {
        self.config
            .data_dir
            .join("pairing")
            .join(format!("{room_id}.json"))
    }

    fn ns_dir(&self, ns: &str) -> PathBuf {
        self.config.data_dir.join("namespaces").join(ns)
    }

    fn ns_meta_path(&self, ns: &str) -> PathBuf {
        self.ns_dir(ns).join("meta.json")
    }

    fn ns_delta_path(&self, ns: &str, seq: u64) -> PathBuf {
        self.ns_dir(ns)
            .join("deltas")
            .join(format!("{seq:012}.delta"))
    }

    fn ns_checkpoint_path(&self, ns: &str) -> PathBuf {
        self.ns_dir(ns).join("checkpoint.bin")
    }

    fn load_ns_meta(&self, ns: &str) -> Option<NamespaceMeta> {
        let raw = fs::read(self.ns_meta_path(ns)).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    fn save_ns_meta(&self, ns: &str, meta: &NamespaceMeta) -> Result<(), HttpResponse> {
        write_json_atomic(&self.ns_meta_path(ns), meta)
            .map_err(|e| json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("io error: {e}")))
    }

    fn authorize_ns(
        &self,
        ns: &str,
        bearer: &str,
        allow_create: bool,
    ) -> Result<NamespaceMeta, HttpResponse> {
        if let Some(ref cap_secret) = self.config.capability_secret {
            let expected = derive_capability_token(cap_secret, ns);
            if !ct_eq_bytes(bearer.as_bytes(), expected.as_bytes()) {
                return Err(json_error(
                    StatusCode::FORBIDDEN,
                    "invalid capability bearer token",
                ));
            }
        }

        let presented_mac =
            self.hmac_hex(format!("aether-sync:v2:bearer:{ns}:{bearer}").as_bytes());
        if let Some(meta) = self.load_ns_meta(ns) {
            if !ct_eq_bytes(presented_mac.as_bytes(), meta.auth_hmac.as_bytes()) {
                return Err(json_error(
                    StatusCode::FORBIDDEN,
                    "invalid bearer credential",
                ));
            }
            return Ok(meta);
        }

        if !allow_create {
            return Err(json_error(StatusCode::NOT_FOUND, "namespace not found"));
        }

        let meta = NamespaceMeta {
            namespace_id: ns.to_string(),
            auth_hmac: presented_mac,
            head_seq: 0,
            compacted_before_seq: 0,
            checkpoint_etag: None,
            checkpoint_bytes: 0,
            send_tab_head_seq: 0,
            deltas: BTreeMap::new(),
            send_tab_inbox: Vec::new(),
        };
        self.save_ns_meta(ns, &meta)?;
        Ok(meta)
    }
}

/// Handle to a running [`spawn_server`] instance (useful in tests & embeddings).
pub struct SyncServerHandle {
    local_addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    join: Option<tokio::task::JoinHandle<()>>,
}

impl SyncServerHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.local_addr)
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

impl Drop for SyncServerHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Spawns the sync server in the background on `config.bind_addr` (supports `127.0.0.1:0`).
pub async fn spawn_server(
    config: SyncServerConfig,
) -> Result<SyncServerHandle, Box<dyn std::error::Error>> {
    let bind_addr = config.bind_addr;
    let state = SyncServerState::new(config)?;
    let listener = TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    let join = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _)) => {
                            let st = Arc::clone(&state);
                            tokio::spawn(async move {
                                let _ = handle_connection(stream, st).await;
                            });
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });

    Ok(SyncServerHandle {
        local_addr,
        shutdown_tx: Some(shutdown_tx),
        join: Some(join),
    })
}

/// Runs the sync server foreground loop until error.
pub async fn run_server(config: SyncServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr = config.bind_addr;
    let state = SyncServerState::new(config)?;
    let listener = TcpListener::bind(bind_addr).await?;
    loop {
        let (stream, _) = listener.accept().await?;
        let st = Arc::clone(&state);
        tokio::spawn(async move {
            let _ = handle_connection(stream, st).await;
        });
    }
}

/// Spawns the server with access to the underlying [`SyncServerState`] (for clock tests, etc.).
pub async fn spawn_server_with_state(
    config: SyncServerConfig,
) -> Result<(SyncServerHandle, Arc<SyncServerState>), Box<dyn std::error::Error>> {
    let bind_addr = config.bind_addr;
    let state = SyncServerState::new(config)?;
    let state_ret = Arc::clone(&state);
    let listener = TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    let join = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _)) => {
                            let st = Arc::clone(&state);
                            tokio::spawn(async move {
                                let _ = handle_connection(stream, st).await;
                            });
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });

    Ok((
        SyncServerHandle {
            local_addr,
            shutdown_tx: Some(shutdown_tx),
            join: Some(join),
        },
        state_ret,
    ))
}

struct HttpResponse {
    status: StatusCode,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn json_resp(status: StatusCode, value: serde_json::Value) -> HttpResponse {
    let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
    HttpResponse {
        status,
        headers: vec![
            (
                "Content-Type".to_string(),
                "application/json; charset=utf-8".to_string(),
            ),
            ("Cache-Control".to_string(), "no-store".to_string()),
        ],
        body,
    }
}

fn json_error(status: StatusCode, msg: &str) -> HttpResponse {
    json_resp(status, serde_json::json!({ "error": msg }))
}

struct ParsedRequest {
    method: Method,
    path: String,
    query: HashMap<String, String>,
    headers: HeaderMap,
    body: Vec<u8>,
    keep_alive: bool,
}

fn parse_query_params(raw_query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn max_body_limit_for_route(config: &SyncServerConfig, method: &Method, path: &str) -> usize {
    if path.starts_with("/v2/pair/") || path == "/v2/pair/create" {
        config.max_pair_msg_bytes
    } else if path.ends_with("/checkpoint") && *method == Method::PUT {
        config.max_checkpoint_bytes
    } else if path.ends_with("/deltas") && *method == Method::POST {
        config.max_delta_bytes
    } else if path.ends_with("/send-tab") && *method == Method::POST {
        config.max_send_tab_bytes
    } else {
        64 * 1024
    }
}

async fn read_http_request<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    config: &SyncServerConfig,
) -> Result<Option<ParsedRequest>, HttpResponse> {
    let mut request_line = String::new();
    let read_res = tokio::time::timeout(IO_TIMEOUT, reader.read_line(&mut request_line))
        .await
        .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "request timeout"))?;
    match read_res {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(_) => return Ok(None),
    }

    if request_line.len() > MAX_HEADER_BYTES {
        return Err(json_error(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            "request line too large",
        ));
    }
    let trimmed_line = request_line.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed_line.split_whitespace();
    let method_str = parts
        .next()
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing HTTP method"))?;
    let target = parts
        .next()
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing request target"))?;
    let version = parts.next().unwrap_or("HTTP/1.1");

    let method = Method::from_bytes(method_str.as_bytes())
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid HTTP method"))?;

    let mut headers = HeaderMap::new();
    let mut header_bytes = request_line.len();
    let mut header_count = 0usize;
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(IO_TIMEOUT, reader.read_line(&mut line))
            .await
            .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "header timeout"))?
            .map_err(|_| json_error(StatusCode::BAD_REQUEST, "malformed headers"))?;
        if n == 0 {
            break;
        }
        header_bytes += n;
        header_count += 1;
        if header_bytes > MAX_HEADER_BYTES || header_count > MAX_HEADER_COUNT {
            return Err(json_error(
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "headers too large",
            ));
        }
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.is_empty() {
            break;
        }
        if let Some((k, v)) = clean.split_once(':') {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.trim().as_bytes()),
                HeaderValue::from_str(v.trim()),
            ) {
                headers.append(name, val);
            }
        }
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query_params(q)),
        None => (target.to_string(), HashMap::new()),
    };

    let content_length = headers
        .get(http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0);

    let max_body = max_body_limit_for_route(config, &method, &path);
    if content_length > max_body {
        return Err(json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload exceeds route size cap",
        ));
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        tokio::time::timeout(IO_TIMEOUT, reader.read_exact(&mut body))
            .await
            .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "body timeout"))?
            .map_err(|_| json_error(StatusCode::BAD_REQUEST, "truncated request body"))?;
    }

    let conn_hdr = headers
        .get(http::header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase());
    let keep_alive = if version == "HTTP/1.0" {
        conn_hdr.as_deref() == Some("keep-alive")
    } else {
        conn_hdr.as_deref() != Some("close")
    };

    Ok(Some(ParsedRequest {
        method,
        path,
        query,
        headers,
        body,
        keep_alive,
    }))
}

async fn write_http_response<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    resp: HttpResponse,
    keep_alive: bool,
) -> std::io::Result<()> {
    let reason = resp.status.canonical_reason().unwrap_or("OK");
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: {}\r\nX-Content-Type-Options: nosniff\r\n",
        resp.status.as_u16(),
        reason,
        resp.body.len(),
        if keep_alive { "keep-alive" } else { "close" }
    );
    for (k, v) in resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    if !resp.body.is_empty() {
        writer.write_all(&resp.body).await?;
    }
    writer.flush().await
}

async fn handle_connection(stream: TcpStream, state: Arc<SyncServerState>) -> std::io::Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    loop {
        match read_http_request(&mut reader, &state.config).await {
            Ok(Some(req)) => {
                let keep_alive = req.keep_alive;
                let resp = dispatch_request(req, &state).await;
                write_http_response(&mut write_half, resp, keep_alive).await?;
                if !keep_alive {
                    break;
                }
            }
            Ok(None) => break,
            Err(err_resp) => {
                write_http_response(&mut write_half, err_resp, false).await?;
                break;
            }
        }
    }
    Ok(())
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = raw.trim();
    if trimmed.len() < 8 || !trimmed[..7].eq_ignore_ascii_case("bearer ") {
        return None;
    }
    let tok = trimmed[7..].trim();
    if tok.is_empty() || tok.len() > 512 {
        None
    } else {
        Some(tok.to_string())
    }
}

async fn dispatch_request(req: ParsedRequest, state: &Arc<SyncServerState>) -> HttpResponse {
    if req.method == Method::GET && req.path == "/health" {
        return json_resp(
            StatusCode::OK,
            serde_json::json!({
                "status": "ok",
                "service": "aether-sync-server",
                "version": 2,
                "timestampMs": state.now_ms(),
            }),
        );
    }

    if req.method == Method::POST && req.path == "/v2/pair/create" {
        return handle_pair_create(req, state).await;
    }

    if let Some(rest) = req.path.strip_prefix("/v2/pair/") {
        if let Some(room_id) = rest.strip_suffix("/msg") {
            let room_id = room_id.to_string();
            if !validate_path_segment(&room_id) {
                return json_error(StatusCode::BAD_REQUEST, "invalid room_id");
            }
            return match req.method {
                Method::POST => handle_pair_post_msg(req, state, &room_id).await,
                Method::GET => handle_pair_get_msg(req, state, &room_id).await,
                _ => json_error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
            };
        }
    }

    if let Some(rest) = req.path.strip_prefix("/v2/ns/") {
        if let Some((ns, resource)) = rest.split_once('/') {
            let ns = ns.to_string();
            let resource = resource.to_string();
            if !validate_path_segment(&ns) {
                return json_error(StatusCode::BAD_REQUEST, "invalid namespace_id");
            }
            return match (resource.as_str(), req.method.clone()) {
                ("deltas", Method::POST) => handle_push_delta(req, state, &ns).await,
                ("deltas", Method::GET) => handle_pull_deltas(req, state, &ns).await,
                ("checkpoint", Method::PUT) => handle_put_checkpoint(req, state, &ns).await,
                ("checkpoint", Method::GET) => handle_get_checkpoint(req, state, &ns).await,
                ("send-tab", Method::POST) => handle_post_send_tab(req, state, &ns).await,
                ("send-tab", Method::GET) => handle_get_send_tab(req, state, &ns).await,
                ("deltas" | "checkpoint" | "send-tab", _) => {
                    json_error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed")
                }
                _ => json_error(StatusCode::NOT_FOUND, "not found"),
            };
        }
    }

    json_error(StatusCode::NOT_FOUND, "not found")
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairCreateBody {
    ttl_secs: Option<u64>,
    sender_role: Option<String>,
    role: Option<String>,
    payload_b64: Option<String>,
    message: Option<String>,
}

async fn handle_pair_create(req: ParsedRequest, state: &Arc<SyncServerState>) -> HttpResponse {
    let body: PairCreateBody = if req.body.is_empty() {
        PairCreateBody::default()
    } else {
        match serde_json::from_slice(&req.body) {
            Ok(b) => b,
            Err(_) => return json_error(StatusCode::BAD_REQUEST, "invalid JSON body"),
        }
    };

    let ttl_secs = body
        .ttl_secs
        .unwrap_or(state.config.pair_ttl_secs)
        .clamp(10, state.config.pair_ttl_secs);
    let now = state.now_ms();
    let expires_at_ms = now.saturating_add(ttl_secs.saturating_mul(1000));
    let room_id = Uuid::new_v4().simple().to_string();
    let pairing_code = generate_pairing_code();
    let code_hmac =
        state.hmac_hex(format!("aether-sync:v2:pair:{room_id}:{pairing_code}").as_bytes());

    let mut messages = Vec::new();
    if let Some(init_payload) = body.payload_b64.or(body.message) {
        if !init_payload.is_empty() {
            let role = body
                .sender_role
                .or(body.role)
                .unwrap_or_else(|| "initiator".to_string());
            messages.push(PairingMessage {
                seq: 1,
                sender_role: role.chars().take(32).collect(),
                payload_b64: init_payload,
                created_at_ms: now,
            });
        }
    }

    let record = PairingRoomRecord {
        room_id: room_id.clone(),
        code_hmac,
        failed_attempts: 0,
        max_attempts: state.config.pair_max_attempts,
        created_at_ms: now,
        expires_at_ms,
        locked: false,
        messages,
    };

    let _guard = state.pair_lock.lock().await;
    // Opportunistic expiry sweep
    if let Ok(entries) = fs::read_dir(state.config.data_dir.join("pairing")) {
        for entry in entries.flatten() {
            if let Ok(raw) = fs::read(entry.path()) {
                if let Ok(room) = serde_json::from_slice::<PairingRoomRecord>(&raw) {
                    if now > room.expires_at_ms {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    if let Err(err) = write_json_atomic(&state.pairing_path(&room_id), &record) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist pairing room: {err}"),
        );
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "roomId": room_id,
            "pairingCode": pairing_code,
            "ttlSecs": ttl_secs,
            "expiresAtMs": expires_at_ms,
            "maxAttempts": state.config.pair_max_attempts,
        }),
    )
}

fn verify_pair_room_and_code(
    state: &SyncServerState,
    room_id: &str,
    supplied_code: Option<&str>,
    now: u64,
) -> Result<PairingRoomRecord, HttpResponse> {
    let path = state.pairing_path(room_id);
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(_) => return Err(json_error(StatusCode::NOT_FOUND, "pairing room not found")),
    };
    let mut room: PairingRoomRecord = serde_json::from_slice(&raw)
        .map_err(|_| json_error(StatusCode::INTERNAL_SERVER_ERROR, "corrupt room record"))?;

    if now > room.expires_at_ms {
        let _ = fs::remove_file(&path);
        return Err(json_error(StatusCode::GONE, "pairing room expired"));
    }
    if room.locked || room.failed_attempts >= room.max_attempts {
        return Err(json_resp(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": "pairing room locked after max failed attempts",
                "attemptsRemaining": 0,
            }),
        ));
    }

    if let Some(code_raw) = supplied_code {
        let candidate_hmac = validate_pairing_code(code_raw)
            .ok()
            .map(|norm| state.hmac_hex(format!("aether-sync:v2:pair:{room_id}:{norm}").as_bytes()))
            .unwrap_or_default();

        if !ct_eq_bytes(candidate_hmac.as_bytes(), room.code_hmac.as_bytes()) {
            room.failed_attempts = room.failed_attempts.saturating_add(1);
            if room.failed_attempts >= room.max_attempts {
                room.locked = true;
                room.messages.clear();
                let _ = write_json_atomic(&path, &room);
                return Err(json_resp(
                    StatusCode::TOO_MANY_REQUESTS,
                    serde_json::json!({
                        "error": "pairing room locked after max failed attempts",
                        "attemptsRemaining": 0,
                    }),
                ));
            }
            let _ = write_json_atomic(&path, &room);
            let remaining = room.max_attempts.saturating_sub(room.failed_attempts);
            return Err(json_resp(
                StatusCode::FORBIDDEN,
                serde_json::json!({
                    "error": "invalid pairing code",
                    "attemptsRemaining": remaining,
                }),
            ));
        }
    }

    Ok(room)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairPostMsgBody {
    pairing_code: Option<String>,
    sender_role: Option<String>,
    role: Option<String>,
    payload_b64: Option<String>,
    message: Option<String>,
}

async fn handle_pair_post_msg(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    room_id: &str,
) -> HttpResponse {
    let body: PairPostMsgBody = match serde_json::from_slice(&req.body) {
        Ok(b) => b,
        Err(_) => return json_error(StatusCode::BAD_REQUEST, "invalid JSON body"),
    };
    let header_code = req
        .headers
        .get("x-pairing-code")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let supplied_code = header_code.or(body.pairing_code);
    let payload = body.payload_b64.or(body.message).unwrap_or_default();
    if payload.is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "missing opaque SPAKE2 payloadB64/message",
        );
    }

    let _guard = state.pair_lock.lock().await;
    let now = state.now_ms();
    let mut room = match verify_pair_room_and_code(state, room_id, supplied_code.as_deref(), now) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    if room.messages.len() >= MAX_PAIR_ROOM_MESSAGES {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "pairing mailbox full");
    }
    let next_seq = room.messages.last().map_or(1, |m| m.seq + 1);
    let role = body
        .sender_role
        .or(body.role)
        .unwrap_or_else(|| "peer".to_string());
    room.messages.push(PairingMessage {
        seq: next_seq,
        sender_role: role.chars().take(32).collect(),
        payload_b64: payload,
        created_at_ms: now,
    });
    if let Err(err) = write_json_atomic(&state.pairing_path(room_id), &room) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist pairing message: {err}"),
        );
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "roomId": room_id,
            "seq": next_seq,
            "expiresAtMs": room.expires_at_ms,
        }),
    )
}

async fn handle_pair_get_msg(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    room_id: &str,
) -> HttpResponse {
    let supplied_code = req
        .headers
        .get("x-pairing-code")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| req.query.get("code").cloned());
    let since_seq = req
        .query
        .get("since_seq")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let _guard = state.pair_lock.lock().await;
    let now = state.now_ms();
    let room = match verify_pair_room_and_code(state, room_id, supplied_code.as_deref(), now) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let filtered: Vec<&PairingMessage> =
        room.messages.iter().filter(|m| m.seq > since_seq).collect();
    json_resp(
        StatusCode::OK,
        serde_json::json!({
            "roomId": room_id,
            "expiresAtMs": room.expires_at_ms,
            "messages": filtered,
        }),
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonDeltaWrapper {
    payload_b64: String,
}

async fn handle_push_delta(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    if req.body.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "empty delta payload");
    }

    let is_json = req
        .headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));

    let delta_bytes = if is_json {
        let Ok(wrapper) = serde_json::from_slice::<JsonDeltaWrapper>(&req.body) else {
            return json_error(StatusCode::BAD_REQUEST, "invalid JSON delta wrapper");
        };
        let Ok(decoded) = B64.decode(wrapper.payload_b64.trim()) else {
            return json_error(StatusCode::BAD_REQUEST, "invalid base64 payloadB64");
        };
        if decoded.len() > state.config.max_delta_bytes {
            return json_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "decoded delta exceeds size cap",
            );
        }
        decoded
    } else {
        req.body
    };

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let mut meta = match state.authorize_ns(ns, &bearer, true) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let now = state.now_ms();
    meta.head_seq = meta.head_seq.saturating_add(1);
    let seq = meta.head_seq;
    let sha256_hex = hex_encode(&Sha256::digest(&delta_bytes));

    if let Err(err) = write_bytes_atomic_sync(&state.ns_delta_path(ns, seq), &delta_bytes) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist delta: {err}"),
        );
    }

    meta.deltas.insert(
        seq,
        DeltaMeta {
            seq,
            sha256: sha256_hex.clone(),
            bytes: delta_bytes.len(),
            created_at_ms: now,
        },
    );
    if let Err(resp) = state.save_ns_meta(ns, &meta) {
        return resp;
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "namespaceId": ns,
            "seq": seq,
            "bytes": delta_bytes.len(),
            "sha256": sha256_hex,
            "createdAtMs": now,
        }),
    )
}

async fn handle_pull_deltas(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    let since_seq = req
        .query
        .get("since_seq")
        .or_else(|| req.query.get("since"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let limit = req
        .query
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 500);

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let meta = match state.authorize_ns(ns, &bearer, false) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let mut deltas_out = Vec::new();
    for (&seq, dmeta) in meta.deltas.range((since_seq.saturating_add(1))..) {
        if deltas_out.len() >= limit {
            break;
        }
        if let Ok(bytes) = fs::read(state.ns_delta_path(ns, seq)) {
            deltas_out.push(serde_json::json!({
                "seq": dmeta.seq,
                "bytes": dmeta.bytes,
                "sha256": dmeta.sha256,
                "createdAtMs": dmeta.created_at_ms,
                "payloadB64": B64.encode(bytes),
            }));
        }
    }

    json_resp(
        StatusCode::OK,
        serde_json::json!({
            "namespaceId": ns,
            "sinceSeq": since_seq,
            "headSeq": meta.head_seq,
            "compactedBeforeSeq": meta.compacted_before_seq,
            "deltas": deltas_out,
        }),
    )
}

async fn handle_get_checkpoint(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let meta = match state.authorize_ns(ns, &bearer, false) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let Some(etag) = meta.checkpoint_etag else {
        return json_error(StatusCode::NOT_FOUND, "checkpoint not found");
    };
    let Ok(bytes) = fs::read(state.ns_checkpoint_path(ns)) else {
        return json_error(StatusCode::NOT_FOUND, "checkpoint not found");
    };

    HttpResponse {
        status: StatusCode::OK,
        headers: vec![
            (
                "Content-Type".to_string(),
                "application/octet-stream".to_string(),
            ),
            ("ETag".to_string(), etag),
            (
                "X-Checkpoint-Seq".to_string(),
                meta.compacted_before_seq.to_string(),
            ),
            ("Cache-Control".to_string(), "no-store".to_string()),
        ],
        body: bytes,
    }
}

async fn handle_put_checkpoint(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    if req.body.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "empty checkpoint payload");
    }

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let mut meta = match state.authorize_ns(ns, &bearer, true) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let if_match = req
        .headers
        .get(http::header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::trim);

    match &meta.checkpoint_etag {
        Some(current_etag) => {
            let matches =
                if_match.is_some_and(|hdr| ct_eq_bytes(hdr.as_bytes(), current_etag.as_bytes()));
            if !matches {
                let mut resp = json_resp(
                    StatusCode::PRECONDITION_FAILED,
                    serde_json::json!({
                        "error": "checkpoint ETag mismatch",
                        "currentEtag": current_etag,
                    }),
                );
                resp.headers
                    .push(("ETag".to_string(), current_etag.clone()));
                return resp;
            }
        }
        None => {
            if let Some(hdr) = if_match {
                if hdr != "*" {
                    return json_error(
                        StatusCode::PRECONDITION_FAILED,
                        "checkpoint does not exist yet",
                    );
                }
            }
        }
    }

    let through_seq = req
        .headers
        .get("x-compacted-through-seq")
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.query.get("through_seq").map(String::as_str))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(meta.head_seq)
        .min(meta.head_seq)
        .max(meta.compacted_before_seq);

    let now = state.now_ms();
    let digest_hex = hex_encode(&Sha256::digest(&req.body));
    let next_etag = format!("\"ckpt-{through_seq}-{now}-{}\"", &digest_hex[..16]);

    if let Err(err) = write_bytes_atomic_sync(&state.ns_checkpoint_path(ns), &req.body) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist checkpoint: {err}"),
        );
    }

    let prune_seqs: Vec<u64> = meta.deltas.range(..=through_seq).map(|(&k, _)| k).collect();
    for seq in &prune_seqs {
        let _ = fs::remove_file(state.ns_delta_path(ns, *seq));
        meta.deltas.remove(seq);
    }

    meta.checkpoint_etag = Some(next_etag.clone());
    meta.checkpoint_bytes = req.body.len();
    meta.compacted_before_seq = meta.compacted_before_seq.max(through_seq);

    if let Err(resp) = state.save_ns_meta(ns, &meta) {
        return resp;
    }

    let mut resp = json_resp(
        StatusCode::OK,
        serde_json::json!({
            "namespaceId": ns,
            "etag": next_etag,
            "compactedThroughSeq": through_seq,
            "prunedDeltas": prune_seqs.len(),
            "bytes": req.body.len(),
        }),
    );
    resp.headers.push(("ETag".to_string(), next_etag));
    resp
}

async fn handle_post_send_tab(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&req.body) else {
        return json_error(StatusCode::BAD_REQUEST, "invalid JSON send-tab payload");
    };

    let item_id = payload
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(128).collect::<String>())
        .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
    let target_device_id = payload
        .get("targetDeviceId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(128).collect::<String>());

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let mut meta = match state.authorize_ns(ns, &bearer, true) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let now = state.now_ms();
    meta.send_tab_head_seq = meta.send_tab_head_seq.saturating_add(1);
    let seq = meta.send_tab_head_seq;

    meta.send_tab_inbox.push(SendTabRecord {
        seq,
        id: item_id.clone(),
        target_device_id,
        payload,
        created_at_ms: now,
    });
    if meta.send_tab_inbox.len() > state.config.max_send_tab_inbox {
        let excess = meta.send_tab_inbox.len() - state.config.max_send_tab_inbox;
        meta.send_tab_inbox.drain(0..excess);
    }

    if let Err(resp) = state.save_ns_meta(ns, &meta) {
        return resp;
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "namespaceId": ns,
            "id": item_id,
            "seq": seq,
            "createdAtMs": now,
        }),
    )
}

async fn handle_get_send_tab(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    let since_seq = req
        .query
        .get("since_seq")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let target_device = req
        .query
        .get("target_device_id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let consume = req.query.get("consume").is_some_and(|v| v == "true");

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let mut meta = match state.authorize_ns(ns, &bearer, false) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let matched: Vec<SendTabRecord> = meta
        .send_tab_inbox
        .iter()
        .filter(|item| {
            item.seq > since_seq
                && match (&target_device, &item.target_device_id) {
                    (Some(want), Some(actual)) => want == actual,
                    _ => true,
                }
        })
        .cloned()
        .collect();

    if consume && !matched.is_empty() {
        let max_seq = matched.last().map_or(0, |m| m.seq);
        meta.send_tab_inbox.retain(|item| {
            let matches_target = match (&target_device, &item.target_device_id) {
                (Some(want), Some(actual)) => want == actual,
                _ => true,
            };
            !(item.seq <= max_seq && matches_target)
        });
        if let Err(resp) = state.save_ns_meta(ns, &meta) {
            return resp;
        }
    }

    json_resp(
        StatusCode::OK,
        serde_json::json!({
            "namespaceId": ns,
            "headSeq": meta.send_tab_head_seq,
            "items": matched,
        }),
    )
}
