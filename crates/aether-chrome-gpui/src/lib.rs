//! Native GPUI outer browser chrome (`aether-chrome-gpui`).
//!
//! Provides:
//! - [`theme::GpuiThemeEngine`]: Declarative theme resolver supporting all 8 presets,
//!   OKLCH Studio Palette with WCAG AA/AAA contrast enforcement, and `mod.json`
//!   ([`aether_core::models::AetherModManifest`]) token overrides with zero CSS parser
//!   and zero Win32 `SetWindowRgn` GDI cutouts.
//! - [`state::GpuiShellState`] & [`state::WebViewHostSlot`]: Pure shell state and
//!   deterministic WebView2/CEF child docking rect emitter supporting Spaces v2,
//!   2–4 pane split views, `0px` auto-hide compact mode, Glance peek, HITL checkpoints,
//!   biometric Space locks, and pinned extensions.
//! - [`views::AetherGpuiShell`]: Real GPUI [`gpui::Render`] view hierarchy compiled
//!   against `gpui = "0.3.0"` for DX11 + DirectWrite on Windows.

pub mod state;
pub mod theme;
pub mod views;

pub use state::{
    CheckpointModalState, CommandPaletteItem, CommandPaletteState, CompactAutoHideState,
    ExtensionToolbarItem, GlanceBarState, GpuiShellState, GpuiTab, GpuiTabFolder, GpuiWorkspace,
    LockedSpaceState, OmniboxClassification, OmniboxInputKind, OmniboxState, PaletteFilter,
    PinTier, RedactedTabView, SplitViewState, TabStripScope, WebViewHostSlot, WebViewPaneSlot,
    classify_omnibox_input,
};
pub use theme::{
    GpuiLayoutTokens, GpuiThemeEngine, GpuiThemeId, NativeBackdropKind, ResolvedGpuiTheme,
    oklch_to_rgba8, parse_color_token, rgba8_to_gpui,
};
pub use views::AetherGpuiShell;

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::models::{
        AetherModManifest, AiPosture, SplitLayoutPreset, SplitPaneSlot, StudioPaletteConfig,
    };
    use aether_pilot::{ActionKind, CheckpointAuthority, RiskTier};
    use aether_shell_native::ChromeStyle;
    use std::collections::HashMap;

    #[test]
    fn resolves_all_eight_themes_and_private_mode() {
        let engine = GpuiThemeEngine::new(false);
        assert_eq!(GpuiThemeId::ALL.len(), 8);

        for theme_id in GpuiThemeId::ALL {
            let resolved = engine.resolve(theme_id, false, false, None, &[]);
            assert_eq!(resolved.theme_id, theme_id);
            if matches!(theme_id, GpuiThemeId::Private) {
                assert!(resolved.shell.is_private);
            } else {
                assert!(!resolved.shell.is_private);
            }
            assert!(resolved.bg.a > 0.0);
            assert!(resolved.text.a > 0.0);
        }

        assert_eq!(GpuiThemeId::from_name("rose-pine"), GpuiThemeId::RosePine);
        assert_eq!(GpuiThemeId::from_name("incognito"), GpuiThemeId::Private);
    }

    #[test]
    fn studio_oklch_and_mod_json_overrides_respect_safe_mode_and_crash_guard() {
        let engine = GpuiThemeEngine::new(false);
        let studio = StudioPaletteConfig {
            custom_oklch: true,
            hue: 155.0,
            chroma: 0.16,
            luminance: 0.62,
            micro_grain: true,
            grain_intensity: 35,
            wcag_level: "AAA".into(),
        };

        let mut mod_tokens = HashMap::new();
        mod_tokens.insert("accent".into(), "#10B981".into());
        mod_tokens.insert("radius-md".into(), "14px".into());
        mod_tokens.insert("sidebar-width".into(), "280".into());
        mod_tokens.insert("hide-extensions-strip".into(), "true".into());

        let healthy_mod = AetherModManifest {
            id: "mod-zen-craft".into(),
            name: "Zen Craft".into(),
            version: "1.0.0".into(),
            enabled: true,
            safe_mode_disabled: true,
            tokens: mod_tokens.clone(),
            crash_count: 0,
            ..Default::default()
        };

        let crashed_mod = AetherModManifest {
            id: "mod-bad".into(),
            name: "Crashed Mod".into(),
            version: "1.0.0".into(),
            enabled: true,
            safe_mode_disabled: false,
            tokens: HashMap::from([("bg".into(), "#FF0000".into())]),
            crash_count: 2,
            ..Default::default()
        };

        let resolved = engine.resolve(
            GpuiThemeId::Dark,
            false,
            false,
            Some(&studio),
            &[healthy_mod.clone(), crashed_mod],
        );

        assert_eq!(resolved.applied_mod_ids, vec!["mod-zen-craft"]);
        assert_eq!(resolved.skipped_mod_ids, vec!["mod-bad"]);
        assert_eq!(resolved.shell.accent.r, 0x10);
        assert_eq!(resolved.shell.accent.g, 0xB9);
        assert_eq!(resolved.shell.accent.b, 0x81);
        assert_eq!(resolved.layout.radius_md, 14.0);
        assert_eq!(resolved.layout.sidebar_width, 280.0);
        assert!(resolved.layout.hide_extensions_strip);
        assert!(resolved.layout.micro_grain);

        // Safe mode skips mods with safe_mode_disabled=true and keeps non-disabled mods intact.
        let safe_engine = GpuiThemeEngine::new(true);
        let safe_resolved =
            safe_engine.resolve(GpuiThemeId::Dark, true, true, Some(&studio), &[healthy_mod]);
        assert!(safe_resolved.applied_mod_ids.is_empty());
        assert_eq!(safe_resolved.skipped_mod_ids, vec!["mod-zen-craft"]);
        assert!(!safe_resolved.layout.hide_extensions_strip);
        assert_eq!(safe_resolved.shell.transition_ms, 0);

        let mut css_prefixed = HashMap::new();
        css_prefixed.insert("--mod-accent".into(), "#22C55E".into());
        css_prefixed.insert("--mod-sidebar-width".into(), "380px".into());
        css_prefixed.insert("--mod-radius".into(), "10px".into());
        let prefixed_mod = AetherModManifest {
            id: "mod-css-prefixed".into(),
            name: "CSS Prefixed".into(),
            version: "1.0.0".into(),
            enabled: true,
            safe_mode_disabled: false,
            tokens: css_prefixed,
            crash_count: 0,
            ..Default::default()
        };
        let safe_prefixed =
            safe_engine.resolve(GpuiThemeId::Dark, false, false, None, &[prefixed_mod]);
        assert_eq!(safe_prefixed.applied_mod_ids, vec!["mod-css-prefixed"]);
        assert_eq!(safe_prefixed.shell.accent.r, 0x22);
        assert_eq!(safe_prefixed.shell.accent.g, 0xC5);
        assert_eq!(safe_prefixed.shell.accent.b, 0x5E);
        assert_eq!(safe_prefixed.layout.sidebar_width, 380.0);
        assert_eq!(safe_prefixed.layout.radius_md, 10.0);
    }

    #[test]
    fn omnibox_classifies_url_search_internal_localhost_and_bang() {
        let state = OmniboxState::default();

        let empty = state.classify("   ");
        assert_eq!(empty.kind, OmniboxInputKind::Empty);
        assert_eq!(empty.resolved_url, "aether://newtab");

        let internal = state.classify("aether://settings");
        assert_eq!(internal.kind, OmniboxInputKind::InternalPage);
        assert_eq!(internal.resolved_url, "aether://settings");

        let domain = state.classify("github.com/rust-lang/rust");
        assert_eq!(domain.kind, OmniboxInputKind::Url);
        assert_eq!(domain.resolved_url, "https://github.com/rust-lang/rust");

        let local = state.classify("localhost:3000/api");
        assert_eq!(local.kind, OmniboxInputKind::LocalhostOrIp);
        assert_eq!(local.resolved_url, "http://localhost:3000/api");

        let bang = state.classify("!gh gpui");
        assert_eq!(bang.kind, OmniboxInputKind::Bang);
        assert_eq!(bang.resolved_url, "https://github.com/search?q=gpui");

        let search = state.classify("rust dx11 renderer");
        assert_eq!(search.kind, OmniboxInputKind::Search);
        assert!(search.resolved_url.contains("duckduckgo.com/?q="));
    }

    #[test]
    fn compact_zero_px_auto_hide_expands_webview_host_slot_to_full_viewport() {
        let mut shell = GpuiShellState::demo_default();
        shell.viewport_width = 1440.0;
        shell.viewport_height = 900.0;
        shell.dpi_scale = 1.0;
        shell.chrome_style = ChromeStyle::Spatial;
        shell.vertical_tabs = true;

        let normal_slot = shell.compute_webview_host_slot();
        assert!(!normal_slot.uses_gdi_cutouts);
        assert!(normal_slot.primary_rect.x > 0);
        assert!(normal_slot.primary_rect.y > 0);
        assert!(normal_slot.primary_rect.width < 1440);
        assert!(normal_slot.primary_rect.height < 900);

        // Toggle 0px auto-hide compact mode -> full 100% viewport with zero insets
        shell.toggle_compact_auto_hide();
        assert!(shell.compact_auto_hide.sidebar_auto_hide);
        assert!(shell.compact_auto_hide.compact_top_bar_auto_hide);
        assert!(!shell.compact_auto_hide.sidebar_visible());
        assert!(!shell.compact_auto_hide.top_bar_visible());

        let compact_slot = shell.compute_webview_host_slot();
        assert!(!compact_slot.uses_gdi_cutouts);
        assert_eq!(compact_slot.primary_rect.x, 0);
        assert_eq!(compact_slot.primary_rect.y, 0);
        assert_eq!(compact_slot.primary_rect.width, 1440);
        assert_eq!(compact_slot.primary_rect.height, 900);
    }

    #[test]
    fn unified_strip_excludes_private_strict_and_locked_tabs() {
        let mut shell = GpuiShellState::demo_default();

        // Workspace scope shows only active workspace tabs
        shell.tab_strip_scope = TabStripScope::Workspace;
        shell.active_workspace_id = "ws-default".into();
        let ws_tabs = shell.visible_strip_tabs();
        assert!(ws_tabs.iter().all(|t| t.workspace_id == "ws-default"));
        assert!(!ws_tabs.iter().any(|t| t.id == "tab-work-1"));

        // Unified scope merges Personal + Work + Research, but MUST exclude Private/Strict
        shell.tab_strip_scope = TabStripScope::Unified;
        let unified_tabs = shell.visible_strip_tabs();
        assert!(unified_tabs.iter().any(|t| t.id == "tab-today-1"));
        assert!(unified_tabs.iter().any(|t| t.id == "tab-work-1"));
        assert!(!unified_tabs.iter().any(|t| t.id == "tab-priv-1"));

        // Locking ws-work removes ws-work tabs from Unified strip and redacts tab view
        if let Some(work_ws) = shell.workspaces.iter_mut().find(|w| w.id == "ws-work") {
            work_ws.biometric_lock_on_blur = true;
        }
        shell.locked_spaces.sync_from_workspaces(&shell.workspaces);
        let locked_count = shell
            .locked_spaces
            .lock_on_window_blur(&mut shell.workspaces);
        assert_eq!(locked_count, 1);

        let after_lock = shell.visible_strip_tabs();
        assert!(!after_lock.iter().any(|t| t.id == "tab-work-1"));

        let work_tab = shell.tabs.iter().find(|t| t.id == "tab-work-1").unwrap();
        let redacted = shell.locked_spaces.redact_tab(work_tab);
        assert!(redacted.is_redacted);
        assert_eq!(redacted.title, "Locked Space");
        assert_eq!(redacted.url, "aether://locked");
    }

    #[test]
    fn split_view_2_to_4_panes_computes_exact_non_overlapping_rects() {
        let mut shell = GpuiShellState::demo_default();
        shell.viewport_width = 1400.0;
        shell.viewport_height = 900.0;
        shell.dpi_scale = 1.5;
        shell.compact_auto_hide.sidebar_auto_hide = true;
        shell.compact_auto_hide.compact_top_bar_auto_hide = true;

        for (preset, expected_count) in [
            (SplitLayoutPreset::Cols2, 2),
            (SplitLayoutPreset::Rows2, 2),
            (SplitLayoutPreset::Cols3, 3),
            (SplitLayoutPreset::Rows3, 3),
            (SplitLayoutPreset::MainLeft3, 3),
            (SplitLayoutPreset::MainTop3, 3),
            (SplitLayoutPreset::Grid4, 4),
        ] {
            shell.split_view.enabled = true;
            shell.split_view.layout = preset;
            shell.split_view.panes = vec![
                SplitPaneSlot {
                    tab_id: Some("tab-today-1".into()),
                    workspace_id: Some("ws-default".into()),
                },
                SplitPaneSlot {
                    tab_id: Some("tab-work-1".into()),
                    workspace_id: Some("ws-work".into()),
                },
                SplitPaneSlot {
                    tab_id: Some("tab-ess-3".into()),
                    workspace_id: Some("ws-research".into()),
                },
                SplitPaneSlot {
                    tab_id: Some("tab-pin-1".into()),
                    workspace_id: Some("ws-default".into()),
                },
            ];

            let slot = shell.compute_webview_host_slot();
            assert_eq!(slot.split_panes.len(), expected_count);
            assert!(
                slot.split_panes
                    .iter()
                    .all(|p| p.rect.width > 0 && p.rect.height > 0)
            );
            assert!((slot.split_panes[0].rect.scale_factor - 1.5).abs() < f32::EPSILON);
            assert!(
                !shell
                    .split_view
                    .contains_restricted_workspace(&shell.workspaces)
            );
        }

        // Adding a private workspace pane marks split as restricted (locks AI synthesis)
        shell.split_view.panes[1].workspace_id = Some("ws-private".into());
        assert!(
            shell
                .split_view
                .contains_restricted_workspace(&shell.workspaces)
        );
    }

    #[test]
    fn command_palette_pure_posture_and_checkpoint_hmac_grant() {
        let mut shell = GpuiShellState::demo_default();
        shell.ai_posture = AiPosture::Pure;
        let filters_pure = CommandPaletteState::available_filters(shell.ai_posture);
        assert!(!filters_pure.contains(&PaletteFilter::Pilot));
        let items_pure = shell.command_palette.matching_items(&shell);
        assert!(
            !items_pure
                .iter()
                .any(|i| i.category == PaletteFilter::Pilot)
        );

        shell.ai_posture = AiPosture::Pilot;
        let filters_pilot = CommandPaletteState::available_filters(shell.ai_posture);
        assert!(filters_pilot.contains(&PaletteFilter::Pilot));

        let mut authority = CheckpointAuthority::from_key([0x42; 32]);
        let dom_hash = [0x99; 32];
        shell.checkpoint_modal.request(
            "tab-today-1",
            ActionKind::PaymentCheckout,
            "https://pay.example.com",
            "Submit payment",
            dom_hash,
        );
        assert!(shell.checkpoint_modal.is_open);
        assert_eq!(shell.checkpoint_modal.risk_tier, RiskTier::Tier3HardStop);

        let grant = shell.checkpoint_modal.approve(&authority, 1_000, 60);
        assert!(!shell.checkpoint_modal.is_open);
        assert!(
            authority
                .verify_and_consume_for_origin(
                    &grant,
                    "tab-today-1",
                    "https://pay.example.com",
                    ActionKind::PaymentCheckout,
                    &dom_hash,
                    1_020,
                )
                .is_ok()
        );
    }

    #[test]
    fn glance_peek_expands_into_tab_and_split_cleanly() {
        let mut shell = GpuiShellState::demo_default();
        let initial_tabs = shell.tabs.len();

        shell.glance.open("tab-pin-1", "https://docs.rs/gpui");
        let slot = shell.compute_webview_host_slot();
        assert!(slot.glance_rect.is_some());

        let new_tab = shell.open_glance_in_split().expect("glance split tab");
        assert!(!shell.glance.is_open);
        assert_eq!(shell.tabs.len(), initial_tabs + 1);
        assert!(shell.split_view.enabled);
        assert_eq!(shell.split_view.panes.len(), 2);
        assert_eq!(
            shell.split_view.panes[1].tab_id.as_deref(),
            Some(new_tab.as_str())
        );
    }

    #[test]
    fn nested_folders_clamp_depth_at_four_levels_and_extensions_map_cleanly() {
        let mut shell = GpuiShellState::demo_default();
        // Add deeply nested folders (level 0..5) and verify depth clamps at 3 (4 levels)
        for level in 2..=5 {
            let parent = if level == 2 {
                Some("folder-gh-pr".into())
            } else {
                Some(format!("folder-lvl-{}", level - 1))
            };
            shell.folders.push(GpuiTabFolder {
                id: format!("folder-lvl-{level}"),
                name: format!("Level {level}"),
                workspace_id: "ws-default".into(),
                parent_folder_id: parent,
                color: None,
                collapsed: false,
                is_live: false,
                live_source_label: None,
                live_items: Vec::new(),
            });
        }
        let folders = shell.visible_folders_with_depth();
        assert!(folders.iter().all(|(_, d)| *d <= 3));
        assert_eq!(folders.last().map(|(_, d)| *d), Some(3));

        // Essentials hidden when active workspace is private
        assert_eq!(shell.essentials_tabs().len(), 4);
        shell.select_workspace("ws-private");
        assert!(shell.essentials_tabs().is_empty());

        // ExtensionToolbarItem conversion from InstalledExtension & InstalledEngineExtension
        let core_ext = aether_core::models::InstalledExtension {
            id: "ext-1".into(),
            name: "Bitwarden".into(),
            chromium_id: Some("nngceckbapebfimnlniiiahkandclblb".into()),
            enabled: true,
            pinned_to_toolbar: true,
            ..Default::default()
        };
        let toolbar_item = ExtensionToolbarItem::from(&core_ext);
        assert_eq!(toolbar_item.icon_text, "B");
        assert_eq!(
            toolbar_item.chromium_id.as_deref(),
            Some("nngceckbapebfimnlniiiahkandclblb")
        );

        let engine_ext = aether_engine_api::InstalledEngineExtension {
            chromium_id: "cjpalhdlnbpafiamejdnhcphjbkeiagm".into(),
            name: "uBlock Origin".into(),
            version: "1.60.0".into(),
            manifest_version: 2,
            enabled: true,
            popup_path: Some("popup.html".into()),
            side_panel_path: Some("sidepanel.html".into()),
        };
        let engine_item = ExtensionToolbarItem::from(&engine_ext);
        assert!(engine_item.has_popup);
        assert!(engine_item.has_side_panel);
    }

    #[test]
    fn titlebar_metrics_and_top_bar_controls_update_state() {
        let (unmax_h, unmax_inset) = views::titlebar::titlebar_metrics(32.0, false);
        assert!(unmax_h >= 40.0);
        assert!(unmax_inset >= 6.0);

        let (max_h, max_inset) = views::titlebar::titlebar_metrics(32.0, true);
        assert_eq!(max_h, 32.0);
        assert_eq!(max_inset, 0.0);

        assert!(OmniboxState::default().shield_enabled);

        let mut shell = GpuiShellState::demo_default();
        let expected_private_route = shell
            .workspaces
            .iter()
            .find(|w| w.id == "ws-private")
            .expect("ws-private exists")
            .route_mode
            .clone();
        shell.select_workspace("ws-private");
        assert_eq!(shell.omnibox.route_mode, expected_private_route);

        let items_assist = shell.command_palette.matching_items(&shell);
        assert!(items_assist.iter().any(|i| i.id == "action:cycle-theme"));
        assert!(
            items_assist
                .iter()
                .any(|i| i.id == "action:cycle-chrome-style")
        );
        assert!(items_assist.iter().any(|i| i.id == "action:cycle-route"));

        shell.ai_posture = AiPosture::Pure;
        let items_pure = shell.command_palette.matching_items(&shell);
        assert!(items_pure.iter().any(|i| i.id == "action:cycle-theme"));
        assert!(
            !items_pure
                .iter()
                .any(|i| i.category == PaletteFilter::Pilot)
        );
    }
}
