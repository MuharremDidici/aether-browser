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
    // Even if an attacker forges declared uncompressed_size in CD header to 100 bytes:
    // CD entry is right before EOCD (last 22 bytes). Patch declared uncompressed_size to 100.
    let cd_uncomp_off = big_zip.len() - 22 - ("big.bin".len() + 46) + 24;
    big_zip[cd_uncomp_off..cd_uncomp_off + 4].copy_from_slice(&100u32.to_le_bytes());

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

fn pb_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn pb_bytes_field(out: &mut Vec<u8>, field_num: u64, data: &[u8]) {
    pb_varint(out, (field_num << 3) | 2);
    pb_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn build_signed_crx3(
    proof_field: u64,
    pub_key: &[u8],
    crx_id_override: Option<&[u8]>,
    zip_bytes: &[u8],
    signer: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    use sha2::{Digest, Sha256};

    let derived_digest = Sha256::digest(pub_key);
    let crx_id_bytes = crx_id_override.unwrap_or(&derived_digest[..16]);

    let mut signed_hdr = Vec::new();
    pb_bytes_field(&mut signed_hdr, 1, crx_id_bytes);

    let mut signed_payload = Vec::new();
    signed_payload.extend_from_slice(b"CRX3 SignedData\x00");
    signed_payload.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
    signed_payload.extend_from_slice(&signed_hdr);
    signed_payload.extend_from_slice(zip_bytes);

    let signature = signer(&signed_payload);
    let mut proof = Vec::new();
    pb_bytes_field(&mut proof, 1, pub_key);
    pb_bytes_field(&mut proof, 2, &signature);

    let mut header = Vec::new();
    pb_bytes_field(&mut header, proof_field, &proof);
    pb_bytes_field(&mut header, 10000, &signed_hdr);

    let mut out = Vec::new();
    out.extend_from_slice(b"Cr24");
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(zip_bytes);
    out
}

#[test]
fn crx3_signature_verification_accepts_valid_ed25519_and_p256_and_rejects_tampering() {
    use super::crx::CrxSignatureAlg;
    use super::{parse_crx_header, verify_crx_signature, CrxFormat};
    use ed25519_dalek::Signer as _;
    use p256::ecdsa::signature::Signer as _;

    let manifest = br#"{"manifest_version":3,"name":"Signed CRX3","version":"1.0.0"}"#;
    let zip_bytes = build_test_zip(&[ZipEntrySpec {
        name: "manifest.json",
        data: manifest,
        deflate: false,
        external_attrs: 0,
    }]);

    // 1. Valid Ed25519 CRX3 (field 4)
    let ed_sk = ed25519_dalek::SigningKey::from_bytes(&[0x55u8; 32]);
    let ed_pk = ed_sk.verifying_key().to_bytes();
    let expected_ed_cid = super::chromium_id_from_public_key(&ed_pk).unwrap();
    let valid_ed_crx = build_signed_crx3(4, &ed_pk, None, &zip_bytes, |msg| {
        ed_sk.sign(msg).to_bytes().to_vec()
    });
    let verified_ed = verify_crx_signature(&valid_ed_crx).expect("valid Ed25519 CRX3");
    assert_eq!(verified_ed.format, CrxFormat::Crx3);
    assert_eq!(verified_ed.proofs[0].algorithm, CrxSignatureAlg::Ed25519);
    assert_eq!(
        verified_ed.chromium_id.as_deref(),
        Some(expected_ed_cid.as_str())
    );

    // 2. Tampering ZIP payload breaks signature verification
    let mut tampered_zip_crx = valid_ed_crx.clone();
    let last_idx = tampered_zip_crx.len() - 1;
    tampered_zip_crx[last_idx] ^= 0x01;
    assert!(verify_crx_signature(&tampered_zip_crx).is_err());

    // 3. Valid ECDSA P-256 CRX3 (field 3)
    let p256_sk = p256::ecdsa::SigningKey::from_slice(&[0x33u8; 32]).unwrap();
    let p256_pk = p256_sk.verifying_key().to_encoded_point(false);
    let expected_p256_cid = super::chromium_id_from_public_key(p256_pk.as_bytes()).unwrap();
    let valid_p256_crx = build_signed_crx3(3, p256_pk.as_bytes(), None, &zip_bytes, |msg| {
        let sig: p256::ecdsa::Signature = p256_sk.sign(msg);
        sig.to_der().as_bytes().to_vec()
    });
    let verified_p256 = verify_crx_signature(&valid_p256_crx).expect("valid P-256 CRX3");
    assert_eq!(
        verified_p256.proofs[0].algorithm,
        CrxSignatureAlg::EcdsaP256Sha256
    );
    assert_eq!(
        verified_p256.chromium_id.as_deref(),
        Some(expected_p256_cid.as_str())
    );

    // 4. Mismatched SignedData crx_id is rejected
    let wrong_id = [0xAAu8; 16];
    let bad_id_crx = build_signed_crx3(4, &ed_pk, Some(&wrong_id), &zip_bytes, |msg| {
        ed_sk.sign(msg).to_bytes().to_vec()
    });
    assert!(parse_crx_header(&bad_id_crx).is_err());
    assert!(verify_crx_signature(&bad_id_crx).is_err());

    // 5. Invalid RSA proof (field 2) is rejected
    let bad_rsa_crx = build_signed_crx3(2, b"not-a-valid-rsa-der", None, &zip_bytes, |_| {
        vec![0u8; 256]
    });
    assert!(verify_crx_signature(&bad_rsa_crx).is_err());

    // 6. Unsigned CRX3 (no proofs) is rejected
    let mut unsigned_crx = Vec::new();
    unsigned_crx.extend_from_slice(b"Cr24");
    unsigned_crx.extend_from_slice(&3u32.to_le_bytes());
    unsigned_crx.extend_from_slice(&0u32.to_le_bytes());
    unsigned_crx.extend_from_slice(&zip_bytes);
    assert!(verify_crx_signature(&unsigned_crx).is_err());

    // 7. Valid ASN.1/DER SubjectPublicKeyInfo for P-256 succeeds; garbage+65-byte tail fails!
    let mut spki = vec![
        0x30, 0x59, // SEQUENCE (89 bytes)
        0x30, 0x13, // AlgorithmIdentifier SEQUENCE (19 bytes)
        0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, // id-ecPublicKey
        0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, // prime256v1
        0x03, 0x42, 0x00, // BIT STRING (66 bytes, 0 unused bits)
    ];
    spki.extend_from_slice(p256_pk.as_bytes());
    let spki_crx = build_signed_crx3(3, &spki, None, &zip_bytes, |msg| {
        let sig: p256::ecdsa::Signature = p256_sk.sign(msg);
        sig.to_der().as_bytes().to_vec()
    });
    assert!(verify_crx_signature(&spki_crx).is_ok());

    let mut fake_spki = b"garbage-prefix-not-der".to_vec();
    fake_spki.extend_from_slice(p256_pk.as_bytes());
    let fake_spki_crx = build_signed_crx3(3, &fake_spki, None, &zip_bytes, |msg| {
        let sig: p256::ecdsa::Signature = p256_sk.sign(msg);
        sig.to_der().as_bytes().to_vec()
    });
    assert!(verify_crx_signature(&fake_spki_crx).is_err());

    // Wrong curve OID inside well-formed SPKI must also be rejected.
    let mut wrong_oid_spki = spki.clone();
    wrong_oid_spki[22] = 0x08;
    let wrong_oid_crx = build_signed_crx3(3, &wrong_oid_spki, None, &zip_bytes, |msg| {
        let sig: p256::ecdsa::Signature = p256_sk.sign(msg);
        sig.to_der().as_bytes().to_vec()
    });
    assert!(verify_crx_signature(&wrong_oid_crx).is_err());

    // 8. PublisherKeyPin enforcement (EcdsaP256 SPKI & SEC1, Ed25519, mismatch rejection)
    use super::{verify_crx_publisher_signature, PublisherKeyPin};
    assert!(
        verify_crx_publisher_signature(&spki_crx, &PublisherKeyPin::EcdsaP256(spki.clone()))
            .is_ok()
    );
    assert!(verify_crx_publisher_signature(
        &spki_crx,
        &PublisherKeyPin::EcdsaP256(p256_pk.as_bytes().to_vec())
    )
    .is_ok());
    let other_p256_sk = p256::ecdsa::SigningKey::from_slice(&[0x44u8; 32]).unwrap();
    let other_p256_pk = other_p256_sk.verifying_key().to_encoded_point(false);
    assert!(verify_crx_publisher_signature(
        &spki_crx,
        &PublisherKeyPin::EcdsaP256(other_p256_pk.as_bytes().to_vec())
    )
    .is_err());
    assert!(
        verify_crx_publisher_signature(&valid_ed_crx, &PublisherKeyPin::Ed25519(ed_pk)).is_ok()
    );
    assert!(
        verify_crx_publisher_signature(&valid_ed_crx, &PublisherKeyPin::Ed25519([0x99u8; 32]))
            .is_err()
    );
}

#[test]
fn zip_rejects_windows_reserved_device_names_and_handles_offset_overflow() {
    assert!(super::archive::read_u16_le(&[0, 1], usize::MAX).is_err());
    assert!(super::archive::read_u32_le(&[0, 1, 2, 3], usize::MAX - 2).is_err());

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
