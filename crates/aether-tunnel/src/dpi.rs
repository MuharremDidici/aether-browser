use tokio::io::{AsyncWrite, AsyncWriteExt};

/// Span of the SNI hostname inside a TLS `ClientHello` buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlsSniSpan {
    /// TLS record protocol version bytes (e.g. `[0x03, 0x01]`).
    pub record_version: [u8; 2],
    /// End offset of the first TLS record (`5 + record_len`).
    pub record_end: usize,
    /// Start byte offset of the SNI hostname within `buf`.
    pub sni_start: usize,
    /// End byte offset (exclusive) of the SNI hostname within `buf`.
    pub sni_end: usize,
}

/// Inspects `buf` for a TLS Handshake record (`0x16`) containing a `ClientHello` (`0x01`)
/// with an SNI (`server_name`, extension `0x0000`) extension.
///
/// Returns `Some(TlsSniSpan)` if a complete first TLS record with a valid SNI hostname is present.
pub fn find_tls_client_hello_sni_range(buf: &[u8]) -> Option<TlsSniSpan> {
    if buf.len() < 5 {
        return None;
    }

    // TLS record header: ContentType (0x16 = Handshake), LegacyVersion (0x03 0x00..=0x04), Length (u16)
    if buf[0] != 0x16 || buf[1] != 0x03 || buf[2] > 0x04 {
        return None;
    }

    let record_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    if record_len < 42 {
        return None;
    }
    let record_end = 5usize.checked_add(record_len)?;
    if buf.len() < record_end {
        return None;
    }

    let record_version = [buf[1], buf[2]];
    let mut pos = 5usize;

    // Handshake header: HandshakeType (0x01 = ClientHello), Length (u24)
    if buf[pos] != 0x01 {
        return None;
    }
    let hs_len = ((buf[pos + 1] as usize) << 16)
        | ((buf[pos + 2] as usize) << 8)
        | (buf[pos + 3] as usize);
    pos += 4;

    if hs_len < 38 || pos + hs_len > record_end {
        return None;
    }
    let hs_end = pos + hs_len;

    // client_version (2) + random (32)
    pos += 34;
    if pos >= hs_end {
        return None;
    }

    // session_id
    let session_id_len = buf[pos] as usize;
    pos += 1;
    pos = pos.checked_add(session_id_len)?;
    if pos + 2 > hs_end {
        return None;
    }

    // cipher_suites
    let cipher_len = u16::from_be_bytes([buf[pos], buf[pos + 1]]) as usize;
    pos += 2;
    pos = pos.checked_add(cipher_len)?;
    if pos + 1 > hs_end {
        return None;
    }

    // compression_methods
    let comp_len = buf[pos] as usize;
    pos += 1;
    pos = pos.checked_add(comp_len)?;
    if pos + 2 > hs_end {
        return None;
    }

    // extensions
    let ext_total_len = u16::from_be_bytes([buf[pos], buf[pos + 1]]) as usize;
    pos += 2;
    let ext_end = pos.checked_add(ext_total_len)?;
    if ext_end > hs_end {
        return None;
    }

    while pos + 4 <= ext_end {
        let ext_type = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let ext_len = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]) as usize;
        pos += 4;
        let next_ext = pos.checked_add(ext_len)?;
        if next_ext > ext_end {
            return None;
        }

        if ext_type == 0x0000 {
            // ServerNameList: length (2), entries: NameType (1) + NameLen (2) + Name
            if ext_len < 5 {
                return None;
            }
            let list_len = u16::from_be_bytes([buf[pos], buf[pos + 1]]) as usize;
            let mut sni_pos = pos + 2;
            let list_end = sni_pos.checked_add(list_len)?;
            if list_end > next_ext {
                return None;
            }

            while sni_pos + 3 <= list_end {
                let name_type = buf[sni_pos];
                let name_len = u16::from_be_bytes([buf[sni_pos + 1], buf[sni_pos + 2]]) as usize;
                sni_pos += 3;
                let name_end = sni_pos.checked_add(name_len)?;
                if name_end > list_end {
                    return None;
                }
                if name_type == 0x00 && name_len > 0 {
                    return Some(TlsSniSpan {
                        record_version,
                        record_end,
                        sni_start: sni_pos,
                        sni_end: name_end,
                    });
                }
                sni_pos = name_end;
            }
            return None;
        }

        pos = next_ext;
    }

    None
}

/// Splits a TLS `ClientHello` record into two RFC-compliant TLS Handshake records
/// right across the SNI hostname midpoint, preserving any trailing bytes intact.
///
/// Returns `None` if `buf` does not contain a complete TLS `ClientHello` with SNI.
pub fn split_tls_client_hello_at_sni(buf: &[u8]) -> Option<Vec<u8>> {
    let span = find_tls_client_hello_sni_range(buf)?;
    let payload = &buf[5..span.record_end];
    if payload.len() < 2 {
        return None;
    }

    let sni_rel_start = span.sni_start.checked_sub(5)?;
    let sni_rel_end = span.sni_end.checked_sub(5)?;
    let sni_len = sni_rel_end.checked_sub(sni_rel_start)?;

    let split_offset = if sni_len >= 2 {
        sni_rel_start + (sni_len / 2)
    } else {
        sni_rel_start.clamp(1, payload.len() - 1)
    };

    if split_offset == 0 || split_offset >= payload.len() {
        return None;
    }

    let part1 = &payload[..split_offset];
    let part2 = &payload[split_offset..];
    let trailing = &buf[span.record_end..];

    let mut out = Vec::with_capacity(buf.len() + 5);
    write_tls_record(&mut out, span.record_version, part1)?;
    write_tls_record(&mut out, span.record_version, part2)?;
    out.extend_from_slice(trailing);
    Some(out)
}

fn write_tls_record(out: &mut Vec<u8>, version: [u8; 2], fragment: &[u8]) -> Option<()> {
    let len = u16::try_from(fragment.len()).ok()?;
    out.push(0x16);
    out.extend_from_slice(&version);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(fragment);
    Some(())
}

/// Reassembles consecutive TLS Handshake (`0x16`) records from `wire` into the
/// underlying handshake byte stream. Useful for verifying lossless record splitting.
pub fn reassemble_tls_handshake_records(wire: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < wire.len() {
        if pos + 5 > wire.len() {
            return Err("truncated TLS record header");
        }
        if wire[pos] != 0x16 || wire[pos + 1] != 0x03 || wire[pos + 2] > 0x04 {
            return Err("unexpected TLS record type or version");
        }
        let len = u16::from_be_bytes([wire[pos + 3], wire[pos + 4]]) as usize;
        pos += 5;
        if pos + len > wire.len() {
            return Err("truncated TLS record payload");
        }
        out.extend_from_slice(&wire[pos..pos + len]);
        pos += len;
    }
    Ok(out)
}

/// Writes the initial client flight to `upstream`:
/// - If `split_sni` is true and `buf` starts with a TLS `ClientHello` containing SNI,
///   splits the record at the SNI midpoint into two valid TLS records.
/// - Writes the outgoing bytes in `chunk_size` (clamped `1..=32`) fragments so `TCP_NODELAY`
///   pushes small TCP segments.
pub async fn write_initial_flight<W: AsyncWrite + Unpin>(
    upstream: &mut W,
    buf: &[u8],
    split_sni: bool,
    chunk_size: u16,
) -> std::io::Result<()> {
    if !split_sni {
        return upstream.write_all(buf).await;
    }

    let step = (chunk_size.clamp(1, 32)) as usize;
    if let Some(split_payload) = split_tls_client_hello_at_sni(buf) {
        for chunk in split_payload.chunks(step) {
            upstream.write_all(chunk).await?;
        }
        Ok(())
    } else {
        upstream.write_all(buf).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a minimal RFC-compliant TLS 1.2/1.3 ClientHello containing an SNI extension.
    pub fn build_sample_client_hello(hostname: &str) -> Vec<u8> {
        let host_bytes = hostname.as_bytes();
        let sni_entry_len = 1 + 2 + host_bytes.len();
        let sni_ext_payload_len = 2 + sni_entry_len;

        let mut ext = Vec::new();
        // SNI extension (0x0000)
        ext.extend_from_slice(&0x0000u16.to_be_bytes());
        ext.extend_from_slice(&(sni_ext_payload_len as u16).to_be_bytes());
        ext.extend_from_slice(&(sni_entry_len as u16).to_be_bytes());
        ext.push(0x00); // host_name
        ext.extend_from_slice(&(host_bytes.len() as u16).to_be_bytes());
        ext.extend_from_slice(host_bytes);

        // Dummy supported_versions extension (0x002b)
        ext.extend_from_slice(&0x002bu16.to_be_bytes());
        ext.extend_from_slice(&3u16.to_be_bytes());
        ext.push(2);
        ext.extend_from_slice(&[0x03, 0x04]);

        let mut body = Vec::new();
        body.extend_from_slice(&[0x03, 0x03]); // client_version TLS 1.2
        body.extend_from_slice(&[0xAA; 32]); // random
        body.push(0); // session_id_len
        body.extend_from_slice(&2u16.to_be_bytes()); // cipher_suites_len
        body.extend_from_slice(&[0x13, 0x01]); // TLS_AES_128_GCM_SHA256
        body.push(1); // compression_methods_len
        body.push(0); // null compression
        body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
        body.extend_from_slice(&ext);

        let hs_len = body.len();
        let mut hs = Vec::with_capacity(4 + hs_len);
        hs.push(0x01); // ClientHello
        hs.push(((hs_len >> 16) & 0xff) as u8);
        hs.push(((hs_len >> 8) & 0xff) as u8);
        hs.push((hs_len & 0xff) as u8);
        hs.extend_from_slice(&body);

        let mut record = Vec::with_capacity(5 + hs.len());
        record.push(0x16);
        record.extend_from_slice(&[0x03, 0x01]);
        record.extend_from_slice(&(hs.len() as u16).to_be_bytes());
        record.extend_from_slice(&hs);
        record
    }

    #[test]
    fn detects_sni_offset_and_splits_into_valid_reassemblable_records() {
        let hello = build_sample_client_hello("blocked.example.com");
        let span = find_tls_client_hello_sni_range(&hello).expect("should detect SNI");
        assert_eq!(&hello[span.sni_start..span.sni_end], b"blocked.example.com");
        assert_eq!(span.record_end, hello.len());

        let split = split_tls_client_hello_at_sni(&hello).expect("should split ClientHello");
        // Must have 2 TLS records => +5 bytes header overhead
        assert_eq!(split.len(), hello.len() + 5);

        // First record must stop partway through the SNI string (so full SNI never appears contiguously)
        let first_len = u16::from_be_bytes([split[3], split[4]]) as usize;
        let first_rec = &split[5..5 + first_len];
        assert!(!first_rec
            .windows(b"blocked.example.com".len())
            .any(|w| w == b"blocked.example.com"));

        // Reassembling the two TLS records yields the exact original ClientHello handshake message
        let reassembled =
            reassemble_tls_handshake_records(&split).expect("valid multi-record framing");
        assert_eq!(reassembled, &hello[5..]);
    }

    #[test]
    fn ignores_non_tls_or_truncated_buffers() {
        assert!(find_tls_client_hello_sni_range(b"GET / HTTP/1.1\r\n").is_none());
        assert!(split_tls_client_hello_at_sni(b"GET / HTTP/1.1\r\n").is_none());

        let hello = build_sample_client_hello("example.org");
        assert!(find_tls_client_hello_sni_range(&hello[..hello.len() - 1]).is_none());
    }
}
