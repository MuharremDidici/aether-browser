use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Multi-tenant & multi-level public suffixes sorted strictly longest-suffix-first
/// (e.g. `s3.amazonaws.com` before `amazonaws.com`) so subdomains belong to separate entities.
pub const PUBLIC_SUFFIXES: &[&str] = &[
    // 36 chars
    "s3.dualstack.us-east-1.amazonaws.com",
    // 34 chars
    "s3-website.us-east-1.amazonaws.com",
    // 31 chars
    "s3.ap-southeast-1.amazonaws.com",
    // 27 chars
    "s3.ap-south-1.amazonaws.com",
    // 26 chars
    "s3-us-west-2.amazonaws.com",
    "s3.eu-west-1.amazonaws.com",
    "s3.us-east-1.amazonaws.com",
    "s3.us-east-2.amazonaws.com",
    "s3.us-west-1.amazonaws.com",
    "s3.us-west-2.amazonaws.com",
    // 25 chars
    "execute-api.amazonaws.com",
    // 24 chars
    "s3-website.amazonaws.com",
    // 22 chars
    "digitaloceanspaces.com",
    // 21 chars
    "blob.core.windows.net",
    "compute.amazonaws.com",
    "githubusercontent.com",
    // 19 chars
    "azurestaticapps.net",
    // 18 chars
    "cloudapp.azure.com",
    "cloudfunctions.net",
    "ondigitalocean.app",
    "pythonanywhere.com",
    "trafficmanager.net",
    // 17 chars
    "azurewebsites.net",
    "elb.amazonaws.com",
    "trycloudflare.com",
    // 16 chars
    "s3.amazonaws.com",
    // 15 chars
    "backblazeb2.com",
    "blogspot.com.au",
    "blogspot.com.br",
    "firebaseapp.com",
    "squarespace.com",
    // 14 chars
    "blogspot.co.nz",
    "blogspot.co.uk",
    "cloudfront.net",
    "ngrok-free.app",
    "up.railway.app",
    // 13 chars
    "akamaized.net",
    "amazonaws.com",
    "azureedge.net",
    "herokudns.com",
    "herokuapp.com",
    "myshopify.com",
    "wordpress.com",
    // 12 chars
    "bitbucket.io",
    "blogspot.com",
    "onrender.com",
    "substack.com",
    // 11 chars
    "appspot.com",
    "blogspot.ca",
    "blogspot.de",
    "blogspot.fr",
    "blogspot.in",
    "blogspot.jp",
    "duckdns.org",
    "edgeapp.net",
    "netlify.app",
    "netlify.com",
    "notion.site",
    "railway.app",
    "supabase.co",
    "supabase.in",
    "windows.net",
    "wixsite.com",
    "workers.dev",
    // 10 chars
    "fastly.net",
    "medium.com",
    "replit.app",
    "tumblr.com",
    "vercel.app",
    "webflow.io",
    "weebly.com",
    // 9 chars
    "b-cdn.net",
    "dynv6.net",
    "github.io",
    "gitlab.io",
    "glitch.me",
    "koyeb.app",
    "no-ip.org",
    "pages.dev",
    "police.uk",
    "school.nz",
    // 8 chars
    "carrd.co",
    "ddns.net",
    "deno.dev",
    "hf.space",
    "maori.nz",
    "ngrok.io",
    "surge.sh",
    // 7 chars
    "asso.fr",
    "firm.in",
    "fly.dev",
    "from.hr",
    "geek.nz",
    "govt.nz",
    "info.hu",
    "info.tr",
    "jpn.com",
    "kiev.ua",
    "name.tr",
    "repl.co",
    "run.app",
    "web.app",
    // 6 chars
    "asn.au",
    "bbs.tr",
    "bel.tr",
    "biz.tr",
    "com.ar",
    "com.au",
    "com.bd",
    "com.br",
    "com.cn",
    "com.co",
    "com.cy",
    "com.eg",
    "com.es",
    "com.hk",
    "com.hr",
    "com.mx",
    "com.my",
    "com.ng",
    "com.pe",
    "com.ph",
    "com.pk",
    "com.pl",
    "com.pt",
    "com.ru",
    "com.sa",
    "com.sg",
    "com.tr",
    "com.tw",
    "com.ua",
    "com.ve",
    "com.vn",
    "de.com",
    "edu.au",
    "edu.eg",
    "edu.es",
    "edu.hk",
    "edu.in",
    "edu.my",
    "edu.pk",
    "edu.sg",
    "edu.tr",
    "edu.tw",
    "eu.com",
    "eu.org",
    "gen.in",
    "gen.nz",
    "gen.tr",
    "gob.cl",
    "gob.es",
    "gob.mx",
    "gob.pe",
    "gov.ae",
    "gov.ar",
    "gov.au",
    "gov.br",
    "gov.cn",
    "gov.eg",
    "gov.hk",
    "gov.ie",
    "gov.il",
    "gov.in",
    "gov.my",
    "gov.ng",
    "gov.ph",
    "gov.pk",
    "gov.sa",
    "gov.sc",
    "gov.sg",
    "gov.tr",
    "gov.tw",
    "gov.ua",
    "gov.uk",
    "gov.za",
    "ind.in",
    "k12.tr",
    "ltd.uk",
    "net.ae",
    "net.ar",
    "net.au",
    "net.bd",
    "net.br",
    "net.cn",
    "net.co",
    "net.in",
    "net.ma",
    "net.my",
    "net.nz",
    "net.ph",
    "net.pk",
    "net.pl",
    "net.ru",
    "net.sa",
    "net.tr",
    "net.ua",
    "net.uk",
    "net.za",
    "nhs.uk",
    "nom.es",
    "nom.fr",
    "now.sh",
    "org.ae",
    "org.ar",
    "org.au",
    "org.bd",
    "org.br",
    "org.cn",
    "org.co",
    "org.es",
    "org.hk",
    "org.il",
    "org.in",
    "org.ma",
    "org.mx",
    "org.my",
    "org.ng",
    "org.nz",
    "org.pe",
    "org.ph",
    "org.pk",
    "org.pl",
    "org.pt",
    "org.rs",
    "org.ru",
    "org.sa",
    "org.sg",
    "org.tr",
    "org.tw",
    "org.ua",
    "org.uk",
    "org.vn",
    "org.za",
    "plc.uk",
    "pol.tr",
    "r2.dev",
    "res.in",
    "sa.com",
    "sch.id",
    "sch.uk",
    "tel.tr",
    "tsk.tr",
    "uk.com",
    "uk.net",
    "us.com",
    "web.id",
    "web.tr",
    "za.com",
    // 5 chars
    "ac.id",
    "ac.il",
    "ac.in",
    "ac.jp",
    "ac.th",
    "ac.uk",
    "ac.za",
    "ad.jp",
    "av.tr",
    "co.ae",
    "co.at",
    "co.cc",
    "co.hu",
    "co.id",
    "co.il",
    "co.in",
    "co.jp",
    "co.ke",
    "co.kr",
    "co.ma",
    "co.nz",
    "co.rs",
    "co.th",
    "co.uk",
    "co.za",
    "dr.tr",
    "ed.jp",
    "go.id",
    "go.jp",
    "go.ke",
    "go.kr",
    "go.th",
    "gr.jp",
    "id.au",
    "in.th",
    "lg.jp",
    "me.uk",
    "my.id",
    "ne.jp",
    "ne.kr",
    "or.at",
    "or.id",
    "or.jp",
    "or.ke",
    "or.kr",
    "or.th",
    "pe.kr",
    "pp.ru",
    "re.kr",
    "tm.fr",
    "tv.tr",
];

/// Returns `true` if `host` equals `suffix` or is a subdomain of `suffix` at a label boundary.
/// Trailing root dots (`.`) are stripped before comparison.
pub fn host_matches_suffix(host: &str, suffix: &str) -> bool {
    let host = host.trim_end_matches('.');
    let suffix = suffix.trim_end_matches('.');
    if host.is_empty() || suffix.is_empty() {
        return false;
    }
    if host == suffix {
        return true;
    }
    host.len() > suffix.len()
        && host.ends_with(suffix)
        && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
}

fn is_aws_region_label(label: &str) -> bool {
    // e.g. us-east-1, eu-west-2, ap-southeast-1, cn-north-1, us-gov-west-1
    let mut parts = label.split('-');
    let Some(area) = parts.next() else {
        return false;
    };
    let Some(dir_or_sub) = parts.next() else {
        return false;
    };
    if area.len() != 2 || !area.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let Some(last) = label.rsplit('-').next() else {
        return false;
    };
    !dir_or_sub.is_empty() && !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())
}

fn dynamic_aws_public_suffix(host: &str) -> Option<&str> {
    let base = if host_matches_suffix(host, "amazonaws.com") {
        "amazonaws.com"
    } else if host_matches_suffix(host, "amazonaws.com.cn") {
        "amazonaws.com.cn"
    } else {
        return None;
    };

    if host == base {
        return Some(base);
    }
    let prefix = host.strip_suffix(base)?.strip_suffix('.')?;
    let labels: Vec<&str> = prefix.split('.').collect();
    let n = labels.len();

    // <region>.elb.amazonaws.com -> 2 labels before base: [region, "elb"]
    if n >= 2 && labels[n - 1] == "elb" && is_aws_region_label(labels[n - 2]) {
        let idx = host.len() - base.len() - 1 - labels[n - 1].len() - 1 - labels[n - 2].len();
        return Some(&host[idx..]);
    }
    // s3.dualstack.<region>.amazonaws.com -> 3 labels before base: ["s3", "dualstack", region]
    if n >= 3
        && labels[n - 3] == "s3"
        && labels[n - 2] == "dualstack"
        && is_aws_region_label(labels[n - 1])
    {
        let suffix_len = labels[n - 3].len()
            + 1
            + labels[n - 2].len()
            + 1
            + labels[n - 1].len()
            + 1
            + base.len();
        return Some(&host[host.len() - suffix_len..]);
    }
    // s3.<region>.amazonaws.com / s3-website.<region>.amazonaws.com / execute-api.<region>.amazonaws.com
    if n >= 2
        && matches!(labels[n - 2], "s3" | "s3-website" | "execute-api")
        && is_aws_region_label(labels[n - 1])
    {
        let suffix_len = labels[n - 2].len() + 1 + labels[n - 1].len() + 1 + base.len();
        return Some(&host[host.len() - suffix_len..]);
    }
    // s3-<region>.amazonaws.com / s3-website-<region>.amazonaws.com
    if n >= 1 {
        let last = labels[n - 1];
        if let Some(region) = last
            .strip_prefix("s3-website-")
            .or_else(|| last.strip_prefix("s3-"))
        {
            if is_aws_region_label(region) {
                let suffix_len = last.len() + 1 + base.len();
                return Some(&host[host.len() - suffix_len..]);
            }
        }
    }
    None
}

/// Returns the matching multi-level or multi-tenant public suffix for a lowercase hostname.
/// Trailing root dots (`.`) are stripped before matching.
pub fn public_suffix_for_host(host: &str) -> Option<&str> {
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.parse::<IpAddr>().is_ok() || !host.contains('.') {
        return None;
    }
    let static_match = PUBLIC_SUFFIXES
        .iter()
        .copied()
        .find(|&ps| host_matches_suffix(host, ps));
    let dyn_match = dynamic_aws_public_suffix(host);
    match (static_match, dyn_match) {
        (Some(s), Some(d)) => Some(if d.len() > s.len() { d } else { s }),
        (Some(s), None) => Some(s),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    }
}

/// Returns the registrable domain (eTLD+1) for a lowercase hostname, or `None` if `host` itself
/// is a known public suffix. Trailing root dots (`.`) are stripped before parsing.
pub fn registrable_domain(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.parse::<IpAddr>().is_ok() || !host.contains('.') {
        return Some(host.to_string());
    }
    if let Some(ps) = public_suffix_for_host(host) {
        if host == ps {
            return None;
        }
        if let Some(prefix) = host.strip_suffix(ps).and_then(|s| s.strip_suffix('.')) {
            let label = prefix.rsplit('.').next()?;
            if !label.is_empty() {
                return Some(format!("{label}.{ps}"));
            }
        }
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() >= 2 {
        Some(format!(
            "{}.{}",
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        ))
    } else {
        Some(host.to_string())
    }
}

/// Returns `true` if an IPv4 address is loopback, private, link-local, unspecified,
/// broadcast, multicast, CGNAT, cloud metadata, documentation, benchmarking, or reserved.
pub fn is_blocked_ipv4(v4: Ipv4Addr) -> bool {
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
        // 100.100.100.200 (Alibaba Cloud metadata service)
        || o == [100, 100, 100, 200]
        // 192.0.0.0/24 (IETF protocol assignments)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        // 198.18.0.0/15 (Benchmarking)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        // 240.0.0.0/4 (Reserved for future use)
        || o[0] >= 240
}

/// Extracts an embedded IPv4 address from IPv4-mapped, IPv4-compatible, IPv4-translated,
/// NAT64 (`64:ff9b::/96`), 6to4 (`2002::/16`), or Teredo (`2001:0000::/32`) IPv6 addresses.
pub fn extract_embedded_ipv4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return Some(mapped);
    }
    let segs = v6.segments();
    // IPv4-compatible IPv6 (::a.b.c.d)
    if segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0
    {
        return v6.to_ipv4();
    }
    // IPv4-translated (::ffff:0:a.b.c.d, RFC 2765)
    if segs[0] == 0
        && segs[1] == 0
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0xffff
        && segs[5] == 0
    {
        return Some(Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        ));
    }
    // NAT64 well-known prefix (64:ff9b::/96, RFC 6052)
    if segs[0] == 0x0064
        && segs[1] == 0xff9b
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0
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
    // Teredo (2001:0000::/32, RFC 4380): client IPv4 is bitwise-inverted in segs[6..=7]
    if segs[0] == 0x2001 && segs[1] == 0x0000 {
        return Some(Ipv4Addr::new(
            !((segs[6] >> 8) as u8),
            !((segs[6] & 0xff) as u8),
            !((segs[7] >> 8) as u8),
            !((segs[7] & 0xff) as u8),
        ));
    }
    None
}

/// Returns `true` if an IPv6 address is loopback, unspecified, multicast, unique-local,
/// link-local, site-local, documentation, Teredo, discard, or encapsulates a blocked IPv4.
pub fn is_blocked_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_blocked_ipv4(mapped);
    }
    let segs = v6.segments();
    // IPv4-compatible IPv6 (::a.b.c.d)
    if segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0
    {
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
        || v6.is_unicast_link_local()
        || v6.is_unique_local()
        // Deprecated site-local fec0::/10
        || (segs[0] & 0xffc0) == 0xfec0
        // Local-use NAT64 64:ff9b:1::/48 (RFC 8215)
        || (segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001)
        // Benchmarking 2001:2::/48 (RFC 5180)
        || (segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0x0000)
        // ORCHID 2001:10::/28 (RFC 4843) & ORCHIDv2 2001:20::/28 (RFC 7343)
        || (segs[0] == 0x2001 && matches!(segs[1] & 0xfff0, 0x0010 | 0x0020))
        // Documentation 2001:db8::/32 (RFC 3849) & 3fff::/20 (RFC 9637)
        || (segs[0] == 0x2001 && segs[1] == 0x0db8)
        || (segs[0] == 0x3fff && (segs[1] & 0xf000) == 0x0000)
        // Teredo tunneling 2001:0000::/32 (RFC 4380)
        || (segs[0] == 0x2001 && segs[1] == 0x0000)
        // Discard-only 100::/64 (RFC 6666)
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
}

/// Returns `true` if an IP address is loopback, private, link-local, unspecified,
/// multicast, CGNAT, documentation, reserved, or IPv4-mapped/tunneled to any of the above.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

/// Returns `true` if `raw` begins with an ASCII case-insensitive `http://` or `https://` scheme.
pub fn is_http_or_https_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

/// Returns `true` if `host` names a loopback address (`localhost`, `*.localhost`, `ip6-localhost`,
/// `127.0.0.0/8`, `::1`, or IPv4-mapped loopback `::ffff:127.x.x.x`). Trailing root dots (`.`)
/// and optional IPv6 brackets (`[...]`) are stripped before evaluation.
pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_end_matches('.');
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    let normalized = unbracketed.trim_end_matches('.');
    if normalized.is_empty() {
        return false;
    }
    if let Ok(ip) = normalized.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    let lower = normalized.to_ascii_lowercase();
    lower == "localhost" || lower == "ip6-localhost" || lower.ends_with(".localhost")
}

/// Returns `true` if `raw` is a syntactically valid `http://` or `https://` URL with a
/// non-empty host and no control characters or internal whitespace.
pub fn is_safe_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some_and(|h| !h.is_empty())
}

/// Strict SSRF IP check: rejects everything `is_blocked_ip` rejects plus ALL IPv6 transition/tunnel
/// prefixes (`::/96` IPv4-compatible, `::ffff:0:0/96`, `64:ff9b::/96` NAT64, `2002::/16` 6to4,
/// `2001::/32` Teredo) regardless of embedded IPv4.
pub fn is_ssrf_blocked_ip(ip: IpAddr) -> bool {
    if is_blocked_ip(ip) {
        return true;
    }
    if let IpAddr::V6(v6) = ip {
        let segs = v6.segments();
        let is_ipv4_compat = segs[0..6] == [0; 6];
        let is_ipv4_translated = segs[0..4] == [0; 4] && segs[4] == 0xffff && segs[5] == 0;
        let is_nat64 = segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2..6] == [0; 4];
        let is_6to4 = segs[0] == 0x2002;
        let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;
        return is_ipv4_compat || is_ipv4_translated || is_nat64 || is_6to4 || is_teredo;
    }
    false
}

/// Returns `true` if `host` names or numerically addresses a known cloud metadata endpoint
/// (`169.254.169.254`, `169.254.170.2`, `100.100.100.200`, `fd00:ec2::254`,
/// `metadata.google.internal`, `metadata.goog`, `instance-data`, `metadata.azure.com`).
pub fn is_cloud_metadata_host(host: &str) -> bool {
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
        return match ip {
            IpAddr::V4(v4) => matches!(
                v4.octets(),
                [169, 254, 169, 254] | [169, 254, 170, 2] | [100, 100, 100, 200]
            ),
            IpAddr::V6(v6) => {
                v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
                    || extract_embedded_ipv4(v6).is_some_and(|v4| {
                        matches!(
                            v4.octets(),
                            [169, 254, 169, 254] | [169, 254, 170, 2] | [100, 100, 100, 200]
                        )
                    })
            }
        };
    }
    matches!(
        trimmed.as_str(),
        "metadata.google.internal" | "metadata.goog" | "instance-data" | "metadata.azure.com"
    ) || trimmed.ends_with(".metadata.google.internal")
        || trimmed.ends_with(".metadata.goog")
        || trimmed.ends_with(".instance-data")
        || trimmed.ends_with(".metadata.azure.com")
}

/// Returns `true` if `host` is a loopback, private, link-local, cloud metadata, local/internal
/// domain (`.localhost`, `.local`, `.internal`, `.lan`, `.home`, `.home.arpa`, `.arpa`, `.corp`,
/// `.intranet`, `.localdomain`), or single-label hostname. Allows `.onion` hidden services so
/// Tor/proxy callers can enforce `.onion` policy separately.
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
        return is_ssrf_blocked_ip(ip);
    }

    if is_cloud_metadata_host(&trimmed) {
        return true;
    }

    if matches!(
        trimmed.as_str(),
        "localhost" | "ip6-localhost" | "ip6-loopback" | "localdomain" | "arpa"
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
        ".arpa",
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

/// Generates a cryptographically strong 256-bit random secret (64 lowercase hex characters)
/// using `OsRng` for loopback proxy authentication.
pub fn generate_proxy_secret_256() -> String {
    use rand::RngCore;
    use zeroize::Zeroize;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let hex = crate::crypto_util::hex_encode(&bytes);
    bytes.zeroize();
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_or_local_host_and_proxy_secret_256() {
        for blocked in [
            "",
            "localhost",
            "sub.localhost",
            "router.local",
            "svc.internal",
            "nas.lan",
            "box.home",
            "box.home.arpa",
            "1.0.0.127.in-addr.arpa",
            "intranet.corp",
            "wiki.intranet",
            "host.localdomain",
            "intranet",
            "metadata.google.internal",
            "metadata.azure.com",
            "127.0.0.1",
            "169.254.169.254",
            "64:ff9b::1.1.1.1",
            "::ffff:0:1.1.1.1",
            "2001:10::1",
            "2001:20::1",
            "3fff::1",
        ] {
            assert!(
                is_lan_or_local_host(blocked),
                "expected '{blocked}' to be blocked"
            );
        }
        assert!(!is_lan_or_local_host("example.com"));
        assert!(!is_lan_or_local_host(
            "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion"
        ));
        let s1 = generate_proxy_secret_256();
        let s2 = generate_proxy_secret_256();
        assert_eq!(s1.len(), 64);
        assert!(s1.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(s1, s2);
    }

    #[test]
    fn public_suffixes_sorted_longest_first_and_detects_multi_tenant_hosts() {
        for pair in PUBLIC_SUFFIXES.windows(2) {
            assert!(
                pair[0].len() >= pair[1].len(),
                "PUBLIC_SUFFIXES must be sorted longest-first: '{}' ({}) before '{}' ({})",
                pair[0],
                pair[0].len(),
                pair[1],
                pair[1].len()
            );
        }
        assert_eq!(
            public_suffix_for_host("myblog.blogspot.co.uk"),
            Some("blogspot.co.uk")
        );
        assert_eq!(
            registrable_domain("myblog.blogspot.co.uk"),
            Some("myblog.blogspot.co.uk".to_string())
        );
        assert_eq!(
            public_suffix_for_host("bucket1.s3.ap-northeast-1.amazonaws.com"),
            Some("s3.ap-northeast-1.amazonaws.com")
        );
        assert_eq!(
            registrable_domain("bucket1.s3.ap-northeast-1.amazonaws.com"),
            Some("bucket1.s3.ap-northeast-1.amazonaws.com".to_string())
        );
        assert_eq!(registrable_domain("s3.eu-central-1.amazonaws.com"), None);
    }

    #[test]
    fn blocked_ip_covers_private_cgnat_metadata_and_tunnel_v6() {
        assert!(is_blocked_ip("127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("10.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("172.16.0.1".parse().unwrap()));
        assert!(is_blocked_ip("192.168.1.1".parse().unwrap()));
        assert!(is_blocked_ip("169.254.169.254".parse().unwrap()));
        assert!(is_blocked_ip("100.64.0.1".parse().unwrap()));
        assert!(is_blocked_ip("100.100.100.200".parse().unwrap()));
        assert!(is_blocked_ip("::1".parse().unwrap()));
        assert!(is_blocked_ip("fe80::1".parse().unwrap()));
        assert!(is_blocked_ip("fc00::1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("64:ff9b::10.0.0.1".parse().unwrap()));
        // RFC 8215 local-use NAT64, RFC 5180 benchmarking, ORCHID/ORCHIDv2, RFC 9637 doc
        assert!(is_blocked_ip("64:ff9b:1::1".parse().unwrap()));
        assert!(is_blocked_ip("2001:2::1".parse().unwrap()));
        assert!(is_blocked_ip("2001:10::1".parse().unwrap()));
        assert!(is_blocked_ip("2001:20::1".parse().unwrap()));
        assert!(is_blocked_ip("3fff::1".parse().unwrap()));
        assert!(is_ssrf_blocked_ip("64:ff9b::1.1.1.1".parse().unwrap()));
        assert!(is_ssrf_blocked_ip("64:ff9b:1::1.1.1.1".parse().unwrap()));
        assert!(is_ssrf_blocked_ip("2002:0101:0101::1".parse().unwrap()));
        assert!(is_ssrf_blocked_ip("::ffff:0:1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(!is_ssrf_blocked_ip("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn trailing_dot_hosts_and_url_loopback_helpers() {
        assert!(host_matches_suffix("foo.local.", "local"));
        assert!(host_matches_suffix("localhost.", "localhost"));
        assert!(!host_matches_suffix("evil-local.", "local"));
        assert!(!host_matches_suffix("example.com.", ""));
        assert_eq!(
            public_suffix_for_host("myblog.blogspot.co.uk."),
            Some("blogspot.co.uk")
        );
        assert_eq!(
            registrable_domain("myblog.blogspot.co.uk."),
            Some("myblog.blogspot.co.uk".to_string())
        );
        assert_eq!(registrable_domain("s3.eu-central-1.amazonaws.com."), None);
        assert_eq!(
            registrable_domain("localhost."),
            Some("localhost".to_string())
        );

        assert!(is_http_or_https_url("http://example.com"));
        assert!(is_http_or_https_url("  HTTPS://example.com/path "));
        assert!(!is_http_or_https_url("javascript:alert(1)"));
        assert!(!is_http_or_https_url("file:///c:/windows"));
        assert!(!is_http_or_https_url("http:/bad"));

        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("LOCALHOST."));
        assert!(is_loopback_host("api.localhost."));
        assert!(is_loopback_host("ip6-localhost."));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.42.1.9"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(is_loopback_host("::ffff:127.0.0.1"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("example.com."));
        assert!(!is_loopback_host("notlocalhost."));
        assert!(!is_loopback_host(""));
    }
}
