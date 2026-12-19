use std::time::Duration;

use rustls::pki_types::ServerName;

use crate::doh::{build_strict_tls_connector, decode_chunked_body, IncrementalChunkedTracker};
use crate::tor::TorEngine;

pub(crate) async fn connect_tls_probe<S>(
    stream: S,
    host: &str,
) -> Option<tokio_rustls::client::TlsStream<S>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let connector = build_strict_tls_connector();
    let server_name = ServerName::try_from(host.to_string()).ok()?;
    tokio::time::timeout(
        Duration::from_secs(8),
        connector.connect(server_name, stream),
    )
    .await
    .ok()?
    .ok()
}

async fn read_https_200_body<S>(
    stream: &mut S,
    host: &str,
    path: &str,
    accept: &str,
    max_bytes: usize,
) -> Option<String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: AetherBrowser\r\nAccept: {accept}\r\nConnection: close\r\n\r\n"
    );
    tokio::time::timeout(Duration::from_secs(8), async {
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await
    })
    .await
    .ok()?
    .ok()?;

    let mut buf = Vec::with_capacity(max_bytes.min(4096));
    let mut chunk = [0u8; 1024];
    let _ = tokio::time::timeout(Duration::from_secs(8), async {
        let mut header_end_opt: Option<usize> = None;
        let mut content_len_opt: Option<usize> = None;
        let mut is_chunked = false;
        let mut chunked_tracker = IncrementalChunkedTracker::new(max_bytes);
        while buf.len() < max_bytes {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            let take = n.min(max_bytes - buf.len());
            buf.extend_from_slice(&chunk[..take]);
            if header_end_opt.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end_opt = Some(pos);
                    if let Ok(head) = std::str::from_utf8(&buf[..pos]) {
                        for line in head.split("\r\n").skip(1) {
                            if let Some((name, val)) = line.split_once(':') {
                                let name_lc = name.trim().to_ascii_lowercase();
                                if name_lc == "content-length" {
                                    if let Ok(len) = val.trim().parse::<usize>() {
                                        content_len_opt = Some(len);
                                    }
                                } else if name_lc == "transfer-encoding"
                                    && val.to_ascii_lowercase().contains("chunked")
                                {
                                    is_chunked = true;
                                }
                            }
                        }
                    }
                }
            }
            if let Some(header_end) = header_end_opt {
                let body_start = header_end + 4;
                if let Some(len) = content_len_opt {
                    if buf.len().saturating_sub(body_start) >= len {
                        break;
                    }
                } else if is_chunked {
                    match chunked_tracker.advance(&buf[body_start..]) {
                        Ok(true) | Err(_) => break,
                        Ok(false) => {}
                    }
                }
            }
        }
        Ok::<(), std::io::Error>(())
    })
    .await;

    parse_http_200_body(&buf)
}

pub(crate) fn parse_http_200_body(raw: &[u8]) -> Option<String> {
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..header_end]).ok()?;
    let status_line = head.split("\r\n").next()?;
    let mut parts = status_line.split_whitespace();
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/1.") {
        return None;
    }
    let code: u16 = parts.next()?.parse().ok()?;
    if code != 200 {
        return None;
    }

    let is_chunked = head.split("\r\n").skip(1).any(|line| {
        line.split_once(':').is_some_and(|(name, val)| {
            name.trim().eq_ignore_ascii_case("transfer-encoding")
                && val.to_ascii_lowercase().contains("chunked")
        })
    });
    let body_raw = &raw[header_end + 4..];
    if is_chunked {
        let decoded = decode_chunked_body(body_raw).ok()?;
        String::from_utf8(decoded).ok()
    } else {
        std::str::from_utf8(body_raw).ok().map(str::to_string)
    }
}

pub(crate) async fn probe_tor_exit_info(
    tor: &TorEngine,
    block_lan: bool,
) -> Option<(String, Option<String>, Option<String>)> {
    let stream = tor.connect("ipwho.is", 443, block_lan).await.ok()?;
    let tls = connect_tls_probe(stream, "ipwho.is").await?;
    probe_geo_stream(tls, "ipwho.is", "/").await
}

pub(crate) async fn probe_geo_stream<S>(
    mut stream: S,
    host: &str,
    path: &str,
) -> Option<(String, Option<String>, Option<String>)>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let body = read_https_200_body(&mut stream, host, path, "application/json", 4096).await?;
    parse_geo_probe_json(&body)
}

pub(crate) fn parse_geo_probe_json(body: &str) -> Option<(String, Option<String>, Option<String>)> {
    use std::net::IpAddr;

    let json_start = body.find('{')?;
    let json_end = body.rfind('}')?;
    if json_end < json_start {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(&body[json_start..=json_end]).ok()?;
    if val.get("success").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    let query = val.get("ip").or_else(|| val.get("query"))?.as_str()?.trim();
    let ip = query.parse::<IpAddr>().ok()?.to_string();
    let cc = val
        .get("country_code")
        .or_else(|| val.get("countryCode"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty());
    let country = val
        .get("country")
        .or_else(|| val.get("country_name"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some((ip, cc, country))
}

pub(crate) async fn probe_tor_exit_ip(tor: &TorEngine, block_lan: bool) -> Option<String> {
    let stream = tor.connect("api.ipify.org", 443, block_lan).await.ok()?;
    let tls = connect_tls_probe(stream, "api.ipify.org").await?;
    probe_ipify_stream(tls, "api.ipify.org").await
}

pub(crate) async fn probe_ipify_stream<S>(mut stream: S, host: &str) -> Option<String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use std::net::IpAddr;

    let body = read_https_200_body(&mut stream, host, "/", "text/plain", 1024).await?;
    let candidate = body.trim();
    candidate.parse::<IpAddr>().ok().map(|ip| ip.to_string())
}
