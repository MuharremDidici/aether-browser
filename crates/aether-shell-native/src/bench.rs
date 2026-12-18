//! Deterministic frame-pass pipeline, sub-millisecond benchmark harness,
//! and parity tests across DPI scales, viewport sizes, layout modes, and themes.

use crate::compositor::{DwmWindowPolicy, WindowGeometryFlags};
use crate::hit_test::{hit_test_shell, HitTestResult};
use crate::layout::{ShellLayout, ShellLayoutConfig};
use crate::theme::{ShellThemeTokens, ThemeModifiers, ThemePreset};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// Combined output of a single native shell frame pass.
#[derive(Debug, Clone, PartialEq)]
pub struct FramePassOutput {
    pub layout: ShellLayout,
    pub tokens: ShellThemeTokens,
    pub policy: DwmWindowPolicy,
    pub hit_test: HitTestResult,
}

/// Timing statistics produced by [`benchmark_shell_frames`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameBenchMetrics {
    pub iterations: usize,
    pub total_duration: Duration,
    pub avg_us: f64,
    pub min_us: f64,
    pub max_us: f64,
}

/// Executes a full pure-Rust native shell frame pass:
/// `ShellLayout::solve` -> `ShellThemeTokens::resolve` -> `DwmWindowPolicy::derive` -> `hit_test_shell`.
pub fn run_shell_frame_pass(
    config: &ShellLayoutConfig,
    preset: ThemePreset,
    modifiers: ThemeModifiers,
    pointer_phys: (i32, i32),
) -> FramePassOutput {
    let layout = ShellLayout::solve(config);
    let tokens = ShellThemeTokens::resolve(preset, modifiers);
    let policy = DwmWindowPolicy::derive(
        preset,
        modifiers,
        WindowGeometryFlags {
            is_maximized: layout.is_maximized,
            is_fullscreen: layout.is_fullscreen,
            preferred_backdrop: None,
        },
    );
    let hit_test = hit_test_shell(&layout, pointer_phys.0, pointer_phys.1);
    FramePassOutput {
        layout,
        tokens,
        policy,
        hit_test,
    }
}

/// Benchmarks `iterations` consecutive [`run_shell_frame_pass`] executions and returns
/// aggregate/average/min/max latency in microseconds.
pub fn benchmark_shell_frames(
    iterations: usize,
    config: &ShellLayoutConfig,
    preset: ThemePreset,
    modifiers: ThemeModifiers,
    pointer_phys: (i32, i32),
) -> FrameBenchMetrics {
    let count = iterations.max(1);
    let mut min_ns = u128::MAX;
    let mut max_ns = 0u128;
    let total_start = Instant::now();

    for i in 0..count {
        let probe = (pointer_phys.0.wrapping_add((i % 7) as i32), pointer_phys.1);
        let iter_start = Instant::now();
        let out = run_shell_frame_pass(black_box(config), preset, modifiers, probe);
        black_box(out);
        let dt_ns = iter_start.elapsed().as_nanos();
        min_ns = min_ns.min(dt_ns);
        max_ns = max_ns.max(dt_ns);
    }

    let total_duration = total_start.elapsed();
    let avg_us = (total_duration.as_secs_f64() * 1_000_000.0) / (count as f64);
    FrameBenchMetrics {
        iterations: count,
        total_duration,
        avg_us,
        min_us: (min_ns as f64) / 1_000.0,
        max_us: (max_ns as f64) / 1_000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compositor::{
        BackdropMaterial, CompositorBackend, CornerStyle, RecordingCompositor,
    };
    use crate::hit_test::{
        hit_test_shell_logical, hit_test_split_pane_n, resize_border_thickness_px, ResizeEdge,
        HT_BOTTOM, HT_BOTTOMLEFT, HT_BOTTOMRIGHT, HT_CAPTION, HT_CLIENT, HT_LEFT, HT_MAXBUTTON,
        HT_RIGHT, HT_TOP, HT_TOPLEFT, HT_TOPRIGHT,
    };
    use crate::layout::{
        compute_split_bounds_n, ChromeStyle, InteractiveKind, ShellRect, BOOKMARKS_BAR_HEIGHT,
        CLASSIC_COMPACT_TOOLBAR_HEIGHT, CLASSIC_TITLEBAR_HEIGHT, CLASSIC_TOOLBAR_HEIGHT,
        ISLAND_CAPTION_HEIGHT, ISLAND_COMPACT_CAPTION_HEIGHT, SPATIAL_CAPTION_HEIGHT,
        SPLIT_DIVIDER_WIDTH, VERTICAL_RAIL_COLLAPSED_WIDTH,
    };
    use crate::theme::{wcag_contrast_ratio, PrivateOverride};
    use aether_core::models::{ChromeLayoutInsets, SplitLayoutPreset};

    #[test]
    fn layout_insets_and_core_bounds_parity_across_modes() {
        // 1. Classic standard == ChromeLayoutInsets::default() (top: 84, left: 0)
        let classic = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            chrome_style: ChromeStyle::Classic,
            ..Default::default()
        });
        assert_eq!(
            classic.content_insets.top,
            ChromeLayoutInsets::default().top
        );
        assert_eq!(classic.content_insets.top, 84);
        assert_eq!(classic.caption_rect.height, CLASSIC_TITLEBAR_HEIGHT);
        assert_eq!(classic.toolbar_rect.unwrap().height, CLASSIC_TOOLBAR_HEIGHT);
        let bounds = classic.compute_single_bounds();
        assert_eq!(bounds.y, 84);
        assert_eq!(bounds.width, 1280);
        assert_eq!(bounds.height, 716);

        // 2. Classic compact (34 + 38 = 72 matching index.css .compact-mode)
        let classic_compact = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            chrome_style: ChromeStyle::Classic,
            compact_mode: true,
            ..Default::default()
        });
        assert_eq!(
            classic_compact.content_insets.top,
            (CLASSIC_TITLEBAR_HEIGHT + CLASSIC_COMPACT_TOOLBAR_HEIGHT) as i32
        );
        assert_eq!(classic_compact.content_insets.top, 72);

        // 3. Island standard (50 px) and compact (44 px) + bookmarks bar (+32 px)
        let island = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            chrome_style: ChromeStyle::Island,
            ..Default::default()
        });
        assert_eq!(island.content_insets.top, ISLAND_CAPTION_HEIGHT as i32);

        let island_compact_bm = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            chrome_style: ChromeStyle::Island,
            compact_mode: true,
            bookmarks_bar_visible: true,
            ..Default::default()
        });
        assert_eq!(
            island_compact_bm.content_insets.top,
            (ISLAND_COMPACT_CAPTION_HEIGHT + BOOKMARKS_BAR_HEIGHT) as i32
        );
        assert!(island_compact_bm.bookmarks_bar_rect.is_some());

        // 4. Spatial mode (32 px caption + vertical rail) & collapsed rail (52 px)
        let spatial = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1400.0,
            viewport_height: 900.0,
            chrome_style: ChromeStyle::Spatial,
            vertical_rail_width: 260.0,
            ..Default::default()
        });
        assert_eq!(spatial.content_insets.top, SPATIAL_CAPTION_HEIGHT as i32);
        assert_eq!(spatial.content_insets.left, 260);
        assert!(spatial.vertical_rail_rect.is_some());

        let spatial_collapsed = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1400.0,
            viewport_height: 900.0,
            chrome_style: ChromeStyle::Spatial,
            vertical_collapsed: true,
            ..Default::default()
        });
        assert_eq!(
            spatial_collapsed.content_insets.left,
            VERTICAL_RAIL_COLLAPSED_WIDTH as i32
        );

        // 5. Split view divider parity with aether_core::layout::compute_split_bounds
        let split = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1204.0,
            viewport_height: 884.0,
            chrome_style: ChromeStyle::Classic,
            vertical_tabs: true,
            vertical_rail_width: 200.0,
            split_enabled: true,
            split_ratio: 0.5,
            ..Default::default()
        });
        let split_bounds = split.compute_split_bounds(0.5);
        assert_eq!(split_bounds.left.x, 200);
        assert_eq!(split_bounds.left.width, 499); // (1004 - 6) * 0.5 = 499
        assert_eq!(split_bounds.right.x, 200 + 499 + SPLIT_DIVIDER_WIDTH as i32);
        let div = split.split_divider_rect.expect("split divider rect");
        assert_eq!(div.x, (200 + 499) as f32);
        assert_eq!(div.width, SPLIT_DIVIDER_WIDTH);

        // 6. Zen and Fullscreen collapse insets to 0
        for (zen, fs) in [(true, false), (false, true), (true, true)] {
            let hidden = ShellLayout::solve(&ShellLayoutConfig {
                viewport_width: 1920.0,
                viewport_height: 1080.0,
                chrome_style: ChromeStyle::Spatial,
                bookmarks_bar_visible: true,
                zen_mode: zen,
                is_fullscreen: fs,
                ..Default::default()
            });
            assert_eq!(hidden.content_insets.top, 0);
            assert_eq!(hidden.content_insets.left, 0);
            assert!(hidden.caption_rect.is_empty());
            assert!(hidden.vertical_rail_rect.is_none());
            assert!(hidden.bookmarks_bar_rect.is_none());
        }
    }

    #[test]
    fn responsive_viewports_and_1_to_100_tabs_never_overflow() {
        for (vw, vh) in [
            (520.0, 420.0),
            (1024.0, 768.0),
            (1920.0, 1080.0),
            (3840.0, 2160.0),
        ] {
            for style in [
                ChromeStyle::Island,
                ChromeStyle::Spatial,
                ChromeStyle::Classic,
            ] {
                for tab_count in [1usize, 5, 12, 50, 100] {
                    let layout = ShellLayout::solve(&ShellLayoutConfig {
                        viewport_width: vw,
                        viewport_height: vh,
                        chrome_style: style,
                        tab_count,
                        pinned_count: 2.min(tab_count),
                        ..Default::default()
                    });
                    assert!(layout.omnibox_rect.width > 0.0, "vw={vw} style={style:?}");
                    assert!(
                        layout.omnibox_rect.right() <= layout.window_controls.minimize.x + 0.01
                            || matches!(style, ChromeStyle::Classic),
                        "omnibox overlapped window controls at vw={vw} style={style:?}"
                    );
                    for rect in &layout.tab_rects {
                        assert!(
                            layout.tab_strip_rect.contains_rect(rect),
                            "tab rect {rect:?} escaped strip {:?}",
                            layout.tab_strip_rect
                        );
                    }
                    if tab_count == 100 {
                        assert!(layout.is_tab_strip_scrollable);
                    }
                    let content = layout.compute_single_bounds();
                    assert!(content.width >= 0 && content.height >= 0);
                }
            }
        }

        // Sanitize NaN / Inf / negative inputs without panicking
        let invalid = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: f32::NAN,
            viewport_height: f32::INFINITY,
            dpi_scale: f32::NEG_INFINITY,
            split_ratio: f32::NAN,
            vertical_rail_width: f32::INFINITY,
            ..Default::default()
        });
        assert_eq!(invalid.dpi_scale, 1.0);
        assert!(invalid.caption_rect.is_empty());
    }

    #[test]
    fn hit_test_8_borders_htmaxbutton_exclusions_and_dpi_scales() {
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let layout = ShellLayout::solve(&ShellLayoutConfig {
                viewport_width: 1280.0,
                viewport_height: 800.0,
                dpi_scale: scale,
                chrome_style: ChromeStyle::Island,
                tab_count: 4,
                ..Default::default()
            });
            let (pw, ph) = layout.physical_viewport_size();
            let border = resize_border_thickness_px(scale);
            assert_eq!(border, (6.0 * scale).round().max(4.0) as i32);

            // All 8 resize borders
            assert_eq!(
                hit_test_shell(&layout, 1, 1),
                HitTestResult::ResizeBorder(ResizeEdge::TopLeft)
            );
            assert_eq!(
                hit_test_shell(&layout, pw / 2, 1),
                HitTestResult::ResizeBorder(ResizeEdge::Top)
            );
            assert_eq!(
                hit_test_shell(&layout, pw - 2, 1),
                HitTestResult::ResizeBorder(ResizeEdge::TopRight)
            );
            assert_eq!(
                hit_test_shell(&layout, 1, ph / 2),
                HitTestResult::ResizeBorder(ResizeEdge::Left)
            );
            assert_eq!(
                hit_test_shell(&layout, pw - 2, ph / 2),
                HitTestResult::ResizeBorder(ResizeEdge::Right)
            );
            assert_eq!(
                hit_test_shell(&layout, 1, ph - 2),
                HitTestResult::ResizeBorder(ResizeEdge::BottomLeft)
            );
            assert_eq!(
                hit_test_shell(&layout, pw / 2, ph - 2),
                HitTestResult::ResizeBorder(ResizeEdge::Bottom)
            );
            assert_eq!(
                hit_test_shell(&layout, pw - 2, ph - 2),
                HitTestResult::ResizeBorder(ResizeEdge::BottomRight)
            );

            // Win32 HT* mapping check
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::TopLeft).to_win32_ht(),
                HT_TOPLEFT
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::Top).to_win32_ht(),
                HT_TOP
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::TopRight).to_win32_ht(),
                HT_TOPRIGHT
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::Left).to_win32_ht(),
                HT_LEFT
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::Right).to_win32_ht(),
                HT_RIGHT
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::BottomLeft).to_win32_ht(),
                HT_BOTTOMLEFT
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::Bottom).to_win32_ht(),
                HT_BOTTOM
            );
            assert_eq!(
                HitTestResult::ResizeBorder(ResizeEdge::BottomRight).to_win32_ht(),
                HT_BOTTOMRIGHT
            );

            // HTMAXBUTTON zero-IPC synchronous hit-test below top resize edge
            let max_r = layout.window_controls.maximize;
            let max_cx = ((max_r.x + max_r.width * 0.5) * scale).round() as i32;
            let max_cy = ((max_r.y + max_r.height * 0.5) * scale).round() as i32;
            let max_hit = hit_test_shell(&layout, max_cx, max_cy);
            assert_eq!(max_hit, HitTestResult::MaximizeButton);
            assert_eq!(max_hit.to_win32_ht(), HT_MAXBUTTON);

            // Minimize and Close map to HTCLIENT
            let min_r = layout.window_controls.minimize;
            assert_eq!(
                hit_test_shell_logical(
                    &layout,
                    min_r.x + min_r.width * 0.5,
                    min_r.y + min_r.height * 0.5
                ),
                HitTestResult::MinimizeButton
            );
            let close_r = layout.window_controls.close;
            assert_eq!(
                hit_test_shell_logical(
                    &layout,
                    close_r.x + close_r.width * 0.5,
                    close_r.y + close_r.height * 0.5
                ),
                HitTestResult::CloseButton
            );

            // Interactive exclusion (Omnibox & Tabs) tested BEFORE CaptionDrag
            let omni_hit = hit_test_shell_logical(
                &layout,
                layout.omnibox_rect.x + layout.omnibox_rect.width * 0.5,
                layout.omnibox_rect.y + layout.omnibox_rect.height * 0.5,
            );
            assert_eq!(
                omni_hit,
                HitTestResult::ClientInteractive(InteractiveKind::Omnibox)
            );
            assert_eq!(omni_hit.to_win32_ht(), HT_CLIENT);

            let tab0 = layout.tab_rects[0];
            assert_eq!(
                hit_test_shell_logical(
                    &layout,
                    tab0.x + tab0.width * 0.5,
                    tab0.y + tab0.height * 0.5
                ),
                HitTestResult::ClientInteractive(InteractiveKind::Tab(0))
            );

            // Empty caption bar space above/between controls -> HTCAPTION
            let drag_hit = hit_test_shell(&layout, pw / 2, border + 1);
            assert_eq!(drag_hit, HitTestResult::CaptionDrag);
            assert_eq!(drag_hit.to_win32_ht(), HT_CAPTION);

            // Web content area -> HTCLIENT
            assert_eq!(
                hit_test_shell(&layout, pw / 2, ph / 2),
                HitTestResult::ClientContent
            );
        }

        // Maximized disables resize borders while keeping HTMAXBUTTON active
        let maximized = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
            is_maximized: true,
            ..Default::default()
        });
        assert_eq!(hit_test_shell(&maximized, 0, 0), HitTestResult::CaptionDrag);
        let max_r = maximized.window_controls.maximize;
        assert_eq!(
            hit_test_shell_logical(&maximized, max_r.x + max_r.width * 0.5, max_r.y + 4.0),
            HitTestResult::MaximizeButton
        );

        // Modal overlay or fullscreen disables HTMAXBUTTON
        let modal = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            modal_overlay_active: true,
            ..Default::default()
        });
        let modal_max_r = modal.window_controls.maximize;
        assert_eq!(
            hit_test_shell_logical(
                &modal,
                modal_max_r.x + modal_max_r.width * 0.5,
                modal_max_r.y + 12.0
            ),
            HitTestResult::ClientContent
        );

        let fullscreen = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
            is_fullscreen: true,
            ..Default::default()
        });
        assert_eq!(
            hit_test_shell(&fullscreen, 0, 0),
            HitTestResult::ClientContent
        );
        assert_eq!(
            hit_test_shell(&fullscreen, 960, 10),
            HitTestResult::ClientContent
        );
        let _ = ShellRect::empty();
    }

    #[test]
    fn theme_tokens_colorref_d2d_aaa_high_contrast_and_eco_parity() {
        // Exact COLORREF parity with crates/aether-app/src/compositor.rs
        let light = ShellThemeTokens::resolve(ThemePreset::Light, ThemeModifiers::default());
        assert_eq!(light.dwm_bg_colorref, 0x00F5_EFEC);
        assert!(!light.is_dark);
        assert_eq!(light.bg.to_d2d_color_f()[3], 1.0);

        let dark = ShellThemeTokens::resolve(ThemePreset::Dark, ThemeModifiers::default());
        assert_eq!(dark.dwm_bg_colorref, 0x0016_100E);
        assert!(dark.is_dark);

        let paper = ShellThemeTokens::resolve(ThemePreset::Paper, ThemeModifiers::default());
        assert_eq!(paper.dwm_bg_colorref, 0x00E0_EDF3);
        assert!(!paper.is_dark);

        // High-Contrast AAA >= 7.0:1 across all 7 presets + PrivateOverride
        let all_presets = [
            ThemePreset::Light,
            ThemePreset::Dark,
            ThemePreset::Paper,
            ThemePreset::Midnight,
            ThemePreset::Nord,
            ThemePreset::RosePine,
            ThemePreset::Forest,
        ];
        for preset in all_presets {
            for priv_ov in [PrivateOverride::Disabled, PrivateOverride::Enabled] {
                let hc =
                    ShellThemeTokens::resolve(preset, ThemeModifiers::new(priv_ov, true, false));
                let text_bg_ratio = wcag_contrast_ratio(hc.text, hc.bg);
                let text_surface_ratio = wcag_contrast_ratio(hc.text, hc.surface);
                let muted_bg_ratio = wcag_contrast_ratio(hc.text_muted, hc.bg);
                assert!(
                    text_bg_ratio >= 7.0,
                    "preset={preset:?} priv={priv_ov:?} text/bg={text_bg_ratio:.2}"
                );
                assert!(
                    text_surface_ratio >= 7.0,
                    "preset={preset:?} priv={priv_ov:?} text/surface={text_surface_ratio:.2}"
                );
                assert!(
                    muted_bg_ratio >= 7.0,
                    "preset={preset:?} priv={priv_ov:?} muted/bg={muted_bg_ratio:.2}"
                );
                assert!(!hc.backdrop_blur);
                assert!(!hc.shadow_enabled);
                assert_eq!(hc.glass_opacity, 1.0);
                assert_eq!(hc.border_width_px, 2.0);
            }
        }

        // Eco reduced-motion disables blur, transitions, and spinner animations
        let eco = ShellThemeTokens::resolve(
            ThemePreset::Nord,
            ThemeModifiers::new(PrivateOverride::Disabled, false, true),
        );
        assert!(!eco.backdrop_blur);
        assert_eq!(eco.transition_ms, 0);
        assert!(!eco.spinner_animations);
        assert_eq!(eco.glass_opacity, 1.0);

        // PrivateOverride forces Obsidian-Violet accent and dark polarity even on Light
        let priv_light = ShellThemeTokens::resolve(
            ThemePreset::Light,
            ThemeModifiers::new(PrivateOverride::Enabled, false, false),
        );
        assert!(priv_light.is_dark);
        assert!(priv_light.is_private);
        assert_eq!(
            priv_light.accent,
            crate::theme::Rgba8::rgb(0xA7, 0x8B, 0xFA)
        );
    }

    #[test]
    fn dwm_policy_and_recording_compositor_derive_expected_attributes() {
        let mut recorder = RecordingCompositor::new();
        let desktop_dark = DwmWindowPolicy::derive(
            ThemePreset::Dark,
            ThemeModifiers::default(),
            WindowGeometryFlags::default(),
        );
        assert_eq!(desktop_dark.backdrop, BackdropMaterial::Mica);
        assert_eq!(desktop_dark.backdrop.to_dwm_value(), 2);
        assert_eq!(desktop_dark.corner_style, CornerStyle::Rounded);
        assert_eq!(desktop_dark.corner_style.to_dwm_value(), 2);
        assert!(desktop_dark.use_dark_mode);
        assert!(desktop_dark.blur_enabled);
        assert_eq!(desktop_dark.bg_colorref, 0x0016_100E);

        recorder.begin_frame();
        recorder.apply_policy(42, desktop_dark);
        recorder.end_frame();
        assert_eq!(recorder.last_policy_for(42), Some(desktop_dark));
        assert_eq!(recorder.begin_frames, 1);
        assert_eq!(recorder.end_frames, 1);

        // Eco + Maximized forces Solid backdrop and Square corners
        let eco_max = DwmWindowPolicy::derive(
            ThemePreset::Light,
            ThemeModifiers::new(PrivateOverride::Disabled, false, true),
            WindowGeometryFlags {
                is_maximized: true,
                is_fullscreen: false,
                preferred_backdrop: Some(BackdropMaterial::MicaAlt),
            },
        );
        assert_eq!(eco_max.backdrop, BackdropMaterial::Solid);
        assert_eq!(eco_max.backdrop.to_dwm_value(), 1);
        assert_eq!(eco_max.corner_style, CornerStyle::Square);
        assert_eq!(eco_max.corner_style.to_dwm_value(), 1);
        assert!(!eco_max.use_dark_mode);
        assert!(!eco_max.blur_enabled);

        // Fullscreen forces Square corners
        let fs_policy = DwmWindowPolicy::derive(
            ThemePreset::Paper,
            ThemeModifiers::default(),
            WindowGeometryFlags {
                is_maximized: false,
                is_fullscreen: true,
                preferred_backdrop: None,
            },
        );
        assert_eq!(fs_policy.corner_style, CornerStyle::Square);
        assert_eq!(fs_policy.bg_colorref, 0x00E0_EDF3);
    }

    #[test]
    fn frame_benchmark_1000_iterations_meets_sub_millisecond_budget() {
        let cfg = ShellLayoutConfig {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
            dpi_scale: 1.5,
            chrome_style: ChromeStyle::Island,
            bookmarks_bar_visible: true,
            split_enabled: true,
            split_ratio: 0.5,
            tab_count: 24,
            pinned_count: 3,
            ..Default::default()
        };
        let metrics = benchmark_shell_frames(
            1_000,
            &cfg,
            ThemePreset::Dark,
            ThemeModifiers::default(),
            (1800, 20),
        );
        assert_eq!(metrics.iterations, 1_000);
        assert!(
            metrics.avg_us < 1_000.0,
            "average frame pass exceeded 1 ms budget: {:.2} us",
            metrics.avg_us
        );
    }

    #[test]
    fn rtl_mirroring_and_all_7_n_pane_split_presets_preserve_invariants() {
        let rtl = ShellLayout::solve(&ShellLayoutConfig {
            viewport_width: 1400.0,
            viewport_height: 900.0,
            chrome_style: ChromeStyle::Spatial,
            vertical_rail_width: 240.0,
            tab_count: 3,
            is_rtl: true,
            ..Default::default()
        });
        assert!(rtl.is_rtl);
        assert_eq!(rtl.content_insets.left, 0);
        assert_eq!(rtl.content_insets.right, 240);
        let rail = rtl.vertical_rail_rect.unwrap();
        assert_eq!(rail.x, 1400.0 - 240.0);
        // Window controls mirrored to top-left in RTL (close is leftmost)
        assert!(rtl.window_controls.close.x < rtl.window_controls.minimize.x);
        let max_r = rtl.window_controls.maximize;
        assert_eq!(
            hit_test_shell_logical(
                &rtl,
                max_r.x + max_r.width * 0.5,
                max_r.y + max_r.height * 0.5
            ),
            HitTestResult::MaximizeButton
        );

        let all_presets = [
            SplitLayoutPreset::Cols2,
            SplitLayoutPreset::Rows2,
            SplitLayoutPreset::Cols3,
            SplitLayoutPreset::Rows3,
            SplitLayoutPreset::MainLeft3,
            SplitLayoutPreset::MainTop3,
            SplitLayoutPreset::Grid4,
        ];
        for preset in all_presets {
            for is_rtl in [false, true] {
                let bounds = compute_split_bounds_n(
                    1200,
                    800,
                    ChromeLayoutInsets {
                        top: 50,
                        left: 200,
                        right: 0,
                        bottom: 0,
                        sidebar_stage_rect: None,
                    },
                    preset,
                    0.4,
                    0.5,
                    0.5,
                    6,
                    is_rtl,
                );
                assert_eq!(bounds.panes.len(), preset.pane_count());
                // Every pane has positive area and stays inside [200..1200, 50..800]
                for p in &bounds.panes {
                    assert!(p.width > 0 && p.height > 0, "{preset:?} rtl={is_rtl} {p:?}");
                    assert!(p.x >= 200 && p.x + p.width <= 1200);
                    assert!(p.y >= 50 && p.y + p.height <= 800);
                }
                // No pairwise pane overlap
                for i in 0..bounds.panes.len() {
                    let a = bounds.panes[i];
                    let hit = hit_test_split_pane_n(&bounds.panes, a.x + 2, a.y + 2);
                    assert_eq!(hit, Some(i));
                    for &b in bounds.panes.iter().skip(i + 1) {
                        let overlaps_x = a.x < b.x + b.width && a.x + a.width > b.x;
                        let overlaps_y = a.y < b.y + b.height && a.y + a.height > b.y;
                        assert!(
                            !(overlaps_x && overlaps_y),
                            "overlap in {preset:?} rtl={is_rtl}: {a:?} vs {b:?}"
                        );
                    }
                }
            }
        }

        // In RTL Cols2, pane 0 is on the right side of pane 1
        let rtl_cols2 = rtl.compute_split_bounds_n(SplitLayoutPreset::Cols2, 0.5, 0.5, 0.5);
        assert!(rtl_cols2.panes[0].x > rtl_cols2.panes[1].x);
    }
}
