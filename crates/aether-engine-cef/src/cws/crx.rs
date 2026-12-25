//! CRX2/CRX3 header parsing, protobuf wire helpers, and publisher-key signature verification.

use super::{chromium_id_from_public_key, chromium_id_from_raw_bytes, CwsError};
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

/// Publisher-key pin enforced during CRX verification and 6-hour auto-updates.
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

fn extract_pb_field_bytes(msg: &[u8], target_field: u64) -> Result<Vec<&[u8]>, CwsError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < msg.len() {
        let tag = read_protobuf_varint(msg, &mut pos).ok_or_else(|| {
            CwsError::InvalidArchive("truncated protobuf tag in CRX3 header".into())
        })?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match wire_type {
            0 => {
                read_protobuf_varint(msg, &mut pos).ok_or_else(|| {
                    CwsError::InvalidArchive("truncated protobuf varint in CRX3 header".into())
                })?;
            }
            1 => {
                if pos.checked_add(8).is_none_or(|end| end > msg.len()) {
                    return Err(CwsError::InvalidArchive(
                        "truncated protobuf 64-bit field in CRX3 header".into(),
                    ));
                }
                pos += 8;
            }
            2 => {
                let len = read_protobuf_varint(msg, &mut pos).ok_or_else(|| {
                    CwsError::InvalidArchive("truncated protobuf length in CRX3 header".into())
                })?;
                let len = usize::try_from(len).map_err(|_| {
                    CwsError::InvalidArchive("protobuf field length overflow in CRX3 header".into())
                })?;
                let end = pos.checked_add(len).ok_or_else(|| {
                    CwsError::InvalidArchive("protobuf field offset overflow in CRX3 header".into())
                })?;
                if end > msg.len() {
                    return Err(CwsError::InvalidArchive(
                        "truncated protobuf length-delimited field in CRX3 header".into(),
                    ));
                }
                let slice = &msg[pos..end];
                pos = end;
                if field_num == target_field {
                    out.push(slice);
                }
            }
            5 => {
                if pos.checked_add(4).is_none_or(|end| end > msg.len()) {
                    return Err(CwsError::InvalidArchive(
                        "truncated protobuf 32-bit field in CRX3 header".into(),
                    ));
                }
                pos += 4;
            }
            other => {
                return Err(CwsError::InvalidArchive(format!(
                    "unsupported protobuf wire type {other} in CRX3 header"
                )));
            }
        }
    }
    Ok(out)
}

/// Parses a CRX2 (`Cr24` v2), CRX3 (`Cr24` v3), or plain ZIP header.
pub fn parse_crx_header(archive_bytes: &[u8]) -> Result<CrxHeaderInfo, CwsError> {
    if archive_bytes.len() < 4 {
        return Err(CwsError::InvalidArchive(
            "archive shorter than 4 bytes".to_string(),
        ));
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
        return Err(CwsError::InvalidArchive("truncated CRX header".to_string()));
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
                return Err(CwsError::InvalidArchive(
                    "truncated CRX2 header".to_string(),
                ));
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
                .ok_or_else(|| CwsError::InvalidArchive("CRX2 header length overflow".into()))?;
            if zip_offset > archive_bytes.len() {
                return Err(CwsError::InvalidArchive(
                    "CRX2 header exceeds archive length".to_string(),
                ));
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
                .ok_or_else(|| CwsError::InvalidArchive("CRX3 header length overflow".into()))?;
            if zip_offset > archive_bytes.len() {
                return Err(CwsError::InvalidArchive(
                    "CRX3 header exceeds archive length".to_string(),
                ));
            }
            let header = &archive_bytes[12..zip_offset];
            let mut proofs = Vec::new();
            for (field, alg) in [
                (2u64, CrxSignatureAlg::RsaSha256),
                (3u64, CrxSignatureAlg::EcdsaP256Sha256),
                (4u64, CrxSignatureAlg::Ed25519),
            ] {
                for proof in extract_pb_field_bytes(header, field)? {
                    let pk = extract_pb_field_bytes(proof, 1)?
                        .into_iter()
                        .next()
                        .unwrap_or(&[])
                        .to_vec();
                    let sig = extract_pb_field_bytes(proof, 2)?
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

            let signed_header_data = extract_pb_field_bytes(header, 10000)?
                .into_iter()
                .next()
                .map(|s| s.to_vec());

            let signed_crx_id = match signed_header_data.as_deref() {
                Some(signed_hdr) => extract_pb_field_bytes(signed_hdr, 1)?
                    .into_iter()
                    .next()
                    .and_then(chromium_id_from_raw_bytes),
                None => None,
            };

            let proof_id = proofs.iter().find_map(|p| p.chromium_id.clone());
            if let (Some(signed_id), Some(pk_id)) = (&signed_crx_id, &proof_id) {
                if signed_id != pk_id {
                    return Err(CwsError::InvalidArchive(format!(
                        "CRX3 SignedData crx_id ({signed_id}) mismatches proof public key ({pk_id})"
                    )));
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
        other => Err(CwsError::InvalidArchive(format!(
            "unsupported CRX version: {other}"
        ))),
    }
}

fn build_crx3_signed_payload(
    signed_header_data: &[u8],
    zip_bytes: &[u8],
) -> Result<Vec<u8>, CwsError> {
    let header_len = u32::try_from(signed_header_data.len())
        .map_err(|_| CwsError::InvalidArchive("CRX3 signed_header_data exceeds 4 GiB".into()))?;
    const DOMAIN_PREFIX: &[u8] = b"CRX3 SignedData\x00";
    let mut payload =
        Vec::with_capacity(DOMAIN_PREFIX.len() + 4 + signed_header_data.len() + zip_bytes.len());
    payload.extend_from_slice(DOMAIN_PREFIX);
    payload.extend_from_slice(&header_len.to_le_bytes());
    payload.extend_from_slice(signed_header_data);
    payload.extend_from_slice(zip_bytes);
    Ok(payload)
}

const SHA256_DIGEST_INFO_PREFIX: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05,
    0x00, 0x04, 0x20,
];

fn verify_rsa_sha256(
    public_key_der: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), CwsError> {
    let pub_key = RsaPublicKey::from_public_key_der(public_key_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(public_key_der))
        .map_err(|e| {
            CwsError::SignatureVerificationFailed(format!("invalid RSA public key: {e}"))
        })?;
    let digest = Sha256::digest(message);
    let scheme = Pkcs1v15Sign {
        hash_len: Some(32),
        prefix: Box::new(SHA256_DIGEST_INFO_PREFIX),
    };
    pub_key
        .verify(scheme, &digest, signature_bytes)
        .map_err(|e| CwsError::SignatureVerificationFailed(format!("RSA signature mismatch: {e}")))
}

fn verify_ed25519(
    public_key_bytes: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), CwsError> {
    let pk_arr: [u8; 32] = public_key_bytes.try_into().map_err(|_| {
        CwsError::SignatureVerificationFailed(format!(
            "Ed25519 public key must be 32 bytes, got {}",
            public_key_bytes.len()
        ))
    })?;
    let vk = Ed25519VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| CwsError::SignatureVerificationFailed(format!("invalid Ed25519 key: {e}")))?;
    let sig = Ed25519Signature::try_from(signature_bytes).map_err(|e| {
        CwsError::SignatureVerificationFailed(format!("invalid Ed25519 signature: {e}"))
    })?;
    vk.verify_strict(message, &sig).map_err(|e| {
        CwsError::SignatureVerificationFailed(format!("Ed25519 signature mismatch: {e}"))
    })
}

fn read_der_tlv(buf: &[u8], expected_tag: u8) -> Result<(&[u8], &[u8]), CwsError> {
    let (&tag, rest) = buf
        .split_first()
        .ok_or_else(|| CwsError::SignatureVerificationFailed("truncated DER TLV tag".into()))?;
    if tag != expected_tag {
        return Err(CwsError::SignatureVerificationFailed(format!(
            "unexpected DER tag: expected 0x{expected_tag:02x}, got 0x{tag:02x}"
        )));
    }
    let (&len_byte, rest) = rest
        .split_first()
        .ok_or_else(|| CwsError::SignatureVerificationFailed("truncated DER TLV length".into()))?;
    let (len, after_len) = if len_byte & 0x80 == 0 {
        (usize::from(len_byte), rest)
    } else {
        let num_bytes = usize::from(len_byte & 0x7f);
        if num_bytes == 0 || num_bytes > std::mem::size_of::<usize>() {
            return Err(CwsError::SignatureVerificationFailed(
                "invalid DER length encoding".into(),
            ));
        }
        if rest.len() < num_bytes {
            return Err(CwsError::SignatureVerificationFailed(
                "truncated DER long-form length".into(),
            ));
        }
        if rest[0] == 0 {
            return Err(CwsError::SignatureVerificationFailed(
                "non-canonical DER length leading zero".into(),
            ));
        }
        let mut val = 0usize;
        for &b in &rest[..num_bytes] {
            val = val
                .checked_shl(8)
                .and_then(|v| v.checked_add(usize::from(b)))
                .ok_or_else(|| {
                    CwsError::SignatureVerificationFailed("DER length overflow".into())
                })?;
        }
        if val < 128 {
            return Err(CwsError::SignatureVerificationFailed(
                "non-canonical DER long-form length".into(),
            ));
        }
        (val, &rest[num_bytes..])
    };
    if after_len.len() < len {
        return Err(CwsError::SignatureVerificationFailed(
            "truncated DER TLV value".into(),
        ));
    }
    Ok((&after_len[..len], &after_len[len..]))
}

fn parse_p256_spki_der(spki_der: &[u8]) -> Result<&[u8], CwsError> {
    // RFC 5480: id-ecPublicKey (1.2.840.10045.2.1) & prime256v1/secp256r1 (1.2.840.10045.3.1.7)
    const OID_EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
    const OID_PRIME256V1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];

    let (outer, trailing) = read_der_tlv(spki_der, 0x30)?;
    if !trailing.is_empty() {
        return Err(CwsError::SignatureVerificationFailed(
            "trailing bytes after P-256 SPKI SEQUENCE".into(),
        ));
    }
    let (alg_seq, rest) = read_der_tlv(outer, 0x30)?;
    let (key_oid, alg_rest) = read_der_tlv(alg_seq, 0x06)?;
    if key_oid != OID_EC_PUBLIC_KEY {
        return Err(CwsError::SignatureVerificationFailed(
            "P-256 SPKI algorithm OID is not id-ecPublicKey".into(),
        ));
    }
    let (curve_oid, alg_trailing) = read_der_tlv(alg_rest, 0x06)?;
    if curve_oid != OID_PRIME256V1 || !alg_trailing.is_empty() {
        return Err(CwsError::SignatureVerificationFailed(
            "P-256 SPKI curve OID is not prime256v1/secp256r1".into(),
        ));
    }
    let (bit_str, spki_trailing) = read_der_tlv(rest, 0x03)?;
    if !spki_trailing.is_empty() {
        return Err(CwsError::SignatureVerificationFailed(
            "trailing bytes inside P-256 SPKI SEQUENCE".into(),
        ));
    }
    let (&unused_bits, sec1) = bit_str.split_first().ok_or_else(|| {
        CwsError::SignatureVerificationFailed("empty P-256 SPKI BIT STRING".into())
    })?;
    if unused_bits != 0 {
        return Err(CwsError::SignatureVerificationFailed(
            "non-zero unused bits in P-256 SPKI BIT STRING".into(),
        ));
    }
    let valid_uncompressed = sec1.len() == 65 && sec1[0] == 0x04;
    let valid_compressed = sec1.len() == 33 && (sec1[0] == 0x02 || sec1[0] == 0x03);
    if !valid_uncompressed && !valid_compressed {
        return Err(CwsError::SignatureVerificationFailed(
            "invalid SEC1 point encoding inside P-256 SPKI".into(),
        ));
    }
    Ok(sec1)
}

fn extract_p256_sec1_point(public_key_bytes: &[u8]) -> Result<&[u8], CwsError> {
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
) -> Result<(), CwsError> {
    use p256::ecdsa::signature::Verifier as _;
    let sec1 = extract_p256_sec1_point(public_key_bytes)?;
    let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(sec1)
        .map_err(|e| CwsError::SignatureVerificationFailed(format!("invalid P-256 key: {e}")))?;
    let sig = p256::ecdsa::Signature::from_der(signature_bytes).map_err(|e| {
        CwsError::SignatureVerificationFailed(format!("invalid P-256 DER sig: {e}"))
    })?;
    vk.verify(message, &sig)
        .map_err(|e| CwsError::SignatureVerificationFailed(format!("P-256 sig mismatch: {e}")))
}

/// Verifies a CRX2/CRX3 archive's cryptographic signature AND checks publisher-key pinning.
///
/// For CRX3, verifies against `b"CRX3 SignedData\x00" || u32_le(signed_header.len()) || signed_header || zip`.
/// For CRX2, verifies the RSA-SHA256 signature over the ZIP payload.
pub fn verify_crx_publisher_signature(
    archive_bytes: &[u8],
    pin: &PublisherKeyPin,
) -> Result<CrxHeaderInfo, CwsError> {
    let header = parse_crx_header(archive_bytes)?;
    if header.format == CrxFormat::Zip {
        return Err(CwsError::SignatureVerificationFailed(
            "unsigned plain ZIP archive cannot satisfy publisher-key pinning".to_string(),
        ));
    }
    if header.proofs.is_empty() {
        return Err(CwsError::SignatureVerificationFailed(
            "CRX header contains no asymmetric key proofs".to_string(),
        ));
    }

    let zip_bytes = &archive_bytes[header.zip_offset..];
    let signed_payload = match header.format {
        CrxFormat::Crx3 => {
            let signed_hdr = header.signed_header_data.as_deref().ok_or_else(|| {
                CwsError::SignatureVerificationFailed(
                    "CRX3 header missing SignedData (field 10000)".to_string(),
                )
            })?;
            build_crx3_signed_payload(signed_hdr, zip_bytes)?
        }
        CrxFormat::Crx2 => zip_bytes.to_vec(),
        CrxFormat::Zip => unreachable!(),
    };

    let mut last_verify_err: Option<CwsError> = None;
    for proof in &header.proofs {
        if !pin.matches_key(&proof.public_key) {
            continue;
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
            Ok(()) => return Ok(header),
            Err(err) => last_verify_err = Some(err),
        }
    }

    if let Some(err) = last_verify_err {
        return Err(err);
    }

    Err(CwsError::SignatureVerificationFailed(
        "no CRX header key proof matched the pinned publisher key".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer as _;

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

    fn build_p256_crx3(sk: &p256::ecdsa::SigningKey, pub_key_bytes: &[u8], zip: &[u8]) -> Vec<u8> {
        let digest = Sha256::digest(pub_key_bytes);
        let mut signed_hdr = Vec::new();
        pb_bytes(&mut signed_hdr, 1, &digest[..16]);

        let mut msg = Vec::new();
        msg.extend_from_slice(b"CRX3 SignedData\x00");
        msg.extend_from_slice(&(signed_hdr.len() as u32).to_le_bytes());
        msg.extend_from_slice(&signed_hdr);
        msg.extend_from_slice(zip);

        let sig: p256::ecdsa::Signature = sk.sign(&msg);
        let mut proof = Vec::new();
        pb_bytes(&mut proof, 1, pub_key_bytes);
        pb_bytes(&mut proof, 2, sig.to_der().as_bytes());

        let mut hdr = Vec::new();
        pb_bytes(&mut hdr, 3, &proof);
        pb_bytes(&mut hdr, 10000, &signed_hdr);

        let mut out = Vec::new();
        out.extend_from_slice(b"Cr24");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(hdr.len() as u32).to_le_bytes());
        out.extend_from_slice(&hdr);
        out.extend_from_slice(zip);
        out
    }

    #[test]
    fn strict_rfc5480_p256_spki_and_ecdsa_pin_reject_forged_prefix() {
        let sk = p256::ecdsa::SigningKey::from_slice(&[0x33u8; 32]).unwrap();
        let pk_point = sk.verifying_key().to_encoded_point(false);
        let mut spki = vec![
            0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
            0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
        ];
        spki.extend_from_slice(pk_point.as_bytes());

        let zip = b"PK\x03\x04dummy-zip-body";
        let valid_crx = build_p256_crx3(&sk, &spki, zip);
        assert!(verify_crx_publisher_signature(
            &valid_crx,
            &PublisherKeyPin::EcdsaP256(spki.clone())
        )
        .is_ok());
        assert!(verify_crx_publisher_signature(
            &valid_crx,
            &PublisherKeyPin::EcdsaP256(pk_point.as_bytes().to_vec())
        )
        .is_ok());

        // Mismatched P-256 key pin is rejected.
        let other_sk = p256::ecdsa::SigningKey::from_slice(&[0x44u8; 32]).unwrap();
        let other_pk = other_sk.verifying_key().to_encoded_point(false);
        assert!(verify_crx_publisher_signature(
            &valid_crx,
            &PublisherKeyPin::EcdsaP256(other_pk.as_bytes().to_vec())
        )
        .is_err());

        // Forged garbage prefix + trailing 65-byte point must be rejected!
        let mut fake_spki = b"garbage-prefix-not-der".to_vec();
        fake_spki.extend_from_slice(pk_point.as_bytes());
        let fake_crx = build_p256_crx3(&sk, &fake_spki, zip);
        assert!(verify_crx_publisher_signature(
            &fake_crx,
            &PublisherKeyPin::Sha256PublicKey(Sha256::digest(&fake_spki).into())
        )
        .is_err());

        // Wrong curve OID inside SPKI must be rejected.
        let mut bad_oid = spki;
        bad_oid[22] = 0x08;
        let bad_oid_crx = build_p256_crx3(&sk, &bad_oid, zip);
        assert!(verify_crx_publisher_signature(
            &bad_oid_crx,
            &PublisherKeyPin::Sha256PublicKey(Sha256::digest(&bad_oid).into())
        )
        .is_err());
    }
}
