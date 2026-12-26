import type { StudioPaletteConfig } from '@shared/types';
import { DEFAULT_STUDIO_PALETTE } from '@shared/constants';

export function normalizeHexColor(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const cleaned = raw.trim().replace(/^#/, '');
  if (/^[0-9a-f]{3}$/i.test(cleaned)) {
    return `#${cleaned[0]}${cleaned[0]}${cleaned[1]}${cleaned[1]}${cleaned[2]}${cleaned[2]}`.toLowerCase();
  }
  if (/^[0-9a-f]{6}$/i.test(cleaned)) {
    return `#${cleaned.toLowerCase()}`;
  }
  return null;
}

export function hexToRgb(hex: string): { r: number; g: number; b: number } {
  const normalized = normalizeHexColor(hex) ?? '#6366f1';
  const intVal = parseInt(normalized.slice(1), 16);
  return {
    r: (intVal >> 16) & 255,
    g: (intVal >> 8) & 255,
    b: intVal & 255,
  };
}

export function rgbToHex(r: number, g: number, b: number): string {
  const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  return (
    '#' +
    [clamp(r), clamp(g), clamp(b)]
      .map((n) => n.toString(16).padStart(2, '0'))
      .join('')
  );
}

export function mixHex(hexA: string, hexB: string, t: number): string {
  const a = hexToRgb(hexA);
  const b = hexToRgb(hexB);
  const ratio = Math.max(0, Math.min(1, t));
  return rgbToHex(
    a.r + (b.r - a.r) * ratio,
    a.g + (b.g - a.g) * ratio,
    a.b + (b.b - a.b) * ratio
  );
}

export function relativeLuminance(hex: string): number {
  const { r, g, b } = hexToRgb(hex);
  const toLinear = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
}

export function getContrastRatio(hexA: string, hexB: string): number {
  const l1 = relativeLuminance(hexA);
  const l2 = relativeLuminance(hexB);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

/**
 * Pick high-contrast foreground (#0f172a or #ffffff) for elements filled with bgHex.
 */
export function getContrastTextColor(bgHex: string): '#0f172a' | '#ffffff' {
  const darkContrast = getContrastRatio(bgHex, '#0f172a');
  const whiteContrast = getContrastRatio(bgHex, '#ffffff');
  return darkContrast >= whiteContrast ? '#0f172a' : '#ffffff';
}

export function computeAccentHover(accentHex: string, darkPolarity: boolean): string {
  return darkPolarity ? mixHex(accentHex, '#ffffff', 0.22) : mixHex(accentHex, '#0f172a', 0.18);
}

export function shiftHueHex(hex: string, degrees: number): string {
  const { r: rRaw, g: gRaw, b: bRaw } = hexToRgb(hex);
  const r = rRaw / 255;
  const g = gRaw / 255;
  const b = bRaw / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  let h = 0;
  let s = 0;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    switch (max) {
      case r:
        h = (g - b) / d + (g < b ? 6 : 0);
        break;
      case g:
        h = (b - r) / d + 2;
        break;
      default:
        h = (r - g) / d + 4;
        break;
    }
    h *= 60;
  }
  if (s < 0.08) {
    return normalizeHexColor(hex) ?? '#2563eb';
  }
  h = (h + degrees + 360) % 360;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;
  let r1 = 0;
  let g1 = 0;
  let b1 = 0;
  if (h < 60) {
    r1 = c;
    g1 = x;
  } else if (h < 120) {
    r1 = x;
    g1 = c;
  } else if (h < 180) {
    g1 = c;
    b1 = x;
  } else if (h < 240) {
    g1 = x;
    b1 = c;
  } else if (h < 300) {
    r1 = x;
    b1 = c;
  } else {
    r1 = c;
    b1 = x;
  }
  return rgbToHex((r1 + m) * 255, (g1 + m) * 255, (b1 + m) * 255);
}

/**
 * Guarantee >= minContrast (default 4.5:1 WCAG AA, 7.0:1 for AAA) for accent-colored text
 * against surfaceHex (and optionally elevatedHex / tonalSurfaceHighestHex so text on raised
 * cards, pills, and active surfaces also passes).
 */
export function computeAccessibleAccentText(
  accentHex: string,
  darkPolarity: boolean,
  surfaceHex: string,
  minContrast = 4.5,
  elevatedHex?: string,
  tonalSurfaceHighestHex?: string
): string {
  const normalized = normalizeHexColor(accentHex) ?? '#2563eb';
  const meets = (candidate: string, threshold: number): boolean =>
    getContrastRatio(candidate, surfaceHex) >= threshold &&
    (!elevatedHex || getContrastRatio(candidate, elevatedHex) >= threshold) &&
    (!tonalSurfaceHighestHex ||
      getContrastRatio(candidate, tonalSurfaceHighestHex) >= threshold);
  if (meets(normalized, minContrast)) {
    return normalized;
  }
  const target = darkPolarity ? '#ffffff' : minContrast >= 7.0 ? '#000000' : '#0f172a';
  const targetRatio = minContrast + 0.05;
  for (let step = 1; step <= 40; step++) {
    const candidate = mixHex(normalized, target, step / 40);
    if (meets(candidate, targetRatio)) {
      return candidate;
    }
  }
  return target;
}

function linearToSrgbChannel(c: number): number {
  const clamped = Math.max(0, Math.min(1, c));
  return clamped <= 0.0031308
    ? 12.92 * clamped
    : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
}

function srgbToLinearChannel(c: number): number {
  const s = Math.max(0, Math.min(1, c / 255));
  return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

function oklabToLinearSrgb(L: number, a: number, b: number): { r: number; g: number; b: number } {
  const l_ = L + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = L - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = L - 0.0894841775 * a - 1.2914855480 * b;

  const l = l_ * l_ * l_;
  const m = m_ * m_ * m_;
  const s = s_ * s_ * s_;

  return {
    r: +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    g: -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    b: -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
  };
}

function isInLinearSrgbGamut(rgb: { r: number; g: number; b: number }): boolean {
  const eps = 1e-4;
  return (
    rgb.r >= -eps &&
    rgb.r <= 1 + eps &&
    rgb.g >= -eps &&
    rgb.g <= 1 + eps &&
    rgb.b >= -eps &&
    rgb.b <= 1 + eps
  );
}

/**
 * Converts OKLCH `(L in [0..1], C in [0..0.4], H in [0..360))` to `#rrggbb`,
 * gamut-mapping chroma smoothly via binary search so saturated hues never clip harshly.
 */
export function oklchToHex(luminance: number, chroma: number, hueDeg: number): string {
  const L = Number.isFinite(luminance) ? Math.max(0, Math.min(1, luminance)) : 0.58;
  const C = Number.isFinite(chroma) ? Math.max(0, Math.min(0.4, chroma)) : 0.14;
  const hRad = (((Number.isFinite(hueDeg) ? hueDeg : 260) % 360) + 360) % 360 * (Math.PI / 180);
  const cosH = Math.cos(hRad);
  const sinH = Math.sin(hRad);

  let rgb = oklabToLinearSrgb(L, C * cosH, C * sinH);
  if (!isInLinearSrgbGamut(rgb)) {
    let low = 0;
    let high = C;
    for (let i = 0; i < 16; i++) {
      const mid = (low + high) * 0.5;
      const cand = oklabToLinearSrgb(L, mid * cosH, mid * sinH);
      if (isInLinearSrgbGamut(cand)) {
        low = mid;
        rgb = cand;
      } else {
        high = mid;
      }
    }
  }

  return rgbToHex(
    linearToSrgbChannel(rgb.r) * 255,
    linearToSrgbChannel(rgb.g) * 255,
    linearToSrgbChannel(rgb.b) * 255
  );
}

/**
 * Converts `#rrggbb` to approximate `{ l, c, h }` in OKLCH space.
 */
export function hexToOklch(hex: string): { l: number; c: number; h: number } {
  const { r, g, b } = hexToRgb(hex);
  const lr = srgbToLinearChannel(r);
  const lg = srgbToLinearChannel(g);
  const lb = srgbToLinearChannel(b);

  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);

  const L = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
  const a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
  const okb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;

  const c = Math.sqrt(a * a + okb * okb);
  let h = (Math.atan2(okb, a) * 180) / Math.PI;
  if (h < 0) h += 360;
  return {
    l: Number(L.toFixed(4)),
    c: Number(c.toFixed(4)),
    h: Number(h.toFixed(2)),
  };
}

export interface StudioPaletteTokens {
  accentHex: string;
  accentHover: string;
  accentFg: '#0f172a' | '#ffffff';
  accentText: string;
  accentSoft: string;
  accentRing: string;
  workspaceTint: string;
  ambient: string;
  wcagRatio: number;
  wcagLevel: 'AA' | 'AAA';
  microGrain: boolean;
}

/**
 * Computes OKLCH Studio Palette tokens with guaranteed WCAG AA (>=4.5:1) or AAA (>=7.0:1)
 * accent text contrast across `surfaceHex` and optional raised surfaces (`elevatedHex`,
 * `tonalSurfaceHighestHex`), reporting the worst-case (minimum) contrast ratio in `wcagRatio`.
 */
export function computeStudioPaletteTokens(
  config: StudioPaletteConfig = DEFAULT_STUDIO_PALETTE,
  darkPolarity = true,
  surfaceHex = darkPolarity ? '#191c1f' : '#f8f9fc',
  elevatedHex?: string,
  tonalSurfaceHighestHex?: string
): StudioPaletteTokens {
  const accentHex = oklchToHex(config.luminance, config.chroma, config.hue);
  const { r, g, b } = hexToRgb(accentHex);
  const wcagLevel = config.wcagLevel === 'AAA' ? 'AAA' : 'AA';
  const minContrast = wcagLevel === 'AAA' ? 7.0 : 4.5;
  const accentText = computeAccessibleAccentText(
    accentHex,
    darkPolarity,
    surfaceHex,
    minContrast,
    elevatedHex,
    tonalSurfaceHighestHex
  );
  const accentHover = computeAccentHover(accentHex, darkPolarity);
  const accentFg = getContrastTextColor(accentHex);
  const softAlpha = darkPolarity ? 0.16 : 0.11;
  const ringAlpha = darkPolarity ? 0.34 : 0.26;
  const tintAlpha = darkPolarity ? 0.065 : 0.05;

  const surfaceRatios = [getContrastRatio(accentText, surfaceHex)];
  if (elevatedHex) {
    surfaceRatios.push(getContrastRatio(accentText, elevatedHex));
  }
  if (tonalSurfaceHighestHex) {
    surfaceRatios.push(getContrastRatio(accentText, tonalSurfaceHighestHex));
  }

  return {
    accentHex,
    accentHover,
    accentFg,
    accentText,
    accentSoft: `rgba(${r}, ${g}, ${b}, ${softAlpha})`,
    accentRing: `rgba(${r}, ${g}, ${b}, ${ringAlpha})`,
    workspaceTint: `rgba(${r}, ${g}, ${b}, ${tintAlpha})`,
    ambient: `radial-gradient(ellipse 65% 42% at 50% -6%, rgba(${r}, ${g}, ${b}, 0.045), transparent 72%)`,
    wcagRatio: Math.min(...surfaceRatios),
    wcagLevel,
    microGrain: Boolean(config.microGrain),
  };
}
