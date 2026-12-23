use std::sync::Arc;

use crate::config::validate_custom_proxy_url_error;
use crate::http_probe::{parse_geo_probe_json, parse_http_200_body};
use crate::{TunnelManager, TunnelMode, TunnelRuntimeConfig};

#[test]
fn https_probe_parsers_require_http_200_and_handle_chunked() {
    // Non-200 HTTP responses must be rejected
    assert!(parse_http_200_body(b"HTTP/1.1 403 Forbidden\r\n\r\n1.2.3.4").is_none());
    assert!(parse_http_200_body(b"HTTP/1.1 502 Bad Gateway\r\n\r\n{\"ip\":\"1.2.3.4\"}").is_none());

    // Chunked 200 OK response decodes cleanly
    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n1.2.3.4\r\n0\r\n\r\n";
    let body = parse_http_200_body(chunked).unwrap();
    assert_eq!(body, "1.2.3.4");

    // Geo JSON parser handles ipwho.is & ip-api schemas and rejects success:false
    assert_eq!(
        parse_geo_probe_json(
            r#"{"ip":"93.184.216.34","success":true,"country_code":"us","country":"United States"}"#
        ),
        Some((
            "93.184.216.34".to_string(),
            Some("US".to_string()),
            Some("United States".to_string()),
        ))
    );
    assert!(parse_geo_probe_json(r#"{"ip":"93.184.216.34","success":false}"#).is_none());

    // Invalid custom_proxy_url preserves specific validation error message before sanitized() clears it
    assert!(validate_custom_proxy_url_error("").is_none());
    let err = validate_custom_proxy_url_error("ftp://proxy.example:21").unwrap();
    assert!(err.contains("Unsupported proxy scheme"));
}

#[test]
fn set_proxy_auth_credentials_emits_custom_realm_and_invalid_exit_country_errors() {
    use std::io::{Read, Write};

    let dir = std::env::temp_dir().join(format!("aether-tunnel-realm-{}", std::process::id()));
    let mgr = TunnelManager::start(
        &dir,
        TunnelMode::Doh,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .unwrap();

    mgr.set_proxy_auth_credentials(
        Some("tok-123".into()),
        Some("Custom \"Realm\"\r\nInjected".into()),
    );
    let port = mgr.proxy_port();
    let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    conn.write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
        .unwrap();
    conn.flush().unwrap();
    let mut resp = String::new();
    let _ = conn.read_to_string(&mut resp);
    assert!(resp.starts_with("HTTP/1.1 407 "));
    assert!(resp.contains("Proxy-Authenticate: Basic realm=\"Custom RealmInjected\"\r\n"));

    let bad_cfg = TunnelRuntimeConfig {
        tor_exit_country: "INVALID".into(),
        ..TunnelRuntimeConfig::default()
    };
    assert!(mgr.update_config_and_mode(bad_cfg, None).is_err());

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_lane_router_methods_and_proxy_isolation_work() {
    use crate::lanes::{WorkspaceRouteMode, WorkspaceRoutePolicy};
    use crate::security::SecurityError;

    let dir = std::env::temp_dir().join(format!("aether-tunnel-lanes-{}", std::process::id()));
    let mgr = TunnelManager::start_lazy_off(
        &dir,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .unwrap();

    // Direct mode does not force-start the background Tokio runtime.
    let direct = mgr
        .set_workspace_lane_mode("work", WorkspaceRouteMode::Direct)
        .unwrap();
    assert_eq!(direct.workspace_id, "work");
    assert_eq!(direct.isolation_key, "ws-work");
    assert_eq!(mgr.workspace_isolation_key("work"), "ws-work");
    assert!(!mgr.is_runtime_active());

    // Binding a non-Direct lane activates the proxy runtime and assigns a live lane port.
    let mut tor_pol = WorkspaceRoutePolicy::new("Research", WorkspaceRouteMode::Tor).unwrap();
    tor_pol.tor_exit_country = Some("fi".into());
    let bound_tor = mgr.set_workspace_lane(tor_pol).unwrap();
    assert_eq!(bound_tor.workspace_id, "research");
    assert!(bound_tor.lane_port.unwrap_or(0) > 0);
    assert!(bound_tor.block_lan_ssrf);
    assert!(bound_tor.disable_non_proxied_udp);
    assert!(bound_tor.fail_closed);
    assert_eq!(bound_tor.tor_exit_country.as_deref(), Some("FI"));
    assert!(mgr.is_runtime_active());

    let listed = mgr.list_workspace_lanes();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].workspace_id, "research");
    assert_eq!(listed[1].workspace_id, "work");

    // SSRF & .onion enforcement differs per workspace.
    assert!(matches!(
        mgr.check_workspace_target("work", "169.254.169.254", 80),
        Err(SecurityError::BlockedTarget(_))
    ));
    assert!(mgr
        .check_workspace_target(
            "work",
            "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
            443
        )
        .is_err());
    assert!(mgr
        .check_workspace_target(
            "research",
            "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
            443
        )
        .is_ok());

    assert!(mgr.remove_workspace_lane("research"));
    assert!(mgr.get_workspace_lane("research").is_none());
    assert!(!mgr.remove_workspace_lane("research"));
    assert_eq!(
        mgr.resolve_workspace_route("research").mode,
        WorkspaceRouteMode::Direct
    );

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
