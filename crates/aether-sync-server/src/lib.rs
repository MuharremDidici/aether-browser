//! Self-Hosted Single-Binary Zero-Knowledge Sync v2 & scrypt + AES-256-GCM Pairing Code-Room Relay Server.
//!
//! Endpoints:
//! - `GET  /health`
//! - `POST /v2/pair/create`               (opaque CSPRNG roomToken, 180s TTL, max 3 failed attempts)
//! - `POST /v2/pair/{room_id}/msg`        (opaque X25519 E2EE pairing mailbox, `X-Pairing-Token`)
//! - `GET  /v2/pair/{room_id}/msg`
//! - `DELETE /v2/pair/{room_id}`          (consume/delete pairing room, `X-Pairing-Token`)
//! - `POST /v2/ns/{ns}/deltas`            (Bearer HMAC capability auth w/ `subtle::ConstantTimeEq`)
//! - `GET  /v2/ns/{ns}/deltas?since_seq=N`
//! - `PUT  /v2/ns/{ns}/checkpoint`        (ETag `If-Match` CAS compaction + delta pruning)
//! - `GET  /v2/ns/{ns}/checkpoint`
//! - `POST /v2/ns/{ns}/send-tab`          (Send-Tab continuity inbox)
//! - `GET  /v2/ns/{ns}/send-tab`

mod handlers;
mod http_proto;
mod namespace;
mod pairing;
mod rate_limit;
mod storage;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use aether_core::sync::zeroize_sync_bytes;
use hmac::{Hmac, Mac};
use http::StatusCode;
use sha2::Sha256;
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Mutex, RwLock, Semaphore};

use handlers::{handle_connection, send_503_and_drop};
pub use http_proto::parse_http_head_for_fuzz;
use http_proto::{json_error, HttpResponse};
use rate_limit::{check_ip_rate_limit_table, try_acquire_ip_conn};
use storage::{
    ct_eq_bytes, hex_encode, load_or_init_pepper, now_millis_epoch, validate_path_segment,
    write_json_atomic, NamespaceMeta,
};

type HmacSha256 = Hmac<Sha256>;

pub const DEFAULT_PAIR_TTL_SECS: u64 = 180;
pub const DEFAULT_PAIR_MAX_ATTEMPTS: u32 = 3;
pub const DEFAULT_MAX_PAIR_MSG_BYTES: usize = 16 * 1024;
pub const DEFAULT_MAX_ACTIVE_PAIR_ROOMS: usize = 1000;
pub const DEFAULT_PAIR_CREATE_PER_IP_LIMIT: usize = 20;
pub const DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS: u64 = 60;
pub const DEFAULT_PAIR_OPS_PER_IP_LIMIT: usize = 60;
pub const DEFAULT_PAIR_OPS_RATE_WINDOW_SECS: u64 = 60;
pub const DEFAULT_MAX_DELTA_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_MAX_CHECKPOINT_BYTES: usize = 32 * 1024 * 1024;
pub const DEFAULT_MAX_PULL_RAW_BYTES: usize = 8 * 1024 * 1024;
pub const DEFAULT_MAX_OPEN_NAMESPACES: usize = 1000;
pub const DEFAULT_OPEN_NAMESPACE_IDLE_TTL_SECS: u64 = 30 * 24 * 60 * 60;
const OPEN_NAMESPACE_EVICT_BATCH: usize = 16;
const NAMESPACE_TOUCH_INTERVAL_MS: u64 = 60 * 60 * 1000;
pub const DEFAULT_MAX_NS_DELTAS: usize = 10_000;
pub const DEFAULT_MAX_NS_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_NS_RATE_PER_IP_LIMIT: usize = 300;
pub const DEFAULT_NS_RATE_WINDOW_SECS: u64 = 60;
pub const DEFAULT_MAX_SEND_TAB_BYTES: usize = 64 * 1024;
pub const DEFAULT_MAX_SEND_TAB_INBOX: usize = 100;
pub const MAX_CONCURRENT_CONNECTIONS: usize = 256;
pub const DEFAULT_MAX_CONNS_PER_IP: usize = 32;

/// Configuration for [`SyncServerState`] and [`spawn_server`].
#[derive(Debug, Clone)]
pub struct SyncServerConfig {
    pub bind_addr: SocketAddr,
    pub data_dir: PathBuf,
    pub pair_ttl_secs: u64,
    pub pair_max_attempts: u32,
    pub max_pair_msg_bytes: usize,
    pub max_active_pair_rooms: usize,
    pub pair_create_per_ip_limit: usize,
    pub pair_create_rate_window_secs: u64,
    pub pair_ops_per_ip_limit: usize,
    pub pair_ops_rate_window_secs: u64,
    pub max_delta_bytes: usize,
    pub max_checkpoint_bytes: usize,
    pub max_pull_raw_bytes: usize,
    pub max_open_namespaces: usize,
    pub open_namespace_idle_ttl_secs: u64,
    pub max_ns_deltas: usize,
    pub max_ns_bytes: usize,
    pub ns_rate_per_ip_limit: usize,
    pub ns_rate_window_secs: u64,
    pub max_send_tab_bytes: usize,
    pub max_send_tab_inbox: usize,
    pub max_conns_per_ip: usize,
    /// Opt-in list of reverse-proxy IPs allowed to supply `CF-Connecting-IP`, `X-Forwarded-For`,
    /// or `X-Real-IP` for per-IP rate limiting. Empty by default (strictly uses TCP `peer_ip`).
    pub trusted_proxies: Vec<IpAddr>,
    /// Optional closed-instance capability secret. When `Some`, every `/v2/ns/{ns}/*` request
    /// must present `Bearer <hex(HMAC-SHA256(secret, "aether-sync:v2:cap:" || ns))>`.
    pub capability_secret: Option<Vec<u8>>,
}

impl Drop for SyncServerConfig {
    fn drop(&mut self) {
        if let Some(ref mut secret) = self.capability_secret {
            zeroize_sync_bytes(secret);
        }
    }
}

impl SyncServerConfig {
    pub fn new(bind_addr: SocketAddr, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            bind_addr,
            data_dir: data_dir.into(),
            pair_ttl_secs: DEFAULT_PAIR_TTL_SECS,
            pair_max_attempts: DEFAULT_PAIR_MAX_ATTEMPTS,
            max_pair_msg_bytes: DEFAULT_MAX_PAIR_MSG_BYTES,
            max_active_pair_rooms: DEFAULT_MAX_ACTIVE_PAIR_ROOMS,
            pair_create_per_ip_limit: DEFAULT_PAIR_CREATE_PER_IP_LIMIT,
            pair_create_rate_window_secs: DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
            pair_ops_per_ip_limit: DEFAULT_PAIR_OPS_PER_IP_LIMIT,
            pair_ops_rate_window_secs: DEFAULT_PAIR_OPS_RATE_WINDOW_SECS,
            max_delta_bytes: DEFAULT_MAX_DELTA_BYTES,
            max_checkpoint_bytes: DEFAULT_MAX_CHECKPOINT_BYTES,
            max_pull_raw_bytes: DEFAULT_MAX_PULL_RAW_BYTES,
            max_open_namespaces: DEFAULT_MAX_OPEN_NAMESPACES,
            open_namespace_idle_ttl_secs: DEFAULT_OPEN_NAMESPACE_IDLE_TTL_SECS,
            max_ns_deltas: DEFAULT_MAX_NS_DELTAS,
            max_ns_bytes: DEFAULT_MAX_NS_BYTES,
            ns_rate_per_ip_limit: DEFAULT_NS_RATE_PER_IP_LIMIT,
            ns_rate_window_secs: DEFAULT_NS_RATE_WINDOW_SECS,
            max_send_tab_bytes: DEFAULT_MAX_SEND_TAB_BYTES,
            max_send_tab_inbox: DEFAULT_MAX_SEND_TAB_INBOX,
            max_conns_per_ip: DEFAULT_MAX_CONNS_PER_IP,
            trusted_proxies: Vec::new(),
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

pub(crate) enum PairRoomLookup {
    Missing,
    Expired,
    Active,
}

struct EvictionGuard<'a>(&'a AtomicBool);
impl Drop for EvictionGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn meta_last_active_ms(meta: &NamespaceMeta, meta_path: &Path) -> u64 {
    if meta.updated_at_ms > 0 {
        meta.updated_at_ms
    } else {
        fs::metadata(meta_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Shared, thread-safe server state backed atomically on `data_dir`.
pub struct SyncServerState {
    config: SyncServerConfig,
    pepper: [u8; 32],
    pair_rooms: std::sync::Mutex<HashMap<String, u64>>,
    pair_room_locks: RwLock<HashMap<String, Arc<Mutex<()>>>>,
    pair_rate_buckets: std::sync::Mutex<HashMap<IpAddr, (u64, usize)>>,
    pair_ops_rate_buckets: std::sync::Mutex<HashMap<IpAddr, (u64, usize)>>,
    ns_rate_buckets: std::sync::Mutex<HashMap<IpAddr, (u64, usize)>>,
    ns_locks: RwLock<HashMap<String, Arc<Mutex<()>>>>,
    ns_create_lock: std::sync::Mutex<()>,
    eviction_in_progress: AtomicBool,
    open_ns_count: AtomicUsize,
    clock_override: std::sync::atomic::AtomicU64,
}

impl Drop for SyncServerState {
    fn drop(&mut self) {
        zeroize_sync_bytes(&mut self.pepper);
    }
}

impl SyncServerState {
    pub fn new(config: SyncServerConfig) -> std::io::Result<Arc<Self>> {
        let pair_dir = config.data_dir.join("pairing");
        let ns_dir = config.data_dir.join("namespaces");
        fs::create_dir_all(&pair_dir)?;
        fs::create_dir_all(&ns_dir)?;
        let pepper = load_or_init_pepper(&config.data_dir)?;

        // Seed in-memory active pairing room expiries and open namespace count once at startup.
        let now = now_millis_epoch();
        let mut initial_rooms = HashMap::new();
        if let Ok(entries) = fs::read_dir(&pair_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(raw) = fs::read(&p) {
                    if let Ok(room) = serde_json::from_slice::<storage::PairingRoomRecord>(&raw) {
                        if now > room.expires_at_ms {
                            let _ = fs::remove_file(&p);
                        } else {
                            initial_rooms.insert(room.room_id, room.expires_at_ms);
                        }
                    } else {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
        let mut initial_ns_count = 0usize;
        if let Ok(entries) = fs::read_dir(&ns_dir) {
            for entry in entries.flatten() {
                if entry.path().join("meta.json").is_file() {
                    initial_ns_count = initial_ns_count.saturating_add(1);
                }
            }
        }

        Ok(Arc::new(Self {
            config,
            pepper,
            pair_rooms: std::sync::Mutex::new(initial_rooms),
            pair_room_locks: RwLock::new(HashMap::new()),
            pair_rate_buckets: std::sync::Mutex::new(HashMap::new()),
            pair_ops_rate_buckets: std::sync::Mutex::new(HashMap::new()),
            ns_rate_buckets: std::sync::Mutex::new(HashMap::new()),
            ns_locks: RwLock::new(HashMap::new()),
            ns_create_lock: std::sync::Mutex::new(()),
            eviction_in_progress: AtomicBool::new(false),
            open_ns_count: AtomicUsize::new(initial_ns_count),
            clock_override: std::sync::atomic::AtomicU64::new(0),
        }))
    }

    pub(crate) fn check_pair_create_ip_rate_limit(
        &self,
        client_ip: IpAddr,
        now_ms: u64,
    ) -> Result<(), u64> {
        check_ip_rate_limit_table(
            &self.pair_rate_buckets,
            client_ip,
            now_ms,
            self.config.pair_create_rate_window_secs,
            self.config.pair_create_per_ip_limit,
        )
    }

    pub(crate) fn check_pair_ops_ip_rate_limit(
        &self,
        client_ip: IpAddr,
        now_ms: u64,
    ) -> Result<(), u64> {
        check_ip_rate_limit_table(
            &self.pair_ops_rate_buckets,
            client_ip,
            now_ms,
            self.config.pair_ops_rate_window_secs,
            self.config.pair_ops_per_ip_limit,
        )
    }

    pub(crate) fn check_ns_ip_rate_limit(&self, client_ip: IpAddr, now_ms: u64) -> Result<(), u64> {
        check_ip_rate_limit_table(
            &self.ns_rate_buckets,
            client_ip,
            now_ms,
            self.config.ns_rate_window_secs,
            self.config.ns_rate_per_ip_limit,
        )
    }

    pub(crate) fn try_reserve_pair_room(
        &self,
        room_id: String,
        expires_at_ms: u64,
        max_active: usize,
        now_ms: u64,
    ) -> Result<Vec<String>, ()> {
        let mut rooms = self.pair_rooms.lock().unwrap_or_else(|e| e.into_inner());
        let mut expired = Vec::new();
        rooms.retain(|id, &mut exp| {
            if now_ms > exp {
                expired.push(id.clone());
                false
            } else {
                true
            }
        });
        if rooms.len() >= max_active {
            return Err(());
        }
        rooms.insert(room_id, expires_at_ms);
        Ok(expired)
    }

    pub(crate) fn lookup_pair_room(&self, room_id: &str, now_ms: u64) -> PairRoomLookup {
        let mut rooms = self.pair_rooms.lock().unwrap_or_else(|e| e.into_inner());
        match rooms.get(room_id).copied() {
            None => PairRoomLookup::Missing,
            Some(exp) if now_ms > exp => {
                rooms.remove(room_id);
                PairRoomLookup::Expired
            }
            Some(_) => PairRoomLookup::Active,
        }
    }

    pub(crate) fn track_pair_room_removed(&self, room_id: &str) {
        let mut rooms = self.pair_rooms.lock().unwrap_or_else(|e| e.into_inner());
        rooms.remove(room_id);
    }

    pub(crate) async fn pair_room_mutex(&self, room_id: &str) -> Arc<Mutex<()>> {
        {
            let guard = self.pair_room_locks.read().await;
            if let Some(m) = guard.get(room_id) {
                return Arc::clone(m);
            }
        }
        let mut guard = self.pair_room_locks.write().await;
        if guard.len() >= 64 {
            guard.retain(|_, v| Arc::strong_count(v) > 1);
        }
        Arc::clone(
            guard
                .entry(room_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// Overrides the server clock for deterministic TTL expiration tests (`0` restores real wall clock).
    pub fn set_test_clock_ms(&self, now_ms: u64) {
        self.clock_override
            .store(now_ms, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn now_ms(&self) -> u64 {
        let ov = self
            .clock_override
            .load(std::sync::atomic::Ordering::SeqCst);
        if ov > 0 {
            ov
        } else {
            now_millis_epoch()
        }
    }

    pub(crate) fn hmac_hex(&self, msg: &[u8]) -> String {
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.pepper)
            .expect("HMAC-SHA256 accepts 32-byte key");
        mac.update(msg);
        hex_encode(&mac.finalize().into_bytes())
    }

    pub(crate) async fn ns_mutex(&self, ns: &str) -> Arc<Mutex<()>> {
        {
            let guard = self.ns_locks.read().await;
            if let Some(m) = guard.get(ns) {
                return Arc::clone(m);
            }
        }
        let mut guard = self.ns_locks.write().await;
        // Evict idle namespace locks whenever map grows to bound memory under unique-ns flooding.
        if guard.len() >= 64 {
            guard.retain(|_, v| Arc::strong_count(v) > 1);
        }
        Arc::clone(
            guard
                .entry(ns.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    pub async fn gc_idle_ns_locks(&self) -> usize {
        let mut guard = self.ns_locks.write().await;
        let before = guard.len();
        guard.retain(|_, v| Arc::strong_count(v) > 1);
        before.saturating_sub(guard.len())
    }

    pub async fn ns_locks_len(&self) -> usize {
        self.ns_locks.read().await.len()
    }

    pub(crate) fn pairing_path(&self, room_id: &str) -> PathBuf {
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

    pub(crate) fn ns_send_tab_path(&self, ns: &str) -> PathBuf {
        self.ns_dir(ns).join("send_tab_inbox.json")
    }

    pub(crate) fn ns_delta_path(&self, ns: &str, seq: u64) -> PathBuf {
        self.ns_dir(ns)
            .join("deltas")
            .join(format!("{seq:012}.delta"))
    }

    pub(crate) fn ns_checkpoint_path(&self, ns: &str) -> PathBuf {
        self.ns_dir(ns).join("checkpoint.bin")
    }

    fn load_ns_meta(&self, ns: &str) -> Option<NamespaceMeta> {
        let raw = fs::read(self.ns_meta_path(ns)).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    pub(crate) fn save_ns_meta(&self, ns: &str, meta: &NamespaceMeta) -> Result<(), HttpResponse> {
        write_json_atomic(&self.ns_meta_path(ns), meta)
            .map_err(|e| json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("io error: {e}")))
    }

    /// Read-only authorization check executed BEFORE buffering potentially large (4–32 MiB) request bodies.
    /// Does not create new namespaces or insert entries into `ns_locks` on unauthorized/missing probes.
    pub(crate) async fn pre_authorize_ns(
        &self,
        ns: &str,
        bearer: &str,
        allow_create: bool,
    ) -> Result<Option<NamespaceMeta>, HttpResponse> {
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
        let existing_lock = { self.ns_locks.read().await.get(ns).cloned() };
        let meta_path = self.ns_meta_path(ns);
        let load_meta_async = move || async move {
            tokio::task::spawn_blocking(move || {
                let raw = fs::read(meta_path).ok()?;
                serde_json::from_slice::<NamespaceMeta>(&raw).ok()
            })
            .await
            .ok()
            .flatten()
        };
        let meta = if let Some(lock) = existing_lock {
            let _guard = lock.lock().await;
            load_meta_async().await
        } else {
            load_meta_async().await
        };

        if let Some(meta) = meta {
            if !ct_eq_bytes(presented_mac.as_bytes(), meta.auth_hmac.as_bytes()) {
                return Err(json_error(
                    StatusCode::FORBIDDEN,
                    "invalid bearer credential",
                ));
            }
            return Ok(Some(meta));
        }

        if !allow_create {
            return Err(json_error(StatusCode::NOT_FOUND, "namespace not found"));
        }

        Ok(None)
    }

    fn create_new_ns_meta_locked(
        &self,
        ns: &str,
        presented_mac: String,
        now: u64,
    ) -> Result<NamespaceMeta, HttpResponse> {
        let meta = NamespaceMeta {
            namespace_id: ns.to_string(),
            auth_hmac: presented_mac,
            head_seq: 0,
            compacted_before_seq: 0,
            checkpoint_etag: None,
            checkpoint_bytes: 0,
            send_tab_head_seq: 0,
            updated_at_ms: now,
            deltas: BTreeMap::new(),
            send_tab_inbox: Vec::new(),
        };
        self.save_ns_meta(ns, &meta)?;
        self.open_ns_count.fetch_add(1, Ordering::AcqRel);
        Ok(meta)
    }

    pub(crate) fn authorize_ns(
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
        let now = self.now_ms();
        if let Some(mut meta) = self.load_ns_meta(ns) {
            if !ct_eq_bytes(presented_mac.as_bytes(), meta.auth_hmac.as_bytes()) {
                return Err(json_error(
                    StatusCode::FORBIDDEN,
                    "invalid bearer credential",
                ));
            }
            if meta.updated_at_ms == 0
                || now.saturating_sub(meta.updated_at_ms) >= NAMESPACE_TOUCH_INTERVAL_MS
            {
                meta.updated_at_ms = now;
                let _ = self.save_ns_meta(ns, &meta);
            }
            return Ok(meta);
        }

        if !allow_create {
            return Err(json_error(StatusCode::NOT_FOUND, "namespace not found"));
        }

        // Hold `ns_create_lock` only for the fast check/insert, never across full dir scans.
        let needs_evict = {
            let _create_guard = self
                .ns_create_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(meta) = self.load_ns_meta(ns) {
                if !ct_eq_bytes(presented_mac.as_bytes(), meta.auth_hmac.as_bytes()) {
                    return Err(json_error(
                        StatusCode::FORBIDDEN,
                        "invalid bearer credential",
                    ));
                }
                return Ok(meta);
            }
            if self.config.capability_secret.is_none()
                && self.open_ns_count.load(Ordering::Acquire) >= self.config.max_open_namespaces
            {
                true
            } else {
                return self.create_new_ns_meta_locked(ns, presented_mac, now);
            }
        };

        if needs_evict {
            let _ = self.evict_idle_open_namespaces(now, OPEN_NAMESPACE_EVICT_BATCH);
        }

        let _create_guard = self
            .ns_create_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(meta) = self.load_ns_meta(ns) {
            if !ct_eq_bytes(presented_mac.as_bytes(), meta.auth_hmac.as_bytes()) {
                return Err(json_error(
                    StatusCode::FORBIDDEN,
                    "invalid bearer credential",
                ));
            }
            return Ok(meta);
        }
        if self.config.capability_secret.is_none()
            && self.open_ns_count.load(Ordering::Acquire) >= self.config.max_open_namespaces
        {
            return Err(json_error(
                StatusCode::TOO_MANY_REQUESTS,
                "open namespace limit reached; configure AETHER_SYNC_CAPABILITY_SECRET",
            ));
        }
        self.create_new_ns_meta_locked(ns, presented_mac, now)
    }

    /// Evicts abandoned open-mode namespaces whose last activity is older than
    /// `open_namespace_idle_ttl_secs` without holding `ns_create_lock` across directory scans.
    fn evict_idle_open_namespaces(&self, now_ms: u64, max_to_evict: usize) -> usize {
        if self
            .eviction_in_progress
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return 0;
        }
        let _evict_guard = EvictionGuard(&self.eviction_in_progress);

        let idle_ttl_ms = self
            .config
            .open_namespace_idle_ttl_secs
            .max(1)
            .saturating_mul(1000);
        let cutoff_ms = now_ms.saturating_sub(idle_ttl_ms);
        let ns_root = self.config.data_dir.join("namespaces");
        let Ok(entries) = fs::read_dir(&ns_root) else {
            return 0;
        };

        let mut candidates: Vec<(u64, String, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let dir = entry.path();
            let meta_path = dir.join("meta.json");
            if !meta_path.is_file() {
                continue;
            }
            let Some(ns_id) = dir.file_name().and_then(|n| n.to_str()).map(String::from) else {
                continue;
            };
            if !validate_path_segment(&ns_id) {
                continue;
            }
            let Ok(raw) = fs::read(&meta_path) else {
                continue;
            };
            let Ok(meta) = serde_json::from_slice::<NamespaceMeta>(&raw) else {
                continue;
            };
            let last_active_ms = meta_last_active_ms(&meta, &meta_path);
            if last_active_ms <= cutoff_ms {
                candidates.push((last_active_ms, ns_id, dir));
            }
        }
        candidates.sort_by_key(|(ts, _, _)| *ts);

        let mut evicted = 0usize;
        for (_, ns_id, dir) in candidates {
            if evicted >= max_to_evict {
                break;
            }
            // Skip any namespace that may currently be locked by an in-flight request.
            let active_lock = match self.ns_locks.try_read() {
                Ok(guard) => guard.get(&ns_id).cloned(),
                Err(_) => continue,
            };
            let held_guard = match active_lock.as_ref() {
                Some(m) => match m.try_lock() {
                    Ok(g) => Some(g),
                    Err(_) => continue,
                },
                None => None,
            };
            // Re-verify meta freshness consistently (including mtime fallback when updated_at_ms == 0).
            let meta_path = dir.join("meta.json");
            if let Some(meta) = self.load_ns_meta(&ns_id) {
                if meta_last_active_ms(&meta, &meta_path) > cutoff_ms {
                    drop(held_guard);
                    continue;
                }
            }
            if fs::remove_dir_all(&dir).is_ok() {
                evicted += 1;
                let mut cur = self.open_ns_count.load(Ordering::Acquire);
                while cur > 0 {
                    match self.open_ns_count.compare_exchange_weak(
                        cur,
                        cur - 1,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    ) {
                        Ok(_) => break,
                        Err(actual) => cur = actual,
                    }
                }
            }
            drop(held_guard);
        }
        evicted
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
    let (handle, _) = spawn_server_with_state(config).await?;
    Ok(handle)
}

/// Runs the sync server foreground loop until error.
pub async fn run_server(config: SyncServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr = config.bind_addr;
    let state = SyncServerState::new(config)?;
    let listener = TcpListener::bind(bind_addr).await?;
    let conn_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));
    let conns_by_ip = Arc::new(std::sync::Mutex::new(HashMap::<IpAddr, usize>::new()));
    loop {
        let (stream, peer_addr) = listener.accept().await?;
        let Ok(permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
            tokio::spawn(send_503_and_drop(stream, "server connection limit reached"));
            continue;
        };
        let Some(ip_guard) =
            try_acquire_ip_conn(&conns_by_ip, peer_addr.ip(), state.config.max_conns_per_ip)
        else {
            drop(permit);
            tokio::spawn(send_503_and_drop(stream, "per-IP connection limit reached"));
            continue;
        };
        let st = Arc::clone(&state);
        tokio::spawn(async move {
            let _permit = permit;
            let _ip_guard = ip_guard;
            let _ = handle_connection(stream, peer_addr.ip(), st).await;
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
    let conn_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));
    let conns_by_ip = Arc::new(std::sync::Mutex::new(HashMap::<IpAddr, usize>::new()));

    let join = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, peer_addr)) => {
                            let Ok(permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
                                tokio::spawn(send_503_and_drop(stream, "server connection limit reached"));
                                continue;
                            };
                            let Some(ip_guard) = try_acquire_ip_conn(
                                &conns_by_ip,
                                peer_addr.ip(),
                                state.config.max_conns_per_ip,
                            ) else {
                                drop(permit);
                                tokio::spawn(send_503_and_drop(stream, "per-IP connection limit reached"));
                                continue;
                            };
                            let st = Arc::clone(&state);
                            tokio::spawn(async move {
                                let _permit = permit;
                                let _ip_guard = ip_guard;
                                let _ = handle_connection(stream, peer_addr.ip(), st).await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_mode_evicts_idle_namespaces_instead_of_wedging() {
        let dir = std::env::temp_dir().join(format!(
            "aether-sync-srv-evict-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
        cfg.max_open_namespaces = 2;
        cfg.open_namespace_idle_ttl_secs = 60;
        let state = SyncServerState::new(cfg).unwrap();

        state.set_test_clock_ms(1_000_000);
        assert!(state.authorize_ns("ns_alpha", "tok-a", true).is_ok());
        assert!(state.authorize_ns("ns_beta", "tok-b", true).is_ok());
        // Still fresh -> 3rd namespace hits 429.
        assert_eq!(
            state
                .authorize_ns("ns_gamma", "tok-c", true)
                .unwrap_err()
                .status,
            StatusCode::TOO_MANY_REQUESTS
        );
        // Advance clock past idle TTL (60s) -> idle namespaces evicted, 3rd succeeds!
        state.set_test_clock_ms(1_061_000);
        assert!(state.authorize_ns("ns_gamma", "tok-c", true).is_ok());
        assert!(state.authorize_ns("ns_alpha", "tok-a", false).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn evict_preserves_legacy_zero_updated_at_namespace_with_fresh_mtime() {
        let dir = std::env::temp_dir().join(format!(
            "aether-sync-srv-mtime-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
        cfg.max_open_namespaces = 1;
        cfg.open_namespace_idle_ttl_secs = 60;
        let state = SyncServerState::new(cfg).unwrap();

        let now = now_millis_epoch();
        state.set_test_clock_ms(now);
        let mut meta = state.authorize_ns("ns_legacy", "tok-l", true).unwrap();
        meta.updated_at_ms = 0;
        state.save_ns_meta("ns_legacy", &meta).unwrap();

        // Fresh file mtime must prevent eviction even when updated_at_ms == 0.
        assert_eq!(state.evict_idle_open_namespaces(now, 4), 0);
        assert!(state.ns_meta_path("ns_legacy").is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pair_ops_rate_limit_is_isolated_from_create_and_ns_limits() {
        let dir = std::env::temp_dir().join(format!(
            "aether-sync-srv-pair-rl-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
        cfg.pair_ops_per_ip_limit = 2;
        cfg.pair_create_per_ip_limit = 2;
        cfg.ns_rate_per_ip_limit = 2;
        let state = SyncServerState::new(cfg).unwrap();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();

        assert!(state.check_pair_ops_ip_rate_limit(ip, 10_000).is_ok());
        assert!(state.check_pair_ops_ip_rate_limit(ip, 10_001).is_ok());
        assert!(state.check_pair_ops_ip_rate_limit(ip, 10_002).is_err());
        assert!(state.check_pair_create_ip_rate_limit(ip, 10_002).is_ok());
        assert!(state.check_ns_ip_rate_limit(ip, 10_002).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }
}
