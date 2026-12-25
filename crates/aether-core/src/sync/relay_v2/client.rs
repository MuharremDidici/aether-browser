//! HTTP client and Send-Tab AEAD helpers for Sync v2 relay servers.

use std::io::Read;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use super::super::crypto::derive_sync_format_key;
use super::super::delta_v2::SendTabPayload;
use super::super::sanitize::is_safe_synced_url;
use super::super::{MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_NONCE_LEN};
use super::{
    validate_relay_segment, validate_relay_url, validate_relay_url_syntax, PinnedRelayResolver,
    MAX_RELAY_JSON_BYTES, MAX_RELAY_PAIR_MSG_BYTES, MAX_RELAY_SEND_TAB_BYTES, RELAY_TIMEOUT_SECS,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayHealthResponse {
    pub status: String,
    pub service: String,
    pub version: u32,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCreateResponse {
    pub room_id: String,
    pub room_token: String,
    pub ttl_secs: u64,
    pub expires_at_ms: u64,
    pub max_attempts: u32,
}

impl Drop for PairCreateResponse {
    fn drop(&mut self) {
        self.room_token.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairDeleteResponse {
    pub deleted: bool,
    pub room_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairPostMsgResponse {
    pub room_id: String,
    pub seq: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayPairingMessage {
    pub seq: u64,
    pub sender_role: String,
    pub payload_b64: String,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairGetMsgResponse {
    pub room_id: String,
    pub expires_at_ms: u64,
    pub messages: Vec<RelayPairingMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushDeltaResponse {
    pub namespace_id: String,
    pub seq: u64,
    pub bytes: usize,
    pub sha256: String,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayDeltaRecord {
    pub seq: u64,
    pub bytes: usize,
    pub sha256: String,
    pub created_at_ms: u64,
    pub payload_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullDeltasResponse {
    pub namespace_id: String,
    pub since_seq: u64,
    pub head_seq: u64,
    pub compacted_before_seq: u64,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_since_seq: u64,
    #[serde(default)]
    pub missing_seqs: Vec<u64>,
    pub deltas: Vec<RelayDeltaRecord>,
}

#[derive(Debug, Clone)]
pub struct RelayCheckpoint {
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
    pub checkpoint_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutCheckpointResponse {
    pub namespace_id: String,
    pub etag: String,
    pub compacted_through_seq: u64,
    pub pruned_deltas: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone)]
pub enum PutCheckpointOutcome {
    Success(PutCheckpointResponse),
    PreconditionFailed { current_etag: Option<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelaySendTabUpload {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_device_id: Option<String>,
    pub encrypted_payload_b64: String,
    pub nonce_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTabUploadResponse {
    pub namespace_id: String,
    pub id: String,
    pub seq: u64,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelaySendTabItem {
    pub seq: u64,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_device_id: Option<String>,
    pub payload: serde_json::Value,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollSentTabsResponse {
    pub namespace_id: String,
    pub head_seq: u64,
    pub items: Vec<RelaySendTabItem>,
}

/// Encrypts a [`SendTabPayload`] into an opaque relay upload envelope using `enc_key`.
pub fn seal_send_tab_payload(
    payload: &SendTabPayload,
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<RelaySendTabUpload, String> {
    if payload.id.trim().is_empty() || !is_safe_synced_url(&payload.url, true) {
        return Err("Send-Tab URL is empty or unsafe".to_string());
    }
    let plaintext = Zeroizing::new(
        serde_json::to_vec(payload).map_err(|e| format!("Failed to serialize Send-Tab: {e}"))?,
    );
    let send_tab_key = derive_sync_format_key(enc_key, b"aether-sync:v2:send-tab-key");
    let cipher = Aes256Gcm::new_from_slice(&*send_tab_key)
        .map_err(|e| format!("Failed to initialize Send-Tab AES-256-GCM: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let target_dev = payload.target_device_id.as_deref().unwrap_or("");
    let aad = format!(
        "aether-sync:v2:send-tab:{}:{}:{}",
        payload.id.len(),
        payload.id,
        target_dev
    );
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|e| format!("Send-Tab encryption failed: {e}"))?;

    Ok(RelaySendTabUpload {
        id: payload.id.clone(),
        target_device_id: payload.target_device_id.clone(),
        encrypted_payload_b64: B64.encode(ciphertext),
        nonce_b64: B64.encode(nonce_bytes),
    })
}

/// Decrypts and URL-sanitizes a [`RelaySendTabItem`] received from `/v2/ns/{ns}/send-tab`.
pub fn open_send_tab_payload(
    item: &RelaySendTabItem,
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<SendTabPayload, String> {
    let upload: RelaySendTabUpload = serde_json::from_value(item.payload.clone())
        .map_err(|e| format!("Invalid Send-Tab relay envelope: {e}"))?;
    if upload.target_device_id != item.target_device_id {
        return Err("Send-Tab relay envelope target_device_id mismatch".to_string());
    }
    let nonce_bytes = B64
        .decode(upload.nonce_b64.trim())
        .map_err(|e| format!("Invalid Send-Tab nonce base64: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid Send-Tab nonce length".to_string());
    }
    let ciphertext = B64
        .decode(upload.encrypted_payload_b64.trim())
        .map_err(|e| format!("Invalid Send-Tab ciphertext base64: {e}"))?;

    let send_tab_key = derive_sync_format_key(enc_key, b"aether-sync:v2:send-tab-key");
    let cipher = Aes256Gcm::new_from_slice(&*send_tab_key)
        .map_err(|e| format!("Failed to initialize Send-Tab AES-256-GCM: {e}"))?;
    let target_dev = upload.target_device_id.as_deref().unwrap_or("");
    let aad = format!(
        "aether-sync:v2:send-tab:{}:{}:{}",
        upload.id.len(),
        upload.id,
        target_dev
    );
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| "Send-Tab decryption failed".to_string())?,
    );
    let parsed: SendTabPayload = serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Invalid decrypted Send-Tab JSON: {e}"))?;
    if parsed.id != upload.id
        || parsed.target_device_id != upload.target_device_id
        || !is_safe_synced_url(&parsed.url, true)
    {
        return Err(
            "Decrypted Send-Tab failed ID, target_device_id, or URL safety check".to_string(),
        );
    }
    Ok(parsed)
}

fn read_bounded_bytes(
    resp: ureq::Response,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    resp.into_reader()
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut out)
        .map_err(|e| format!("Failed to read relay {label} response: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!("Relay {label} response exceeds size cap"));
    }
    Ok(out)
}

fn extract_error_message(resp: ureq::Response, code: u16, label: &str) -> String {
    let mut buf = Vec::new();
    let _ = resp.into_reader().take(4096).read_to_end(&mut buf);
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf) {
        if let Some(msg) = val.get("error").and_then(|v| v.as_str()) {
            return format!("Relay {label} failed (HTTP {code}): {msg}");
        }
    }
    format!("Relay {label} failed with HTTP {code}")
}

/// Sync v2 Relay HTTP client speaking the exact protocol of `aether-sync-server` and `workers/sync-relay`.
pub struct SyncRelayV2Client {
    base_url: String,
    agent: ureq::Agent,
    no_lan_header: bool,
}

impl SyncRelayV2Client {
    /// Creates a new SSRF-protected Sync v2 relay client with DNS pinning and `redirects(0)`.
    pub fn new(
        raw_relay_url: &str,
        allow_loopback_http: bool,
        proxy_url: Option<&str>,
    ) -> Result<Self, String> {
        let active_proxy = proxy_url.map(str::trim).filter(|s| !s.is_empty());
        let mut builder = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(RELAY_TIMEOUT_SECS))
            .timeout_write(Duration::from_secs(10))
            .timeout(Duration::from_secs(RELAY_TIMEOUT_SECS));

        let base_url = if let Some(raw_proxy) = active_proxy {
            if allow_loopback_http {
                return Err(
                    "allow_loopback_http cannot be enabled when a proxy URL is configured"
                        .to_string(),
                );
            }
            let (_, normalized, _) = validate_relay_url_syntax(raw_relay_url, false)?;
            let proxy = ureq::Proxy::new(raw_proxy).map_err(|e| {
                format!(
                    "Invalid relay proxy URL: {}",
                    crate::byoc_sync::redact_proxy_error(&e.to_string(), raw_proxy)
                )
            })?;
            builder = builder.proxy(proxy);
            normalized
        } else {
            let validated = validate_relay_url(raw_relay_url, allow_loopback_http)?;
            let expected_netloc = if validated.host.contains(':') {
                format!("[{}]:{}", validated.host, validated.port)
            } else {
                format!("{}:{}", validated.host, validated.port)
            };
            builder = builder.resolver(PinnedRelayResolver {
                expected_netloc,
                pinned_addrs: validated.pinned_addrs,
            });
            validated.base_url
        };

        Ok(Self {
            base_url,
            agent: builder.build(),
            no_lan_header: active_proxy.is_some(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn apply_common_headers(&self, mut req: ureq::Request) -> ureq::Request {
        if self.no_lan_header {
            req = req.set("X-Aether-No-Lan", "1");
        }
        req
    }

    fn apply_bearer(
        &self,
        req: ureq::Request,
        bearer_token: &str,
    ) -> Result<ureq::Request, String> {
        let tok = bearer_token.trim();
        if tok.is_empty() || tok.len() > 512 {
            return Err("Relay bearer token must be 1..=512 characters".to_string());
        }
        Ok(self
            .apply_common_headers(req)
            .set("Authorization", &format!("Bearer {tok}")))
    }

    pub fn health(&self) -> Result<RelayHealthResponse, String> {
        let url = format!("{}/health", self.base_url);
        let req = self.apply_common_headers(self.agent.get(&url));
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, 16 * 1024, "health")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid relay health JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "health"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("Relay health transport error: {t}")),
        }
    }

    pub fn pair_create(&self, ttl_secs: Option<u64>) -> Result<PairCreateResponse, String> {
        let url = format!("{}/v2/pair/create", self.base_url);
        let body = match ttl_secs {
            Some(ttl) => serde_json::to_vec(&serde_json::json!({ "ttlSecs": ttl })),
            None => Ok(b"{}".to_vec()),
        }
        .map_err(|e| format!("Failed to encode pair_create JSON: {e}"))?;
        let req = self
            .apply_common_headers(self.agent.post(&url))
            .set("Content-Type", "application/json");
        match req.send_bytes(&body) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_PAIR_MSG_BYTES, "pair/create")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid pair/create JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "pair/create"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair/create transport error: {t}"))
            }
        }
    }

    pub fn pair_post_msg(
        &self,
        room_id: &str,
        room_token: &str,
        sender_role: &str,
        payload_b64: &str,
    ) -> Result<PairPostMsgResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let token = room_token.trim();
        if token.is_empty() || token.len() > 256 {
            return Err("Pairing room token must be 1..=256 characters".to_string());
        }
        if payload_b64.trim().is_empty() {
            return Err("Pairing message payload_b64 cannot be empty".to_string());
        }
        let url = format!("{}/v2/pair/{room}/msg", self.base_url);
        let body = serde_json::to_vec(&serde_json::json!({
            "senderRole": sender_role,
            "payloadB64": payload_b64,
        }))
        .map_err(|e| format!("Failed to encode pair/msg JSON: {e}"))?;
        let req = self
            .apply_common_headers(self.agent.post(&url))
            .set("Content-Type", "application/json")
            .set("X-Pairing-Token", token);
        match req.send_bytes(&body) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_PAIR_MSG_BYTES, "pair/msg POST")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid pair/msg POST JSON: {e}"))
            }
            Err(ureq::Error::Status(code_http, resp)) => {
                Err(extract_error_message(resp, code_http, "pair/msg POST"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair/msg POST transport error: {t}"))
            }
        }
    }

    pub fn pair_get_msg(
        &self,
        room_id: &str,
        room_token: &str,
        since_seq: u64,
    ) -> Result<PairGetMsgResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let token = room_token.trim();
        if token.is_empty() || token.len() > 256 {
            return Err("Pairing room token must be 1..=256 characters".to_string());
        }
        let url = format!("{}/v2/pair/{room}/msg?since_seq={since_seq}", self.base_url);
        let req = self
            .apply_common_headers(self.agent.get(&url))
            .set("X-Pairing-Token", token);
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_PAIR_MSG_BYTES, "pair/msg GET")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid pair/msg GET JSON: {e}"))
            }
            Err(ureq::Error::Status(code_http, resp)) => {
                Err(extract_error_message(resp, code_http, "pair/msg GET"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair/msg GET transport error: {t}"))
            }
        }
    }

    pub fn pair_delete_room(
        &self,
        room_id: &str,
        room_token: &str,
    ) -> Result<PairDeleteResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let token = room_token.trim();
        if token.is_empty() || token.len() > 256 {
            return Err("Pairing room token must be 1..=256 characters".to_string());
        }
        let url = format!("{}/v2/pair/{room}", self.base_url);
        let req = self
            .apply_common_headers(self.agent.delete(&url))
            .set("X-Pairing-Token", token);
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, 16 * 1024, "pair DELETE")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid pair DELETE JSON: {e}"))
            }
            Err(ureq::Error::Status(code_http, resp)) => {
                Err(extract_error_message(resp, code_http, "pair DELETE"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair DELETE transport error: {t}"))
            }
        }
    }

    pub fn push_deltas(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        delta_bytes: &[u8],
    ) -> Result<PushDeltaResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        if delta_bytes.is_empty() {
            return Err("Cannot push empty delta payload".to_string());
        }
        if delta_bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Delta payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let url = format!("{}/v2/ns/{ns}/deltas", self.base_url);
        let req = self
            .apply_bearer(self.agent.post(&url), bearer_token)?
            .set("Content-Type", "application/octet-stream");
        match req.send_bytes(delta_bytes) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_JSON_BYTES, "deltas POST")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid deltas POST JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "deltas POST"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay deltas POST transport error: {t}"))
            }
        }
    }

    pub fn pull_deltas(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        since_seq: u64,
        limit: Option<usize>,
    ) -> Result<PullDeltasResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let lim = limit.unwrap_or(100).clamp(1, 500);
        let url = format!(
            "{}/v2/ns/{ns}/deltas?since_seq={since_seq}&limit={lim}",
            self.base_url
        );
        let req = self.apply_bearer(self.agent.get(&url), bearer_token)?;
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_SYNC_BUNDLE_BYTES, "deltas GET")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid deltas GET JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "deltas GET"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("Relay deltas GET transport error: {t}")),
        }
    }

    pub fn get_checkpoint(
        &self,
        namespace_id: &str,
        bearer_token: &str,
    ) -> Result<Option<RelayCheckpoint>, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let url = format!("{}/v2/ns/{ns}/checkpoint", self.base_url);
        let req = self.apply_bearer(self.agent.get(&url), bearer_token)?;
        match req.call() {
            Ok(resp) => {
                let etag = resp.header("ETag").map(str::to_string);
                let checkpoint_seq = resp
                    .header("X-Checkpoint-Seq")
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(0);
                let bytes = read_bounded_bytes(resp, MAX_SYNC_BUNDLE_BYTES, "checkpoint GET")?;
                Ok(Some(RelayCheckpoint {
                    bytes,
                    etag,
                    checkpoint_seq,
                }))
            }
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "checkpoint GET"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay checkpoint GET transport error: {t}"))
            }
        }
    }

    pub fn put_checkpoint(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        checkpoint_bytes: &[u8],
        if_match: Option<&str>,
        compacted_through_seq: Option<u64>,
    ) -> Result<PutCheckpointOutcome, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        if checkpoint_bytes.is_empty() {
            return Err("Cannot upload empty checkpoint".to_string());
        }
        if checkpoint_bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Checkpoint exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let url = format!("{}/v2/ns/{ns}/checkpoint", self.base_url);
        let mut req = self
            .apply_bearer(self.agent.put(&url), bearer_token)?
            .set("Content-Type", "application/octet-stream");
        if let Some(etag) = if_match.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.set("If-Match", etag);
        }
        if let Some(through) = compacted_through_seq {
            req = req.set("X-Compacted-Through-Seq", &through.to_string());
        }
        match req.send_bytes(checkpoint_bytes) {
            Ok(resp) => {
                let header_etag = resp.header("ETag").map(str::to_string);
                let bytes = read_bounded_bytes(resp, 64 * 1024, "checkpoint PUT")?;
                let mut parsed: PutCheckpointResponse = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid checkpoint PUT JSON: {e}"))?;
                if parsed.etag.is_empty() {
                    if let Some(h) = header_etag {
                        parsed.etag = h;
                    }
                }
                Ok(PutCheckpointOutcome::Success(parsed))
            }
            Err(ureq::Error::Status(412, resp)) => {
                let current_etag = resp.header("ETag").map(str::to_string);
                Ok(PutCheckpointOutcome::PreconditionFailed { current_etag })
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "checkpoint PUT"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay checkpoint PUT transport error: {t}"))
            }
        }
    }

    pub fn send_tab(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        upload: &RelaySendTabUpload,
    ) -> Result<SendTabUploadResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let url = format!("{}/v2/ns/{ns}/send-tab", self.base_url);
        let body = serde_json::to_vec(upload)
            .map_err(|e| format!("Failed to encode send-tab JSON: {e}"))?;
        if body.len() > MAX_RELAY_SEND_TAB_BYTES {
            return Err("Send-Tab payload exceeds size cap".to_string());
        }
        let req = self
            .apply_bearer(self.agent.post(&url), bearer_token)?
            .set("Content-Type", "application/json");
        match req.send_bytes(&body) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, 64 * 1024, "send-tab POST")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid send-tab POST JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "send-tab POST"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay send-tab POST transport error: {t}"))
            }
        }
    }

    pub fn poll_sent_tabs(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        since_seq: u64,
        target_device_id: Option<&str>,
        consume: bool,
    ) -> Result<PollSentTabsResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let mut qs = format!("since_seq={since_seq}");
        if let Some(dev) = target_device_id.map(str::trim).filter(|s| !s.is_empty()) {
            let encoded: String = url::form_urlencoded::byte_serialize(dev.as_bytes()).collect();
            qs.push_str(&format!("&target_device_id={encoded}"));
        }
        if consume {
            qs.push_str("&consume=true");
        }
        let url = format!("{}/v2/ns/{ns}/send-tab?{qs}", self.base_url);
        let req = self.apply_bearer(self.agent.get(&url), bearer_token)?;
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_JSON_BYTES, "send-tab GET")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid send-tab GET JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "send-tab GET"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay send-tab GET transport error: {t}"))
            }
        }
    }
}
