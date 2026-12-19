use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPermissionInfo {
    pub origin: String,
    pub permission: String,
    pub is_private: bool,
}

/// Shared per-origin permission store keyed by `(origin, permission_kind)` -> `"allow" | "deny" | "ask"`.
pub type PermissionsStore = Arc<Mutex<HashMap<(String, String), String>>>;

/// Extracts a canonical `http://` or `https://` origin for permission storage and lookup.
/// Rejects opaque `"null"`, `data:`, `file:`, `about:`, and malformed origins so sandboxed
/// iframes or local/data documents cannot match persisted `"null"` grants.
pub(crate) fn canonical_permission_origin(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let origin = parsed.origin().ascii_serialization();
    if origin.is_empty() || origin == "null" {
        return None;
    }
    let inner = if parsed.scheme().eq_ignore_ascii_case("blob") {
        url::Url::parse(parsed.path()).ok()?
    } else {
        parsed
    };
    if !matches!(inner.scheme(), "http" | "https") {
        return None;
    }
    if inner.host_str().map(str::is_empty).unwrap_or(true) {
        return None;
    }
    Some(origin)
}

pub(crate) const MAX_EXTERNAL_URI_LEN: usize = 32_768;

/// Extracts and validates an external URI scheme (`RFC 3986` syntax, `<= 64` chars,
/// no ASCII control chars, total URI length `<= MAX_EXTERNAL_URI_LEN`).
pub(super) fn extract_valid_external_scheme(raw_uri: &str) -> Option<String> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_EXTERNAL_URI_LEN
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let bytes = scheme.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some(scheme)
}

/// Rejects external protocol URIs that expose local script execution, arbitrary file open,
/// browser-internal schemes, or known Windows OS handler abuse paths.
pub(crate) fn is_blocked_external_scheme(raw_uri: &str) -> bool {
    let Some(scheme) = extract_valid_external_scheme(raw_uri) else {
        return true;
    };
    matches!(
        scheme.as_str(),
        "javascript"
            | "vbscript"
            | "jscript"
            | "data"
            | "file"
            | "blob"
            | "about"
            | "view-source"
            | "aether"
            | "aether-chrome"
            | "chrome"
            | "edge"
            | "devtools"
            | "chrome-extension"
            | "extension"
            | "filesystem"
            | "ms-msdt"
            | "search-ms"
            | "search"
            | "ms-appinstaller"
            | "ms-cxh"
            | "ms-cxh-full"
            | "shell"
            | "smb"
            | "hcp"
            | "mhtml"
            | "its"
            | "mk"
            | "res"
            | "afp"
    )
}

/// Returns `true` when `raw_uri` is a syntactically valid, non-web, non-blocked external
/// protocol URI (such as `sslauncher://`, `zoommtg://`, `msteams://`, `mailto:`).
pub(crate) fn is_launchable_external_protocol_uri(raw_uri: &str) -> bool {
    let Some(scheme) = extract_valid_external_scheme(raw_uri) else {
        return false;
    };
    if matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp") {
        return false;
    }
    !is_blocked_external_scheme(raw_uri)
}

/// Resolves an immediate permission decision for `(origin, perm_name)`.
/// Private tabs auto-deny sensitive capabilities and never inherit persistent `"allow"` entries.
pub(crate) fn resolve_permission_decision(
    permissions: &HashMap<(String, String), String>,
    origin: &str,
    perm_name: &str,
    sensitive_in_private: bool,
    is_private: bool,
) -> Option<String> {
    let Some(canonical_origin) = canonical_permission_origin(origin) else {
        return Some("deny".to_string());
    };
    if is_private {
        return if sensitive_in_private {
            Some("deny".to_string())
        } else {
            None
        };
    }
    permissions
        .get(&(canonical_origin.clone(), perm_name.to_string()))
        .cloned()
        .or_else(|| {
            let legacy = match perm_name {
                "clipboard-read" => Some("clipboard"),
                "media" => Some("autoplay"),
                _ => None,
            }?;
            permissions
                .get(&(canonical_origin, legacy.to_string()))
                .cloned()
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExternalUriAction {
    Allow,
    Deny,
    Prompt(String),
}

/// Evaluates whether an external URI scheme launch should be allowed, denied, or deferred to Aether's
/// `"openExternal"` permission prompt. Never falls through to an unprompted native launch.
#[cfg(test)]
pub(crate) fn resolve_external_uri_action(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    initiating_origin: &str,
    uri: &str,
) -> ExternalUriAction {
    if is_private || is_blocked_external_scheme(uri) {
        return ExternalUriAction::Deny;
    }
    let origin = if !initiating_origin.trim().is_empty() {
        canonical_permission_origin(initiating_origin)
    } else {
        canonical_permission_origin(uri)
    };
    let Some(origin) = origin else {
        return ExternalUriAction::Deny;
    };
    match permissions
        .get(&(origin.clone(), "openExternal".to_string()))
        .map(String::as_str)
    {
        Some("allow") => ExternalUriAction::Allow,
        Some("deny") => ExternalUriAction::Deny,
        _ => ExternalUriAction::Prompt(origin),
    }
}

/// Evaluates whether an external URI scheme launch should be allowed, denied, or prompted,
/// falling back to `tab_top_url` when `initiating_origin` is empty, `about:blank`, or opaque `"null"`.
/// An opaque `"null"` initiating origin NEVER silently inherits a persisted `"allow"` grant.
pub(crate) fn resolve_external_uri_action_with_fallback(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    initiating_origin: &str,
    tab_top_url: &str,
    uri: &str,
) -> ExternalUriAction {
    if is_private || !is_launchable_external_protocol_uri(uri) {
        return ExternalUriAction::Deny;
    }
    let init_trimmed = initiating_origin.trim();
    let (origin, from_opaque) = if !init_trimmed.is_empty()
        && !init_trimmed.eq_ignore_ascii_case("about:blank")
        && !init_trimmed.eq_ignore_ascii_case("null")
    {
        let Some(canon) = canonical_permission_origin(init_trimmed) else {
            return ExternalUriAction::Deny;
        };
        (canon, false)
    } else {
        let Some(canon) = canonical_permission_origin(tab_top_url) else {
            return ExternalUriAction::Deny;
        };
        (canon, init_trimmed.eq_ignore_ascii_case("null"))
    };

    match permissions
        .get(&(origin.clone(), "openExternal".to_string()))
        .map(String::as_str)
    {
        Some("deny") => ExternalUriAction::Deny,
        Some("allow") if !from_opaque => ExternalUriAction::Allow,
        _ => ExternalUriAction::Prompt(origin),
    }
}
