//! Live DOM / CDP Accessibility Tree extractor feeding `aether_pilot::SanitizedAxTree`
//! plus TOCTOU-checked `click` and `type` handle action scripts.
//!
//! # Security Trust Boundary (WebView2 Main-World `ExecuteScript`)
//! WebView2's `ICoreWebView2::ExecuteScript` executes inside the page's main JavaScript world
//! (not an isolated extension content-script world). Non-enumerable CSPRNG property keys and
//! closure-scoped helpers prevent namespace collisions and casual scraping, but a malicious
//! page running earlier in the same main world can hook JS prototypes/DOM APIs. Therefore,
//! every payload returned from `ExecuteScript` MUST be treated as untrusted input: all AX
//! prompt-injection filtering, `dom_node_hash` TOCTOU verification, visibility checks, and
//! action-tier policy enforcement are validated in trusted Rust (`aether-pilot`).

use super::super::AetherWebView;
#[cfg(target_os = "windows")]
use super::super::AsWebViewRef;
use aether_pilot::perception::{
    compute_dom_node_hash, AxRect, ColorRgb, NodeBinding, RawAxNode, SanitizeConfig,
    SanitizedAxTree,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
#[cfg(target_os = "windows")]
use webview2_com::ExecuteScriptCompletedHandler;
#[cfg(target_os = "windows")]
use windows::core::HSTRING;

const MAX_TAB_AX_NONCES: usize = 32;

/// Per-tab unpredictable ephemeral non-global property keys for each tab's AX handle `Map`.
/// Rotated on every `extract_ax_tree_async` call and bounded so keys are never shared across
/// tabs/origins or leaked process-wide.
static TAB_AX_STORE_NONCES: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn fresh_ephemeral_ax_nonce() -> String {
    let tok = aether_vault::generate_hex_token_256();
    format!("_{}", *tok)
}

/// Rotates and returns a fresh CSPRNG AX handle store key bound to `tab_id`.
pub(crate) fn rotate_tab_ax_nonce(tab_id: &str) -> String {
    let next = fresh_ephemeral_ax_nonce();
    if let Ok(mut map) = TAB_AX_STORE_NONCES.lock() {
        if !map.contains_key(tab_id) && map.len() >= MAX_TAB_AX_NONCES {
            if let Some(evict) = map.keys().next().cloned() {
                map.remove(&evict);
            }
        }
        map.insert(tab_id.to_string(), next.clone());
    }
    next
}

/// Returns the active CSPRNG AX handle store key for `tab_id`, if an extraction occurred.
pub(crate) fn get_tab_ax_nonce(tab_id: &str) -> String {
    if let Ok(map) = TAB_AX_STORE_NONCES.lock() {
        if let Some(existing) = map.get(tab_id) {
            return existing.clone();
        }
    }
    fresh_ephemeral_ax_nonce()
}

/// Removes any cached AX handle store nonce for `tab_id` on teardown.
pub(crate) fn clear_tab_ax_nonce(tab_id: &str) {
    if let Ok(mut map) = TAB_AX_STORE_NONCES.lock() {
        map.remove(tab_id);
    }
}

pub(super) fn ax_store_key_json_for(store_key: &str) -> String {
    serde_json::to_string(store_key).unwrap_or_else(|_| "\"\"".into())
}

/// Wire DTO returned by [`build_ax_tree_extract_script`] before converting into `aether_pilot::RawAxNode`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAxNodeDto {
    backend_node_id: u64,
    role: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    href: Option<String>,
    #[serde(default)]
    form_action: Option<String>,
    #[serde(default)]
    input_type: Option<String>,
    #[serde(default)]
    autocomplete: Option<String>,
    bounds: AxRect,
    #[serde(default)]
    display_none: bool,
    #[serde(default)]
    visibility_hidden: bool,
    #[serde(default = "default_opacity")]
    opacity: f32,
    #[serde(default)]
    aria_hidden: bool,
    #[serde(default)]
    foreground_rgb: Option<ColorRgb>,
    #[serde(default)]
    background_rgb: Option<ColorRgb>,
    #[serde(default)]
    is_interactive: bool,
    #[serde(default)]
    children: Vec<RawAxNodeDto>,
}

fn default_opacity() -> f32 {
    1.0
}

impl From<RawAxNodeDto> for RawAxNode {
    fn from(dto: RawAxNodeDto) -> Self {
        Self {
            backend_node_id: dto.backend_node_id,
            role: dto.role,
            name: dto.name,
            value: dto.value,
            href: dto.href,
            form_action: dto.form_action,
            input_type: dto.input_type,
            autocomplete: dto.autocomplete,
            bounds: dto.bounds,
            display_none: dto.display_none,
            visibility_hidden: dto.visibility_hidden,
            opacity: dto.opacity,
            aria_hidden: dto.aria_hidden,
            foreground_rgb: dto.foreground_rgb,
            background_rgb: dto.background_rgb,
            is_interactive: dto.is_interactive,
            children: dto.children.into_iter().map(Into::into).collect(),
        }
    }
}

/// Snapshot of a single live DOM node returned by [`build_verify_handle_script`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveHandleProbe {
    pub ok: bool,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub hit_matches: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    node: Option<RawAxNodeDto>,
}

mod scripts;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use scripts::{
    build_ax_tree_extract_script, build_click_handle_script, build_type_handle_script,
};
pub use scripts::{
    build_ax_tree_extract_script_with_key, build_click_handle_script_with_key,
    build_type_handle_script_with_key, build_verify_handle_script_with_key,
};

fn unwrap_exec_script_json(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" || trimmed == "undefined" {
        return Err("AX extractor returned empty or null result".to_string());
    }
    let val: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid AX extractor JSON: {e}"))?;
    if let Some(inner_str) = val.as_str() {
        serde_json::from_str(inner_str)
            .map_err(|e| format!("Invalid double-encoded AX extractor JSON: {e}"))
    } else {
        Ok(val)
    }
}

/// Parses raw JSON returned by WebView2 `ExecuteScript` into a prompt-injection-sanitized
/// [`SanitizedAxTree`] via [`SanitizedAxTree::from_raw`].
pub fn parse_ax_tree_json(raw: &str) -> Result<SanitizedAxTree, String> {
    parse_ax_tree_json_with_config(raw, &SanitizeConfig::default())
}

/// Parses raw JSON with explicit [`SanitizeConfig`] thresholds.
pub fn parse_ax_tree_json_with_config(
    raw: &str,
    config: &SanitizeConfig,
) -> Result<SanitizedAxTree, String> {
    let val = unwrap_exec_script_json(raw)?;
    let dtos: Vec<RawAxNodeDto> = if val.is_array() {
        serde_json::from_value(val).map_err(|e| format!("Malformed AX tree array: {e}"))?
    } else if val.is_object() {
        let single: RawAxNodeDto =
            serde_json::from_value(val).map_err(|e| format!("Malformed AX tree node: {e}"))?;
        vec![single]
    } else {
        return Err("AX extractor returned unexpected JSON type".to_string());
    };
    let raw_nodes: Vec<RawAxNode> = dtos.into_iter().map(Into::into).collect();
    Ok(SanitizedAxTree::from_raw(&raw_nodes, config))
}

/// Verifies a [`LiveHandleProbe`] JSON payload against `binding`'s `dom_node_hash` using
/// [`compute_dom_node_hash`] and [`SanitizedAxTree::verify_element_at_point`].
pub fn verify_live_node_against_binding(
    tree: &SanitizedAxTree,
    handle: &str,
    binding: &NodeBinding,
    tree_path: &str,
    live_probe_json: &str,
) -> Result<(), String> {
    let val = unwrap_exec_script_json(live_probe_json)?;
    let probe: LiveHandleProbe =
        serde_json::from_value(val).map_err(|e| format!("Invalid live probe payload: {e}"))?;
    if !probe.ok || !probe.connected {
        return Err(format!(
            "Target element handle '{handle}' is no longer connected ({})",
            probe.reason.unwrap_or_else(|| "detached".to_string())
        ));
    }
    if !probe.hit_matches {
        return Err(format!(
            "TOCTOU check failed: elementFromPoint no longer hits handle '{handle}'"
        ));
    }
    let Some(dto) = probe.node else {
        return Err(format!(
            "Missing live node descriptor for handle '{handle}'"
        ));
    };
    let live_raw: RawAxNode = dto.into();
    if live_raw.display_none
        || live_raw.visibility_hidden
        || live_raw.opacity < 0.05
        || live_raw.aria_hidden
    {
        return Err(format!(
            "TOCTOU check failed: handle '{handle}' is no longer visible (display_none={}, visibility_hidden={}, opacity={}, aria_hidden={})",
            live_raw.display_none, live_raw.visibility_hidden, live_raw.opacity, live_raw.aria_hidden
        ));
    }
    let live_hash = compute_dom_node_hash(&live_raw, tree_path);
    if !tree.verify_element_at_point(handle, live_raw.backend_node_id, &live_hash) {
        return Err(format!(
            "TOCTOU check failed: dom_node_hash changed for handle '{handle}' (expected backend_node_id={})",
            binding.backend_node_id
        ));
    }
    Ok(())
}

/// Runs [`build_ax_tree_extract_script_with_key`] inside a live WebView2 instance using a
/// caller-supplied per-tab ephemeral nonce key.
#[cfg(target_os = "windows")]
pub fn extract_ax_tree_async_with_key<W: super::super::AsWebViewRef + ?Sized, F>(
    webview: &W,
    max_nodes: usize,
    store_key: &str,
    on_done: F,
) where
    F: FnOnce(Result<SanitizedAxTree, String>) + Send + 'static,
{
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let script = build_ax_tree_extract_script_with_key(max_nodes, store_key);
    let script_h = HSTRING::from(script);
    // SAFETY: Executes the read-only AX tree extraction script on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(Err("WebView2 CoreWebView2 unavailable".to_string()));
            }
            return;
        };
        let cb_slot = std::sync::Arc::clone(&slot);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
            let res = if hr.is_ok() {
                parse_ax_tree_json(&raw)
            } else {
                Err(format!("ExecuteScript failed: {hr:?}"))
            };
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
            Ok(())
        }));
        if core.ExecuteScript(&script_h, &handler).is_err() {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(Err("ExecuteScript COM call failed".to_string()));
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn extract_ax_tree_async_with_key<W: super::super::AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _max_nodes: usize,
    _store_key: &str,
    on_done: F,
) where
    F: FnOnce(Result<SanitizedAxTree, String>) + Send + 'static,
{
    on_done(Err("AX extraction is only supported on Windows".to_string()));
}

/// Runs [`build_verify_handle_script_with_key`] inside a live WebView2 instance and verifies the
/// returned live DOM node against `binding`'s `dom_node_hash` before executing a handle action.
#[cfg(target_os = "windows")]
pub fn verify_handle_live_async_with_key<F>(
    wv: &AetherWebView,
    tree: SanitizedAxTree,
    handle: String,
    binding: NodeBinding,
    tree_path: String,
    store_key: &str,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let script = build_verify_handle_script_with_key(
        binding.backend_node_id,
        binding.center_x,
        binding.center_y,
        store_key,
    );
    let script_h = HSTRING::from(script);
    // SAFETY: Executes the read-only live handle TOCTOU probe script on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = wv.wv_core() else {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(Err("WebView2 CoreWebView2 unavailable".to_string()));
            }
            return;
        };
        let cb_slot = std::sync::Arc::clone(&slot);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
            let res = if hr.is_ok() {
                verify_live_node_against_binding(&tree, &handle, &binding, &tree_path, &raw)
            } else {
                Err(format!("ExecuteScript failed: {hr:?}"))
            };
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
            Ok(())
        }));
        if core.ExecuteScript(&script_h, &handler).is_err() {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(Err("ExecuteScript COM call failed".to_string()));
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn verify_handle_live_async_with_key<F>(
    _wv: &AetherWebView,
    _tree: SanitizedAxTree,
    _handle: String,
    _binding: NodeBinding,
    _tree_path: String,
    _store_key: &str,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    on_done(Err("Live AX verification unsupported on non-Windows".into()));
}

/// Immediately runs [`build_verify_handle_script_with_key`] and, ONLY if trusted Rust TOCTOU
/// verification succeeds, executes the prebuilt click/type action script on the same STA WebView2.
#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
pub fn verify_and_execute_handle_action_async<W, F>(
    webview: &W,
    tree: SanitizedAxTree,
    handle: String,
    binding: NodeBinding,
    tree_path: String,
    store_key: String,
    action_script: String,
    on_done: F,
) where
    W: super::super::AsWebViewRef + ?Sized,
    F: FnOnce(Result<String, (bool, String)>) + Send + 'static,
{
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let probe_script = build_verify_handle_script_with_key(
        binding.backend_node_id,
        binding.center_x,
        binding.center_y,
        &store_key,
    );
    let probe_h = HSTRING::from(probe_script);
    // SAFETY: Executes the TOCTOU probe and, upon verification success, the guarded action script
    // sequentially on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(Err((
                    false,
                    "WebView2 CoreWebView2 unavailable; cannot verify AX action result".to_string(),
                )));
            }
            return;
        };
        let core_for_action = core.clone();
        let cb_slot = std::sync::Arc::clone(&slot);
        let verify_handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
            let verify_res = if hr.is_ok() {
                verify_live_node_against_binding(&tree, &handle, &binding, &tree_path, &raw)
            } else {
                Err(format!("ExecuteScript TOCTOU probe failed: {hr:?}"))
            };
            if let Err(err) = verify_res {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(Err((true, err)));
                }
                return Ok(());
            }
            let action_h = HSTRING::from(action_script.as_str());
            let action_cb_slot = std::sync::Arc::clone(&cb_slot);
            let action_handler =
                ExecuteScriptCompletedHandler::create(Box::new(move |ahr, araw| {
                    let res = if ahr.is_ok() {
                        Ok(araw)
                    } else {
                        Err((false, format!("ExecuteScript action failed: {ahr:?}")))
                    };
                    if let Some(cb) = action_cb_slot.lock().ok().and_then(|mut g| g.take()) {
                        cb(res);
                    }
                    Ok(())
                }));
            if core_for_action
                .ExecuteScript(&action_h, &action_handler)
                .is_err()
            {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(Err((
                        false,
                        "ExecuteScript COM call failed; cannot verify AX action result".to_string(),
                    )));
                }
            }
            Ok(())
        }));
        if core.ExecuteScript(&probe_h, &verify_handler).is_err() {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(Err((
                    false,
                    "ExecuteScript TOCTOU probe COM call failed".to_string(),
                )));
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
#[allow(clippy::too_many_arguments)]
pub fn verify_and_execute_handle_action_async<W, F>(
    _webview: &W,
    _tree: SanitizedAxTree,
    _handle: String,
    _binding: NodeBinding,
    _tree_path: String,
    _store_key: String,
    _action_script: String,
    on_done: F,
) where
    W: super::super::AsWebViewRef + ?Sized,
    F: FnOnce(Result<String, (bool, String)>) + Send + 'static,
{
    on_done(Err((
        false,
        "AX action result verification requires the Windows WebView2 runtime".to_string(),
    )));
}
