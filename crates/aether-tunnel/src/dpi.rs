//! Plaintext TLS `ClientHello` SNI splitting and HTTP request chunking for FastDPI mitigation.
//!
//! Note: This module splits outbound plaintext TLS `ClientHello` records around the SNI extension
//! and fragments plain HTTP request headers. TLS Encrypted Client Hello (ECH, RFC 9849) wire
//! encryption is not currently performed here (`doh::EchConfigCache` only parses and caches
//! HTTPS/SVCB `ech` parameters for future ECH connector support).

use std::net::IpAddr;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Maximum TLS `ClientHello` record size buffered before SNI splitting (16 KiB + 5-byte TLS record header).
pub const MAX_TLS_CLIENT_HELLO_BYTES: usize = 16 * 1024 + 5;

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
    let hs_len =
        ((buf[pos + 1] as usize) << 16) | ((buf[pos + 2] as usize) << 8) | (buf[pos + 3] as usize);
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
/// Returns `None` if `buf` does not contain a complete TLS `ClientHello` with a
/// public/domain SNI (skips empty, `localhost`, or IP-literal SNIs).
pub fn split_tls_client_hello_at_sni(buf: &[u8]) -> Option<Vec<u8>> {
    split_tls_client_hello_parts(buf).map(|parts| parts.into_wire())
}

/// Structured split output so callers can apply targeted TCP segmentation around the SNI boundary
/// without shattering the entire Post-Quantum ClientHello into hundreds of 2-byte syscalls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitClientHello {
    /// First TLS record bytes (header + handshake prefix + first half of SNI).
    pub record1: Vec<u8>,
    /// Byte offset inside `record1` where the SNI hostname begins.
    pub record1_sni_offset: usize,
    /// Second TLS record bytes (header + second half of SNI + rest of ClientHello).
    pub record2: Vec<u8>,
    /// Byte offset inside `record2` immediately after the second half of the SNI hostname.
    pub record2_sni_end: usize,
    /// Any bytes that followed the first TLS record intact.
    pub trailing: Vec<u8>,
}

impl SplitClientHello {
    pub fn into_wire(self) -> Vec<u8> {
        let mut out =
            Vec::with_capacity(self.record1.len() + self.record2.len() + self.trailing.len());
        out.extend_from_slice(&self.record1);
        out.extend_from_slice(&self.record2);
        out.extend_from_slice(&self.trailing);
        out
    }
}

pub fn split_tls_client_hello_parts(buf: &[u8]) -> Option<SplitClientHello> {
    let span = find_tls_client_hello_sni_range(buf)?;
    let sni_bytes = &buf[span.sni_start..span.sni_end];
    if let Ok(sni_str) = std::str::from_utf8(sni_bytes) {
        let lower = sni_str.trim().trim_end_matches('.').to_ascii_lowercase();
        if lower.is_empty()
            || lower == "localhost"
            || lower.ends_with(".localhost")
            || lower.parse::<IpAddr>().is_ok()
        {
            return None;
        }
    }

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
    let trailing = buf[span.record_end..].to_vec();

    let mut record1 = Vec::with_capacity(5 + part1.len());
    write_tls_record(&mut record1, span.record_version, part1)?;
    let mut record2 = Vec::with_capacity(5 + part2.len());
    write_tls_record(&mut record2, span.record_version, part2)?;

    let record1_sni_offset = 5 + sni_rel_start;
    let sni_second_half_len = sni_rel_end.saturating_sub(split_offset);
    let record2_sni_end = (5 + sni_second_half_len).min(record2.len());

    Some(SplitClientHello {
        record1,
        record1_sni_offset,
        record2,
        record2_sni_end,
        trailing,
    })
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

/// Reads a complete first TLS `ClientHello` record (`5 + record_len`, up to 16 KiB + 5)
/// from `reader`, starting from any `initial` leftover bytes already read from the socket.
/// Returns immediately without waiting as soon as any header byte proves the stream is non-TLS.
pub async fn read_tls_client_hello<R: AsyncRead + Unpin>(
    reader: &mut R,
    initial: Vec<u8>,
    timeout: Duration,
) -> std::io::Result<Vec<u8>> {
    let mut buf = initial;
    let read_fut = async {
        let mut tmp = [0u8; 4096];
        while buf.len() < 5 {
            if !looks_like_tls_handshake_prefix(&buf) {
                return Ok::<_, std::io::Error>(());
            }
            let n = reader.read(&mut tmp).await?;
            if n == 0 {
                return Ok::<_, std::io::Error>(());
            }
            buf.extend_from_slice(&tmp[..n]);
        }

        if !looks_like_tls_handshake_prefix(&buf) {
            return Ok(());
        }

        let record_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
        let target_len = 5usize.saturating_add(record_len);
        if record_len == 0 || target_len > MAX_TLS_CLIENT_HELLO_BYTES {
            return Ok(());
        }

        while buf.len() < target_len {
            let remaining = (MAX_TLS_CLIENT_HELLO_BYTES - buf.len()).min(tmp.len());
            if remaining == 0 {
                break;
            }
            let n = reader.read(&mut tmp[..remaining]).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        Ok(())
    };

    match tokio::time::timeout(timeout, read_fut).await {
        Ok(res) => {
            res?;
            Ok(buf)
        }
        Err(_) => Ok(buf),
    }
}

fn looks_like_tls_handshake_prefix(buf: &[u8]) -> bool {
    if !buf.is_empty() && buf[0] != 0x16 {
        return false;
    }
    if buf.len() >= 2 && buf[1] != 0x03 {
        return false;
    }
    if buf.len() >= 3 && buf[2] > 0x04 {
        return false;
    }
    true
}

/// Writes the initial client flight to `upstream`:
/// - If `split_sni` is true and `buf` starts with a TLS `ClientHello` containing a domain SNI,
///   splits the record at the SNI midpoint into two valid TLS records.
/// - Segments ONLY around the SNI boundary in `chunk_size` (clamped `1..=32`) flushed slices
///   so `TCP_NODELAY` pushes separate TCP segments across the SNI without fragmenting a large
///   Post-Quantum ClientHello into hundreds of tinygrams.
pub async fn write_initial_flight<W: AsyncWrite + Unpin>(
    upstream: &mut W,
    buf: &[u8],
    split_sni: bool,
    chunk_size: u16,
) -> std::io::Result<()> {
    if !split_sni {
        upstream.write_all(buf).await?;
        return upstream.flush().await;
    }

    let step = (chunk_size.clamp(1, 32)) as usize;
    if let Some(parts) = split_tls_client_hello_parts(buf) {
        let sni_off = parts.record1_sni_offset.min(parts.record1.len());
        if sni_off > 0 {
            upstream.write_all(&parts.record1[..sni_off]).await?;
            upstream.flush().await?;
        }
        for chunk in parts.record1[sni_off..].chunks(step) {
            upstream.write_all(chunk).await?;
            upstream.flush().await?;
        }

        let sni_end2 = parts.record2_sni_end.min(parts.record2.len());
        for chunk in parts.record2[..sni_end2].chunks(step) {
            upstream.write_all(chunk).await?;
            upstream.flush().await?;
        }
        if sni_end2 < parts.record2.len() {
            upstream.write_all(&parts.record2[sni_end2..]).await?;
        }
        if !parts.trailing.is_empty() {
            upstream.write_all(&parts.trailing).await?;
        }
        upstream.flush().await
    } else {
        upstream.write_all(buf).await?;
        upstream.flush().await
    }
}

/// Writes an initial plain HTTP request with optional `Host:` header segmentation when DPI bypass
/// is active, preserving 100% identical HTTP wire bytes.
pub async fn write_initial_http_request<W: AsyncWrite + Unpin>(
    upstream: &mut W,
    req_bytes: &[u8],
    split_host: bool,
    chunk_size: u16,
) -> std::io::Result<()> {
    if !split_host || req_bytes.len() < 16 {
        upstream.write_all(req_bytes).await?;
        return upstream.flush().await;
    }

    if let Some(split_pos) = find_http_host_value_midpoint(req_bytes) {
        let step = (chunk_size.clamp(1, 32)) as usize;
        upstream.write_all(&req_bytes[..split_pos]).await?;
        upstream.flush().await?;
        let end_seg = (split_pos + step).min(req_bytes.len());
        upstream.write_all(&req_bytes[split_pos..end_seg]).await?;
        upstream.flush().await?;
        if end_seg < req_bytes.len() {
            upstream.write_all(&req_bytes[end_seg..]).await?;
        }
        upstream.flush().await
    } else {
        upstream.write_all(req_bytes).await?;
        upstream.flush().await
    }
}

fn find_http_host_value_midpoint(req: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(req).ok()?;
    let lower = text.to_ascii_lowercase();
    let host_idx = lower.find("\r\nhost:")?;
    let val_start_raw = host_idx + "\r\nhost:".len();
    let rest = &text[val_start_raw..];
    let line_end = rest.find("\r\n")?;
    let val = &rest[..line_end];
    let leading_ws = val.len() - val.trim_start().len();
    let trimmed = val.trim();
    let host_only = if let Some(rest_v6) = trimmed.strip_prefix('[') {
        rest_v6.split(']').next().unwrap_or(trimmed)
    } else if let Some((h, port_part)) = trimmed.rsplit_once(':') {
        if !h.contains(':')
            && !port_part.is_empty()
            && port_part.bytes().all(|b| b.is_ascii_digit())
        {
            h
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let host_clean = host_only.trim_end_matches('.');
    if host_clean.len() < 2
        || host_clean.eq_ignore_ascii_case("localhost")
        || host_clean.ends_with(".localhost")
        || host_clean.parse::<IpAddr>().is_ok()
    {
        return None;
    }
    Some(val_start_raw + leading_ws + (host_only.len() / 2))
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
    fn ignores_non_tls_localhost_sni_or_truncated_buffers() {
        assert!(find_tls_client_hello_sni_range(b"GET / HTTP/1.1\r\n").is_none());
        assert!(split_tls_client_hello_at_sni(b"GET / HTTP/1.1\r\n").is_none());

        let hello = build_sample_client_hello("example.org");
        assert!(find_tls_client_hello_sni_range(&hello[..hello.len() - 1]).is_none());

        let local_hello = build_sample_client_hello("localhost");
        assert!(split_tls_client_hello_at_sni(&local_hello).is_none());
        let ip_hello = build_sample_client_hello("127.0.0.1");
        assert!(split_tls_client_hello_at_sni(&ip_hello).is_none());
    }

    #[tokio::test]
    async fn short_non_tls_returns_immediately_and_http_host_split_preserves_bytes() {
        use tokio::io::AsyncWriteExt;

        // 2-byte non-TLS prefix must return immediately without waiting for 5 bytes or timeout
        let (mut w, mut r) = tokio::io::duplex(32);
        w.write_all(b"OK").await.unwrap();
        let started = std::time::Instant::now();
        let got = read_tls_client_hello(&mut r, Vec::new(), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(got, b"OK");
        assert!(started.elapsed() < Duration::from_secs(1));

        // Plain HTTP Host split skips localhost:port and IP:port while splitting domain:port cleanly
        let localhost_port = b"GET / HTTP/1.1\r\nHost: localhost:8080\r\nConnection: close\r\n\r\n";
        assert!(find_http_host_value_midpoint(localhost_port).is_none());
        let ip_port = b"GET / HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: close\r\n\r\n";
        assert!(find_http_host_value_midpoint(ip_port).is_none());
        let ipv6_port = b"GET / HTTP/1.1\r\nHost: [::1]:8080\r\nConnection: close\r\n\r\n";
        assert!(find_http_host_value_midpoint(ipv6_port).is_none());
        let domain_port = b"GET / HTTP/1.1\r\nHost: blocked.example.com:8443\r\n\r\n";
        let mid = find_http_host_value_midpoint(domain_port).unwrap();
        let split_prefix = std::str::from_utf8(&domain_port[..mid]).unwrap();
        assert!(split_prefix.ends_with("Host: blocked.e"));

        // Plain HTTP Host split preserves exact wire bytes
        let req = b"GET / HTTP/1.1\r\nHost: blocked.example.com\r\nConnection: close\r\n\r\n";
        let mut sink = Vec::new();
        write_initial_http_request(&mut sink, req, true, 2)
            .await
            .unwrap();
        assert_eq!(sink.as_slice(), req);
    }

    #[tokio::test]
    async fn read_tls_client_hello_reassembles_fragmented_and_large_records() {
        use tokio::io::AsyncWriteExt;

        let hello = build_sample_client_hello("fragmented.example.org");
        // Pad a large extension so record exceeds 4 KiB (e.g. post-quantum ClientHello)
        let pad_len = 5000usize;
        let mut large = Vec::with_capacity(hello.len() + pad_len + 4);
        // Re-wrap using a dummy padding extension inside ClientHello is easiest via direct build:
        let host = "pq-large.example.com";
        let host_bytes = host.as_bytes();
        let sni_entry_len = 1 + 2 + host_bytes.len();
        let sni_ext_payload_len = 2 + sni_entry_len;
        let mut ext = Vec::new();
        ext.extend_from_slice(&0x0000u16.to_be_bytes());
        ext.extend_from_slice(&(sni_ext_payload_len as u16).to_be_bytes());
        ext.extend_from_slice(&(sni_entry_len as u16).to_be_bytes());
        ext.push(0x00);
        ext.extend_from_slice(&(host_bytes.len() as u16).to_be_bytes());
        ext.extend_from_slice(host_bytes);
        // Padding extension (0x0015) of 5000 zero bytes
        ext.extend_from_slice(&0x0015u16.to_be_bytes());
        ext.extend_from_slice(&(pad_len as u16).to_be_bytes());
        ext.resize(ext.len() + pad_len, 0u8);

        let mut body = Vec::new();
        body.extend_from_slice(&[0x03, 0x03]);
        body.extend_from_slice(&[0xBB; 32]);
        body.push(0);
        body.extend_from_slice(&2u16.to_be_bytes());
        body.extend_from_slice(&[0x13, 0x01]);
        body.push(1);
        body.push(0);
        body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
        body.extend_from_slice(&ext);

        let hs_len = body.len();
        let mut hs = Vec::with_capacity(4 + hs_len);
        hs.push(0x01);
        hs.push(((hs_len >> 16) & 0xff) as u8);
        hs.push(((hs_len >> 8) & 0xff) as u8);
        hs.push((hs_len & 0xff) as u8);
        hs.extend_from_slice(&body);
        large.push(0x16);
        large.extend_from_slice(&[0x03, 0x01]);
        large.extend_from_slice(&(hs.len() as u16).to_be_bytes());
        large.extend_from_slice(&hs);
        assert!(large.len() > 4096 && large.len() < MAX_TLS_CLIENT_HELLO_BYTES);

        let (mut client_w, mut server_r) = tokio::io::duplex(128);
        let initial = large[..3].to_vec(); // Partial TLS header left over from HTTP read
        let rest = large[3..].to_vec();
        tokio::spawn(async move {
            for chunk in rest.chunks(317) {
                client_w.write_all(chunk).await.unwrap();
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });

        let assembled = read_tls_client_hello(&mut server_r, initial, Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(assembled, large);
        let split = split_tls_client_hello_at_sni(&assembled).expect("splits >4KiB ClientHello");
        assert_eq!(
            reassemble_tls_handshake_records(&split).unwrap(),
            &large[5..]
        );

        // Non-TLS returns immediately without waiting for EOF
        let (mut non_tls_w, mut non_tls_r) = tokio::io::duplex(64);
        non_tls_w.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        let non_tls = read_tls_client_hello(&mut non_tls_r, Vec::new(), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(non_tls, b"GET / HTTP/1.1\r\n");
        let _ = hello.len();
    }
}
