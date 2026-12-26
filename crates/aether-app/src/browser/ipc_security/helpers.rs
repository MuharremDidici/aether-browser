//! Pure helpers for security audits, partition wipes, shield rebuilds, overrides, and permissions.

use super::super::{
    merge_json_object_patch, normalize_domain_host, partition_profile_dir,
    safely_remove_unmounted_partition_files, BrowserEngine,
};
use crate::events::UserEvent;
use crate::webview2_hooks::{self, PermissionsStore};
use aether_core::models::{SecurityAuditSummary, ShieldConfig, SiteShieldOverride};
use aether_core::storage::StorageManager;
use aether_shield::FilterUpdateResult;
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

static AUTHENTICODE_SIGNED_CACHE: OnceLock<bool> = OnceLock::new();

pub(super) fn build_security_audit_payload_with(
    cfg: &ShieldConfig,
    vault_status: aether_core::models::VaultStatus,
    data_dir: &std::path::Path,
    ed25519_key_configured: bool,
    authenticode_signed: bool,
) -> Value {
    let mut val = json!(SecurityAuditSummary {
        csp_enforced: true,
        sandbox_enabled: true,
        context_isolation: true,
        node_integration_disabled: true,
        https_only: cfg.https_only,
        anti_fingerprint: cfg.anti_fingerprint,
        shield_enabled: cfg.enabled,
        vault_status,
    });
    if let Some(obj) = val.as_object_mut() {
        obj.insert("smartscreenEnabled".into(), json!(cfg.smartscreen_enabled));
        obj.insert(
            "strictTrackingPrevention".into(),
            json!(cfg.strict_tracking_prevention),
        );
        obj.insert(
            "strictOriginIsolation".into(),
            json!(cfg.strict_origin_isolation),
        );
        obj.insert("ed25519KeyConfigured".into(), json!(ed25519_key_configured));
        obj.insert("authenticodeSigned".into(), json!(authenticode_signed));
        obj.insert(
            "helloHardwareBacked".into(),
            json!(crate::vault_hello::is_hello_hardware_backed(data_dir)),
        );
    }
    val
}

pub(super) fn build_security_audit_payload(
    cfg: &ShieldConfig,
    vault_status: aether_core::models::VaultStatus,
    data_dir: &std::path::Path,
) -> Value {
    let ed25519_key_configured = crate::updater::has_configured_release_signing_key(
        &crate::updater::active_release_signing_public_key(),
    );
    let authenticode_signed =
        *AUTHENTICODE_SIGNED_CACHE.get_or_init(crate::updater::is_current_exe_authenticode_signed);
    build_security_audit_payload_with(
        cfg,
        vault_status,
        data_dir,
        ed25519_key_configured,
        authenticode_signed,
    )
}

/// Spawns bounded background removal of unmounted non-private workspace partition directories.
pub fn spawn_unmounted_partition_wipes(data_dir: &std::path::Path, partitions: &[String]) {
    if partitions.is_empty() {
        return;
    }
    let dirs_to_wipe: Vec<std::path::PathBuf> = partitions
        .iter()
        .map(|part| partition_profile_dir(data_dir, part))
        .collect();
    if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
        for profile_dir in dirs_to_wipe {
            safely_remove_unmounted_partition_files(&profile_dir);
        }
    }) {
        eprintln!("[aether-security] failed to queue partition wipes: {err}");
    }
}

/// Rebuilds `ShieldEngine` from cached filter lists + `target_cfg` off-lock, persists the
/// binary snapshot, and acquires `.write()` only for the fast engine swap.
pub(super) fn rebuild_shield_off_thread_and_swap(
    shield: &Arc<crate::app_runtime::SharedShield>,
    filters_dir: &std::path::Path,
    target_cfg: ShieldConfig,
) -> (
    usize,
    Vec<aether_shield::FilterListStatus>,
    String,
    aether_core::models::ShieldStats,
    ShieldConfig,
) {
    let mut compiled = aether_shield::ShieldEngine::new_empty(target_cfg.clone());
    let _ = compiled.load_cached_lists(filters_dir);
    let snapshot_bytes = compiled.serialize_engine_snapshot();
    BrowserEngine::write_shield_snapshot_bytes_sync(filters_dir, &snapshot_bytes);

    if let Ok(mut guard) = shield.write() {
        let cur = guard.config();
        if cur.custom_blocklist == target_cfg.custom_blocklist
            && cur.disabled_filter_lists == target_cfg.disabled_filter_lists
            && cur != &target_cfg
        {
            compiled.update_config(cur.clone());
        }
        *guard = compiled;
        let (total, lists) = guard.filter_lists_status();
        let js = guard.cosmetic_script("*");
        let stats = guard.stats();
        let applied = guard.config().clone();
        (total, lists, js, stats, applied)
    } else {
        let (total, lists) = compiled.filter_lists_status();
        let js = compiled.cosmetic_script("*");
        let stats = compiled.stats();
        let applied = compiled.config().clone();
        (total, lists, js, stats, applied)
    }
}

/// Compiles newly downloaded filter lists on a worker thread, persists the binary snapshot,
/// and notifies UI windows via `UserEvent::FilterListsUpdated` without blocking the UI thread
/// or holding `shield.write()` during rule compilation.
pub fn apply_downloaded_filters_and_notify(
    shield: &Arc<crate::app_runtime::SharedShield>,
    filters_dir: &std::path::Path,
    res: FilterUpdateResult,
    ipc_id: Option<String>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
) {
    let any_changed = res.any_changed;
    let (total_rules, lists, cosmetic_js, stats, snapshot_bytes) = if any_changed {
        let cfg = shield
            .read()
            .map(|s| s.config().clone())
            .unwrap_or_default();
        let mut compiled = aether_shield::ShieldEngine::new_empty(cfg.clone());
        if res.extra_rules.is_empty() {
            let _ = compiled.load_cached_lists(filters_dir);
        }
        compiled.apply_downloaded_rules(res.extra_rules, res.statuses);
        let bytes = compiled.serialize_engine_snapshot();

        if let Ok(mut guard) = shield.write() {
            let cur = guard.config();
            if cur.custom_blocklist == cfg.custom_blocklist
                && cur.disabled_filter_lists == cfg.disabled_filter_lists
                && cur != &cfg
            {
                compiled.update_config(cur.clone());
            }
            *guard = compiled;
            let (total, l) = guard.filter_lists_status();
            let js = guard.cosmetic_script("*");
            (total, l, Some(js), guard.stats(), Some(bytes))
        } else {
            let (total, l) = compiled.filter_lists_status();
            let js = compiled.cosmetic_script("*");
            (total, l, Some(js), compiled.stats(), Some(bytes))
        }
    } else if let Ok(guard) = shield.read() {
        let (total, l) = guard.filter_lists_status();
        (total, l, None, guard.stats(), None)
    } else {
        (0, Vec::new(), None, Default::default(), None)
    };
    if let Some(bytes) = snapshot_bytes {
        BrowserEngine::write_shield_snapshot_bytes_sync(filters_dir, &bytes);
    }
    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
        cosmetic_js,
        total_rules,
        lists,
        stats,
        ipc_id,
    });
}

pub fn parse_shield_config_update(
    current: &ShieldConfig,
    patch: Option<&Value>,
) -> Result<ShieldConfig, String> {
    let mut cur = serde_json::to_value(current).unwrap_or(json!({}));
    merge_json_object_patch(&mut cur, patch, "ShieldConfig")?;
    serde_json::from_value::<ShieldConfig>(cur)
        .map_err(|e| format!("Invalid ShieldConfig payload: {e}"))
}

/// Normalizes `raw_host` via `normalize_domain_host` and builds/merges an optional `SiteShieldOverride`.
pub(crate) fn parse_site_override_payload(
    raw_host: &str,
    existing: Option<&SiteShieldOverride>,
    override_arg: Option<&Value>,
) -> Result<(String, Option<SiteShieldOverride>), String> {
    let host = normalize_domain_host(raw_host);
    if host.is_empty() {
        return Err("Invalid host for site override".into());
    }
    let parsed_override = match override_arg {
        None | Some(Value::Null) => None,
        Some(val) => {
            if !val.is_object() {
                return Err("Invalid SiteShieldOverride payload: expected JSON object".into());
            }
            let base = existing
                .cloned()
                .unwrap_or_else(|| SiteShieldOverride::for_host(&host));
            let mut merged = serde_json::to_value(base).unwrap_or(json!({}));
            merge_json_object_patch(&mut merged, Some(val), "SiteShieldOverride")?;
            if let Some(dst) = merged.as_object_mut() {
                dst.insert("host".into(), json!(host));
            }
            let ov = serde_json::from_value::<SiteShieldOverride>(merged)
                .map_err(|e| format!("Invalid SiteShieldOverride payload: {e}"))?;
            Some(ov)
        }
    };
    Ok((host, parsed_override))
}

fn complete_permission_deferral(
    request_id: &str,
    allow: bool,
) -> Option<webview2_hooks::ResolvedPermissionInfo> {
    webview2_hooks::resolve_pending_permission(request_id, allow)
}

/// Toggles a normalized domain in `list` and returns `(normalized_domain, enabled)`.
pub(crate) fn toggle_forgetful_domain_in_list(
    list: &mut Vec<String>,
    raw_domain: &str,
) -> (String, bool) {
    let domain = normalize_domain_host(raw_domain);
    if domain.is_empty() {
        return (String::new(), false);
    }
    let existed = list.iter().any(|d| normalize_domain_host(d) == domain);
    if existed {
        list.retain(|d| normalize_domain_host(d) != domain);
        (domain, false)
    } else {
        list.push(domain.clone());
        (domain, true)
    }
}

/// Validates a site permission key and decision strictly against allowlists.
/// Allowed decisions: `"allow"`, `"deny"`, `"ask"`.
pub(super) fn validate_site_permission_entry(
    permission: &str,
    decision: &str,
) -> Result<(String, &'static str), String> {
    let perm = permission.trim();
    let allowed_perm = matches!(
        perm,
        "camera"
            | "microphone"
            | "geolocation"
            | "notifications"
            | "clipboard-read"
            | "clipboard"
            | "sensors"
            | "media"
            | "autoplay"
            | "local-fonts"
            | "file-read-write"
            | "midi"
            | "multiple-downloads"
            | "window-management"
    ) || perm.strip_prefix("openExternal:").is_some_and(|scheme| {
        let bytes = scheme.as_bytes();
        !bytes.is_empty()
            && bytes[0].is_ascii_lowercase()
            && bytes[1..].iter().all(|&b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
            })
            && webview2_hooks::permissions::is_launchable_external_protocol_uri(&format!(
                "{scheme}:a"
            ))
    });
    if !allowed_perm {
        return Err(format!("Unsupported site permission key '{perm}'"));
    }
    let normalized_decision = match decision.trim() {
        "allow" => "allow",
        "deny" => "deny",
        "ask" => "ask",
        other => {
            return Err(format!(
                "Invalid permission decision '{other}'; expected 'allow', 'deny', or 'ask'"
            ));
        }
    };
    Ok((perm.to_string(), normalized_decision))
}

/// Validates and persists a canonicalized site permission decision to both `StorageManager`
/// and the live `PermissionsStore`, returning an error on invalid origin/permission/decision.
pub(super) fn save_site_permission_in_stores_checked(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    origin: &str,
    permission: &str,
    decision: &str,
) -> Result<(), String> {
    let Some(canon_origin) = webview2_hooks::permissions::canonical_permission_origin(origin)
    else {
        return Err(format!("Invalid permission origin '{origin}'"));
    };
    let (norm_perm, norm_decision) = validate_site_permission_entry(permission, decision)?;
    storage.set_permission(
        canon_origin.clone(),
        norm_perm.clone(),
        norm_decision.to_string(),
    );
    if let Ok(mut map) = permissions_map.lock() {
        map.insert((canon_origin, norm_perm), norm_decision.to_string());
    }
    Ok(())
}

/// Persists a canonicalized site permission decision to both `StorageManager` and the live `PermissionsStore`.
pub(super) fn save_site_permission_in_stores(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    origin: &str,
    permission: &str,
    decision: &str,
) {
    let _ = save_site_permission_in_stores_checked(
        storage,
        permissions_map,
        origin,
        permission,
        decision,
    );
}

/// Handles `security:respond-permission-prompt` persistence and deferral completion using the
/// authoritative `(origin, permission, is_private)` captured at prompt creation time.
pub(crate) fn apply_permission_prompt_response_with<F>(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    request_id: &str,
    decision: &str,
    remember: bool,
    resolver: F,
) -> Value
where
    F: FnOnce(&str, bool) -> Option<webview2_hooks::ResolvedPermissionInfo>,
{
    let allow = decision.eq_ignore_ascii_case("allow");
    let normalized_decision = if allow {
        "allow"
    } else if decision.eq_ignore_ascii_case("ask") {
        "ask"
    } else {
        "deny"
    };
    let Some(info) = resolver(request_id, allow) else {
        return json!({
            "ok": false,
            "requestId": request_id,
            "error": "Invalid or expired permission request",
        });
    };
    let persisted = remember && !info.is_private;
    if persisted {
        save_site_permission_in_stores(
            storage,
            permissions_map,
            &info.origin,
            &info.permission,
            normalized_decision,
        );
    }
    json!({
        "ok": true,
        "requestId": request_id,
        "decision": normalized_decision,
        "remember": persisted,
    })
}

/// Handles `security:respond-permission-prompt` persistence and deferral completion.
pub(super) fn apply_permission_prompt_response(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    request_id: &str,
    decision: &str,
    remember: bool,
) -> Value {
    apply_permission_prompt_response_with(
        storage,
        permissions_map,
        request_id,
        decision,
        remember,
        complete_permission_deferral,
    )
}

/// Toggles a domain in `settings.shield.forgetful_domains`, syncs `ShieldEngine`, and persists settings.
pub(crate) fn toggle_forgetful_domain_and_persist(
    storage: &mut StorageManager,
    shield: &Arc<crate::app_runtime::SharedShield>,
    raw_domain: &str,
) -> (String, bool, aether_core::models::BrowserSettings) {
    let mut settings = storage.settings();
    let (domain, enabled) =
        toggle_forgetful_domain_in_list(&mut settings.shield.forgetful_domains, raw_domain);
    if !domain.is_empty() {
        if let Ok(mut sh) = shield.write() {
            let mut cfg = sh.config().clone();
            cfg.forgetful_domains = settings.shield.forgetful_domains.clone();
            sh.update_config(cfg);
        }
        let saved = storage.update_settings(settings);
        (domain, enabled, saved)
    } else {
        (domain, false, settings)
    }
}
