//! Minimal HTTP/1.1 request parser, response writer, and bearer-token extractor.

use std::collections::HashMap;
use std::time::Duration;

use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::SyncServerConfig;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_HEADER_COUNT: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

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

fn max_body_limit_for_route(config: &SyncServerConfig, method: &Method, path: &str) -> usize {
    if path.starts_with("/v2/pair/") || path == "/v2/pair/create" {
        config.max_pair_msg_bytes
    } else if path.ends_with("/checkpoint") && *method == Method::PUT {
        config.max_checkpoint_bytes
    } else if path.ends_with("/deltas") && *method == Method::POST {
        config.max_delta_bytes
    } else if path.ends_with("/send-tab") && *method == Method::POST {
        config.max_send_tab_bytes
    } else {
        64 * 1024
    }
}

pub(super) async fn read_http_request<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    config: &SyncServerConfig,
) -> Result<Option<ParsedRequest>, HttpResponse> {
    let mut request_line = String::new();
    let read_res = tokio::time::timeout(IO_TIMEOUT, reader.read_line(&mut request_line))
        .await
        .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "request timeout"))?;
    match read_res {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(_) => return Ok(None),
    }

    if request_line.len() > MAX_HEADER_BYTES {
        return Err(json_error(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            "request line too large",
        ));
    }
    let trimmed_line = request_line.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed_line.split_whitespace();
    let method_str = parts
        .next()
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing HTTP method"))?;
    let target = parts
        .next()
        .ok_or_else(|| json_error(StatusCode::BAD_REQUEST, "missing request target"))?;
    let version = parts.next().unwrap_or("HTTP/1.1");

    let method = Method::from_bytes(method_str.as_bytes())
        .map_err(|_| json_error(StatusCode::BAD_REQUEST, "invalid HTTP method"))?;

    let mut headers = HeaderMap::new();
    let mut header_bytes = request_line.len();
    let mut header_count = 0usize;
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(IO_TIMEOUT, reader.read_line(&mut line))
            .await
            .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "header timeout"))?
            .map_err(|_| json_error(StatusCode::BAD_REQUEST, "malformed headers"))?;
        if n == 0 {
            break;
        }
        header_bytes += n;
        header_count += 1;
        if header_bytes > MAX_HEADER_BYTES || header_count > MAX_HEADER_COUNT {
            return Err(json_error(
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "headers too large",
            ));
        }
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.is_empty() {
            break;
        }
        if let Some((k, v)) = clean.split_once(':') {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.trim().as_bytes()),
                HeaderValue::from_str(v.trim()),
            ) {
                headers.append(name, val);
            }
        }
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query_params(q)),
        None => (target.to_string(), HashMap::new()),
    };

    let content_length = headers
        .get(http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0);

    let max_body = max_body_limit_for_route(config, &method, &path);
    if content_length > max_body {
        return Err(json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload exceeds route size cap",
        ));
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        tokio::time::timeout(IO_TIMEOUT, reader.read_exact(&mut body))
            .await
            .map_err(|_| json_error(StatusCode::REQUEST_TIMEOUT, "body timeout"))?
            .map_err(|_| json_error(StatusCode::BAD_REQUEST, "truncated request body"))?;
    }

    let conn_hdr = headers
        .get(http::header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase());
    let keep_alive = if version == "HTTP/1.0" {
        conn_hdr.as_deref() == Some("keep-alive")
    } else {
        conn_hdr.as_deref() != Some("close")
    };

    Ok(Some(ParsedRequest {
        method,
        path,
        query,
        headers,
        body,
        keep_alive,
    }))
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
