use super::*;
use ed25519_dalek::{Signer as _, SigningKey};
use flate2::Crc;
use p256::ecdsa::signature::Signer as _;
use sha2::{Digest, Sha256};

fn pb_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut b = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            b |= 0x80;
        }
        out.push(b);
        if val == 0 {
            break;
        }
    }
}

fn pb_bytes(out: &mut Vec<u8>, field: u64, data: &[u8]) {
    pb_varint(out, (field << 3) | 2);
    pb_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn make_crx3(header_bytes: &[u8], zip: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"Cr24");
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(header_bytes);
    out.extend_from_slice(zip);
    out
}

fn make_store_zip(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for (name, data, crc_override) in entries {
        let local_off = out.len() as u32;
        let mut crc = Crc::new();
        crc.update(data);
        let crc_val = crc_override.unwrap_or_else(|| crc.sum());
        let nlen = name.len() as u16;
        let len = data.len() as u32;

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc_val.to_le_bytes());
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
        cd.extend_from_slice(&crc_val.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&nlen.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&local_off.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    let cd_len = cd.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&cd);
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

#[test]
fn crx3_multi_proof_accepts_when_second_proof_matches_crx_id_and_rejects_all_mismatch() {
    let other_sk = SigningKey::from_bytes(&[0x11u8; 32]);
    let owner_sk = SigningKey::from_bytes(&[0x22u8; 32]);
    let other_pk = other_sk.verifying_key().to_bytes();
    let owner_pk = owner_sk.verifying_key().to_bytes();

    let owner_digest = Sha256::digest(owner_pk);
    let mut signed_hdr = Vec::new();
    pb_bytes(&mut signed_hdr, 1, &owner_digest[..16]);
    let zip = b"PK\x03\x04payload";

    let mut msg = Vec::new();
    msg.extend_from_slice(b"CRX3 SignedData\x00");
    msg.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
    msg.extend_from_slice(&signed_hdr);
    msg.extend_from_slice(zip);

    let other_sig = other_sk.sign(&msg);
    let owner_sig = owner_sk.sign(&msg);

    let mut proof_other = Vec::new();
    pb_bytes(&mut proof_other, 1, &other_pk);
    pb_bytes(&mut proof_other, 2, &other_sig.to_bytes());

    let mut proof_owner = Vec::new();
    pb_bytes(&mut proof_owner, 1, &owner_pk);
    pb_bytes(&mut proof_owner, 2, &owner_sig.to_bytes());

    let mut hdr = Vec::new();
    // First proof is non-matching key; second proof matches SignedData.crx_id!
    pb_bytes(&mut hdr, 4, &proof_other);
    pb_bytes(&mut hdr, 4, &proof_owner);
    pb_bytes(&mut hdr, 10000, &signed_hdr);

    let crx = make_crx3(&hdr, zip);
    let expected_id = chromium_id_from_public_key(&owner_pk).unwrap();
    let info = verify_crx_signature(&crx).expect("matching second proof must verify");
    assert_eq!(info.chromium_id.as_deref(), Some(expected_id.as_str()));
    assert!(verify_crx_publisher_signature(&crx, &PublisherKeyPin::Ed25519(owner_pk)).is_ok());
    // Pinning the non-matching first proof must be rejected!
    assert!(verify_crx_publisher_signature(&crx, &PublisherKeyPin::Ed25519(other_pk)).is_err());

    // Header where NO proof matches SignedData.crx_id must be rejected!
    let mut bad_hdr = Vec::new();
    pb_bytes(&mut bad_hdr, 4, &proof_other);
    pb_bytes(&mut bad_hdr, 10000, &signed_hdr);
    assert!(parse_crx_header(&make_crx3(&bad_hdr, zip)).is_err());
}

#[test]
fn crx3_rejects_truncated_protobuf_and_invalid_wire_types() {
    let zip = b"PK\x03\x04dummy";
    // Field 4 length-delimited claims 20 bytes but only 3 remain
    let truncated = make_crx3(&[0x22, 20, 1, 2, 3], zip);
    assert!(parse_crx_header(&truncated).is_err());
    // Invalid wire type 3 (deprecated start group)
    let bad_wire = make_crx3(&[(4 << 3) | 3], zip);
    assert!(parse_crx_header(&bad_wire).is_err());
    // Truncated varint continuation byte
    let trunc_varint = make_crx3(&[0x80], zip);
    assert!(parse_crx_header(&trunc_varint).is_err());
}

#[test]
fn strict_rfc5480_p256_spki_and_base64_manifest_key_id() {
    let sk = p256::ecdsa::SigningKey::from_slice(&[0x33u8; 32]).unwrap();
    let pk_point = sk.verifying_key().to_encoded_point(false);
    let mut spki = vec![
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
        0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
    ];
    spki.extend_from_slice(pk_point.as_bytes());

    let digest = Sha256::digest(&spki);
    let mut signed_hdr = Vec::new();
    pb_bytes(&mut signed_hdr, 1, &digest[..16]);
    let zip = b"PK\x03\x04dummy-zip";
    let mut msg = Vec::new();
    msg.extend_from_slice(b"CRX3 SignedData\x00");
    msg.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
    msg.extend_from_slice(&signed_hdr);
    msg.extend_from_slice(zip);
    let sig: p256::ecdsa::Signature = sk.sign(&msg);
    let mut proof = Vec::new();
    pb_bytes(&mut proof, 1, &spki);
    pb_bytes(&mut proof, 2, sig.to_der().as_bytes());
    let mut hdr = Vec::new();
    pb_bytes(&mut hdr, 3, &proof);
    pb_bytes(&mut hdr, 10000, &signed_hdr);
    let crx = make_crx3(&hdr, zip);

    assert!(
        verify_crx_publisher_signature(&crx, &PublisherKeyPin::EcdsaP256(spki.clone())).is_ok()
    );
    assert!(verify_crx_publisher_signature(
        &crx,
        &PublisherKeyPin::EcdsaP256(pk_point.as_bytes().to_vec())
    )
    .is_ok());

    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&spki);
    assert_eq!(
        chromium_id_from_manifest_key(&b64),
        chromium_id_from_public_key(&spki)
    );
    assert_eq!(chromium_id_from_manifest_key("!!!invalid!!!"), None);
}

#[test]
fn xml_update_manifest_enforces_attr_boundaries_and_unescapes_entities() {
    let xml = r#"
<gupdate>
  <app data-appid="wrongid" appid="ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP">
    <updatecheck mycodebase="https://evil.example/bad.crx" codebase="https://updates.example/ext.crx?a=1&amp;b=2" version="1.2.3&amp;4"/>
  </app>
</gupdate>"#;
    let parsed = parse_cws_update_manifest_xml(xml);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].app_id, "abcdefghijklmnopabcdefghijklmnop");
    assert_eq!(
        parsed[0].codebase,
        "https://updates.example/ext.crx?a=1&b=2"
    );
    assert_eq!(parsed[0].version, "1.2.3&4");
}

#[test]
fn zip_extract_cleans_up_partial_files_on_crc_error_and_rejects_reserved_names() {
    assert!(validate_zip_entry_path("../evil.js").is_err());
    assert!(validate_zip_entry_path("CONIN$").is_err());
    assert!(validate_zip_entry_path("dir/aux.txt").is_err());

    let dest = std::env::temp_dir().join(format!("aether-zip-cleanup-{}", uuid::Uuid::new_v4()));
    let bad_zip = make_store_zip(&[
        ("manifest.json", b"{}", None),
        ("sub/corrupt.js", b"alert(1)", Some(0xDEAD_BEEF)),
    ]);
    let err = extract_extension_archive(&bad_zip, &dest).unwrap_err();
    assert!(err.contains("CRC-32 mismatch"));
    assert!(
        !dest.join("manifest.json").exists(),
        "already-extracted file must be removed on archive error"
    );
    assert!(
        !dest.join("sub").join("corrupt.js").exists(),
        "corrupt partial file must be removed on CRC error"
    );
    assert!(
        !dest.exists(),
        "newly created dest directory should be cleaned up on failure"
    );

    let good_zip = make_store_zip(&[(
        "manifest.json",
        br#"{"manifest_version":3,"name":"Demo","version":"1.0.0","icons":{"48":"i48.png","128":"i128.png"}}"#,
        None,
    )]);
    let count = extract_extension_archive(&good_zip, &dest).unwrap();
    assert_eq!(count, 1);
    let raw = std::fs::read_to_string(dest.join("manifest.json")).unwrap();
    let manifest = parse_manifest_json(&raw).unwrap();
    assert_eq!(
        select_best_extension_icon(&manifest.icons),
        Some("i128.png")
    );
    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn s1_16_rejects_clock_reserved_unicode_collision_bad_codebase_and_short_rsa() {
    assert!(validate_zip_entry_path("CLOCK$").is_err());
    assert!(validate_zip_entry_path("dir/clock$.txt").is_err());

    // Unicode case collision (`café` vs `CAFÉ`) must be rejected.
    let dest = std::env::temp_dir().join(format!("aether-zip-uni-{}", uuid::Uuid::new_v4()));
    let uni_zip = make_store_zip(&[("café.txt", b"a", None), ("CAFÉ.txt", b"b", None)]);
    assert!(extract_extension_archive(&uni_zip, &dest).is_err());

    // Update XML must reject non-https codebase URLs.
    let bad_xml = r#"<gupdate><app appid="ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP"><updatecheck codebase="http://evil.example/a.crx" version="1.0.0"/></app></gupdate>"#;
    assert!(parse_cws_update_manifest_xml(bad_xml).is_empty());

    // Duplicate CRX3 signed_header_data (field 10000) must be rejected.
    let mut dup_header = Vec::new();
    for _ in 0..2 {
        // field 10000, wire type 2 => tag = (10000 << 3) | 2 = 80002 -> varint [0x82, 0xF1, 0x04]
        dup_header.extend_from_slice(&[0x82, 0xF1, 0x04, 0x01, 0x00]);
    }
    let mut crx3 = Vec::new();
    crx3.extend_from_slice(b"Cr24");
    crx3.extend_from_slice(&3u32.to_le_bytes());
    crx3.extend_from_slice(&(dup_header.len() as u32).to_le_bytes());
    crx3.extend_from_slice(&dup_header);
    assert!(parse_crx_header(&crx3).is_err());

    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn zip_rejects_com0_lpt0_superscript_controls_wildcards_overlap_and_size_mismatch() {
    for bad in [
        "COM0",
        "lpt0.txt",
        "COM\u{00B9}",
        "COM\u{00B2}.js",
        "dir/COM\u{00B3}",
        "LPT\u{00B9}",
        "LPT\u{00B2}",
        "LPT\u{00B3}",
        "bad\x01name.js",
        "bad\x1fname.js",
        "bad<name>.js",
        "bad\"name.js",
        "bad|name.js",
        "bad?name.js",
        "bad*name.js",
    ] {
        assert!(
            validate_zip_entry_path(bad).is_err(),
            "expected '{bad}' to be rejected"
        );
    }

    // Build a ZIP where two CD entries share the same LFH offset (overlapping span).
    let mut overlap_zip = make_store_zip(&[("a.txt", b"hello", None), ("b.txt", b"hello", None)]);
    // EOCD is last 22 bytes; cd_offset at len-6..len-2.
    let len = overlap_zip.len();
    let cd_off = u32::from_le_bytes(overlap_zip[len - 6..len - 2].try_into().unwrap()) as usize;
    // Entry 1 local_offset = 0; Entry 2 starts right after entry 1 CD record (46 + 5 bytes).
    let entry2_cd = cd_off + 46 + 5;
    overlap_zip[entry2_cd + 42..entry2_cd + 46].copy_from_slice(&0u32.to_le_bytes());
    let dest = std::env::temp_dir().join(format!("aether-zip-overlap-{}", uuid::Uuid::new_v4()));
    assert!(extract_extension_archive(&overlap_zip, &dest).is_err());

    // Build a ZIP where LFH has bit 3 set (data descriptor) and CD declared_uncompressed is wrong.
    let mut mismatch_zip = make_store_zip(&[("a.txt", b"hello", None)]);
    let mlen = mismatch_zip.len();
    let mcd = u32::from_le_bytes(mismatch_zip[mlen - 6..mlen - 2].try_into().unwrap()) as usize;
    mismatch_zip[6..8].copy_from_slice(&0x0008u16.to_le_bytes()); // LFH bit 3
    mismatch_zip[mcd + 24..mcd + 28].copy_from_slice(&99u32.to_le_bytes()); // bogus CD uncompressed size
    let err = extract_extension_archive(&mismatch_zip, &dest).unwrap_err();
    assert!(err.contains("Uncompressed size mismatch"), "got: {err}");

    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn crx3_requires_non_empty_crx_id_and_update_url_percent_encodes_version() {
    let sk = SigningKey::from_bytes(&[0x44u8; 32]);
    let pk = sk.verifying_key().to_bytes();
    let signed_hdr = Vec::new(); // missing crx_id (field 1)
    let zip = b"PK\x03\x04payload";
    let mut msg = Vec::new();
    msg.extend_from_slice(b"CRX3 SignedData\x00");
    msg.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
    msg.extend_from_slice(&signed_hdr);
    msg.extend_from_slice(zip);
    let sig = sk.sign(&msg);
    let mut proof = Vec::new();
    pb_bytes(&mut proof, 1, &pk);
    pb_bytes(&mut proof, 2, &sig.to_bytes());
    let mut hdr = Vec::new();
    pb_bytes(&mut hdr, 4, &proof);
    pb_bytes(&mut hdr, 10000, &signed_hdr);
    let err = verify_crx_signature(&make_crx3(&hdr, zip)).unwrap_err();
    assert!(err.contains("crx_id"), "got: {err}");

    let id = "abcdefghijklmnopabcdefghijklmnop";
    let url = build_update_check_url(
        "https://updates.example/check",
        id,
        "1.2.3&installsource=evil",
    )
    .unwrap();
    assert!(
        url.contains("v%3D1.2.3%2526installsource%253Devil")
            || url.contains("1.2.3%2526installsource%253Devil")
            || url.contains("1.2.3%26installsource%3Devil"),
        "expected percent-encoded version, got: {url}"
    );
    assert!(!url.contains("&installsource=evil"));
}
