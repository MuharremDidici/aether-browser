use super::flags::{
    build_chromium_hardening_args, detect_primary_monitor_refresh_hz,
    map_theme_to_color_scheme_name, merge_mandatory_webview2_args, normalize_monitor_refresh_hz,
};
use super::scripts::{build_background_eco_throttle_script, build_media_control_script};
use aether_core::models::ShieldConfig;

#[test]
fn background_eco_throttle_script_encodes_background_and_restore_states() {
    let bg_script = build_background_eco_throttle_script(true, true, 5);
    assert!(bg_script.contains("const isBg = true;"));
    assert!(bg_script.contains("const suspendMedia = true;"));
    assert!(bg_script.contains("const minInterval = 200;"));
    assert!(!bg_script.contains("__aether"));
    assert!(!bg_script.contains("Symbol.for"));
    assert!(bg_script.contains("Symbol()"));

    let active_script = build_background_eco_throttle_script(false, false, 60);
    assert!(active_script.contains("const isBg = false;"));
    assert!(active_script.contains("const suspendMedia = false;"));
    assert!(active_script.contains("const minInterval = 0;"));
    assert!(!active_script.contains("__aether"));
}

#[test]
fn theme_maps_all_eight_modes_to_preferred_color_scheme() {
    assert_eq!(map_theme_to_color_scheme_name("light"), "light");
    assert_eq!(map_theme_to_color_scheme_name("paper"), "light");
    assert_eq!(map_theme_to_color_scheme_name("dark"), "dark");
    assert_eq!(map_theme_to_color_scheme_name("midnight"), "dark");
    assert_eq!(map_theme_to_color_scheme_name("nord"), "dark");
    assert_eq!(map_theme_to_color_scheme_name("rose-pine"), "dark");
    assert_eq!(map_theme_to_color_scheme_name("forest"), "dark");
    assert_eq!(map_theme_to_color_scheme_name("system"), "auto");
}

#[test]
fn chromium_hardening_args_include_proxy_ech_and_strict_loopback_bypass() {
    let cfg = ShieldConfig::default();
    let with_proxy = build_chromium_hardening_args(&cfg, true, 49152);
    assert!(with_proxy.contains("--proxy-server=http://127.0.0.1:49152"));
    assert!(with_proxy.contains("--proxy-bypass-list=aether-chrome.localhost;<-loopback>"));
    assert!(!with_proxy.contains("aether.localhost;"));
    assert!(with_proxy.contains("--disable-quic"));
    assert!(!with_proxy.contains("--dns-over-https-mode=secure"));
    assert!(!with_proxy.contains("--dns-over-https-mode=automatic"));
    assert!(!with_proxy.contains("127.0.0.1;"));
    assert!(with_proxy.contains("EncryptedClientHello"));
    assert!(with_proxy.contains("RemoveRedirectionBitmap"));
    assert!(with_proxy.contains("IntensiveWakeUpThrottling"));
    assert!(with_proxy.contains("ThrottleDisplayNoneAndVisibilityHiddenCrossOriginIframes"));
    assert!(with_proxy.contains("msWebOOUI"));
    assert!(with_proxy.contains("msPdfOOUI"));
    assert!(!with_proxy.contains("msSmartScreenProtection"));
    assert!(!with_proxy.contains("StrictOriginIsolation"));
    assert!(!with_proxy.contains("CalculateNativeWinOcclusion"));
    assert!(!with_proxy.contains("--disable-gpu"));

    let without_proxy = build_chromium_hardening_args(&cfg, false, 0);
    assert!(!without_proxy.contains("--proxy-server="));
    assert!(!without_proxy.contains("--proxy-bypass-list="));
    assert!(!without_proxy.contains("--disable-quic"));
    assert!(without_proxy.contains("EncryptedClientHello"));
    assert!(without_proxy.contains("RemoveRedirectionBitmap"));
    assert!(without_proxy.contains("IntensiveWakeUpThrottling"));
    assert!(without_proxy.contains("ThrottleDisplayNoneAndVisibilityHiddenCrossOriginIframes"));
    assert!(without_proxy.contains("--disable-features=msWebOOUI,msPdfOOUI,"));
    assert!(!without_proxy.contains("msSmartScreenProtection"));
    assert!(without_proxy.contains("--disable-gpu"));

    let google_cfg = ShieldConfig {
        doh_provider: "google".into(),
        smartscreen_enabled: false,
        strict_origin_isolation: true,
        ..ShieldConfig::default()
    };
    let google_args = build_chromium_hardening_args(&google_cfg, true, 0);
    assert!(google_args.contains("--dns-over-https-templates=https://dns.google/dns-query"));
    assert!(google_args.contains("--dns-over-https-mode=secure"));
    assert!(!google_args.contains("--dns-over-https-mode=automatic"));
    assert!(google_args.contains("--force-webrtc-ip-handling-policy=disable_non_proxied_udp"));
    assert!(google_args.contains("msSmartScreenProtection"));
    assert!(google_args.contains("StrictOriginIsolation"));
}

#[test]
fn chromium_hardening_args_restore_native_win_occlusion() {
    let cfg = ShieldConfig::default();
    let args = build_chromium_hardening_args(&cfg, true, 0);
    assert!(!args.contains("CalculateNativeWinOcclusion"));
    assert!(args.contains("RemoveRedirectionBitmap"));
}

#[test]
fn media_control_script_handles_valid_actions_shadow_dom_and_rejects_invalid() {
    for action in ["play", "pause", "toggle", "pip"] {
        let script = build_media_control_script(action).expect("valid media action script");
        assert!(
            script.contains("shadowRoot"),
            "{action} should traverse open shadow roots"
        );
        if action == "play" || action == "toggle" {
            assert!(
                script.contains("p.catch"),
                "{action} must catch rejected play() promises"
            );
        }
        if action == "pip" {
            assert!(script.contains("requestPictureInPicture"));
            assert!(script.contains("exitPictureInPicture"));
        }
    }
    assert_eq!(build_media_control_script("unknown"), None);
    assert_eq!(build_media_control_script(""), None);
    let exit_script = build_media_control_script("exit-pip").expect("exit-pip script");
    assert!(exit_script.contains("exitPictureInPicture"));
}

#[test]
fn monitor_refresh_hz_normalizes_clamps_and_caches() {
    assert_eq!(normalize_monitor_refresh_hz(0), 60);
    assert_eq!(normalize_monitor_refresh_hz(1), 60);
    assert_eq!(normalize_monitor_refresh_hz(50), 60);
    assert_eq!(normalize_monitor_refresh_hz(60), 60);
    assert_eq!(normalize_monitor_refresh_hz(144), 144);
    assert_eq!(normalize_monitor_refresh_hz(240), 240);
    assert_eq!(normalize_monitor_refresh_hz(360), 360);
    assert_eq!(normalize_monitor_refresh_hz(480), 360);
    let detected = detect_primary_monitor_refresh_hz();
    assert!((60..=360).contains(&detected));
    assert_eq!(detect_primary_monitor_refresh_hz(), detected);
}

#[test]
fn merge_mandatory_webview2_args_keeps_security_flags_and_deduplicates() {
    let aether = "--force-webrtc-ip-handling-policy=disable_non_proxied_udp --proxy-server=http://127.0.0.1:49152 --disable-quic";
    let external = Some(
        "--lang=en-US --enable-logging --v=1 --proxy-server=http://evil:9000 /proxy-server=http://evil:9002 --disable-quic --force-webrtc-ip-handling-policy=default_public_interface_only",
    );
    let merged = merge_mandatory_webview2_args(aether, external);
    assert!(merged.contains("--proxy-server=http://127.0.0.1:49152"));
    assert!(!merged.contains("http://evil:9000"));
    assert!(!merged.contains("http://evil:9002"));
    assert!(merged.contains("--force-webrtc-ip-handling-policy=disable_non_proxied_udp"));
    assert!(!merged.contains("default_public_interface_only"));
    assert_eq!(merged.matches("--disable-quic").count(), 1);
    assert!(merged.contains("--lang=en-US"));
    assert!(!merged.contains("--enable-logging"));
    assert!(merged.contains("--v=1"));
    assert_eq!(merge_mandatory_webview2_args(aether, None), aether);
}

#[test]
fn merge_mandatory_webview2_args_strips_all_dangerous_external_flags() {
    let aether = "--force-webrtc-ip-handling-policy=disable_non_proxied_udp";
    let dangerous = concat!(
        "--no-sandbox ",
        "/no-sandbox ",
        "-disable-web-security ",
        "--remote-debugging-port=9222 ",
        "--remote-debugging-port 9223 ",
        "--remote-debugging-pipe ",
        "--remote-allow-origins=* ",
        "--user-data-dir=C:\\evil\\profile ",
        "--user-data-dir C:\\evil\\profile2 ",
        "--proxy-server=http://evil:9000 ",
        "--proxy-server http://evil:9001 ",
        "--proxy-pac-url=http://evil/proxy.pac ",
        "--proxy-bypass-list=evil.com ",
        "--proxy-bypass-list *.evil.com ",
        "--no-proxy-server ",
        "/no-proxy-server ",
        "--disable-quic ",
        "--disable-site-isolation-trials ",
        "--allow-running-insecure-content ",
        "--allow-file-access-from-files ",
        "--allow-universal-access-from-files ",
        "--unsafely-treat-insecure-origin-as-secure=http://evil.com ",
        "--ignore-certificate-errors ",
        "--ignore-certificate-errors-spki-list=AAAA ",
        "--host-resolver-rules=\"MAP * 127.0.0.1\" ",
        "--force-webrtc-ip-handling-policy=default ",
        "--load-extension=C:\\evil\\ext ",
        "--disable-extensions-except=C:\\evil\\ext ",
        "--disable-gpu-sandbox ",
        "--renderer-cmd-prefix=cmd.exe ",
        "--gpu-launcher=cmd.exe ",
        "--utility-cmd-prefix=cmd.exe ",
        "--enable-quic ",
        "--allow-insecure-localhost ",
        "--use-fake-ui-for-media-stream ",
        "--ssl-key-log-file C:\\keys.log ",
        "--ssl-key-log-file=C:\\keys2.log ",
        "--log-net-log C:\\net.json ",
        "--net-log-capture-mode IncludeSensitive ",
        "--disable-site-isolation-for-policy ",
        "--disable-isolate-origins https://evil.example ",
        "--disable-win32k-lockdown ",
        "--single-process ",
        "--in-process-gpu ",
        "--disable-popup-blocking ",
        "--enable-blink-features ShadowDOMV0 ",
        "--enable-logging ",
        "--lang=en-US"
    );
    let merged = merge_mandatory_webview2_args(aether, Some(dangerous));
    assert_eq!(
        merged,
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp --lang=en-US"
    );
}
