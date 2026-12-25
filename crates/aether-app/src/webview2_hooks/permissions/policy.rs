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

pub(crate) const MAX_EXTERNAL_URI_LEN: usize = 4_096;

/// Hard upper bound on simultaneous pending permission/external-URI deferrals per tab
/// to prevent a malicious page from exhausting WebView2 COM deferrals.
pub(crate) const MAX_PENDING_PERMISSIONS_PER_TAB: usize = 8;

/// Formats the per-scheme persisted permission key (`openExternal:<scheme>`) so allowing one
/// external protocol (e.g. `mailto`) never authorizes unrelated schemes (e.g. `vscode`).
pub(crate) fn open_external_permission_key(scheme: &str) -> String {
    format!("openExternal:{}", scheme.trim().to_ascii_lowercase())
}

/// Checks whether a new pending permission `(tab_id, origin, permission)` can be enqueued
/// without duplicating an active prompt for the same tuple or exceeding `MAX_PENDING_PERMISSIONS_PER_TAB`.
pub(crate) fn can_enqueue_pending_permission(
    existing: &[(&str, &str, &str)],
    tab_id: &str,
    origin: &str,
    permission: &str,
) -> bool {
    let mut tab_count = 0usize;
    for &(existing_tab, existing_origin, existing_perm) in existing {
        if existing_tab == tab_id {
            if existing_origin == origin && existing_perm == permission {
                return false;
            }
            tab_count += 1;
            if tab_count >= MAX_PENDING_PERMISSIONS_PER_TAB {
                return false;
            }
        }
    }
    true
}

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

/// Strict allowlist of benign user-facing external URI schemes permitted for prompted launch.
/// Blocks all Office/WebDAV/remote-shell/IDE/OS-abuse schemes (`vscode`, `ms-word`, `ms-excel`,
/// `ms-outlook`, `dav`, `davs`, `rdp`, `ssh`, `ftp`, `ms-msdt`, `search-ms`, `file`, etc.) by default.
pub(crate) fn is_allowed_external_scheme(scheme: &str) -> bool {
    matches!(
        scheme,
        "mailto"
            | "tel"
            | "sms"
            | "webcal"
            | "zoommtg"
            | "zoomus"
            | "msteams"
            | "slack"
            | "discord"
            | "spotify"
            | "steam"
            | "tg"
            | "whatsapp"
            | "signal"
            | "facetime"
    )
}

/// Returns `true` when `raw_uri` is NOT in the strict external protocol allowlist.
#[cfg(test)]
pub(crate) fn is_blocked_external_scheme(raw_uri: &str) -> bool {
    let Some(scheme) = extract_valid_external_scheme(raw_uri) else {
        return true;
    };
    !is_allowed_external_scheme(&scheme)
}

/// Returns `true` when `raw_uri` is a syntactically valid URI whose scheme is in the strict
/// external protocol allowlist (e.g. `mailto:`, `zoommtg://`, `slack://`).
pub(crate) fn is_launchable_external_protocol_uri(raw_uri: &str) -> bool {
    let Some(scheme) = extract_valid_external_scheme(raw_uri) else {
        return false;
    };
    is_allowed_external_scheme(&scheme)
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
/// scheme-scoped `"openExternal:<scheme>"` permission prompt. Never falls through to an unprompted native launch.
#[cfg(test)]
pub(crate) fn resolve_external_uri_action(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    initiating_origin: &str,
    uri: &str,
) -> ExternalUriAction {
    if is_private {
        return ExternalUriAction::Deny;
    }
    let Some(scheme) = extract_valid_external_scheme(uri) else {
        return ExternalUriAction::Deny;
    };
    if !is_allowed_external_scheme(&scheme) {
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
    let scoped_key = open_external_permission_key(&scheme);
    match permissions
        .get(&(origin.clone(), scoped_key))
        .map(String::as_str)
    {
        Some("allow") => ExternalUriAction::Allow,
        Some("deny") => ExternalUriAction::Deny,
        _ => {
            if permissions
                .get(&(origin.clone(), "openExternal".to_string()))
                .map(String::as_str)
                == Some("deny")
            {
                ExternalUriAction::Deny
            } else {
                ExternalUriAction::Prompt(origin)
            }
        }
    }
}

/// Enforces top-frame origin matching for pre-granted `"allow"` decisions on sensitive
/// capabilities so cross-origin iframes cannot silently reuse another origin's grant.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn apply_top_frame_origin_guard(
    decision: Option<String>,
    sensitive: bool,
    request_origin: &str,
    top_frame_url: &str,
) -> Option<String> {
    if !sensitive || decision.as_deref() != Some("allow") {
        return decision;
    }
    let Some(req_canon) = canonical_permission_origin(request_origin) else {
        return Some("deny".to_string());
    };
    let Some(top_canon) = canonical_permission_origin(top_frame_url) else {
        return Some("deny".to_string());
    };
    if req_canon != top_canon {
        Some("deny".to_string())
    } else {
        decision
    }
}

/// Evaluates whether an external URI scheme launch event may proceed based on
/// `args.IsUserInitiated()` before delegating to origin and scheme policy checks.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn resolve_external_uri_action_with_gesture(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    is_user_initiated: bool,
    initiating_origin: &str,
    tab_top_url: &str,
    uri: &str,
) -> ExternalUriAction {
    if !is_user_initiated {
        return ExternalUriAction::Deny;
    }
    resolve_external_uri_action_with_fallback(
        permissions,
        is_private,
        initiating_origin,
        tab_top_url,
        uri,
    )
}
/// Fails closed (`Deny`) on empty, `about:blank`, opaque `"null"`, non-http(s), or cross-origin
/// subframe initiators that do not match `tab_top_url`. Persisted `"allow"` grants are strictly
/// scoped per scheme (`openExternal:<scheme>`); coarse `"openExternal"` grants never auto-allow.
pub(crate) fn resolve_external_uri_action_with_fallback(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    initiating_origin: &str,
    tab_top_url: &str,
    uri: &str,
) -> ExternalUriAction {
    if is_private {
        return ExternalUriAction::Deny;
    }
    let Some(scheme) = extract_valid_external_scheme(uri) else {
        return ExternalUriAction::Deny;
    };
    if !is_allowed_external_scheme(&scheme) {
        return ExternalUriAction::Deny;
    }
    let init_trimmed = initiating_origin.trim();
    if init_trimmed.is_empty()
        || init_trimmed.eq_ignore_ascii_case("about:blank")
        || init_trimmed.eq_ignore_ascii_case("null")
    {
        return ExternalUriAction::Deny;
    }
    let Some(origin) = canonical_permission_origin(init_trimmed) else {
        return ExternalUriAction::Deny;
    };
    let top_trimmed = tab_top_url.trim();
    let Some(top_origin) = canonical_permission_origin(top_trimmed) else {
        return ExternalUriAction::Deny;
    };
    if top_origin != origin {
        return ExternalUriAction::Deny;
    }

    let scoped_key = open_external_permission_key(&scheme);
    match permissions
        .get(&(origin.clone(), scoped_key))
        .map(String::as_str)
    {
        Some("deny") => ExternalUriAction::Deny,
        Some("allow") => ExternalUriAction::Allow,
        _ => {
            if permissions
                .get(&(origin.clone(), "openExternal".to_string()))
                .map(String::as_str)
                == Some("deny")
            {
                ExternalUriAction::Deny
            } else {
                ExternalUriAction::Prompt(origin)
            }
        }
    }
}
