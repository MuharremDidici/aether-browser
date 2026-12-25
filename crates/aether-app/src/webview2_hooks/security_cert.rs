use crate::events::UserEvent;
use aether_core::models::CertificateSummary;
use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;

const MAX_TEMP_CERT_BYPASSES: usize = 64;
const TEMP_CERT_BYPASS_TTL: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
struct BoundedCertBypassSet {
    entries: HashMap<(String, String, String), Instant>,
    order: VecDeque<(String, String, String)>,
    clear_epoch: u64,
}

impl BoundedCertBypassSet {
    fn prune_expired(&mut self, now: Instant) -> bool {
        let before = self.entries.len();
        self.entries.retain(|_, &mut expires_at| expires_at > now);
        self.order.retain(|k| self.entries.contains_key(k));
        let expired_any = self.entries.len() < before;
        if expired_any {
            self.clear_epoch = self.clear_epoch.wrapping_add(1);
        }
        expired_any
    }

    fn insert_at(&mut self, key: (String, String, String), now: Instant) {
        self.prune_expired(now);
        let expires_at = now + TEMP_CERT_BYPASS_TTL;
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = expires_at;
            return;
        }
        while self.entries.len() >= MAX_TEMP_CERT_BYPASSES {
            let Some(oldest) = self.order.pop_front() else {
                self.entries.clear();
                break;
            };
            self.entries.remove(&oldest);
            self.clear_epoch = self.clear_epoch.wrapping_add(1);
        }
        self.entries.insert(key.clone(), expires_at);
        self.order.push_back(key);
    }

    fn expiry_at(&mut self, key: &(String, String, String), now: Instant) -> Option<Instant> {
        match self.entries.get(key).copied() {
            Some(expires_at) if expires_at > now => Some(expires_at),
            Some(_) => {
                self.entries.remove(key);
                self.order.retain(|k| k != key);
                self.clear_epoch = self.clear_epoch.wrapping_add(1);
                None
            }
            None => None,
        }
    }

    fn retain_scope(&mut self, scope: &str) {
        let before = self.entries.len();
        self.entries.retain(|(s, _, _), _| s != scope);
        self.order.retain(|(s, _, _)| s != scope);
        if self.entries.len() < before {
            self.clear_epoch = self.clear_epoch.wrapping_add(1);
        }
    }

    fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.clear_epoch = self.clear_epoch.wrapping_add(1);
        }
        self.entries.clear();
        self.order.clear();
    }
}

pub(crate) fn normalize_cert_fingerprint(raw: &str) -> Option<String> {
    let hex: String = raw
        .trim()
        .chars()
        .filter(|&c| c != ':' && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

static TEMP_CERT_BYPASSES: LazyLock<Mutex<BoundedCertBypassSet>> =
    LazyLock::new(|| Mutex::new(BoundedCertBypassSet::default()));
static TAB_CERT_SCOPES: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static LAST_SWEPT_EPOCH: AtomicU64 = AtomicU64::new(0);

fn normalize_cert_scope(scope: &str) -> String {
    let trimmed = scope.trim();
    if trimmed.is_empty() {
        "default".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn cert_scope_for_tab(is_private: bool, partition: &str) -> String {
    if is_private {
        "private".to_string()
    } else {
        let p = partition.trim();
        if p.is_empty() {
            "default".to_string()
        } else {
            format!("ws:{p}")
        }
    }
}

pub fn set_tab_cert_scope(tab_id: &str, scope: &str) {
    if let Ok(mut guard) = TAB_CERT_SCOPES.lock() {
        guard.insert(tab_id.to_string(), normalize_cert_scope(scope));
    }
}

pub fn clear_tab_cert_scope(tab_id: &str) {
    if let Ok(mut guard) = TAB_CERT_SCOPES.lock() {
        guard.remove(tab_id);
    }
}

pub(crate) fn canonical_cert_origin(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    Some(if host.contains(':') {
        format!("https://[{host}]:{port}")
    } else {
        format!("https://{host}:{port}")
    })
}

/// Temporarily allows TLS certificate errors for `(scope, origin, cert_sha256_fingerprint)` with TTL.
pub fn allow_temp_cert_bypass_scoped(scope: &str, raw_url: &str, cert_fingerprint: &str) -> bool {
    allow_temp_cert_bypass_scoped_at(scope, raw_url, cert_fingerprint, Instant::now())
}

pub(crate) fn allow_temp_cert_bypass_scoped_at(
    scope: &str,
    raw_url: &str,
    cert_fingerprint: &str,
    now: Instant,
) -> bool {
    let Some(origin) = canonical_cert_origin(raw_url) else {
        return false;
    };
    let Some(fp) = normalize_cert_fingerprint(cert_fingerprint) else {
        return false;
    };
    let key = (normalize_cert_scope(scope), origin, fp);
    let Ok(mut guard) = TEMP_CERT_BYPASSES.lock() else {
        return false;
    };
    guard.insert_at(key, now);
    true
}

pub(crate) fn should_clear_cached_cert_actions(
    earliest_allowed_expiry: Option<Instant>,
    local_clear_epoch: u64,
    global_clear_epoch: u64,
    now: Instant,
) -> bool {
    local_clear_epoch != global_clear_epoch
        || earliest_allowed_expiry.is_some_and(|exp| now >= exp)
}

pub(crate) fn temp_cert_bypass_expiry_scoped_at(
    scope: &str,
    raw_url: &str,
    cert_fingerprint: &str,
    now: Instant,
) -> Option<Instant> {
    let origin = canonical_cert_origin(raw_url)?;
    let fp = normalize_cert_fingerprint(cert_fingerprint)?;
    let key = (normalize_cert_scope(scope), origin, fp);
    TEMP_CERT_BYPASSES
        .lock()
        .ok()
        .and_then(|mut g| g.expiry_at(&key, now))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn prune_expired_and_epoch_at(now: Instant) -> u64 {
    TEMP_CERT_BYPASSES
        .lock()
        .map(|mut g| {
            let _ = g.prune_expired(now);
            g.clear_epoch
        })
        .unwrap_or(0)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn should_clear_on_attach(initial_epoch: u64) -> bool {
    initial_epoch > 0
}

pub(crate) fn sweep_expired_cert_bypass_epoch_at(now: Instant) -> Option<u64> {
    let mut guard = TEMP_CERT_BYPASSES.lock().ok()?;
    let expired_any = guard.prune_expired(now);
    let epoch = guard.clear_epoch;
    let prev = LAST_SWEPT_EPOCH.load(Ordering::Acquire);
    if !expired_any && epoch == prev {
        return None;
    }
    LAST_SWEPT_EPOCH.store(epoch, Ordering::Release);
    (epoch != prev).then_some(epoch)
}

/// Prunes expired temporary TLS certificate bypasses and returns `Some(new_epoch)` whenever
/// at least one entry expired or an explicit scope/global clear advanced `clear_epoch`
/// since the previous sweep.
pub fn sweep_expired_cert_bypass_epoch() -> Option<u64> {
    sweep_expired_cert_bypass_epoch_at(Instant::now())
}

/// Sweeps expired or explicitly cleared temporary TLS certificate bypasses and clears cached
/// `ALWAYS_ALLOW` server certificate error actions on every supplied live WebView2 controller.
/// Returns `true` when controllers were swept.
///
/// Exposed for callers that hold live WebView2 controllers directly (`user_event_ops.rs`
/// currently pairs `sweep_expired_cert_bypass_epoch()` with `clear_expired_cert_error_actions()`).
#[allow(dead_code)]
pub fn sweep_expired_cert_bypasses<'a, W: super::AsWebViewRef + 'a>(
    webviews: impl IntoIterator<Item = &'a W>,
) -> bool {
    if sweep_expired_cert_bypass_epoch().is_none() {
        return false;
    }
    for wv in webviews {
        clear_server_certificate_error_actions(wv);
    }
    true
}

/// Checks whether a temporary TLS certificate bypass is active for `(scope, raw_url, cert_fingerprint)`.
#[cfg(test)]
pub fn is_temp_cert_bypass_allowed_scoped(
    scope: &str,
    raw_url: &str,
    cert_fingerprint: &str,
) -> bool {
    is_temp_cert_bypass_allowed_scoped_at(scope, raw_url, cert_fingerprint, Instant::now())
}

#[cfg(test)]
pub(crate) fn is_temp_cert_bypass_allowed_scoped_at(
    scope: &str,
    raw_url: &str,
    cert_fingerprint: &str,
    now: Instant,
) -> bool {
    temp_cert_bypass_expiry_scoped_at(scope, raw_url, cert_fingerprint, now).is_some()
}

/// Clears all temporary TLS certificate bypasses recorded for `scope`.
pub fn clear_temp_cert_bypasses_for_scope(scope: &str) {
    let norm = normalize_cert_scope(scope);
    if let Ok(mut guard) = TEMP_CERT_BYPASSES.lock() {
        guard.retain_scope(&norm);
    }
}

/// Clears all temporary TLS certificate bypasses across all scopes.
pub fn clear_all_temp_cert_bypasses() {
    if let Ok(mut guard) = TEMP_CERT_BYPASSES.lock() {
        guard.clear();
    }
}

/// Clears WebView2's internal `ALWAYS_ALLOW` server certificate error actions on a live WebView.
#[cfg(target_os = "windows")]
pub fn clear_server_certificate_error_actions<W: super::AsWebViewRef + ?Sized>(webview: &W) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_14;
    use windows::core::Interface;

    // SAFETY: Clears cached TLS certificate actions on a live `ICoreWebView2_14` on the UI STA thread.
    unsafe {
        if let Some(core) = webview.wv_core() {
            if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
                let _ = core14.ClearServerCertificateErrorActions(None);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn clear_server_certificate_error_actions<W: super::AsWebViewRef + ?Sized>(_webview: &W) {}

/// Clears WebView2's cached `ALWAYS_ALLOW` server certificate error actions on a `TabWebView`.
pub fn clear_server_cert_error_actions_on_webview(wv: &crate::browser::TabWebView) {
    clear_server_certificate_error_actions(wv);
}

/// Validates that a CDP `Security.visibleSecurityStateChanged` event matches the WebView's
/// current HTTPS `sender.Source()` origin and is not stale relative to `current_top_url`.
pub(crate) fn should_accept_cdp_security_event(
    sender_source: &str,
    current_top_url: &str,
) -> Option<String> {
    let sender_origin = canonical_cert_origin(sender_source)?;
    let top_trimmed = current_top_url.trim();
    if !top_trimmed.is_empty() && !top_trimmed.eq_ignore_ascii_case("about:blank") {
        let top_origin = canonical_cert_origin(top_trimmed)?;
        if top_origin != sender_origin {
            return None;
        }
    }
    Some(sender_source.to_string())
}

/// Returns `true` when `NavigationCompleted` reported `COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN` (`0`)
/// solely because the server returned an HTTP 4xx/5xx page (e.g. Cloudflare 403 challenge or 404).
/// In that case WebView2 should display the real HTTP response instead of `aether://error`.
pub(crate) fn should_suppress_error_page_for_http_response(
    status_raw: i32,
    http_status: i32,
) -> bool {
    status_raw == 0 && http_status >= 400
}

/// Maps a `COREWEBVIEW2_WEB_ERROR_STATUS` raw integer to `(kind, code)` for `aether://error`,
/// returning `None` for benign cancellations/aborts during rapid redirects.
pub(crate) fn map_web_error_status_code(status_raw: i32) -> Option<(&'static str, &'static str)> {
    match status_raw {
        9 | 14 => None, // CONNECTION_ABORTED | OPERATION_CANCELED
        1 => Some(("cert", "ERR_CERT_COMMON_NAME_INVALID")),
        2 => Some(("cert", "ERR_CERT_DATE_INVALID")),
        3 => Some(("cert", "ERR_BAD_SSL_CLIENT_AUTH_CERT")),
        4 => Some(("cert", "ERR_CERT_REVOKED")),
        5 => Some(("cert", "ERR_CERT_INVALID")),
        6 => Some(("offline", "ERR_ADDRESS_UNREACHABLE")),
        7 => Some(("offline", "ERR_TIMED_OUT")),
        8 => Some(("generic", "ERR_INVALID_HTTP_RESPONSE")),
        10 => Some(("offline", "ERR_CONNECTION_RESET")),
        11 => Some(("offline", "ERR_INTERNET_DISCONNECTED")),
        12 => Some(("offline", "ERR_CONNECTION_FAILED")),
        13 => Some(("dns", "ERR_NAME_NOT_RESOLVED")),
        15 => Some(("generic", "ERR_TOO_MANY_REDIRECTS")),
        16 => Some(("generic", "ERR_UNEXPECTED")),
        17 => Some(("generic", "ERR_AUTH_REQUIRED")),
        18 => Some(("generic", "ERR_PROXY_AUTH_REQUIRED")),
        _ => Some(("generic", "ERR_FAILED")),
    }
}

/// Computes an uppercase colon-separated SHA-256 fingerprint from DER bytes.
pub(crate) fn sha256_colon_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 3);
    for (idx, b) in digest.iter().enumerate() {
        if idx > 0 {
            out.push(':');
        }
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

/// Extracts DER certificate bytes from a PEM-encoded certificate block.
pub(crate) fn decode_pem_der_bytes(pem: &str) -> Option<Vec<u8>> {
    let mut body = String::new();
    let mut inside = false;
    for line in pem.lines() {
        let t = line.trim();
        if t.starts_with("-----BEGIN CERTIFICATE-----") {
            inside = true;
            continue;
        }
        if t.starts_with("-----END CERTIFICATE-----") {
            break;
        }
        if inside {
            body.push_str(t);
        }
    }
    if body.is_empty() {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(body).ok()
}

/// Parses a CDP `Security.visibleSecurityStateChanged` event payload into `CertificateSummary`.
pub(crate) fn parse_cdp_visible_security_state(json_raw: &str) -> Option<CertificateSummary> {
    let root: Value = serde_json::from_str(json_raw).ok()?;
    let vis = root.get("visibleSecurityState")?;
    let sec_state = vis
        .get("securityState")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cert_state = vis.get("certificateSecurityState")?;
    let subject_name = cert_state
        .get("subjectName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let issuer_name = cert_state
        .get("issuer")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if subject_name.is_empty() && issuer_name.is_empty() {
        return None;
    }
    let valid_start = cert_state
        .get("validFrom")
        .and_then(|v| v.as_f64())
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0);
    let valid_expiry = cert_state
        .get("validTo")
        .and_then(|v| v.as_f64())
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0);
    let protocol = cert_state
        .get("protocol")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from);
    let fingerprint = cert_state
        .get("certificate")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok())
        .map(|der| sha256_colon_hex(&der))
        .unwrap_or_default();

    let is_verified = sec_state == "secure";
    let cert_error = if !is_verified && (sec_state == "insecure" || sec_state == "insecure-broken")
    {
        Some("TLS certificate verification warning".to_string())
    } else {
        None
    };

    Some(CertificateSummary {
        subject_name,
        issuer_name,
        valid_start,
        valid_expiry,
        fingerprint,
        protocol,
        is_verified,
        cert_error,
    })
}

/// Attaches TLS certificate error and CDP security-state handlers to a tab WebView2.
///
/// # Safety
/// Caller must invoke on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
#[cfg(target_os = "windows")]
pub(super) unsafe fn attach_certificate_handlers(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    tab_id: &str,
    current_top_url: Arc<Mutex<String>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_14, COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW,
        COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL, COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
    };
    use webview2_com::{
        take_pwstr, DevToolsProtocolEventReceivedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler, ServerCertificateErrorDetectedEventHandler,
    };
    use windows::core::{w, Interface, PWSTR};

    if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
        let initial_epoch = prune_expired_and_epoch_at(Instant::now());
        if should_clear_on_attach(initial_epoch) {
            let _ = core14.ClearServerCertificateErrorActions(None);
        }
        let local_clear_epoch = Arc::new(AtomicU64::new(initial_epoch));
        let earliest_allowed_expiry: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));

        let sync_clear_expired =
            |c14: &ICoreWebView2_14,
             local_epoch: &AtomicU64,
             earliest_exp: &Mutex<Option<Instant>>| {
                let now = Instant::now();
                let global_epoch = prune_expired_and_epoch_at(now);
                let prev_local = local_epoch.load(Ordering::Acquire);
                let exp_opt = earliest_exp.lock().ok().and_then(|g| *g);
                if should_clear_cached_cert_actions(exp_opt, prev_local, global_epoch, now) {
                    let _ = c14.ClearServerCertificateErrorActions(None);
                    local_epoch.store(global_epoch, Ordering::Release);
                    if let Ok(mut g) = earliest_exp.lock() {
                        *g = None;
                    }
                }
            };

        let clear_epoch_nav = Arc::clone(&local_clear_epoch);
        let clear_exp_nav = Arc::clone(&earliest_allowed_expiry);
        let nav_clear_handler =
            NavigationStartingEventHandler::create(Box::new(move |sender, _args| {
                if let Some(c14) = sender.and_then(|s| s.cast::<ICoreWebView2_14>().ok()) {
                    sync_clear_expired(&c14, &clear_epoch_nav, &clear_exp_nav);
                }
                Ok(())
            }));
        let mut clear_nav_tok = 0i64;
        let _ = core.add_NavigationStarting(&nav_clear_handler, &mut clear_nav_tok);

        let tab_id_cert = tab_id.to_string();
        let proxy_cert = proxy.clone();
        let clear_epoch_err = Arc::clone(&local_clear_epoch);
        let clear_exp_err = Arc::clone(&earliest_allowed_expiry);
        let cert_err_handler =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                if let Some(c14) = sender.and_then(|s| s.cast::<ICoreWebView2_14>().ok()) {
                    sync_clear_expired(&c14, &clear_epoch_err, &clear_exp_err);
                }
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let _ = args.ErrorStatus(&mut status);
                let mut uri_raw = PWSTR::null();
                let req_uri = if args.RequestUri(&mut uri_raw).is_ok() {
                    take_pwstr(uri_raw)
                } else {
                    String::new()
                };
                let error_code = map_web_error_status_code(status.0)
                    .map(|(_, c)| c.to_string())
                    .unwrap_or_else(|| "ERR_CERT_INVALID".to_string());

                let mut subject_name = String::new();
                let mut issuer_name = String::new();
                let mut valid_start = 0u64;
                let mut valid_expiry = 0u64;
                let mut fingerprint = String::new();

                if let Ok(cert) = args.ServerCertificate() {
                    let mut raw = PWSTR::null();
                    if cert.Subject(&mut raw).is_ok() {
                        subject_name = take_pwstr(raw);
                    }
                    let mut raw_iss = PWSTR::null();
                    if cert.Issuer(&mut raw_iss).is_ok() {
                        issuer_name = take_pwstr(raw_iss);
                    }
                    let mut vf = 0.0f64;
                    if cert.ValidFrom(&mut vf).is_ok() {
                        valid_start = vf.max(0.0) as u64;
                    }
                    let mut vt = 0.0f64;
                    if cert.ValidTo(&mut vt).is_ok() {
                        valid_expiry = vt.max(0.0) as u64;
                    }
                    let mut pem_raw = PWSTR::null();
                    if cert.ToPemEncoding(&mut pem_raw).is_ok() {
                        let pem = take_pwstr(pem_raw);
                        if let Some(der) = decode_pem_der_bytes(&pem) {
                            fingerprint = sha256_colon_hex(&der);
                        }
                    }
                }

                let tab_scope = TAB_CERT_SCOPES
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&tab_id_cert).cloned())
                    .unwrap_or_else(|| "default".to_string());
                if let Some(expires_at) = temp_cert_bypass_expiry_scoped_at(
                    &tab_scope,
                    &req_uri,
                    &fingerprint,
                    Instant::now(),
                ) {
                    if let Ok(mut g) = clear_exp_err.lock() {
                        *g = Some(match *g {
                            Some(prev) => prev.min(expires_at),
                            None => expires_at,
                        });
                    }
                    // WebView2 only exposes DEFAULT, CANCEL, and ALWAYS_ALLOW; `sync_clear_expired`
                    // calls ClearServerCertificateErrorActions(None) as soon as TTL expires or clears run.
                    let _ =
                        args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
                    return Ok(());
                }

                // Explicitly cancel unmatched TLS certificate errors rather than relying on DEFAULT.
                let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL);
                let summary = CertificateSummary {
                    subject_name,
                    issuer_name,
                    valid_start,
                    valid_expiry,
                    fingerprint,
                    protocol: Some("TLS".to_string()),
                    is_verified: false,
                    cert_error: Some(error_code),
                };
                let _ = proxy_cert.send_event(UserEvent::TabCertificateUpdated {
                    tab_id: tab_id_cert.clone(),
                    url: req_uri,
                    certificate: summary,
                });
                Ok(())
            }));
        let mut token = 0i64;
        let _ = core14.add_ServerCertificateErrorDetected(&cert_err_handler, &mut token);
    }

    if let Ok(receiver) =
        core.GetDevToolsProtocolEventReceiver(w!("Security.visibleSecurityStateChanged"))
    {
        let sec_enabled = Arc::new(AtomicBool::new(false));
        let last_cert_origin: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let tab_id_sec = tab_id.to_string();
        let proxy_sec = proxy;
        let top_url_sec = current_top_url.clone();
        let sec_enabled_ev = sec_enabled.clone();
        let last_origin_ev = last_cert_origin.clone();
        let sec_handler =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let sender_source = sender
                    .as_ref()
                    .and_then(|s| {
                        let mut src_raw = PWSTR::null();
                        s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                    })
                    .unwrap_or_default();
                let mut json_raw = PWSTR::null();
                if args.ParameterObjectAsJson(&mut json_raw).is_ok() {
                    let raw = take_pwstr(json_raw);
                    let cur_url = top_url_sec.lock().map(|g| g.clone()).unwrap_or_default();
                    if let Some(verified_url) =
                        should_accept_cdp_security_event(&sender_source, &cur_url)
                    {
                        if let Some(summary) = parse_cdp_visible_security_state(&raw) {
                            if let Ok(mut last) = last_origin_ev.lock() {
                                *last = canonical_cert_origin(&verified_url);
                            }
                            let _ = proxy_sec.send_event(UserEvent::TabCertificateUpdated {
                                tab_id: tab_id_sec.clone(),
                                url: verified_url,
                                certificate: summary,
                            });
                            if sec_enabled_ev.swap(false, Ordering::AcqRel) {
                                if let Some(core_ref) = sender.as_ref() {
                                    let _ = core_ref.CallDevToolsProtocolMethod(
                                        w!("Security.disable"),
                                        w!("{}"),
                                        None,
                                    );
                                }
                            }
                        }
                    } else if sec_enabled_ev.swap(false, Ordering::AcqRel) {
                        if let Some(core_ref) = sender.as_ref() {
                            let _ = core_ref.CallDevToolsProtocolMethod(
                                w!("Security.disable"),
                                w!("{}"),
                                None,
                            );
                        }
                    }
                }
                Ok(())
            }));
        let mut token = 0i64;
        if receiver
            .add_DevToolsProtocolEventReceived(&sec_handler, &mut token)
            .is_ok()
        {
            let last_origin_start = last_cert_origin.clone();
            let sec_enabled_start = sec_enabled.clone();
            let nav_start_handler =
                NavigationStartingEventHandler::create(Box::new(move |sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    if args.Uri(&mut uri_raw).is_ok() {
                        let uri = take_pwstr(uri_raw);
                        if !uri.is_empty() && !uri.eq_ignore_ascii_case("about:blank") {
                            if let Ok(mut last) = last_origin_start.lock() {
                                *last = None;
                            }
                            if sec_enabled_start.swap(false, Ordering::AcqRel) {
                                if let Some(core_ref) = sender.as_ref() {
                                    let _ = core_ref.CallDevToolsProtocolMethod(
                                        w!("Security.disable"),
                                        w!("{}"),
                                        None,
                                    );
                                }
                            }
                        }
                    }
                    Ok(())
                }));
            let mut start_tok = 0i64;
            let _ = core.add_NavigationStarting(&nav_start_handler, &mut start_tok);

            // Defer Security.enable until NavigationCompleted on a new HTTPS origin, and disable
            // immediately after capturing visibleSecurityStateChanged so CDP imposes 0 runtime drag.
            let nav_handler =
                NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                    let (Some(sender), Some(args)) = (sender, args) else {
                        return Ok(());
                    };
                    let mut is_success = windows::core::BOOL(0);
                    let _ = args.IsSuccess(&mut is_success);
                    if !is_success.as_bool() {
                        return Ok(());
                    }
                    let mut src_raw = PWSTR::null();
                    let cur_url = if sender.Source(&mut src_raw).is_ok() {
                        take_pwstr(src_raw)
                    } else {
                        current_top_url
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default()
                    };
                    if cur_url.starts_with("https://") {
                        let origin = canonical_cert_origin(&cur_url);
                        let already_fetched = origin.is_some()
                            && last_cert_origin
                                .lock()
                                .map(|g| *g == origin)
                                .unwrap_or(false);
                        if !already_fetched && !sec_enabled.swap(true, Ordering::AcqRel) {
                            let _ = sender.CallDevToolsProtocolMethod(
                                w!("Security.enable"),
                                w!("{}"),
                                None,
                            );
                        }
                    } else {
                        if let Ok(mut last) = last_cert_origin.lock() {
                            *last = None;
                        }
                        if sec_enabled.swap(false, Ordering::AcqRel) {
                            let _ = sender.CallDevToolsProtocolMethod(
                                w!("Security.disable"),
                                w!("{}"),
                                None,
                            );
                        }
                    }
                    Ok(())
                }));
            let mut nav_token = 0i64;
            let _ = core.add_NavigationCompleted(&nav_handler, &mut nav_token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static CERT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn cert_bypass_canonicalizes_https_origins_and_rejects_non_https() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();
        let fp = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
        let fp_other = "11:22:33:44:55:66:77:88:99:00:AA:BB:CC:DD:EE:FF:11:22:33:44:55:66:77:88:99:00:AA:BB:CC:DD:EE:FF";
        assert_eq!(
            canonical_cert_origin("HTTPS://Expired.Example.COM/path?q=1").as_deref(),
            Some("https://expired.example.com:443")
        );
        assert_eq!(
            canonical_cert_origin("https://[::1]:8443/app").as_deref(),
            Some("https://[::1]:8443")
        );
        assert_eq!(canonical_cert_origin("http://example.com/"), None);
        assert!(!allow_temp_cert_bypass_scoped(
            "default",
            "http://example.com/",
            fp
        ));
        assert!(!allow_temp_cert_bypass_scoped(
            "default",
            "https://self-signed.local.test/login",
            ""
        ));
        assert!(allow_temp_cert_bypass_scoped(
            "default",
            "https://self-signed.local.test/login",
            fp
        ));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://self-signed.local.test/other",
            fp
        ));
        assert!(!is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://self-signed.local.test/other",
            fp_other
        ));
        clear_all_temp_cert_bypasses();
    }

    #[test]
    fn scoped_cert_bypass_isolates_private_and_workspaces_and_clears_cleanly() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();
        let url = "https://self-signed.example:8443/login";
        let fp = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Private bypass does NOT leak into default or workspace partitions
        assert!(allow_temp_cert_bypass_scoped("private", url, fp));
        assert!(is_temp_cert_bypass_allowed_scoped("private", url, fp));
        assert!(!is_temp_cert_bypass_allowed_scoped(
            "ws:persist:personal",
            url,
            fp
        ));
        assert!(!is_temp_cert_bypass_allowed_scoped("default", url, fp));

        // Workspace partition bypasses are isolated from each other
        assert!(allow_temp_cert_bypass_scoped("ws:persist:work", url, fp));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "ws:persist:work",
            url,
            fp
        ));
        assert!(!is_temp_cert_bypass_allowed_scoped(
            "ws:persist:personal",
            url,
            fp
        ));

        // Clearing private scope leaves workspace bypasses intact
        clear_temp_cert_bypasses_for_scope("private");
        assert!(!is_temp_cert_bypass_allowed_scoped("private", url, fp));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "ws:persist:work",
            url,
            fp
        ));

        // Panic burn clears all scopes
        clear_all_temp_cert_bypasses();
        assert!(!is_temp_cert_bypass_allowed_scoped(
            "ws:persist:work",
            url,
            fp
        ));
    }

    #[test]
    fn temp_cert_bypass_evicts_oldest_entry_in_insertion_order_and_expires_by_ttl() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();
        let fp = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

        for i in 0..super::MAX_TEMP_CERT_BYPASSES {
            assert!(allow_temp_cert_bypass_scoped(
                "default",
                &format!("https://host-{i}.example.test/"),
                fp
            ));
        }
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-0.example.test/",
            fp
        ));

        // 65th distinct origin must evict host-0 (oldest), while keeping host-1..64.
        assert!(allow_temp_cert_bypass_scoped(
            "default",
            "https://host-64.example.test/",
            fp
        ));
        assert!(!is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-0.example.test/",
            fp
        ));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-1.example.test/",
            fp
        ));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-64.example.test/",
            fp
        ));

        let t0 = Instant::now();
        assert!(allow_temp_cert_bypass_scoped_at(
            "default",
            "https://ttl.example.test/",
            fp,
            t0
        ));
        assert!(is_temp_cert_bypass_allowed_scoped_at(
            "default",
            "https://ttl.example.test/",
            fp,
            t0 + Duration::from_secs(60)
        ));
        assert!(!is_temp_cert_bypass_allowed_scoped_at(
            "default",
            "https://ttl.example.test/",
            fp,
            t0 + TEMP_CERT_BYPASS_TTL + Duration::from_secs(1)
        ));

        clear_all_temp_cert_bypasses();
    }

    #[test]
    fn cert_bypass_expiry_and_clears_trigger_cached_action_invalidation() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();
        let fp = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let t0 = Instant::now();
        let base_epoch = prune_expired_and_epoch_at(t0);

        assert!(allow_temp_cert_bypass_scoped_at(
            "default",
            "https://expiring.example.test/",
            fp,
            t0
        ));
        let exp = temp_cert_bypass_expiry_scoped_at(
            "default",
            "https://expiring.example.test/",
            fp,
            t0 + Duration::from_secs(5),
        )
        .expect("bypass must be active before TTL");
        assert!(!should_clear_cached_cert_actions(
            Some(exp),
            base_epoch,
            base_epoch,
            t0 + Duration::from_secs(5)
        ));
        // Reaching TTL expiry must force ClearServerCertificateErrorActions even before pruning.
        assert!(should_clear_cached_cert_actions(
            Some(exp),
            base_epoch,
            base_epoch,
            t0 + TEMP_CERT_BYPASS_TTL
        ));
        // Pruning past TTL must advance clear_epoch so WebViews without stored expiry also clear.
        let post_ttl_epoch = prune_expired_and_epoch_at(t0 + TEMP_CERT_BYPASS_TTL + Duration::from_secs(1));
        assert_ne!(post_ttl_epoch, base_epoch);
        assert!(should_clear_cached_cert_actions(
            None,
            base_epoch,
            post_ttl_epoch,
            t0 + TEMP_CERT_BYPASS_TTL + Duration::from_secs(1)
        ));

        clear_all_temp_cert_bypasses();
    }

    #[test]
    fn cdp_security_event_rejects_stale_sender_origin_mismatch() {
        assert_eq!(
            should_accept_cdp_security_event("https://a.example/page", "https://a.example/other")
                .as_deref(),
            Some("https://a.example/page")
        );
        assert_eq!(
            should_accept_cdp_security_event("https://a.example/page", "https://b.example/"),
            None
        );
        assert_eq!(
            should_accept_cdp_security_event("http://a.example/page", "https://a.example/page"),
            None
        );
    }

    #[test]
    fn closed_tab_expiry_clears_on_attach_and_live_sweep_bumps_epoch_once() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();
        let _ = sweep_expired_cert_bypass_epoch_at(Instant::now());
        let fp = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let t0 = Instant::now();

        assert!(allow_temp_cert_bypass_scoped_at(
            "default",
            "https://closed-tab.example.test/",
            fp,
            t0
        ));
        assert!(sweep_expired_cert_bypass_epoch_at(t0 + Duration::from_secs(10)).is_none());

        // Live expiry bumps sweep epoch exactly once.
        let swept_epoch = sweep_expired_cert_bypass_epoch_at(
            t0 + TEMP_CERT_BYPASS_TTL + Duration::from_secs(1),
        )
        .expect("live sweep must report bumped epoch when entry expires");
        assert!(swept_epoch > 0);
        assert!(should_clear_on_attach(swept_epoch));
        assert!(sweep_expired_cert_bypass_epoch_at(
            t0 + TEMP_CERT_BYPASS_TTL + Duration::from_secs(2)
        )
        .is_none());

        // Explicit scope clear must also advance sweep epoch so live SPA controllers clear.
        assert!(allow_temp_cert_bypass_scoped_at(
            "ws:work",
            "https://explicit-clear.example.test/",
            fp,
            t0
        ));
        clear_temp_cert_bypasses_for_scope("ws:work");
        let explicit_epoch = sweep_expired_cert_bypass_epoch_at(t0 + Duration::from_secs(1))
            .expect("explicit scope clear must trigger live controller sweep");
        assert!(explicit_epoch > swept_epoch);
        assert!(sweep_expired_cert_bypass_epoch_at(t0 + Duration::from_secs(2)).is_none());

        // Closed-tab expiry pruned on next attach triggers immediate clear (initial_epoch > 0).
        let t1 = t0 + Duration::from_secs(5);
        assert!(allow_temp_cert_bypass_scoped_at(
            "default",
            "https://closed-tab-2.example.test/",
            fp,
            t1
        ));
        let attach_epoch =
            prune_expired_and_epoch_at(t1 + TEMP_CERT_BYPASS_TTL + Duration::from_secs(1));
        assert!(attach_epoch > explicit_epoch);
        assert!(should_clear_on_attach(attach_epoch));

        // Public sweep helper returns true once when an epoch change is pending and false after.
        assert!(sweep_expired_cert_bypasses::<crate::webview2_hooks::AetherWebView>(&[]));
        assert!(!sweep_expired_cert_bypasses::<crate::webview2_hooks::AetherWebView>(&[]));

        clear_all_temp_cert_bypasses();
    }
}
