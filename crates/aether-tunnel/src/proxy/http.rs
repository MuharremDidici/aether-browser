pub(super) struct ParsedRequestHead<'a> {
    pub(super) method: &'a str,
    pub(super) target: &'a str,
    pub(super) version: &'a str,
    pub(super) header_lines: Vec<&'a str>,
}

pub(super) fn parse_request_head(head_bytes: &[u8]) -> Result<ParsedRequestHead<'_>, &'static str> {
    let head_str = std::str::from_utf8(head_bytes).map_err(|_| "Non-UTF8 request headers")?;
    let mut lines = head_str.split("\r\n");
    let request_line = match lines.next() {
        Some(l) if !l.is_empty() => l,
        _ => return Err("Missing request line"),
    };
    if request_line
        .chars()
        .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control())
    {
        return Err("Malformed HTTP request line");
    }
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let version = parts.next().unwrap_or("");
    if parts.next().is_some()
        || method.is_empty()
        || target.is_empty()
        || !(version == "HTTP/1.1" || version == "HTTP/1.0")
    {
        return Err("Invalid HTTP request line");
    }
    let header_lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
    Ok(ParsedRequestHead {
        method,
        target,
        version,
        header_lines,
    })
}

pub(super) fn has_strict_no_lan_header(header_lines: &[&str]) -> bool {
    header_lines.iter().any(|line| {
        line.split_once(':').is_some_and(|(name, val)| {
            name.trim().eq_ignore_ascii_case("x-aether-no-lan")
                && matches!(val.trim().to_ascii_lowercase().as_str(), "1" | "true")
        })
    })
}

pub(super) fn extract_first_party_header(header_lines: &[&str]) -> Option<String> {
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("x-aether-first-party") {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

/// Extracts a validated `ws-<id>` workspace identifier from a single `Proxy-Authorization` header.
pub(super) fn extract_workspace_from_headers(header_lines: &[&str]) -> Option<String> {
    let mut found: Option<&str> = None;
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("proxy-authorization") {
                if found.is_some() {
                    return None;
                }
                found = Some(val.trim());
            }
        }
    }
    crate::lanes::extract_workspace_from_proxy_auth_header(found?)
}

fn is_rfc7230_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

pub(crate) fn validate_forwarded_headers(
    version: &str,
    header_lines: &[&str],
) -> Result<(), &'static str> {
    let mut content_length: Option<u64> = None;
    let mut te_count = 0usize;
    let mut host_count = 0usize;

    for line in header_lines {
        if line
            .chars()
            .any(|c| c == '\r' || c == '\n' || c == '\0' || (c.is_control() && c != '\t'))
        {
            return Err("control character in header");
        }
        // Reject obsolete line folding (obs-fold)
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err("obsolete header line folding");
        }
        let (name, val) = line.split_once(':').ok_or("missing colon in header")?;
        if name.is_empty() || !name.bytes().all(is_rfc7230_tchar) {
            return Err("invalid header name");
        }
        let name_lc = name.to_ascii_lowercase();
        if name_lc == "host" {
            host_count += 1;
            if host_count > 1 {
                return Err("duplicate Host header");
            }
        } else if name_lc == "transfer-encoding" {
            if version.eq_ignore_ascii_case("HTTP/1.0") {
                return Err("Transfer-Encoding is not allowed on HTTP/1.0 requests");
            }
            te_count += 1;
            if te_count > 1 {
                return Err("duplicate Transfer-Encoding header");
            }
            let tokens: Vec<String> = val
                .split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .collect();
            if tokens.is_empty() || tokens.iter().any(|t| t.is_empty()) {
                return Err("invalid Transfer-Encoding value");
            }
            let mut seen_codings: Vec<&str> = Vec::new();
            for (idx, tok) in tokens.iter().enumerate() {
                let is_last = idx + 1 == tokens.len();
                match tok.as_str() {
                    "chunked" => {
                        if !is_last || seen_codings.contains(&"chunked") {
                            return Err("invalid chunked Transfer-Encoding placement");
                        }
                        seen_codings.push("chunked");
                    }
                    "gzip" | "x-gzip" | "deflate" | "compress" => {
                        if seen_codings.contains(&tok.as_str()) {
                            return Err("duplicate Transfer-Encoding coding");
                        }
                        seen_codings.push(tok.as_str());
                    }
                    _ => return Err("non-standard Transfer-Encoding coding"),
                }
            }
            if seen_codings.last() != Some(&"chunked") {
                return Err("Transfer-Encoding must end with chunked");
            }
        } else if name_lc == "content-length" {
            let trimmed = val.trim();
            if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid Content-Length");
            }
            let parsed_len = trimmed
                .parse::<u64>()
                .map_err(|_| "Content-Length overflow")?;
            if let Some(prev) = content_length {
                if prev != parsed_len {
                    return Err("conflicting Content-Length headers");
                }
            } else {
                content_length = Some(parsed_len);
            }
        }
    }

    if te_count > 0 && content_length.is_some() {
        return Err("ambiguous Transfer-Encoding with Content-Length");
    }
    Ok(())
}

pub(crate) fn build_forwarded_http_request(
    method: &str,
    origin_form: &str,
    version: &str,
    host: &str,
    port: u16,
    header_lines: &[&str],
) -> String {
    let mut hop_by_hop: Vec<String> = Vec::new();
    let mut is_websocket_upgrade = false;
    let mut has_upgrade_header = false;
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            if name_lc == "upgrade" && val.trim().eq_ignore_ascii_case("websocket") {
                has_upgrade_header = true;
            } else if name_lc == "connection" {
                for token in val.split(',') {
                    let t = token.trim().to_ascii_lowercase();
                    if t == "upgrade" {
                        is_websocket_upgrade = true;
                    } else if !t.is_empty()
                        && !matches!(
                            t.as_str(),
                            "host" | "content-length" | "transfer-encoding" | "content-type"
                        )
                        && !hop_by_hop.contains(&t)
                    {
                        hop_by_hop.push(t);
                    }
                }
            }
        }
    }
    let preserve_upgrade = has_upgrade_header && is_websocket_upgrade;

    let host_disp = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let canonical_host = if port == 80 {
        format!("Host: {host_disp}\r\n")
    } else {
        format!("Host: {host_disp}:{port}\r\n")
    };

    let mut outgoing_req = format!("{method} {origin_form} {version}\r\n");
    let mut emitted_host = false;
    for line in header_lines {
        if let Some((name, _)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            if (name_lc == "upgrade" && !preserve_upgrade)
                || matches!(
                    name_lc.as_str(),
                    "connection"
                        | "proxy-connection"
                        | "keep-alive"
                        | "proxy-authorization"
                        | "proxy-authenticate"
                        | "te"
                        | "trailer"
                        | "x-aether-no-lan"
                        | "x-aether-first-party"
                )
                || hop_by_hop.iter().any(|h| h == &name_lc)
            {
                continue;
            }
            if name_lc == "host" {
                if !emitted_host {
                    outgoing_req.push_str(&canonical_host);
                    emitted_host = true;
                }
                continue;
            }
        }
        outgoing_req.push_str(line);
        outgoing_req.push_str("\r\n");
    }
    if !emitted_host {
        outgoing_req.push_str(&canonical_host);
    }
    if preserve_upgrade {
        outgoing_req.push_str("Connection: Upgrade\r\n\r\n");
    } else {
        outgoing_req.push_str("Connection: close\r\n\r\n");
    }
    outgoing_req
}
