//! Canonical `BrowserEngineBackend` abstraction and `CompositeEngineRouter` for Aether Browser.

#[cfg(any(test, feature = "test-utils"))]
pub mod mock;
pub mod router;
pub mod traits;
pub mod types;

pub use router::{CompositeEngineRouter, EngineRouteDecision, VmpDomainRule};
pub use traits::{BrowserEngineBackend, ExtensionHostBackend};
pub use types::{
    ContainerId, ContainerProxyPolicy, ContainerSpec, EngineCapabilities, EngineError, EngineKind,
    ExtensionInstallRequest, ExtensionSurfaceSpec, InstalledEngineExtension,
    NetworkInterceptDecision, NetworkInterceptor, NetworkRequestContext, NetworkResourceType,
    PhysicalRect, TabCreateSpec, TabLifecycleState,
};

#[cfg(test)]
mod tests {
    use super::mock::MockEngineBackend;
    use super::*;
    use std::sync::Arc;

    struct BlockingTrackerInterceptor;
    impl NetworkInterceptor for BlockingTrackerInterceptor {
        fn evaluate(&self, request: &NetworkRequestContext) -> NetworkInterceptDecision {
            if request.url.contains("tracker.example") {
                NetworkInterceptDecision::Block {
                    rule: Some("||tracker.example^".to_string()),
                }
            } else {
                NetworkInterceptDecision::Allow
            }
        }
    }

    fn sample_container(id: &str) -> ContainerSpec {
        ContainerSpec {
            id: ContainerId::new(id).unwrap(),
            name: "Personal".to_string(),
            is_private: false,
            strict_isolation: false,
            proxy_policy: ContainerProxyPolicy::LoopbackHttp {
                host: "127.0.0.1".to_string(),
                port: 9050,
                bypass_list: vec!["localhost".to_string()],
            },
            storage_partition: id.to_string(),
            webrtc_disable_non_proxied_udp: true,
        }
    }

    fn sample_rect() -> PhysicalRect {
        PhysicalRect {
            x: 240,
            y: 44,
            width: 1200,
            height: 856,
            scale_factor: 1.0,
        }
    }

    #[test]
    fn container_proxy_policy_rejects_non_loopback_hosts() {
        let bad = ContainerProxyPolicy::LoopbackHttp {
            host: "192.168.1.10".to_string(),
            port: 8080,
            bypass_list: Vec::new(),
        };
        assert!(matches!(bad.validate(), Err(EngineError::InvalidSpec(_))));

        let zero_port = ContainerProxyPolicy::LoopbackHttp {
            host: "127.0.0.1".to_string(),
            port: 0,
            bypass_list: Vec::new(),
        };
        assert!(matches!(
            zero_port.validate(),
            Err(EngineError::InvalidSpec(_))
        ));
    }

    #[test]
    fn vmp_domain_routing_covers_all_required_services() {
        let cef = Arc::new(MockEngineBackend::for_kind(EngineKind::CefChromeRuntime));
        let wv2 = Arc::new(MockEngineBackend::for_kind(EngineKind::WebView2));
        let router = CompositeEngineRouter::new(cef, Some(wv2));

        let vmp_urls = [
            ("https://www.netflix.com/watch/800", "Netflix"),
            ("https://open.spotify.com/playlist/123", "Spotify"),
            ("https://www.primevideo.com/detail/xyz", "Prime Video"),
            ("https://www.amazon.com/gp/video/storefront", "Prime Video"),
            ("https://www.disneyplus.com/home", "Disney+"),
            ("https://play.max.com/video/watch", "Max"),
            ("https://tv.apple.com/us/show/severance", "Apple TV+"),
        ];

        for (url, expected_service) in vmp_urls {
            let decision = router.decide_route(url);
            assert_eq!(decision.selected_engine, EngineKind::WebView2, "{url}");
            assert!(decision.is_vmp_fallback, "{url}");
            assert!(decision.vmp_supported, "{url}");
            assert_eq!(decision.matched_service.as_deref(), Some(expected_service));
            assert_eq!(
                decision.ux_badge_title.as_deref(),
                Some("Protected Media Mode")
            );
            assert!(decision.extensions_paused);
            assert!(decision.vault_active);
        }

        let normal = router.decide_route("https://www.amazon.com/dp/B000000");
        assert_eq!(normal.selected_engine, EngineKind::CefChromeRuntime);
        assert!(!normal.is_vmp_fallback);
        assert!(!normal.extensions_paused);

        // `*.spotify.com` must NOT match apex `spotify.com`, and `/gp/videogames` must NOT match `/gp/video`.
        assert!(
            !router
                .decide_route("https://spotify.com/about")
                .is_vmp_fallback
        );
        assert!(
            !router
                .decide_route("https://www.amazon.com/gp/videogames")
                .is_vmp_fallback
        );
        assert!(
            router
                .decide_route("https://www.amazon.de/gp/video/storefront")
                .is_vmp_fallback
        );
        assert!(
            router
                .decide_route("https://www.amazon.com.tr/gp/video")
                .is_vmp_fallback
        );
    }

    #[test]
    fn vmp_unavailable_reports_clear_metadata_when_no_fallback_backend() {
        let cef = Arc::new(MockEngineBackend::for_kind(EngineKind::CefChromeRuntime));
        let router = CompositeEngineRouter::new(cef, None);
        let decision = router.decide_route("https://www.netflix.com/");
        assert_eq!(decision.selected_engine, EngineKind::CefChromeRuntime);
        assert!(!decision.is_vmp_fallback);
        assert!(!decision.vmp_supported);
        assert_eq!(
            decision.ux_badge_title.as_deref(),
            Some("Protected Media Unavailable")
        );
    }

    #[test]
    fn composite_router_tab_lifecycle_and_cross_engine_handoff() {
        let cef = Arc::new(MockEngineBackend::for_kind(EngineKind::CefChromeRuntime));
        let wv2 = Arc::new(MockEngineBackend::for_kind(EngineKind::WebView2));
        let router = CompositeEngineRouter::new(cef.clone(), Some(wv2.clone()));

        let container = sample_container("ws-personal");
        router.ensure_container(&container).unwrap();

        let create = router
            .create_tab(TabCreateSpec {
                tab_id: "tab-1".to_string(),
                container_id: container.id.clone(),
                initial_url: "https://example.com".to_string(),
                bounds: sample_rect(),
                is_background: false,
                is_webui: false,
                user_agent_override: None,
            })
            .unwrap();
        assert_eq!(create.selected_engine, EngineKind::CefChromeRuntime);
        assert_eq!(cef.tab_count(), 1);
        assert_eq!(wv2.tab_count(), 0);

        // Navigate onto Netflix -> automatic handoff to WebView2 VMP fallback.
        let nav_vmp = router
            .navigate("tab-1", "https://www.netflix.com/browse")
            .unwrap();
        assert_eq!(nav_vmp.selected_engine, EngineKind::WebView2);
        assert!(nav_vmp.is_vmp_fallback);
        assert_eq!(router.owning_engine("tab-1").unwrap(), EngineKind::WebView2);
        assert_eq!(cef.tab_count(), 0);
        assert_eq!(wv2.tab_count(), 1);

        assert_eq!(
            router.suspend_tab("tab-1").unwrap(),
            TabLifecycleState::Suspended
        );
        assert_eq!(
            router.resume_tab("tab-1").unwrap(),
            TabLifecycleState::Active
        );
        assert!(router.capture_preview_png("tab-1", 320, 180).is_ok());
        assert_eq!(
            router.hibernate_tab("tab-1").unwrap(),
            TabLifecycleState::Hibernated
        );

        // Navigate back to standard web -> handoff back to CEF.
        let nav_back = router.navigate("tab-1", "https://rust-lang.org").unwrap();
        assert_eq!(nav_back.selected_engine, EngineKind::CefChromeRuntime);
        assert_eq!(cef.tab_count(), 1);
        assert_eq!(wv2.tab_count(), 0);

        router.destroy_tab("tab-1").unwrap();
        assert_eq!(cef.tab_count(), 0);
    }

    #[test]
    fn extension_host_and_network_interceptor_contracts() {
        let cef = Arc::new(MockEngineBackend::for_kind(EngineKind::CefChromeRuntime));
        let router = CompositeEngineRouter::new(cef.clone(), None);
        let container = sample_container("ws-work");
        router.ensure_container(&container).unwrap();

        let interceptor = Arc::new(BlockingTrackerInterceptor);
        router
            .set_network_interceptor(Some(interceptor.clone()))
            .unwrap();
        let req = NetworkRequestContext {
            url: "https://tracker.example/pixel.gif".to_string(),
            first_party_url: "https://news.example".to_string(),
            resource_type: NetworkResourceType::Image,
            container_id: container.id.clone(),
            tab_id: "tab-9".to_string(),
        };
        assert!(matches!(
            cef.interceptor().unwrap().evaluate(&req),
            NetworkInterceptDecision::Block { .. }
        ));

        let host = router.extension_host().expect("CEF exposes extension host");
        assert!(host.supports_mv2());
        let installed = host
            .load_extension(ExtensionInstallRequest {
                unpacked_dir: "/ext/ublock".to_string(),
                expected_chromium_id: Some("cjpalhdlnbpafiamejdnhcphjbkeiagm".to_string()),
                container_id: container.id.clone(),
                manifest_version: 2,
            })
            .unwrap();
        assert_eq!(installed.chromium_id, "cjpalhdlnbpafiamejdnhcphjbkeiagm");
        let popup = host
            .open_action_popup(&container.id, "cjpalhdlnbpafiamejdnhcphjbkeiagm")
            .unwrap();
        assert!(popup
            .surface_url
            .starts_with("chrome-extension://cjpalhdlnbpafiamejdnhcphjbkeiagm/"));
    }
}
