use super::install::{
    install_archive_into_root, load_provenance_map, read_archive_bounded, save_provenance_entry,
    validate_and_parse_unpacked_extension_dir, ExtensionProvenance, PROVENANCE_FILE_NAME,
};
use super::validation::{
    authorize_picker_path, authorize_picker_path_at, is_path_strictly_inside_root,
    is_unc_or_network_path, validate_extension_source_path, PICKER_TOKEN_TTL,
};
use super::{is_extension_id_warmed, prune_warmed_extension_id, take_unwarmed_extension_ids};
use aether_core::models::{ExtensionPermission, ExtensionsManifest, InstalledExtension};
use std::io::Write;
use uuid::Uuid;

fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in *data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        crc = !crc;
        let len = data.len() as u32;
        let nlen = name.len() as u16;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&nlen.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&offset.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    let cd_size = cd.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn path_containment_protects_external_dirs_and_root() {
    let base = std::env::temp_dir().join(format!("aether-ext-root-{}", Uuid::new_v4()));
    let ext_root = base.join("extensions");
    let inside = ext_root.join("my-ext");
    let outside = base.join("user-unpacked");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    assert!(is_path_strictly_inside_root(&inside, &ext_root));
    assert!(!is_path_strictly_inside_root(&ext_root, &ext_root));
    assert!(!is_path_strictly_inside_root(&outside, &ext_root));
    assert!(!is_path_strictly_inside_root(
        &inside.join("..").join("..").join("user-unpacked"),
        &ext_root
    ));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sec38_is_unc_or_network_path_blocks_globalroot_and_device_namespaces() {
    for blocked in [
        r"\\server\share\ext.zip",
        r"//server/share/ext.zip",
        r"\\?\UNC\server\share\ext.zip",
        r"\\?\unc\server\share\ext.zip",
        r"\\?\GLOBALROOT\Device\Harddisk0\ext.zip",
        r"\\?\globalroot\pipe\evil",
        r"\\.\pipe\evil",
        r"\\.\C:\ext.zip",
        r"\\?\Volume{00000000-0000-0000-0000-000000000000}\ext.zip",
        r"\\?\evil\ext.zip",
    ] {
        assert!(
            is_unc_or_network_path(blocked),
            "expected '{blocked}' to be blocked"
        );
    }
    assert!(!is_unc_or_network_path(r"C:\Users\alice\ext.zip"));
    assert!(!is_unc_or_network_path(r"\\?\C:\Users\alice\ext.zip"));
    assert!(!is_unc_or_network_path("/home/alice/ext.zip"));
}

#[test]
fn sec38_bounded_archive_read_and_invalid_manifest_key_fail_closed() {
    let base = std::env::temp_dir().join(format!("aether-ext-sec38-{}", Uuid::new_v4()));
    let root = base.join("extensions");
    std::fs::create_dir_all(&root).unwrap();

    let small_zip = base.join("small.zip");
    std::fs::write(&small_zip, vec![0u8; 65]).unwrap();
    assert!(read_archive_bounded(&small_zip, 64).is_err());
    assert_eq!(read_archive_bounded(&small_zip, 65).unwrap().len(), 65);

    let bad_key_zip = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Bad Key Ext","version":"1.0.0","key":"!!!not-base64!!!"}"#,
    )]);
    let bad_key_path = base.join("bad-key.zip");
    std::fs::write(&bad_key_path, &bad_key_zip).unwrap();
    let err = install_archive_into_root(&bad_key_path, &root).unwrap_err();
    assert!(err.contains("invalid Base64 key"));
    assert!(!root.join("bad-key-ext").exists());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn rust11_warmed_ext_ids_prunes_on_uninstall() {
    let id = format!("rust11-test-{}", Uuid::new_v4());
    let manifest = ExtensionsManifest {
        extensions: vec![InstalledExtension {
            id: id.clone(),
            name: "Warm Test".into(),
            version: "1.0.0".into(),
            description: String::new(),
            enabled: true,
            manifest_version: 3,
            permissions: Vec::new(),
            install_path: "C:\\ext\\warm".into(),
            installed_at: 0,
            icon_url: None,
            chromium_id: None,
            chromium_ids_by_profile: std::collections::HashMap::new(),
            update_url: None,
            pinned_to_toolbar: false,
        }],
    };
    assert_eq!(take_unwarmed_extension_ids(&manifest), vec![id.clone()]);
    assert!(is_extension_id_warmed(&id));
    assert!(take_unwarmed_extension_ids(&manifest).is_empty());

    prune_warmed_extension_id(&id);
    assert!(!is_extension_id_warmed(&id));
    assert_eq!(take_unwarmed_extension_ids(&manifest), vec![id.clone()]);
    prune_warmed_extension_id(&id);
}

#[test]
fn unpacked_and_archive_extension_validation_works() {
    let base = std::env::temp_dir().join(format!("aether-ext-test-{}", Uuid::new_v4()));
    let unpacked = base.join("unpacked-ext");
    std::fs::create_dir_all(&unpacked).unwrap();
    std::fs::write(
        unpacked.join("manifest.json"),
        r#"{"manifest_version":3,"name":"Test Ext","version":"1.2.0","permissions":["storage"]}"#,
    )
    .unwrap();

    let ext = validate_and_parse_unpacked_extension_dir(&unpacked).unwrap();
    assert_eq!(ext.name, "Test Ext");
    assert_eq!(ext.version, "1.2.0");
    assert_eq!(ext.permissions, vec![ExtensionPermission::Storage]);

    let zip_path = base.join("sample.zip");
    let zip_bytes = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Zip Ext","version":"2.0.0","permissions":["tabs"]}"#,
    )]);
    let mut f = std::fs::File::create(&zip_path).unwrap();
    f.write_all(&zip_bytes).unwrap();
    drop(f);

    let root = base.join("extensions");
    let installed = install_archive_into_root(&zip_path, &root).unwrap();
    assert_eq!(installed.name, "Zip Ext");
    assert!(is_path_strictly_inside_root(
        std::path::Path::new(&installed.install_path),
        &root
    ));

    let bad_dir = base.join("missing");
    assert!(validate_and_parse_unpacked_extension_dir(&bad_dir).is_err());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn extension_manifest_icons_crx_id_and_canonical_icon_serving_work() {
    let base = std::env::temp_dir().join(format!("aether-ext-icon-{}", Uuid::new_v4()));
    let unpacked = base.join("my-ext");
    let icons_dir = unpacked.join("icons");
    let outside = base.join("outside.png");
    std::fs::create_dir_all(&icons_dir).unwrap();
    let png = b"\x89PNG\r\n\x1a\nicon-bytes";
    std::fs::write(icons_dir.join("icon48.png"), png).unwrap();
    std::fs::write(&outside, png).unwrap();
    std::fs::write(
        unpacked.join("manifest.json"),
        r#"{"manifest_version":3,"name":"Icon Ext","version":"1.0.0","icons":{"16":"../outside.png","48":"icons/icon48.png"}}"#,
    )
    .unwrap();

    let ext = validate_and_parse_unpacked_extension_dir(&unpacked).unwrap();
    let expected_url = format!("aether-chrome://localhost/ext-icon/{}", ext.id);
    assert_eq!(ext.icon_url.as_deref(), Some(expected_url.as_str()));

    let resp = crate::assets::handle_aether_protocol(&expected_url);
    assert_eq!(resp.status(), http::StatusCode::OK);
    assert_eq!(resp.body().as_ref(), png);

    assert!(crate::assets::register_extension_icon_from_install_dir(
        "evil-traversal",
        &unpacked,
        "../outside.png"
    )
    .is_none());
    assert_eq!(
        crate::assets::handle_aether_protocol("aether-chrome://localhost/ext-icon/evil-traversal")
            .status(),
        http::StatusCode::NOT_FOUND
    );

    let pub_key = b"mock-der-spki-public-key-bytes";
    let expected_cid =
        crate::webview2_hooks::extensions::chromium_id_from_public_key(pub_key).unwrap();
    assert_eq!(expected_cid.len(), 32);
    assert!(expected_cid.bytes().all(|b| (b'a'..=b'p').contains(&b)));
    let mut crx2 = Vec::new();
    crx2.extend_from_slice(b"Cr24");
    crx2.extend_from_slice(&2u32.to_le_bytes());
    crx2.extend_from_slice(&(pub_key.len() as u32).to_le_bytes());
    crx2.extend_from_slice(&0u32.to_le_bytes());
    crx2.extend_from_slice(pub_key);
    assert_eq!(
        crate::webview2_hooks::extract_crx_chromium_id(&crx2).as_deref(),
        Some(expected_cid.as_str())
    );

    crate::assets::remove_extension_icon(&ext.id);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn install_archive_keys_by_chromium_id_and_rejects_name_collision_overwrite() {
    use base64::Engine as _;
    use ed25519_dalek::Signer as _;

    let base = std::env::temp_dir().join(format!("aether-ext-coll-{}", Uuid::new_v4()));
    let root = base.join("extensions");
    std::fs::create_dir_all(&root).unwrap();

    let pb_varint = |out: &mut Vec<u8>, mut val: u64| loop {
        let mut b = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            b |= 0x80;
        }
        out.push(b);
        if val == 0 {
            break;
        }
    };
    let pb_bytes = |out: &mut Vec<u8>, field: u64, data: &[u8]| {
        pb_varint(out, (field << 3) | 2);
        pb_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    };
    let make_crx3 = |seed: u8, zip: &[u8]| -> (Vec<u8>, String) {
        use sha2::{Digest, Sha256};
        let sk = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
        let pk = sk.verifying_key().to_bytes();
        let digest = Sha256::digest(pk);
        let mut signed_hdr = Vec::new();
        pb_bytes(&mut signed_hdr, 1, &digest[..16]);
        let mut payload = Vec::new();
        payload.extend_from_slice(b"CRX3 SignedData\x00");
        payload.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
        payload.extend_from_slice(&signed_hdr);
        payload.extend_from_slice(zip);
        let sig = sk.sign(&payload).to_bytes();
        let mut proof = Vec::new();
        pb_bytes(&mut proof, 1, &pk);
        pb_bytes(&mut proof, 2, &sig);
        let mut hdr = Vec::new();
        pb_bytes(&mut hdr, 4, &proof);
        pb_bytes(&mut hdr, 10000, &signed_hdr);
        let mut out = Vec::new();
        out.extend_from_slice(b"Cr24");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(hdr.len() as u32).to_le_bytes());
        out.extend_from_slice(&hdr);
        out.extend_from_slice(zip);
        let cid = crate::webview2_hooks::extensions::chromium_id_from_public_key(&pk).unwrap();
        (out, cid)
    };

    let zip_a = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Shared Name","version":"1.0.0"}"#,
    )]);
    let zip_b = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Shared Name","version":"2.0.0"}"#,
    )]);
    let (crx_a, cid_a) = make_crx3(0x11, &zip_a);
    let (crx_b, cid_b) = make_crx3(0x22, &zip_b);
    assert_ne!(cid_a, cid_b);

    let crx_a_path = base.join("a.crx");
    let crx_b_path = base.join("b.crx");
    std::fs::write(&crx_a_path, &crx_a).unwrap();
    std::fs::write(&crx_b_path, &crx_b).unwrap();

    let ext_a = install_archive_into_root(&crx_a_path, &root).unwrap();
    let ext_b = install_archive_into_root(&crx_b_path, &root).unwrap();
    assert_eq!(ext_a.id, cid_a);
    assert_eq!(ext_b.id, cid_b);
    assert_ne!(ext_a.install_path, ext_b.install_path);
    assert!(std::path::Path::new(&ext_a.install_path).is_dir());
    assert!(std::path::Path::new(&ext_b.install_path).is_dir());

    let legacy_dir = root.join("legacy-ext");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let key_b64 = base64::engine::general_purpose::STANDARD.encode(b"existing-ext-public-key");
    std::fs::write(
        legacy_dir.join("manifest.json"),
        format!(
            r#"{{"manifest_version":3,"name":"Legacy Ext","version":"1.0.0","key":"{key_b64}"}}"#
        ),
    )
    .unwrap();
    let spoof_zip = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Legacy Ext","version":"9.9.9"}"#,
    )]);
    let spoof_path = base.join("spoof.zip");
    std::fs::write(&spoof_path, &spoof_zip).unwrap();

    let err = install_archive_into_root(&spoof_path, &root).unwrap_err();
    assert!(err.contains("mismatched Chromium ID"));
    let still_original = std::fs::read_to_string(legacy_dir.join("manifest.json")).unwrap();
    assert!(still_original.contains("1.0.0"));

    let prov_map = load_provenance_map(&root);
    let prov_a = prov_map.get(&ext_a.id).expect("CRX provenance recorded");
    assert!(prov_a.crx_signed);
    assert!(prov_a.publisher_key_hash.is_some());

    let fake_unsigned_zip = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Shared Name","version":"9.9.9"}"#,
    )]);
    let fake_zip_path = base.join("unsigned-overwrite.zip");
    std::fs::write(&fake_zip_path, &fake_unsigned_zip).unwrap();
    save_provenance_entry(
        &root,
        "shared-name",
        ExtensionProvenance {
            crx_signed: true,
            publisher_key_hash: Some("deadbeef".repeat(8)),
        },
    )
    .unwrap();
    let prov_err = install_archive_into_root(&fake_zip_path, &root).unwrap_err();
    assert!(prov_err.contains("CRX-signed"));

    assert!(validate_extension_source_path(r"\\evil-server\share\ext.crx", true, false).is_err());
    assert!(validate_extension_source_path("bad\0path.zip", true, false).is_err());
    let txt_path = base.join("not-an-ext.txt");
    std::fs::write(&txt_path, b"hi").unwrap();
    assert!(validate_extension_source_path(&txt_path.to_string_lossy(), true, true).is_err());
    assert!(validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false).is_err());
    authorize_picker_path(&fake_zip_path);
    assert!(validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false).is_ok());
    assert!(validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false).is_err());
    authorize_picker_path_at(
        &fake_zip_path,
        std::time::Instant::now() - PICKER_TOKEN_TTL - std::time::Duration::from_secs(1),
    );
    assert!(validate_extension_source_path(&fake_zip_path.to_string_lossy(), true, false).is_err());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn install_archive_blocks_legacy_unsigned_overwrite_and_rolls_back_on_provenance_error() {
    let base = std::env::temp_dir().join(format!("aether-ext-sec11-{}", Uuid::new_v4()));
    let root = base.join("extensions");
    let legacy_cid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let legacy_dir = root.join(legacy_cid);
    std::fs::create_dir_all(&legacy_dir).unwrap();
    std::fs::write(
        legacy_dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"Legacy CID","version":"1.0.0"}"#,
    )
    .unwrap();

    use base64::Engine as _;
    let pk = b"legacy-dir-match-test";
    let real_cid = crate::webview2_hooks::extensions::chromium_id_from_public_key(pk).unwrap();
    let real_legacy_dir = root.join(&real_cid);
    std::fs::create_dir_all(&real_legacy_dir).unwrap();
    std::fs::write(
        real_legacy_dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"Legacy CID","version":"1.0.0"}"#,
    )
    .unwrap();
    let key_b64 = base64::engine::general_purpose::STANDARD.encode(pk);
    let unsigned_zip = make_zip_bytes(&[(
        "manifest.json",
        format!(
            r#"{{"manifest_version":3,"name":"Legacy CID","version":"9.9.9","key":"{key_b64}"}}"#
        )
        .as_bytes(),
    )]);
    let zip_path = base.join("legacy-overwrite.zip");
    std::fs::write(&zip_path, &unsigned_zip).unwrap();
    let err = install_archive_into_root(&zip_path, &root).unwrap_err();
    assert!(err.contains("legacy Chromium-ID"));
    assert!(
        std::fs::read_to_string(real_legacy_dir.join("manifest.json"))
            .unwrap()
            .contains("1.0.0")
    );

    let rollback_root = base.join("rollback-extensions");
    std::fs::create_dir_all(rollback_root.join(PROVENANCE_FILE_NAME)).unwrap();
    let fresh_zip = make_zip_bytes(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Rollback Ext","version":"1.0.0"}"#,
    )]);
    let fresh_path = base.join("rollback.zip");
    std::fs::write(&fresh_path, &fresh_zip).unwrap();
    assert!(install_archive_into_root(&fresh_path, &rollback_root).is_err());
    assert!(!rollback_root.join("rollback-ext").exists());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sanitize_extension_id_avoids_windows_reserved_device_names() {
    use super::validation::sanitize_extension_id;
    for reserved in ["CON", "prn", "AUX", "nul", "COM0", "COM1", "LPT0", "LPT9"] {
        let id = sanitize_extension_id(reserved);
        assert!(
            !aether_core::extensions_pkg::is_windows_reserved_name(&id),
            "expected '{reserved}' to be sanitized away from reserved name, got '{id}'"
        );
        assert!(id.starts_with("ext-"), "got '{id}'");
    }
    assert_eq!(sanitize_extension_id("My Extension!"), "my-extension");
}
