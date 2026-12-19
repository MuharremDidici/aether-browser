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
            // Prefer cryptographic public_key proof (field 2 = sha256_with_rsa, field 3 = sha256_with_ecdsa).
            for proof_field in [2u64, 3u64] {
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
