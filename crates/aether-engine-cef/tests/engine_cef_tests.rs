use aether_core::models::ShieldConfig;
use aether_engine_api::{
    BrowserEngineBackend, ContainerId, ContainerProxyPolicy, ContainerSpec, EngineError,
    EngineKind, ExtensionInstallRequest, NetworkInterceptDecision, NetworkRequestContext,
    NetworkResourceType, PhysicalRect, TabCreateSpec, TabLifecycleState,
};
use aether_engine_cef::{
    build_anti_fingerprint_payload, build_cws_crx3_download_url, chromium_id_from_manifest_key,
    chromium_id_from_public_key, discover_cef_runtime, extract_crx_or_zip,
    extract_cws_id_from_store_url, parse_crx_header, parse_cws_update_manifest_xml,
    plan_extension_updates, resolve_request_context_path, serialize_proxy_preference,
    stage_and_extract_runtime_zip, validate_archive_json, verify_bytes_sha256,
    verify_crx_publisher_signature, verify_file_sha256, AetherExtensionBridge, BootstrapAction,
    CefChromeBackend, CefNetworkInterceptor, CefRuntimeArtifactSpec, CefRuntimeConfig,
    CefRuntimeStyle, CrxFormat, CrxSignatureAlg, CwsDownloadParams, CwsError,
    ExtensionActionPopupHost, PublisherKeyPin, RuntimeBootstrapOrchestrator, SidePanelRouter,
    TrackedExtension, DEFAULT_UPDATE_CHECK_INTERVAL_SECS,
};
use aether_shield::ShieldEngine;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ed25519_dalek::{Signer as _, SigningKey};
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use rsa::pkcs8::EncodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPrivateKey, RsaPublicKey};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::sync::Arc;
use tempfile::TempDir;

fn sample_rect() -> PhysicalRect {
    PhysicalRect {
        x: 240,
        y: 44,
        width: 1280,
        height: 820,
        scale_factor: 1.25,
    }
}

fn make_container(
    id: &str,
    is_private: bool,
    strict_isolation: bool,
    proxy_policy: ContainerProxyPolicy,
) -> ContainerSpec {
    ContainerSpec {
        id: ContainerId::new(id).unwrap(),
        name: id.to_string(),
        is_private,
        strict_isolation,
        proxy_policy,
        storage_partition: id.to_string(),
        webrtc_disable_non_proxied_udp: true,
    }
}

/// Minimal Store/Deflate ZIP builder for deterministic tests (supports custom entry attrs/paths).
struct ZipEntryInput<'a> {
    name: &'a str,
    data: &'a [u8],
    deflate: bool,
    external_attrs: u32,
    flags: u16,
    override_crc: Option<u32>,
    override_declared_uncompressed: Option<u32>,
}

fn build_test_zip(entries: &[ZipEntryInput<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central_dir = Vec::new();

    for entry in entries {
        let local_offset = out.len() as u32;
        let mut crc = Crc::new();
        crc.update(entry.data);
        let crc_val = entry.override_crc.unwrap_or_else(|| crc.sum());

        let (method, compressed): (u16, Vec<u8>) = if entry.deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(entry.data).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, entry.data.to_vec())
        };

        let declared_uncompressed = entry
            .override_declared_uncompressed
            .unwrap_or(entry.data.len() as u32);
        let name_bytes = entry.name.as_bytes();

        // Local File Header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&entry.flags.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc_val.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&declared_uncompressed.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        // Central Directory Header
        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_dir.extend_from_slice(&((3u16 << 8) | 20u16).to_le_bytes()); // UNIX creator
        central_dir.extend_from_slice(&20u16.to_le_bytes());
        central_dir.extend_from_slice(&entry.flags.to_le_bytes());
        central_dir.extend_from_slice(&method.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&crc_val.to_le_bytes());
        central_dir.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        central_dir.extend_from_slice(&declared_uncompressed.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&entry.external_attrs.to_le_bytes());
        central_dir.extend_from_slice(&local_offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central_dir.len() as u32;
    out.extend_from_slice(&central_dir);

    // EOCD
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn encode_pb_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn encode_pb_bytes(field: u64, data: &[u8], out: &mut Vec<u8>) {
    encode_pb_varint((field << 3) | 2, out);
    encode_pb_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn build_crx3_bytes(
    proof_field: u64,
    public_key: &[u8],
    signature: &[u8],
    signed_hdr: &[u8],
    zip: &[u8],
) -> Vec<u8> {
    let mut proof = Vec::new();
    encode_pb_bytes(1, public_key, &mut proof);
    encode_pb_bytes(2, signature, &mut proof);

    let mut header = Vec::new();
    encode_pb_bytes(proof_field, &proof, &mut header);
    encode_pb_bytes(10000, signed_hdr, &mut header);

    let mut out = Vec::new();
    out.extend_from_slice(b"Cr24");
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(zip);
    out
}

fn crx3_signed_message(signed_hdr: &[u8], zip: &[u8]) -> Vec<u8> {
    let mut msg = Vec::new();
    msg.extend_from_slice(b"CRX3 SignedData\x00");
    msg.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
    msg.extend_from_slice(signed_hdr);
    msg.extend_from_slice(zip);
    msg
}

#[test]
fn runtime_settings_command_line_and_per_container_context_paths() {
    let tmp = TempDir::new().unwrap();
    let cfg = CefRuntimeConfig {
        data_dir: tmp.path().to_path_buf(),
        profile_name: "work-main".to_string(),
        chromium_version: "158.0.7390.0".to_string(),
        locale: "tr-TR".to_string(),
        runtime_style: CefRuntimeStyle::Chrome,
        enable_mv2_opt_in: true,
        extension_views_excluded_patch: true,
        windowless_rendering_enabled: true,
        remote_debugging_port: None,
        subprocess_path: None,
        user_agent: None,
    };
    let backend = CefChromeBackend::new(cfg.clone());
    assert_eq!(backend.engine_kind(), EngineKind::CefChromeRuntime);
    let caps = backend.capabilities();
    assert!(caps.supports_cws_extensions);
    assert!(caps.supports_mv2_opt_in);
    assert!(!caps.supports_widevine_vmp);
    assert!(caps.supports_per_container_proxy);

    let settings = backend.build_cef_settings().unwrap();
    assert_eq!(settings.runtime_style, CefRuntimeStyle::Chrome);
    assert!(!settings.use_views_default_popup);
    assert!(settings.external_message_pump);
    assert!(settings
        .command_line_switches
        .contains(&"--enable-chrome-runtime".to_string()));
    assert!(settings
        .command_line_switches
        .contains(&"--runtime-style=chrome".to_string()));
    assert!(settings
        .command_line_switches
        .contains(&"--disable-features=ExtensionsManifestV2Unsupported".to_string()));

    // Register 3 simultaneous containers: Personal=Direct, Research=DPI+ECH, Private=Tor
    let personal = make_container("ws-personal", false, false, ContainerProxyPolicy::Direct);
    let research = make_container(
        "ws-research",
        false,
        false,
        ContainerProxyPolicy::LoopbackHttp {
            host: "127.0.0.1".to_string(),
            port: 8899,
            bypass_list: vec!["localhost".to_string()],
        },
    );
    let private_tor = make_container(
        "ws-private",
        true,
        true,
        ContainerProxyPolicy::LoopbackHttp {
            host: "::1".to_string(),
            port: 9050,
            bypass_list: vec![],
        },
    );

    backend.ensure_container(&personal).unwrap();
    backend.ensure_container(&research).unwrap();
    backend.ensure_container(&private_tor).unwrap();

    let ctx_personal = backend.request_context_config(&personal.id).unwrap();
    let expected_personal = tmp
        .path()
        .join("profiles")
        .join("work-main")
        .join("containers")
        .join("ws-personal");
    assert_eq!(ctx_personal.cache_path, expected_personal.to_string_lossy());
    assert!(ctx_personal.persist_session_cookies);
    assert_eq!(ctx_personal.proxy_preference["mode"], "direct");

    let ctx_research = backend.request_context_config(&research.id).unwrap();
    assert_eq!(ctx_research.proxy_preference["mode"], "fixed_servers");
    assert_eq!(
        ctx_research.proxy_preference["server"],
        "http=127.0.0.1:8899;https=127.0.0.1:8899"
    );
    assert_eq!(ctx_research.proxy_preference["bypass_list"], "localhost");

    // ws-private resolves to ephemeral "" cache_path
    let ctx_private = backend.request_context_config(&private_tor.id).unwrap();
    assert_eq!(ctx_private.cache_path, "");
    assert!(!ctx_private.persist_session_cookies);
    assert_eq!(
        ctx_private.proxy_preference["server"],
        "http=[::1]:9050;https=[::1]:9050"
    );
    assert_eq!(
        ctx_private.webrtc_ip_handling_policy,
        "disable_non_proxied_udp"
    );

    // Path traversal container IDs are rejected
    let bad_ws = make_container("../escape", false, false, ContainerProxyPolicy::Direct);
    assert!(matches!(
        resolve_request_context_path(tmp.path(), "default", &bad_ws),
        Err(EngineError::InvalidSpec(_))
    ));

    // Non-loopback proxy rejected
    assert!(matches!(
        serialize_proxy_preference(&ContainerProxyPolicy::LoopbackHttp {
            host: "10.0.0.5".to_string(),
            port: 8080,
            bypass_list: vec![],
        }),
        Err(EngineError::InvalidSpec(_))
    ));
}

#[test]
fn tab_lifecycle_and_shield_network_interceptor_and_anti_fp() {
    let tmp = TempDir::new().unwrap();
    let backend = CefChromeBackend::new(CefRuntimeConfig {
        data_dir: tmp.path().to_path_buf(),
        ..Default::default()
    });
    let ws = make_container("ws-main", false, false, ContainerProxyPolicy::Direct);
    backend.ensure_container(&ws).unwrap();

    // Install real ShieldEngine interceptor
    let shield = Arc::new(ShieldEngine::new(ShieldConfig::default()));
    let seed = shield.session_seed();
    let interceptor = Arc::new(CefNetworkInterceptor::new(shield));
    backend
        .set_network_interceptor(Some(interceptor.clone()))
        .unwrap();

    let ad_req = NetworkRequestContext {
        url: "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js".to_string(),
        first_party_url: "https://news.example.com/".to_string(),
        resource_type: NetworkResourceType::Script,
        container_id: ws.id.clone(),
        tab_id: "tab-1".to_string(),
    };
    let decision = backend.evaluate_network_request(&ad_req);
    assert!(matches!(decision, NetworkInterceptDecision::Block { .. }));

    let clean_req = NetworkRequestContext {
        url: "https://doc.rust-lang.org/std/index.html".to_string(),
        first_party_url: "https://doc.rust-lang.org/".to_string(),
        resource_type: NetworkResourceType::Document,
        container_id: ws.id.clone(),
        tab_id: "tab-1".to_string(),
    };
    assert_eq!(
        backend.evaluate_network_request(&clean_req),
        NetworkInterceptDecision::Allow
    );

    // Hot-swap ShieldEngine with Shield disabled
    let disabled_cfg = ShieldConfig {
        enabled: false,
        ..Default::default()
    };
    interceptor
        .swap_engine(Arc::new(ShieldEngine::new(disabled_cfg)))
        .unwrap();
    assert_eq!(
        backend.evaluate_network_request(&ad_req),
        NetworkInterceptDecision::Allow
    );

    // Anti-FP injection descriptor for OnContextCreated
    let main_fp = backend
        .on_context_created_payload(&ws.id, "https://example.com", true, seed, &[])
        .unwrap()
        .expect("web page should receive anti-FP payload");
    assert!(main_fp.inject_in_all_frames);
    assert!(
        main_fp.script_source.contains("WEBGL_debug_renderer_info")
            || main_fp.script_source.contains("0x9245")
    );
    assert!(backend
        .on_context_created_payload(&ws.id, "https://sub.example.com/frame", false, seed, &[])
        .unwrap()
        .is_some());
    assert!(build_anti_fingerprint_payload(seed, &[], "aether://settings", true).is_none());
    assert!(build_anti_fingerprint_payload(seed, &[], "aether-chrome://newtab", true).is_none());
    assert!(build_anti_fingerprint_payload(seed, &[], "chrome://settings", true).is_none());
    assert!(build_anti_fingerprint_payload(seed, &[], "edge://settings", true).is_none());
    assert!(
        build_anti_fingerprint_payload(seed, &[], "view-source:https://example.com", true)
            .is_none()
    );
    assert!(build_anti_fingerprint_payload(
        seed,
        &[],
        "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html",
        true
    )
    .is_none());

    // Tab lifecycle transitions
    backend
        .create_tab(TabCreateSpec {
            tab_id: "tab-1".to_string(),
            container_id: ws.id.clone(),
            initial_url: "https://example.com".to_string(),
            bounds: sample_rect(),
            is_background: false,
            is_webui: false,
            user_agent_override: None,
        })
        .unwrap();
    assert_eq!(
        backend.tab_state("tab-1").unwrap(),
        TabLifecycleState::Active
    );
    assert_eq!(
        backend.suspend_tab("tab-1").unwrap(),
        TabLifecycleState::Suspended
    );
    assert_eq!(
        backend.resume_tab("tab-1").unwrap(),
        TabLifecycleState::Active
    );
    assert_eq!(
        backend.hibernate_tab("tab-1").unwrap(),
        TabLifecycleState::Hibernated
    );
    assert!(matches!(
        backend.suspend_tab("tab-1"),
        Err(EngineError::InvalidLifecycleTransition { .. })
    ));
    assert!(matches!(
        backend.capture_preview_png("tab-1", 320, 180),
        Err(EngineError::InvalidLifecycleTransition { .. })
    ));
    assert_eq!(
        backend.resume_tab("tab-1").unwrap(),
        TabLifecycleState::Active
    );
    assert!(matches!(
        backend.capture_preview_png("tab-1", 320, 180),
        Err(EngineError::Unsupported(_))
    ));
    backend.set_memory_target_low(true).unwrap();
    assert!(backend.is_low_memory_mode());
    backend.destroy_tab("tab-1").unwrap();
    assert_eq!(backend.tab_count(), 0);
}

#[test]
fn cws_url_builder_and_store_id_extraction() {
    let id = extract_cws_id_from_store_url(
        "https://chromewebstore.google.com/detail/ublock-origin/cjpalhdlnbpafiamejdnhcphjbkeiagm?hl=en",
    )
    .unwrap();
    assert_eq!(id, "cjpalhdlnbpafiamejdnhcphjbkeiagm");

    let url = build_cws_crx3_download_url(&CwsDownloadParams {
        chromium_id: id,
        chromium_version: "158.0.7390.0".to_string(),
        os: "win".to_string(),
        arch: "x64".to_string(),
        nacl_arch: "x86-64".to_string(),
    })
    .unwrap();
    assert!(url.starts_with("https://clients2.google.com/service/update2/crx?"));
    assert!(url.contains("prodversion=158.0.7390.0"));
    assert!(url.contains("acceptformat=crx3"));
    assert!(url.contains("os=win"));
    assert!(url.contains("arch=x64"));
    assert!(url.contains("id%3Dcjpalhdlnbpafiamejdnhcphjbkeiagm%26uc"));

    assert!(matches!(
        build_cws_crx3_download_url(&CwsDownloadParams::for_current_platform(
            "not-a-valid-id",
            "158.0.7390.0"
        )),
        Err(CwsError::InvalidExtensionId(_))
    ));
}

#[test]
fn crx3_ed25519_and_rsa_pinning_and_id_derivation() {
    let zip = build_test_zip(&[ZipEntryInput {
        name: "manifest.json",
        data: br#"{"manifest_version":3,"name":"PinTest","version":"1.0.0"}"#,
        deflate: true,
        external_attrs: 0,
        flags: 0,
        override_crc: None,
        override_declared_uncompressed: None,
    }]);

    // 1. Ed25519 CRX3 verification + publisher pinning
    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let vk_bytes = signing_key.verifying_key().to_bytes();
    let expected_id = chromium_id_from_public_key(&vk_bytes).unwrap();
    assert_eq!(expected_id.len(), 32);

    let sha256_vk = Sha256::digest(vk_bytes);
    let mut signed_hdr = Vec::new();
    encode_pb_bytes(1, &sha256_vk[..16], &mut signed_hdr);

    let msg = crx3_signed_message(&signed_hdr, &zip);
    let sig = signing_key.sign(&msg);
    let crx3_ed = build_crx3_bytes(4, &vk_bytes, &sig.to_bytes(), &signed_hdr, &zip);

    let parsed = parse_crx_header(&crx3_ed).unwrap();
    assert_eq!(parsed.format, CrxFormat::Crx3);
    assert_eq!(parsed.chromium_id.as_deref(), Some(expected_id.as_str()));
    assert_eq!(parsed.proofs[0].algorithm, CrxSignatureAlg::Ed25519);

    verify_crx_publisher_signature(&crx3_ed, &PublisherKeyPin::Ed25519(vk_bytes)).unwrap();
    verify_crx_publisher_signature(
        &crx3_ed,
        &PublisherKeyPin::Sha256PublicKey(sha256_vk.into()),
    )
    .unwrap();

    // Wrong publisher pin fails
    assert!(matches!(
        verify_crx_publisher_signature(&crx3_ed, &PublisherKeyPin::Ed25519([9u8; 32])),
        Err(CwsError::SignatureVerificationFailed(_))
    ));

    // Tampered ZIP byte fails cryptographic check
    let mut tampered = crx3_ed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    assert!(matches!(
        verify_crx_publisher_signature(&tampered, &PublisherKeyPin::Ed25519(vk_bytes)),
        Err(CwsError::SignatureVerificationFailed(_))
    ));

    // 2. RSA CRX3 verification + SPKI DER Chromium ID & manifest "key" parity
    let mut rng = rand::thread_rng();
    let rsa_priv = RsaPrivateKey::new(&mut rng, 2048).unwrap();
    let rsa_pub = RsaPublicKey::from(&rsa_priv);
    let spki_der = rsa_pub.to_public_key_der().unwrap();
    let spki_bytes = spki_der.as_bytes();
    let rsa_id = chromium_id_from_public_key(spki_bytes).unwrap();
    let manifest_key_b64 = B64.encode(spki_bytes);
    assert_eq!(
        chromium_id_from_manifest_key(&manifest_key_b64).as_deref(),
        Some(rsa_id.as_str())
    );

    let rsa_digest = Sha256::digest(spki_bytes);
    let mut rsa_signed_hdr = Vec::new();
    encode_pb_bytes(1, &rsa_digest[..16], &mut rsa_signed_hdr);
    let rsa_msg = crx3_signed_message(&rsa_signed_hdr, &zip);
    let rsa_msg_hash = Sha256::digest(&rsa_msg);
    let sha256_prefix: [u8; 19] = [
        0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
        0x05, 0x00, 0x04, 0x20,
    ];
    let rsa_sig = rsa_priv
        .sign(
            Pkcs1v15Sign {
                hash_len: Some(32),
                prefix: Box::new(sha256_prefix),
            },
            &rsa_msg_hash,
        )
        .unwrap();
    let crx3_rsa = build_crx3_bytes(2, spki_bytes, &rsa_sig, &rsa_signed_hdr, &zip);

    verify_crx_publisher_signature(&crx3_rsa, &PublisherKeyPin::RsaDer(spki_bytes.to_vec()))
        .unwrap();

    // Extract verified CRX3 to disk
    let out_dir = TempDir::new().unwrap();
    let report = extract_crx_or_zip(&crx3_rsa, out_dir.path()).unwrap();
    assert_eq!(report.files_written, 1);
    assert!(out_dir.path().join("manifest.json").is_file());
}

#[test]
fn archive_extractor_blocks_zip_slip_symlinks_crc_mismatch_and_encrypted() {
    // Zip-slip
    let zip_slip = build_test_zip(&[ZipEntryInput {
        name: "../../outside.txt",
        data: b"evil",
        deflate: false,
        external_attrs: 0,
        flags: 0,
        override_crc: None,
        override_declared_uncompressed: None,
    }]);
    let dst = TempDir::new().unwrap();
    assert!(matches!(
        extract_crx_or_zip(&zip_slip, dst.path()),
        Err(CwsError::InvalidArchive(_))
    ));

    // Symlink (S_IFLNK = 0o120000 << 16)
    let symlink_zip = build_test_zip(&[ZipEntryInput {
        name: "link.txt",
        data: b"/etc/passwd",
        deflate: false,
        external_attrs: 0o120000u32 << 16,
        flags: 0,
        override_crc: None,
        override_declared_uncompressed: None,
    }]);
    assert!(matches!(
        extract_crx_or_zip(&symlink_zip, dst.path()),
        Err(CwsError::InvalidArchive(_))
    ));

    // Bad CRC-32
    let bad_crc = build_test_zip(&[ZipEntryInput {
        name: "good.txt",
        data: b"hello",
        deflate: true,
        external_attrs: 0,
        flags: 0,
        override_crc: Some(0xDEAD_BEEF),
        override_declared_uncompressed: None,
    }]);
    assert!(matches!(
        extract_crx_or_zip(&bad_crc, dst.path()),
        Err(CwsError::InvalidArchive(_))
    ));

    // Encrypted entry
    let encrypted = build_test_zip(&[ZipEntryInput {
        name: "secret.txt",
        data: b"hello",
        deflate: false,
        external_attrs: 0,
        flags: 0x0001,
        override_crc: None,
        override_declared_uncompressed: None,
    }]);
    assert!(matches!(
        extract_crx_or_zip(&encrypted, dst.path()),
        Err(CwsError::InvalidArchive(_))
    ));

    // Forged declared size > 64 MB
    let oversized = build_test_zip(&[ZipEntryInput {
        name: "big.bin",
        data: b"x",
        deflate: false,
        external_attrs: 0,
        flags: 0,
        override_crc: None,
        override_declared_uncompressed: Some(65 * 1024 * 1024),
    }]);
    assert!(matches!(
        extract_crx_or_zip(&oversized, dst.path()),
        Err(CwsError::InvalidArchive(_))
    ));
}

#[test]
fn cws_update_planner_action_popup_side_panel_bridge_and_mv2_opt_in() {
    // 6-hour update planner + XML response parser
    let now = 1_750_000_000u64;
    let tracked = vec![
        TrackedExtension {
            chromium_id: "cjpalhdlnbpafiamejdnhcphjbkeiagm".to_string(),
            version: "1.61.0".to_string(),
            update_url: Some("https://clients2.google.com/service/update2/crx".to_string()),
            last_checked_unix_secs: Some(now - DEFAULT_UPDATE_CHECK_INTERVAL_SECS - 5),
            publisher_pin: Some(PublisherKeyPin::Ed25519([3u8; 32])),
        },
        TrackedExtension {
            chromium_id: "dbepggeogbaibhgnhhndojpepiihcmeb".to_string(),
            version: "2.1.0".to_string(),
            update_url: Some("https://clients2.google.com/service/update2/crx".to_string()),
            last_checked_unix_secs: Some(now - 600), // checked 10m ago -> skip
            publisher_pin: None,
        },
        TrackedExtension {
            chromium_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
            version: "0.1.0".to_string(),
            update_url: Some("http://insecure.example.com/update.xml".to_string()),
            last_checked_unix_secs: None,
            publisher_pin: None,
        },
    ];
    let checks = plan_extension_updates(&tracked, now, DEFAULT_UPDATE_CHECK_INTERVAL_SECS);
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].chromium_id, "cjpalhdlnbpafiamejdnhcphjbkeiagm");
    assert!(checks[0].check_url.contains("response=updatecheck"));
    assert!(checks[0].publisher_pin.is_some());

    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
    <gupdate xmlns="http://www.google.com/update2/response" protocol="2.0">
      <app appid="cjpalhdlnbpafiamejdnhcphjbkeiagm" status="ok">
        <updatecheck codebase="https://clients2.google.com/crx/blobs/abc.crx" version="1.62.0"/>
      </app>
    </gupdate>"#;
    let parsed_xml = parse_cws_update_manifest_xml(xml);
    assert_eq!(parsed_xml.len(), 1);
    assert_eq!(parsed_xml[0].version, "1.62.0");

    // MV2 opt-in toggle + action popup + sidePanel + strict_isolation bridge
    let tmp = TempDir::new().unwrap();
    let ext_dir = tmp.path().join("ubo");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("manifest.json"),
        r#"{
            "manifest_version": 2,
            "name": "uBlock Origin",
            "version": "1.62.0",
            "browser_action": { "default_popup": "/popup.html" },
            "side_panel": { "default_path": "panel.html" }
        }"#,
    )
    .unwrap();

    let backend = CefChromeBackend::new(CefRuntimeConfig {
        data_dir: tmp.path().to_path_buf(),
        enable_mv2_opt_in: false,
        extension_views_excluded_patch: true,
        ..Default::default()
    });
    let ws_work = make_container("ws-work", false, false, ContainerProxyPolicy::Direct);
    let ws_strict = make_container("ws-strict", false, true, ContainerProxyPolicy::Direct);
    backend.ensure_container(&ws_work).unwrap();
    backend.ensure_container(&ws_strict).unwrap();

    // MV2 blocked until explicit opt-in
    let ubo_req = ExtensionInstallRequest {
        unpacked_dir: ext_dir.to_string_lossy().into_owned(),
        expected_chromium_id: Some("cjpalhdlnbpafiamejdnhcphjbkeiagm".to_string()),
        container_id: ws_work.id.clone(),
        manifest_version: 2,
    };
    let host = backend.extension_host().unwrap();
    assert!(!host.supports_mv2());
    assert!(matches!(
        host.load_extension(ubo_req.clone()),
        Err(EngineError::Unsupported(_))
    ));

    backend.set_mv2_opt_in(true).unwrap();
    assert!(host.supports_mv2());
    let installed = host.load_extension(ubo_req).unwrap();
    assert_eq!(installed.chromium_id, "cjpalhdlnbpafiamejdnhcphjbkeiagm");

    let popup_host = backend
        .build_action_popup_host(&ws_work.id, &installed.chromium_id)
        .unwrap();
    assert!(popup_host.extension_views_excluded_fix);
    assert!(popup_host.max_open_latency_budget_ms <= 35);
    assert_eq!(
        popup_host.popup_url,
        "chrome-extension://cjpalhdlnbpafiamejdnhcphjbkeiagm/popup.html"
    );

    // sidePanel per-tab override
    backend
        .set_side_panel_options(
            &ws_work.id,
            &installed.chromium_id,
            Some("tab-1"),
            Some("tab_panel.html".to_string()),
            true,
        )
        .unwrap();
    let sp = host
        .open_side_panel(&ws_work.id, &installed.chromium_id, "tab-1")
        .unwrap();
    assert_eq!(
        sp.surface_url,
        "chrome-extension://cjpalhdlnbpafiamejdnhcphjbkeiagm/tab_panel.html"
    );

    // strict_isolation tab filtering via AetherExtensionBridge
    backend
        .create_tab(TabCreateSpec {
            tab_id: "t-work".to_string(),
            container_id: ws_work.id.clone(),
            initial_url: "https://github.com/aether".to_string(),
            bounds: sample_rect(),
            is_background: false,
            is_webui: false,
            user_agent_override: None,
        })
        .unwrap();
    backend
        .create_tab(TabCreateSpec {
            tab_id: "t-secret".to_string(),
            container_id: ws_strict.id.clone(),
            initial_url: "https://bank.internal/vault".to_string(),
            bounds: sample_rect(),
            is_background: false,
            is_webui: false,
            user_agent_override: None,
        })
        .unwrap();

    let visible = backend.bridge_query_tabs(&ws_work.id).unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].tab_id, "t-work");

    let mut containers_map = HashMap::new();
    containers_map.insert(ws_work.id.clone(), ws_work.clone());
    containers_map.insert(ws_strict.id.clone(), ws_strict.clone());
    let mut bridge = AetherExtensionBridge::new();
    bridge.register_omnibox_keyword("cjpalhdlnbpafiamejdnhcphjbkeiagm", "ubo");
    let (om_handler, query) = bridge.match_omnibox_input("ubo logger").unwrap();
    assert_eq!(om_handler.extension_id, "cjpalhdlnbpafiamejdnhcphjbkeiagm");
    assert_eq!(query, "logger");
    assert!(matches!(
        bridge.authorize_tab_mutation(&ws_work, &ws_strict),
        Err(CwsError::IsolationViolation(_))
    ));

    // SidePanelRouter disable check & traversal rejection
    let mut sp_router = SidePanelRouter::new();
    sp_router
        .set_options(
            &ws_work.id,
            &installed.chromium_id,
            Some("tab-off"),
            None,
            false,
        )
        .unwrap();
    assert!(sp_router
        .resolve(&ws_work.id, &installed, "tab-off")
        .is_err());
    assert!(sp_router
        .set_options(
            &ws_work.id,
            &installed.chromium_id,
            Some("tab-bad"),
            Some("../secret.html".to_string()),
            true,
        )
        .is_err());
    assert!(sp_router
        .set_options(
            &ws_work.id,
            &installed.chromium_id,
            Some("tab-bad"),
            Some("javascript:alert(1)".to_string()),
            true,
        )
        .is_err());

    // ExtensionActionPopupHost direct helper
    let direct_popup =
        ExtensionActionPopupHost::for_extension(&ws_work.id, &installed, true).unwrap();
    assert!(direct_popup.use_native_tool_window);
}

#[test]
fn bootstrap_discovery_archive_json_sha256_and_thin_installer_orchestration() {
    let tmp = TempDir::new().unwrap();
    let cef_env_dir = tmp.path().join("env-cef");
    let local_app = tmp.path().join("local-app-data");
    fs::create_dir_all(&cef_env_dir).unwrap();
    fs::create_dir_all(&local_app).unwrap();

    let artifact = CefRuntimeArtifactSpec {
        cef_version: "158.0.7".to_string(),
        chromium_version: "158.0.7390.0".to_string(),
        os_arch: "windows64".to_string(),
        download_url: "https://releases.aetherbrowser.org/cef/158.0.7/windows64.zip".to_string(),
        expected_sha256: "a".repeat(64),
        archive_file_name: "aether-cef-158.0.7-windows64.zip".to_string(),
        required_files: vec!["libcef.dll".to_string()],
    };

    // Invalid SHA-256 and non-HTTPS download URL are rejected before planning.
    let mut bad_sha_artifact = artifact.clone();
    bad_sha_artifact.expected_sha256 = String::new();
    assert!(RuntimeBootstrapOrchestrator::plan(
        Some(&cef_env_dir),
        Some(&local_app),
        &bad_sha_artifact
    )
    .is_err());
    let mut http_artifact = artifact.clone();
    http_artifact.download_url =
        "http://releases.aetherbrowser.org/cef/158.0.7/windows64.zip".to_string();
    assert!(RuntimeBootstrapOrchestrator::plan(
        Some(&cef_env_dir),
        Some(&local_app),
        &http_artifact
    )
    .is_err());

    // Initially missing -> Thin Installer plans InstallRequired
    let initial_plan =
        RuntimeBootstrapOrchestrator::plan(Some(&cef_env_dir), Some(&local_app), &artifact)
            .unwrap();
    let target_dir = match initial_plan {
        BootstrapAction::InstallRequired { target_dir, .. } => target_dir,
        BootstrapAction::UseExisting(_) => panic!("expected InstallRequired"),
    };
    assert!(target_dir.ends_with(
        std::path::Path::new("Aether")
            .join("cef-runtime")
            .join("158.0.7")
            .join("windows64")
    ));

    // Build Thin-Installer runtime ZIP containing download-cef style archive.json + libcef.dll
    let archive_json_bytes = br#"{
        "type": "minimal",
        "name": "cef_binary_158.0.7+g1234567+chromium-158.0.7390.0_windows64_minimal.tar.bz2",
        "sha1": "0123456789abcdef0123456789abcdef01234567",
        "required_files": ["libcef.dll"]
    }"#;
    let runtime_zip = build_test_zip(&[
        ZipEntryInput {
            name: "archive.json",
            data: archive_json_bytes,
            deflate: true,
            external_attrs: 0,
            flags: 0,
            override_crc: None,
            override_declared_uncompressed: None,
        },
        ZipEntryInput {
            name: "libcef.dll",
            data: b"MZ-stub-libcef",
            deflate: false,
            external_attrs: 0,
            flags: 0,
            override_crc: None,
            override_declared_uncompressed: None,
        },
    ]);
    let zip_sha256 = hex::encode(Sha256::digest(&runtime_zip));
    verify_bytes_sha256(&runtime_zip, &zip_sha256.to_uppercase()).unwrap();

    // Bad checksum fails before extraction
    let bad_sha = "0".repeat(64);
    assert!(stage_and_extract_runtime_zip(
        &runtime_zip,
        &bad_sha,
        &target_dir,
        "158.0.7",
        &["libcef.dll"],
    )
    .is_err());
    assert!(!target_dir.exists());

    // Valid SHA-256 extracts atomically and validates archive.json
    let extracted = stage_and_extract_runtime_zip(
        &runtime_zip,
        &zip_sha256,
        &target_dir,
        "158.0.7",
        &["libcef.dll"],
    )
    .unwrap();
    assert_eq!(extracted.resolved_cef_version, "158.0.7");
    assert!(target_dir.join("libcef.dll").is_file());
    verify_file_sha256(
        &target_dir.join("libcef.dll"),
        &hex::encode(Sha256::digest(b"MZ-stub-libcef")),
    )
    .unwrap();
    validate_archive_json(&target_dir, "158.0.7").unwrap();

    // Discovery via %LOCALAPPDATA%\Aether\cef-runtime succeeds
    let discovered =
        discover_cef_runtime(Some(&cef_env_dir), Some(&local_app), "158.0.7", "windows64").unwrap();
    assert_eq!(discovered.root_dir, target_dir);

    // CEF_PATH takes precedence when populated
    fs::write(cef_env_dir.join("archive.json"), archive_json_bytes).unwrap();
    fs::write(cef_env_dir.join("libcef.dll"), b"MZ-env-libcef").unwrap();
    let discovered_env =
        discover_cef_runtime(Some(&cef_env_dir), Some(&local_app), "158.0.7", "windows64").unwrap();
    assert_eq!(discovered_env.root_dir, cef_env_dir);

    // Version mismatch fails cleanly
    assert!(validate_archive_json(&cef_env_dir, "159.0.0").is_err());

    // os_arch mismatch fails cleanly
    let wrong_arch_dir = tmp.path().join("wrong-arch-cef");
    fs::create_dir_all(&wrong_arch_dir).unwrap();
    fs::write(
        wrong_arch_dir.join("archive.json"),
        br#"{"type":"minimal","cef_version":"158.0.7","os_arch":"linux64","required_files":[]}"#,
    )
    .unwrap();
    assert!(discover_cef_runtime(Some(&wrong_arch_dir), None, "158.0.7", "windows64").is_err());

    let mut artifact_with_sha = artifact;
    artifact_with_sha.expected_sha256 = zip_sha256;
    assert!(matches!(
        RuntimeBootstrapOrchestrator::plan(
            Some(&cef_env_dir),
            Some(&local_app),
            &artifact_with_sha
        )
        .unwrap(),
        BootstrapAction::UseExisting(_)
    ));
}
