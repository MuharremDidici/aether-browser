use crate::events::UserEvent;
use aether_core::models::CertificateSummary;
use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use tao::event_loop::EventLoopProxy;

const MAX_TEMP_CERT_BYPASSES: usize = 64;

#[derive(Default)]
struct BoundedCertBypassSet {
    set: HashSet<(String, String)>,
    order: VecDeque<(String, String)>,
}

impl BoundedCertBypassSet {
    fn insert(&mut self, key: (String, String)) {
        if self.set.contains(&key) {
            return;
        }
        while self.set.len() >= MAX_TEMP_CERT_BYPASSES {
            let Some(oldest) = self.order.pop_front() else {
                self.set.clear();
                break;
            };
            self.set.remove(&oldest);
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
    }

    fn contains(&self, key: &(String, String)) -> bool {
        self.set.contains(key)
    }

    fn retain_scope(&mut self, scope: &str) {
        self.set.retain(|(s, _)| s != scope);
        self.order.retain(|(s, _)| s != scope);
    }

    fn clear(&mut self) {
        self.set.clear();
        self.order.clear();
    }
}

static TEMP_CERT_BYPASSES: LazyLock<Mutex<BoundedCertBypassSet>> =
    LazyLock::new(|| Mutex::new(BoundedCertBypassSet::default()));
static TAB_CERT_SCOPES: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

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
    let host = parsed.host_str()?.trim_matches(['[', ']']).to_ascii_lowercase();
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

/// Temporarily allows TLS certificate errors for `raw_url`'s canonical HTTPS origin within `scope`.
pub fn allow_temp_cert_bypass_scoped(scope: &str, raw_url: &str) -> bool {
    let Some(origin) = canonical_cert_origin(raw_url) else {
        return false;
    };
    let key = (normalize_cert_scope(scope), origin);
    let Ok(mut guard) = TEMP_CERT_BYPASSES.lock() else {
        return false;
    };
    guard.insert(key);
    true
}

/// Checks whether a temporary TLS certificate bypass is active for `(scope, raw_url)`.
pub fn is_temp_cert_bypass_allowed_scoped(scope: &str, raw_url: &str) -> bool {
    let Some(origin) = canonical_cert_origin(raw_url) else {
        return false;
    };
    let key = (normalize_cert_scope(scope), origin);
    TEMP_CERT_BYPASSES
        .lock()
        .map(|g| g.contains(&key))
        .unwrap_or(false)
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

/// Temporarily allows TLS certificate errors for `raw_url`'s canonical HTTPS origin in the default scope.
#[allow(dead_code)]
pub fn allow_temp_cert_bypass(raw_url: &str) -> bool {
    allow_temp_cert_bypass_scoped("default", raw_url)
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
        17 => Some(("blocked", "ERR_AUTH_REQUIRED")),
        18 => Some(("blocked", "ERR_PROXY_AUTH_REQUIRED")),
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
    let cert_error = if !is_verified && (sec_state == "insecure" || sec_state == "insecure-broken") {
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

#[cfg(target_os = "windows")]
pub(super) unsafe fn attach_certificate_handlers(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    tab_id: &str,
    current_top_url: Arc<Mutex<String>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_14, COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW,
        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
    };
    use webview2_com::{
        take_pwstr, DevToolsProtocolEventReceivedEventHandler, NavigationCompletedEventHandler,
        ServerCertificateErrorDetectedEventHandler,
    };
    use windows::core::{w, Interface, PWSTR};

    if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
        let tab_id_cert = tab_id.to_string();
        let proxy_cert = proxy.clone();
        let cert_err_handler =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let _ = args.ErrorStatus(&mut status);
                let mut uri_raw = PWSTR::null();
                let req_uri = if args.RequestUri(&mut uri_raw).is_ok() {
                    take_pwstr(uri_raw)
                } else {
                    String::new()
                };
                let tab_scope = TAB_CERT_SCOPES
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&tab_id_cert).cloned())
                    .unwrap_or_else(|| "default".to_string());
                if is_temp_cert_bypass_allowed_scoped(&tab_scope, &req_uri) {
                    let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
                    return Ok(());
                }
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
                let mut json_raw = PWSTR::null();
                if args.ParameterObjectAsJson(&mut json_raw).is_ok() {
                    let raw = take_pwstr(json_raw);
                    let cur_url = top_url_sec.lock().map(|g| g.clone()).unwrap_or_default();
                    if cur_url.starts_with("https://") {
                        if let Some(summary) = parse_cdp_visible_security_state(&raw) {
                            if let Ok(mut last) = last_origin_ev.lock() {
                                *last = canonical_cert_origin(&cur_url);
                            }
                            let _ = proxy_sec.send_event(UserEvent::TabCertificateUpdated {
                                tab_id: tab_id_sec.clone(),
                                url: cur_url,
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
            // Defer Security.enable until NavigationCompleted on a new HTTPS origin, and disable
            // immediately after capturing visibleSecurityStateChanged so CDP imposes 0 runtime drag.
            let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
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
                    current_top_url.lock().map(|g| g.clone()).unwrap_or_default()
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
        assert_eq!(
            canonical_cert_origin("HTTPS://Expired.Example.COM/path?q=1").as_deref(),
            Some("https://expired.example.com:443")
        );
        assert_eq!(
            canonical_cert_origin("https://[::1]:8443/app").as_deref(),
            Some("https://[::1]:8443")
        );
        assert_eq!(canonical_cert_origin("http://example.com/"), None);
        assert!(!allow_temp_cert_bypass("http://example.com/"));
        assert!(allow_temp_cert_bypass("https://self-signed.local.test/login"));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://self-signed.local.test/other"
        ));
        clear_all_temp_cert_bypasses();
    }

    #[test]
    fn scoped_cert_bypass_isolates_private_and_workspaces_and_clears_cleanly() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();
        let url = "https://self-signed.example:8443/login";

        // Private bypass does NOT leak into default or workspace partitions
        assert!(allow_temp_cert_bypass_scoped("private", url));
        assert!(is_temp_cert_bypass_allowed_scoped("private", url));
        assert!(!is_temp_cert_bypass_allowed_scoped("ws:persist:personal", url));
        assert!(!is_temp_cert_bypass_allowed_scoped("default", url));

        // Workspace partition bypasses are isolated from each other
        assert!(allow_temp_cert_bypass_scoped("ws:persist:work", url));
        assert!(is_temp_cert_bypass_allowed_scoped("ws:persist:work", url));
        assert!(!is_temp_cert_bypass_allowed_scoped("ws:persist:personal", url));

        // Clearing private scope leaves workspace bypasses intact
        clear_temp_cert_bypasses_for_scope("private");
        assert!(!is_temp_cert_bypass_allowed_scoped("private", url));
        assert!(is_temp_cert_bypass_allowed_scoped("ws:persist:work", url));

        // Panic burn clears all scopes
        clear_all_temp_cert_bypasses();
        assert!(!is_temp_cert_bypass_allowed_scoped("ws:persist:work", url));
    }

    #[test]
    fn temp_cert_bypass_evicts_oldest_entry_in_insertion_order() {
        let _guard = CERT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_temp_cert_bypasses();

        for i in 0..super::MAX_TEMP_CERT_BYPASSES {
            assert!(allow_temp_cert_bypass_scoped(
                "default",
                &format!("https://host-{i}.example.test/")
            ));
        }
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-0.example.test/"
        ));

        // 65th distinct origin must evict host-0 (oldest), while keeping host-1..64.
        assert!(allow_temp_cert_bypass_scoped(
            "default",
            "https://host-64.example.test/"
        ));
        assert!(!is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-0.example.test/"
        ));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-1.example.test/"
        ));
        assert!(is_temp_cert_bypass_allowed_scoped(
            "default",
            "https://host-64.example.test/"
        ));

        clear_all_temp_cert_bypasses();
    }
}
