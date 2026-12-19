//! sRGB color types, Win32 `COLORREF` / Direct2D conversions, and WCAG contrast math.

use serde::{Deserialize, Serialize};

/// 8-bit per channel sRGB color with Win32 `COLORREF` conversion and WCAG luminance math.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb8 {
    /// Constructs an opaque sRGB color.
    #[inline]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Converts RGB channels to Win32 GDI `COLORREF` (`0x00BBGGRR`).
    #[inline]
    pub const fn to_colorref(self) -> u32 {
        ((self.b as u32) << 16) | ((self.g as u32) << 8) | (self.r as u32)
    }

    /// Computes WCAG 2.1 relative luminance (`0.0..=1.0`) from sRGB channels.
    #[inline]
    pub fn relative_luminance(self) -> f64 {
        fn linearize(channel: u8) -> f64 {
            let s = f64::from(channel) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b)
    }

    /// Computes WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque colors.
    #[inline]
    pub fn wcag_contrast_ratio(self, other: Rgb8) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let lighter = l1.max(l2);
        let darker = l1.min(l2);
        (lighter + 0.05) / (darker + 0.05)
    }
}

/// 8-bit per channel sRGBA color with Win32 `COLORREF` and Direct2D conversions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    /// Constructs an opaque color (`a = 255`).
    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Constructs a color with explicit alpha (`0..=255`).
    #[inline]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Converts RGB channels to Win32 GDI `COLORREF` (`0x00BBGGRR`).
    #[inline]
    pub const fn to_colorref(self) -> u32 {
        ((self.b as u32) << 16) | ((self.g as u32) << 8) | (self.r as u32)
    }

    /// Converts RGBA channels to normalized Direct2D `D2D1_COLOR_F` (`[r, g, b, a]` in `0.0..=1.0`).
    #[inline]
    pub fn to_d2d_color_f(self) -> [f32; 4] {
        [
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
            f32::from(self.a) / 255.0,
        ]
    }

    /// Computes WCAG 2.1 relative luminance (`0.0..=1.0`) from sRGB channels.
    #[inline]
    pub fn relative_luminance(self) -> f64 {
        Rgb8::from(self).relative_luminance()
    }

    /// Computes WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque colors.
    #[inline]
    pub fn wcag_contrast_ratio(self, other: Rgba8) -> f64 {
        Rgb8::from(self).wcag_contrast_ratio(Rgb8::from(other))
    }
}

impl From<Rgba8> for Rgb8 {
    #[inline]
    fn from(c: Rgba8) -> Self {
        Self::new(c.r, c.g, c.b)
    }
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between foreground and background colors.
/// Accepts either [`Rgb8`] or [`Rgba8`].
#[inline]
pub fn wcag_contrast_ratio(fg: impl Into<Rgb8>, bg: impl Into<Rgb8>) -> f64 {
    fg.into().wcag_contrast_ratio(bg.into())
}
