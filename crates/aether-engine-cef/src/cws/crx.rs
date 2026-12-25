//! CRX2/CRX3 header parsing and publisher-key signature verification (delegated to `aether-core`).

use super::CwsError;
pub use aether_core::extensions_pkg::{
    CrxFormat, CrxHeaderInfo, CrxKeyProof, CrxSignatureAlg, PublisherKeyPin,
};

/// Parses a CRX2 (`Cr24` v2), CRX3 (`Cr24` v3), or plain ZIP header.
pub fn parse_crx_header(archive_bytes: &[u8]) -> Result<CrxHeaderInfo, CwsError> {
    aether_core::extensions_pkg::parse_crx_header(archive_bytes).map_err(CwsError::InvalidArchive)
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
    aether_core::extensions_pkg::verify_crx_publisher_signature(archive_bytes, pin)
        .map_err(CwsError::SignatureVerificationFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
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
