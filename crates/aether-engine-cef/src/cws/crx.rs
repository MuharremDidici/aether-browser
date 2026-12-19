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

    for proof in &header.proofs {
        if !pin.matches_key(&proof.public_key) {
            continue;
        }
        match proof.algorithm {
            CrxSignatureAlg::RsaSha256 => {
                verify_rsa_sha256(&proof.public_key, &signed_payload, &proof.signature)?;
                return Ok(header);
            }
            CrxSignatureAlg::Ed25519 => {
                verify_ed25519(&proof.public_key, &signed_payload, &proof.signature)?;
                return Ok(header);
            }
            CrxSignatureAlg::EcdsaP256Sha256 => {
                // Support uncompressed SEC1 or trailing 65-byte uncompressed point from P-256 SPKI DER.
                use p256::ecdsa::signature::Verifier as _;
                let sec1 = if proof.public_key.len() == 65 && proof.public_key[0] == 0x04 {
                    &proof.public_key[..]
                } else if proof.public_key.len() > 65 {
                    let tail = &proof.public_key[proof.public_key.len() - 65..];
                    if tail[0] == 0x04 {
                        tail
                    } else {
                        return Err(CwsError::SignatureVerificationFailed(
                            "unsupported P-256 SPKI key encoding".to_string(),
                        ));
                    }
                } else {
                    return Err(CwsError::SignatureVerificationFailed(
                        "invalid P-256 public key length".to_string(),
                    ));
                };
                let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(sec1).map_err(|e| {
                    CwsError::SignatureVerificationFailed(format!("invalid P-256 key: {e}"))
                })?;
                let sig = p256::ecdsa::Signature::from_der(&proof.signature).map_err(|e| {
                    CwsError::SignatureVerificationFailed(format!("invalid P-256 DER sig: {e}"))
                })?;
                vk.verify(&signed_payload, &sig).map_err(|e| {
                    CwsError::SignatureVerificationFailed(format!("P-256 sig mismatch: {e}"))
                })?;
                return Ok(header);
            }
        }
    }

    Err(CwsError::SignatureVerificationFailed(
        "no CRX header key proof matched the pinned publisher key".to_string(),
    ))
}
