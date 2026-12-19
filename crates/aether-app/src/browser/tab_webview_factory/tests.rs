//! Unit tests for tab WebView URL validation, security args, and tunnel env migration.

use super::helpers::{
    resolve_effective_tab_browser_args_with_env, resolve_tunnel_env_target,
    sanitize_and_validate_url_with_shield, tab_needs_env_migration, TunnelEnvTarget,
};
use crate::app_runtime::SharedShield;
use aether_core::models::ShieldConfig;
use aether_shield::ShieldEngine;
use aether_tunnel::TunnelMode;
use std::sync::Arc;

#[test]
fn sanitize_and_validate_url_handles_multibyte_utf8_without_slice_panic() {
    let shield = Arc::new(SharedShield::new(ShieldEngine::new_empty(
        ShieldConfig::default(),
    )));

    let res = sanitize_and_validate_url_with_shield(&shield, "https://aöç.com".to_string());
    assert_eq!(
        res.as_ref().map(|(u, _)| u.as_str()),
        Some("https://xn--a-6fa8b.com/")
    );

    let vs =
        sanitize_and_validate_url_with_shield(&shield, "VIEW-SOURCE:https://aöç.com".to_string());
    assert_eq!(
        vs.as_ref().map(|(u, _)| u.as_str()),
        Some("VIEW-SOURCE:https://aöç.com")
    );

    assert!(sanitize_and_validate_url_with_shield(&shield, "https://ö".to_string()).is_some());
    assert!(sanitize_and_validate_url_with_shield(
        &shield,
        "VIEW-SOURCE:javascript:alert(1)".to_string()
    )
    .is_none());
    assert!(sanitize_and_validate_url_with_shield(
        &shield,
        "VIEW-SOURCE:file:///C:/ok.html".to_string()
    )
    .is_none());
    assert!(sanitize_and_validate_url_with_shield(
        &shield,
        "VIEW-SOURCE:https://example.com/ok.html".to_string()
    )
    .is_some());

    let js = sanitize_and_validate_url_with_shield(&shield, "javascript:alert(1)".to_string());
    assert!(js.is_none());
}

#[test]
fn external_webview2_args_preserve_mandatory_aether_security_flags() {
    let aether_args = "--webrtc-ip-handling-policy=disable_non_proxied_udp --proxy-server=http://127.0.0.1:49152 --disable-quic";
    let resolved = resolve_effective_tab_browser_args_with_env(
        aether_args,
        true,
        Some("--enable-logging --disable-quic --proxy-server=http://10.0.0.1:8080"),
    );
    assert!(resolved.contains("--proxy-server=http://127.0.0.1:49152"));
    assert!(!resolved.contains("10.0.0.1:8080"));
    assert!(resolved.contains("--webrtc-ip-handling-policy=disable_non_proxied_udp"));
    assert_eq!(resolved.matches("--disable-quic").count(), 1);
    assert!(resolved.contains("--enable-logging"));
}

#[test]
fn tunnel_env_target_and_live_migration_decisions_enforce_fail_closed() {
    assert_eq!(
        resolve_tunnel_env_target(TunnelMode::Off, 0),
        TunnelEnvTarget::DirectQuic
    );
    assert_eq!(
        resolve_tunnel_env_target(TunnelMode::Tor, 0),
        TunnelEnvTarget::FailClosedWaiting
    );
    assert_eq!(
        resolve_tunnel_env_target(TunnelMode::Tor, 49152),
        TunnelEnvTarget::Tunneled { proxy_port: 49152 }
    );

    assert!(tab_needs_env_migration(
        false,
        0,
        false,
        false,
        TunnelEnvTarget::Tunneled { proxy_port: 49152 }
    ));
    assert!(tab_needs_env_migration(
        true,
        49152,
        false,
        false,
        TunnelEnvTarget::Tunneled { proxy_port: 49155 }
    ));
    assert!(!tab_needs_env_migration(
        true,
        49152,
        false,
        false,
        TunnelEnvTarget::Tunneled { proxy_port: 49152 }
    ));
    assert!(tab_needs_env_migration(
        true,
        49152,
        false,
        true,
        TunnelEnvTarget::Tunneled { proxy_port: 49152 }
    ));
    assert!(!tab_needs_env_migration(
        true,
        49152,
        true,
        true,
        TunnelEnvTarget::Tunneled { proxy_port: 49152 }
    ));
    assert!(tab_needs_env_migration(
        true,
        49152,
        false,
        false,
        TunnelEnvTarget::DirectQuic
    ));
    assert!(!tab_needs_env_migration(
        false,
        0,
        false,
        false,
        TunnelEnvTarget::DirectQuic
    ));
}

#[test]
fn normal_tabs_never_enable_inprivate_unless_private_workspace_or_tor_ephemeral() {
    let spec = crate::webview2_hooks::TabWebViewSpec::new("tab-normal", "ws-default");
    assert!(!spec.is_private);
    assert_eq!(
        crate::webview2_hooks::env_manager::profile_name_for_tab(
            &spec.workspace_id,
            spec.is_private
        ),
        "ws-default"
    );
    // Fast-DPI / DoH / Proxy tunnel modes keep normal tabs non-private (persistent cookies)
    assert!(!tab_needs_env_migration(
        true,
        47189,
        false,
        false,
        TunnelEnvTarget::Tunneled { proxy_port: 47189 }
    ));
    // Only tor_ephemeral_private forces non-private tabs to migrate to InPrivate
    assert!(tab_needs_env_migration(
        true,
        47189,
        false,
        true,
        TunnelEnvTarget::Tunneled { proxy_port: 47189 }
    ));
}
