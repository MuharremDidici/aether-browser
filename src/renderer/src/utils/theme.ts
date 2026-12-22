import type {
  AetherModManifest,
  BrowserSettings,
  EcoMode,
  StudioPaletteConfig,
  TabGroupColor,
  ThemeMode,
} from '@shared/types';
import { DEFAULT_STUDIO_PALETTE, TAB_GROUP_COLORS } from '@shared/constants';

export const VALID_THEMES: ReadonlySet<ThemeMode> = new Set<ThemeMode>([
  'dark',
  'light',
  'midnight',
  'system',
  'nord',
  'rose-pine',
  'forest',
  'paper',
]);

export interface AccentPreset {
  id: string;
  label: string;
  hex: string;
  lightHex?: string;
  hover: string;
  soft: string;
}

export interface ThemePalettePreview {
  bg: string;
  surface: string;
  elevated: string;
  border: string;
  text: string;
}

export interface ThemeDefinition {
  id: ThemeMode;
  polarity: 'light' | 'dark' | 'system';
  labelKey: string;
  swatches: ThemePalettePreview;
}

export const THEME_DEFINITIONS: ThemeDefinition[] = [
  {
    id: 'dark',
    polarity: 'dark',
    labelKey: 'settings.themeDark',
    swatches: {
      bg: '#111416',
      surface: '#191c1f',
      elevated: '#272a2d',
      border: 'rgba(255,255,255,0.08)',
      text: '#e1e2e6',
    },
  },
  {
    id: 'light',
    polarity: 'light',
    labelKey: 'settings.themeLight',
    swatches: {
      bg: '#f2f3f7',
      surface: '#ffffff',
      elevated: '#edeef2',
      border: 'rgba(24,28,80,0.08)',
      text: '#191c1f',
    },
  },
  {
    id: 'midnight',
    polarity: 'dark',
    labelKey: 'settings.themeMidnight',
    swatches: {
      bg: '#000000',
      surface: '#0b0d13',
      elevated: '#141822',
      border: 'rgba(255,255,255,0.085)',
      text: '#f8fafc',
    },
  },
  {
    id: 'nord',
    polarity: 'dark',
    labelKey: 'settings.themeNord',
    swatches: {
      bg: '#232832',
      surface: '#2e3440',
      elevated: '#3b4252',
      border: 'rgba(216,222,233,0.11)',
      text: '#eceff4',
    },
  },
  {
    id: 'rose-pine',
    polarity: 'dark',
    labelKey: 'settings.themeRosePine',
    swatches: {
      bg: '#171522',
      surface: '#1f1d2e',
      elevated: '#28253d',
      border: 'rgba(224,222,244,0.1)',
      text: '#e0def4',
    },
  },
  {
    id: 'forest',
    polarity: 'dark',
    labelKey: 'settings.themeForest',
    swatches: {
      bg: '#0c1511',
      surface: '#122019',
      elevated: '#1a2d23',
      border: 'rgba(209,250,229,0.095)',
      text: '#ecfdf5',
    },
  },
  {
    id: 'paper',
    polarity: 'light',
    labelKey: 'settings.themePaper',
    swatches: {
      bg: '#f3ede0',
      surface: '#fdfaf3',
      elevated: '#e8dfcc',
      border: 'rgba(31,28,24,0.1)',
      text: '#1f1c18',
    },
  },
  {
    id: 'system',
    polarity: 'system',
    labelKey: 'settings.themeSystem',
    swatches: {
      bg: '#111416',
      surface: '#f2f3f7',
      elevated: '#272a2d',
      border: 'rgba(148,163,184,0.3)',
      text: '#e1e2e6',
    },
  },
];

export const ACCENT_PRESETS: AccentPreset[] = [
  {
    id: 'cobalt',
    label: 'Cobalt',
    hex: '#5b8def',
    lightHex: '#2563eb',
    hover: '#7ca5f5',
    soft: 'rgba(91, 141, 239, 0.16)',
  },
  { id: 'indigo', label: 'Indigo', hex: '#6366f1', lightHex: '#181c50', hover: '#818cf8', soft: 'rgba(99, 102, 241, 0.18)' },
  { id: 'emerald', label: 'Emerald', hex: '#10b981', hover: '#34d399', soft: 'rgba(16, 185, 129, 0.18)' },
  { id: 'cyan', label: 'Cyan', hex: '#06b6d4', hover: '#22d3ee', soft: 'rgba(6, 182, 212, 0.18)' },
  { id: 'violet', label: 'Violet', hex: '#8b5cf6', hover: '#a78bfa', soft: 'rgba(139, 92, 246, 0.18)' },
  { id: 'rose', label: 'Rose', hex: '#f43f5e', hover: '#fb7185', soft: 'rgba(244, 63, 94, 0.18)' },
  { id: 'amber', label: 'Amber', hex: '#f59e0b', hover: '#fbbf24', soft: 'rgba(245, 158, 11, 0.18)' },
  { id: 'sky', label: 'Sky', hex: '#0ea5e9', hover: '#38bdf8', soft: 'rgba(14, 165, 233, 0.18)' },
  { id: 'teal', label: 'Teal', hex: '#14b8a6', lightHex: '#0f766e', hover: '#2dd4bf', soft: 'rgba(20, 184, 166, 0.18)' },
];

const ACCENT_STORAGE_KEY = 'aether.accent';
const CUSTOM_ACCENT_STORAGE_KEY = 'aether.customAccentHex';

const THEME_CLASS_LIST = [
  'dark',
  'theme-midnight',
  'theme-nord',
  'theme-rose-pine',
  'theme-forest',
  'theme-paper',
] as const;

const EFFECTIVE_SURFACE_HEX: Record<Exclude<ThemeMode, 'system'>, string> = {
  light: '#ffffff',
  paper: '#fdfaf3',
  dark: '#191c1f',
  midnight: '#0b0d13',
  nord: '#2e3440',
  'rose-pine': '#1f1d2e',
  forest: '#122019',
};

const EFFECTIVE_ELEVATED_HEX: Record<Exclude<ThemeMode, 'system'>, string> = {
  light: '#edeef2',
  paper: '#e8dfcc',
  dark: '#272a2d',
  midnight: '#141822',
  nord: '#3b4252',
  'rose-pine': '#28253d',
  forest: '#1a2d23',
};

export function getGroupColorHex(color?: TabGroupColor | string | null): string {
  if (!color) return '#6366f1';
  return (TAB_GROUP_COLORS as Record<string, { hex: string }>)[color]?.hex ?? '#6366f1';
}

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
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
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
 * against surfaceHex (and optionally elevatedHex so text on elevated cards/pills also passes).
 */
export function computeAccessibleAccentText(
  accentHex: string,
  darkPolarity: boolean,
  surfaceHex: string,
  minContrast = 4.5,
  elevatedHex?: string
): string {
  const normalized = normalizeHexColor(accentHex) ?? '#2563eb';
  const meets = (candidate: string, threshold: number): boolean =>
    getContrastRatio(candidate, surfaceHex) >= threshold &&
    (!elevatedHex || getContrastRatio(candidate, elevatedHex) >= threshold);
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
  accentSoft30: string;
  accentRing: string;
  workspaceTint: string;
  ambient: string;
  wcagRatio: number;
  wcagLevel: 'AA' | 'AAA';
  microGrain: boolean;
}

/**
 * Computes OKLCH Studio Palette tokens with guaranteed WCAG AA (>=4.5:1) or AAA (>=7.0:1)
 * accent text contrast on `surfaceHex`.
 */
export function computeStudioPaletteTokens(
  config: StudioPaletteConfig = DEFAULT_STUDIO_PALETTE,
  darkPolarity = true,
  surfaceHex = darkPolarity ? '#191c1f' : '#ffffff'
): StudioPaletteTokens {
  const accentHex = oklchToHex(config.luminance, config.chroma, config.hue);
  const { r, g, b } = hexToRgb(accentHex);
  const wcagLevel = config.wcagLevel === 'AAA' ? 'AAA' : 'AA';
  const minContrast = wcagLevel === 'AAA' ? 7.0 : 4.5;
  const accentText = computeAccessibleAccentText(accentHex, darkPolarity, surfaceHex, minContrast);
  const accentHover = computeAccentHover(accentHex, darkPolarity);
  const accentFg = getContrastTextColor(accentHex);
  const softAlpha = darkPolarity ? 0.16 : 0.11;
  const ringAlpha = darkPolarity ? 0.34 : 0.26;
  const tintAlpha = darkPolarity ? 0.065 : 0.05;

  return {
    accentHex,
    accentHover,
    accentFg,
    accentText,
    accentSoft: `rgba(${r}, ${g}, ${b}, ${softAlpha})`,
    accentSoft30: `rgba(${r}, ${g}, ${b}, 0.28)`,
    accentRing: `rgba(${r}, ${g}, ${b}, ${ringAlpha})`,
    workspaceTint: `rgba(${r}, ${g}, ${b}, ${tintAlpha})`,
    ambient: `radial-gradient(ellipse 65% 42% at 50% -6%, rgba(${r}, ${g}, ${b}, 0.045), transparent 72%)`,
    wcagRatio: getContrastRatio(accentText, surfaceHex),
    wcagLevel,
    microGrain: Boolean(config.microGrain),
  };
}

const RTL_LANG_CODES = new Set(['ar', 'he', 'fa', 'iw']);

export function isRtlLanguage(locale?: string | null): boolean {
  if (!locale) return false;
  const primary = locale.trim().split(/[-_]/)[0]?.toLowerCase() ?? '';
  return RTL_LANG_CODES.has(primary);
}

export function applyLocaleDirectionToDocument(locale?: string | null): 'ltr' | 'rtl' {
  const dir: 'ltr' | 'rtl' = isRtlLanguage(locale) ? 'rtl' : 'ltr';
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.setAttribute('dir', dir);
  }
  return dir;
}

const appliedModTokenKeys = new Set<string>();

function sanitizeModCssValue(raw: string): string | null {
  const trimmed = raw.replace(/[\u0000-\u001f\u007f]/g, '').trim();
  if (!trimmed || trimmed.length > 160) return null;
  if (/[{};<>]|@import|\burl\s*\(|expression\s*\(|javascript:|vbscript:/i.test(trimmed)) {
    return null;
  }
  return trimmed;
}

/**
 * Applies declarative `--mod-*` CSS variable hooks from enabled `AetherModManifest`s,
 * automatically stripping them when `safeMode` is active.
 */
export function applyAetherModsToDocument(
  mods?: readonly AetherModManifest[] | null,
  safeMode = false
): void {
  if (typeof document === 'undefined' || !document.documentElement?.style) return;
  const style = document.documentElement.style;
  for (const prevKey of appliedModTokenKeys) {
    style.removeProperty?.(prevKey);
  }
  appliedModTokenKeys.clear();
  if (safeMode || !mods || mods.length === 0) {
    document.documentElement.removeAttribute('data-aether-mods');
    return;
  }
  let appliedCount = 0;
  for (const mod of mods) {
    if (!mod.enabled || mod.safeModeDisabled) continue;
    for (const [key, rawVal] of Object.entries(mod.tokens ?? {})) {
      if (!/^--mod-[a-z0-9-]+$/i.test(key)) continue;
      const safeVal = sanitizeModCssValue(rawVal);
      if (!safeVal) continue;
      style.setProperty(key, safeVal);
      appliedModTokenKeys.add(key);
      appliedCount += 1;
    }
  }
  if (appliedCount > 0) {
    document.documentElement.setAttribute('data-aether-mods', String(appliedCount));
  } else {
    document.documentElement.removeAttribute('data-aether-mods');
  }
}

export type ThemeScheduleSettings = Pick<BrowserSettings, 'theme'> &
  Partial<{
    themeScheduleEnabled: boolean;
    themeScheduleLightStart: string;
    themeScheduleDarkStart: string;
    themeScheduleLightTheme: ThemeMode;
    themeScheduleDarkTheme: ThemeMode;
  }>;

/**
 * Parse an "HH:MM" 24-hour time string into minutes since midnight (0..1439), or -1 if invalid.
 */
export function parseTimeMinutes(hhmm: string): number {
  if (typeof hhmm !== 'string') return -1;
  const match = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(hhmm);
  if (!match) return -1;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (!Number.isInteger(hours) || !Number.isInteger(minutes)) return -1;
  if (hours < 0 || hours > 23 || minutes < 0 || minutes > 59) return -1;
  return hours * 60 + minutes;
}

/**
 * Resolve the effective theme according to an automatic day/night schedule.
 * Supports both normal ranges (e.g. 07:00-20:00) and overnight wrap-around ranges.
 */
export function resolveScheduledTheme(
  settings: ThemeScheduleSettings,
  now: Date = new Date()
): ThemeMode {
  if (!settings.themeScheduleEnabled) {
    return settings.theme;
  }
  const parsedLight = parseTimeMinutes(settings.themeScheduleLightStart ?? '07:00');
  const parsedDark = parseTimeMinutes(settings.themeScheduleDarkStart ?? '20:00');
  const lightStart = parsedLight >= 0 ? parsedLight : 7 * 60;
  const darkStart = parsedDark >= 0 ? parsedDark : 20 * 60;

  const lightTheme: ThemeMode = settings.themeScheduleLightTheme ?? 'light';
  const darkTheme: ThemeMode = settings.themeScheduleDarkTheme ?? 'dark';

  if (lightStart === darkStart) {
    return lightTheme;
  }

  const currentMinutes = now.getHours() * 60 + now.getMinutes();
  const isDaytime =
    lightStart < darkStart
      ? currentMinutes >= lightStart && currentMinutes < darkStart
      : currentMinutes >= lightStart || currentMinutes < darkStart;

  return isDaytime ? lightTheme : darkTheme;
}

export function resolveThemePolarity(theme: ThemeMode): 'light' | 'dark' {
  if (theme === 'light' || theme === 'paper') return 'light';
  if (theme === 'system') {
    const prefersDark =
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function' &&
      window.matchMedia('(prefers-color-scheme: dark)').matches;
    return prefersDark ? 'dark' : 'light';
  }
  return 'dark';
}

export function isDarkTheme(theme: ThemeMode): boolean {
  return resolveThemePolarity(theme) === 'dark';
}

export function getSavedAccentId(): string {
  try {
    return localStorage.getItem(ACCENT_STORAGE_KEY) || 'cobalt';
  } catch {
    return 'cobalt';
  }
}

export function saveAccentId(id: string): void {
  try {
    localStorage.setItem(ACCENT_STORAGE_KEY, id);
  } catch {
    // ignore storage errors
  }
}

export function getSavedCustomAccentHex(): string {
  try {
    return normalizeHexColor(localStorage.getItem(CUSTOM_ACCENT_STORAGE_KEY)) ?? '';
  } catch {
    return '';
  }
}

export function saveCustomAccentHex(hex: string): void {
  try {
    const normalized = normalizeHexColor(hex);
    if (normalized) {
      localStorage.setItem(CUSTOM_ACCENT_STORAGE_KEY, normalized);
    } else {
      localStorage.removeItem(CUSTOM_ACCENT_STORAGE_KEY);
    }
  } catch {
    // ignore storage errors
  }
}

export function resolveActiveAccent(
  accentId: string,
  customAccentHex?: string,
  darkPolarity = true
): { id: string; hex: string; isCustom: boolean } {
  const custom = normalizeHexColor(customAccentHex);
  if ((accentId === 'custom' || Boolean(custom)) && custom && (accentId === 'custom' || !ACCENT_PRESETS.some((p) => p.id === accentId))) {
    return { id: 'custom', hex: custom, isCustom: true };
  }
  const preset = ACCENT_PRESETS.find((p) => p.id === accentId) ?? ACCENT_PRESETS[0]!;
  const hex = !darkPolarity && preset.lightHex ? preset.lightHex : preset.hex;
  return { id: preset.id, hex, isCustom: false };
}

export function getEffectiveSurfaceHex(theme: ThemeMode, highContrast = false): string {
  const polarity = resolveThemePolarity(theme);
  const effective: Exclude<ThemeMode, 'system'> = theme === 'system' ? polarity : theme;
  const darkPolarity = polarity === 'dark';
  if (highContrast) {
    return darkPolarity ? '#08080a' : '#ffffff';
  }
  return EFFECTIVE_SURFACE_HEX[effective] ?? (darkPolarity ? '#191c1f' : '#ffffff');
}

export function getEffectiveElevatedHex(theme: ThemeMode, highContrast = false): string {
  const polarity = resolveThemePolarity(theme);
  const effective: Exclude<ThemeMode, 'system'> = theme === 'system' ? polarity : theme;
  const darkPolarity = polarity === 'dark';
  if (highContrast) {
    return darkPolarity ? '#14161f' : '#f1f5f9';
  }
  return EFFECTIVE_ELEVATED_HEX[effective] ?? (darkPolarity ? '#272a2d' : '#edeef2');
}

let cachedMatchMediaRef: typeof window.matchMedia | null = null;
let cachedReducedMotionMql: MediaQueryList | null = null;
let cachedReducedMotionMatches = false;
let cachedReducedMotionCleanup: (() => void) | null = null;

function readCachedPrefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  if (window.matchMedia !== cachedMatchMediaRef || !cachedReducedMotionMql) {
    if (cachedReducedMotionCleanup) {
      cachedReducedMotionCleanup();
      cachedReducedMotionCleanup = null;
    }
    cachedMatchMediaRef = window.matchMedia;
    const mql = window.matchMedia('(prefers-reduced-motion: reduce)');
    cachedReducedMotionMql = mql;
    cachedReducedMotionMatches = Boolean(mql?.matches);
    if (mql) {
      const onChange = (ev: MediaQueryListEvent) => {
        cachedReducedMotionMatches = Boolean(ev.matches);
      };
      if (typeof mql.addEventListener === 'function') {
        mql.addEventListener('change', onChange);
        cachedReducedMotionCleanup = () => {
          mql.removeEventListener('change', onChange);
        };
      } else if (typeof mql.addListener === 'function') {
        mql.addListener(onChange);
        cachedReducedMotionCleanup = () => {
          mql.removeListener?.(onChange);
        };
      }
    }
  }
  return cachedReducedMotionMatches;
}

export function shouldReduceMotionForEco(
  ecoMode?: EcoMode | string | null,
  prefersReducedMotion?: boolean
): boolean {
  const systemReduced =
    prefersReducedMotion !== undefined
      ? prefersReducedMotion
      : readCachedPrefersReducedMotion();
  return ecoMode === 'ultra-eco' || systemReduced;
}

/**
 * Apply motion-killing classes (`eco-reduced-motion`, `aether-eco`) ONLY when
 * `ecoMode === 'ultra-eco'` or OS `prefers-reduced-motion: reduce` is active.
 * Standard `eco` mode keeps smooth 120Hz micro-transitions, `.animate-spin`,
 * `.aether-loading-bar`, and `.aether-streaming-cursor` active while retaining
 * zero-blur GPU hygiene.
 */
export function applyEcoVisualPolicy(
  ecoMode?: EcoMode | string | null,
  prefersReducedMotion?: boolean
): boolean {
  const reduceMotion = shouldReduceMotionForEco(ecoMode, prefersReducedMotion);
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.classList.toggle('eco-reduced-motion', reduceMotion);
    document.documentElement.classList.toggle('aether-eco', reduceMotion);
  }
  return reduceMotion;
}

export function applyMicaBackdrop(enabled: boolean): void {
  if (typeof document === 'undefined' || !document.documentElement) return;
  const root = document.documentElement;
  const active = Boolean(enabled);
  root.classList.toggle('aether-mica', active);
  if (active) {
    root.setAttribute('data-mica-backdrop', 'true');
  } else {
    root.removeAttribute('data-mica-backdrop');
  }
}

export function applyThemeToDocument(
  theme: ThemeMode,
  accentId: string,
  ecoReducedMotion: boolean,
  customAccentHex?: string,
  highContrast = false,
  workspaceTintHex?: string,
  isPrivateMode?: boolean,
  micaBackdrop?: boolean,
  studioPalette?: StudioPaletteConfig
): void {
  if (typeof document === 'undefined' || !document.documentElement) return;
  const root = document.documentElement;
  if (micaBackdrop !== undefined) {
    applyMicaBackdrop(micaBackdrop);
  }
  const effectivePrivate =
    isPrivateMode !== undefined
      ? isPrivateMode
      : root.classList.contains('aether-private-mode');
  if (isPrivateMode !== undefined) {
    root.classList.toggle('aether-private-mode', isPrivateMode);
    if (isPrivateMode) {
      root.setAttribute('data-private-mode', 'true');
    } else {
      root.removeAttribute('data-private-mode');
    }
  }
  const polarity = resolveThemePolarity(theme);
  const effective: Exclude<ThemeMode, 'system'> =
    theme === 'system' ? polarity : theme;
  const darkPolarity = effectivePrivate || polarity === 'dark';

  // Remove only theme palette classes so independent flags like `aether-private-mode` are preserved.
  root.classList.remove(...THEME_CLASS_LIST);
  if (darkPolarity) {
    root.classList.add('dark');
  }
  if (!effectivePrivate && effective !== 'dark' && effective !== 'light') {
    root.classList.add(`theme-${effective}`);
  }
  if (highContrast) {
    root.classList.add('high-contrast');
  } else {
    root.classList.remove('high-contrast');
  }

  const grainActive = Boolean(studioPalette?.microGrain && !highContrast && !ecoReducedMotion);
  root.classList.toggle('aether-grain-surface', grainActive);
  root.style.setProperty('--aether-grain-opacity', grainActive ? '0.035' : '0');

  const surfaceHex = effectivePrivate
    ? highContrast
      ? '#120e1f'
      : '#1b1823'
    : getEffectiveSurfaceHex(theme, highContrast);

  const useStudioOklch = Boolean(!effectivePrivate && studioPalette?.customOklch);
  const studioTokens = useStudioOklch
    ? computeStudioPaletteTokens(
        {
          ...studioPalette!,
          wcagLevel: highContrast ? 'AAA' : studioPalette!.wcagLevel,
        },
        darkPolarity,
        surfaceHex
      )
    : null;

  const effectiveCustomHex =
    customAccentHex !== undefined
      ? customAccentHex
      : accentId === 'custom'
        ? getSavedCustomAccentHex()
        : undefined;
  const activeAccent = effectivePrivate
    ? { id: 'private', hex: highContrast ? '#c4b5fd' : '#a78bfa', isCustom: false }
    : studioTokens
      ? { id: 'studio-oklch', hex: studioTokens.accentHex, isCustom: true }
      : resolveActiveAccent(accentId, effectiveCustomHex, darkPolarity);
  const elevatedHex = effectivePrivate
    ? highContrast
      ? '#1c1630'
      : '#282334'
    : getEffectiveElevatedHex(theme, highContrast);
  const minContrast = highContrast ? 7.0 : 4.5;
  const resolvedAccentHex = highContrast
    ? computeAccessibleAccentText(activeAccent.hex, darkPolarity, surfaceHex, 7.0, elevatedHex)
    : activeAccent.hex;
  const { r, g, b } = hexToRgb(resolvedAccentHex);
  const accentHover =
    !highContrast && studioTokens?.accentHover
      ? studioTokens.accentHover
      : computeAccentHover(resolvedAccentHex, darkPolarity);
  const accentFg = highContrast
    ? darkPolarity
      ? '#000000'
      : '#ffffff'
    : effectivePrivate
      ? '#0f0a1a'
      : studioTokens?.accentFg ?? getContrastTextColor(resolvedAccentHex);
  const accentText = effectivePrivate
    ? highContrast
      ? '#ede9fe'
      : '#ddd6fe'
    : (!highContrast && studioTokens?.accentText) ||
      computeAccessibleAccentText(
        resolvedAccentHex,
        darkPolarity,
        surfaceHex,
        minContrast,
        elevatedHex
      );

  // Dynamically derive the entire tonal accent family from the active accent
  // so ToggleSwitch, Checkbox, CTAs, and badges harmonize with every preset/custom accent
  // while guaranteeing WCAG AA (>= 4.5:1) or AAA (>= 7.0:1 in High-Contrast) across both
  // base and elevated surfaces.
  const tonalPrimary = computeAccessibleAccentText(
    resolvedAccentHex,
    darkPolarity,
    surfaceHex,
    minContrast,
    elevatedHex
  );
  const tonalPrimaryHover = computeAccentHover(tonalPrimary, darkPolarity);
  const tonalPrimaryFg = highContrast
    ? darkPolarity
      ? '#000000'
      : '#ffffff'
    : getContrastTextColor(tonalPrimary);
  // Keep semantic `--aether-tonal-teal` cool teal/slate-teal across light/paper/dark
  // (avoid shifting warm accents -24° into rust-brown); preserve private-mode plum.
  let semanticTealSeed = highContrast ? '#00574e' : '#0f766e';
  if (effectivePrivate) semanticTealSeed = highContrast ? '#a5b4fc' : '#c4b5fd';
  else if (effective === 'rose-pine') semanticTealSeed = '#9ccfd8';
  else if (effective === 'forest') semanticTealSeed = '#5eead4';
  else if (darkPolarity) semanticTealSeed = highContrast ? '#5eead4' : '#4fd1c5';
  else if (effective === 'paper') semanticTealSeed = highContrast ? '#00574e' : '#0b655e';
  const tonalSecondary = computeAccessibleAccentText(semanticTealSeed, darkPolarity, surfaceHex, minContrast, elevatedHex);
  const softMix = darkPolarity ? (highContrast ? 0.78 : 0.80) : highContrast ? 0.88 : 0.86;
  const tonalSecondarySoft = effectivePrivate ? (highContrast ? '#241b45' : '#312548') : mixHex(tonalSecondary, surfaceHex, softMix);
  const tonalOnSecondarySoft = effectivePrivate ? '#ede9fe' : computeAccessibleAccentText(tonalSecondary, darkPolarity, tonalSecondarySoft, minContrast);

  const softAlpha = darkPolarity ? (effective === 'midnight' ? 0.2 : 0.15) : 0.1;
  const ringAlpha = darkPolarity ? 0.34 : 0.26;
  const tintColor = normalizeHexColor(workspaceTintHex) ?? resolvedAccentHex;
  const tintRgb = hexToRgb(tintColor);
  const tintAlpha = workspaceTintHex ? (darkPolarity ? 0.08 : 0.05) : darkPolarity ? 0.065 : 0.05;

  root.style.setProperty('--aether-accent', resolvedAccentHex);
  root.style.setProperty('--aether-accent-rgb', `${r} ${g} ${b}`);
  root.style.setProperty('--aether-accent-hover', accentHover);
  root.style.setProperty(
    '--aether-accent-soft',
    studioTokens?.accentSoft ?? `rgba(${r}, ${g}, ${b}, ${softAlpha})`
  );
  root.style.setProperty(
    '--aether-accent-soft-30',
    studioTokens?.accentSoft30 ?? `rgba(${r}, ${g}, ${b}, 0.28)`
  );
  root.style.setProperty(
    '--aether-accent-ring',
    studioTokens?.accentRing ?? `rgba(${r}, ${g}, ${b}, ${ringAlpha})`
  );
  root.style.setProperty('--aether-accent-fg', accentFg);
  root.style.setProperty('--aether-accent-text', accentText);
  root.style.setProperty('--aether-tonal-indigo', tonalPrimary);
  root.style.setProperty('--aether-tonal-indigo-hover', tonalPrimaryHover);
  root.style.setProperty('--aether-tonal-indigo-fg', tonalPrimaryFg);
  root.style.setProperty('--aether-tonal-on-indigo', tonalPrimaryFg);
  root.style.setProperty('--aether-tonal-teal', tonalSecondary);
  root.style.setProperty('--aether-tonal-teal-soft', tonalSecondarySoft);
  root.style.setProperty('--aether-tonal-on-teal-soft', tonalOnSecondarySoft);
  root.style.setProperty(
    '--aether-ambient',
    studioTokens?.ambient ??
      `radial-gradient(ellipse 65% 42% at 50% -6%, rgba(${r}, ${g}, ${b}, 0.04), transparent 72%)`
  );
  root.style.setProperty(
    '--aether-workspace-tint',
    `rgba(${tintRgb.r}, ${tintRgb.g}, ${tintRgb.b}, ${tintAlpha})`
  );

  root.classList.toggle('eco-reduced-motion', ecoReducedMotion);
  root.classList.toggle('aether-eco', ecoReducedMotion);
}
