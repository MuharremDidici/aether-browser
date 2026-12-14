use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

/// Maximum concurrent active proxy connections allowed.
pub const MAX_CONCURRENT_CONNECTIONS: usize = 512;

/// Maximum allowed HTTP request header size (16 KiB).
pub const MAX_HEADER_BYTES: usize = 16 * 1024;

/// Maximum DNS hostname length per RFC 1035 / RFC 1123.
pub const MAX_HOSTNAME_LEN: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityError {
    InvalidTarget(String),
    BlockedTarget(String),
    InvalidDohUrl(String),
    InvalidStoragePath(String),
}

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTarget(msg) => write!(f, "invalid proxy target: {msg}"),
            Self::BlockedTarget(msg) => write!(f, "blocked target: {msg}"),
            Self::InvalidDohUrl(msg) => write!(f, "invalid DoH URL: {msg}"),
            Self::InvalidStoragePath(msg) => write!(f, "invalid storage path: {msg}"),
        }
    }
}

impl std::error::Error for SecurityError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpProxyTarget {
    pub host: String,
    pub port: u16,
    pub origin_form: String,
}

/// Returns true if the slice contains CR, LF, NUL, or any ASCII/Unicode control character or whitespace.
fn has_disallowed_target_chars(s: &str) -> bool {
    s.chars()
        .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control() || c.is_whitespace())
}

/// Returns true if a DNS label is purely decimal/octal digits or `0x`-prefixed hexadecimal.
fn is_numeric_or_hex_label(label: &str) -> bool {
    if label.is_empty() {
        return false;
    }
    if label.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    if let Some(rest) = label
        .strip_prefix("0x")
        .or_else(|| label.strip_prefix("0X"))
    {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_hexdigit());
    }
    false
}

/// Returns true if `host` (already normalized without brackets/trailing dot) is an ambiguous
/// non-standard numeric/octal/hex IPv4 representation such as `127.1`, `0177.0.0.1`,
/// `0x7f.0.0.1`, or `2130706433`.
fn is_ambiguous_numeric_host(host: &str) -> bool {
    let trimmed = host.trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    let mut has_label = false;
    let mut all_numeric_or_hex = true;
    let mut last_label = "";
    for label in trimmed.split('.') {
        has_label = true;
        last_label = label;
        if !is_numeric_or_hex_label(label) {
            all_numeric_or_hex = false;
        }
    }
    has_label && (all_numeric_or_hex || is_numeric_or_hex_label(last_label))
}

/// Validates a hostname (non-IP) according to strict DNS rules, rejecting
/// non-standard IPv4 forms (`127.1`, `0177.0.0.1`, `0x7f.0.0.1`, `2130706433`,
/// any host whose labels are all numeric/octal/hex, or whose final label is numeric/hex).
pub fn is_valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > MAX_HOSTNAME_LEN {
        return false;
    }
    if has_disallowed_target_chars(host) {
        return false;
    }
    let trimmed = host.strip_suffix('.').unwrap_or(host);
    if trimmed.is_empty() {
        return false;
    }
    let mut last_label = "";
    let mut all_numeric_or_hex = true;
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return false;
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
        if !is_numeric_or_hex_label(label) {
            all_numeric_or_hex = false;
        }
        last_label = label;
    }
    !(all_numeric_or_hex || is_numeric_or_hex_label(last_label))
}

/// Strictly parses and validates an HTTP `CONNECT host:port` authority target.
///
/// Rejects CR/LF injection, control chars, whitespace, userinfo (`@`), paths (`/`),
/// port `0`, empty hosts, and hostnames exceeding 255 bytes.
pub fn parse_connect_target(target: &str) -> Result<(String, u16), SecurityError> {
    if target.is_empty() || has_disallowed_target_chars(target) {
        return Err(SecurityError::InvalidTarget(
            "empty target or disallowed characters".into(),
        ));
    }

    if target.contains(['/', '\\', '@', '?', '#']) {
        return Err(SecurityError::InvalidTarget(
            "unexpected delimiter in CONNECT authority".into(),
        ));
    }

    let (host, port_str) = if let Some(rest) = target.strip_prefix('[') {
        let end_bracket = rest.find(']').ok_or_else(|| {
            SecurityError::InvalidTarget("unterminated IPv6 bracket in target".into())
        })?;
        let ip_part = &rest[..end_bracket];
        let after = &rest[end_bracket + 1..];
        let port_str = after.strip_prefix(':').ok_or_else(|| {
            SecurityError::InvalidTarget("missing port after IPv6 address".into())
        })?;
        if ip_part.parse::<Ipv6Addr>().is_err() {
            return Err(SecurityError::InvalidTarget("invalid IPv6 literal".into()));
        }
        (ip_part, port_str)
    } else {
        let colon_pos = target
            .rfind(':')
            .ok_or_else(|| SecurityError::InvalidTarget("missing port in CONNECT target".into()))?;
        let host_part = &target[..colon_pos];
        let port_str = &target[colon_pos + 1..];
        if host_part.contains(':') {
            return Err(SecurityError::InvalidTarget(
                "unbracketed IPv6 or extra colon in host".into(),
            ));
        }
        if host_part.parse::<Ipv4Addr>().is_err() && !is_valid_hostname(host_part) {
            return Err(SecurityError::InvalidTarget("invalid hostname".into()));
        }
        (host_part, port_str)
    };

    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(SecurityError::InvalidTarget("invalid port format".into()));
    }
    let port: u16 = port_str
        .parse()
        .map_err(|_| SecurityError::InvalidTarget("port out of range".into()))?;
    if port == 0 {
        return Err(SecurityError::InvalidTarget("port 0 is not allowed".into()));
    }

    Ok((host.to_string(), port))
}

/// Parses and validates an absolute-form plain HTTP proxy URI (`http://host[:port]/path`).
pub fn parse_http_proxy_target(raw_uri: &str) -> Result<HttpProxyTarget, SecurityError> {
    if raw_uri.is_empty() || has_disallowed_target_chars(raw_uri) {
        return Err(SecurityError::InvalidTarget(
            "empty URI or disallowed characters".into(),
        ));
    }

    let parsed = url::Url::parse(raw_uri)
        .map_err(|_| SecurityError::InvalidTarget("malformed HTTP proxy URI".into()))?;

    if parsed.scheme() != "http" {
        return Err(SecurityError::InvalidTarget(
            "only http:// URIs are allowed for plain HTTP proxy forwarding".into(),
        ));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(SecurityError::InvalidTarget(
            "userinfo is not permitted in proxy URI".into(),
        ));
    }

    let raw_host = parsed
        .host_str()
        .ok_or_else(|| SecurityError::InvalidTarget("missing host in URI".into()))?;
    let host = raw_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw_host);

    if host.parse::<IpAddr>().is_err() && !is_valid_hostname(host) {
        return Err(SecurityError::InvalidTarget("invalid URI host".into()));
    }

    let port = parsed.port_or_known_default().unwrap_or(80);
    if port == 0 {
        return Err(SecurityError::InvalidTarget("port 0 is not allowed".into()));
    }

    let mut origin_form = if parsed.path().is_empty() {
        "/".to_string()
    } else {
        parsed.path().to_string()
    };
    if let Some(q) = parsed.query() {
        origin_form.push('?');
        origin_form.push_str(q);
    }

    if has_disallowed_target_chars(&origin_form) {
        return Err(SecurityError::InvalidTarget(
            "disallowed characters in origin-form path".into(),
        ));
    }

    Ok(HttpProxyTarget {
        host: host.to_string(),
        port,
        origin_form,
    })
}

/// Returns true if an IP address is loopback, private, link-local, unspecified,
/// multicast, CGNAT, documentation, reserved, or IPv4-mapped to any of the above.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

fn is_blocked_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_documentation()
        // 0.0.0.0/8 ("this" network)
        || o[0] == 0
        // 100.64.0.0/10 (Carrier-Grade NAT RFC 6598)
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
        // 192.0.0.0/24 (IETF protocol assignments)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        // 198.18.0.0/15 (Benchmarking)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        // 240.0.0.0/4 (Reserved for future use)
        || o[0] >= 240
}

fn is_blocked_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_blocked_ipv4(mapped);
    }
    let segs = v6.segments();
    // IPv4-compatible IPv6 (::a.b.c.d)
    if segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0
    {
        // Covers :: (unspecified), ::1 (loopback), and ::a.b.c.d
        if let Some(v4) = v6.to_ipv4() {
            return is_blocked_ipv4(v4) || v6.is_loopback() || v6.is_unspecified();
        }
        return true;
    }
    // IPv4-translated (::ffff:0:a.b.c.d, RFC 2765)
    if segs[0] == 0
        && segs[1] == 0
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0xffff
        && segs[5] == 0
    {
        let v4 = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        );
        return is_blocked_ipv4(v4);
    }
    // NAT64 well-known prefix (64:ff9b::/96, RFC 6052) wrapping private/loopback IPv4
    if segs[0] == 0x0064
        && segs[1] == 0xff9b
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0
    {
        let v4 = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        );
        if is_blocked_ipv4(v4) {
            return true;
        }
    }
    // 6to4 (2002::/16) wrapping private/loopback IPv4
    if segs[0] == 0x2002 {
        let v4 = Ipv4Addr::new(
            (segs[1] >> 8) as u8,
            (segs[1] & 0xff) as u8,
            (segs[2] >> 8) as u8,
            (segs[2] & 0xff) as u8,
        );
        if is_blocked_ipv4(v4) {
            return true;
        }
    }

    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        // Unique Local Addresses fc00::/7
        || (segs[0] & 0xfe00) == 0xfc00
        // Link-local unicast fe80::/10
        || (segs[0] & 0xffc0) == 0xfe80
        // Deprecated site-local fec0::/10
        || (segs[0] & 0xffc0) == 0xfec0
        // Documentation 2001:db8::/32
        || (segs[0] == 0x2001 && segs[1] == 0x0db8)
        // Teredo tunneling 2001:0000::/32 (RFC 4380)
        || (segs[0] == 0x2001 && segs[1] == 0x0000)
        // Discard-only 100::/64 (RFC 6666)
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
}

/// Extracts an embedded IPv4 address from IPv4-mapped, IPv4-compatible, IPv4-translated,
/// NAT64 (`64:ff9b::/96`), 6to4 (`2002::/16`), or Teredo (`2001:0000::/32`) IPv6 addresses.
fn extract_embedded_ipv4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return Some(mapped);
    }
    let segs = v6.segments();
    // IPv4-compatible (::a.b.c.d)
    if segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0
    {
        return v6.to_ipv4();
    }
    // IPv4-translated (::ffff:0:a.b.c.d, RFC 2765) or NAT64 well-known prefix (64:ff9b::/96)
    if (segs[0] == 0
        && segs[1] == 0
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0xffff
        && segs[5] == 0)
        || (segs[0] == 0x0064
            && segs[1] == 0xff9b
            && segs[2] == 0
            && segs[3] == 0
            && segs[4] == 0
            && segs[5] == 0)
    {
        return Some(Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        ));
    }
    // 6to4 (2002::/16)
    if segs[0] == 0x2002 {
        return Some(Ipv4Addr::new(
            (segs[1] >> 8) as u8,
            (segs[1] & 0xff) as u8,
            (segs[2] >> 8) as u8,
            (segs[2] & 0xff) as u8,
        ));
    }
    // Teredo (2001:0000::/32, RFC 4380): client IPv4 is bitwise-inverted in segs[6..8]
    if segs[0] == 0x2001 && segs[1] == 0x0000 {
        let hi = !segs[6];
        let lo = !segs[7];
        return Some(Ipv4Addr::new(
            (hi >> 8) as u8,
            (hi & 0xff) as u8,
            (lo >> 8) as u8,
            (lo & 0xff) as u8,
        ));
    }
    None
}

fn is_cloud_metadata_ipv4(v4: Ipv4Addr) -> bool {
    matches!(
        v4.octets(),
        [169, 254, 169, 254] | [169, 254, 170, 2] | [100, 100, 100, 200]
    )
}

/// Returns true if `ip` is a known cloud instance metadata endpoint IP
/// (AWS/GCP/Azure `169.254.169.254`, ECS `169.254.170.2`, Alibaba `100.100.100.200`,
/// AWS EC2 IPv6 `fd00:ec2::254`, or an IPv6 address embedding any of those IPv4s).
pub fn is_cloud_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_cloud_metadata_ipv4(v4),
        IpAddr::V6(v6) => {
            if v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254) {
                return true;
            }
            extract_embedded_ipv4(v6).is_some_and(is_cloud_metadata_ipv4)
        }
    }
}

/// Returns true if `host` names or numerically addresses a cloud metadata endpoint.
pub fn is_cloud_metadata_target(host: &str) -> bool {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if trimmed.is_empty() {
        return false;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return is_cloud_metadata_ip(ip);
    }
    matches!(
        trimmed.as_str(),
        "metadata.google.internal" | "metadata.goog" | "instance-data" | "metadata.azure.com"
    ) || trimmed.ends_with(".metadata.google.internal")
        || trimmed.ends_with(".metadata.goog")
        || trimmed.ends_with(".instance-data")
        || trimmed.ends_with(".metadata.azure.com")
}

/// Returns true if `ip` is a loopback (`127.0.0.0/8`, `::1`) or unspecified (`0.0.0.0`, `::`)
/// address, including IPv4-mapped/embedded IPv6 forms.
pub fn is_loopback_or_unspecified(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_unspecified(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || extract_embedded_ipv4(v6)
                    .is_some_and(|v4| v4.is_loopback() || v4.is_unspecified())
        }
    }
}

/// Validates a resolved `SocketAddr` right before opening an outbound TCP socket,
/// blocking cloud metadata IPs and self-referential local proxy loops across all bound ports.
pub fn check_resolved_socket_addr_ports(
    addr: SocketAddr,
    local_proxy_ports: &[u16],
) -> Result<(), SecurityError> {
    if is_cloud_metadata_ip(addr.ip()) {
        return Err(SecurityError::BlockedTarget(format!(
            "cloud metadata IP {} is blocked",
            addr.ip()
        )));
    }
    if local_proxy_ports
        .iter()
        .any(|&p| p != 0 && p == addr.port())
        && is_loopback_or_unspecified(addr.ip())
    {
        return Err(SecurityError::BlockedTarget(format!(
            "self-referential proxy loop to {} blocked",
            addr
        )));
    }
    Ok(())
}

/// Validates a resolved `SocketAddr` right before opening an outbound TCP socket,
/// blocking cloud metadata IPs and self-referential local proxy loops.
pub fn check_resolved_socket_addr(
    addr: SocketAddr,
    local_proxy_port: u16,
) -> Result<(), SecurityError> {
    check_resolved_socket_addr_ports(addr, &[local_proxy_port])
}

/// Returns true if the host is a loopback, private, link-local, or local/internal domain name.
/// Allows `.onion` hidden services while blocking single-label and local-network suffixes.
pub fn is_lan_or_local_host(host: &str) -> bool {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if trimmed.is_empty() {
        return true;
    }

    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return is_blocked_ip(ip);
    }

    if is_cloud_metadata_target(&trimmed) {
        return true;
    }

    if matches!(
        trimmed.as_str(),
        "localhost" | "ip6-localhost" | "ip6-loopback" | "localdomain"
    ) {
        return true;
    }

    const BLOCKED_SUFFIXES: &[&str] = &[
        ".localhost",
        ".local",
        ".internal",
        ".lan",
        ".home",
        ".home.arpa",
        ".corp",
        ".intranet",
        ".localdomain",
    ];
    if BLOCKED_SUFFIXES.iter().any(|s| trimmed.ends_with(s)) {
        return true;
    }

    // Single-label hostnames (no dot) cannot be public FQDNs and risk local search-domain resolution.
    if !trimmed.contains('.') {
        return true;
    }

    false
}

/// Returns true if `(host, port)` targets any of Aether's bound local loopback proxy ports,
/// or uses an ambiguous numeric/octal/hex host at any bound proxy port.
pub fn is_self_loop_target_ports(host: &str, port: u16, local_proxy_ports: &[u16]) -> bool {
    if port == 0 || !local_proxy_ports.iter().any(|&p| p != 0 && p == port) {
        return false;
    }
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if h.is_empty()
        || h == "localhost"
        || h.ends_with(".localhost")
        || h == "ip6-localhost"
        || h == "ip6-loopback"
    {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_loopback_or_unspecified(ip);
    }
    is_ambiguous_numeric_host(&h) || !is_valid_hostname(&h)
}

/// Returns true if `(host, port)` targets Aether's own local loopback proxy port,
/// or uses an ambiguous numeric/octal/hex host at `local_proxy_port`.
pub fn is_self_loop_target(host: &str, port: u16, local_proxy_port: u16) -> bool {
    is_self_loop_target_ports(host, port, &[local_proxy_port])
}

/// Validates a target `(host, port)` before sending over Tor.
pub fn validate_tor_target(
    host: &str,
    port: u16,
    block_lan_in_tor: bool,
) -> Result<(), SecurityError> {
    if port == 0 {
        return Err(SecurityError::InvalidTarget("port 0 is not allowed".into()));
    }
    if host.is_empty() || has_disallowed_target_chars(host) {
        return Err(SecurityError::InvalidTarget("invalid host".into()));
    }
    if host.parse::<IpAddr>().is_err() && !is_valid_hostname(host) {
        return Err(SecurityError::InvalidTarget("invalid hostname".into()));
    }
    if is_cloud_metadata_target(host) {
        return Err(SecurityError::BlockedTarget(
            "cloud metadata targets are blocked in Tor mode".into(),
        ));
    }
    if block_lan_in_tor && is_lan_or_local_host(host) {
        return Err(SecurityError::BlockedTarget(
            "LAN/loopback/local targets are blocked in Tor mode".into(),
        ));
    }
    Ok(())
}

/// Validates a custom DoH endpoint URL strictly as `https://` with no whitespace,
/// quotes, control characters, embedded credentials, or private/LAN/loopback/metadata IPs & hosts.
pub fn validate_custom_doh_url(raw: &str) -> Result<url::Url, SecurityError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SecurityError::InvalidDohUrl("empty DoH URL".into()));
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
    {
        return Err(SecurityError::InvalidDohUrl(
            "DoH URL contains whitespace, quotes, or control characters".into(),
        ));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| SecurityError::InvalidDohUrl("malformed DoH URL".into()))?;
    if parsed.scheme() != "https" {
        return Err(SecurityError::InvalidDohUrl(
            "custom DoH URL must use https://".into(),
        ));
    }
    let raw_host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| SecurityError::InvalidDohUrl("custom DoH URL missing host".into()))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(SecurityError::InvalidDohUrl(
            "custom DoH URL must not contain credentials".into(),
        ));
    }

    let host = raw_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if host.parse::<IpAddr>().is_err() && !is_valid_hostname(&host) {
        return Err(SecurityError::InvalidDohUrl(
            "custom DoH URL has invalid hostname".into(),
        ));
    }
    if is_lan_or_local_host(&host)
        || host.ends_with(".onion")
        || matches!(
            host.as_str(),
            "metadata.google.internal" | "metadata.goog" | "instance-data"
        )
    {
        return Err(SecurityError::InvalidDohUrl(
            "custom DoH URL cannot target private, LAN, loopback, onion, or metadata hosts".into(),
        ));
    }
    if parsed.port() == Some(0) {
        return Err(SecurityError::InvalidDohUrl(
            "custom DoH URL port cannot be 0".into(),
        ));
    }
    if parsed.fragment().is_some() {
        return Err(SecurityError::InvalidDohUrl(
            "custom DoH URL must not contain a URL fragment".into(),
        ));
    }

    Ok(parsed)
}

/// Creates and canonicalizes `<data_dir>/tor-state` and `<data_dir>/tor-cache`,
/// ensuring strict containment inside `data_dir` without symlink escapes.
pub fn prepare_tor_dirs(data_dir: &Path) -> Result<(PathBuf, PathBuf), SecurityError> {
    if data_dir.as_os_str().is_empty() {
        return Err(SecurityError::InvalidStoragePath(
            "data_dir cannot be empty".into(),
        ));
    }
    std::fs::create_dir_all(data_dir).map_err(|e| {
        SecurityError::InvalidStoragePath(format!("failed to create data_dir: {e}"))
    })?;
    let canonical_base = std::fs::canonicalize(data_dir).map_err(|e| {
        SecurityError::InvalidStoragePath(format!("failed to canonicalize data_dir: {e}"))
    })?;

    let state_dir = canonical_base.join("tor-state");
    let cache_dir = canonical_base.join("tor-cache");

    let canonical_state = ensure_contained_subdir(&canonical_base, &state_dir)?;
    let canonical_cache = ensure_contained_subdir(&canonical_base, &cache_dir)?;

    Ok((canonical_state, canonical_cache))
}

fn ensure_contained_subdir(base: &Path, sub: &Path) -> Result<PathBuf, SecurityError> {
    if let Ok(meta) = std::fs::symlink_metadata(sub) {
        if meta.file_type().is_symlink() {
            return Err(SecurityError::InvalidStoragePath(
                "Tor storage subdirectory cannot be a symlink".into(),
            ));
        }
    }
    std::fs::create_dir_all(sub).map_err(|e| {
        SecurityError::InvalidStoragePath(format!("failed to create Tor directory: {e}"))
    })?;
    let canonical_sub = std::fs::canonicalize(sub).map_err(|e| {
        SecurityError::InvalidStoragePath(format!("failed to canonicalize Tor directory: {e}"))
    })?;
    if !canonical_sub.starts_with(base) {
        return Err(SecurityError::InvalidStoragePath(
            "Tor directory escaped data_dir containment".into(),
        ));
    }
    Ok(canonical_sub)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_target_parses_valid_variants() {
        assert_eq!(
            parse_connect_target("example.com:443").unwrap(),
            ("example.com".to_string(), 443)
        );
        assert_eq!(
            parse_connect_target("1.1.1.1:8443").unwrap(),
            ("1.1.1.1".to_string(), 8443)
        );
        assert_eq!(
            parse_connect_target("[::1]:443").unwrap(),
            ("::1".to_string(), 443)
        );
        assert_eq!(
            parse_connect_target("[2606:4700:4700::1111]:443").unwrap(),
            ("2606:4700:4700::1111".to_string(), 443)
        );
    }

    #[test]
    fn connect_target_rejects_injection_and_malformed() {
        // CR/LF & control character injection
        assert!(parse_connect_target("example.com:443\r\nX-Injected: 1").is_err());
        assert!(parse_connect_target("example.com:443\n").is_err());
        assert!(parse_connect_target("example.com\0:443").is_err());
        assert!(parse_connect_target("example.com:443\x1b").is_err());
        assert!(parse_connect_target("example.com :443").is_err());

        // Port errors
        assert!(parse_connect_target("example.com").is_err());
        assert!(parse_connect_target("example.com:0").is_err());
        assert!(parse_connect_target("example.com:65536").is_err());
        assert!(parse_connect_target("example.com:abc").is_err());

        // Authority smuggling / path / userinfo
        assert!(parse_connect_target("user@example.com:443").is_err());
        assert!(parse_connect_target("example.com/path:443").is_err());
        assert!(parse_connect_target("example.com?q=1:443").is_err());
        assert!(parse_connect_target("example.com#frag:443").is_err());

        // Hostname > 255 bytes
        let long_host = format!("{}.com:443", "a".repeat(252));
        assert!(parse_connect_target(&long_host).is_err());
    }

    #[test]
    fn ssrf_ip_and_hostname_classification() {
        // Blocked IPv4
        assert!(is_blocked_ip("127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("127.255.255.254".parse().unwrap()));
        assert!(is_blocked_ip("10.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("172.16.0.1".parse().unwrap()));
        assert!(is_blocked_ip("172.31.255.254".parse().unwrap()));
        assert!(is_blocked_ip("192.168.1.1".parse().unwrap()));
        assert!(is_blocked_ip("169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip("0.0.0.0".parse().unwrap()));
        assert!(is_blocked_ip("100.64.0.1".parse().unwrap()));
        assert!(is_blocked_ip("224.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("255.255.255.255".parse().unwrap()));

        // Allowed public IPv4
        assert!(!is_blocked_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip("9.9.9.9".parse().unwrap()));
        assert!(!is_blocked_ip("172.32.0.1".parse().unwrap()));
        assert!(!is_blocked_ip("100.128.0.1".parse().unwrap()));

        // Blocked IPv6 & IPv4-mapped / NAT64 / 6to4 / IPv4-translated
        assert!(is_blocked_ip("::1".parse().unwrap()));
        assert!(is_blocked_ip("::".parse().unwrap()));
        assert!(is_blocked_ip("fe80::1".parse().unwrap()));
        assert!(is_blocked_ip("fc00::1".parse().unwrap()));
        assert!(is_blocked_ip("fd12:3456:789a::1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:192.168.1.1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip("64:ff9b::127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("64:ff9b::169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:0:10.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("2002:7f00:0001::1".parse().unwrap()));
        assert!(is_blocked_ip(
            "2001:0000:4136:e378:8000:63bf:3fff:fdd2".parse().unwrap()
        ));

        // Allowed public IPv6 & NAT64 to public IPv4
        assert!(!is_blocked_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(!is_blocked_ip("64:ff9b::1.1.1.1".parse().unwrap()));

        // Hostname classification
        assert!(is_lan_or_local_host("localhost"));
        assert!(is_lan_or_local_host("sub.localhost"));
        assert!(is_lan_or_local_host("printer.local"));
        assert!(is_lan_or_local_host("metadata.internal"));
        assert!(is_lan_or_local_host("router.lan"));
        assert!(is_lan_or_local_host("intranet"));
        assert!(!is_lan_or_local_host("example.com"));
        assert!(!is_lan_or_local_host(
            "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion"
        ));
    }

    #[test]
    fn custom_doh_url_validation() {
        assert!(validate_custom_doh_url("https://dns.example.com/dns-query").is_ok());
        assert!(validate_custom_doh_url("https://9.9.9.9/dns-query").is_ok());
        assert!(validate_custom_doh_url("http://dns.example.com/dns-query").is_err());
        assert!(validate_custom_doh_url("https://dns.example.com/dns query").is_err());
        assert!(validate_custom_doh_url("https://dns.example.com/dns\r\nquery").is_err());
        assert!(validate_custom_doh_url("https://user:pass@dns.example.com/dns-query").is_err());
        assert!(validate_custom_doh_url("https://dns.example.com/\"bad\"").is_err());
        assert!(validate_custom_doh_url("").is_err());

        // Reject private / LAN / loopback / metadata IPs and hosts
        assert!(validate_custom_doh_url("https://127.0.0.1/dns-query").is_err());
        assert!(validate_custom_doh_url("https://[::1]/dns-query").is_err());
        assert!(validate_custom_doh_url("https://10.0.0.1/dns-query").is_err());
        assert!(validate_custom_doh_url("https://172.16.5.4/dns-query").is_err());
        assert!(validate_custom_doh_url("https://192.168.1.1/dns-query").is_err());
        assert!(validate_custom_doh_url("https://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_custom_doh_url("https://[::ffff:127.0.0.1]/dns-query").is_err());
        assert!(validate_custom_doh_url("https://localhost/dns-query").is_err());
        assert!(validate_custom_doh_url("https://router.local/dns-query").is_err());
        assert!(validate_custom_doh_url("https://metadata.google.internal/dns-query").is_err());
        assert!(validate_custom_doh_url("https://metadata.goog/dns-query").is_err());
        assert!(validate_custom_doh_url("https://intranet/dns-query").is_err());
        assert!(validate_custom_doh_url("https://example.onion/dns-query").is_err());
        assert!(validate_custom_doh_url("https://dns.example.com/dns-query#frag").is_err());
    }

    #[test]
    fn tor_dir_containment_creates_subdirectories() {
        let tmp =
            std::env::temp_dir().join(format!("aether-tunnel-sec-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (state, cache) = prepare_tor_dirs(&tmp).unwrap();
        assert!(state.ends_with("tor-state"));
        assert!(cache.ends_with("tor-cache"));
        assert!(state.exists());
        assert!(cache.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_non_standard_ipv4_and_ambiguous_numeric_hosts() {
        for bad in [
            "127.1",
            "0177.0.0.1",
            "0x7f.0.0.1",
            "0X7F.0.0.1",
            "2130706433",
            "0x7f000001",
            "127.0.0.0x1",
            "example.123",
            "example.0x1",
        ] {
            assert!(
                !is_valid_hostname(bad),
                "is_valid_hostname should reject non-standard numeric/hex host {bad}"
            );
            assert!(
                parse_connect_target(&format!("{bad}:443")).is_err(),
                "parse_connect_target should reject {bad}:443"
            );
            assert!(
                is_self_loop_target(bad, 47189, 47189),
                "is_self_loop_target should reject ambiguous numeric host {bad}"
            );
            assert!(!is_self_loop_target(bad, 443, 47189));
        }

        // Valid DNS names including alphanumeric/ccTLD labels remain allowed
        assert!(is_valid_hostname("example.de"));
        assert!(is_valid_hostname("123.example.com"));
        assert!(parse_connect_target("example.de:443").is_ok());
        assert!(parse_connect_target("127.0.0.1:443").is_ok());
        assert!(is_self_loop_target("127.0.0.1", 47189, 47189));
        assert!(is_self_loop_target("[::1]", 47189, 47189));
        assert!(is_self_loop_target("0.0.0.0", 47189, 47189));
        assert!(is_self_loop_target("::ffff:127.0.0.1", 47189, 47189));
        assert!(!is_self_loop_target("example.com", 47189, 47189));
    }

    #[test]
    fn cloud_metadata_targets_and_ips_are_blocked() {
        for ip_str in [
            "169.254.169.254",
            "169.254.170.2",
            "100.100.100.200",
            "fd00:ec2::254",
            "::ffff:169.254.169.254",
            "64:ff9b::169.254.169.254",
        ] {
            let ip: IpAddr = ip_str.parse().unwrap();
            assert!(is_cloud_metadata_ip(ip), "expected metadata IP: {ip_str}");
            assert!(is_cloud_metadata_target(ip_str));
            assert!(check_resolved_socket_addr(SocketAddr::new(ip, 80), 47189).is_err());
        }

        for host in [
            "metadata.google.internal",
            "Metadata.Google.Internal.",
            "metadata.goog",
            "instance-data",
            "metadata.azure.com",
            "sub.metadata.azure.com",
        ] {
            assert!(
                is_cloud_metadata_target(host),
                "expected metadata host blocked: {host}"
            );
            assert!(is_lan_or_local_host(host));
        }

        assert!(!is_cloud_metadata_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_cloud_metadata_target("example.com"));
        assert!(check_resolved_socket_addr("127.0.0.1:47189".parse().unwrap(), 47189).is_err());
        assert!(check_resolved_socket_addr("127.0.0.1:8080".parse().unwrap(), 47189).is_ok());
        assert!(check_resolved_socket_addr("1.1.1.1:443".parse().unwrap(), 47189).is_ok());

        // Teredo (2001:0000::/32) embedding inverted 169.254.169.254 (0x5601:5601)
        let teredo_meta: IpAddr = "2001:0000:4136:e378:8000:63bf:5601:5601".parse().unwrap();
        assert!(is_blocked_ip(teredo_meta));
        assert!(is_cloud_metadata_ip(teredo_meta));
        assert!(check_resolved_socket_addr(SocketAddr::new(teredo_meta, 80), 47189).is_err());

        // Teredo embedding inverted 127.0.0.1 (0x80ff:fffe)
        let teredo_loopback: IpAddr = "2001:0000:4136:e378:8000:63bf:80ff:fffe".parse().unwrap();
        assert!(is_loopback_or_unspecified(teredo_loopback));
        assert!(
            check_resolved_socket_addr(SocketAddr::new(teredo_loopback, 47189), 47189).is_err()
        );

        // Multi-port self-loop checks
        assert!(is_self_loop_target_ports(
            "127.0.0.1",
            50001,
            &[50001, 47189]
        ));
        assert!(is_self_loop_target_ports(
            "localhost",
            47189,
            &[50001, 47189]
        ));
        assert!(!is_self_loop_target_ports(
            "127.0.0.1",
            8080,
            &[50001, 47189]
        ));
        assert!(check_resolved_socket_addr_ports(
            "127.0.0.1:50001".parse().unwrap(),
            &[50001, 47189]
        )
        .is_err());

        // Cloud metadata remains blocked in Tor even when block_lan_in_tor == false
        assert!(validate_tor_target("169.254.169.254", 80, false).is_err());
        assert!(validate_tor_target("metadata.google.internal", 80, false).is_err());
        assert!(validate_tor_target("192.168.1.10", 80, false).is_ok());
    }
}
