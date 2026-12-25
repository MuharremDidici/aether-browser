use std::net::IpAddr;
use std::str::FromStr;

use arti_client::CountryCode;

use crate::security::is_valid_hostname;

pub(crate) fn parse_exit_country(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let upper = trimmed.to_ascii_uppercase();
    if upper.len() != 2 || !upper.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(format!(
            "Invalid Tor exit country code '{trimmed}': expected ISO 3166-1 alpha-2 code"
        ));
    }
    CountryCode::from_str(&upper)
        .map(|cc| cc.to_string())
        .map_err(|e| format!("Invalid Tor exit country code '{trimmed}': {e}"))
}

pub(super) fn sanitize_exit_country(raw: &str) -> String {
    parse_exit_country(raw).unwrap_or_default()
}

/// Resolves the effective Tor exit country code by preferring a valid non-empty
/// per-workspace override over the global configured exit country.
pub(super) fn resolve_exit_country(
    global_country: &str,
    override_country: Option<&str>,
) -> Result<String, String> {
    if let Some(raw) = override_country {
        let parsed = parse_exit_country(raw)?;
        if !parsed.is_empty() {
            return Ok(parsed);
        }
    }
    Ok(sanitize_exit_country(global_country))
}

/// Normalizes a hostname (or URL / `host:port`) to its registrable site domain (eTLD+1) so
/// subdomains belonging to the same site share the SAME Tor circuit and exit IP.
pub(super) fn normalize_isolation_host(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let host_part = if trimmed.contains("://") {
        match url::Url::parse(trimmed) {
            Ok(u) => u.host_str().unwrap_or("").to_string(),
            Err(_) => return String::new(),
        }
    } else if let Some(rest) = trimmed.strip_prefix('[') {
        match rest.find(']') {
            Some(end) => rest[..end].to_string(),
            None => trimmed.to_string(),
        }
    } else if let Some((h, p)) = trimmed.rsplit_once(':') {
        if !h.contains(':') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
            h.to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };
    let cleaned = host_part
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if cleaned.is_empty() || cleaned.parse::<IpAddr>().is_ok() {
        return cleaned;
    }
    aether_core::net::registrable_domain(&cleaned).unwrap_or(cleaned)
}

pub(super) fn normalize_workspace_key(workspace_key: Option<&str>) -> Option<String> {
    let trimmed = workspace_key?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

pub(super) fn effective_isolation_key(dest_host: &str, first_party: Option<&str>) -> String {
    if let Some(fp_raw) = first_party {
        let norm_fp = normalize_isolation_host(fp_raw);
        if !norm_fp.is_empty() && (norm_fp.parse::<IpAddr>().is_ok() || is_valid_hostname(&norm_fp))
        {
            return norm_fp;
        }
    }
    normalize_isolation_host(dest_host)
}

pub(super) fn composite_isolation_key(
    workspace_key: Option<&str>,
    dest_host: &str,
    first_party: Option<&str>,
) -> (Option<String>, String) {
    (
        normalize_workspace_key(workspace_key),
        effective_isolation_key(dest_host, first_party),
    )
}
