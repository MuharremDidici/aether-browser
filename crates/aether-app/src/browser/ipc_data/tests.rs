//! Unit tests for `ipc_data` validators, download tracking, CSS sanitization, and trim PID selection.

use super::bookmarks_history::{
    is_canonical_file_within_roots, is_download_deleted, mark_downloads_deleted,
    validate_bookmark_url, validate_http_https_url,
};
use super::boost_css::{
    append_zapper_selector_to_boost, compile_boost_css, sanitize_boost_css, sanitize_boost_selector,
};
use super::sessions_eco::select_safe_trim_pids;
use aether_core::models::{ProcessMetric, SiteBoostConfig};
use aether_core::telemetry::ProcessRole;
use std::collections::HashMap;
use std::path::PathBuf;

#[test]
fn validate_bookmark_url_allows_http_https_aether_and_rejects_xss_schemes() {
    assert_eq!(
        validate_bookmark_url("  https://rust-lang.org/learn  ").unwrap(),
        "https://rust-lang.org/learn"
    );
    assert_eq!(
        validate_bookmark_url("http://localhost:3000/").unwrap(),
        "http://localhost:3000/"
    );
    assert_eq!(
        validate_bookmark_url("aether://settings").unwrap(),
        "aether://settings"
    );

    assert!(validate_bookmark_url("").is_err());
    assert!(validate_bookmark_url("javascript:alert(1)").is_err());
    assert!(validate_bookmark_url("data:text/html,<script>alert(1)</script>").is_err());
    assert!(validate_bookmark_url("vbscript:msgbox(1)").is_err());
    assert!(validate_bookmark_url("file:///C:/Windows/System32").is_err());
    assert!(validate_bookmark_url("not a url").is_err());

    assert!(validate_http_https_url("https://example.com").is_ok());
    assert!(validate_http_https_url("aether://settings").is_err());
    assert!(validate_http_https_url("javascript:alert(1)").is_err());
}

#[test]
fn canonical_file_containment_rejects_sibling_prefix_and_outside_files() {
    let base = std::env::temp_dir().join(format!(
        "aether-root-contain-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let root_ok = base.join("downloads");
    let root_sibling = base.join("downloads_evil");
    std::fs::create_dir_all(&root_ok).unwrap();
    std::fs::create_dir_all(&root_sibling).unwrap();

    let good_file = root_ok.join("report.pdf");
    let sibling_file = root_sibling.join("secret.txt");
    std::fs::write(&good_file, b"ok").unwrap();
    std::fs::write(&sibling_file, b"nope").unwrap();

    let canon_good = good_file.canonicalize().unwrap();
    let canon_sibling = sibling_file.canonicalize().unwrap();
    let roots: Vec<PathBuf> = vec![root_ok.clone()];

    assert!(is_canonical_file_within_roots(&canon_good, &roots));
    assert!(!is_canonical_file_within_roots(&canon_sibling, &roots));
    assert!(!is_canonical_file_within_roots(
        &root_ok.canonicalize().unwrap(),
        &roots
    ));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn deleted_download_ids_prevent_late_callback_resurrection() {
    let id = format!("dl-test-{}", uuid::Uuid::new_v4());
    assert!(!is_download_deleted(&id));
    mark_downloads_deleted([id.clone()]);
    assert!(is_download_deleted(&id));
}

#[test]
fn sanitize_boost_css_blocks_obfuscated_imports_urls_and_preserves_content_strings() {
    // Comments & \xx CSS hex escapes must not bypass expression() / -moz-binding
    let obfuscated = r#"
        div { width: exp/*comment*/ression(alert(1)); }
        span { width: \65\78pression(alert(2)); }
        p { behavior: url(https://evil.test/x.htc); -moz-\62inding: url(//evil.test/b.xml); }
    "#;
    let out_obf = sanitize_boost_css(obfuscated);
    let lower_obf = out_obf.to_ascii_lowercase();
    assert!(!lower_obf.contains("expression("));
    assert!(!lower_obf.contains("behavior:"));
    assert!(!lower_obf.contains("-moz-binding"));
    assert!(!lower_obf.contains("evil.test"));

    // Multiline @import and external url(http/https/protocol-relative) must be stripped
    let multiline_import = "@im/*x*/port\n  url(\n  \"https://evil.example/a.css\"\n);\nbody { color: #fff; background: url(\"https://tracker.example/px.png\"); mask: url(//cdn.evil/m.png); clip-path: url(#safe-clip); }";
    let out_imp = sanitize_boost_css(multiline_import);
    assert!(!out_imp.to_ascii_lowercase().contains("@import"));
    assert!(!out_imp.contains("evil.example"));
    assert!(!out_imp.contains("tracker.example"));
    assert!(!out_imp.contains("cdn.evil"));
    assert!(out_imp.contains("color: #fff;"));
    assert!(out_imp.contains("url(#safe-clip)"));

    // Quoted content: "..." strings (including tags / unicode escapes) must remain intact
    let quoted =
        r#".badge::before { content: "<tag> \2022 @import url(https://ok)"; color: red; }</style>"#;
    let out_q = sanitize_boost_css(quoted);
    assert!(out_q.contains(r#"content: "<tag> \2022 @import url(https://ok)";"#));
    assert!(!out_q.to_ascii_lowercase().contains("</style>"));
}

#[test]
fn select_safe_trim_pids_excludes_host_chrome_gpu_and_active_tabs() {
    let host_pid = 1000;
    let mut roles = HashMap::new();
    roles.insert(host_pid, ProcessRole::Browser);
    roles.insert(1001, ProcessRole::Browser); // Chrome UI browser
    roles.insert(1002, ProcessRole::Renderer); // Chrome UI renderer
    roles.insert(1003, ProcessRole::Gpu); // GPU
    roles.insert(1004, ProcessRole::Utility); // Network utility
    roles.insert(2001, ProcessRole::Renderer); // Active tab renderer
    roles.insert(2002, ProcessRole::Renderer); // Split-visible tab renderer
    roles.insert(2003, ProcessRole::Renderer); // Background tab renderer
    roles.insert(2004, ProcessRole::Renderer); // Suspended background tab renderer

    let mut tab_map = HashMap::new();
    tab_map.insert(2001, ("tab-active".into(), "Active".into()));
    tab_map.insert(2002, ("tab-split".into(), "Split".into()));
    tab_map.insert(2003, ("tab-bg".into(), "Background".into()));
    tab_map.insert(2004, ("tab-susp".into(), "Suspended".into()));

    let metrics_processes = vec![
        ProcessMetric {
            pid: 2005,
            name: "msedgewebview2.exe".into(),
            proc_type: "Renderer".into(),
            memory_kb: 50_000,
            cpu_percent: 0.1,
            tab_id: Some("tab-bg-2".into()),
            tab_title: Some("BG 2".into()),
        },
        ProcessMetric {
            pid: 1003,
            name: "msedgewebview2.exe".into(),
            proc_type: "GPU".into(),
            memory_kb: 80_000,
            cpu_percent: 1.0,
            tab_id: None,
            tab_title: None,
        },
    ];

    let chrome_pids = vec![(1001, "browser".into()), (1002, "renderer".into())];
    let visible = vec!["tab-active".to_string(), "tab-split".to_string()];

    let mut pids = select_safe_trim_pids(
        &roles,
        &tab_map,
        &metrics_processes,
        &visible,
        Some("tab-active"),
        &chrome_pids,
        host_pid,
    );
    pids.sort_unstable();
    assert_eq!(pids, vec![2003, 2004, 2005]);
}

#[test]
fn zapper_selector_sanitizes_and_compiles_display_none_boost_css() {
    assert_eq!(sanitize_boost_selector("  .ad-banner  "), ".ad-banner");
    assert!(sanitize_boost_selector(".evil { color: red; }").is_empty());
    assert!(sanitize_boost_selector("@import url(https://evil.test)").is_empty());
    assert!(sanitize_boost_selector("</style><script>").is_empty());

    let (cfg, sel, css) = append_zapper_selector_to_boost(
        "https://example.com",
        Some(SiteBoostConfig {
            host: "https://example.com".into(),
            enabled: false,
            font_family: Some("Inter, sans-serif".into()),
            ..Default::default()
        }),
        "#cookie-wall",
    )
    .expect("valid zapper selector compiles");
    assert!(cfg.enabled);
    assert_eq!(sel, "#cookie-wall");
    assert_eq!(cfg.hidden_selectors, vec!["#cookie-wall".to_string()]);
    assert!(css.contains("#cookie-wall { display: none !important; }"));
    assert!(css.contains("font-family: Inter, sans-serif !important;"));

    // Duplicate selector is not added twice
    let (cfg2, _, _) =
        append_zapper_selector_to_boost("https://example.com", Some(cfg), "#cookie-wall").unwrap();
    assert_eq!(cfg2.hidden_selectors.len(), 1);
    assert!(!compile_boost_css(&cfg2, None).is_empty());
}
