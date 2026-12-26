use super::*;

#[test]
fn site_security_info_uses_strict_localhost_host_match() {
    let ok_local = SiteSecurityInfo::from_url("http://localhost:3000/app");
    assert_eq!(ok_local.state, "local");

    let ok_loopback = SiteSecurityInfo::from_url("http://127.0.0.1:8080");
    assert_eq!(ok_loopback.state, "local");

    let spoofed_path = SiteSecurityInfo::from_url("http://evil.com/localhost/login");
    assert_eq!(spoofed_path.state, "insecure");

    let spoofed_host = SiteSecurityInfo::from_url("http://localhost.evil.com");
    assert_eq!(spoofed_host.state, "insecure");
}

#[test]
fn defaults_and_legacy_json_deserialization() {
    let cfg = ShieldConfig::default();
    assert!(cfg.anti_fingerprint);
    assert!(cfg.block_annoyances);
    assert!(cfg.block_cookie_banners);
    assert!(cfg.safe_browsing);
    assert!(cfg.block_popups);
    assert!(cfg.doh_enabled);
    assert_eq!(cfg.doh_provider, "cloudflare");
    assert!(cfg.forgetful_domains.is_empty());
    assert!(cfg.smartscreen_enabled);
    assert!(!cfg.strict_origin_isolation);
    assert!(!cfg.strict_tracking_prevention);

    let legacy_json = r#"{
        "enabled": true,
        "blockAds": true,
        "blockTrackers": true,
        "blockCryptominers": true,
        "blockMalware": true,
        "httpsOnly": true,
        "antiFingerprint": false,
        "blockThirdPartyCookies": true,
        "stripTrackingParams": true,
        "customWhitelist": [],
        "customBlocklist": []
    }"#;
    let parsed: ShieldConfig = serde_json::from_str(legacy_json).unwrap();
    assert!(!parsed.anti_fingerprint);
    assert!(parsed.block_annoyances);
    assert!(parsed.doh_enabled);
    assert_eq!(parsed.doh_provider, "cloudflare");
    assert!(parsed.forgetful_domains.is_empty());
    assert!(parsed.smartscreen_enabled);
    assert!(!parsed.strict_origin_isolation);
    assert!(!parsed.strict_tracking_prevention);

    let with_forgetful = r#"{
        "enabled": true,
        "blockAds": true,
        "blockTrackers": true,
        "blockCryptominers": true,
        "blockMalware": true,
        "httpsOnly": true,
        "blockThirdPartyCookies": true,
        "stripTrackingParams": true,
        "customWhitelist": [],
        "customBlocklist": [],
        "forgetfulDomains": ["bank.example", "news.example"]
    }"#;
    let parsed_forgetful: ShieldConfig = serde_json::from_str(with_forgetful).unwrap();
    assert_eq!(
        parsed_forgetful.forgetful_domains,
        vec!["bank.example".to_string(), "news.example".to_string()]
    );
}

#[test]
fn tunnel_config_defaults_and_sanitization() {
    let cfg = TunnelConfig::default();
    assert_eq!(cfg.mode, "off");
    assert!(!cfg.auto_connect_on_start);
    assert!(cfg.dpi_split_sni);
    assert_eq!(cfg.dpi_chunk_size, 2);
    assert!(cfg.block_lan_in_tor);
    assert!(cfg.tor_ephemeral_private);
    assert_eq!(cfg.tor_exit_country, "");

    let legacy = serde_json::from_str::<TunnelConfig>(r#"{"mode":"tor"}"#).unwrap();
    assert!(legacy.tor_ephemeral_private);
    let opt_out =
        serde_json::from_str::<TunnelConfig>(r#"{"mode":"tor","torEphemeralPrivate":false}"#)
            .unwrap();
    assert!(!opt_out.tor_ephemeral_private);

    let parsed = serde_json::from_str::<TunnelConfig>(
        r#"{"mode":"TOR","autoConnectOnStart":true,"dpiSplitSni":false,"dpiChunkSize":99,"blockLanInTor":false,"torExitCountry":"ca"}"#,
    )
    .unwrap()
    .sanitized();
    assert_eq!(parsed.mode, "tor");
    assert!(parsed.auto_connect_on_start);
    assert!(!parsed.dpi_split_sni);
    assert_eq!(parsed.dpi_chunk_size, 32);
    assert!(!parsed.block_lan_in_tor);
    assert_eq!(parsed.tor_exit_country, "CA");

    let doh_only = serde_json::from_str::<TunnelConfig>(r#"{"mode":"DoH"}"#)
        .unwrap()
        .sanitized();
    assert_eq!(doh_only.mode, "doh");

    let proxy_cfg = serde_json::from_str::<TunnelConfig>(
        r#"{"mode":"proxy","customProxyUrl":"  socks5://127.0.0.1:1080  "}"#,
    )
    .unwrap()
    .sanitized();
    assert_eq!(proxy_cfg.mode, "proxy");
    assert_eq!(proxy_cfg.custom_proxy_url, "socks5://127.0.0.1:1080");

    let invalid = serde_json::from_str::<TunnelConfig>(
        r#"{"mode":"invalid-mode","dpiChunkSize":0,"torExitCountry":"invalid","customProxyUrl":"ftp://bad"}"#,
    )
    .unwrap()
    .sanitized();
    assert_eq!(invalid.mode, "off");
    assert_eq!(invalid.dpi_chunk_size, 1);
    assert_eq!(invalid.tor_exit_country, "");
    assert_eq!(invalid.custom_proxy_url, "");

    let fastdpi_alias = serde_json::from_str::<TunnelConfig>(r#"{"mode":"fastdpi"}"#)
        .unwrap()
        .sanitized();
    assert_eq!(fastdpi_alias.mode, "fast-dpi");

    let custom_proxy_alias = serde_json::from_str::<TunnelConfig>(r#"{"mode":"custom-proxy"}"#)
        .unwrap()
        .sanitized();
    assert_eq!(custom_proxy_alias.mode, "proxy");

    let socks5_alias = serde_json::from_str::<TunnelConfig>(r#"{"mode":"SOCKS5"}"#)
        .unwrap()
        .sanitized();
    assert_eq!(socks5_alias.mode, "proxy");
}

#[test]
fn vault_health_report_serde_handles_short_ids_backward_compatibly() {
    let legacy = r#"{
        "score": 80,
        "totalEntries": 2,
        "weakCount": 1,
        "shortCount": 1,
        "reusedCount": 0,
        "oldCount": 0,
        "missingTotpCount": 2,
        "weakIds": ["a"],
        "reusedIds": [],
        "oldIds": []
    }"#;
    let parsed: VaultHealthReport = serde_json::from_str(legacy).unwrap();
    assert!(parsed.short_ids.is_empty());

    let with_short = VaultHealthReport {
        short_ids: vec!["a".into()],
        ..VaultHealthReport::default()
    };
    let serialized = serde_json::to_string(&with_short).unwrap();
    assert!(serialized.contains("\"shortIds\":[\"a\"]"));
}

#[test]
fn clear_browsing_data_options_supports_partition_range_and_storage_aliases() {
    let parsed: ClearBrowsingDataOptions = serde_json::from_str(
        r#"{"cookies":true,"storage":true,"range":"hour","partition":"persist:work"}"#,
    )
    .unwrap();
    assert!(parsed.cookies);
    assert!(!parsed.history);
    assert!(parsed.effective_local_storage());
    assert_eq!(parsed.effective_range_ms(), Some(3_600_000));
    assert_eq!(parsed.partition.as_deref(), Some("persist:work"));
    assert_eq!(ClearBrowsingDataOptions::default().partition, None);

    let explicit: ClearBrowsingDataOptions =
        serde_json::from_str(r#"{"range":"day","rangeMs":1234,"localStorage":true}"#).unwrap();
    assert_eq!(explicit.effective_range_ms(), Some(1234));
    assert!(explicit.effective_local_storage());

    let all_time: ClearBrowsingDataOptions =
        serde_json::from_str(r#"{"range":"all","history":true}"#).unwrap();
    assert_eq!(all_time.effective_range_ms(), None);
}

#[test]
fn aggressive_shield_defaults_enable_strict_flags_and_preserve_user_lists() {
    let agg = ShieldConfig::aggressive_defaults();
    assert!(agg.enabled);
    assert!(agg.strict_origin_isolation);
    assert!(agg.strict_tracking_prevention);
    assert!(agg.anti_fingerprint);
    assert!(agg.https_only);
    assert!(agg.block_third_party_cookies);
    assert!(agg.smartscreen_enabled);

    let mut cfg = ShieldConfig {
        enabled: false,
        https_only: false,
        custom_whitelist: vec!["docs.example".into()],
        doh_provider: "quad9".into(),
        ..ShieldConfig::default()
    };
    cfg.apply_aggressive_defaults();
    assert!(cfg.enabled);
    assert!(cfg.https_only);
    assert!(cfg.strict_origin_isolation);
    assert!(cfg.strict_tracking_prevention);
    assert_eq!(cfg.custom_whitelist, vec!["docs.example".to_string()]);
    assert_eq!(cfg.doh_provider, "quad9");
}
