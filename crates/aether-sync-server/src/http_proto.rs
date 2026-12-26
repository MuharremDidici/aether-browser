//! Minimal HTTP/1.1 request parser, response writer, and bearer-token extractor.

use std::collections::HashMap;
use std::time::Duration;

use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::SyncServerConfig;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_HEADER_COUNT: usize = 64;
const HEAD_TIMEOUT: Duration = Duration::from_secs(15);
const KEEP_ALIVE_IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const IO_TIMEOUT: Duration = Duration::from_secs(30);
const BODY_READ_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub(super) struct HttpResponse {
    pub(super) status: StatusCode,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
}

pub(super) fn json_resp(status: StatusCode, value: serde_json::Value) -> HttpResponse {
    let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
    HttpResponse {
        status,
        headers: vec![
            (
                "Content-Type".to_string(),
                "application/json; charset=utf-8".to_string(),
            ),
            ("Cache-Control".to_string(), "no-store".to_string()),
        ],
        body,
    }
}

pub(super) fn json_error(status: StatusCode, msg: &str) -> HttpResponse {
    json_resp(status, serde_json::json!({ "error": msg }))
}

pub(super) struct ParsedRequestHead {
    pub(super) method: Method,
    pub(super) path: String,
    pub(super) query: HashMap<String, String>,
    pub(super) headers: HeaderMap,
    pub(super) content_length: usize,
    pub(super) keep_alive: bool,
}

pub(super) struct ParsedRequest {
    pub(super) method: Method,
    pub(super) path: String,
    pub(super) query: HashMap<String, String>,
    pub(super) headers: HeaderMap,
    pub(super) body: Vec<u8>,
    pub(super) keep_alive: bool,
}

fn parse_query_params(raw_query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn max_body_limit_for_route(
    config: &SyncServerConfig,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> usize {
    if path.starts_with("/v2/pair/") || path == "/v2/pair/create" {
        config.max_pair_msg_bytes
    } else if path.ends_with("/checkpoint") && *method == Method::PUT {
        config.max_checkpoint_bytes
    } else if path.ends_with("/deltas") && *method == Method::POST {
        let is_json = headers
            .get(http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));
        if is_json {
            config
                .max_delta_bytes
                .saturating_mul(4)
                .div_ceil(3)
                .saturating_add(4096)
        } else {
            config.max_delta_bytes
        }
    } else if path.ends_with("/send-tab") && *method == Method::POST {
        config.max_send_tab_bytes
    } else {
        64 * 1024
    }
}

async fn read_bounded_line_until<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    max_bytes: usize,
    deadline: tokio::time::Instant,
) -> Result<Option<Vec<u8>>, HttpResponse> {
    let fut = async {
        let mut buf = Vec::new();
        loop {
            let available = reader
                .fill_buf()
                .await
                .map_err(|_| json_error(StatusCode::BAD_REQUEST, "malformed request"))?;
            if available.is_empty() {
                return if buf.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(buf))
                };
            }
            if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                let take = pos + 1;
                if buf.len().saturating_add(take) > max_bytes {
                    reader.consume(take);
                    return Err(json_error(
                        StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                        "header line too large",
                    ));
                }
                buf.extend_from_slice(&available[..take]);
                reader.consume(take);
                return Ok(Some(buf));
            }
            let take = available.len();
            if buf.len().saturating_add(take) > max_bytes {
                reader.consume(take);
                return Err(json_error(
                    StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                    "header line too large",
                ));
            }
            buf.extend_from_slice(available);
            reader.consume(take);
        }
    };

    tokio::time::timeout_at(deadline, fut)
        .await
        .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "request timeout"))?
}

#[cfg(test)]
async fn read_bounded_line<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, HttpResponse> {
    read_bounded_line_until(
        reader,
        max_bytes,
        tokio::time::Instant::now() + HEAD_TIMEOUT,
    )
    .await
}

fn parse_content_length(headers: &HeaderMap) -> Result<usize, HttpResponse> {
    if headers.contains_key(http::header::TRANSFER_ENCODING) {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "Transfer-Encoding is not supported",
        ));
    }

    let mut values = headers.get_all(http::header::CONTENT_LENGTH).iter();
    let Some(first) = values.next() else {
        return Ok(0);
    };
    if values.next().is_some() {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "duplicate Content-Length header",
        ));
    }
    let raw = first
        .to_str()
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid Content-Length header"))?
        .trim();
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "invalid Content-Length header",
        ));
    }
    raw.parse::<usize>()
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid Content-Length header"))
}

fn parse_request_line_bytes(
    raw_request_line: &[u8],
) -> Result<(Method, String, bool), HttpResponse> {
    if !raw_request_line.ends_with(b"\r\n") {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "HTTP request line must end with CRLF",
        ));
    }
    let request_line = std::str::from_utf8(raw_request_line)
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid UTF-8 in request line"))?;

    let line = &request_line[..request_line.len() - 2];
    if line.bytes().any(|b| b == b'\r' || b == b'\n' || b == b'\t') {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "invalid control character in HTTP request line",
        ));
    }
    // RFC 9112 strict single-SP delimiters: METHOD SP request-target SP HTTP-version CRLF.
    let mut parts = line.split(' ');
    let method_str = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing HTTP method"))?;
    let target = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing request target"))?;
    let version = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing HTTP version"))?;
    if parts.next().is_some() || (version != "HTTP/1.0" && version != "HTTP/1.1") {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "invalid HTTP request line",
        ));
    }

    let method = Method::from_bytes(method_str.as_bytes())
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid HTTP method"))?;
    Ok((method, target.to_string(), version == "HTTP/1.0"))
}

fn append_header_line(raw_line: &[u8], headers: &mut HeaderMap) -> Result<bool, HttpResponse> {
    if !raw_line.ends_with(b"\r\n") {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "HTTP header line must end with CRLF",
        ));
    }
    let line = std::str::from_utf8(raw_line)
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid UTF-8 in headers"))?;
    let clean = &line[..line.len() - 2];
    if clean.bytes().any(|b| b == b'\r' || b == b'\n') {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "invalid line ending in HTTP header",
        ));
    }
    if clean.is_empty() {
        return Ok(true);
    }
    let (k, v) = clean
        .split_once(':')
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "malformed header line"))?;
    let name = HeaderName::from_bytes(k.as_bytes())
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid header name"))?;
    let val = HeaderValue::from_str(v.trim())
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid header value"))?;
    headers.append(name, val);
    Ok(false)
}

fn finalize_parsed_head(
    method: Method,
    target: &str,
    is_http10: bool,
    headers: HeaderMap,
) -> Result<ParsedRequestHead, HttpResponse> {
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query_params(q)),
        None => (target.to_string(), HashMap::new()),
    };

    let content_length = parse_content_length(&headers)?;

    let mut has_close = false;
    let mut has_keep_alive = false;
    for hv in headers.get_all(http::header::CONNECTION) {
        if let Ok(s) = hv.to_str() {
            for token in s.split(',') {
                let tok = token.trim();
                if tok.eq_ignore_ascii_case("close") {
                    has_close = true;
                } else if tok.eq_ignore_ascii_case("keep-alive") {
                    has_keep_alive = true;
                }
            }
        }
    }
    let keep_alive = if is_http10 {
        has_keep_alive && !has_close
    } else {
        !has_close
    };

    Ok(ParsedRequestHead {
        method,
        path,
        query,
        headers,
        content_length,
        keep_alive,
    })
}

/// Pure in-memory HTTP/1.1 request-head parser entry point for fuzzing (`libfuzzer-sys`).
/// Exercises the exact request-line, header, `Content-Length`, query-string, bearer-token,
/// and path-segment validation logic without opening sockets or touching disk.
pub fn parse_http_head_for_fuzz(raw: &[u8]) -> Result<Option<(String, String, usize)>, u16> {
    if raw.is_empty() {
        return Ok(None);
    }
    let mut cursor = 0usize;
    let take_line = |pos: &mut usize, max_bytes: usize| -> Result<Option<&[u8]>, u16> {
        if *pos >= raw.len() {
            return Ok(None);
        }
        let slice = &raw[*pos..];
        let take = match slice.iter().position(|&b| b == b'\n') {
            Some(i) => i + 1,
            None => {
                if slice.len() > max_bytes {
                    return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE.as_u16());
                }
                slice.len()
            }
        };
        if take > max_bytes {
            return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE.as_u16());
        }
        *pos += take;
        Ok(Some(&slice[..take]))
    };

    let Some(req_line) = take_line(&mut cursor, MAX_HEADER_BYTES)? else {
        return Ok(None);
    };
    let (method, target, is_http10) =
        parse_request_line_bytes(req_line).map_err(|e| e.status.as_u16())?;
    let mut headers = HeaderMap::new();
    let mut header_bytes = req_line.len();
    let mut header_count = 0usize;
    loop {
        let remaining = MAX_HEADER_BYTES.saturating_sub(header_bytes);
        if remaining == 0 {
            return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE.as_u16());
        }
        let Some(raw_line) = take_line(&mut cursor, remaining)? else {
            return Err(StatusCode::BAD_REQUEST.as_u16());
        };
        header_bytes = header_bytes.saturating_add(raw_line.len());
        header_count += 1;
        if header_count > MAX_HEADER_COUNT {
            return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE.as_u16());
        }
        if append_header_line(raw_line, &mut headers).map_err(|e| e.status.as_u16())? {
            break;
        }
    }
    let head =
        finalize_parsed_head(method, &target, is_http10, headers).map_err(|e| e.status.as_u16())?;
    let _ = extract_bearer_token(&head.headers);
    if let Some(rest) = head.path.strip_prefix("/v2/pair/") {
        let room = rest.strip_suffix("/msg").unwrap_or(rest);
        let _ = crate::storage::validate_path_segment(room);
    } else if let Some(rest) = head.path.strip_prefix("/v2/ns/") {
        if let Some((ns, _)) = rest.split_once('/') {
            let _ = crate::storage::validate_path_segment(ns);
        }
    }
    Ok(Some((
        head.method.as_str().to_string(),
        head.path,
        head.content_length,
    )))
}

#[cfg(test)]
pub(super) async fn read_http_request_head<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> Result<Option<ParsedRequestHead>, HttpResponse> {
    read_http_request_head_with_timeout(reader, false).await
}

pub(super) async fn read_http_request_head_with_timeout<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    is_keep_alive_idle: bool,
) -> Result<Option<ParsedRequestHead>, HttpResponse> {
    // Enforce ONE total deadline across the entire request line + all headers to stop Slowloris.
    let timeout = if is_keep_alive_idle {
        KEEP_ALIVE_IDLE_TIMEOUT
    } else {
        HEAD_TIMEOUT
    };
    let deadline = tokio::time::Instant::now() + timeout;
    let Some(raw_request_line) =
        read_bounded_line_until(reader, MAX_HEADER_BYTES, deadline).await?
    else {
        return Ok(None);
    };
    let (method, target, is_http10) = parse_request_line_bytes(&raw_request_line)?;

    let mut headers = HeaderMap::new();
    let mut header_bytes = raw_request_line.len();
    let mut header_count = 0usize;
    loop {
        let remaining = MAX_HEADER_BYTES.saturating_sub(header_bytes);
        if remaining == 0 {
            return Err(json_error(
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "headers too large",
            ));
        }
        let Some(raw_line) = read_bounded_line_until(reader, remaining, deadline).await? else {
            return Err(json_error(
                StatusCode::BAD_REQUEST,
                "unexpected EOF in HTTP headers",
            ));
        };
        header_bytes = header_bytes.saturating_add(raw_line.len());
        header_count += 1;
        if header_count > MAX_HEADER_COUNT {
            return Err(json_error(
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "headers too large",
            ));
        }
        if append_header_line(&raw_line, &mut headers)? {
            break;
        }
    }

    finalize_parsed_head(method, &target, is_http10, headers).map(Some)
}

pub(super) async fn read_http_body<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    head: ParsedRequestHead,
    config: &SyncServerConfig,
) -> Result<ParsedRequest, HttpResponse> {
    let max_body = max_body_limit_for_route(config, &head.method, &head.path, &head.headers);
    if head.content_length > max_body {
        return Err(json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload exceeds route size cap",
        ));
    }

    // Allocate incrementally in bounded chunks rather than pre-allocating up to 32 MiB before bytes arrive.
    let initial_cap = head.content_length.min(BODY_READ_CHUNK_BYTES);
    let mut body = Vec::with_capacity(initial_cap);
    if head.content_length > 0 {
        let deadline = tokio::time::Instant::now() + IO_TIMEOUT;
        let mut chunk = vec![0u8; initial_cap];
        while body.len() < head.content_length {
            let remaining = head.content_length - body.len();
            let want = remaining.min(chunk.len());
            let read = tokio::time::timeout_at(deadline, reader.read(&mut chunk[..want]))
                .await
                .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "body timeout"))?
                .map_err(|_| json_error(StatusCode::BAD_REQUEST, "truncated request body"))?;
            if read == 0 {
                return Err(json_error(
                    StatusCode::BAD_REQUEST,
                    "truncated request body",
                ));
            }
            let next_len = body
                .len()
                .checked_add(read)
                .filter(|&len| len <= head.content_length && len <= max_body)
                .ok_or_else(|| {
                    json_error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "payload exceeds route size cap",
                    )
                })?;
            body.extend_from_slice(&chunk[..read]);
            debug_assert_eq!(body.len(), next_len);
        }
    }

    Ok(ParsedRequest {
        method: head.method,
        path: head.path,
        query: head.query,
        headers: head.headers,
        body,
        keep_alive: head.keep_alive,
    })
}

#[cfg(test)]
async fn read_http_request<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    config: &SyncServerConfig,
) -> Result<Option<ParsedRequest>, HttpResponse> {
    let Some(head) = read_http_request_head(reader).await? else {
        return Ok(None);
    };
    read_http_body(reader, head, config).await.map(Some)
}

pub(super) async fn write_http_response<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    resp: HttpResponse,
    keep_alive: bool,
) -> std::io::Result<()> {
    let reason = resp.status.canonical_reason().unwrap_or("OK");
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: {}\r\nX-Content-Type-Options: nosniff\r\n",
        resp.status.as_u16(),
        reason,
        resp.body.len(),
        if keep_alive { "keep-alive" } else { "close" }
    );
    for (k, v) in resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    if !resp.body.is_empty() {
        writer.write_all(&resp.body).await?;
    }
    writer.flush().await
}

pub(super) fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = raw.trim();
    if trimmed.len() < 8 || !trimmed[..7].eq_ignore_ascii_case("bearer ") {
        return None;
    }
    let tok = trimmed[7..].trim();
    if tok.is_empty() || tok.len() > 512 {
        None
    } else {
        Some(tok.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::PathBuf;

    fn test_cfg() -> SyncServerConfig {
        SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), PathBuf::from("."))
    }

    #[tokio::test]
    async fn read_bounded_line_rejects_unterminated_oversized_line() {
        let data = vec![b'x'; 256];
        let mut reader = BufReader::new(Cursor::new(data));
        let err = read_bounded_line(&mut reader, 64).await.unwrap_err();
        assert_eq!(err.status, StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
    }

    #[tokio::test]
    async fn parse_content_length_rejects_duplicate_invalid_and_transfer_encoding() {
        let mut h = HeaderMap::new();
        h.append(http::header::CONTENT_LENGTH, HeaderValue::from_static("5"));
        h.append(http::header::CONTENT_LENGTH, HeaderValue::from_static("5"));
        assert_eq!(
            parse_content_length(&h).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        let mut h_te = HeaderMap::new();
        h_te.insert(
            http::header::TRANSFER_ENCODING,
            HeaderValue::from_static("chunked"),
        );
        assert_eq!(
            parse_content_length(&h_te).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        let mut h_bad = HeaderMap::new();
        h_bad.insert(
            http::header::CONTENT_LENGTH,
            HeaderValue::from_static("+12"),
        );
        assert_eq!(
            parse_content_length(&h_bad).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        let mut reader = BufReader::new(Cursor::new(
            b"GET /health HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n".to_vec(),
        ));
        let parsed = read_http_request(&mut reader, &test_cfg())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(parsed.path, "/health");
    }

    #[tokio::test]
    async fn read_http_request_rejects_missing_version_and_incomplete_request_line() {
        // Missing HTTP version (previously silently defaulted to HTTP/1.1)
        let mut reader = BufReader::new(Cursor::new(
            b"GET /health\r\nHost: localhost\r\n\r\n".to_vec(),
        ));
        let err = read_http_request_head(&mut reader).await.err().unwrap();
        assert_eq!(err.status, StatusCode::BAD_REQUEST);

        // EOF mid-request-line without newline
        let mut reader_eof = BufReader::new(Cursor::new(b"GET /health HTTP/1.1".to_vec()));
        let err_eof = read_http_request_head(&mut reader_eof).await.err().unwrap();
        assert_eq!(err_eof.status, StatusCode::BAD_REQUEST);

        // Clean EOF at request boundary returns Ok(None)
        let mut reader_empty = BufReader::new(Cursor::new(Vec::<u8>::new()));
        assert!(read_http_request_head(&mut reader_empty)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn read_http_request_rejects_mid_header_eof() {
        // EOF right after request line (missing header terminator)
        let mut r1 = BufReader::new(Cursor::new(b"GET /health HTTP/1.1\r\n".to_vec()));
        assert_eq!(
            read_http_request_head(&mut r1).await.err().unwrap().status,
            StatusCode::BAD_REQUEST
        );

        // EOF after valid header line without final blank CRLF
        let mut r2 = BufReader::new(Cursor::new(
            b"GET /health HTTP/1.1\r\nHost: localhost\r\n".to_vec(),
        ));
        assert_eq!(
            read_http_request_head(&mut r2).await.err().unwrap().status,
            StatusCode::BAD_REQUEST
        );

        // EOF mid-header-line without newline
        let mut r3 = BufReader::new(Cursor::new(
            b"GET /health HTTP/1.1\r\nHost: localhost".to_vec(),
        ));
        assert_eq!(
            read_http_request_head(&mut r3).await.err().unwrap().status,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn read_http_request_head_does_not_buffer_body_bytes() {
        // Declare a 32 MiB body while providing zero body bytes in the stream.
        let raw = b"PUT /v2/ns/test_ns/checkpoint HTTP/1.1\r\nHost: localhost\r\nContent-Length: 33554432\r\n\r\n";
        let mut reader = BufReader::new(Cursor::new(raw.to_vec()));
        let head = read_http_request_head(&mut reader).await.unwrap().unwrap();
        assert_eq!(head.method, Method::PUT);
        assert_eq!(head.path, "/v2/ns/test_ns/checkpoint");
        assert_eq!(head.content_length, 33_554_432);
    }

    #[test]
    fn parse_http_head_for_fuzz_exercises_valid_and_invalid_inputs() {
        assert_eq!(parse_http_head_for_fuzz(b""), Ok(None));
        let ok = parse_http_head_for_fuzz(
            b"POST /v2/ns/ns_valid_1/deltas?limit=5 HTTP/1.1\r\nAuthorization: Bearer tok\r\nContent-Length: 12\r\n\r\n",
        )
        .unwrap()
        .unwrap();
        assert_eq!(ok.0, "POST");
        assert_eq!(ok.1, "/v2/ns/ns_valid_1/deltas");
        assert_eq!(ok.2, 12);
        assert_eq!(
            parse_http_head_for_fuzz(b"BAD\r\n\r\n"),
            Err(StatusCode::BAD_REQUEST.as_u16())
        );
    }

    #[tokio::test]
    async fn read_http_body_reads_incrementally_and_rejects_truncation_without_prealloc() {
        let mut cfg = test_cfg();
        cfg.max_checkpoint_bytes = 256 * 1024;
        // Multi-chunk body larger than BODY_READ_CHUNK_BYTES (64 KiB) reads cleanly.
        let payload = vec![0x5Au8; BODY_READ_CHUNK_BYTES * 2 + 123];
        let mut raw = format!(
            "PUT /v2/ns/test_ns/checkpoint HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n",
            payload.len()
        )
        .into_bytes();
        raw.extend_from_slice(&payload);
        let mut reader = BufReader::new(Cursor::new(raw));
        let parsed = read_http_request(&mut reader, &cfg).await.unwrap().unwrap();
        assert_eq!(parsed.body, payload);

        // Declared 32 MiB body with only 5 bytes returns 400 Bad Request cleanly.
        let truncated = b"PUT /v2/ns/test_ns/checkpoint HTTP/1.1\r\nHost: localhost\r\nContent-Length: 262144\r\n\r\nhello";
        let mut trunc_reader = BufReader::new(Cursor::new(truncated.to_vec()));
        let err = read_http_request(&mut trunc_reader, &cfg)
            .await
            .err()
            .unwrap();
        assert_eq!(err.status, StatusCode::BAD_REQUEST);

        // Oversized Content-Length rejected with 413 before reading.
        let oversized = b"PUT /v2/ns/test_ns/checkpoint HTTP/1.1\r\nHost: localhost\r\nContent-Length: 262145\r\n\r\n";
        let mut over_reader = BufReader::new(Cursor::new(oversized.to_vec()));
        let err_over = read_http_request(&mut over_reader, &cfg)
            .await
            .err()
            .unwrap();
        assert_eq!(err_over.status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn finalize_head_inspects_all_connection_headers_and_tokens() {
        let raw = b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\nConnection: upgrade, close\r\n\r\n";
        let mut reader = BufReader::new(Cursor::new(raw.to_vec()));
        let head = read_http_request_head(&mut reader).await.unwrap().unwrap();
        assert!(
            !head.keep_alive,
            "second Connection header containing close must disable keep-alive"
        );
    }
}
