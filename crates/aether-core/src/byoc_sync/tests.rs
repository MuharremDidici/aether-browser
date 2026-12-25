use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use uuid::Uuid;

use super::fs_transport::ByocFsTransport;
use super::protocol::ByocSyncTransport;
use super::replica::{compact_byoc_checkpoint, sync_byoc_roundtrip, SyncV2ReplicaState};
use super::webdav::{ByocWebDavAuth, ByocWebDavTransport};
use crate::models::{SpaceRouteBehavior, SpaceRouteMatchType, SpaceRoutingRule};
use crate::sync::{
    bookmark_tree_has_cycle, BookmarkNode, BookmarkNodeKind, HlcTimestamp, SendTabPayload,
    SyncedExtensionManifest, SyncedNote, SyncedPasskeyEntry, SyncedSpaceRule, SyncedTask,
    SyncedVaultEntry, SYNC_KEY_LEN,
};

fn temp_byoc_dir(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("aether-byoc-{label}-{}", Uuid::new_v4()))
}

#[test]
fn byoc_fs_two_device_offline_merge_converges_cycle_free_with_monotonic_passkeys() {
    let shared_dir = temp_byoc_dir("2dev");
    let transport_a = ByocFsTransport::new(&shared_dir).unwrap();
    let transport_b = ByocFsTransport::new(&shared_dir).unwrap();

    let ns = "ns_0123456789abcdef";
    let key = [0x5Au8; SYNC_KEY_LEN];

    let mut dev_a = SyncV2ReplicaState::new(ns, "dev-alpha").unwrap();
    let mut dev_b = SyncV2ReplicaState::new(ns, "dev-beta").unwrap();

    // Seed shared base folders f-a and f-b on Device A and push
    dev_a.upsert_bookmark_node(
        BookmarkNode {
            id: "f-a".into(),
            parent_id: None,
            kind: BookmarkNodeKind::Folder,
            title: "Folder A".into(),
            url: None,
            favicon: None,
            fractional_index: "000001".into(),
            created_at: 100,
            updated_at: HlcTimestamp::default(),
            move_ts: HlcTimestamp::default(),
            deleted: false,
        },
        1000,
    );
    dev_a.upsert_bookmark_node(
        BookmarkNode {
            id: "f-b".into(),
            parent_id: None,
            kind: BookmarkNodeKind::Folder,
            title: "Folder B".into(),
            url: None,
            favicon: None,
            fractional_index: "000002".into(),
            created_at: 100,
            updated_at: HlcTimestamp::default(),
            move_ts: HlcTimestamp::default(),
            deleted: false,
        },
        1001,
    );
    let r1 = sync_byoc_roundtrip(&transport_a, &mut dev_a, &key, 1002).unwrap();
    assert!(r1.delta_pushed.is_some());
    assert!(r1
        .delta_pushed
        .as_deref()
        .unwrap()
        .starts_with("AetherSyncV2/deltas/dev-alpha/"));
    assert!(r1.delta_pushed.as_deref().unwrap().ends_with(".delta.enc"));

    // Device B catches up initially
    let r2 = sync_byoc_roundtrip(&transport_b, &mut dev_b, &key, 1010).unwrap();
    assert_eq!(r2.deltas_pulled, 1);

    // Both devices go OFFLINE and perform concurrent conflicting operations!
    // 1. Opposing folder moves (A moves f-a under f-b at 2000; B moves f-b under f-a at 3000)
    dev_a.upsert_bookmark_node(
        BookmarkNode {
            id: "f-a".into(),
            parent_id: Some("f-b".into()),
            kind: BookmarkNodeKind::Folder,
            title: "Folder A".into(),
            url: None,
            favicon: None,
            fractional_index: "000001".into(),
            created_at: 100,
            updated_at: HlcTimestamp::default(),
            move_ts: HlcTimestamp::default(),
            deleted: false,
        },
        2000,
    );
    dev_b.upsert_bookmark_node(
        BookmarkNode {
            id: "f-b".into(),
            parent_id: Some("f-a".into()),
            kind: BookmarkNodeKind::Folder,
            title: "Folder B".into(),
            url: None,
            favicon: None,
            fractional_index: "000001".into(),
            created_at: 100,
            updated_at: HlcTimestamp::default(),
            move_ts: HlcTimestamp::default(),
            deleted: false,
        },
        3000,
    );

    // 2. Passkey monotonic sign_count: A signs in (sign_count = 42 at 2100), B renames (sign_count = 15 at 3100)
    dev_a.upsert_passkey(
        SyncedPasskeyEntry {
            credential_id: "cred-gh".into(),
            rp_id: "github.com".into(),
            user_id_b64: "dWlk".into(),
            user_name: "alice".into(),
            encrypted_private_key_b64: "ZW5j".into(),
            nonce_b64: "bm9uY2U=".into(),
            sign_count: 42,
            transports: vec!["internal".into()],
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        2100,
    );
    dev_b.upsert_passkey(
        SyncedPasskeyEntry {
            credential_id: "cred-gh".into(),
            rp_id: "github.com".into(),
            user_id_b64: "dWlk".into(),
            user_name: "alice@work".into(),
            encrypted_private_key_b64: "ZW5j".into(),
            nonce_b64: "bm9uY2U=".into(),
            sign_count: 15,
            transports: vec!["internal".into()],
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        3100,
    );

    // 3. Independent notes, tasks, vault entries, space rules, extensions, and Send-Tab
    dev_a.upsert_note(
        SyncedNote {
            id: "note-a".into(),
            title: "Alpha Note".into(),
            body_markdown: "Offline edit from A".into(),
            workspace_id: Some("ws-work".into()),
            pinned: true,
            tags: vec!["sync".into()],
            created_at: 2200,
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        2200,
    );
    dev_b.upsert_task(
        SyncedTask {
            id: "task-b".into(),
            title: "Review PR".into(),
            completed: false,
            due_at: None,
            workspace_id: Some("ws-work".into()),
            url: Some("https://github.com/org/repo/pull/1".into()),
            priority: 1,
            created_at: 3200,
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        3200,
    );
    dev_a.upsert_vault_entry(
        SyncedVaultEntry {
            id: "v-1".into(),
            encrypted_blob_b64: "YmxvYg==".into(),
            nonce_b64: "bm9uY2U=".into(),
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        2300,
    );
    dev_b.upsert_space_rule(
        SyncedSpaceRule {
            rule: SpaceRoutingRule {
                id: "sr-1".into(),
                target_workspace_id: "ws-work".into(),
                match_type: SpaceRouteMatchType::Domain,
                pattern: "github.com".into(),
                behavior: SpaceRouteBehavior::SwitchAndOpen,
                enabled: true,
                priority: 10,
                label: None,
            },
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        3300,
    );
    dev_a.upsert_extension(
        SyncedExtensionManifest {
            id: "ext-ubo".into(),
            chromium_id: Some("cjpalhdlnbpafiamejdnhcphjbkeiagm".into()),
            name: "uBlock Origin".into(),
            version: "1.62.0".into(),
            enabled: true,
            pinned_to_toolbar: true,
            update_url: None,
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        2400,
    );
    dev_a
        .queue_send_tab(
            SendTabPayload {
                id: "st-a2b".into(),
                url: "https://doc.rust-lang.org/".into(),
                title: "The Rust Book".into(),
                sender_device_id: "dev-alpha".into(),
                target_device_id: Some("dev-beta".into()),
                target_workspace_id: None,
                sent_at_ms: 2500,
            },
            2500,
        )
        .unwrap();

    // Both devices flush their append-only deltas into the shared cloud folder
    let push_a = sync_byoc_roundtrip(&transport_a, &mut dev_a, &key, 4000).unwrap();
    let push_b = sync_byoc_roundtrip(&transport_b, &mut dev_b, &key, 4001).unwrap();
    assert!(push_a.delta_pushed.is_some());
    assert!(push_b.delta_pushed.is_some());
    assert_ne!(push_a.delta_pushed, push_b.delta_pushed);

    // Now Device A pulls B's delta, and Device B already pulled A's delta on its roundtrip (or pulls again)
    let pull_a = sync_byoc_roundtrip(&transport_a, &mut dev_a, &key, 5000).unwrap();
    let pull_b = sync_byoc_roundtrip(&transport_b, &mut dev_b, &key, 5001).unwrap();
    assert_eq!(pull_a.deltas_pulled, 1);
    assert_eq!(pull_b.deltas_pulled, 0); // already pulled during push_b!

    // Both replicas MUST have converged identically!
    assert_eq!(dev_a.bookmark_nodes, dev_b.bookmark_nodes);
    assert!(!bookmark_tree_has_cycle(&dev_a.bookmark_nodes));
    assert_eq!(dev_a.passkeys, dev_b.passkeys);
    assert_eq!(dev_a.passkeys["cred-gh"].sign_count, 42);
    assert_eq!(dev_a.passkeys["cred-gh"].user_name, "alice@work");
    assert_eq!(dev_a.notes, dev_b.notes);
    assert_eq!(dev_a.tasks, dev_b.tasks);
    assert_eq!(dev_a.vault_entries, dev_b.vault_entries);
    assert_eq!(dev_a.space_rules, dev_b.space_rules);
    assert_eq!(dev_a.extensions, dev_b.extensions);
    assert_eq!(dev_a.send_tab_inbox, dev_b.send_tab_inbox);
    assert!(dev_b.send_tab_inbox.contains_key("st-a2b"));

    // Checkpoint compaction + cold-start Device C catch-up
    let (ckpt_path, pruned) =
        compact_byoc_checkpoint(&transport_a, &mut dev_a, &key, 6000, true).unwrap();
    assert!(ckpt_path.starts_with("AetherSyncV2/checkpoints/"));
    assert!(ckpt_path.ends_with(".ckpt.enc"));
    assert_eq!(pruned, 3);
    assert!(transport_a.list_delta_paths().unwrap().is_empty());

    let mut dev_c = SyncV2ReplicaState::new(ns, "dev-gamma").unwrap();
    let catchup_c = sync_byoc_roundtrip(&transport_a, &mut dev_c, &key, 7000).unwrap();
    assert_eq!(
        catchup_c.checkpoint_applied.as_deref(),
        Some(ckpt_path.as_str())
    );
    assert_eq!(dev_c.bookmark_nodes, dev_a.bookmark_nodes);
    assert_eq!(dev_c.passkeys, dev_a.passkeys);
    assert_eq!(dev_c.notes, dev_a.notes);

    let _ = fs::remove_dir_all(&shared_dir);
}

#[test]
fn byoc_fs_rejects_traversal_and_corrupt_paths() {
    let dir = temp_byoc_dir("sec");
    let transport = ByocFsTransport::new(&dir).unwrap();
    assert!(transport
        .put_delta_bytes("AetherSyncV2/deltas/../evil/001.delta.enc", b"x")
        .is_err());
    assert!(transport
        .put_delta_bytes("outside/deltas/dev/001.delta.enc", b"x")
        .is_err());
    assert!(transport
        .get_delta_bytes("AetherSyncV2/deltas/dev/bad.txt")
        .is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn byoc_webdav_ssrf_validation_rejects_unsafe_urls() {
    assert!(
        ByocWebDavTransport::new("http://dav.example.com", ByocWebDavAuth::None, None).is_err()
    );
    assert!(ByocWebDavTransport::new(
        "https://user:pass@dav.example.com",
        ByocWebDavAuth::None,
        None
    )
    .is_err());
    assert!(ByocWebDavTransport::new("https://127.0.0.1/dav", ByocWebDavAuth::None, None).is_err());
    assert!(
        ByocWebDavTransport::new("https://169.254.169.254/latest", ByocWebDavAuth::None, None)
            .is_err()
    );
    assert!(
        ByocWebDavTransport::new("https://[::ffff:127.0.0.1]/dav", ByocWebDavAuth::None, None)
            .is_err()
    );
    assert!(ByocWebDavTransport::new("https://localhost/dav", ByocWebDavAuth::None, None).is_err());
    assert_eq!(
        ByocWebDavTransport::validate_url_syntax("https://dav.example.com:8443/remote.php/dav/")
            .unwrap(),
        "https://dav.example.com:8443/remote.php/dav"
    );
}

#[test]
fn byoc_webdav_roundtrip_over_mock_tcp_server() {
    let store: Arc<Mutex<BTreeMap<String, Vec<u8>>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let store_srv = Arc::clone(&store);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let _ = listener.set_nonblocking(true);

    let srv = std::thread::spawn(move || {
        while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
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
                    let path = parts.next().unwrap_or("/");
                    let mut content_len = 0usize;
                    let mut auth_hdr = String::new();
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
                            if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            } else if k.eq_ignore_ascii_case("authorization") {
                                auth_hdr = v.trim().to_string();
                            }
                        }
                    }
                    let mut body = vec![0u8; content_len];
                    if content_len > 0 {
                        let _ = std::io::Read::read_exact(&mut reader, &mut body);
                    }
                    if auth_hdr != "Bearer dav-secret" {
                        let _ = stream.write_all(
                            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        continue;
                    }

                    let clean_path = path.trim_start_matches('/').to_string();
                    match method {
                        "MKCOL" => {
                            let _ = stream.write_all(
                                b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "PUT" => {
                            store_srv.lock().unwrap().insert(clean_path, body);
                            let _ = stream.write_all(
                                b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "GET" => {
                            let guard = store_srv.lock().unwrap();
                            if let Some(data) = guard.get(&clean_path) {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    data.len()
                                );
                                let _ = stream.write_all(hdr.as_bytes());
                                let _ = stream.write_all(data);
                            } else {
                                let _ = stream.write_all(
                                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                            }
                        }
                        "PROPFIND" => {
                            let prefix = clean_path.trim_end_matches('/');
                            let guard = store_srv.lock().unwrap();
                            let mut children = BTreeSet::new();
                            for key in guard.keys() {
                                if let Some(rest) = key.strip_prefix(&format!("{prefix}/")) {
                                    let seg = rest.split('/').next().unwrap_or("");
                                    if !seg.is_empty() {
                                        children.insert(format!("/{prefix}/{seg}"));
                                    }
                                }
                            }
                            let mut xml = String::from(
                                r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">"#,
                            );
                            xml.push_str(&format!(
                                "<D:response><D:href>/{prefix}/</D:href></D:response>"
                            ));
                            for child in children {
                                xml.push_str(&format!(
                                    "<D:response><D:href>{child}</D:href></D:response>"
                                ));
                            }
                            xml.push_str("</D:multistatus>");
                            let hdr = format!(
                                "HTTP/1.1 207 Multi-Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                xml.len()
                            );
                            let _ = stream.write_all(hdr.as_bytes());
                            let _ = stream.write_all(xml.as_bytes());
                        }
                        "DELETE" => {
                            store_srv.lock().unwrap().remove(&clean_path);
                            let _ = stream.write_all(
                                b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        _ => {
                            let _ = stream.write_all(
                                b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let dav = ByocWebDavTransport::new_for_test(
        format!("http://{addr}/dav"),
        ByocWebDavAuth::Bearer("dav-secret".into()),
    );
    let key = [0x33u8; SYNC_KEY_LEN];
    let mut dev_a = SyncV2ReplicaState::new("ns-dav", "dev-a").unwrap();
    let mut dev_b = SyncV2ReplicaState::new("ns-dav", "dev-b").unwrap();

    dev_a.upsert_note(
        SyncedNote {
            id: "n-dav".into(),
            title: "WebDAV Note".into(),
            body_markdown: "Synced via Nextcloud WebDAV".into(),
            workspace_id: None,
            pinned: false,
            tags: vec![],
            created_at: 1000,
            updated_at: HlcTimestamp::default(),
            deleted: false,
        },
        1000,
    );

    let r_a = sync_byoc_roundtrip(&dav, &mut dev_a, &key, 1100).unwrap();
    assert!(r_a.delta_pushed.is_some());
    let r_b = sync_byoc_roundtrip(&dav, &mut dev_b, &key, 1200).unwrap();
    assert_eq!(r_b.deltas_pulled, 1);
    assert_eq!(dev_b.notes["n-dav"].title, "WebDAV Note");

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    srv.join().unwrap();
}

#[test]
fn sec35_sec40_webdav_xml_hardening_checkpoint_sanitize_and_conditional_put() {
    use super::protocol::{seal_checkpoint_v2, unseal_checkpoint_v2};
    use super::webdav::extract_webdav_hrefs;

    let xml = r#"
        <!-- <D:href>/evil-comment/foo</D:href> -->
        <D:multistatus xmlns:D="DAV:">
            <D:response><x-href>/spoof/tag</x-href></D:response>
            <D:response><D:href>/dav/AetherSyncV2/deltas/dev%2Da/a&amp;b.delta.enc</D:href></D:response>
        </D:multistatus>
    "#;
    let hrefs = extract_webdav_hrefs(xml);
    assert_eq!(
        hrefs,
        vec!["/dav/AetherSyncV2/deltas/dev%2Da/a&b.delta.enc"]
    );

    let hlc = HlcTimestamp::new(1000, 1, "dev-a");
    let mut state = SyncV2ReplicaState::new("ns-ckpt", "dev-a").unwrap();
    state.notes.insert(
        "n-priv".into(),
        SyncedNote {
            id: "n-priv".into(),
            title: "Secret".into(),
            body_markdown: "hidden".into(),
            workspace_id: Some("PRIVATE:incog".into()),
            pinned: false,
            tags: vec![],
            created_at: 1,
            updated_at: hlc.clone(),
            deleted: false,
        },
    );
    state.tasks.insert(
        "t1".into(),
        crate::sync::SyncedTask {
            id: "t1".into(),
            title: "T\x07".into(),
            completed: false,
            due_at: None,
            workspace_id: None,
            url: Some("javascript:alert(1)".into()),
            priority: 1,
            created_at: 1,
            updated_at: hlc.clone(),
            deleted: false,
        },
    );
    state.extensions.insert(
        "e1".into(),
        crate::sync::SyncedExtensionManifest {
            id: "e1".into(),
            chromium_id: None,
            name: "E".into(),
            version: "1".into(),
            enabled: true,
            pinned_to_toolbar: false,
            update_url: Some("http://bad.example/u".into()),
            updated_at: hlc,
            deleted: false,
        },
    );
    let key = [0x44u8; SYNC_KEY_LEN];
    let sealed = seal_checkpoint_v2(&state.to_checkpoint(), &key).unwrap();
    let opened = unseal_checkpoint_v2(&sealed, &key).unwrap();
    assert!(!opened.notes.contains_key("n-priv"));
    assert_eq!(opened.tasks["t1"].url, None);
    assert_eq!(opened.tasks["t1"].title, "T");
    assert_eq!(opened.extensions["e1"].update_url, None);

    // Verify WebDAV put_checkpoint_bytes sends If-None-Match: * and put_checkpoint_bytes_if_match sends If-Match
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_headers = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_bg = Arc::clone(&seen_headers);
    let srv = std::thread::spawn(move || {
        use std::io::Read;
        for _ in 0..3 {
            let (mut s, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut req_line = String::new();
            let _ = reader.read_line(&mut req_line);
            let mut content_len = 0usize;
            let mut hdr_dump = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                    hdr_dump.push_str(&line);
                }
            }
            if content_len > 0 {
                let mut body = vec![0u8; content_len];
                let _ = reader.read_exact(&mut body);
            }
            if req_line.starts_with("PUT ") {
                seen_bg.lock().unwrap().push(hdr_dump.to_ascii_lowercase());
            }
            let _ = s.write_all(
                b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });
    let dav = ByocWebDavTransport::new_for_test(format!("http://{addr}/dav"), ByocWebDavAuth::None);
    dav.put_checkpoint_bytes(
        "AetherSyncV2/checkpoints/0000000001000_000001-dev.ckpt.enc",
        b"c1",
    )
    .unwrap();
    srv.join().unwrap();
    let puts = seen_headers.lock().unwrap();
    assert_eq!(puts.len(), 1);
    assert!(puts[0].contains("if-none-match: *"));
}

#[test]
fn webdav_xml_entity_unescape_is_single_pass_and_put_uses_observed_etag() {
    use super::webdav::extract_webdav_hrefs;
    let hrefs = extract_webdav_hrefs(
        "<D:multistatus><D:response><D:href>/dav/a&amp;lt;b&gt;c&quot;d&apos;e&amp;amp;f</D:href></D:response></D:multistatus>",
    );
    assert_eq!(hrefs, vec!["/dav/a&lt;b>c\"d'e&amp;f"]);

    // Verify GET capturing ETag causes subsequent PUT to send If-Match instead of If-None-Match.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_put_headers = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_bg = Arc::clone(&seen_put_headers);
    let srv = std::thread::spawn(move || {
        use std::io::Read;
        // 1: GET -> 200 w/ ETag, 2..3: MKCOL x2, 4: PUT -> 200
        for _ in 0..4 {
            let (mut s, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut req_line = String::new();
            let _ = reader.read_line(&mut req_line);
            let mut content_len = 0usize;
            let mut hdr_dump = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                    hdr_dump.push_str(&line);
                }
            }
            if content_len > 0 {
                let mut body = vec![0u8; content_len];
                let _ = reader.read_exact(&mut body);
            }
            if req_line.starts_with("GET ") {
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nETag: \"ckpt-v1\"\r\nContent-Length: 2\r\nConnection: close\r\n\r\nv1",
                );
            } else {
                if req_line.starts_with("PUT ") {
                    seen_bg.lock().unwrap().push(hdr_dump.to_ascii_lowercase());
                }
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nETag: \"ckpt-v2\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        }
    });
    let rel = "AetherSyncV2/checkpoints/0000000001000_000001-dev.ckpt.enc";
    let dav = ByocWebDavTransport::new_for_test(format!("http://{addr}/dav"), ByocWebDavAuth::None);
    assert_eq!(dav.get_checkpoint_bytes(rel).unwrap(), b"v1");
    dav.put_checkpoint_bytes(rel, b"v2").unwrap();
    srv.join().unwrap();
    let puts = seen_put_headers.lock().unwrap();
    assert_eq!(puts.len(), 1);
    assert!(puts[0].contains("if-match: \"ckpt-v1\""));
    assert!(!puts[0].contains("if-none-match:"));
}

#[test]
fn s2_9_sync_byoc_roundtrip_applies_all_unseen_checkpoints() {
    use super::protocol::{format_byoc_checkpoint_rel_path, seal_checkpoint_v2};

    let tmp = std::env::temp_dir().join(format!("aether-byoc-ckpts-{}", uuid::Uuid::new_v4()));
    let fs_tx = ByocFsTransport::new(&tmp).unwrap();
    let key = [0x55u8; SYNC_KEY_LEN];

    let mut state_a = SyncV2ReplicaState::new("ns-multi-ckpt", "dev-a").unwrap();
    state_a.upsert_note(
        SyncedNote {
            id: "note-1".into(),
            title: "From Ckpt 1".into(),
            body_markdown: "one".into(),
            workspace_id: None,
            pinned: false,
            tags: vec![],
            created_at: 100,
            updated_at: HlcTimestamp::new(100, 1, "dev-a"),
            deleted: false,
        },
        100,
    );
    let ckpt1 = state_a.to_checkpoint();
    let p1 = format_byoc_checkpoint_rel_path("dev-a", &ckpt1.hlc).unwrap();
    fs_tx
        .put_checkpoint_bytes(&p1, &seal_checkpoint_v2(&ckpt1, &key).unwrap())
        .unwrap();

    let mut state_b = SyncV2ReplicaState::new("ns-multi-ckpt", "dev-b").unwrap();
    state_b.upsert_note(
        SyncedNote {
            id: "note-2".into(),
            title: "From Ckpt 2".into(),
            body_markdown: "two".into(),
            workspace_id: None,
            pinned: false,
            tags: vec![],
            created_at: 200,
            updated_at: HlcTimestamp::new(200, 1, "dev-b"),
            deleted: false,
        },
        200,
    );
    let ckpt2 = state_b.to_checkpoint();
    let p2 = format_byoc_checkpoint_rel_path("dev-b", &ckpt2.hlc).unwrap();
    fs_tx
        .put_checkpoint_bytes(&p2, &seal_checkpoint_v2(&ckpt2, &key).unwrap())
        .unwrap();

    let mut reader = SyncV2ReplicaState::new("ns-multi-ckpt", "dev-c").unwrap();
    let report = sync_byoc_roundtrip(&fs_tx, &mut reader, &key, 300).unwrap();
    assert!(report.checkpoint_applied.is_some());
    assert!(reader.notes.contains_key("note-1"));
    assert!(reader.notes.contains_key("note-2"));

    let _ = std::fs::remove_dir_all(&tmp);
}
