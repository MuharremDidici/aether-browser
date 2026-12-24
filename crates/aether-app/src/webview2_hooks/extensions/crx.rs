use ed25519_dalek::{Signature as Ed25519Signature, VerifyingKey as Ed25519VerifyingKey};
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Container format detected for an extension archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrxFormat {
    /// Plain ZIP archive (`PK\x03\x04`).
    Zip,
    /// Legacy CRX2 (`Cr24` version 2).
    Crx2,
    /// Modern protobuf-signed CRX3 (`Cr24` version 3).
    Crx3,
}

/// Cryptographic algorithm of an embedded CRX proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrxSignatureAlg {
    /// RSA PKCS#1 v1.5 with SHA-256 (CRX3 field 2 or CRX2).
    RsaSha256,
    /// ECDSA P-256 with SHA-256 (CRX3 field 3).
    EcdsaP256Sha256,
    /// Ed25519 (CRX3 field 4 / Aether publisher proof).
    Ed25519,
}

/// Extracted signature proof inside a CRX header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrxKeyProof {
    /// Signature algorithm.
    pub algorithm: CrxSignatureAlg,
    /// SubjectPublicKeyInfo DER (or raw 32-byte Ed25519 verifying key).
    pub public_key: Vec<u8>,
    /// Raw signature bytes.
    pub signature: Vec<u8>,
    /// Derived 32-char Chromium `a..p` ID for this key.
    pub chromium_id: Option<String>,
}

/// Parsed CRX2 / CRX3 / ZIP header metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrxHeaderInfo {
    /// Archive format (`Zip`, `Crx2`, or `Crx3`).
    pub format: CrxFormat,
    /// Byte offset where the ZIP payload begins.
    pub zip_offset: usize,
    /// Primary 32-char Chromium `a..p` ID if present/derivable.
    pub chromium_id: Option<String>,
    /// All cryptographic key proofs found in the header.
    pub proofs: Vec<CrxKeyProof>,
    /// Raw `SignedData` protobuf bytes (CRX3 field 10000), if present.
    pub signed_header_data: Option<Vec<u8>>,
}

/// Publisher-key pin enforced during CRX verification and auto-updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PublisherKeyPin {
    /// Pinned SHA-256 digest of the publisher's DER SPKI / public key bytes.
    Sha256PublicKey([u8; 32]),
    /// Pinned 32-byte Ed25519 publisher verifying key.
    Ed25519([u8; 32]),
    /// Pinned RSA DER public key (SPKI or PKCS#1).
    RsaDer(Vec<u8>),
    /// Pinned ECDSA P-256 public key (canonical RFC 5480 SPKI DER or uncompressed SEC1 point).
    EcdsaP256(Vec<u8>),
}

impl PublisherKeyPin {
    /// Returns `true` if `candidate_key` satisfies this pin.
    pub fn matches_key(&self, candidate_key: &[u8]) -> bool {
        match self {
            Self::Sha256PublicKey(expected_hash) => {
                let actual: [u8; 32] = Sha256::digest(candidate_key).into();
                actual == *expected_hash
            }
            Self::Ed25519(expected_pk) => candidate_key == expected_pk.as_slice(),
            Self::RsaDer(expected_der) => candidate_key == expected_der.as_slice(),
            Self::EcdsaP256(expected_key) => {
                if candidate_key == expected_key.as_slice() {
                    return true;
                }
                match (
                    extract_p256_sec1_point(expected_key),
                    extract_p256_sec1_point(candidate_key),
                ) {
                    (Ok(exp_sec1), Ok(cand_sec1)) => exp_sec1 == cand_sec1,
                    _ => false,
                }
            }
        }
    }
}

const SHA256_DIGEST_INFO_PREFIX: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05,
    0x00, 0x04, 0x20,
];

/// Strips a CRX2 or CRX3 (`Cr24`) header if present and returns the underlying ZIP byte slice.
pub fn strip_crx_header(archive_bytes: &[u8]) -> Result<&[u8], String> {
    if archive_bytes.len() >= 4 && &archive_bytes[..4] == b"Cr24" {
        if archive_bytes.len() < 12 {
            return Err("Truncated CRX header".to_string());
        }
        let version = u32::from_le_bytes([
            archive_bytes[4],
            archive_bytes[5],
            archive_bytes[6],
            archive_bytes[7],
        ]);
        match version {
            2 => {
                if archive_bytes.len() < 16 {
                    return Err("Truncated CRX2 header".to_string());
                }
                let pub_key_len = u32::from_le_bytes([
                    archive_bytes[8],
                    archive_bytes[9],
                    archive_bytes[10],
                    archive_bytes[11],
                ]) as usize;
                let sig_len = u32::from_le_bytes([
                    archive_bytes[12],
                    archive_bytes[13],
                    archive_bytes[14],
                    archive_bytes[15],
                ]) as usize;
                let offset = 16usize
                    .checked_add(pub_key_len)
                    .and_then(|v| v.checked_add(sig_len))
                    .ok_or_else(|| "CRX2 header length overflow".to_string())?;
                if offset > archive_bytes.len() {
                    return Err("CRX2 header exceeds archive length".to_string());
                }
                Ok(&archive_bytes[offset..])
            }
            3 => {
                let header_size = u32::from_le_bytes([
                    archive_bytes[8],
                    archive_bytes[9],
                    archive_bytes[10],
                    archive_bytes[11],
                ]) as usize;
                let offset = 12usize
                    .checked_add(header_size)
                    .ok_or_else(|| "CRX3 header length overflow".to_string())?;
                if offset > archive_bytes.len() {
                    return Err("CRX3 header exceeds archive length".to_string());
                }
                Ok(&archive_bytes[offset..])
            }
            other => Err(format!("Unsupported CRX version: {other}")),
        }
    } else {
        Ok(archive_bytes)
    }
}

/// Converts a raw 16-byte CRX ID slice into a 32-character Chromium `a..p` extension ID.
pub fn chromium_id_from_raw_bytes(bytes16: &[u8]) -> Option<String> {
    if bytes16.len() < 16 {
        return None;
    }
    let mut out = String::with_capacity(32);
    for &b in &bytes16[..16] {
        out.push((b'a' + (b >> 4)) as char);
        out.push((b'a' + (b & 0x0f)) as char);
    }
    Some(out)
}

/// Computes Chromium's 32-character `a..p` extension ID from a DER SubjectPublicKeyInfo slice.
pub fn chromium_id_from_public_key(der_public_key: &[u8]) -> Option<String> {
    use sha2::Digest;
    if der_public_key.is_empty() {
        return None;
    }
    let digest = sha2::Sha256::digest(der_public_key);
    chromium_id_from_raw_bytes(&digest[..16])
}

/// Decodes a standard base64 `manifest.json` `"key"` string and derives its 32-char Chromium ID.
pub fn chromium_id_from_manifest_key(key_b64: &str) -> Option<String> {
    let cleaned: String = key_b64
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() || !cleaned.len().is_multiple_of(4) {
        return None;
    }
    let decode_val = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let bytes = cleaned.as_bytes();
    let mut der = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.as_chunks::<4>().0 {
        let a = decode_val(chunk[0])?;
        let b = decode_val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if pad2 && !pad3 {
            return None;
        }
        let c = if pad2 { 0 } else { decode_val(chunk[2])? };
        let d = if pad3 { 0 } else { decode_val(chunk[3])? };
        der.push((a << 2) | (b >> 4));
        if !pad2 {
            der.push((b << 4) | (c >> 2));
        }
        if !pad3 {
            der.push((c << 6) | d);
        }
    }
    chromium_id_from_public_key(&der)
}

fn read_protobuf_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 64 {
        let byte = buf[*pos];
        *pos += 1;
        val |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

fn extract_pb_field_bytes(msg: &[u8], target_field: u64) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < msg.len() {
        let Some(tag) = read_protobuf_varint(msg, &mut pos) else {
            break;
        };
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match wire_type {
            0 => {
                if read_protobuf_varint(msg, &mut pos).is_none() {
                    break;
                }
            }
            1 => {
                if pos + 8 > msg.len() {
                    break;
                }
                pos += 8;
            }
            2 => {
                let Some(len) = read_protobuf_varint(msg, &mut pos) else {
                    break;
                };
                let Ok(len) = usize::try_from(len) else {
                    break;
                };
                if pos.saturating_add(len) > msg.len() {
                    break;
                }
                let slice = &msg[pos..pos + len];
                pos += len;
                if field_num == target_field {
                    out.push(slice);
                }
            }
            5 => {
                if pos + 4 > msg.len() {
                    break;
                }
                pos += 4;
            }
            _ => break,
        }
    }
    out
}

/// Extracts Chromium's deterministic 32-char `a..p` ID from a CRX2 or CRX3 header if present.
#[cfg_attr(not(test), allow(dead_code))]
pub fn extract_crx_chromium_id(archive_bytes: &[u8]) -> Option<String> {
    if archive_bytes.len() < 12 || &archive_bytes[..4] != b"Cr24" {
        return None;
    }
    let version = u32::from_le_bytes([
        archive_bytes[4],
        archive_bytes[5],
        archive_bytes[6],
        archive_bytes[7],
    ]);
    match version {
        2 => {
            if archive_bytes.len() < 16 {
                return None;
            }
            let pub_key_len = u32::from_le_bytes([
                archive_bytes[8],
                archive_bytes[9],
                archive_bytes[10],
                archive_bytes[11],
            ]) as usize;
            let end = 16usize.checked_add(pub_key_len)?;
            let pub_key = archive_bytes.get(16..end)?;
            chromium_id_from_public_key(pub_key)
        }
        3 => {
            let header_size = u32::from_le_bytes([
                archive_bytes[8],
                archive_bytes[9],
                archive_bytes[10],
                archive_bytes[11],
            ]) as usize;
            let end = 12usize.checked_add(header_size)?;
            let header = archive_bytes.get(12..end)?;
            // Prefer cryptographic public_key proof (field 2 = sha256_with_rsa, field 3 = sha256_with_ecdsa, field 4 = ed25519).
            for proof_field in [2u64, 3u64, 4u64] {
                for proof in extract_pb_field_bytes(header, proof_field) {
                    if let Some(pub_key) = extract_pb_field_bytes(proof, 1).into_iter().next() {
                        if let Some(id) = chromium_id_from_public_key(pub_key) {
                            return Some(id);
                        }
                    }
                }
            }
            // Fallback: SignedData (field 10000) -> crx_id (field 1, 16 bytes).
            if let Some(signed_hdr) = extract_pb_field_bytes(header, 10000).into_iter().next() {
                if let Some(crx_id) = extract_pb_field_bytes(signed_hdr, 1).into_iter().next() {
                    if crx_id.len() == 16 {
                        return chromium_id_from_raw_bytes(crx_id);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Parses a CRX2 (`Cr24` v2), CRX3 (`Cr24` v3), or plain ZIP header and extracts all key proofs.
pub fn parse_crx_header(archive_bytes: &[u8]) -> Result<CrxHeaderInfo, String> {
    if archive_bytes.len() < 4 {
        return Err("Archive shorter than 4 bytes".to_string());
    }
    if &archive_bytes[..4] != b"Cr24" {
        return Ok(CrxHeaderInfo {
            format: CrxFormat::Zip,
            zip_offset: 0,
            chromium_id: None,
            proofs: Vec::new(),
            signed_header_data: None,
        });
    }
    if archive_bytes.len() < 12 {
        return Err("Truncated CRX header".to_string());
    }
    let version = u32::from_le_bytes([
        archive_bytes[4],
        archive_bytes[5],
        archive_bytes[6],
        archive_bytes[7],
    ]);
    match version {
        2 => {
            if archive_bytes.len() < 16 {
                return Err("Truncated CRX2 header".to_string());
            }
            let pub_key_len = u32::from_le_bytes([
                archive_bytes[8],
                archive_bytes[9],
                archive_bytes[10],
                archive_bytes[11],
            ]) as usize;
            let sig_len = u32::from_le_bytes([
                archive_bytes[12],
                archive_bytes[13],
                archive_bytes[14],
                archive_bytes[15],
            ]) as usize;
            let zip_offset = 16usize
                .checked_add(pub_key_len)
                .and_then(|v| v.checked_add(sig_len))
                .ok_or_else(|| "CRX2 header length overflow".to_string())?;
            if zip_offset > archive_bytes.len() {
                return Err("CRX2 header exceeds archive length".to_string());
            }
            let pub_key = archive_bytes[16..16 + pub_key_len].to_vec();
            let sig = archive_bytes[16 + pub_key_len..zip_offset].to_vec();
            let chromium_id = chromium_id_from_public_key(&pub_key);
            let proofs = if pub_key.is_empty() {
                Vec::new()
            } else {
                vec![CrxKeyProof {
                    algorithm: CrxSignatureAlg::RsaSha256,
                    public_key: pub_key,
                    signature: sig,
                    chromium_id: chromium_id.clone(),
                }]
            };
            Ok(CrxHeaderInfo {
                format: CrxFormat::Crx2,
                zip_offset,
                chromium_id,
                proofs,
                signed_header_data: None,
            })
        }
        3 => {
            let header_size = u32::from_le_bytes([
                archive_bytes[8],
                archive_bytes[9],
                archive_bytes[10],
                archive_bytes[11],
            ]) as usize;
            let zip_offset = 12usize
                .checked_add(header_size)
                .ok_or_else(|| "CRX3 header length overflow".to_string())?;
            if zip_offset > archive_bytes.len() {
                return Err("CRX3 header exceeds archive length".to_string());
            }
            let header = &archive_bytes[12..zip_offset];
            let mut proofs = Vec::new();
            for (field, alg) in [
                (2u64, CrxSignatureAlg::RsaSha256),
                (3u64, CrxSignatureAlg::EcdsaP256Sha256),
                (4u64, CrxSignatureAlg::Ed25519),
            ] {
                for proof in extract_pb_field_bytes(header, field) {
                    let pk = extract_pb_field_bytes(proof, 1)
                        .into_iter()
                        .next()
                        .unwrap_or(&[])
                        .to_vec();
                    let sig = extract_pb_field_bytes(proof, 2)
                        .into_iter()
                        .next()
                        .unwrap_or(&[])
                        .to_vec();
                    if !pk.is_empty() || !sig.is_empty() {
                        let cid = chromium_id_from_public_key(&pk);
                        proofs.push(CrxKeyProof {
                            algorithm: alg,
                            public_key: pk,
                            signature: sig,
                            chromium_id: cid,
                        });
                    }
                }
            }

            let signed_header_data = extract_pb_field_bytes(header, 10000)
                .into_iter()
                .next()
                .map(|s| s.to_vec());

            let signed_crx_id = signed_header_data.as_deref().and_then(|signed_hdr| {
                let raw = extract_pb_field_bytes(signed_hdr, 1).into_iter().next()?;
                chromium_id_from_raw_bytes(raw)
            });

            let proof_id = proofs.iter().find_map(|p| p.chromium_id.clone());
            if let (Some(signed_id), Some(pk_id)) = (&signed_crx_id, &proof_id) {
                if signed_id != pk_id {
                    return Err(format!(
                        "CRX3 SignedData crx_id ({signed_id}) mismatches proof public key ({pk_id})"
                    ));
                }
            }

            Ok(CrxHeaderInfo {
                format: CrxFormat::Crx3,
                zip_offset,
                chromium_id: proof_id.or(signed_crx_id),
                proofs,
                signed_header_data,
            })
        }
        other => Err(format!("Unsupported CRX version: {other}")),
    }
}

fn build_crx3_signed_payload(
    signed_header_data: &[u8],
    zip_bytes: &[u8],
) -> Result<Vec<u8>, String> {
    let header_len = u32::try_from(signed_header_data.len())
        .map_err(|_| "CRX3 signed_header_data exceeds 4 GiB".to_string())?;
    const DOMAIN_PREFIX: &[u8] = b"CRX3 SignedData\x00";
    let mut payload =
        Vec::with_capacity(DOMAIN_PREFIX.len() + 4 + signed_header_data.len() + zip_bytes.len());
    payload.extend_from_slice(DOMAIN_PREFIX);
    payload.extend_from_slice(&header_len.to_le_bytes());
    payload.extend_from_slice(signed_header_data);
    payload.extend_from_slice(zip_bytes);
    Ok(payload)
}

fn verify_rsa_sha256(
    public_key_der: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), String> {
    let pub_key = RsaPublicKey::from_public_key_der(public_key_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(public_key_der))
        .map_err(|e| format!("Invalid RSA public key in CRX proof: {e}"))?;
    let digest = Sha256::digest(message);
    let scheme = Pkcs1v15Sign {
        hash_len: Some(32),
        prefix: Box::new(SHA256_DIGEST_INFO_PREFIX),
    };
    pub_key
        .verify(scheme, &digest, signature_bytes)
        .map_err(|e| format!("CRX RSA-SHA256 signature verification failed: {e}"))
}

fn verify_ed25519(
    public_key_bytes: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), String> {
    let pk_arr: [u8; 32] = public_key_bytes.try_into().map_err(|_| {
        format!(
            "Ed25519 public key must be 32 bytes, got {}",
            public_key_bytes.len()
        )
    })?;
    let vk = Ed25519VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| format!("Invalid Ed25519 public key in CRX proof: {e}"))?;
    let sig = Ed25519Signature::try_from(signature_bytes)
        .map_err(|e| format!("Invalid Ed25519 signature in CRX proof: {e}"))?;
    vk.verify_strict(message, &sig)
        .map_err(|e| format!("CRX Ed25519 signature verification failed: {e}"))
}

fn read_der_tlv(buf: &[u8], expected_tag: u8) -> Result<(&[u8], &[u8]), String> {
    let (&tag, rest) = buf
        .split_first()
        .ok_or_else(|| "Truncated DER TLV tag".to_string())?;
    if tag != expected_tag {
        return Err(format!(
            "Unexpected DER tag: expected 0x{expected_tag:02x}, got 0x{tag:02x}"
        ));
    }
    let (&len_byte, rest) = rest
        .split_first()
        .ok_or_else(|| "Truncated DER TLV length".to_string())?;
    let (len, after_len) = if len_byte & 0x80 == 0 {
        (usize::from(len_byte), rest)
    } else {
        let num_bytes = usize::from(len_byte & 0x7f);
        if num_bytes == 0 || num_bytes > std::mem::size_of::<usize>() {
            return Err("Invalid DER length encoding".to_string());
        }
        if rest.len() < num_bytes {
            return Err("Truncated DER long-form length".to_string());
        }
        // Canonical DER forbids leading zero bytes and short values encoded in long form.
        if rest[0] == 0 {
            return Err("Non-canonical DER length leading zero".to_string());
        }
        let mut val = 0usize;
        for &b in &rest[..num_bytes] {
            val = val
                .checked_shl(8)
                .and_then(|v| v.checked_add(usize::from(b)))
                .ok_or_else(|| "DER length overflow".to_string())?;
        }
        if val < 128 {
            return Err("Non-canonical DER long-form length".to_string());
        }
        (val, &rest[num_bytes..])
    };
    if after_len.len() < len {
        return Err("Truncated DER TLV value".to_string());
    }
    Ok((&after_len[..len], &after_len[len..]))
}

fn parse_p256_spki_der(spki_der: &[u8]) -> Result<&[u8], String> {
    // RFC 5480: id-ecPublicKey (1.2.840.10045.2.1) & prime256v1/secp256r1 (1.2.840.10045.3.1.7)
    const OID_EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
    const OID_PRIME256V1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];

    let (outer, trailing) = read_der_tlv(spki_der, 0x30)?;
    if !trailing.is_empty() {
        return Err("Trailing bytes after P-256 SPKI SEQUENCE".to_string());
    }
    let (alg_seq, rest) = read_der_tlv(outer, 0x30)?;
    let (key_oid, alg_rest) = read_der_tlv(alg_seq, 0x06)?;
    if key_oid != OID_EC_PUBLIC_KEY {
        return Err("P-256 SPKI algorithm OID is not id-ecPublicKey".to_string());
    }
    let (curve_oid, alg_trailing) = read_der_tlv(alg_rest, 0x06)?;
    if curve_oid != OID_PRIME256V1 || !alg_trailing.is_empty() {
        return Err("P-256 SPKI curve OID is not prime256v1/secp256r1".to_string());
    }
    let (bit_str, spki_trailing) = read_der_tlv(rest, 0x03)?;
    if !spki_trailing.is_empty() {
        return Err("Trailing bytes inside P-256 SPKI SEQUENCE".to_string());
    }
    let (&unused_bits, sec1) = bit_str
        .split_first()
        .ok_or_else(|| "Empty P-256 SPKI BIT STRING".to_string())?;
    if unused_bits != 0 {
        return Err("Non-zero unused bits in P-256 SPKI BIT STRING".to_string());
    }
    let valid_uncompressed = sec1.len() == 65 && sec1[0] == 0x04;
    let valid_compressed = sec1.len() == 33 && (sec1[0] == 0x02 || sec1[0] == 0x03);
    if !valid_uncompressed && !valid_compressed {
        return Err("Invalid SEC1 point encoding inside P-256 SPKI".to_string());
    }
    Ok(sec1)
}

fn extract_p256_sec1_point(public_key_bytes: &[u8]) -> Result<&[u8], String> {
    if public_key_bytes.len() == 65 && public_key_bytes[0] == 0x04 {
        Ok(public_key_bytes)
    } else {
        parse_p256_spki_der(public_key_bytes)
    }
}

fn verify_ecdsa_p256_sha256(
    public_key_bytes: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), String> {
    use p256::ecdsa::signature::Verifier as _;
    let sec1 = extract_p256_sec1_point(public_key_bytes)?;
    let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(sec1)
        .map_err(|e| format!("Invalid P-256 public key in CRX proof: {e}"))?;
    let sig = p256::ecdsa::Signature::from_der(signature_bytes)
        .map_err(|e| format!("Invalid P-256 DER signature in CRX proof: {e}"))?;
    vk.verify(message, &sig)
        .map_err(|e| format!("CRX ECDSA P-256 signature verification failed: {e}"))
}

/// Cryptographically verifies a CRX2 or CRX3 archive's signature proof(s) and ensures the
/// verified key's derived Chromium ID matches `SignedData.crx_id` when present.
pub fn verify_crx_signature(archive_bytes: &[u8]) -> Result<CrxHeaderInfo, String> {
    verify_crx_signature_inner(archive_bytes, None)
}

/// Cryptographically verifies a CRX2 or CRX3 archive AND enforces that the verified proof
/// matches `pin` (publisher-key pinning parity with `aether-engine-cef`).
#[allow(dead_code)]
pub fn verify_crx_publisher_signature(
    archive_bytes: &[u8],
    pin: &PublisherKeyPin,
) -> Result<CrxHeaderInfo, String> {
    verify_crx_signature_inner(archive_bytes, Some(pin))
}

fn verify_crx_signature_inner(
    archive_bytes: &[u8],
    pin: Option<&PublisherKeyPin>,
) -> Result<CrxHeaderInfo, String> {
    let mut header = parse_crx_header(archive_bytes)?;
    if header.format == CrxFormat::Zip {
        return Err("Plain ZIP archive does not carry a CRX cryptographic signature".to_string());
    }
    if header.proofs.is_empty() {
        return Err("CRX archive contains no asymmetric signature proofs".to_string());
    }

    let zip_bytes = &archive_bytes[header.zip_offset..];
    let (signed_payload, signed_crx_id) = match header.format {
        CrxFormat::Crx3 => {
            let signed_hdr = header
                .signed_header_data
                .as_deref()
                .ok_or_else(|| "CRX3 header missing SignedData (field 10000)".to_string())?;
            let sid = extract_pb_field_bytes(signed_hdr, 1)
                .into_iter()
                .next()
                .and_then(chromium_id_from_raw_bytes);
            (build_crx3_signed_payload(signed_hdr, zip_bytes)?, sid)
        }
        CrxFormat::Crx2 => (zip_bytes.to_vec(), None),
        CrxFormat::Zip => unreachable!(),
    };

    let mut matched_pin = false;
    let mut last_err = "CRX signature verification failed".to_string();
    for proof in &header.proofs {
        if let Some(expected_pin) = pin {
            if !expected_pin.matches_key(&proof.public_key) {
                continue;
            }
            matched_pin = true;
        }
        let verify_res = match proof.algorithm {
            CrxSignatureAlg::RsaSha256 => {
                verify_rsa_sha256(&proof.public_key, &signed_payload, &proof.signature)
            }
            CrxSignatureAlg::Ed25519 => {
                verify_ed25519(&proof.public_key, &signed_payload, &proof.signature)
            }
            CrxSignatureAlg::EcdsaP256Sha256 => {
                verify_ecdsa_p256_sha256(&proof.public_key, &signed_payload, &proof.signature)
            }
        };
        match verify_res {
            Ok(()) => {
                if let Some(ref expected_id) = signed_crx_id {
                    if proof.chromium_id.as_deref() != Some(expected_id.as_str()) {
                        last_err = format!(
                            "CRX3 verified proof key ID ({:?}) does not match SignedData crx_id ({expected_id})",
                            proof.chromium_id
                        );
                        continue;
                    }
                }
                header.chromium_id = proof.chromium_id.clone().or(signed_crx_id);
                return Ok(header);
            }
            Err(err) => last_err = err,
        }
    }

    if pin.is_some() && !matched_pin {
        return Err("No CRX header key proof matched the pinned publisher key".to_string());
    }
    Err(last_err)
}
