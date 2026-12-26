//! Display refresh-rate detection, theme color-scheme mapping, and Chromium/WebView2 hardening
//! and background power-saving command-line flags.

use aether_core::models::ShieldConfig;
use std::collections::HashSet;
use std::sync::OnceLock;

static PRIMARY_MONITOR_REFRESH_HZ: OnceLock<u32> = OnceLock::new();

/// Normalizes a raw display refresh rate into `60..=360` Hz, falling back to `60` when `<= 1`.
pub fn normalize_monitor_refresh_hz(raw_hz: u32) -> u32 {
    if raw_hz <= 1 {
        60
    } else {
        raw_hz.clamp(60, 360)
    }
}

/// Detects and caches the primary monitor's refresh rate in Hz (clamped `60..=360`, fallback `60`).
pub fn detect_primary_monitor_refresh_hz() -> u32 {
    *PRIMARY_MONITOR_REFRESH_HZ.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Graphics::Gdi::{
                EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
            };
            let mut devmode = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            // SAFETY: `devmode.dmSize` is initialized to `size_of::<DEVMODEW>()` for `EnumDisplaySettingsW`.
            let ok = unsafe {
                EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut devmode).as_bool()
            };
            if ok {
                return normalize_monitor_refresh_hz(devmode.dmDisplayFrequency);
            }
        }
        60
    })
}

fn split_browser_args(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

const BLOCKED_EXTERNAL_WEBVIEW2_FLAGS: &[&str] = &[
    "no-sandbox",
    "disable-web-security",
    "remote-debugging-port",
    "remote-debugging-pipe",
    "remote-allow-origins",
    "user-data-dir",
    "proxy-server",
    "proxy-pac-url",
    "proxy-bypass-list",
    "no-proxy-server",
    "disable-quic",
    "enable-quic",
    "allow-insecure-localhost",
    "use-fake-ui-for-media-stream",
    "ssl-key-log-file",
    "log-net-log",
    "net-log-capture-mode",
    "disable-site-isolation-trials",
    "disable-site-isolation-for-policy",
    "disable-isolate-origins",
    "disable-win32k-lockdown",
    "single-process",
    "in-process-gpu",
    "disable-popup-blocking",
    "disable-features",
    "enable-features",
    "disable-blink-features",
    "enable-blink-features",
    "proxy-auto-detect",
    "allow-cross-origin-auth-prompt",
    "ignore-urlfetcher-cert-requests",
    "disable-client-side-phishing-detection",
    "log-file",
    "enable-logging",
    "allow-running-insecure-content",
    "allow-file-access-from-files",
    "allow-universal-access-from-files",
    "unsafely-treat-insecure-origin-as-secure",
    "ignore-certificate-errors",
    "ignore-certificate-errors-spki-list",
    "host-resolver-rules",
    "force-webrtc-ip-handling-policy",
    "webrtc-ip-handling-policy",
    "dns-over-https-mode",
    "dns-over-https-templates",
    "browser-subprocess-path",
    "js-flags",
    "load-extension",
    "disable-extensions-except",
    "disable-gpu-sandbox",
    "renderer-cmd-prefix",
    "gpu-launcher",
    "utility-cmd-prefix",
];

fn is_value_taking_blocked_flag(bare_flag: &str) -> bool {
    matches!(
        bare_flag,
        "remote-debugging-port"
            | "remote-allow-origins"
            | "user-data-dir"
            | "proxy-server"
            | "proxy-pac-url"
            | "proxy-bypass-list"
            | "unsafely-treat-insecure-origin-as-secure"
            | "ignore-certificate-errors-spki-list"
            | "host-resolver-rules"
            | "force-webrtc-ip-handling-policy"
            | "webrtc-ip-handling-policy"
            | "dns-over-https-mode"
            | "dns-over-https-templates"
            | "browser-subprocess-path"
            | "js-flags"
            | "load-extension"
            | "disable-extensions-except"
            | "renderer-cmd-prefix"
            | "gpu-launcher"
            | "utility-cmd-prefix"
            | "ssl-key-log-file"
            | "log-net-log"
            | "net-log-capture-mode"
            | "disable-isolate-origins"
            | "disable-features"
            | "enable-features"
            | "disable-blink-features"
            | "enable-blink-features"
            | "log-file"
            | "enable-logging"
    )
}

fn strip_all_quotes(raw: &str) -> String {
    raw.chars().filter(|&c| c != '"').collect()
}

fn browser_arg_key(arg: &str) -> String {
    // Strip all embedded quotes to match Windows CommandLineToArgvW quote-elision rules
    // (e.g. `"--proxy-server"=http://1.2.3.4` and `--"no-sandbox"`).
    let unquoted = strip_all_quotes(arg);
    let key = unquoted
        .split_once('=')
        .map(|(k, _)| k)
        .unwrap_or(&unquoted)
        .to_ascii_lowercase();
    key.trim_start_matches(['-', '/']).to_string()
}

/// Merges Aether's mandatory WebView2 security flags with optional external
/// `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, stripping dangerous sandbox/security-bypass
/// flags from `external_args` and preserving Aether's security flags without duplicating
/// existing flags.
pub fn merge_mandatory_webview2_args(aether_args: &str, external_args: Option<&str>) -> String {
    let mut merged = Vec::new();
    let mut seen_keys = HashSet::new();

    for token in split_browser_args(aether_args) {
        let key = browser_arg_key(&token);
        if seen_keys.insert(key) {
            merged.push(token);
        }
    }

    if let Some(ext) = external_args {
        let mut skip_next_value = false;
        let mut skip_next_dash_value = false;
        for token in split_browser_args(ext) {
            let unquoted = strip_all_quotes(&token);
            if skip_next_value {
                skip_next_value = false;
                let allow_dash = skip_next_dash_value;
                skip_next_dash_value = false;
                if allow_dash || !unquoted.starts_with(['-', '/']) {
                    continue;
                }
            }
            let bare = browser_arg_key(&token);
            if BLOCKED_EXTERNAL_WEBVIEW2_FLAGS.contains(&bare.as_str()) {
                if !unquoted.contains('=') && is_value_taking_blocked_flag(&bare) {
                    skip_next_value = true;
                    skip_next_dash_value = bare == "js-flags";
                }
                continue;
            }
            if seen_keys.insert(bare) {
                merged.push(token);
            }
        }
    }

    merged.join(" ")
}

/// Maps an Aether `ThemeMode` string to canonical WebView2 color scheme name (`"light" | "dark" | "auto"`).
pub fn map_theme_to_color_scheme_name(theme: &str) -> &'static str {
    match theme.trim().to_ascii_lowercase().as_str() {
        "light" | "paper" => "light",
        "dark" | "midnight" | "nord" | "rose-pine" | "forest" => "dark",
        _ => "auto",
    }
}

/// Builds Chromium / WebView2 `AdditionalBrowserArguments` for:
/// - DNS-over-HTTPS (Cloudflare / Quad9 / Mullvad / NextDNS / Custom HTTPS template)
/// - Local Aether Tunnel HTTP proxy (`--proxy-server=http://127.0.0.1:<port>` + strict loopback bypass)
/// - WebRTC IP leak protection (`--force-webrtc-ip-handling-policy=disable_non_proxied_udp`)
/// - Disabling Google Privacy Sandbox (Topics, FLEDGE, Attribution Reporting)
/// - Enabling Partitioned Cookies (CHIPS), Strict Origin Isolation, EncryptedClientHello (ECH),
///   and background timer/iframe power-saving throttling features
/// - Disabling GPU acceleration when `hardware_accel == false` (Ultra-Eco mode)
pub fn build_chromium_hardening_args(
    shield_config: &ShieldConfig,
    hardware_accel: bool,
    proxy_port: u16,
) -> String {
    let mut disable_features = vec!["msWebOOUI", "msPdfOOUI"];
    if !shield_config.smartscreen_enabled {
        disable_features.push("msSmartScreenProtection");
    }
    disable_features.extend_from_slice(&[
        "InterestFeedContentSuggestions",
        "Topics",
        "Fledge",
        "PrivacySandboxAdsAPIsOverride",
        "AttributionReporting",
        "BrowsingTopics",
        "InterestGroupStorage",
        "AdInterestGroupAPI",
        "FencedFrames",
    ]);

    let mut enable_features = vec!["PartitionedCookies"];
    if shield_config.strict_origin_isolation {
        enable_features.push("StrictOriginIsolation");
    }
    enable_features.extend_from_slice(&[
        "EncryptedClientHello",
        "RemoveRedirectionBitmap",
        "IntensiveWakeUpThrottling",
        "ThrottleDisplayNoneAndVisibilityHiddenCrossOriginIframes",
    ]);

    let mut args: Vec<String> = vec![
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".to_string(),
        format!("--disable-features={}", disable_features.join(",")),
        format!("--enable-features={}", enable_features.join(",")),
    ];

    if proxy_port > 0 {
        args.push(format!("--proxy-server=http://127.0.0.1:{proxy_port}"));
        args.push("--proxy-bypass-list=aether-chrome.localhost;<-loopback>".to_string());
        // Force HTTP/1.1 & HTTP/2 over the local TCP switchboard so HTTP/3 QUIC (UDP 443)
        // never bypasses Tor, DoH, or DPI routing.
        args.push("--disable-quic".to_string());
    }

    // Only configure Chromium's static startup DoH resolver when no local switchboard proxy is active;
    // when proxy_port > 0, Aether Tunnel owns DoH/Tor DNS resolution dynamically without leaks.
    if proxy_port == 0 && shield_config.enabled && shield_config.doh_enabled {
        let template = match shield_config
            .doh_provider
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "cloudflare" => Some("https://cloudflare-dns.com/dns-query"),
            "quad9" => Some("https://dns.quad9.net/dns-query"),
            "google" => Some("https://dns.google/dns-query"),
            "mullvad" => Some("https://dns.mullvad.net/dns-query"),
            "nextdns" => Some("https://dns.nextdns.io/dns-query"),
            "adguard" => Some("https://dns.adguard-dns.com/dns-query"),
            "custom" => {
                let custom = shield_config.doh_custom_url.trim();
                let valid = aether_tunnel::security::validate_custom_doh_url(custom)
                    .ok()
                    .is_some_and(|u| {
                        u.username().is_empty()
                            && u.password().is_none()
                            && match u.host() {
                                Some(url::Host::Ipv4(v4)) => {
                                    !aether_core::net::is_ssrf_blocked_ip(std::net::IpAddr::V4(v4))
                                }
                                Some(url::Host::Ipv6(v6)) => {
                                    !aether_core::net::is_ssrf_blocked_ip(std::net::IpAddr::V6(v6))
                                }
                                Some(url::Host::Domain(d)) => !d.is_empty(),
                                None => false,
                            }
                    });
                if valid {
                    Some(custom)
                } else {
                    None
                }
            }
            _ => None,
        };

        if let Some(tpl) = template {
            args.push(format!("--dns-over-https-templates={tpl}"));
            args.push("--dns-over-https-mode=secure".to_string());
        }
    }

    if !hardware_accel {
        args.push("--disable-gpu".to_string());
        args.push("--disable-gpu-compositing".to_string());
    }

    args.join(" ")
}

#[cfg(test)]
mod sec04_tests {
    use super::*;

    #[test]
    fn browser_arg_key_strips_all_embedded_quotes() {
        assert_eq!(
            browser_arg_key("\"--proxy-server\"=http://1.2.3.4"),
            "proxy-server"
        );
        assert_eq!(browser_arg_key("--\"no-sandbox\""), "no-sandbox");
        assert_eq!(
            browser_arg_key("\"--\"\"js-flags\"=--expose-gc"),
            "js-flags"
        );
    }

    #[test]
    fn merge_blocks_embedded_quotes_and_new_sensitive_flags() {
        let aether = "--enable-features=PartitionedCookies";
        let ext = concat!(
            "\"--proxy-server\"=http://1.2.3.4 ",
            "--\"no-sandbox\" ",
            "--dns-over-https-mode insecure ",
            "--dns-over-https-templates=https://evil.example/dns ",
            "--webrtc-ip-handling-policy default ",
            "--browser-subprocess-path C:\\evil.exe ",
            "--\"js-flags\" --expose-gc ",
            "--lang=en-US"
        );
        let merged = merge_mandatory_webview2_args(aether, Some(ext));
        assert!(merged.contains("--enable-features=PartitionedCookies"));
        assert!(merged.contains("--lang=en-US"));
        for forbidden in [
            "proxy-server",
            "1.2.3.4",
            "no-sandbox",
            "dns-over-https-mode",
            "insecure",
            "dns-over-https-templates",
            "evil.example",
            "webrtc-ip-handling-policy",
            "default",
            "browser-subprocess-path",
            "evil.exe",
            "js-flags",
            "--expose-gc",
        ] {
            assert!(
                !merged.contains(forbidden),
                "unexpectedly retained forbidden token '{forbidden}' in '{merged}'"
            );
        }
    }

    #[test]
    fn merge_blocks_sec23_feature_logging_and_proxy_bypass_flags() {
        let aether = "--enable-features=PartitionedCookies --disable-features=Topics";
        let ext = concat!(
            "--disable-features StrictOriginIsolation ",
            "--enable-features=InsecureFeature ",
            "--disable-blink-features BackForwardCache ",
            "--proxy-auto-detect ",
            "--allow-cross-origin-auth-prompt ",
            "--ignore-urlfetcher-cert-requests ",
            "--disable-client-side-phishing-detection ",
            "--log-file C:\\tmp\\wv.log ",
            "--enable-logging stderr ",
            "--lang=tr-TR"
        );
        let merged = merge_mandatory_webview2_args(aether, Some(ext));
        assert!(merged.contains("--enable-features=PartitionedCookies"));
        assert!(merged.contains("--disable-features=Topics"));
        assert!(merged.contains("--lang=tr-TR"));
        for forbidden in [
            "StrictOriginIsolation",
            "InsecureFeature",
            "disable-blink-features",
            "BackForwardCache",
            "proxy-auto-detect",
            "allow-cross-origin-auth-prompt",
            "ignore-urlfetcher-cert-requests",
            "disable-client-side-phishing-detection",
            "log-file",
            "wv.log",
            "enable-logging",
            "stderr",
        ] {
            assert!(
                !merged.contains(forbidden),
                "unexpectedly retained SEC-23 forbidden token '{forbidden}' in '{merged}'"
            );
        }

        let built = build_chromium_hardening_args(&ShieldConfig::default(), true, 8899);
        assert!(built.contains("--proxy-bypass-list=aether-chrome.localhost;<-loopback>"));
        assert!(!built.contains("aether.localhost;"));
    }

    #[test]
    fn doh_flags_fail_closed_on_unknown_provider_and_unsafe_custom_urls() {
        let mut cfg = ShieldConfig {
            enabled: true,
            doh_enabled: true,
            doh_provider: "cloudflare".into(),
            ..ShieldConfig::default()
        };
        let cf = build_chromium_hardening_args(&cfg, true, 0);
        assert!(cf.contains("--dns-over-https-templates=https://cloudflare-dns.com/dns-query"));

        cfg.doh_provider = "bogus-provider".into();
        let unknown = build_chromium_hardening_args(&cfg, true, 0);
        assert!(!unknown.contains("--dns-over-https-templates="));
        assert!(!unknown.contains("--dns-over-https-mode="));

        cfg.doh_provider = "custom".into();
        for bad_custom in [
            "https://user:pass@dns.example.com/dns-query",
            "https://127.0.0.1/dns-query",
            "https://[::1]/dns-query",
            "https://10.0.0.5/dns-query",
            "https://192.168.1.1/dns-query",
            "https://[64:ff9b::1.1.1.1]/dns-query",
            "https://localhost/dns-query",
            "https://router.lan/dns-query",
            "http://dns.example.com/dns-query",
        ] {
            cfg.doh_custom_url = bad_custom.into();
            let built = build_chromium_hardening_args(&cfg, true, 0);
            assert!(
                !built.contains("--dns-over-https-templates="),
                "unsafe custom DoH URL must fail closed: {bad_custom}"
            );
        }

        cfg.doh_custom_url = "https://dns.example.com/dns-query".into();
        let ok = build_chromium_hardening_args(&cfg, true, 0);
        assert!(ok.contains("--dns-over-https-templates=https://dns.example.com/dns-query"));
        assert!(ok.contains("--dns-over-https-mode=secure"));
    }
}
