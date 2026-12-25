use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use uuid::Uuid;

use aether_core::sync::{
    derive_sync_pairing_keys, seal_delta_v2, unseal_delta_v2, BookmarkNode, BookmarkNodeKind,
    HlcTimestamp, SyncDeltaV2, SyncedNote, SYNC_DELTA_V2_VERSION, SYNC_KEY_LEN,
};
use aether_sync_server::{
    derive_capability_token, spawn_server, spawn_server_with_state, SyncServerConfig,
};

fn temp_server_dir(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("aether-sync-srv-{label}-{}", Uuid::new_v4()))
}

struct TestResp {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl TestResp {
    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("response body should be valid JSON")
    }
}

async fn http_call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> TestResp {
    let mut stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .expect("connect timeout")
        .expect("connect to live 127.0.0.1:0 sync server");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    if !body.is_empty() {
        // Server may close early with 413 Payload Too Large before draining oversized bodies.
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut status_line))
        .await
        .expect("status read timeout")
        .unwrap();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("valid HTTP status code");

    let mut resp_headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.is_empty() {
            break;
        }
        if let Some((k, v)) = clean.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            resp_headers.insert(key, val);
        }
    }
    let mut resp_body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut resp_body).await.unwrap();
    }
    TestResp {
        status,
        headers: resp_headers,
        body: resp_body,
    }
}

#[tokio::test]
async fn live_pairing_mailbox_3_attempt_lockout_and_180s_ttl() {
    let dir = temp_server_dir("pair");
    let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    cfg.pair_ttl_secs = 180;
    cfg.pair_max_attempts = 3;

    let (handle, state) = spawn_server_with_state(cfg).await.unwrap();
    let addr = handle.local_addr();
    state.set_test_clock_ms(1_000_000);

    // 1. Health check
    let health = http_call(addr, "GET", "/health", &[], b"").await;
    assert_eq!(health.status, 200);
    assert_eq!(health.json()["status"], "ok");

    // 2. Device A creates pairing room (server generates ONLY opaque roomToken, NEVER pairingCode)
    let create_body = serde_json::to_vec(&serde_json::json!({
        "senderRole": "initiator",
        "payloadB64": B64.encode(b"pairing-msg-A-opaque-bytes")
    }))
    .unwrap();
    let created = http_call(
        addr,
        "POST",
        "/v2/pair/create",
        &[("Content-Type", "application/json")],
        &create_body,
    )
    .await;
    assert_eq!(created.status, 201);
    let cjson = created.json();
    let room_id = cjson["roomId"].as_str().unwrap().to_string();
    let room_token = cjson["roomToken"].as_str().unwrap().to_string();
    assert!(cjson.get("pairingCode").is_none());
    assert!(room_token.len() >= 64);
    assert_eq!(cjson["ttlSecs"], 180);
    assert_eq!(cjson["maxAttempts"], 3);

    // 3. Device B reads initiator's opaque envelope via X-Pairing-Token header & posts responder message
    let pull_init = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{room_id}/msg"),
        &[("X-Pairing-Token", &room_token)],
        b"",
    )
    .await;
    assert_eq!(pull_init.status, 200);
    assert_eq!(pull_init.json()["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        pull_init.json()["messages"][0]["payloadB64"],
        B64.encode(b"pairing-msg-A-opaque-bytes")
    );

    let post_resp = http_call(
        addr,
        "POST",
        &format!("/v2/pair/{room_id}/msg"),
        &[
            ("Content-Type", "application/json"),
            ("X-Pairing-Token", &room_token),
        ],
        serde_json::to_vec(&serde_json::json!({
            "senderRole": "responder",
            "payloadB64": B64.encode(b"pairing-msg-B-opaque-bytes"),
        }))
        .unwrap()
        .as_slice(),
    )
    .await;
    assert_eq!(post_resp.status, 201);

    let pull_both = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{room_id}/msg?since_seq=1"),
        &[("X-Pairing-Token", &room_token)],
        b"",
    )
    .await;
    assert_eq!(pull_both.status, 200);
    let msgs = pull_both.json()["messages"].as_array().unwrap().clone();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0]["senderRole"], "responder");

    // 4. Separate room: 3 wrong roomToken guesses -> 403 (2 left), 403 (1 left), 429 (locked!)
    let room2 = http_call(addr, "POST", "/v2/pair/create", &[], b"{}")
        .await
        .json();
    let r2_id = room2["roomId"].as_str().unwrap();
    for (attempt, expected_status) in [(1, 403), (2, 403), (3, 429)] {
        let bad = http_call(
            addr,
            "GET",
            &format!("/v2/pair/{r2_id}/msg"),
            &[("X-Pairing-Token", "00000000000000000000000000000000")],
            b"",
        )
        .await;
        assert_eq!(bad.status, expected_status, "attempt {attempt}");
    }
    let r2_real = room2["roomToken"].as_str().unwrap();
    let locked_resp = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{r2_id}/msg"),
        &[("X-Pairing-Token", r2_real)],
        b"",
    )
    .await;
    assert_eq!(locked_resp.status, 429);

    // 5. DELETE /v2/pair/{room_id} consumes room cleanly
    let room3 = http_call(addr, "POST", "/v2/pair/create", &[], b"{}")
        .await
        .json();
    let r3_id = room3["roomId"].as_str().unwrap();
    let r3_tok = room3["roomToken"].as_str().unwrap();
    let del_r3 = http_call(
        addr,
        "DELETE",
        &format!("/v2/pair/{r3_id}"),
        &[("X-Pairing-Token", r3_tok)],
        b"",
    )
    .await;
    assert_eq!(del_r3.status, 200);
    let gone_r3 = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{r3_id}/msg"),
        &[("X-Pairing-Token", r3_tok)],
        b"",
    )
    .await;
    assert_eq!(gone_r3.status, 404);

    // 6. TTL expiration after 180s -> 410 Gone
    state.set_test_clock_ms(1_000_000 + 181_000);
    let expired = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{room_id}/msg"),
        &[("X-Pairing-Token", &room_token)],
        b"",
    )
    .await;
    assert_eq!(expired.status, 410);

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn live_e2ee_deltas_cas_compaction_constant_time_auth_and_send_tab() {
    let dir = temp_server_dir("full");
    let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    cfg.max_delta_bytes = 64 * 1024;
    let cap_secret = b"operator-hmac-capability-secret".to_vec();
    cfg.capability_secret = Some(cap_secret.clone());

    let handle = spawn_server(cfg.clone()).await.unwrap();
    let addr = handle.local_addr();

    let (_kdf, root_key, ns) =
        derive_sync_pairing_keys("zero-knowledge-sync-passphrase-v2", false).unwrap();
    let enc_key: [u8; SYNC_KEY_LEN] = *root_key;
    let valid_token = derive_capability_token(&cap_secret, &ns);
    let auth_hdr = format!("Bearer {valid_token}");

    // 1. Auth rejection: missing bearer -> 401; forged/wrong bearer -> 403
    let no_auth = http_call(addr, "GET", &format!("/v2/ns/{ns}/deltas"), &[], b"").await;
    assert_eq!(no_auth.status, 401);

    let bad_auth = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas"),
        &[("Authorization", "Bearer deadbeef-wrong-capability-token")],
        b"",
    )
    .await;
    assert_eq!(bad_auth.status, 403);

    // 2. Push two E2EE AED2 deltas
    let delta1 = SyncDeltaV2 {
        version: SYNC_DELTA_V2_VERSION,
        namespace_id: ns.clone(),
        device_id: "dev-laptop".into(),
        seq: 1,
        hlc: HlcTimestamp::new(10_000, 0, "dev-laptop"),
        bookmark_nodes: vec![BookmarkNode {
            id: "bm-1".into(),
            parent_id: None,
            kind: BookmarkNodeKind::Bookmark,
            title: "Aether".into(),
            url: Some("https://aetherbrowser.org".into()),
            favicon: None,
            fractional_index: "0001".into(),
            created_at: 10_000,
            updated_at: HlcTimestamp::new(10_000, 0, "dev-laptop"),
            move_ts: HlcTimestamp::new(10_000, 0, "dev-laptop"),
            deleted: false,
        }],
        ..Default::default()
    };
    let sealed1 = seal_delta_v2(&delta1, &enc_key).unwrap();
    let push1 = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[
            ("Authorization", &auth_hdr),
            ("Content-Type", "application/octet-stream"),
        ],
        &sealed1,
    )
    .await;
    assert_eq!(push1.status, 201);
    assert_eq!(push1.json()["seq"], 1);

    let delta2 = SyncDeltaV2 {
        version: SYNC_DELTA_V2_VERSION,
        namespace_id: ns.clone(),
        device_id: "dev-phone".into(),
        seq: 1,
        hlc: HlcTimestamp::new(20_000, 0, "dev-phone"),
        notes: vec![SyncedNote {
            id: "note-1".into(),
            title: "Sync Test".into(),
            body_markdown: "Hello E2EE".into(),
            workspace_id: None,
            pinned: true,
            tags: vec![],
            created_at: 20_000,
            updated_at: HlcTimestamp::new(20_000, 0, "dev-phone"),
            deleted: false,
        }],
        ..Default::default()
    };
    let sealed2 = seal_delta_v2(&delta2, &enc_key).unwrap();
    let push2 = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[
            ("Authorization", &auth_hdr),
            ("Content-Type", "application/octet-stream"),
        ],
        &sealed2,
    )
    .await;
    assert_eq!(push2.status, 201);
    assert_eq!(push2.json()["seq"], 2);

    // 3. Size cap enforcement (> 64 KiB rejected with 413)
    let oversized = vec![0xAAu8; 65 * 1024];
    let too_big = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[("Authorization", &auth_hdr)],
        &oversized,
    )
    .await;
    assert_eq!(too_big.status, 413);

    // 4. Pull deltas since_seq=0 and verify E2EE decryption
    let pull_all = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas?since_seq=0"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(pull_all.status, 200);
    let pjson = pull_all.json();
    assert_eq!(pjson["headSeq"], 2);
    let arr = pjson["deltas"].as_array().unwrap();
    assert_eq!(arr.len(), 2);
    let decoded1 = B64.decode(arr[0]["payloadB64"].as_str().unwrap()).unwrap();
    let decoded2 = B64.decode(arr[1]["payloadB64"].as_str().unwrap()).unwrap();
    assert_eq!(
        unseal_delta_v2(&decoded1, &enc_key).unwrap().bookmark_nodes[0].title,
        "Aether"
    );
    assert_eq!(
        unseal_delta_v2(&decoded2, &enc_key).unwrap().notes[0].title,
        "Sync Test"
    );

    // 5. If-Match CAS checkpoint compaction + delta pruning
    assert_eq!(
        http_call(
            addr,
            "GET",
            &format!("/v2/ns/{ns}/checkpoint"),
            &[("Authorization", &auth_hdr)],
            b""
        )
        .await
        .status,
        404
    );

    let ckpt_v1 = b"encrypted-checkpoint-v1-blob";
    let put1 = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint?through_seq=1"),
        &[("Authorization", &auth_hdr)],
        ckpt_v1,
    )
    .await;
    assert_eq!(put1.status, 200);
    let etag1 = put1.headers.get("etag").unwrap().clone();
    assert_eq!(put1.json()["prunedDeltas"], 1);

    let put_no_if = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[("Authorization", &auth_hdr)],
        b"overwrite-attempt",
    )
    .await;
    assert_eq!(put_no_if.status, 412);

    let put_stale_if = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[("Authorization", &auth_hdr), ("If-Match", "\"stale-etag\"")],
        b"overwrite-attempt",
    )
    .await;
    assert_eq!(put_stale_if.status, 412);

    let ckpt_v2 = b"encrypted-checkpoint-v2-blob";
    let put2 = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[
            ("Authorization", &auth_hdr),
            ("If-Match", &etag1),
            ("X-Compacted-Through-Seq", "2"),
        ],
        ckpt_v2,
    )
    .await;
    assert_eq!(put2.status, 200);
    let etag2 = put2.headers.get("etag").unwrap().clone();
    assert_ne!(etag1, etag2);
    assert_eq!(put2.json()["prunedDeltas"], 1);

    let get_ckpt = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(get_ckpt.status, 200);
    assert_eq!(get_ckpt.body, ckpt_v2);
    assert_eq!(get_ckpt.headers.get("etag").unwrap(), &etag2);

    let after_prune = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas?since_seq=0"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(after_prune.json()["deltas"].as_array().unwrap().len(), 0);
    assert_eq!(after_prune.json()["compactedBeforeSeq"], 2);

    // 6. Send-Tab continuity inbox (push + targeted pull + consume)
    let st_post = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/send-tab"),
        &[
            ("Authorization", &auth_hdr),
            ("Content-Type", "application/json"),
        ],
        serde_json::to_vec(&serde_json::json!({
            "id": "st-99",
            "targetDeviceId": "dev-phone",
            "encryptedPayloadB64": B64.encode(b"encrypted-tab-url"),
            "nonceB64": "bm9uY2U="
        }))
        .unwrap()
        .as_slice(),
    )
    .await;
    assert_eq!(st_post.status, 201);

    let st_other = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/send-tab?target_device_id=dev-desktop"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(st_other.status, 200);
    assert_eq!(st_other.json()["items"].as_array().unwrap().len(), 0);

    let st_phone = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/send-tab?target_device_id=dev-phone&consume=true"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(st_phone.status, 200);
    assert_eq!(st_phone.json()["items"].as_array().unwrap().len(), 1);
    assert_eq!(st_phone.json()["items"][0]["id"], "st-99");

    // Verify restart persistence on data_dir
    handle.shutdown().await;
    let handle2 = spawn_server(cfg).await.unwrap();
    let addr2 = handle2.local_addr();
    let ckpt_after_restart = http_call(
        addr2,
        "GET",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(ckpt_after_restart.status, 200);
    assert_eq!(ckpt_after_restart.body, ckpt_v2);
    let st_after_restart = http_call(
        addr2,
        "GET",
        &format!("/v2/ns/{ns}/send-tab?target_device_id=dev-phone"),
        &[("Authorization", &auth_hdr)],
        b"",
    )
    .await;
    assert_eq!(
        st_after_restart.json()["items"].as_array().unwrap().len(),
        0
    );

    handle2.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn live_open_tofu_namespace_constant_time_bearer_binding() {
    let dir = temp_server_dir("tofu");
    let cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    let handle = spawn_server(cfg).await.unwrap();
    let addr = handle.local_addr();

    let ns = "ns_open_tofu_1234";
    // First POST binds the namespace to HMAC(server_pepper, token_a)
    let ok_push = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[("Authorization", "Bearer client-derived-cap-token-A")],
        b"AED2-opaque-delta",
    )
    .await;
    assert_eq!(ok_push.status, 201);

    // Different bearer token on same namespace is rejected with 403
    let wrong = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas"),
        &[("Authorization", "Bearer client-derived-cap-token-B")],
        b"",
    )
    .await;
    assert_eq!(wrong.status, 403);

    // Same bearer token succeeds
    let right = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas"),
        &[("Authorization", "Bearer client-derived-cap-token-A")],
        b"",
    )
    .await;
    assert_eq!(right.status, 200);
    assert_eq!(right.json()["deltas"].as_array().unwrap().len(), 1);

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

async fn raw_http_call(addr: SocketAddr, raw_req: &[u8]) -> TestResp {
    let mut stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .expect("connect timeout")
        .expect("connect to live sync server");
    let _ = stream.write_all(raw_req).await;
    let _ = stream.flush().await;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut status_line))
        .await
        .expect("status read timeout")
        .unwrap();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("valid HTTP status code");

    let mut resp_headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.is_empty() {
            break;
        }
        if let Some((k, v)) = clean.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            resp_headers.insert(key, val);
        }
    }
    let mut resp_body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut resp_body).await.unwrap();
    }
    TestResp {
        status,
        headers: resp_headers,
        body: resp_body,
    }
}

#[tokio::test]
async fn pairing_rejects_missing_empty_null_and_query_string_codes() {
    let dir = temp_server_dir("pair-bypass");
    let cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    let handle = spawn_server(cfg).await.unwrap();
    let addr = handle.local_addr();

    let created = http_call(
        addr,
        "POST",
        "/v2/pair/create",
        &[("Content-Type", "application/json")],
        serde_json::to_vec(&serde_json::json!({
            "senderRole": "initiator",
            "payloadB64": B64.encode(b"secret-pairing-envelope")
        }))
        .unwrap()
        .as_slice(),
    )
    .await;
    assert_eq!(created.status, 201);
    let cjson = created.json();
    let room_id = cjson["roomId"].as_str().unwrap();
    let room_token = cjson["roomToken"].as_str().unwrap();

    // GET without any token -> 401
    let no_tok_get = http_call(addr, "GET", &format!("/v2/pair/{room_id}/msg"), &[], b"").await;
    assert_eq!(no_tok_get.status, 401);

    // GET with empty / whitespace X-Pairing-Token -> 401
    let empty_hdr_get = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{room_id}/msg"),
        &[("X-Pairing-Token", "   ")],
        b"",
    )
    .await;
    assert_eq!(empty_hdr_get.status, 401);

    // Legacy X-Pairing-Code header rejected with 400 (even alongside valid X-Pairing-Token)
    let legacy_hdr_get = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{room_id}/msg"),
        &[
            ("X-Pairing-Token", room_token),
            ("X-Pairing-Code", "AE7H9R"),
        ],
        b"",
    )
    .await;
    assert_eq!(legacy_hdr_get.status, 400);

    // POST missing X-Pairing-Token -> 401
    let no_tok_post = http_call(
        addr,
        "POST",
        &format!("/v2/pair/{room_id}/msg"),
        &[("Content-Type", "application/json")],
        serde_json::to_vec(&serde_json::json!({ "payloadB64": B64.encode(b"x") }))
            .unwrap()
            .as_slice(),
    )
    .await;
    assert_eq!(no_tok_post.status, 401);

    // POST with legacy pairingCode in body rejected with 400
    let legacy_body_post = http_call(
        addr,
        "POST",
        &format!("/v2/pair/{room_id}/msg"),
        &[
            ("Content-Type", "application/json"),
            ("X-Pairing-Token", room_token),
        ],
        serde_json::to_vec(&serde_json::json!({
            "pairingCode": "AE7H9R",
            "payloadB64": B64.encode(b"x"),
        }))
        .unwrap()
        .as_slice(),
    )
    .await;
    assert_eq!(legacy_body_post.status, 400);

    // Valid X-Pairing-Token header still works cleanly
    let ok_get = http_call(
        addr,
        "GET",
        &format!("/v2/pair/{room_id}/msg"),
        &[("X-Pairing-Token", room_token)],
        b"",
    )
    .await;
    assert_eq!(ok_get.status, 200);
    assert_eq!(ok_get.json()["messages"].as_array().unwrap().len(), 1);

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn http_proto_rejects_oversized_lines_duplicate_cl_and_chunked_te() {
    let dir = temp_server_dir("http-smuggle");
    let cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    let handle = spawn_server(cfg).await.unwrap();
    let addr = handle.local_addr();

    // 1. Oversized request line (> 16 KiB) rejected with 431 before unbounded allocation
    let mut big_line = format!(
        "GET /{} HTTP/1.1\r\nHost: {addr}\r\n\r\n",
        "a".repeat(20_000)
    );
    let too_long_line = raw_http_call(addr, big_line.as_bytes()).await;
    assert_eq!(too_long_line.status, 431);
    big_line.clear();

    // 2. Oversized header line (> 16 KiB) rejected with 431
    let big_hdr = format!(
        "GET /health HTTP/1.1\r\nHost: {addr}\r\nX-Pad: {}\r\n\r\n",
        "b".repeat(20_000)
    );
    let too_long_hdr = raw_http_call(addr, big_hdr.as_bytes()).await;
    assert_eq!(too_long_hdr.status, 431);

    // 3. Duplicate Content-Length rejected with 400
    let dup_cl = format!(
        "POST /v2/pair/create HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 2\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
    );
    assert_eq!(raw_http_call(addr, dup_cl.as_bytes()).await.status, 400);

    // 4. Transfer-Encoding: chunked rejected with 400
    let chunked = format!(
        "POST /v2/pair/create HTTP/1.1\r\nHost: {addr}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\n{{}}\r\n0\r\n\r\n"
    );
    assert_eq!(raw_http_call(addr, chunked.as_bytes()).await.status, 400);

    // 5. Invalid comma-separated Content-Length rejected with 400
    let bad_cl = format!(
        "POST /v2/pair/create HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 2, 2\r\nConnection: close\r\n\r\n{{}}"
    );
    assert_eq!(raw_http_call(addr, bad_cl.as_bytes()).await.status, 400);

    // 6. Space before colon in header name rejected with 400
    let bad_hdr_name = format!(
        "POST /v2/pair/create HTTP/1.1\r\nHost: {addr}\r\nContent-Length : 2\r\nConnection: close\r\n\r\n{{}}"
    );
    assert_eq!(
        raw_http_call(addr, bad_hdr_name.as_bytes()).await.status,
        400
    );

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

async fn read_http_resp<R: tokio::io::AsyncRead + Unpin>(
    mut reader: BufReader<R>,
    timeout: Duration,
) -> TestResp {
    let mut status_line = String::new();
    tokio::time::timeout(timeout, reader.read_line(&mut status_line))
        .await
        .expect("status read timeout")
        .unwrap();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("valid HTTP status code");

    let mut resp_headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        tokio::time::timeout(timeout, reader.read_line(&mut line))
            .await
            .expect("header read timeout")
            .unwrap();
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.is_empty() {
            break;
        }
        if let Some((k, v)) = clean.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            resp_headers.insert(key, val);
        }
    }
    let mut resp_body = vec![0u8; content_length];
    if content_length > 0 {
        tokio::time::timeout(timeout, reader.read_exact(&mut resp_body))
            .await
            .expect("body read timeout")
            .unwrap();
    }
    TestResp {
        status,
        headers: resp_headers,
        body: resp_body,
    }
}

async fn raw_http_call_half_close(addr: SocketAddr, raw_req: &[u8]) -> TestResp {
    let stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .expect("connect timeout")
        .expect("connect to live sync server");
    let (read_half, mut write_half) = stream.into_split();
    write_half.write_all(raw_req).await.unwrap();
    write_half.flush().await.unwrap();
    write_half.shutdown().await.unwrap();
    read_http_resp(BufReader::new(read_half), Duration::from_secs(3)).await
}

async fn send_headers_only_no_body(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    declared_content_length: usize,
) -> TestResp {
    let stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .expect("connect timeout")
        .expect("connect to live sync server");
    let (read_half, mut write_half) = stream.into_split();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {declared_content_length}\r\n"
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    write_half.write_all(req.as_bytes()).await.unwrap();
    write_half.flush().await.unwrap();
    // Keep write_half alive without sending body bytes: server MUST reject immediately
    // (well before its 30s IO_TIMEOUT) without attempting to buffer the declared body.
    let resp = read_http_resp(BufReader::new(read_half), Duration::from_secs(2)).await;
    drop(write_half);
    resp
}

#[tokio::test]
async fn http_proto_rejects_missing_version_and_mid_header_eof_over_tcp() {
    let dir = temp_server_dir("http-version-eof");
    let cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    let handle = spawn_server(cfg).await.unwrap();
    let addr = handle.local_addr();

    // 1. Missing HTTP version -> 400
    let missing_ver = format!("GET /health\r\nHost: {addr}\r\n\r\n");
    assert_eq!(
        raw_http_call_half_close(addr, missing_ver.as_bytes())
            .await
            .status,
        400
    );

    // 2. EOF mid-request-line without newline -> 400
    assert_eq!(
        raw_http_call_half_close(addr, b"GET /health HTTP/1.1")
            .await
            .status,
        400
    );

    // 3. EOF right after request line (missing blank CRLF header terminator) -> 400
    assert_eq!(
        raw_http_call_half_close(addr, b"GET /health HTTP/1.1\r\n")
            .await
            .status,
        400
    );

    // 4. Mid-header EOF after valid header line without final blank CRLF -> 400
    let mid_hdr_eof = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n");
    assert_eq!(
        raw_http_call_half_close(addr, mid_hdr_eof.as_bytes())
            .await
            .status,
        400
    );

    // 5. Mid-header EOF inside header line without trailing LF -> 400
    assert_eq!(
        raw_http_call_half_close(addr, b"GET /health HTTP/1.1\r\nHost: localhost")
            .await
            .status,
        400
    );

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pre_auth_rejects_unauthorized_and_stale_large_bodies_before_buffering() {
    let dir = temp_server_dir("pre-auth");
    let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    let cap_secret = b"closed-pre-auth-secret".to_vec();
    cfg.capability_secret = Some(cap_secret.clone());
    let handle = spawn_server(cfg).await.unwrap();
    let addr = handle.local_addr();

    let ns = "ns_preauth_check_01";
    let valid_token = derive_capability_token(&cap_secret, ns);
    let valid_auth = format!("Bearer {valid_token}");

    // 1. Missing Bearer with 32 MiB Content-Length -> immediate 401 without body bytes
    let no_auth = send_headers_only_no_body(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[],
        32 * 1024 * 1024,
    )
    .await;
    assert_eq!(no_auth.status, 401);

    // 2. Wrong Bearer on POST /deltas with 4 MiB Content-Length -> immediate 403 without body bytes
    let bad_delta = send_headers_only_no_body(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[("Authorization", "Bearer invalid-capability")],
        4 * 1024 * 1024,
    )
    .await;
    assert_eq!(bad_delta.status, 403);

    // 3. Wrong Bearer on POST /send-tab with 64 KiB Content-Length -> immediate 403 without body bytes
    let bad_st = send_headers_only_no_body(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/send-tab"),
        &[("Authorization", "Bearer invalid-capability")],
        64 * 1024,
    )
    .await;
    assert_eq!(bad_st.status, 403);

    // 4. Create initial checkpoint, then send stale If-Match with 32 MiB Content-Length -> immediate 412
    let put_init = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[("Authorization", &valid_auth)],
        b"initial-checkpoint",
    )
    .await;
    assert_eq!(put_init.status, 200);
    let current_etag = put_init.headers.get("etag").unwrap().clone();

    let stale_ckpt = send_headers_only_no_body(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[
            ("Authorization", &valid_auth),
            ("If-Match", "\"wrong-etag\""),
        ],
        32 * 1024 * 1024,
    )
    .await;
    assert_eq!(stale_ckpt.status, 412);
    assert_eq!(stale_ckpt.headers.get("etag").unwrap(), &current_etag);

    // 5. Valid auth + valid If-Match + oversized Content-Length (> 32 MiB) -> immediate 413
    let oversized_ckpt = send_headers_only_no_body(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[("Authorization", &valid_auth), ("If-Match", &current_etag)],
        64 * 1024 * 1024,
    )
    .await;
    assert_eq!(oversized_ckpt.status, 413);

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);

    // 6. Open TOFU mode: existing namespace rejects wrong Bearer BEFORE buffering 32 MiB body
    let dir_open = temp_server_dir("pre-auth-open");
    let open_cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir_open);
    let open_handle = spawn_server(open_cfg).await.unwrap();
    let open_addr = open_handle.local_addr();

    let open_ns = "ns_open_preauth_02";
    let seed = http_call(
        open_addr,
        "POST",
        &format!("/v2/ns/{open_ns}/deltas"),
        &[("Authorization", "Bearer owner-token")],
        b"seed-delta",
    )
    .await;
    assert_eq!(seed.status, 201);

    let wrong_open = send_headers_only_no_body(
        open_addr,
        "PUT",
        &format!("/v2/ns/{open_ns}/checkpoint"),
        &[("Authorization", "Bearer attacker-token")],
        32 * 1024 * 1024,
    )
    .await;
    assert_eq!(wrong_open.status, 403);

    open_handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir_open);
}

#[tokio::test]
async fn dos_hardening_broadcast_send_tab_separate_inbox_and_json_delta_cap() {
    let dir = temp_server_dir("dos-sync06-08");
    let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    cfg.max_delta_bytes = 64;
    cfg.max_active_pair_rooms = 2;
    cfg.pair_create_per_ip_limit = 5;
    let (handle, state) = spawn_server_with_state(cfg).await.unwrap();
    let addr = handle.local_addr();

    // 1. Short path segments (< 4 chars) rejected with 400; wrong method -> 405
    assert_eq!(
        http_call(addr, "POST", "/health", &[], b"").await.status,
        405
    );
    assert_eq!(
        http_call(
            addr,
            "GET",
            "/v2/ns/ab/deltas",
            &[("Authorization", "Bearer tok")],
            b""
        )
        .await
        .status,
        400
    );

    // 2. JSON-wrapped delta raw body cap allows ceil(max_delta_bytes * 4/3) + 4096
    let ns = "ns_json_cap_0001";
    let ok_64 = B64.encode(vec![0x41u8; 64]);
    let pushed_ok = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[
            ("Authorization", "Bearer json-tok"),
            ("Content-Type", "application/json"),
        ],
        serde_json::to_vec(&serde_json::json!({ "payloadB64": ok_64 }))
            .unwrap()
            .as_slice(),
    )
    .await;
    assert_eq!(pushed_ok.status, 201);

    let too_big_65 = B64.encode(vec![0x42u8; 65]);
    let pushed_big = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &[
            ("Authorization", "Bearer json-tok"),
            ("Content-Type", "application/json"),
        ],
        serde_json::to_vec(&serde_json::json!({ "payloadB64": too_big_65 }))
            .unwrap()
            .as_slice(),
    )
    .await;
    assert_eq!(pushed_big.status, 413);

    // 3. Broadcast Send-Tab NOT deleted by per-device consume=true AND stored in separate inbox file
    let bcast = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/send-tab"),
        &[
            ("Authorization", "Bearer json-tok"),
            ("Content-Type", "application/json"),
        ],
        serde_json::to_vec(&serde_json::json!({
            "id": "bc-1",
            "encryptedPayloadB64": "YWJj",
            "nonceB64": "bm9uY2U="
        }))
        .unwrap()
        .as_slice(),
    )
    .await;
    assert_eq!(bcast.status, 201);

    let meta_json =
        std::fs::read_to_string(dir.join("namespaces").join(ns).join("meta.json")).unwrap();
    assert!(
        !meta_json.contains("sendTabInbox"),
        "send_tab_inbox must not bloat meta.json"
    );
    assert!(dir
        .join("namespaces")
        .join(ns)
        .join("send_tab_inbox.json")
        .is_file());

    let dev_a = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/send-tab?target_device_id=dev-a&consume=true"),
        &[("Authorization", "Bearer json-tok")],
        b"",
    )
    .await;
    assert_eq!(dev_a.json()["items"].as_array().unwrap().len(), 1);
    let dev_b = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/send-tab?target_device_id=dev-b&consume=true"),
        &[("Authorization", "Bearer json-tok")],
        b"",
    )
    .await;
    assert_eq!(dev_b.json()["items"].as_array().unwrap().len(), 1);

    // 4. Pairing room cap (2) enforced
    assert_eq!(
        http_call(addr, "POST", "/v2/pair/create", &[], b"{}")
            .await
            .status,
        201
    );
    assert_eq!(
        http_call(addr, "POST", "/v2/pair/create", &[], b"{}")
            .await
            .status,
        201
    );
    assert_eq!(
        http_call(addr, "POST", "/v2/pair/create", &[], b"{}")
            .await
            .status,
        429
    );

    // 5. Idle ns_locks eviction
    assert!(state.ns_locks_len().await >= 1);
    let evicted = state.gc_idle_ns_locks().await;
    assert!(evicted >= 1);
    assert_eq!(state.ns_locks_len().await, 0);

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn sec04_sec05_sec34_sec40_pull_cap_quotas_bad_header_missing_seq_and_strict_http() {
    let dir = temp_server_dir("sec-hardening");
    let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &dir);
    cfg.max_pull_raw_bytes = 150;
    cfg.max_ns_deltas = 4;
    cfg.max_ns_bytes = 300;
    cfg.max_open_namespaces = 1;
    cfg.max_conns_per_ip = 2;
    let (handle, _state) = spawn_server_with_state(cfg).await.unwrap();
    let addr = handle.local_addr();
    let ns = "ns_sec_srv_01";
    let auth = [("Authorization", "Bearer tok-sec-01")];

    // Push 3 x 64-byte deltas (192 bytes total)
    for i in 0..3u8 {
        let r = http_call(
            addr,
            "POST",
            &format!("/v2/ns/{ns}/deltas"),
            &auth,
            &[i; 64],
        )
        .await;
        assert_eq!(r.status, 201);
    }

    // Open namespace cap (1): creating a second namespace is rejected with 429
    let second_ns = http_call(
        addr,
        "POST",
        "/v2/ns/ns_sec_srv_02/deltas",
        &[("Authorization", "Bearer tok-sec-02")],
        b"x",
    )
    .await;
    assert_eq!(second_ns.status, 429);

    // Per-ns byte quota (300): pushing another 120 bytes fails with 429 (192 + 120 > 300)
    let over_quota = http_call(
        addr,
        "POST",
        &format!("/v2/ns/{ns}/deltas"),
        &auth,
        &[9u8; 120],
    )
    .await;
    assert_eq!(over_quota.status, 429);

    // SEC-04: pull caps cumulative raw bytes (150) -> 2 deltas + hasMore=true + nextSinceSeq=2
    let p1 = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas?since_seq=0&limit=100"),
        &auth,
        b"",
    )
    .await;
    assert_eq!(p1.status, 200);
    let p1j = p1.json();
    assert_eq!(p1j["deltas"].as_array().unwrap().len(), 2);
    assert_eq!(p1j["hasMore"], true);
    assert_eq!(p1j["nextSinceSeq"], 2);

    // Delete delta 2 from disk to simulate gap -> pull reports missingSeqs=[2] and advances nextSinceSeq=3
    let _ = std::fs::remove_file(
        dir.join("namespaces")
            .join(ns)
            .join("deltas")
            .join("000000000002.delta"),
    );
    let p_gap = http_call(
        addr,
        "GET",
        &format!("/v2/ns/{ns}/deltas?since_seq=1"),
        &auth,
        b"",
    )
    .await;
    assert_eq!(p_gap.status, 200);
    let p_gap_j = p_gap.json();
    assert_eq!(p_gap_j["missingSeqs"], serde_json::json!([2]));
    assert_eq!(p_gap_j["deltas"].as_array().unwrap().len(), 1);
    assert_eq!(p_gap_j["nextSinceSeq"], 3);

    // SEC-34: malformed X-Compacted-Through-Seq returns 400; omitted header defaults to compacted_before_seq (0)
    let bad_hdr = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &[
            ("Authorization", "Bearer tok-sec-01"),
            ("X-Compacted-Through-Seq", "not-a-num"),
        ],
        b"ckpt",
    )
    .await;
    assert_eq!(bad_hdr.status, 400);

    let omitted = http_call(
        addr,
        "PUT",
        &format!("/v2/ns/{ns}/checkpoint"),
        &auth,
        b"ckpt",
    )
    .await;
    assert_eq!(omitted.status, 200);
    assert_eq!(omitted.json()["compactedThroughSeq"], 0);
    assert_eq!(omitted.json()["prunedDeltas"], 0);

    // SEC-40: strict single-SP and CRLF HTTP request line
    let mut s_lf = TcpStream::connect(addr).await.unwrap();
    s_lf.write_all(b"GET /health HTTP/1.1\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut buf_lf = String::new();
    BufReader::new(s_lf).read_line(&mut buf_lf).await.unwrap();
    assert!(
        buf_lf.contains("400"),
        "bare LF must be rejected, got {buf_lf}"
    );

    let mut s_sp = TcpStream::connect(addr).await.unwrap();
    s_sp.write_all(b"GET  /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut buf_sp = String::new();
    BufReader::new(s_sp).read_line(&mut buf_sp).await.unwrap();
    assert!(
        buf_sp.contains("400"),
        "double SP must be rejected, got {buf_sp}"
    );

    // SEC-34: per-IP connection cap (2) returns graceful HTTP 503
    let c1 = TcpStream::connect(addr).await.unwrap();
    let c2 = TcpStream::connect(addr).await.unwrap();
    let mut c3 = TcpStream::connect(addr).await.unwrap();
    let mut buf_503 = String::new();
    BufReader::new(&mut c3)
        .read_line(&mut buf_503)
        .await
        .unwrap();
    assert!(
        buf_503.contains("503"),
        "expected 503 on per-IP saturation, got {buf_503}"
    );
    drop((c1, c2, c3));

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
