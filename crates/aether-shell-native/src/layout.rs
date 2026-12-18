//! Deterministic pure-Rust responsive layout solver for the Aether v3.0 native shell.
//!
//! Computes DPI-safe chrome geometry (`Island`, `Spatial`, `Classic`, `Compact`,
//! `Zen`, `Fullscreen`, `VerticalTabs`, `SplitView`, and `BookmarksBar`) and produces
//! exact [`ChromeLayoutInsets`] values feeding [`aether_core::layout::compute_single_bounds`]
//! and [`aether_core::layout::compute_split_bounds`].

use aether_core::layout::{compute_single_bounds, compute_split_bounds, Rect, SplitBounds};
use aether_core::models::{ChromeLayoutInsets, SplitLayoutPreset};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Standard `Island` top bar height in logical DIPs.
pub const ISLAND_CAPTION_HEIGHT: f32 = 50.0;
/// Compact `Island` top bar height in logical DIPs.
pub const ISLAND_COMPACT_CAPTION_HEIGHT: f32 = 44.0;
/// `Spatial` (`AuraCaptionBar`) height in logical DIPs.
pub const SPATIAL_CAPTION_HEIGHT: f32 = 32.0;
/// `Classic` titlebar tab strip height in logical DIPs.
pub const CLASSIC_TITLEBAR_HEIGHT: f32 = 34.0;
/// `Classic` standard navigation/omnibox toolbar height in logical DIPs (`34 + 50 = 84`).
pub const CLASSIC_TOOLBAR_HEIGHT: f32 = 50.0;
/// `Classic` compact navigation/omnibox toolbar height in logical DIPs (`34 + 38 = 72`).
pub const CLASSIC_COMPACT_TOOLBAR_HEIGHT: f32 = 38.0;
/// Bookmarks bar height in logical DIPs (`h-8`).
pub const BOOKMARKS_BAR_HEIGHT: f32 = 32.0;

/// Standard Win32 caption button width in logical DIPs.
pub const WINDOW_CONTROL_WIDTH: f32 = 46.0;
/// Compact / Spatial caption button width in logical DIPs.
pub const WINDOW_CONTROL_COMPACT_WIDTH: f32 = 36.0;
/// Compact / Spatial caption button height in logical DIPs.
pub const WINDOW_CONTROL_COMPACT_HEIGHT: f32 = 28.0;

/// Default expanded vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_DEFAULT_WIDTH: f32 = 244.0;
/// Minimum expanded vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_MIN_WIDTH: f32 = 180.0;
/// Maximum expanded vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_MAX_WIDTH: f32 = 360.0;
/// Collapsed icon-only vertical rail width in logical DIPs.
pub const VERTICAL_RAIL_COLLAPSED_WIDTH: f32 = 52.0;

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
pub const OMNIBOX_MAX_WIDTH: f32 = 440.0;

/// Split-view divider width in logical DIPs (matches `App.tsx` `w-[6px]` and `layout_chrome.rs`).
pub const SPLIT_DIVIDER_WIDTH: f32 = 6.0;

/// Tab count above which horizontal strips can enter scrollable virtualization.
pub const VIRTUAL_SCROLL_THRESHOLD: usize = 12;

/// Chrome shell geometry preset matching `BrowserSettings::chrome_style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChromeStyle {
    /// Unified single top bar (`50 px` standard, `44 px` compact).
    #[default]
    Island,
    /// `32 px` Aura caption bar + collapsible vertical tab rail.
    Spatial,
    /// `34 px` horizontal tab strip + `50 px` (`38 px` compact) toolbar.
    Classic,
}

impl ChromeStyle {
    /// Parses a settings string (`"island"`, `"spatial"`, `"classic"`), defaulting to [`Self::Island`].
    pub fn from_setting(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "spatial" => Self::Spatial,
            "classic" => Self::Classic,
            _ => Self::Island,
        }
    }
}

/// Logical DIP rectangle (`width >= 0.0`, `height >= 0.0`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ShellRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ShellRect {
    /// Creates a sanitized rectangle with non-negative dimensions.
    #[inline]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            width: if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
            height: if height.is_finite() {
                height.max(0.0)
            } else {
                0.0
            },
        }
    }

    /// Returns a zero-sized rectangle at the origin.
    #[inline]
    pub const fn empty() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }
    }

    /// Returns `true` when the rectangle has zero area.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Right edge (`x + width`).
    #[inline]
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge (`y + height`).
    #[inline]
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// Half-open logical point containment (`[x, right) x [y, bottom)`).
    #[inline]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        !self.is_empty()
            && px.is_finite()
            && py.is_finite()
            && px >= self.x
            && px < self.right()
            && py >= self.y
            && py < self.bottom()
    }

    /// Returns `true` when `inner` fits completely within `self`.
    #[inline]
    pub fn contains_rect(&self, inner: &ShellRect) -> bool {
        const EPS: f32 = 0.01;
        !self.is_empty()
            && !inner.is_empty()
            && inner.x >= self.x - EPS
            && inner.y >= self.y - EPS
            && inner.right() <= self.right() + EPS
            && inner.bottom() <= self.bottom() + EPS
    }

    /// Converts to rounded physical client pixel bounds `(left, top, right, bottom)`,
    /// matching `window_subclass.rs::hit_test_max_button_rect`.
    #[inline]
    pub fn to_physical_bounds(&self, dpi_scale: f32) -> (i32, i32, i32, i32) {
        let scale = sanitize_dpi(dpi_scale);
        let left = (self.x * scale).round() as i32;
        let top = (self.y * scale).round() as i32;
        let right = ((self.x + self.width) * scale).round() as i32;
        let bottom = ((self.y + self.height) * scale).round() as i32;
        (left, top, right, bottom)
    }

    /// Half-open physical pixel containment check without heap allocation.
    #[inline]
    pub fn contains_physical(&self, phys_x: i32, phys_y: i32, dpi_scale: f32) -> bool {
        if self.is_empty() {
            return false;
        }
        let (left, top, right, bottom) = self.to_physical_bounds(dpi_scale);
        right > left
            && bottom > top
            && phys_x >= left
            && phys_x < right
            && phys_y >= top
            && phys_y < bottom
    }

    /// Converts logical DIP rectangle into an integer [`aether_core::layout::Rect`].
    #[inline]
    pub fn to_core_rect(&self) -> Rect {
        Rect {
            x: self.x.round() as i32,
            y: self.y.round() as i32,
            width: self.width.round().max(0.0) as i32,
            height: self.height.round().max(0.0) as i32,
        }
    }
}

/// Exact caption window control button rectangles (top-right aligned).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WindowControlRects {
    pub minimize: ShellRect,
    pub maximize: ShellRect,
    pub close: ShellRect,
}

impl WindowControlRects {
    /// Combined bounding rectangle covering minimize, maximize, and close buttons.
    pub fn combined_bounds(&self) -> ShellRect {
        if self.minimize.is_empty() && self.close.is_empty() {
            return ShellRect::empty();
        }
        let x = self.minimize.x.min(self.maximize.x).min(self.close.x);
        let y = self.minimize.y.min(self.maximize.y).min(self.close.y);
        let r = self
            .minimize
            .right()
            .max(self.maximize.right())
            .max(self.close.right());
        let b = self
            .minimize
            .bottom()
            .max(self.maximize.bottom())
            .max(self.close.bottom());
        ShellRect::new(x, y, (r - x).max(0.0), (b - y).max(0.0))
    }
}

/// Interactive chrome element categories excluded from `HTCAPTION` window dragging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractiveKind {
    MinimizeButton,
    MaximizeButton,
    CloseButton,
    Tab(usize),
    NewTabButton,
    Omnibox,
    NavigationCluster,
    WorkspaceBadge,
    ActionPill,
    VerticalRailToggle,
    BookmarksBar,
    SplitDivider,
}

/// Named interactive chrome rectangle tested before `CaptionDrag`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InteractiveRegion {
    pub kind: InteractiveKind,
    pub rect: ShellRect,
}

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
                CLASSIC_TITLEBAR_HEIGHT,
                if config.compact_mode {
                    CLASSIC_COMPACT_TOOLBAR_HEIGHT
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

    /// Returns the side-by-side split WebView2 bounds from [`aether_core::layout::compute_split_bounds`].
    #[inline]
    pub fn compute_split_bounds(&self, ratio: f64) -> SplitBounds {
        compute_split_bounds(
            self.viewport_width.round() as i32,
            self.viewport_height.round() as i32,
            self.content_insets,
            ratio,
            SPLIT_DIVIDER_WIDTH as i32,
        )
    }
}

#[inline]
pub(crate) fn sanitize_dim(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn sanitize_dpi(dpi_scale: f32) -> f32 {
    if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale.clamp(0.5, 4.0)
    } else {
        1.0
    }
}

#[inline]
fn sanitize_rail_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(VERTICAL_RAIL_MIN_WIDTH, VERTICAL_RAIL_MAX_WIDTH)
    } else {
        VERTICAL_RAIL_DEFAULT_WIDTH
    }
}

#[inline]
fn sanitize_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.20, 0.80)
    } else {
        0.5
    }
}

fn compute_window_controls(
    vw: f32,
    caption_h: f32,
    compact_pill: bool,
    exclusions: &mut Vec<InteractiveRegion>,
) -> WindowControlRects {
    if vw <= 0.0 || caption_h <= 0.0 {
        return WindowControlRects::default();
    }
    let desired_w = if compact_pill {
        WINDOW_CONTROL_COMPACT_WIDTH
    } else {
        WINDOW_CONTROL_WIDTH
    };
    let ctrl_w = desired_w.min(vw / 3.0);
    let ctrl_h = if compact_pill {
        WINDOW_CONTROL_COMPACT_HEIGHT.min(caption_h)
    } else {
        caption_h
    };
    let ctrl_y = ((caption_h - ctrl_h) * 0.5).max(0.0);

    let close = ShellRect::new((vw - ctrl_w).max(0.0), ctrl_y, ctrl_w, ctrl_h);
    let maximize = ShellRect::new((vw - 2.0 * ctrl_w).max(0.0), ctrl_y, ctrl_w, ctrl_h);
    let minimize = ShellRect::new((vw - 3.0 * ctrl_w).max(0.0), ctrl_y, ctrl_w, ctrl_h);

    for (kind, rect) in [
        (InteractiveKind::MinimizeButton, minimize),
        (InteractiveKind::MaximizeButton, maximize),
        (InteractiveKind::CloseButton, close),
    ] {
        if !rect.is_empty() {
            exclusions.push(InteractiveRegion { kind, rect });
        }
    }

    WindowControlRects {
        minimize,
        maximize,
        close,
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_island_caption(
    vw: f32,
    caption_h: f32,
    controls_left: f32,
    vertical_tabs: bool,
    total_tab_count: usize,
    pinned_count: usize,
    omnibox_rect: &mut ShellRect,
    tab_strip_rect: &mut ShellRect,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    let pad = 8.0_f32;
    let gap = 6.0_f32;
    let item_h = (caption_h - 12.0).clamp(24.0, 34.0);
    let item_y = ((caption_h - item_h) * 0.5).max(0.0);

    let mut left_cursor = pad;
    let nav_w = if vw < 680.0 { 64.0 } else { 88.0 };
    if left_cursor + nav_w <= controls_left {
        let nav_rect = ShellRect::new(left_cursor, item_y, nav_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::NavigationCluster,
            rect: nav_rect,
        });
        left_cursor = nav_rect.right() + gap;
    }

    let ws_w = if vw < 680.0 { 36.0 } else { 76.0 };
    if left_cursor + ws_w <= controls_left - 40.0 {
        let ws_rect = ShellRect::new(left_cursor, item_y, ws_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::WorkspaceBadge,
            rect: ws_rect,
        });
        left_cursor = ws_rect.right() + gap;
    }

    let action_w = if vw >= 1080.0 {
        112.0
    } else if vw >= 720.0 {
        64.0
    } else {
        34.0
    };
    let mut right_cursor = (controls_left - gap).max(left_cursor);
    if right_cursor - action_w >= left_cursor + 80.0 {
        let action_rect = ShellRect::new(right_cursor - action_w, item_y, action_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::ActionPill,
            rect: action_rect,
        });
        right_cursor = (action_rect.x - gap).max(left_cursor);
    }

    let avail = (right_cursor - left_cursor).max(0.0);
    if avail <= 0.0 {
        return;
    }

    if vertical_tabs {
        let omni_w = avail.min(OMNIBOX_MAX_WIDTH);
        let omni_x = left_cursor + ((avail - omni_w) * 0.5).max(0.0);
        *omnibox_rect = ShellRect::new(omni_x, item_y, omni_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Omnibox,
            rect: *omnibox_rect,
        });
        return;
    }

    let omni_w = if avail >= OMNIBOX_MIN_WIDTH + 120.0 {
        ((avail * 0.36).clamp(OMNIBOX_MIN_WIDTH, OMNIBOX_MAX_WIDTH)).min(avail - 120.0)
    } else if avail >= 200.0 {
        (avail * 0.45).max(110.0)
    } else {
        avail
    };
    *omnibox_rect = ShellRect::new(left_cursor, item_y, omni_w, item_h);
    if !omnibox_rect.is_empty() {
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Omnibox,
            rect: *omnibox_rect,
        });
    }

    let strip_x = omnibox_rect.right() + gap;
    let strip_w = (right_cursor - strip_x).max(0.0);
    if strip_w >= 32.0 {
        let strip_h = HORIZONTAL_TAB_HEIGHT.min(caption_h);
        let strip_y = ((caption_h - strip_h) * 0.5).max(0.0);
        *tab_strip_rect = ShellRect::new(strip_x, strip_y, strip_w, strip_h);
        layout_horizontal_tabs(
            *tab_strip_rect,
            total_tab_count,
            pinned_count,
            tab_rects,
            visible_tab_range,
            is_tab_strip_scrollable,
            new_tab_button_rect,
            exclusions,
        );
    }
}

fn solve_spatial_caption(
    vw: f32,
    caption_h: f32,
    controls_left: f32,
    omnibox_rect: &mut ShellRect,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    let pad = 10.0_f32;
    let gap = 6.0_f32;
    let item_h = (caption_h - 8.0).clamp(20.0, 26.0);
    let item_y = ((caption_h - item_h) * 0.5).max(0.0);

    let mut left_cursor = pad;
    let ws_w = if vw < 640.0 { 44.0 } else { 88.0 };
    if left_cursor + ws_w <= controls_left - 40.0 {
        let ws_rect = ShellRect::new(left_cursor, item_y, ws_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::WorkspaceBadge,
            rect: ws_rect,
        });
        left_cursor = ws_rect.right() + gap;
    }

    let action_w = if vw >= 800.0 { 88.0 } else { 32.0 };
    let mut right_cursor = (controls_left - gap).max(left_cursor);
    if right_cursor - action_w >= left_cursor + 80.0 {
        let action_rect = ShellRect::new(right_cursor - action_w, item_y, action_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::ActionPill,
            rect: action_rect,
        });
        right_cursor = (action_rect.x - gap).max(left_cursor);
    }

    let avail = (right_cursor - left_cursor).max(0.0);
    if avail > 0.0 {
        let omni_w = avail.min(OMNIBOX_MAX_WIDTH);
        *omnibox_rect = ShellRect::new(left_cursor, item_y, omni_w, item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Omnibox,
            rect: *omnibox_rect,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_classic_bars(
    vw: f32,
    caption_h: f32,
    toolbar_h: f32,
    controls_left: f32,
    vertical_tabs: bool,
    compact_mode: bool,
    total_tab_count: usize,
    pinned_count: usize,
    omnibox_rect: &mut ShellRect,
    tab_strip_rect: &mut ShellRect,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    let pad = 8.0_f32;
    let gap = 6.0_f32;

    // Top 34 px titlebar row: workspace pill + horizontal tab strip (when not vertical) + window controls.
    let title_item_h = (caption_h - 6.0).clamp(20.0, 28.0);
    let title_item_y = ((caption_h - title_item_h) * 0.5).max(0.0);
    let mut top_left = pad;
    let ws_w = if vw < 640.0 { 44.0 } else { 96.0 };
    if top_left + ws_w <= controls_left - 24.0 {
        let ws_rect = ShellRect::new(top_left, title_item_y, ws_w, title_item_h);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::WorkspaceBadge,
            rect: ws_rect,
        });
        top_left = ws_rect.right() + gap;
    }

    if !vertical_tabs {
        let strip_right = (controls_left - gap).max(top_left);
        let strip_w = (strip_right - top_left).max(0.0);
        if strip_w >= 32.0 {
            let strip_h = HORIZONTAL_TAB_HEIGHT.min(caption_h);
            let strip_y = (caption_h - strip_h).max(0.0);
            *tab_strip_rect = ShellRect::new(top_left, strip_y, strip_w, strip_h);
            layout_horizontal_tabs(
                *tab_strip_rect,
                total_tab_count,
                pinned_count,
                tab_rects,
                visible_tab_range,
                is_tab_strip_scrollable,
                new_tab_button_rect,
                exclusions,
            );
        }
    }

    // Second toolbar row: nav cluster + omnibox + utility cluster.
    if toolbar_h > 0.0 {
        let tb_y = caption_h;
        let omni_h = (if compact_mode { 29.0_f32 } else { 34.0_f32 }).min(toolbar_h);
        let omni_y = tb_y + ((toolbar_h - omni_h) * 0.5).max(0.0);

        let mut tb_left = pad;
        let nav_w = if vw < 640.0 { 68.0 } else { 112.0 };
        if tb_left + nav_w <= vw - pad {
            let nav_rect = ShellRect::new(tb_left, omni_y, nav_w, omni_h);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::NavigationCluster,
                rect: nav_rect,
            });
            tb_left = nav_rect.right() + gap;
        }

        let action_w = if vw >= 960.0 { 160.0 } else { 80.0 };
        let mut tb_right = (vw - pad).max(tb_left);
        if tb_right - action_w >= tb_left + 80.0 {
            let action_rect = ShellRect::new(tb_right - action_w, omni_y, action_w, omni_h);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::ActionPill,
                rect: action_rect,
            });
            tb_right = (action_rect.x - gap).max(tb_left);
        }

        let omni_avail = (tb_right - tb_left).max(0.0);
        if omni_avail > 0.0 {
            *omnibox_rect = ShellRect::new(tb_left, omni_y, omni_avail, omni_h);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::Omnibox,
                rect: *omnibox_rect,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_horizontal_tabs(
    strip: ShellRect,
    total_tab_count: usize,
    pinned_count: usize,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    if strip.is_empty() {
        return;
    }

    let gap = 4.0_f32;
    let new_btn_size = 28.0_f32.min(strip.height).min(strip.width);
    let reserve_new_btn = if strip.width >= new_btn_size + gap {
        new_btn_size + gap
    } else {
        0.0
    };
    let tabs_avail_w = (strip.width - reserve_new_btn).max(0.0);
    let tab_h = HORIZONTAL_TAB_HEIGHT.min(strip.height);
    let tab_y = strip.y + ((strip.height - tab_h) * 0.5).max(0.0);

    if total_tab_count == 0 {
        if reserve_new_btn > 0.0 {
            let btn_rect = ShellRect::new(
                strip.x,
                strip.y + ((strip.height - new_btn_size) * 0.5).max(0.0),
                new_btn_size,
                new_btn_size,
            );
            *new_tab_button_rect = Some(btn_rect);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::NewTabButton,
                rect: btn_rect,
            });
        }
        return;
    }

    let mut cursor_x = strip.x;
    let max_x = strip.x + tabs_avail_w;
    let mut laid_out = 0usize;

    for idx in 0..pinned_count {
        if cursor_x + PINNED_TAB_WIDTH > max_x + 0.01 {
            *is_tab_strip_scrollable = true;
            break;
        }
        let rect = ShellRect::new(cursor_x, tab_y, PINNED_TAB_WIDTH, tab_h);
        tab_rects.push(rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Tab(idx),
            rect,
        });
        cursor_x = rect.right() + gap;
        laid_out += 1;
    }

    let unpinned_count = total_tab_count.saturating_sub(pinned_count);
    if unpinned_count > 0 && laid_out == pinned_count {
        let rem_w = (max_x - cursor_x).max(0.0);
        let unpinned_w = if rem_w > 0.0 {
            let total_gaps = gap * (unpinned_count.saturating_sub(1) as f32);
            ((rem_w - total_gaps) / (unpinned_count as f32))
                .clamp(MIN_HORIZONTAL_TAB_WIDTH, MAX_HORIZONTAL_TAB_WIDTH)
        } else {
            MIN_HORIZONTAL_TAB_WIDTH
        };

        for offset in 0..unpinned_count {
            let idx = pinned_count + offset;
            if cursor_x + unpinned_w > max_x + 0.01 {
                *is_tab_strip_scrollable = true;
                break;
            }
            let rect = ShellRect::new(cursor_x, tab_y, unpinned_w, tab_h);
            tab_rects.push(rect);
            exclusions.push(InteractiveRegion {
                kind: InteractiveKind::Tab(idx),
                rect,
            });
            cursor_x = rect.right() + gap;
            laid_out += 1;
        }
    }

    if total_tab_count > VIRTUAL_SCROLL_THRESHOLD && laid_out < total_tab_count {
        *is_tab_strip_scrollable = true;
    }
    *visible_tab_range = 0..laid_out;

    if reserve_new_btn > 0.0 {
        let btn_x = cursor_x.min(strip.right() - new_btn_size).max(strip.x);
        let btn_y = strip.y + ((strip.height - new_btn_size) * 0.5).max(0.0);
        let btn_rect = ShellRect::new(btn_x, btn_y, new_btn_size, new_btn_size);
        *new_tab_button_rect = Some(btn_rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::NewTabButton,
            rect: btn_rect,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_vertical_tab_rail(
    rail: ShellRect,
    collapsed: bool,
    total_tab_count: usize,
    tab_strip_rect: &mut ShellRect,
    tab_rects: &mut Vec<ShellRect>,
    visible_tab_range: &mut Range<usize>,
    is_tab_strip_scrollable: &mut bool,
    new_tab_button_rect: &mut Option<ShellRect>,
    exclusions: &mut Vec<InteractiveRegion>,
) {
    if rail.is_empty() {
        return;
    }

    let pad = if collapsed { 8.0 } else { 10.0 };
    let header_h = 36.0_f32.min(rail.height);
    if header_h >= 24.0 && rail.width >= 32.0 {
        let toggle_size = 28.0_f32.min(rail.width - 8.0).max(16.0);
        let toggle_x = if collapsed {
            rail.x + (rail.width - toggle_size) * 0.5
        } else {
            rail.right() - pad - toggle_size
        };
        let toggle_rect = ShellRect::new(
            toggle_x.max(rail.x),
            rail.y + ((header_h - toggle_size) * 0.5).max(0.0),
            toggle_size,
            toggle_size,
        );
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::VerticalRailToggle,
            rect: toggle_rect,
        });
    }

    let strip_y = rail.y + header_h;
    let footer_reserve = 36.0_f32;
    let strip_h = (rail.bottom() - strip_y - footer_reserve).max(0.0);
    let strip_w = (rail.width - pad * 2.0).max(0.0);

    *tab_strip_rect = ShellRect::new(rail.x + pad, strip_y, strip_w, strip_h);
    tab_rects.clear();
    *is_tab_strip_scrollable = false;

    let mut cursor_y = tab_strip_rect.y;
    let gap = 2.0_f32;
    let mut laid_out = 0usize;
    for idx in 0..total_tab_count {
        if cursor_y + VERTICAL_TAB_HEIGHT > tab_strip_rect.bottom() + 0.01 {
            *is_tab_strip_scrollable = true;
            break;
        }
        let rect = ShellRect::new(tab_strip_rect.x, cursor_y, strip_w, VERTICAL_TAB_HEIGHT);
        tab_rects.push(rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::Tab(idx),
            rect,
        });
        cursor_y = rect.bottom() + gap;
        laid_out += 1;
    }

    *visible_tab_range = 0..laid_out;
    if total_tab_count > VIRTUAL_SCROLL_THRESHOLD && laid_out < total_tab_count {
        *is_tab_strip_scrollable = true;
    }

    if strip_w > 0.0 && rail.bottom() - strip_y >= 28.0 {
        let btn_h = 28.0_f32;
        let btn_y = (rail.bottom() - btn_h - 4.0).max(strip_y);
        let btn_rect = ShellRect::new(rail.x + pad, btn_y, strip_w, btn_h);
        *new_tab_button_rect = Some(btn_rect);
        exclusions.push(InteractiveRegion {
            kind: InteractiveKind::NewTabButton,
            rect: btn_rect,
        });
    }
}

fn compute_split_divider(
    vw: f32,
    vh: f32,
    insets: ChromeLayoutInsets,
    split_ratio: f32,
    exclusions: &mut Vec<InteractiveRegion>,
) -> Option<ShellRect> {
    let bounds = compute_split_bounds(
        vw.round() as i32,
        vh.round() as i32,
        insets,
        f64::from(split_ratio),
        SPLIT_DIVIDER_WIDTH as i32,
    );
    let div_w = (bounds.right.x - (bounds.left.x + bounds.left.width)).max(0);
    if div_w <= 0 || bounds.left.height <= 0 {
        return None;
    }
    let rect = ShellRect::new(
        (bounds.left.x + bounds.left.width) as f32,
        bounds.left.y as f32,
        div_w as f32,
        bounds.left.height as f32,
    );
    exclusions.push(InteractiveRegion {
        kind: InteractiveKind::SplitDivider,
        rect,
    });
    Some(rect)
}

#[inline]
fn mirror_shell_rect_x(rect: ShellRect, viewport_w: f32) -> ShellRect {
    if rect.is_empty() {
        return rect;
    }
    ShellRect::new(
        (viewport_w - rect.right()).max(0.0),
        rect.y,
        rect.width,
        rect.height,
    )
}

fn apply_rtl_mirror(layout: &mut ShellLayout) {
    let vw = layout.viewport_width;
    layout.caption_rect = mirror_shell_rect_x(layout.caption_rect, vw);
    layout.toolbar_rect = layout.toolbar_rect.map(|r| mirror_shell_rect_x(r, vw));
    layout.bookmarks_bar_rect = layout
        .bookmarks_bar_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    layout.window_controls.minimize = mirror_shell_rect_x(layout.window_controls.minimize, vw);
    layout.window_controls.maximize = mirror_shell_rect_x(layout.window_controls.maximize, vw);
    layout.window_controls.close = mirror_shell_rect_x(layout.window_controls.close, vw);
    layout.tab_strip_rect = mirror_shell_rect_x(layout.tab_strip_rect, vw);
    for rect in &mut layout.tab_rects {
        *rect = mirror_shell_rect_x(*rect, vw);
    }
    layout.new_tab_button_rect = layout
        .new_tab_button_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    layout.omnibox_rect = mirror_shell_rect_x(layout.omnibox_rect, vw);
    layout.vertical_rail_rect = layout
        .vertical_rail_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    layout.split_divider_rect = layout
        .split_divider_rect
        .map(|r| mirror_shell_rect_x(r, vw));
    for region in &mut layout.interactive_exclusions {
        region.rect = mirror_shell_rect_x(region.rect, vw);
    }
    std::mem::swap(
        &mut layout.content_insets.left,
        &mut layout.content_insets.right,
    );
}

/// Solved N-pane split view geometry supporting 2–4 panes and divider tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitBoundsN {
    pub layout: SplitLayoutPreset,
    pub panes: Vec<Rect>,
    pub dividers: Vec<Rect>,
}

#[inline]
fn clamp_split_f64(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(0.2, 0.8)
    } else {
        0.5
    }
}

#[inline]
fn split_two_axis(total: i32, div: i32, ratio: f64) -> (i32, i32) {
    let inner = total.saturating_sub(div).max(0);
    let first = ((inner as f64) * clamp_split_f64(ratio)).floor() as i32;
    let second = inner.saturating_sub(first).max(0);
    (first, second)
}

#[inline]
fn split_three_axis(total: i32, div: i32, ratio: f64, secondary_ratio: f64) -> (i32, i32, i32) {
    let inner = total.saturating_sub(div.saturating_mul(2)).max(0);
    let r1 = if ratio.is_finite() {
        ratio.clamp(0.15, 0.70)
    } else {
        1.0 / 3.0
    };
    let r2 = clamp_split_f64(secondary_ratio);
    let first = ((inner as f64) * r1).floor() as i32;
    let rem = inner.saturating_sub(first).max(0);
    let second = ((rem as f64) * r2).floor() as i32;
    let third = rem.saturating_sub(second).max(0);
    (first, second, third)
}

#[inline]
fn mirror_core_rect_in_avail(rect: Rect, avail: Rect) -> Rect {
    let rel_x = rect.x.saturating_sub(avail.x);
    let mirrored_rel_x = avail.width.saturating_sub(rel_x).saturating_sub(rect.width);
    Rect {
        x: avail.x.saturating_add(mirrored_rel_x.max(0)),
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Computes deterministic N-pane split view rectangles for all 7 [`SplitLayoutPreset`] modes
/// (`cols-2`, `rows-2`, `cols-3`, `rows-3`, `main-left-3`, `main-top-3`, `grid-4`), with optional RTL mirroring.
#[allow(clippy::too_many_arguments)]
pub fn compute_split_bounds_n(
    window_width: i32,
    window_height: i32,
    insets: ChromeLayoutInsets,
    layout: SplitLayoutPreset,
    ratio: f64,
    secondary_ratio: f64,
    cross_ratio: f64,
    divider_width: i32,
    is_rtl: bool,
) -> SplitBoundsN {
    let avail = compute_single_bounds(window_width, window_height, insets);
    let div = divider_width.max(0);

    let (mut panes, mut dividers) = match layout {
        SplitLayoutPreset::Cols2 => {
            let (w0, w1) = split_two_axis(avail.width, div, ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: w0,
                height: avail.height,
            };
            let d0 = Rect {
                x: avail.x.saturating_add(w0),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p1 = Rect {
                x: d0.x.saturating_add(div),
                y: avail.y,
                width: w1,
                height: avail.height,
            };
            (vec![p0, p1], vec![d0])
        }
        SplitLayoutPreset::Rows2 => {
            let (h0, h1) = split_two_axis(avail.height, div, ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: avail.width,
                height: h0,
            };
            let d0 = Rect {
                x: avail.x,
                y: avail.y.saturating_add(h0),
                width: avail.width,
                height: div,
            };
            let p1 = Rect {
                x: avail.x,
                y: d0.y.saturating_add(div),
                width: avail.width,
                height: h1,
            };
            (vec![p0, p1], vec![d0])
        }
        SplitLayoutPreset::Cols3 => {
            let (w0, w1, w2) = split_three_axis(avail.width, div, ratio, secondary_ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: w0,
                height: avail.height,
            };
            let d0 = Rect {
                x: avail.x.saturating_add(w0),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p1 = Rect {
                x: d0.x.saturating_add(div),
                y: avail.y,
                width: w1,
                height: avail.height,
            };
            let d1 = Rect {
                x: p1.x.saturating_add(w1),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p2 = Rect {
                x: d1.x.saturating_add(div),
                y: avail.y,
                width: w2,
                height: avail.height,
            };
            (vec![p0, p1, p2], vec![d0, d1])
        }
        SplitLayoutPreset::Rows3 => {
            let (h0, h1, h2) = split_three_axis(avail.height, div, ratio, secondary_ratio);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: avail.width,
                height: h0,
            };
            let d0 = Rect {
                x: avail.x,
                y: avail.y.saturating_add(h0),
                width: avail.width,
                height: div,
            };
            let p1 = Rect {
                x: avail.x,
                y: d0.y.saturating_add(div),
                width: avail.width,
                height: h1,
            };
            let d1 = Rect {
                x: avail.x,
                y: p1.y.saturating_add(h1),
                width: avail.width,
                height: div,
            };
            let p2 = Rect {
                x: avail.x,
                y: d1.y.saturating_add(div),
                width: avail.width,
                height: h2,
            };
            (vec![p0, p1, p2], vec![d0, d1])
        }
        SplitLayoutPreset::MainLeft3 => {
            let (left_w, right_w) = split_two_axis(avail.width, div, ratio);
            let (top_h, bottom_h) = split_two_axis(avail.height, div, cross_ratio);
            let right_x = avail.x.saturating_add(left_w).saturating_add(div);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: left_w,
                height: avail.height,
            };
            let d_vert = Rect {
                x: avail.x.saturating_add(left_w),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let p1 = Rect {
                x: right_x,
                y: avail.y,
                width: right_w,
                height: top_h,
            };
            let d_horiz = Rect {
                x: right_x,
                y: avail.y.saturating_add(top_h),
                width: right_w,
                height: div,
            };
            let p2 = Rect {
                x: right_x,
                y: d_horiz.y.saturating_add(div),
                width: right_w,
                height: bottom_h,
            };
            (vec![p0, p1, p2], vec![d_vert, d_horiz])
        }
        SplitLayoutPreset::MainTop3 => {
            let (top_h, bottom_h) = split_two_axis(avail.height, div, ratio);
            let (left_w, right_w) = split_two_axis(avail.width, div, cross_ratio);
            let bottom_y = avail.y.saturating_add(top_h).saturating_add(div);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: avail.width,
                height: top_h,
            };
            let d_horiz = Rect {
                x: avail.x,
                y: avail.y.saturating_add(top_h),
                width: avail.width,
                height: div,
            };
            let p1 = Rect {
                x: avail.x,
                y: bottom_y,
                width: left_w,
                height: bottom_h,
            };
            let d_vert = Rect {
                x: avail.x.saturating_add(left_w),
                y: bottom_y,
                width: div,
                height: bottom_h,
            };
            let p2 = Rect {
                x: d_vert.x.saturating_add(div),
                y: bottom_y,
                width: right_w,
                height: bottom_h,
            };
            (vec![p0, p1, p2], vec![d_horiz, d_vert])
        }
        SplitLayoutPreset::Grid4 => {
            let (left_w, right_w) = split_two_axis(avail.width, div, ratio);
            let (top_h, bottom_h) = split_two_axis(avail.height, div, cross_ratio);
            let right_x = avail.x.saturating_add(left_w).saturating_add(div);
            let bottom_y = avail.y.saturating_add(top_h).saturating_add(div);
            let p0 = Rect {
                x: avail.x,
                y: avail.y,
                width: left_w,
                height: top_h,
            };
            let p1 = Rect {
                x: right_x,
                y: avail.y,
                width: right_w,
                height: top_h,
            };
            let p2 = Rect {
                x: avail.x,
                y: bottom_y,
                width: left_w,
                height: bottom_h,
            };
            let p3 = Rect {
                x: right_x,
                y: bottom_y,
                width: right_w,
                height: bottom_h,
            };
            let d_vert = Rect {
                x: avail.x.saturating_add(left_w),
                y: avail.y,
                width: div,
                height: avail.height,
            };
            let d_horiz = Rect {
                x: avail.x,
                y: avail.y.saturating_add(top_h),
                width: avail.width,
                height: div,
            };
            (vec![p0, p1, p2, p3], vec![d_vert, d_horiz])
        }
    };

    if is_rtl {
        for p in &mut panes {
            *p = mirror_core_rect_in_avail(*p, avail);
        }
        for d in &mut dividers {
            *d = mirror_core_rect_in_avail(*d, avail);
        }
    }

    SplitBoundsN {
        layout,
        panes,
        dividers,
    }
}
