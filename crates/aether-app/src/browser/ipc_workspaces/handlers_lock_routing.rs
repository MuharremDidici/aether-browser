//! Workspace routing rules, biometric lock/unlock, and locked-tab redaction IPC handlers.

use super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::helpers::redact_tabs_for_locked_workspaces;
use aether_core::models::{SpaceRoutingRule, Tab, Workspace};
use aether_core::space_router::{OAuthGuardConfig, SpaceRouteDecision, SpaceRouter};
use aether_tunnel::{WorkspaceRouteMode, WorkspaceRoutePolicy};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tao::window::{Window, WindowId};

pub(super) const BIOMETRIC_UNAVAILABLE_ERR: &str =
    "OS biometric verification is unavailable; configure Windows Hello or provide your Vault master password to unlock.";

const WIREGUARD_UNIMPLEMENTED_ERR: &str =
    "WireGuard workspace route mode is not implemented yet; choose direct, doh3-only, dpi-ech-bypass, tor, or custom-proxy.";

type BiometricUnlockKey = (Option<WindowId>, String);

static BIOMETRIC_UNLOCK_TIMESTAMPS: LazyLock<Mutex<HashMap<BiometricUnlockKey, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static BIOMETRIC_PROMPT_ACTIVE: AtomicBool = AtomicBool::new(false);

struct BiometricPromptGuard;

impl BiometricPromptGuard {
    fn enter() -> Self {
        BIOMETRIC_PROMPT_ACTIVE.store(true, Ordering::Release);
        Self
    }
}

impl Drop for BiometricPromptGuard {
    fn drop(&mut self) {
        BIOMETRIC_PROMPT_ACTIVE.store(false, Ordering::Release);
    }
}

#[cfg(target_os = "windows")]
fn is_foreground_window_same_process() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: Queries the current foreground window handle and its owning process ID.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut fg_pid: u32 = 0;
        let _ = GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        fg_pid != 0 && fg_pid == std::process::id()
    }
}

#[cfg(not(target_os = "windows"))]
fn is_foreground_window_same_process() -> bool {
    false
}

/// Returns `true` when a window-blur event must NOT auto-lock biometric workspaces:
/// either an OS biometric unlock prompt is currently active or focus moved to another
/// window owned by this same process (sibling Aether window / native file picker / CredUI).
pub(super) fn should_skip_blur_biometric_lock(
    prompt_active: bool,
    foreground_same_process: bool,
) -> bool {
    prompt_active || foreground_same_process
}

/// Verifies `password` against the on-disk encrypted Vault header/MAC WITHOUT unlocking
/// `live_vault`. Temporary decrypted state is immediately locked and zeroized before return,
/// while brute-force lockout checks and failed-attempt recording stay enforced on `live_vault`.
pub(super) fn verify_vault_master_password_without_unlocking(
    vault_file_path: &Path,
    live_vault: &mut aether_vault::PasswordVault,
    password: &str,
) -> Result<bool, String> {
    live_vault.check_lockout_now()?;
    let mut probe = aether_vault::PasswordVault::new(vault_file_path.to_path_buf());
    let res = probe.unlock(password);
    probe.lock();
    drop(probe);
    if matches!(res, Ok(false)) {
        live_vault.record_external_failed_attempt();
    }
    res
}

pub(super) fn validate_workspace_route_mode(raw: &str) -> Result<WorkspaceRouteMode, String> {
    let trimmed = raw.trim();
    let Some(mode) = WorkspaceRouteMode::parse_str(trimmed) else {
        return Err(format!("Invalid workspace routeMode: '{trimmed}'"));
    };
    if mode == WorkspaceRouteMode::WireGuard {
        return Err(WIREGUARD_UNIMPLEMENTED_ERR.to_string());
    }
    Ok(mode)
}

pub(super) fn parse_optional_route_mode_patch(
    patch: &Value,
) -> Result<Option<WorkspaceRouteMode>, String> {
    let Some(route_val) = patch.get("routeMode") else {
        return Ok(None);
    };
    if route_val.is_null() {
        return Ok(None);
    }
    let Some(raw_mode) = route_val.as_str() else {
        return Err("Invalid routeMode: expected string".to_string());
    };
    let trimmed = raw_mode.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    validate_workspace_route_mode(trimmed).map(Some)
}

pub(super) fn record_biometric_unlocked_at(window_id: Option<WindowId>, ws_id: &str, now: Instant) {
    if let Ok(mut map) = BIOMETRIC_UNLOCK_TIMESTAMPS.lock() {
        map.insert((window_id, ws_id.to_string()), now);
    }
}

pub(super) fn clear_biometric_unlock_time(ws_id: &str) {
    if let Ok(mut map) = BIOMETRIC_UNLOCK_TIMESTAMPS.lock() {
        map.retain(|(_, id), _| id != ws_id);
    }
}

/// Evaluates workspaces eligible for biometric auto-lock at monotonic `now`, seeding missing
/// timers lazily so unlocked workspaces restored from disk start counting from first observation.
pub(super) fn collect_auto_lock_due_workspaces(
    window_id: Option<WindowId>,
    workspaces: &[Workspace],
    unlock_times: &mut HashMap<BiometricUnlockKey, Instant>,
    now: Instant,
) -> Vec<String> {
    let mut due = Vec::new();
    for ws in workspaces {
        let key = (window_id, ws.id.clone());
        if ws.locked_by_biometric || ws.biometric_auto_lock_minutes == 0 {
            unlock_times.remove(&key);
            continue;
        }
        let limit =
            Duration::from_secs(u64::from(ws.biometric_auto_lock_minutes).saturating_mul(60));
        let last = *unlock_times.entry(key).or_insert(now);
        if now.saturating_duration_since(last) >= limit {
            due.push(ws.id.clone());
        }
    }
    due
}

/// Evaluates whether biometric verification may be bypassed for automated tests.
/// Non-test builds MUST always pass `is_test_build = false` (and additionally gate at compile time).
pub(super) fn parse_bypass_for_test(obj: Option<&Map<String, Value>>, is_test_build: bool) -> bool {
    if !is_test_build {
        return false;
    }
    obj.and_then(|o| o.get("bypassForTest").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

/// Resolves a `BiometricOutcome` into an unlock outcome label or fail-closed error.
/// On `Unavailable`, unlocks ONLY when a non-empty `master_password` is provided and
/// `verify_vault_password` succeeds (`Ok(true)`).
pub(super) fn resolve_workspace_unlock_outcome<F>(
    outcome: aether_platform::BiometricOutcome,
    master_password: Option<&str>,
    verify_vault_password: F,
) -> Result<&'static str, String>
where
    F: FnOnce(&str) -> Result<bool, String>,
{
    match outcome {
        aether_platform::BiometricOutcome::Verified => Ok("verified"),
        aether_platform::BiometricOutcome::Unavailable => {
            let Some(pw) = master_password.filter(|s| !s.is_empty()) else {
                return Err(BIOMETRIC_UNAVAILABLE_ERR.to_string());
            };
            match verify_vault_password(pw) {
                Ok(true) => Ok("vault-password-fallback"),
                Ok(false) => {
                    Err("Invalid Vault master password; workspace remains locked.".to_string())
                }
                Err(err) => Err(format!("Vault master password verification failed: {err}")),
            }
        }
        aether_platform::BiometricOutcome::Cancelled => {
            Err("Biometric unlock canceled by user".to_string())
        }
        aether_platform::BiometricOutcome::Failed(msg) => Err(msg),
        aether_platform::BiometricOutcome::LockedOut => {
            Err("Biometric authentication temporarily locked out".to_string())
        }
    }
}

impl BrowserEngine {
    pub(super) fn apply_workspace_route_mode_to_tunnel(
        &self,
        ws_id: &str,
        mode: WorkspaceRouteMode,
    ) -> Result<(), String> {
        let Some(ref tunnel) = self.tunnel else {
            if mode == WorkspaceRouteMode::Direct {
                return Ok(());
            }
            return Err(format!(
                "Cannot apply workspace routeMode '{}': Aether Tunnel subsystem is unavailable",
                mode.as_str()
            ));
        };
        if mode == WorkspaceRouteMode::Direct {
            let _ = tunnel.remove_workspace_lane(ws_id);
            return Ok(());
        }
        let custom_proxy_url = {
            let storage = self.storage_lock();
            let raw = storage.settings_ref().tunnel.custom_proxy_url.trim();
            (!raw.is_empty()).then(|| raw.to_string())
        };
        let mut policy = WorkspaceRoutePolicy::new(ws_id, mode)?;
        if mode == WorkspaceRouteMode::CustomProxy {
            policy.custom_proxy_url = custom_proxy_url;
        }
        tunnel.set_workspace_lane(policy).map(|_| ())
    }

    pub(super) fn handle_workspace_unlock_deferred(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        if msg.channel != "workspace:unlock" {
            return None;
        }
        let obj = msg.args.first().and_then(|v| v.as_object());
        let ws_id = msg
            .args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.tab_state.active_workspace_id)
            .to_string();
        if !self.tab_state.workspaces.iter().any(|w| w.id == ws_id) {
            return Some(IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Workspace not found: {ws_id}")),
            ));
        }
        let reason = obj
            .and_then(|o| o.get("reason").and_then(|v| v.as_str()))
            .unwrap_or("Unlock Aether Space")
            .to_string();
        let bypass_for_test = {
            #[cfg(test)]
            {
                parse_bypass_for_test(obj, true)
            }
            #[cfg(not(test))]
            {
                let _ = parse_bypass_for_test(obj, false);
                false
            }
        };
        if bypass_for_test {
            let res = self.finish_workspace_unlock(&ws_id, Ok("verified".to_string()), window);
            return Some(match res {
                Ok(val) => IpcReply::Immediate(msg.id.clone(), true, val),
                Err(err) => IpcReply::Immediate(msg.id.clone(), false, json!(err)),
            });
        }
        let master_password = obj
            .and_then(|o| o.get("masterPassword").and_then(|v| v.as_str()))
            .map(|s| aether_vault::Zeroizing::new(s.to_string()));
        let vault_path = self.runtime.data_dir.join("vault.enc.json");
        let vault_arc = std::sync::Arc::clone(&self.runtime.vault);
        let ipc_id = msg.id.clone();
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new()
            .name("aether-ws-unlock".into())
            .spawn(move || {
                let outcome = {
                    let _prompt_guard = BiometricPromptGuard::enter();
                    match crate::vault_hello::request_os_verification(&reason) {
                        crate::vault_hello::HelloVerificationOutcome::Verified => {
                            aether_platform::BiometricOutcome::Verified
                        }
                        crate::vault_hello::HelloVerificationOutcome::Canceled => {
                            aether_platform::BiometricOutcome::Cancelled
                        }
                        crate::vault_hello::HelloVerificationOutcome::AuthError => {
                            aether_platform::BiometricOutcome::Failed(
                                "Biometric verification failed".to_string(),
                            )
                        }
                        crate::vault_hello::HelloVerificationOutcome::Unavailable => {
                            aether_platform::BiometricOutcome::Unavailable
                        }
                    }
                };
                let pw_ref = master_password.as_ref().map(|z| z.as_str());
                let resolution =
                    resolve_workspace_unlock_outcome(outcome, pw_ref, |pw| {
                        let mut live_vault =
                            vault_arc.lock().unwrap_or_else(|e| e.into_inner());
                        verify_vault_master_password_without_unlocking(
                            &vault_path,
                            &mut live_vault,
                            pw,
                        )
                    });
                drop(master_password);
                let _ = proxy.send_event(crate::events::UserEvent::WorkspaceUnlockCompleted {
                    ipc_id,
                    workspace_id: ws_id,
                    result: resolution.map(str::to_string),
                });
            });
        if spawned.is_ok() {
            Some(IpcReply::Deferred)
        } else {
            Some(IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!("Failed to spawn biometric unlock worker thread"),
            ))
        }
    }

    pub(crate) fn finish_workspace_unlock(
        &mut self,
        ws_id: &str,
        resolution: Result<String, String>,
        window: &tao::window::Window,
    ) -> Result<Value, String> {
        let outcome_label = resolution?;
        let Some(ws) = self.tab_state.workspaces.iter_mut().find(|w| w.id == ws_id) else {
            return Err(format!("Workspace not found: {ws_id}"));
        };
        ws.locked_by_biometric = false;
        record_biometric_unlocked_at(self.window_id, ws_id, Instant::now());
        let updated = ws.clone();
        if let Err(err) = self
            .storage_lock()
            .save_workspaces(self.tab_state.workspaces.clone())
        {
            eprintln!("[aether-workspaces] warning: failed to persist workspaces: {err}");
        }
        self.layout_webviews(window);
        self.emit_and_broadcast_workspaces_updated(None);
        self.emit_tabs_now();
        Ok(json!({
            "ok": true,
            "workspace": updated,
            "outcome": outcome_label,
        }))
    }

    pub(super) fn handle_ipc_workspaces_lock_routing(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &tao::window::Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "workspace:set-routing-rules" => {
                let obj = args
                    .first()
                    .and_then(|v| v.as_object())
                    .ok_or_else(|| "Expected { workspaceId, rules } payload".to_string());
                match obj {
                    Err(e) => Err(e),
                    Ok(obj) => {
                        let ws_id = obj
                            .get("workspaceId")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(self.tab_state.active_workspace_id.as_str())
                            .to_string();
                        let rules_val = obj.get("rules").cloned().unwrap_or_else(|| json!([]));
                        let rules: Vec<SpaceRoutingRule> = match serde_json::from_value(rules_val) {
                            Ok(r) => r,
                            Err(e) => {
                                return Some(Err(format!("Invalid SpaceRoutingRule list: {e}")))
                            }
                        };
                        let route_mode = match obj
                            .get("routeMode")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            Some(raw_mode) => match validate_workspace_route_mode(raw_mode) {
                                Ok(m) => Some(m),
                                Err(e) => return Some(Err(e)),
                            },
                            None => None,
                        };
                        if !self.tab_state.workspaces.iter().any(|w| w.id == ws_id) {
                            return Some(Err(format!("Workspace not found: {ws_id}")));
                        }
                        if let Some(mode) = route_mode {
                            if let Err(e) = self.apply_workspace_route_mode_to_tunnel(&ws_id, mode)
                            {
                                return Some(Err(e));
                            }
                        }
                        let Some(ws) = self.tab_state.workspaces.iter_mut().find(|w| w.id == ws_id)
                        else {
                            return Some(Err(format!("Workspace not found: {ws_id}")));
                        };
                        ws.routing_rules = rules;
                        if let Some(mode) = route_mode {
                            ws.route_mode = mode.as_str().to_string();
                        }
                        let updated = ws.clone();
                        if let Err(err) = self
                            .storage_lock()
                            .save_workspaces(self.tab_state.workspaces.clone())
                        {
                            eprintln!(
                                "[aether-workspaces] warning: failed to persist workspaces: {err}"
                            );
                        }
                        if route_mode.is_some() {
                            let (mode, port) = self.current_tunnel_mode_and_port();
                            self.set_effective_proxy_port(port);
                            self.runtime.sync_translator_proxy();
                            self.reconcile_tunnel_tab_migration(mode, port, window);
                        }
                        self.emit_and_broadcast_workspaces_updated(None);
                        Ok(json!(updated))
                    }
                }
            }
            "workspace:test-route" => {
                let obj = args.first().and_then(|v| v.as_object());
                let url = obj
                    .and_then(|o| o.get("url").and_then(|v| v.as_str()))
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                let current_ws = obj
                    .and_then(|o| o.get("currentWorkspaceId").and_then(|v| v.as_str()))
                    .unwrap_or(&self.tab_state.active_workspace_id);
                let opener_tab_id = obj.and_then(|o| o.get("openerTabId").and_then(|v| v.as_str()));
                let decision = self.evaluate_space_route_for_url(&url, current_ws, opener_tab_id);
                Ok(json!(decision))
            }
            "workspace:lock" => {
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&self.tab_state.active_workspace_id)
                    .to_string();
                let Some(ws) = self.tab_state.workspaces.iter_mut().find(|w| w.id == ws_id) else {
                    return Some(Err(format!("Workspace not found: {ws_id}")));
                };
                ws.locked_by_biometric = true;
                clear_biometric_unlock_time(&ws_id);
                let updated = ws.clone();
                if let Err(err) = self
                    .storage_lock()
                    .save_workspaces(self.tab_state.workspaces.clone())
                {
                    eprintln!("[aether-workspaces] warning: failed to persist workspaces: {err}");
                }
                self.layout_webviews(window);
                self.emit_and_broadcast_workspaces_updated(None);
                self.emit_tabs_now();
                Ok(json!({ "ok": true, "workspace": updated }))
            }
            "workspace:unlock" => {
                // Synchronous fallback only reachable in direct unit tests calling
                // `handle_ipc_workspaces_lock_routing` without `handle_ipc_workspaces_deferred`.
                let obj = args.first().and_then(|v| v.as_object());
                let ws_id = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&self.tab_state.active_workspace_id)
                    .to_string();
                let bypass_for_test = {
                    #[cfg(test)]
                    {
                        parse_bypass_for_test(obj, true)
                    }
                    #[cfg(not(test))]
                    {
                        let _ = parse_bypass_for_test(obj, false);
                        false
                    }
                };
                if bypass_for_test {
                    self.finish_workspace_unlock(&ws_id, Ok("verified".to_string()), window)
                } else {
                    Err("workspace:unlock must run via deferred background worker".to_string())
                }
            }
            _ => return None,
        };
        Some(res)
    }

    pub fn on_window_focus_biometric_touch(&self) {
        let active_id = self.tab_state.active_workspace_id.as_str();
        if self.tab_state.workspaces.iter().any(|w| {
            w.id == active_id && !w.locked_by_biometric && w.biometric_auto_lock_minutes > 0
        }) {
            record_biometric_unlocked_at(self.window_id, active_id, Instant::now());
        }
    }

    pub fn on_window_blur_biometric_lock(&mut self, window: &tao::window::Window) {
        if should_skip_blur_biometric_lock(
            BIOMETRIC_PROMPT_ACTIVE.load(Ordering::Acquire),
            is_foreground_window_same_process(),
        ) {
            return;
        }
        let mut locked_any = false;
        for ws in &mut self.tab_state.workspaces {
            if ws.biometric_lock_on_blur && !ws.locked_by_biometric {
                ws.locked_by_biometric = true;
                clear_biometric_unlock_time(&ws.id);
                locked_any = true;
            }
        }
        if locked_any {
            if let Err(err) = self
                .storage_lock()
                .save_workspaces(self.tab_state.workspaces.clone())
            {
                eprintln!("[aether-workspaces] warning: failed to persist workspaces: {err}");
            }
            self.layout_webviews(window);
            self.emit_and_broadcast_workspaces_updated(None);
            self.emit_tabs_now();
        }
    }

    pub fn check_biometric_auto_lock(&mut self, window: &tao::window::Window) {
        let now = Instant::now();
        let due = {
            let Ok(mut map) = BIOMETRIC_UNLOCK_TIMESTAMPS.lock() else {
                return;
            };
            collect_auto_lock_due_workspaces(
                self.window_id,
                &self.tab_state.workspaces,
                &mut map,
                now,
            )
        };
        if due.is_empty() {
            return;
        }
        let mut locked_any = false;
        for ws in &mut self.tab_state.workspaces {
            if due.iter().any(|id| id == &ws.id) && !ws.locked_by_biometric {
                ws.locked_by_biometric = true;
                clear_biometric_unlock_time(&ws.id);
                locked_any = true;
            }
        }
        if locked_any {
            if let Err(err) = self
                .storage_lock()
                .save_workspaces(self.tab_state.workspaces.clone())
            {
                eprintln!("[aether-workspaces] warning: failed to persist workspaces: {err}");
            }
            self.layout_webviews(window);
            self.emit_and_broadcast_workspaces_updated(None);
            self.emit_tabs_now();
        }
    }

    pub(in crate::browser) fn locked_workspace_ids(&self) -> HashSet<&str> {
        self.tab_state
            .workspaces
            .iter()
            .filter(|w| w.locked_by_biometric)
            .map(|w| w.id.as_str())
            .collect()
    }

    /// Returns a cloned copy of `self.tabs` with sensitive metadata strictly redacted
    /// (title, URL, favicon, thumbnail) for any tab residing in a biometrically locked workspace.
    pub(in crate::browser) fn redacted_tabs_for_ipc(&self) -> Vec<Tab> {
        let locked = self.locked_workspace_ids();
        redact_tabs_for_locked_workspaces(&self.tabs, &locked)
    }

    pub(in crate::browser) fn evaluate_space_route_for_url(
        &self,
        url: &str,
        current_ws_id: &str,
        opener_tab_id: Option<&str>,
    ) -> SpaceRouteDecision {
        let all_rules: Vec<SpaceRoutingRule> = self
            .tab_state
            .workspaces
            .iter()
            .flat_map(|w| w.routing_rules.iter().cloned())
            .collect();
        SpaceRouter::evaluate(
            url,
            current_ws_id,
            opener_tab_id,
            &all_rules,
            &OAuthGuardConfig::default(),
        )
    }
}
