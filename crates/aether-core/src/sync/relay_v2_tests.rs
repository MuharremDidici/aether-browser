//! Unit tests and mock Relay v2 HTTP server for `relay_v2`.

    use super::*;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use crate::crypto_util::hex_encode as hex_encode_bytes;
    use crate::sync::crypto::{derive_sync_pairing_keys, derive_sync_subkeys};
    use crate::sync::SendTabPayload;

    #[test]
    fn relay_url_ssrf_guard_blocks_remote_http_and_private_ips_allows_loopback_when_opted_in() {
        // Default: HTTPS-only, loopback blocked
        assert!(validate_relay_url_syntax("http://relay.example.com", false).is_err());
        assert!(validate_relay_url_syntax("http://127.0.0.1:8787", false).is_err());
        assert!(validate_relay_url_syntax("https://127.0.0.1:8787", false).is_err());
        assert!(validate_relay_url_syntax("https://localhost:8787", false).is_err());
        assert!(validate_relay_url_syntax("https://169.254.169.254", false).is_err());
        assert!(validate_relay_url_syntax("https://user:pass@relay.example.com", false).is_err());
        assert_eq!(
            validate_relay_url_syntax("https://relay.example.com:8443/sync/", false)
                .unwrap()
                .1,
            "https://relay.example.com:8443/sync"
        );

        // Opt-in loopback HTTP: allowed ONLY for loopback, still blocks remote HTTP & private non-loopback
        assert_eq!(
            validate_relay_url_syntax("http://127.0.0.1:8787/", true)
                .unwrap()
                .1,
            "http://127.0.0.1:8787"
        );
        assert_eq!(
            validate_relay_url_syntax("http://localhost:8787", true)
                .unwrap()
                .1,
            "http://localhost:8787"
        );
        assert!(validate_relay_url_syntax("http://192.168.1.5:8787", true).is_err());
        assert!(validate_relay_url_syntax("http://relay.example.com", true).is_err());
        assert!(validate_relay_url_syntax("http://user:pass@127.0.0.1:8787", true).is_err());
    }

    #[test]
    fn pairing_bundle_e2ee_roundtrip_rejects_wrong_code_or_room() {
        let (kdf, root_key, ns) =
            derive_sync_pairing_keys("super-secret-relay-passphrase", false).unwrap();
        let bundle = PairingKeyBundle {
            version: 1,
            namespace_id: ns.clone(),
            kdf: kdf.clone(),
            root_key_b64: B64.encode(*root_key),
            sender_device_id: "dev-alpha".into(),
            relay_url: Some("https://relay.example.com".into()),
            created_at_ms: 1_700_000_000_000,
        };
        let code = "AE7H9R";
        let room = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6";
        let sealed = seal_pairing_bundle(&bundle, code, room).unwrap();
        assert!(!sealed.contains(&ns));
        assert!(!sealed.contains(&bundle.root_key_b64));

        // Works with lowercase/hyphenated code input
        let opened = open_pairing_bundle(&sealed, "ae7-h9r", room).unwrap();
        assert_eq!(opened, bundle);
        assert!(validate_sync_kdf_meta(&opened.kdf).is_ok());

        // Rejects wrong code & wrong room ID (AAD + scrypt key mismatch)
        assert!(open_pairing_bundle(&sealed, "ZZZZZZ", room).is_err());
        assert!(open_pairing_bundle(&sealed, code, "f1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6").is_err());
    }

    #[test]
    fn send_tab_envelope_encrypts_and_validates_url() {
        let key = [0x42u8; SYNC_KEY_LEN];
        let payload = SendTabPayload {
            id: "tab-123".into(),
            url: "https://doc.rust-lang.org/".into(),
            title: "Rust Docs".into(),
            sender_device_id: "dev-a".into(),
            target_device_id: Some("dev-b".into()),
            target_workspace_id: None,
            sent_at_ms: 5000,
        };
        let upload = seal_send_tab_payload(&payload, &key).unwrap();
        assert!(!upload.encrypted_payload_b64.contains("rust-lang.org"));

        let item = RelaySendTabItem {
            seq: 1,
            id: upload.id.clone(),
            target_device_id: upload.target_device_id.clone(),
            payload: serde_json::to_value(&upload).unwrap(),
            created_at_ms: 5001,
        };
        let opened = open_send_tab_payload(&item, &key).unwrap();
        assert_eq!(opened, payload);

        // Rejects unsafe URLs before encryption
        let mut bad = payload;
        bad.url = "javascript:alert(1)".into();
        assert!(seal_send_tab_payload(&bad, &key).is_err());
    }

    #[derive(Default)]
    struct MockRelayState {
        rooms: BTreeMap<String, (String, Vec<RelayPairingMessage>)>,
        deltas: BTreeMap<String, Vec<(u64, Vec<u8>)>>,
        checkpoints: BTreeMap<String, (String, u64, Vec<u8>)>,
        send_tabs: BTreeMap<String, Vec<RelaySendTabItem>>,
    }

    fn spawn_mock_relay() -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let state = Arc::new(Mutex::new(MockRelayState::default()));

        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut req_line = String::new();
                        if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
                            continue;
                        }
                        let mut parts = req_line.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let target = parts.next().unwrap_or("/");
                        let (path, query) = target.split_once('?').unwrap_or((target, ""));
                        let mut content_len = 0usize;
                        let mut headers = BTreeMap::<String, String>::new();
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).is_err() {
                                break;
                            }
                            let trimmed = line.trim_end_matches(['\r', '\n']);
                            if trimmed.is_empty() {
                                break;
                            }
                            if let Some((k, v)) = trimmed.split_once(':') {
                                let kl = k.trim().to_ascii_lowercase();
                                if kl == "content-length" {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                                headers.insert(kl, v.trim().to_string());
                            }
                        }
                        let mut body = vec![0u8; content_len];
                        if content_len > 0 {
                            let _ = std::io::Read::read_exact(&mut reader, &mut body);
                        }

                        let mut st = state.lock().unwrap();
                        let (status, extra_hdrs, resp_body): (u16, Vec<(&str, String)>, Vec<u8>) =
                            if method == "GET" && path == "/health" {
                                (
                                    200,
                                    vec![("Content-Type", "application/json".into())],
                                    serde_json::to_vec(&serde_json::json!({
                                        "status": "ok",
                                        "service": "aether-sync-server",
                                        "version": 2,
                                        "timestampMs": 123456
                                    }))
                                    .unwrap(),
                                )
                            } else if method == "POST" && path == "/v2/pair/create" {
                                let token = hex_encode_bytes(&*random_sync_root_key());
                                let room = "room0123456789abcdef".to_string();
                                st.rooms.insert(room.clone(), (token.clone(), Vec::new()));
                                (
                                    201,
                                    vec![("Content-Type", "application/json".into())],
                                    serde_json::to_vec(&serde_json::json!({
                                        "roomId": room,
                                        "roomToken": token,
                                        "ttlSecs": 180,
                                        "expiresAtMs": 9999999,
                                        "maxAttempts": 3
                                    }))
                                    .unwrap(),
                                )
                            } else if let Some(rest) = path.strip_prefix("/v2/pair/") {
                                let is_msg = rest.ends_with("/msg");
                                let room = rest.trim_end_matches("/msg");
                                let supplied =
                                    headers.get("x-pairing-token").cloned().unwrap_or_default();
                                if headers.contains_key("x-pairing-code") {
                                    (
                                        400,
                                        vec![("Content-Type", "application/json".into())],
                                        br#"{"error":"legacy X-Pairing-Code rejected"}"#.to_vec(),
                                    )
                                } else if !is_msg && method == "DELETE" {
                                    match st.rooms.get(room) {
                                        Some((expected_tok, _)) if expected_tok == &supplied => {
                                            st.rooms.remove(room);
                                            (
                                                200,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "deleted": true,
                                                    "roomId": room
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        Some(_) => (
                                            403,
                                            vec![("Content-Type", "application/json".into())],
                                            br#"{"error":"invalid pairing token"}"#.to_vec(),
                                        ),
                                        None => (
                                            404,
                                            vec![("Content-Type", "application/json".into())],
                                            br#"{"error":"room not found"}"#.to_vec(),
                                        ),
                                    }
                                } else {
                                    match st.rooms.get_mut(room) {
                                        Some((expected_tok, msgs)) if expected_tok == &supplied => {
                                            if method == "POST" {
                                                let v: serde_json::Value =
                                                    serde_json::from_slice(&body).unwrap();
                                                let seq = msgs.len() as u64 + 1;
                                                msgs.push(RelayPairingMessage {
                                                    seq,
                                                    sender_role: v["senderRole"]
                                                        .as_str()
                                                        .unwrap_or("peer")
                                                        .into(),
                                                    payload_b64: v["payloadB64"]
                                                        .as_str()
                                                        .unwrap_or("")
                                                        .into(),
                                                    created_at_ms: 1000 + seq,
                                                });
                                                (
                                                    201,
                                                    vec![("Content-Type", "application/json".into())],
                                                    serde_json::to_vec(&serde_json::json!({
                                                        "roomId": room,
                                                        "seq": seq,
                                                        "expiresAtMs": 9999999
                                                    }))
                                                    .unwrap(),
                                                )
                                            } else {
                                                let since = query
                                                    .split('&')
                                                    .find_map(|p| p.strip_prefix("since_seq="))
                                                    .and_then(|s| s.parse::<u64>().ok())
                                                    .unwrap_or(0);
                                                let filtered: Vec<_> = msgs
                                                    .iter()
                                                    .filter(|m| m.seq > since)
                                                    .cloned()
                                                    .collect();
                                                (
                                                    200,
                                                    vec![("Content-Type", "application/json".into())],
                                                    serde_json::to_vec(&serde_json::json!({
                                                        "roomId": room,
                                                        "expiresAtMs": 9999999,
                                                        "messages": filtered
                                                    }))
                                                    .unwrap(),
                                                )
                                            }
                                        }
                                        Some(_) => (
                                            403,
                                            vec![("Content-Type", "application/json".into())],
                                            br#"{"error":"invalid pairing token"}"#.to_vec(),
                                        ),
                                        None => (
                                            404,
                                            vec![("Content-Type", "application/json".into())],
                                            br#"{"error":"room not found"}"#.to_vec(),
                                        ),
                                    }
                                }
                            } else if let Some(rest) = path.strip_prefix("/v2/ns/") {
                                let auth_ok = headers
                                    .get("authorization")
                                    .is_some_and(|a| a.starts_with("Bearer "));
                                if !auth_ok {
                                    (401, vec![], br#"{"error":"unauthorized"}"#.to_vec())
                                } else {
                                    let (ns, resource) = rest.split_once('/').unwrap_or((rest, ""));
                                    match (resource, method) {
                                        ("deltas", "POST") => {
                                            let list = st.deltas.entry(ns.to_string()).or_default();
                                            let seq = list.len() as u64 + 1;
                                            let digest = hex_encode_bytes(&Sha256::digest(&body));
                                            list.push((seq, body.clone()));
                                            (
                                                201,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "seq": seq,
                                                    "bytes": body.len(),
                                                    "sha256": digest,
                                                    "createdAtMs": 2000 + seq
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        ("deltas", "GET") => {
                                            let since = query
                                                .split('&')
                                                .find_map(|p| p.strip_prefix("since_seq="))
                                                .and_then(|s| s.parse::<u64>().ok())
                                                .unwrap_or(0);
                                            let list =
                                                st.deltas.get(ns).cloned().unwrap_or_default();
                                            let head = list.last().map_or(0, |(s, _)| *s);
                                            let out: Vec<_> = list
                                                .into_iter()
                                                .filter(|(s, _)| *s > since)
                                                .map(|(s, b)| {
                                                    serde_json::json!({
                                                        "seq": s,
                                                        "bytes": b.len(),
                                                        "sha256": hex_encode_bytes(&Sha256::digest(&b)),
                                                        "createdAtMs": 2000 + s,
                                                        "payloadB64": B64.encode(b)
                                                    })
                                                })
                                                .collect();
                                            (
                                                200,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "sinceSeq": since,
                                                    "headSeq": head,
                                                    "compactedBeforeSeq": 0,
                                                    "deltas": out
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        ("checkpoint", "GET") => match st.checkpoints.get(ns) {
                                            Some((etag, seq, data)) => (
                                                200,
                                                vec![
                                                    (
                                                        "Content-Type",
                                                        "application/octet-stream".into(),
                                                    ),
                                                    ("ETag", etag.clone()),
                                                    ("X-Checkpoint-Seq", seq.to_string()),
                                                ],
                                                data.clone(),
                                            ),
                                            None => {
                                                (404, vec![], br#"{"error":"not found"}"#.to_vec())
                                            }
                                        },
                                        ("checkpoint", "PUT") => {
                                            let if_match =
                                                headers.get("if-match").map(String::as_str);
                                            let through = headers
                                                .get("x-compacted-through-seq")
                                                .and_then(|s| s.parse::<u64>().ok())
                                                .unwrap_or(0);
                                            let conflict = st.checkpoints.get(ns).is_some_and(
                                                |(cur, _, _)| if_match != Some(cur.as_str()),
                                            );
                                            if conflict {
                                                let cur = st.checkpoints[ns].0.clone();
                                                (
                                                    412,
                                                    vec![
                                                        ("Content-Type", "application/json".into()),
                                                        ("ETag", cur.clone()),
                                                    ],
                                                    serde_json::to_vec(&serde_json::json!({
                                                        "error": "etag mismatch",
                                                        "currentEtag": cur
                                                    }))
                                                    .unwrap(),
                                                )
                                            } else {
                                                let next_etag =
                                                    format!("\"ckpt-{through}-{}\"", body.len());
                                                st.checkpoints.insert(
                                                    ns.to_string(),
                                                    (next_etag.clone(), through, body.clone()),
                                                );
                                                (
                                                    200,
                                                    vec![
                                                        ("Content-Type", "application/json".into()),
                                                        ("ETag", next_etag.clone()),
                                                    ],
                                                    serde_json::to_vec(&serde_json::json!({
                                                        "namespaceId": ns,
                                                        "etag": next_etag,
                                                        "compactedThroughSeq": through,
                                                        "prunedDeltas": 1,
                                                        "bytes": body.len()
                                                    }))
                                                    .unwrap(),
                                                )
                                            }
                                        }
                                        ("send-tab", "POST") => {
                                            let v: serde_json::Value =
                                                serde_json::from_slice(&body).unwrap();
                                            let inbox =
                                                st.send_tabs.entry(ns.to_string()).or_default();
                                            let seq = inbox.len() as u64 + 1;
                                            let id = v["id"].as_str().unwrap_or("tab").to_string();
                                            inbox.push(RelaySendTabItem {
                                                seq,
                                                id: id.clone(),
                                                target_device_id: v
                                                    .get("targetDeviceId")
                                                    .and_then(|t| t.as_str())
                                                    .map(str::to_string),
                                                payload: v,
                                                created_at_ms: 3000 + seq,
                                            });
                                            (
                                                201,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "id": id,
                                                    "seq": seq,
                                                    "createdAtMs": 3000 + seq
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        ("send-tab", "GET") => {
                                            let consume = query.contains("consume=true");
                                            let inbox = st.send_tabs.get_mut(ns);
                                            let items = match inbox {
                                                Some(list) => {
                                                    let cloned = list.clone();
                                                    if consume {
                                                        list.clear();
                                                    }
                                                    cloned
                                                }
                                                None => Vec::new(),
                                            };
                                            let head = items.last().map_or(0, |i| i.seq);
                                            (
                                                200,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "headSeq": head,
                                                    "items": items
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        _ => (404, vec![], br#"{"error":"not found"}"#.to_vec()),
                                    }
                                }
                            } else {
                                (404, vec![], br#"{"error":"not found"}"#.to_vec())
                            };

                        let mut head = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                            resp_body.len()
                        );
                        for (k, v) in extra_hdrs {
                            head.push_str(&format!("{k}: {v}\r\n"));
                        }
                        head.push_str("\r\n");
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&resp_body);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        (format!("http://{addr}"), stop, handle)
    }

    #[test]
    fn relay_v2_client_exercises_full_wire_protocol_against_mock_server() {
        let (base_url, stop, handle) = spawn_mock_relay();
        // Default client must reject loopback HTTP!
        assert!(SyncRelayV2Client::new(&base_url, false, None).is_err());

        let client = SyncRelayV2Client::new(&base_url, true, None).unwrap();
        let health = client.health().unwrap();
        assert_eq!(health.status, "ok");
        assert_eq!(health.version, 2);

        // Full zero-knowledge X25519 DH pairing exchange (relay sees only roomToken, pkA, pkB, macB, ciphertext)
        let (kdf, root_key, ns) =
            derive_sync_pairing_keys("pair-relay-full-roundtrip", false).unwrap();
        let salt = validate_sync_kdf_meta(&kdf).unwrap();
        let subkeys = derive_sync_subkeys(&root_key, &salt).unwrap();
        let bearer = derive_relay_bearer_token(&root_key, &salt).unwrap();

        let room = client.pair_create(Some(120)).unwrap();
        let pairing_secret = generate_pairing_secret();
        let kp_a = X25519KeypairBytes::generate();
        let (kp_b, joiner_hello_b64) =
            build_joiner_hello(&pairing_secret, &room.room_id).unwrap();

        let p_b = client
            .pair_post_msg(&room.room_id, &room.room_token, "joiner_hello", &joiner_hello_b64)
            .unwrap();
        assert_eq!(p_b.seq, 1);

        let fetched_b = client
            .pair_get_msg(&room.room_id, &room.room_token, 0)
            .unwrap();
        assert_eq!(fetched_b.messages.len(), 1);

        let bundle = PairingKeyBundle {
            version: 1,
            namespace_id: ns.clone(),
            kdf: kdf.clone(),
            root_key_b64: B64.encode(*root_key),
            sender_device_id: "dev-a".into(),
            relay_url: Some(base_url.clone()),
            created_at_ms: 1000,
        };
        let init_bundle_b64 = complete_initiator_bundle(
            &bundle,
            &kp_a.secret,
            &fetched_b.messages[0].payload_b64,
            &pairing_secret,
            &room.room_id,
        )
        .unwrap();
        let p_a = client
            .pair_post_msg(
                &room.room_id,
                &room.room_token,
                "initiator_bundle",
                &init_bundle_b64,
            )
            .unwrap();
        assert_eq!(p_a.seq, 2);

        let fetched_a = client
            .pair_get_msg(&room.room_id, &room.room_token, 1)
            .unwrap();
        assert_eq!(fetched_a.messages.len(), 1);
        let recovered = open_initiator_bundle(
            &fetched_a.messages[0].payload_b64,
            &kp_b.secret,
            &pairing_secret,
            &room.room_id,
        )
        .unwrap();
        assert_eq!(recovered.namespace_id, ns);

        // Wrong room token rejected by server
        assert!(client.pair_get_msg(&room.room_id, "wrong-room-token", 0).is_err());

        // Delete/consume room cleanly
        let del = client.pair_delete_room(&room.room_id, &room.room_token).unwrap();
        assert!(del.deleted);
        assert!(client.pair_get_msg(&room.room_id, &room.room_token, 0).is_err());

        // Delta push + pull
        let pushed = client
            .push_deltas(&ns, &bearer, b"AED2-encrypted-blob")
            .unwrap();
        assert_eq!(pushed.seq, 1);
        let pulled = client.pull_deltas(&ns, &bearer, 0, Some(50)).unwrap();
        assert_eq!(pulled.head_seq, 1);
        assert_eq!(pulled.deltas.len(), 1);
        assert_eq!(
            B64.decode(&pulled.deltas[0].payload_b64).unwrap(),
            b"AED2-encrypted-blob"
        );

        // Checkpoint ETag CAS
        assert!(client.get_checkpoint(&ns, &bearer).unwrap().is_none());
        let PutCheckpointOutcome::Success(ck1) = client
            .put_checkpoint(&ns, &bearer, b"CKPT-1", None, Some(1))
            .unwrap()
        else {
            panic!("expected initial checkpoint success");
        };
        let got_ck = client.get_checkpoint(&ns, &bearer).unwrap().unwrap();
        assert_eq!(got_ck.bytes, b"CKPT-1");
        assert_eq!(got_ck.etag.as_deref(), Some(ck1.etag.as_str()));

        // Stale ETag -> 412 PreconditionFailed
        match client
            .put_checkpoint(&ns, &bearer, b"CKPT-2", Some("\"stale\""), Some(1))
            .unwrap()
        {
            PutCheckpointOutcome::PreconditionFailed { current_etag } => {
                assert_eq!(current_etag.as_deref(), Some(ck1.etag.as_str()));
            }
            other => panic!("expected 412 conflict, got {other:?}"),
        }

        // Send-Tab push + consume poll
        let st_upload = seal_send_tab_payload(
            &SendTabPayload {
                id: "st-1".into(),
                url: "https://example.org/article".into(),
                title: "Article".into(),
                sender_device_id: "dev-a".into(),
                target_device_id: Some("dev-b".into()),
                target_workspace_id: None,
                sent_at_ms: 4000,
            },
            &subkeys.enc_key,
        )
        .unwrap();
        let st_res = client.send_tab(&ns, &bearer, &st_upload).unwrap();
        assert_eq!(st_res.seq, 1);

        let polled = client
            .poll_sent_tabs(&ns, &bearer, 0, Some("dev-b"), true)
            .unwrap();
        assert_eq!(polled.items.len(), 1);
        let opened_tab = open_send_tab_payload(&polled.items[0], &subkeys.enc_key).unwrap();
        assert_eq!(opened_tab.url, "https://example.org/article");

        let polled_again = client
            .poll_sent_tabs(&ns, &bearer, 0, Some("dev-b"), false)
            .unwrap();
        assert!(polled_again.items.is_empty());

        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn x25519_pairing_relay_cannot_decrypt_and_mitm_tampering_fails() {
        let (kdf, root_key, ns) =
            derive_sync_pairing_keys("zero-knowledge-x25519-pairing-test", false).unwrap();
        let room_id = "0123456789abcdef0123456789abcdef";
        let pairing_secret = generate_pairing_secret();
        let kp_a = X25519KeypairBytes::generate();
        let (kp_b, joiner_hello_b64) = build_joiner_hello(&pairing_secret, room_id).unwrap();

        let bundle = PairingKeyBundle {
            version: 1,
            namespace_id: ns.clone(),
            kdf,
            root_key_b64: B64.encode(*root_key),
            sender_device_id: "dev-a".into(),
            relay_url: Some("https://relay.example.com".into()),
            created_at_ms: 1_700_000_000_000,
        };
        let init_bundle_b64 = complete_initiator_bundle(
            &bundle,
            &kp_a.secret,
            &joiner_hello_b64,
            &pairing_secret,
            room_id,
        )
        .unwrap();

        // 1. Happy path succeeds
        let opened =
            open_initiator_bundle(&init_bundle_b64, &kp_b.secret, &pairing_secret, room_id).unwrap();
        assert_eq!(opened, bundle);

        // 2. Relay/eavesdropper holding ALL server-seen transcript values (roomId, roomToken, pkA, pkB, macB, nonce, ciphertext)
        //    WITHOUT pairing_secret CANNOT decrypt (even if it guesses a secret or runs its own X25519 keypair!).
        let fake_secret = generate_pairing_secret();
        let attacker_kp = X25519KeypairBytes::generate();
        assert!(
            open_initiator_bundle(&init_bundle_b64, &attacker_kp.secret, &pairing_secret, room_id)
                .is_err(),
            "attacker without skB must not decrypt even with pairing_secret"
        );
        assert!(
            open_initiator_bundle(&init_bundle_b64, &kp_b.secret, &fake_secret, room_id).is_err(),
            "attacker with wrong pairing_secret must not decrypt even with skB"
        );
        assert!(
            verify_joiner_hello(&joiner_hello_b64, &fake_secret, room_id).is_err(),
            "relay without pairing_secret cannot verify or forge macB"
        );

        // 3. MITM tampering pkB in joiner_hello fails macB constant-time verification
        let mut hello_json: JoinerHelloMessage =
            serde_json::from_slice(&B64.decode(&joiner_hello_b64).unwrap()).unwrap();
        let mitm_kp = X25519KeypairBytes::generate();
        hello_json.pk_b = B64.encode(mitm_kp.public);
        let tampered_hello_b64 = B64.encode(serde_json::to_vec(&hello_json).unwrap());
        assert!(
            complete_initiator_bundle(
                &bundle,
                &kp_a.secret,
                &tampered_hello_b64,
                &pairing_secret,
                room_id
            )
            .is_err(),
            "MITM substituting pkB must fail macB verification"
        );

        // 4. MITM tampering pkA in initiator_bundle fails AES-GCM/AAD authentication
        let mut init_json: InitiatorBundleMessage =
            serde_json::from_slice(&B64.decode(&init_bundle_b64).unwrap()).unwrap();
        init_json.pk_a = B64.encode(mitm_kp.public);
        let tampered_init_b64 = B64.encode(serde_json::to_vec(&init_json).unwrap());
        assert!(
            open_initiator_bundle(&tampered_init_b64, &kp_b.secret, &pairing_secret, room_id)
                .is_err(),
            "MITM substituting pkA must fail unsealing"
        );

        // 5. MITM flipping a bit in ciphertext fails AES-GCM
        let mut init_json2: InitiatorBundleMessage =
            serde_json::from_slice(&B64.decode(&init_bundle_b64).unwrap()).unwrap();
        let mut ct = B64.decode(&init_json2.ciphertext).unwrap();
        let last = ct.len() - 1;
        ct[last] ^= 0x01;
        init_json2.ciphertext = B64.encode(ct);
        let tampered_ct_b64 = B64.encode(serde_json::to_vec(&init_json2).unwrap());
        assert!(
            open_initiator_bundle(&tampered_ct_b64, &kp_b.secret, &pairing_secret, room_id)
                .is_err(),
            "MITM tampering ciphertext must fail unsealing"
        );

        // 6. MITM tampering room_id (AAD/salt binding) fails
        assert!(
            open_initiator_bundle(
                &init_bundle_b64,
                &kp_b.secret,
                &pairing_secret,
                "ffffffffffffffffffffffffffffffff"
            )
            .is_err(),
            "wrong room_id must fail unsealing"
        );
    }
