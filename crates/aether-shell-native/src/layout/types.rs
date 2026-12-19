//! Core layout geometry primitives, interactive region types, and input sanitizers.

use super::{VERTICAL_RAIL_DEFAULT_WIDTH, VERTICAL_RAIL_MAX_WIDTH, VERTICAL_RAIL_MIN_WIDTH};
use aether_core::layout::Rect;
use serde::{Deserialize, Serialize};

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
pub(super) fn sanitize_rail_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(VERTICAL_RAIL_MIN_WIDTH, VERTICAL_RAIL_MAX_WIDTH)
    } else {
        VERTICAL_RAIL_DEFAULT_WIDTH
    }
}

#[inline]
pub(super) fn sanitize_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.20, 0.80)
    } else {
        0.5
    }
}
