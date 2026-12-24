//! Deterministic WebView2 storage layout, workspace profile naming, launch args, and custom URI helpers.

use aether_core::models::ShieldConfig;
#[cfg(any(target_os = "windows", test))]
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Deterministic WebView2 UserDataFolder layout resolved for [`super::SharedTabEnvManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedTabStorageLayout {
    /// Primary UserDataFolder shared across Direct and Tunneled modes so toggling tunnel
    /// modes or restarting with `autoConnectOnStart: false` never splits cookie jars.
    pub primary_user_data_dir: PathBuf,
    /// Dedicated UserDataFolder for the privileged Chrome UI environment so `chrome_webview`
    /// never locks `primary_user_data_dir` across Direct <-> Tunneled switches.
    pub chrome_ui_dir: PathBuf,
    /// Deterministic fallback UserDataFolder if the primary UDF is temporarily held open by
    /// another window's Direct environment during a live multi-window switch.
    pub direct_fallback_dir: PathBuf,
    /// Deterministic, port-free fallback UserDataFolder if the primary UDF is temporarily held
    /// open by another window's Direct environment during a live multi-window switch.
    pub tunneled_fallback_dir: PathBuf,
    /// When `true`, the default Personal workspace (`"ws-default"`) uses WebView2's native
    /// `Default` profile (omitting `SetProfileName`), allowing v2.6.8 `WebView2Profile`
    /// cookies, localStorage, and DPAPI `Local State` keys to load in-place non-destructively.
    pub default_ws_uses_default_profile: bool,
}

fn resolve_app_data_dir_from_shared_tabs_root(data_root: &Path) -> Option<PathBuf> {
    let leaf = data_root.file_name()?.to_str()?;
    if !leaf.eq_ignore_ascii_case("shared-tabs") {
        return None;
    }
    let profiles_dir = data_root.parent()?;
    let profiles_name = profiles_dir.file_name()?.to_str()?;
    if !profiles_name.eq_ignore_ascii_case("Profiles") {
        return None;
    }
    profiles_dir.parent().map(Path::to_path_buf)
}

/// Resolves the deterministic, non-destructive WebView2 UserDataFolder layout for tabs:
///
/// - **Upgrading from v2.6.8 / v2.9.x** (`<data_dir>/WebView2Profile/EBWebView/Default` exists):
///   Reuses `<data_dir>/WebView2Profile` in-place with `"ws-default"` mapped to the native
///   `Default` profile so all existing cookies & DPAPI-encrypted `Local State` keys stay intact
///   without copying or deleting any profile directory.
/// - **Upgrading from a fresh v3.0.0 install** (no `WebView2Profile/EBWebView/Default`, but
///   `<data_root>/direct/EBWebView/WV2Profile_ws-default` exists):
///   Preserves `<data_root>/direct` + `SetProfileName("ws-default")` so fresh v3.0.0 users do
///   not lose existing logins either.
/// - **Brand-new install** (neither exists):
///   Uses `<data_dir>/WebView2Profile` with `"ws-default"` on the `Default` profile.
/// - **Direct & Tunneled environments** share `primary_user_data_dir` (and fall back to the
///   port-free `tunneled_fallback_dir` only if another window holds the primary UDF during a
///   live switch) — never embedding ephemeral proxy ports in folder names.
pub fn resolve_shared_tab_storage_layout(data_root: &Path) -> SharedTabStorageLayout {
    let v3_direct_dir = data_root.join("direct");
    let chrome_ui_dir = data_root.join("chrome-ui");
    let tunneled_fallback_dir = data_root.join("tunneled");

    if let Some(app_data_dir) = resolve_app_data_dir_from_shared_tabs_root(data_root) {
        let v2_profile_dir = app_data_dir.join("WebView2Profile");
        let v2_has_default = v2_profile_dir.join("EBWebView").join("Default").is_dir();
        let v3_has_ws_default = v3_direct_dir
            .join("EBWebView")
            .join("WV2Profile_ws-default")
            .is_dir();

        if v2_has_default || !v3_has_ws_default {
            return SharedTabStorageLayout {
                primary_user_data_dir: v2_profile_dir,
                chrome_ui_dir,
                direct_fallback_dir: v3_direct_dir,
                tunneled_fallback_dir,
                default_ws_uses_default_profile: true,
            };
        }

        return SharedTabStorageLayout {
            primary_user_data_dir: v3_direct_dir.clone(),
            chrome_ui_dir,
            direct_fallback_dir: v3_direct_dir,
            tunneled_fallback_dir,
            default_ws_uses_default_profile: false,
        };
    }

    let root_has_default = data_root.join("EBWebView").join("Default").is_dir();
    let v3_has_ws_default = v3_direct_dir
        .join("EBWebView")
        .join("WV2Profile_ws-default")
        .is_dir();
    if root_has_default && !v3_has_ws_default {
        SharedTabStorageLayout {
            primary_user_data_dir: data_root.to_path_buf(),
            chrome_ui_dir,
            direct_fallback_dir: v3_direct_dir,
            tunneled_fallback_dir,
            default_ws_uses_default_profile: true,
        }
    } else {
        SharedTabStorageLayout {
            primary_user_data_dir: v3_direct_dir.clone(),
            chrome_ui_dir,
            direct_fallback_dir: v3_direct_dir,
            tunneled_fallback_dir,
            default_ws_uses_default_profile: false,
        }
    }
}

/// Resolves the `ICoreWebView2ControllerOptions::SetProfileName` argument for a tab:
/// - Private tabs ALWAYS use `Some("ws-private")` (with `SetIsInPrivateModeEnabled(true)`)
///   and NEVER touch the `Default` profile.
/// - Regular tabs in the default Personal workspace (`"ws-default"`) return `None` (omit
///   `SetProfileName`, opening WebView2's native `Default` profile) when
///   `default_ws_uses_default_profile` is `true`.
/// - All other workspaces use their deterministic `Some("ws-<id>")` profile name.
pub fn controller_profile_name_for_options(
    profile_name: &str,
    is_private: bool,
    default_ws_uses_default_profile: bool,
) -> Option<&str> {
    if is_private {
        Some("ws-private")
    } else if default_ws_uses_default_profile && profile_name == "ws-default" {
        None
    } else {
        Some(profile_name)
    }
}

/// Sanitizes a workspace ID into a valid WebView2 profile name (`ws-<id>`),
/// using only ASCII alphanumerics, `-`, and `_` and capped at 64 characters.
///
/// Whenever non-allowed characters or truncation occur, a deterministic 8-hex-digit
/// FNV-1a suffix is appended so distinct raw IDs never collide.
pub fn sanitize_profile_name(workspace_id: &str) -> String {
    const MAX_LEN: usize = 64;
    let trimmed = workspace_id.trim();
    if trimmed.is_empty() {
        return "ws-default".to_string();
    }

    let raw_body = trimmed
        .strip_prefix("ws-")
        .or_else(|| trimmed.strip_prefix("WS-"))
        .unwrap_or(trimmed);

    let mut clean = String::with_capacity(raw_body.len());
    let mut lossy = false;
    for ch in raw_body.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            clean.push(ch);
        } else {
            lossy = true;
            if !clean.ends_with('-') {
                clean.push('-');
            }
        }
    }
    let clean = clean.trim_matches('-').to_string();
    if clean.is_empty() {
        lossy = true;
    }

    let mut out = if clean.is_empty() {
        "ws-workspace".to_string()
    } else {
        format!("ws-{clean}")
    };

    if out.len() > MAX_LEN || lossy {
        let hash = fnv1a_32(trimmed.as_bytes());
        let suffix = format!("-{hash:08x}");
        let max_prefix = MAX_LEN - suffix.len();
        if out.len() > max_prefix {
            out.truncate(max_prefix);
            while out.ends_with('-') {
                out.pop();
            }
            if out.len() < 3 {
                out = "ws".to_string();
            }
        }
        out.push_str(&suffix);
    }

    out
}

/// Computes the WebView2 profile name for a tab (`ws-private` for private tabs,
/// or [`sanitize_profile_name`] for regular workspace tabs).
pub fn profile_name_for_tab(workspace_id: &str, is_private: bool) -> String {
    if is_private {
        "ws-private".to_string()
    } else {
        sanitize_profile_name(workspace_id)
    }
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Builds Chromium launch args for the shared Direct Environment:
/// zero `--proxy-server`, `--enable-quic` for native HTTP/3 QUIC, and mandatory security flags.
pub fn build_direct_env_args(
    shield_config: &ShieldConfig,
    hardware_accel: bool,
    external_args: Option<&str>,
) -> String {
    let base =
        super::super::theme_eco::build_chromium_hardening_args(shield_config, hardware_accel, 0);
    let with_quic = if base.split_whitespace().any(|t| t == "--enable-quic") {
        base
    } else if base.is_empty() {
        "--enable-quic".to_string()
    } else {
        format!("{base} --enable-quic")
    };
    super::super::theme_eco::merge_mandatory_webview2_args(&with_quic, external_args)
}

/// Builds Chromium launch args for the lazy Tunneled Environment:
/// routes all traffic through `http://127.0.0.1:<proxy_port>` with `--disable-quic`.
/// Rejects `proxy_port == 0` so callers can never fall back to clearnet.
pub fn build_tunneled_env_args(
    shield_config: &ShieldConfig,
    hardware_accel: bool,
    proxy_port: u16,
    external_args: Option<&str>,
) -> Result<String, String> {
    if proxy_port == 0 {
        return Err("Tunneled environment requires a non-zero local proxy port".to_string());
    }
    let base = super::super::theme_eco::build_chromium_hardening_args(
        shield_config,
        hardware_accel,
        proxy_port,
    );
    Ok(super::super::theme_eco::merge_mandatory_webview2_args(
        &base,
        external_args,
    ))
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn is_custom_protocol_request_uri(uri: &str, scheme: &str, protocol: &str) -> bool {
    let prefix = format!("{scheme}://{protocol}.");
    if uri.len() <= prefix.len() {
        return false;
    }
    if !uri[..prefix.len()].eq_ignore_ascii_case(&prefix) {
        return false;
    }
    // Enforce exact host boundary (`<protocol>.localhost/...` or `<protocol>.<host>`),
    // preventing spoofing via `<protocol>.evil.com` if host is restricted to `localhost`.
    let rest = &uri[prefix.len()..];
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_port = host.split(':').next().unwrap_or("");
    host_no_port.eq_ignore_ascii_case("localhost")
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn rewrite_custom_protocol_url(
    raw_url: &str,
    scheme: &str,
    registered_protocols: &HashSet<String>,
) -> String {
    let Some(pos) = raw_url.find("://") else {
        return raw_url.to_string();
    };
    let proto = &raw_url[..pos];
    if registered_protocols
        .iter()
        .any(|p| p.eq_ignore_ascii_case(proto))
    {
        let rest = &raw_url[pos + 3..];
        format!("{scheme}://{proto}.{rest}")
    } else {
        raw_url.to_string()
    }
}
