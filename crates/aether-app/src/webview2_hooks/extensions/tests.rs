use super::{
    extract_extension_archive, parse_manifest_json, strip_crx_header, MAX_EXTENSION_FILES,
    MAX_EXTENSION_UNCOMPRESSED_BYTES,
};
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

struct ZipEntrySpec<'a> {
    name: &'a str,
    data: &'a [u8],
    deflate: bool,
    external_attrs: u32,
}

fn build_test_zip(entries: &[ZipEntrySpec<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();

    for e in entries {
        let local_off = out.len() as u32;
        let mut crc = Crc::new();
        crc.update(e.data);
        let crc_val = crc.sum();

        let (method, payload): (u16, Vec<u8>) = if e.deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(e.data).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, e.data.to_vec())
        };

        let name_bytes = e.name.as_bytes();
        let name_len = name_bytes.len() as u16;
        let comp_len = payload.len() as u32;
        let uncomp_len = e.data.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc_val.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central directory header
        cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        cd.extend_from_slice(&0x031Eu16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc_val.to_le_bytes());
        cd.extend_from_slice(&comp_len.to_le_bytes());
        cd.extend_from_slice(&uncomp_len.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&e.external_attrs.to_le_bytes());
        cd.extend_from_slice(&local_off.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_off = out.len() as u32;
    let cd_len = cd.len() as u32;
    out.extend_from_slice(&cd);

    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "aether_ext_test_{tag}_{}",
        uuid::Uuid::new_v4().simple()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn valid_zip_store_and_deflate_extract_and_parse_manifest() {
    let manifest = r#"{
        "manifest_version": 3,
        "name": "Aether Test Ext",
        "version": "1.2.3",
        "description": "Sample MV3 extension",
        "permissions": ["storage", "tabs"],
        "host_permissions": ["https://*.example.com/*"]
    }"#;
    let zip_bytes = build_test_zip(&[
        ZipEntrySpec {
            name: "manifest.json",
            data: manifest.as_bytes(),
            deflate: true,
            external_attrs: 0,
        },
        ZipEntrySpec {
            name: "popup/index.html",
            data: b"<!doctype html><html><body>Hi</body></html>",
            deflate: false,
            external_attrs: 0,
        },
    ]);

    let root = temp_test_dir("valid_zip");
    extract_extension_archive(&zip_bytes, &root).unwrap();
    let manifest_raw = fs::read_to_string(root.join("manifest.json")).unwrap();
    let parsed = parse_manifest_json(&manifest_raw).unwrap();
    assert_eq!(parsed.name, "Aether Test Ext");
    assert_eq!(parsed.version, "1.2.3");
    assert_eq!(parsed.manifest_version, 3);
    assert_eq!(parsed.permissions, vec!["storage", "tabs"]);
    assert_eq!(parsed.host_permissions, vec!["https://*.example.com/*"]);
    assert!(root.join("manifest.json").exists());
    assert!(root.join("popup/index.html").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn crx3_and_crx2_headers_strip_cleanly_and_extract() {
    let manifest = r#"{"manifest_version":3,"name":"CRX3 Ext","version":"0.1.0"}"#;
    let zip_bytes = build_test_zip(&[ZipEntrySpec {
        name: "manifest.json",
        data: manifest.as_bytes(),
        deflate: true,
        external_attrs: 0,
    }]);

    // Build CRX3 wrapper: "Cr24" + version=3 + header_size=6 + 6 header bytes + zip
    let mut crx3 = Vec::new();
    crx3.extend_from_slice(b"Cr24");
    crx3.extend_from_slice(&3u32.to_le_bytes());
    crx3.extend_from_slice(&6u32.to_le_bytes());
    crx3.extend_from_slice(b"hdr123");
    crx3.extend_from_slice(&zip_bytes);

    assert_eq!(strip_crx_header(&crx3).unwrap(), zip_bytes.as_slice());

    let root = temp_test_dir("crx3");
    extract_extension_archive(&crx3, &root).unwrap();
    let manifest_raw = fs::read_to_string(root.join("manifest.json")).unwrap();
    let parsed = parse_manifest_json(&manifest_raw).unwrap();
    assert_eq!(parsed.name, "CRX3 Ext");
    assert_eq!(parsed.manifest_version, 3);
    let _ = fs::remove_dir_all(&root);

    // Build CRX2 wrapper: "Cr24" + version=2 + pk_len=4 + sig_len=5 + bytes + zip
    let mut crx2 = Vec::new();
    crx2.extend_from_slice(b"Cr24");
    crx2.extend_from_slice(&2u32.to_le_bytes());
    crx2.extend_from_slice(&4u32.to_le_bytes());
    crx2.extend_from_slice(&5u32.to_le_bytes());
    crx2.extend_from_slice(b"pkey");
    crx2.extend_from_slice(b"sig12");
    crx2.extend_from_slice(&zip_bytes);
    assert_eq!(strip_crx_header(&crx2).unwrap(), zip_bytes.as_slice());
}

#[test]
fn zip_slip_absolute_drive_and_symlink_entries_are_rejected() {
    let dest = temp_test_dir("zip_slip");
    for bad_path in [
        "../evil.txt",
        "sub/../../evil.txt",
        "/etc/passwd",
        "\\Windows\\System32\\evil.dll",
        "C:evil.txt",
    ] {
        let zip = build_test_zip(&[ZipEntrySpec {
            name: bad_path,
            data: b"bad",
            deflate: false,
            external_attrs: 0,
        }]);
        let err = extract_extension_archive(&zip, &dest).unwrap_err();
        assert!(
            !err.is_empty(),
            "expected rejection for malicious path {bad_path}"
        );
    }

    // Unix symlink external attribute (0120777 << 16)
    let symlink_zip = build_test_zip(&[ZipEntrySpec {
        name: "link.txt",
        data: b"/etc/passwd",
        deflate: false,
        external_attrs: 0o120777u32 << 16,
    }]);
    let err = extract_extension_archive(&symlink_zip, &dest).unwrap_err();
    assert!(err.contains("Symlink"));

    let _ = fs::remove_dir_all(&dest);
}

#[test]
fn file_count_and_uncompressed_size_caps_are_enforced() {
    let dest = temp_test_dir("caps");

    // File count cap > 2048
    let many_entries: Vec<ZipEntrySpec<'_>> = (0..=MAX_EXTENSION_FILES)
        .map(|i| {
            // Leak small string only in unit test for static-lifetime convenience? Better build owned and borrow.
            let _ = i;
            ZipEntrySpec {
                name: "",
                data: b"x",
                deflate: false,
                external_attrs: 0,
            }
        })
        .collect();
    drop(many_entries);
    let names: Vec<String> = (0..=MAX_EXTENSION_FILES)
        .map(|i| format!("f{i}.txt"))
        .collect();
    let specs: Vec<ZipEntrySpec<'_>> = names
        .iter()
        .map(|n| ZipEntrySpec {
            name: n.as_str(),
            data: b"x",
            deflate: false,
            external_attrs: 0,
        })
        .collect();
    let too_many_zip = build_test_zip(&specs);
    let err_count = extract_extension_archive(&too_many_zip, &dest).unwrap_err();
    assert!(err_count.contains("maximum file count"));

    // Deflate stream exceeding 64 MB uncompressed cap (highly compressible zero buffer)
    let oversized = vec![0u8; MAX_EXTENSION_UNCOMPRESSED_BYTES + 4096];
    let mut big_zip = build_test_zip(&[ZipEntrySpec {
        name: "big.bin",
        data: &oversized,
        deflate: true,
        external_attrs: 0,
    }]);
    // (a) Patching ONLY CD uncompressed_size to 100 triggers LFH/CD mismatch protection.
    // CD entry is right before EOCD (last 22 bytes).
    let cd_uncomp_off = big_zip.len() - 22 - ("big.bin".len() + 46) + 24;
    big_zip[cd_uncomp_off..cd_uncomp_off + 4].copy_from_slice(&100u32.to_le_bytes());

    let err_mismatch = extract_extension_archive(&big_zip, &dest).unwrap_err();
    assert!(
        err_mismatch.contains("Local File Header") && err_mismatch.contains("mismatch"),
        "expected LFH/CD mismatch error, got: {err_mismatch}"
    );

    // (b) Even if an attacker patches BOTH LFH and CD declared uncompressed_size to 100,
    // actual decompressed stream size still trips the 64 MB uncompressed limit.
    big_zip[22..26].copy_from_slice(&100u32.to_le_bytes());
    let err_size = extract_extension_archive(&big_zip, &dest).unwrap_err();
    assert!(err_size.contains("uncompressed limit"));

    let _ = fs::remove_dir_all(&dest);
}

#[test]
fn manifest_json_parser_supports_mv2_mv3_and_rejects_invalid() {
    let mv2 = parse_manifest_json(
        r#"{"manifest_version":2,"name":"Legacy","version":"2.0","permissions":["https://*/*","cookies"]}"#,
    )
    .unwrap();
    assert_eq!(mv2.manifest_version, 2);
    assert_eq!(mv2.permissions, vec!["https://*/*", "cookies"]);

    assert!(parse_manifest_json(r#"{"manifest_version":1,"name":"Old","version":"1"}"#).is_err());
    assert!(parse_manifest_json(r#"{"manifest_version":3,"name":"","version":"1"}"#).is_err());
    assert!(parse_manifest_json(r#"{"manifest_version":3,"name":"NoVer"}"#).is_err());
}

#[test]
fn zip_rejects_windows_reserved_device_names_and_duplicates() {
    let dest = temp_test_dir("reserved_names");
    for bad_name in [
        "CON",
        "CONIN$",
        "CONOUT$",
        "sub/conin$.txt",
        "conout$.js",
        "sub/NUL.txt",
        "COM1.json",
        "lpt9",
        "trailing.",
        "space ",
    ] {
        let zip = build_test_zip(&[ZipEntrySpec {
            name: bad_name,
            data: b"x",
            deflate: false,
            external_attrs: 0,
        }]);
        assert!(
            extract_extension_archive(&zip, &dest).is_err(),
            "expected reserved/invalid Windows filename '{bad_name}' to be rejected"
        );
    }

    // Reject exact and case-colliding duplicate Central Directory entries.
    let dup_exact = build_test_zip(&[
        ZipEntrySpec {
            name: "manifest.json",
            data: b"{}",
            deflate: false,
            external_attrs: 0,
        },
        ZipEntrySpec {
            name: "manifest.json",
            data: b"{\"evil\":true}",
            deflate: false,
            external_attrs: 0,
        },
    ]);
    assert!(extract_extension_archive(&dup_exact, &dest)
        .unwrap_err()
        .contains("Duplicate"));

    let dup_case = build_test_zip(&[
        ZipEntrySpec {
            name: "manifest.json",
            data: b"{}",
            deflate: false,
            external_attrs: 0,
        },
        ZipEntrySpec {
            name: "Manifest.JSON",
            data: b"{\"evil\":true}",
            deflate: false,
            external_attrs: 0,
        },
    ]);
    assert!(extract_extension_archive(&dup_case, &dest)
        .unwrap_err()
        .contains("Duplicate"));

    let _ = fs::remove_dir_all(&dest);
}
