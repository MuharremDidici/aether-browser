//! Deterministic pure-Rust responsive layout solver for the Aether v3.0 native shell.
//!
//! Computes DPI-safe chrome geometry (`Island`, `Spatial`, `Classic`, `Compact`,
//! `Zen`, `Fullscreen`, `VerticalTabs`, `SplitView`, and `BookmarksBar`) and produces
//! exact [`ChromeLayoutInsets`] values feeding [`aether_core::layout::compute_single_bounds`]
//! and [`aether_core::layout::compute_split_bounds`].

mod solvers;
mod split;
mod types;

pub use self::split::{compute_split_bounds_n, SplitBoundsN};
pub(crate) use self::types::{sanitize_dim, sanitize_dpi};
pub use self::types::{
    ChromeStyle, InteractiveKind, InteractiveRegion, ShellRect, WindowControlRects,
};

use self::solvers::{
    apply_rtl_mirror, compute_split_divider, compute_window_controls, mirror_shell_rect_x,
    solve_classic_bars, solve_island_caption, solve_spatial_caption, solve_vertical_tab_rail,
};
use self::types::{sanitize_rail_width, sanitize_split_ratio};
use aether_core::layout::{compute_single_bounds, compute_split_bounds, Rect, SplitBounds};
use aether_core::models::{ChromeLayoutInsets, SplitLayoutPreset};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Standard `Island` top bar height in logical DIPs (matches `UnifiedIslandBar.tsx`).
pub const ISLAND_CAPTION_HEIGHT: f32 = 44.0;
/// Compact `Island` top bar height in logical DIPs (matches `UnifiedIslandBar.tsx`).
pub const ISLAND_COMPACT_CAPTION_HEIGHT: f32 = 38.0;
/// `Spatial` (`AuraCaptionBar`) height in logical DIPs (matches `AuraCaptionBar.tsx`).
pub const SPATIAL_CAPTION_HEIGHT: f32 = 36.0;
/// `Classic` titlebar tab strip height in logical DIPs (matches `Titlebar.tsx`).
pub const CLASSIC_TITLEBAR_HEIGHT: f32 = 40.0;
/// `Classic` compact titlebar tab strip height in logical DIPs (`34 + 38 = 72`, matches `design-tokens.json`).
pub const CLASSIC_COMPACT_TITLEBAR_HEIGHT: f32 = 34.0;
/// `Classic` standard navigation/omnibox toolbar height in logical DIPs (`40 + 44 = 84`, matches `Toolbar.tsx`).
pub const CLASSIC_TOOLBAR_HEIGHT: f32 = 44.0;
/// `Classic` compact navigation/omnibox toolbar height in logical DIPs (`34 + 38 = 72`, matches `design-tokens.json`).
pub const CLASSIC_COMPACT_TOOLBAR_HEIGHT: f32 = 38.0;
/// `Classic` vertical-layout toolbar height in logical DIPs (matches `Toolbar.tsx`).
pub const VERTICAL_TOOLBAR_HEIGHT: f32 = 42.0;
/// Bookmarks bar height in logical DIPs (`h-8`).
pub const BOOKMARKS_BAR_HEIGHT: f32 = 32.0;

/// Standard Win32 caption button width in logical DIPs (uniform across all shell styles).
pub const WINDOW_CONTROL_WIDTH: f32 = 46.0;
/// Compact / Spatial caption button width in logical DIPs (uniform `46px` matching `WindowControls.tsx`).
pub const WINDOW_CONTROL_COMPACT_WIDTH: f32 = 46.0;
/// Compact / Spatial caption button height in logical DIPs (full bar height matching `WindowControls.tsx`).
pub const WINDOW_CONTROL_COMPACT_HEIGHT: f32 = 36.0;

/// Default expanded vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_DEFAULT_WIDTH: f32 = 244.0;
/// Minimum expanded vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_MIN_WIDTH: f32 = 180.0;
/// Maximum expanded vertical rail width in logical DIPs (matches `VerticalTabBar.tsx`).
pub const VERTICAL_RAIL_MAX_WIDTH: f32 = 380.0;
/// Collapsed icon-only vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_COLLAPSED_WIDTH: f32 = 56.0;

/// Horizontal tab height in logical DIPs.
pub const HORIZONTAL_TAB_HEIGHT: f32 = 34.0;
/// Vertical tab row height in logical DIPs.
pub const VERTICAL_TAB_HEIGHT: f32 = 36.0;
/// Compact pinned tab slot width in logical DIPs.
pub const PINNED_TAB_WIDTH: f32 = 32.0;
/// Minimum unpinned horizontal tab width before virtual scrolling activates.
pub const MIN_HORIZONTAL_TAB_WIDTH: f32 = 64.0;
/// Preferred maximum unpinned horizontal tab width.
pub const MAX_HORIZONTAL_TAB_WIDTH: f32 = 200.0;

/// Preferred minimum Omnibox capsule width in logical DIPs.
pub const OMNIBOX_MIN_WIDTH: f32 = 180.0;
/// Preferred maximum Omnibox capsule width in logical DIPs.
pub const OMNIBOX_MAX_WIDTH: f32 = 560.0;

/// Split-view divider width in logical DIPs (matches `App.tsx` `w-[6px]` and `layout_chrome.rs`).
pub const SPLIT_DIVIDER_WIDTH: f32 = 6.0;

/// Tab count above which horizontal strips can enter scrollable virtualization.
pub const VIRTUAL_SCROLL_THRESHOLD: usize = 12;

/// Responsive shell layout input configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShellLayoutConfig {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub dpi_scale: f32,
    pub chrome_style: ChromeStyle,
    pub compact_mode: bool,
    pub zen_mode: bool,
    pub is_maximized: bool,
    pub is_fullscreen: bool,
    pub vertical_tabs: bool,
    pub vertical_collapsed: bool,
    pub vertical_rail_width: f32,
    pub bookmarks_bar_visible: bool,
    pub split_enabled: bool,
    pub split_ratio: f32,
    pub tab_count: usize,
    pub pinned_count: usize,
    pub modal_overlay_active: bool,
    pub is_rtl: bool,
}

impl Default for ShellLayoutConfig {
    fn default() -> Self {
        Self {
            viewport_width: 1400.0,
            viewport_height: 900.0,
            dpi_scale: 1.0,
            chrome_style: ChromeStyle::Island,
            compact_mode: false,
            zen_mode: false,
            is_maximized: false,
            is_fullscreen: false,
            vertical_tabs: false,
            vertical_collapsed: false,
            vertical_rail_width: VERTICAL_RAIL_DEFAULT_WIDTH,
            bookmarks_bar_visible: false,
            split_enabled: false,
            split_ratio: 0.5,
            tab_count: 1,
            pinned_count: 0,
            modal_overlay_active: false,
            is_rtl: false,
        }
    }
}

impl ShellLayoutConfig {
    /// Solves the deterministic [`ShellLayout`] for this configuration.
    #[inline]
    pub fn solve(&self) -> ShellLayout {
        ShellLayout::solve(self)
    }
}

/// Solved native chrome geometry, interactive hit-test exclusions, and content insets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellLayout {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub dpi_scale: f32,
    pub is_maximized: bool,
    pub is_fullscreen: bool,
    pub zen_mode: bool,
    pub modal_overlay_active: bool,
    pub caption_rect: ShellRect,
    pub toolbar_rect: Option<ShellRect>,
    pub bookmarks_bar_rect: Option<ShellRect>,
    pub window_controls: WindowControlRects,
    pub tab_strip_rect: ShellRect,
    pub tab_rects: Vec<ShellRect>,
    pub visible_tab_range: Range<usize>,
    pub total_tab_count: usize,
    pub is_tab_strip_scrollable: bool,
    pub new_tab_button_rect: Option<ShellRect>,
    pub omnibox_rect: ShellRect,
    pub vertical_rail_rect: Option<ShellRect>,
    pub split_divider_rect: Option<ShellRect>,
    pub content_insets: ChromeLayoutInsets,
    pub interactive_exclusions: Vec<InteractiveRegion>,
    pub is_rtl: bool,
}

impl PartialEq for ShellLayout {
    fn eq(&self, other: &Self) -> bool {
        self.viewport_width == other.viewport_width
            && self.viewport_height == other.viewport_height
            && self.dpi_scale == other.dpi_scale
            && self.is_maximized == other.is_maximized
            && self.is_fullscreen == other.is_fullscreen
            && self.zen_mode == other.zen_mode
            && self.modal_overlay_active == other.modal_overlay_active
            && self.caption_rect == other.caption_rect
            && self.toolbar_rect == other.toolbar_rect
            && self.bookmarks_bar_rect == other.bookmarks_bar_rect
            && self.window_controls == other.window_controls
            && self.tab_strip_rect == other.tab_strip_rect
            && self.tab_rects == other.tab_rects
            && self.visible_tab_range == other.visible_tab_range
            && self.total_tab_count == other.total_tab_count
            && self.is_tab_strip_scrollable == other.is_tab_strip_scrollable
            && self.new_tab_button_rect == other.new_tab_button_rect
            && self.omnibox_rect == other.omnibox_rect
            && self.vertical_rail_rect == other.vertical_rail_rect
            && self.split_divider_rect == other.split_divider_rect
            && self.content_insets.top == other.content_insets.top
            && self.content_insets.left == other.content_insets.left
            && self.content_insets.right == other.content_insets.right
            && self.content_insets.bottom == other.content_insets.bottom
            && self.content_insets.sidebar_stage_rect == other.content_insets.sidebar_stage_rect
            && self.content_insets.glance_stage_rect == other.content_insets.glance_stage_rect
            && self.interactive_exclusions == other.interactive_exclusions
            && self.is_rtl == other.is_rtl
    }
}

impl ShellLayout {
    /// Computes deterministic chrome geometry and `ChromeLayoutInsets` for `config`.
    pub fn solve(config: &ShellLayoutConfig) -> Self {
        let vw = sanitize_dim(config.viewport_width);
        let vh = sanitize_dim(config.viewport_height);
        let dpi_scale = sanitize_dpi(config.dpi_scale);
        let split_ratio = sanitize_split_ratio(config.split_ratio);
        let total_tab_count = config.tab_count;
        let pinned_count = config.pinned_count.min(total_tab_count);

        if config.is_fullscreen || config.zen_mode || vw <= 0.0 || vh <= 0.0 {
            let content_insets = ChromeLayoutInsets {
                top: 0,
                left: 0,
                right: 0,
                bottom: 0,
                sidebar_stage_rect: None,
                glance_stage_rect: None,
            };
            let mut interactive_exclusions = Vec::new();
            let split_divider_rect = if config.split_enabled && !config.is_fullscreen && vw > 0.0 {
                compute_split_divider(
                    vw,
                    vh,
                    content_insets,
                    split_ratio,
                    &mut interactive_exclusions,
                )
            } else {
                None
            };
            return Self {
                viewport_width: vw,
                viewport_height: vh,
                dpi_scale,
                is_maximized: config.is_maximized,
                is_fullscreen: config.is_fullscreen,
                zen_mode: config.zen_mode,
                modal_overlay_active: config.modal_overlay_active,
                caption_rect: ShellRect::empty(),
                toolbar_rect: None,
                bookmarks_bar_rect: None,
                window_controls: WindowControlRects::default(),
                tab_strip_rect: ShellRect::empty(),
                tab_rects: Vec::new(),
                visible_tab_range: 0..0,
                total_tab_count,
                is_tab_strip_scrollable: false,
                new_tab_button_rect: None,
                omnibox_rect: ShellRect::empty(),
                vertical_rail_rect: None,
                split_divider_rect: if config.is_rtl {
                    split_divider_rect.map(|r| mirror_shell_rect_x(r, vw))
                } else {
                    split_divider_rect
                },
                content_insets,
                interactive_exclusions: if config.is_rtl {
                    interactive_exclusions
                        .into_iter()
                        .map(|mut reg| {
                            reg.rect = mirror_shell_rect_x(reg.rect, vw);
                            reg
                        })
                        .collect()
                } else {
                    interactive_exclusions
                },
                is_rtl: config.is_rtl,
            };
        }

        let (raw_caption_h, raw_toolbar_h) = match config.chrome_style {
            ChromeStyle::Island => (
                if config.compact_mode {
                    ISLAND_COMPACT_CAPTION_HEIGHT
                } else {
                    ISLAND_CAPTION_HEIGHT
                },
                0.0,
            ),
            ChromeStyle::Spatial => (SPATIAL_CAPTION_HEIGHT, 0.0),
            ChromeStyle::Classic => (
                if config.compact_mode {
                    CLASSIC_COMPACT_TITLEBAR_HEIGHT
                } else {
                    CLASSIC_TITLEBAR_HEIGHT
                },
                if config.compact_mode {
                    CLASSIC_COMPACT_TOOLBAR_HEIGHT
                } else if config.vertical_tabs {
                    VERTICAL_TOOLBAR_HEIGHT
                } else {
                    CLASSIC_TOOLBAR_HEIGHT
                },
            ),
        };

        let caption_h = raw_caption_h.min(vh);
        let toolbar_h = raw_toolbar_h.min((vh - caption_h).max(0.0));
        let top_bar_h = caption_h + toolbar_h;

        let caption_rect = ShellRect::new(0.0, 0.0, vw, caption_h);
        let toolbar_rect = (toolbar_h > 0.0).then(|| ShellRect::new(0.0, caption_h, vw, toolbar_h));

        let mut interactive_exclusions = Vec::with_capacity(24);
        let window_controls = compute_window_controls(
            vw,
            caption_h,
            config.compact_mode || matches!(config.chrome_style, ChromeStyle::Spatial),
            &mut interactive_exclusions,
        );

        let use_vertical_rail =
            matches!(config.chrome_style, ChromeStyle::Spatial) || config.vertical_tabs;
        let vertical_rail_rect = if use_vertical_rail {
            let target_w = if config.vertical_collapsed {
                VERTICAL_RAIL_COLLAPSED_WIDTH
            } else {
                sanitize_rail_width(config.vertical_rail_width)
            };
            let rail_w = target_w.min(vw);
            let rail_h = (vh - top_bar_h).max(0.0);
            Some(ShellRect::new(0.0, top_bar_h, rail_w, rail_h))
        } else {
            None
        };

        let left_inset = vertical_rail_rect.map_or(0.0, |r| r.width);
        let bookmarks_h = if config.bookmarks_bar_visible {
            BOOKMARKS_BAR_HEIGHT.min((vh - top_bar_h).max(0.0))
        } else {
            0.0
        };
        let bookmarks_bar_rect = (bookmarks_h > 0.0 && vw > left_inset).then(|| {
            let rect = ShellRect::new(left_inset, top_bar_h, vw - left_inset, bookmarks_h);
            interactive_exclusions.push(InteractiveRegion {
                kind: InteractiveKind::BookmarksBar,
                rect,
            });
            rect
        });

        let content_insets = ChromeLayoutInsets {
            top: (top_bar_h + bookmarks_h).round() as i32,
            left: left_inset.round() as i32,
            right: 0,
            bottom: 0,
            sidebar_stage_rect: None,
            glance_stage_rect: None,
        };

        let controls_left = window_controls.minimize.x;
        let mut omnibox_rect = ShellRect::empty();
        let mut tab_strip_rect = ShellRect::empty();
        let mut tab_rects = Vec::new();
        let mut visible_tab_range = 0..0;
        let mut is_tab_strip_scrollable = false;
        let mut new_tab_button_rect = None;

        match config.chrome_style {
            ChromeStyle::Island => {
                solve_island_caption(
                    vw,
                    caption_h,
                    controls_left,
                    vertical_rail_rect.is_some(),
                    total_tab_count,
                    pinned_count,
                    &mut omnibox_rect,
                    &mut tab_strip_rect,
                    &mut tab_rects,
                    &mut visible_tab_range,
                    &mut is_tab_strip_scrollable,
                    &mut new_tab_button_rect,
                    &mut interactive_exclusions,
                );
            }
            ChromeStyle::Spatial => {
                solve_spatial_caption(
                    vw,
                    caption_h,
                    controls_left,
                    &mut omnibox_rect,
                    &mut interactive_exclusions,
                );
            }
            ChromeStyle::Classic => {
                solve_classic_bars(
                    vw,
                    caption_h,
                    toolbar_h,
                    controls_left,
                    vertical_rail_rect.is_some(),
                    config.compact_mode,
                    total_tab_count,
                    pinned_count,
                    &mut omnibox_rect,
                    &mut tab_strip_rect,
                    &mut tab_rects,
                    &mut visible_tab_range,
                    &mut is_tab_strip_scrollable,
                    &mut new_tab_button_rect,
                    &mut interactive_exclusions,
                );
            }
        }

        if let Some(rail) = vertical_rail_rect {
            solve_vertical_tab_rail(
                rail,
                config.vertical_collapsed,
                total_tab_count,
                &mut tab_strip_rect,
                &mut tab_rects,
                &mut visible_tab_range,
                &mut is_tab_strip_scrollable,
                &mut new_tab_button_rect,
                &mut interactive_exclusions,
            );
        }

        let split_divider_rect = if config.split_enabled {
            compute_split_divider(
                vw,
                vh,
                content_insets,
                split_ratio,
                &mut interactive_exclusions,
            )
        } else {
            None
        };

        let mut out = Self {
            viewport_width: vw,
            viewport_height: vh,
            dpi_scale,
            is_maximized: config.is_maximized,
            is_fullscreen: config.is_fullscreen,
            zen_mode: config.zen_mode,
            modal_overlay_active: config.modal_overlay_active,
            caption_rect,
            toolbar_rect,
            bookmarks_bar_rect,
            window_controls,
            tab_strip_rect,
            tab_rects,
            visible_tab_range,
            total_tab_count,
            is_tab_strip_scrollable,
            new_tab_button_rect,
            omnibox_rect,
            vertical_rail_rect,
            split_divider_rect,
            content_insets,
            interactive_exclusions,
            is_rtl: config.is_rtl,
        };
        if config.is_rtl {
            apply_rtl_mirror(&mut out);
        }
        out
    }

    /// Computes N-pane split view bounds supporting all 7 [`SplitLayoutPreset`] layouts with RTL mirroring.
    pub fn compute_split_bounds_n(
        &self,
        layout: SplitLayoutPreset,
        ratio: f64,
        secondary_ratio: f64,
        cross_ratio: f64,
    ) -> SplitBoundsN {
        compute_split_bounds_n(
            self.viewport_width.round() as i32,
            self.viewport_height.round() as i32,
            self.content_insets,
            layout,
            ratio,
            secondary_ratio,
            cross_ratio,
            SPLIT_DIVIDER_WIDTH as i32,
            self.is_rtl,
        )
    }

    /// Computes physical viewport dimensions `(width, height)` from logical DIPs and `dpi_scale`.
    #[inline]
    pub fn physical_viewport_size(&self) -> (i32, i32) {
        (
            (self.viewport_width * self.dpi_scale).round().max(0.0) as i32,
            (self.viewport_height * self.dpi_scale).round().max(0.0) as i32,
        )
    }

    /// Returns the single-pane WebView2 bounds from [`aether_core::layout::compute_single_bounds`].
    #[inline]
    pub fn compute_single_bounds(&self) -> Rect {
        compute_single_bounds(
            self.viewport_width.round() as i32,
            self.viewport_height.round() as i32,
            self.content_insets,
        )
    }

    /// Returns the side-by-side split WebView2 bounds from [`aether_core::layout::compute_split_bounds`],
    /// mirrored horizontally when `self.is_rtl` is `true`.
    #[inline]
    pub fn compute_split_bounds(&self, ratio: f64) -> SplitBounds {
        let mut bounds = compute_split_bounds(
            self.viewport_width.round() as i32,
            self.viewport_height.round() as i32,
            self.content_insets,
            ratio,
            SPLIT_DIVIDER_WIDTH as i32,
        );
        if self.is_rtl {
            let avail = self.compute_single_bounds();
            let mirror = |r: Rect| Rect {
                x: avail.x.saturating_add(
                    avail
                        .width
                        .saturating_sub(r.x.saturating_sub(avail.x))
                        .saturating_sub(r.width)
                        .max(0),
                ),
                y: r.y,
                width: r.width,
                height: r.height,
            };
            let left = mirror(bounds.left);
            let right = mirror(bounds.right);
            bounds.left = left;
            bounds.right = right;
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_compact_height_matches_design_tokens_72px() {
        let cfg = ShellLayoutConfig {
            chrome_style: ChromeStyle::Classic,
            compact_mode: true,
            ..Default::default()
        };
        let layout = cfg.solve();
        assert_eq!(layout.caption_rect.height, 34.0);
        assert_eq!(layout.toolbar_rect.unwrap().height, 38.0);
        assert_eq!(layout.content_insets.top, 72);
    }

    #[test]
    fn compute_split_bounds_mirrors_for_rtl_and_partial_eq_checks_sidebar_stage_rect() {
        let base = ShellLayoutConfig {
            split_enabled: true,
            is_rtl: false,
            ..Default::default()
        }
        .solve();
        let rtl = ShellLayoutConfig {
            split_enabled: true,
            is_rtl: true,
            ..Default::default()
        }
        .solve();
        let b_ltr = base.compute_split_bounds(0.3);
        let b_rtl = rtl.compute_split_bounds(0.3);
        assert!(b_ltr.left.x < b_ltr.right.x);
        assert!(b_rtl.left.x > b_rtl.right.x);

        let mut modified = base.clone();
        modified.content_insets.sidebar_stage_rect = Some(aether_core::models::SidebarStageRect {
            x: 10,
            y: 10,
            width: 100,
            height: 200,
        });
        assert_ne!(base, modified);

        let mut glance_modified = base.clone();
        glance_modified.content_insets.glance_stage_rect =
            Some(aether_core::models::SidebarStageRect {
                x: 20,
                y: 20,
                width: 300,
                height: 400,
            });
        assert_ne!(base, glance_modified);
    }
}
