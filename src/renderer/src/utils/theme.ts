import type {
  AetherModManifest,
  BrowserSettings,
  EcoMode,
  StudioPaletteConfig,
  TabGroupColor,
  ThemeMode,
} from '@shared/types';
import { TAB_GROUP_COLORS } from '@shared/constants';
import {
  ACCENT_PRESET_TOKENS,
  DESIGN_TOKENS,
  THEME_ELEVATED_HEX,
  THEME_SURFACE_HEX,
} from '@shared/generatedTokens';
import {
  computeAccentHover,
  computeAccessibleAccentText,
  computeStudioPaletteTokens,
  getContrastRatio,
  getContrastTextColor,
  hexToRgb,
  mixHex,
  normalizeHexColor,
  relativeLuminance,
  type StudioPaletteTokens,
} from './colorMath';

export {
  computeAccentHover,
  computeAccessibleAccentText,
  computeStudioPaletteTokens,
  getContrastRatio,
  getContrastTextColor,
  normalizeHexColor,
  relativeLuminance,
  type StudioPaletteTokens,
};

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

interface AccentPreset {
  id: string;
  label: string;
  hex: string;
  lightHex?: string;
  hover: string;
  soft: string;
}

interface ThemePalettePreview {
  bg: string;
  surface: string;
  elevated: string;
  border: string;
  text: string;
}

interface ThemeDefinition {
  id: ThemeMode;
  polarity: 'light' | 'dark' | 'system';
  labelKey: string;
  swatches: ThemePalettePreview;
}

function toThemeSwatches(themeKey: keyof typeof DESIGN_TOKENS.themes): ThemePalettePreview {
  const tokens = DESIGN_TOKENS.themes[themeKey];
  return {
    bg: tokens.bg,
    surface: tokens.surface,
    elevated: tokens.elevated,
    border: tokens.border,
    text: tokens.text,
  };
}

export const THEME_DEFINITIONS: ThemeDefinition[] = [
  {
    id: 'dark',
    polarity: 'dark',
    labelKey: 'settings.themeDark',
    swatches: toThemeSwatches('dark'),
  },
  {
    id: 'light',
    polarity: 'light',
    labelKey: 'settings.themeLight',
    swatches: toThemeSwatches('light'),
  },
  {
    id: 'midnight',
    polarity: 'dark',
    labelKey: 'settings.themeMidnight',
    swatches: toThemeSwatches('midnight'),
  },
  {
    id: 'nord',
    polarity: 'dark',
    labelKey: 'settings.themeNord',
    swatches: toThemeSwatches('nord'),
  },
  {
    id: 'rose-pine',
    polarity: 'dark',
    labelKey: 'settings.themeRosePine',
    swatches: toThemeSwatches('rose-pine'),
  },
  {
    id: 'forest',
    polarity: 'dark',
    labelKey: 'settings.themeForest',
    swatches: toThemeSwatches('forest'),
  },
  {
    id: 'paper',
    polarity: 'light',
    labelKey: 'settings.themePaper',
    swatches: toThemeSwatches('paper'),
  },
  {
    id: 'system',
    polarity: 'system',
    labelKey: 'settings.themeSystem',
    swatches: {
      bg: DESIGN_TOKENS.themes.dark.bg,
      surface: DESIGN_TOKENS.themes.light.bg,
      elevated: DESIGN_TOKENS.themes.dark.elevated,
      border: 'rgba(148,163,184,0.3)',
      text: DESIGN_TOKENS.themes.dark.text,
    },
  },
];

export const ACCENT_PRESETS: AccentPreset[] = ACCENT_PRESET_TOKENS.map((preset) => ({
  ...preset,
}));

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

const EFFECTIVE_SURFACE_HEX: Record<Exclude<ThemeMode, 'system'>, string> = THEME_SURFACE_HEX;

const EFFECTIVE_ELEVATED_HEX: Record<Exclude<ThemeMode, 'system'>, string> = THEME_ELEVATED_HEX;

export const DEFAULT_FALLBACK_COLOR = '#6366f1';
export const DEFAULT_DIAL_FALLBACK_COLOR = '#4f46e5';

export const SHARED_DIAL_COLORS = [
  '#2563EB',
  '#27272a',
  '#dc2626',
  '#059669',
  '#ea580c',
  '#0d9488',
  '#4f46e5',
  '#475569',
] as const;

export function getGroupColorHex(
  color?: TabGroupColor | string | null,
  darkPolarity?: boolean
): string {
  if (!color) return DEFAULT_FALLBACK_COLOR;
  const entry = (TAB_GROUP_COLORS as Record<
    string,
    { hex: string; lightHex?: string; darkHex?: string }
  >)[color];
  if (!entry) return DEFAULT_FALLBACK_COLOR;
  if (darkPolarity === false && entry.lightHex) return entry.lightHex;
  if (darkPolarity === true && entry.darkHex) return entry.darkHex;
  return entry.hex;
}

export function getGroupColorVar(color?: TabGroupColor | string | null): string {
  if (!color) return 'var(--aether-group-blue, #6366f1)';
  const entry = (TAB_GROUP_COLORS as Record<string, { cssVar?: string }>)[color];
  return entry?.cssVar ?? 'var(--aether-group-blue, #6366f1)';
}

const RTL_LANG_CODES = new Set(['ar', 'he', 'fa', 'iw']);

function isRtlLanguage(locale?: string | null): boolean {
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

type ThemeScheduleSettings = Pick<BrowserSettings, 'theme'> &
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
  return EFFECTIVE_ELEVATED_HEX[effective] ?? (darkPolarity ? '#272a2d' : '#ffffff');
}

export function getEffectiveTonalSurfaceHighestHex(theme: ThemeMode, highContrast = false): string {
  const polarity = resolveThemePolarity(theme);
  const effective: Exclude<ThemeMode, 'system'> = theme === 'system' ? polarity : theme;
  const darkPolarity = polarity === 'dark';
  if (highContrast) {
    return DESIGN_TOKENS.themes[darkPolarity ? 'high-contrast-dark' : 'high-contrast-light'].tonalSurfaceHighest;
  }
  return DESIGN_TOKENS.themes[effective]?.tonalSurfaceHighest ?? (darkPolarity ? '#32363c' : '#d6dae4');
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
  prefersReducedMotion?: boolean,
  ecoReduceMotion = false
): boolean {
  const systemReduced =
    prefersReducedMotion !== undefined
      ? prefersReducedMotion
      : readCachedPrefersReducedMotion();
  return ecoMode === 'ultra-eco' || Boolean(ecoReduceMotion) || systemReduced;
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

interface ApplySettingsThemeOverrides {
  theme?: ThemeMode;
  accentId?: string;
  customAccentHex?: string;
  ecoReducedMotion?: boolean;
  highContrast?: boolean;
  workspaceTintHex?: string;
  isPrivateMode?: boolean;
  micaBackdrop?: boolean;
  studioPalette?: StudioPaletteConfig;
}

type SettingsThemeInput = Pick<
  BrowserSettings,
  'theme' | 'accentId' | 'customAccentHex' | 'highContrast' | 'micaBackdrop' | 'studioPalette'
> & {
  eco?: Pick<BrowserSettings['eco'], 'mode' | 'reduceMotion'>;
};

/**
 * Convenience wrapper around `applyThemeToDocument` that reads defaults directly
 * from `BrowserSettings` while letting callers override individual preview fields.
 */
export function applySettingsTheme(
  settings: SettingsThemeInput,
  overrides: ApplySettingsThemeOverrides = {}
): void {
  applyThemeToDocument({
    theme: overrides.theme ?? settings.theme,
    accentId: overrides.accentId ?? settings.accentId ?? getSavedAccentId(),
    ecoReducedMotion:
      overrides.ecoReducedMotion ??
      shouldReduceMotionForEco(
        settings.eco?.mode,
        undefined,
        Boolean(settings.eco?.reduceMotion)
      ),
    customAccentHex: overrides.customAccentHex ?? settings.customAccentHex,
    highContrast: overrides.highContrast ?? Boolean(settings.highContrast),
    workspaceTintHex: overrides.workspaceTintHex,
    isPrivateMode: overrides.isPrivateMode,
    micaBackdrop: overrides.micaBackdrop ?? settings.micaBackdrop,
    studioPalette: overrides.studioPalette ?? settings.studioPalette,
  });
}

interface ApplyThemeOptions {
  theme: ThemeMode;
  accentId: string;
  ecoReducedMotion: boolean;
  customAccentHex?: string;
  highContrast?: boolean;
  workspaceTintHex?: string;
  isPrivateMode?: boolean;
  micaBackdrop?: boolean;
  studioPalette?: StudioPaletteConfig;
}

export function applyThemeToDocument(options: ApplyThemeOptions): void;
export function applyThemeToDocument(
  theme: ThemeMode,
  accentId: string,
  ecoReducedMotion: boolean,
  customAccentHex?: string,
  highContrast?: boolean,
  workspaceTintHex?: string,
  isPrivateMode?: boolean,
  micaBackdrop?: boolean,
  studioPalette?: StudioPaletteConfig
): void;
export function applyThemeToDocument(
  themeOrOptions: ThemeMode | ApplyThemeOptions,
  accentId?: string,
  ecoReducedMotion?: boolean,
  customAccentHex?: string,
  highContrast = false,
  workspaceTintHex?: string,
  isPrivateMode?: boolean,
  micaBackdrop?: boolean,
  studioPalette?: StudioPaletteConfig
): void {
  if (typeof document === 'undefined' || !document.documentElement) return;
  const resolved: ApplyThemeOptions =
    typeof themeOrOptions === 'object' && themeOrOptions !== null
      ? themeOrOptions
      : {
          theme: themeOrOptions,
          accentId: accentId ?? 'cobalt',
          ecoReducedMotion: Boolean(ecoReducedMotion),
          customAccentHex,
          highContrast,
          workspaceTintHex,
          isPrivateMode,
          micaBackdrop,
          studioPalette,
        };
  const {
    theme,
    accentId: resolvedAccentId,
    ecoReducedMotion: resolvedEcoReducedMotion,
    customAccentHex: resolvedCustomAccentHex,
    highContrast: resolvedHighContrast = false,
    workspaceTintHex: resolvedWorkspaceTintHex,
    isPrivateMode: resolvedIsPrivateMode,
    micaBackdrop: resolvedMicaBackdrop,
    studioPalette: resolvedStudioPalette,
  } = resolved;
  const root = document.documentElement;
  if (resolvedMicaBackdrop !== undefined) {
    applyMicaBackdrop(resolvedMicaBackdrop);
  }
  const effectivePrivate =
    resolvedIsPrivateMode !== undefined
      ? resolvedIsPrivateMode
      : root.classList.contains('aether-private-mode');
  if (resolvedIsPrivateMode !== undefined) {
    root.classList.toggle('aether-private-mode', resolvedIsPrivateMode);
    if (resolvedIsPrivateMode) {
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
  if (resolvedHighContrast) {
    root.classList.add('high-contrast');
  } else {
    root.classList.remove('high-contrast');
  }

  const rawGrainIntensity = resolvedStudioPalette?.grainIntensity;
  const grainOpacity =
    typeof rawGrainIntensity === 'number' && Number.isFinite(rawGrainIntensity)
      ? Math.max(0, Math.min(100, rawGrainIntensity)) / 1000
      : 0.035;
  const grainActive = Boolean(
    resolvedStudioPalette?.microGrain &&
      grainOpacity > 0 &&
      !resolvedHighContrast &&
      !resolvedEcoReducedMotion
  );
  root.classList.toggle('aether-grain-surface', grainActive);
  root.style.setProperty('--aether-grain-opacity', grainActive ? grainOpacity.toFixed(3) : '0');

  const surfaceHex = effectivePrivate
    ? resolvedHighContrast
      ? '#120e1f'
      : '#1b1823'
    : getEffectiveSurfaceHex(theme, resolvedHighContrast);
  const elevatedHex = effectivePrivate
    ? resolvedHighContrast
      ? '#1c1630'
      : '#282334'
    : getEffectiveElevatedHex(theme, resolvedHighContrast);
  const tonalSurfaceHighestHex = effectivePrivate
    ? DESIGN_TOKENS.themes[resolvedHighContrast ? 'private-high-contrast' : 'private'].tonalSurfaceHighest
    : getEffectiveTonalSurfaceHighestHex(theme, resolvedHighContrast);

  const useStudioOklch = Boolean(!effectivePrivate && resolvedStudioPalette?.customOklch);
  const studioTokens = useStudioOklch
    ? computeStudioPaletteTokens(
        {
          ...resolvedStudioPalette!,
          wcagLevel: resolvedHighContrast ? 'AAA' : resolvedStudioPalette!.wcagLevel,
        },
        darkPolarity,
        surfaceHex,
        elevatedHex,
        tonalSurfaceHighestHex
      )
    : null;

  const effectiveCustomHex =
    resolvedCustomAccentHex !== undefined
      ? resolvedCustomAccentHex
      : resolvedAccentId === 'custom'
        ? getSavedCustomAccentHex()
        : undefined;
  const resolvedPresetAccent = resolveActiveAccent(resolvedAccentId, effectiveCustomHex, darkPolarity);
  // Preserve signature authored accent (iris on rose-pine, mint on forest) when the default
  // cobalt accent is active and no Private / High-Contrast / Studio / custom override applies.
  const preserveThemeSignatureAccent =
    !effectivePrivate &&
    !resolvedHighContrast &&
    !studioTokens &&
    !resolvedPresetAccent.isCustom &&
    resolvedPresetAccent.id === 'cobalt' &&
    (effective === 'rose-pine' || effective === 'forest');
  const authoredThemeTokens = preserveThemeSignatureAccent ? DESIGN_TOKENS.themes[effective] : null;
  const activeAccent = effectivePrivate
    ? { id: 'private', hex: resolvedHighContrast ? '#c4b5fd' : '#a78bfa', isCustom: false }
    : studioTokens
      ? { id: 'studio-oklch', hex: studioTokens.accentHex, isCustom: true }
      : authoredThemeTokens
        ? { id: effective, hex: authoredThemeTokens.accent, isCustom: false }
        : resolvedPresetAccent;
  const minContrast = resolvedHighContrast ? 7.0 : 4.5;
  const uiMinContrast = resolvedHighContrast ? 7.0 : 3.0;
  const resolvedAccentHex = authoredThemeTokens
    ? authoredThemeTokens.accent
    : computeAccessibleAccentText(
        activeAccent.hex,
        darkPolarity,
        surfaceHex,
        uiMinContrast,
        elevatedHex,
        tonalSurfaceHighestHex
      );
  const { r, g, b } = hexToRgb(resolvedAccentHex);
  const accentHover = authoredThemeTokens
    ? authoredThemeTokens.accentHover
    : !resolvedHighContrast && studioTokens?.accentHover
      ? studioTokens.accentHover
      : computeAccentHover(resolvedAccentHex, darkPolarity);
  const accentFg = resolvedHighContrast
    ? darkPolarity
      ? '#000000'
      : '#ffffff'
    : effectivePrivate
      ? '#0f0a1a'
      : authoredThemeTokens
        ? authoredThemeTokens.accentFg
        : studioTokens?.accentFg ?? getContrastTextColor(resolvedAccentHex);
  const accentText = effectivePrivate
    ? resolvedHighContrast
      ? '#ede9fe'
      : '#ddd6fe'
    : authoredThemeTokens
      ? authoredThemeTokens.accentText
      : computeAccessibleAccentText(
          (!resolvedHighContrast && studioTokens?.accentText) || resolvedAccentHex,
          darkPolarity,
          surfaceHex,
          minContrast,
          elevatedHex,
          tonalSurfaceHighestHex
        );
  const accentTextRgb = hexToRgb(accentText);

  // Dynamically derive the entire tonal accent family from the active accent
  // so ToggleSwitch, Checkbox, CTAs, and badges harmonize with every preset/custom accent
  // while guaranteeing WCAG AA (>= 4.5:1) or AAA (>= 7.0:1 in High-Contrast) across both
  // base and elevated surfaces.
  const tonalPrimary = authoredThemeTokens
    ? authoredThemeTokens.tonalIndigo
    : computeAccessibleAccentText(
        resolvedAccentHex,
        darkPolarity,
        surfaceHex,
        minContrast,
        elevatedHex,
        tonalSurfaceHighestHex
      );
  const tonalPrimaryHover = authoredThemeTokens
    ? authoredThemeTokens.tonalIndigoHover
    : computeAccentHover(tonalPrimary, darkPolarity);
  const tonalPrimaryFg = authoredThemeTokens
    ? authoredThemeTokens.tonalOnIndigo
    : resolvedHighContrast
      ? darkPolarity
        ? '#000000'
        : '#ffffff'
      : getContrastTextColor(tonalPrimary);
  // Keep semantic `--aether-tonal-teal` cool teal/slate-teal across light/paper/dark
  // (avoid shifting warm accents -24° into rust-brown); preserve private-mode plum.
  let semanticTealSeed = resolvedHighContrast ? '#00574e' : '#0f766e';
  if (effectivePrivate) semanticTealSeed = resolvedHighContrast ? '#a5b4fc' : '#c4b5fd';
  else if (effective === 'rose-pine') semanticTealSeed = '#9ccfd8';
  else if (effective === 'forest') semanticTealSeed = '#5eead4';
  else if (darkPolarity) semanticTealSeed = resolvedHighContrast ? '#5eead4' : '#4fd1c5';
  else if (effective === 'paper') semanticTealSeed = resolvedHighContrast ? '#00574e' : '#0b655e';
  const tonalSecondary = computeAccessibleAccentText(semanticTealSeed, darkPolarity, surfaceHex, minContrast, elevatedHex);
  const tonalOnSecondary = resolvedHighContrast
    ? darkPolarity
      ? '#000000'
      : '#ffffff'
    : getContrastTextColor(tonalSecondary);
  const softMix = darkPolarity ? (resolvedHighContrast ? 0.78 : 0.80) : resolvedHighContrast ? 0.88 : 0.86;
  const tonalSecondarySoft = effectivePrivate ? (resolvedHighContrast ? '#241b45' : '#312548') : mixHex(tonalSecondary, surfaceHex, softMix);
  const tonalOnSecondarySoft = effectivePrivate ? '#ede9fe' : computeAccessibleAccentText(tonalSecondary, darkPolarity, tonalSecondarySoft, minContrast);

  const softAlpha = darkPolarity ? (effective === 'midnight' ? 0.2 : 0.15) : 0.1;
  const ringAlpha = darkPolarity ? 0.34 : 0.26;
  const tintColor = normalizeHexColor(resolvedWorkspaceTintHex) ?? resolvedAccentHex;
  const tintRgb = hexToRgb(tintColor);
  const tintAlpha = resolvedWorkspaceTintHex
    ? darkPolarity
      ? 0.08
      : 0.05
    : darkPolarity
      ? 0.065
      : 0.05;

  root.style.setProperty('--aether-accent', resolvedAccentHex);
  root.style.setProperty('--aether-accent-rgb', `${r} ${g} ${b}`);
  root.style.setProperty('--aether-accent-hover', accentHover);
  root.style.setProperty(
    '--aether-accent-soft',
    studioTokens?.accentSoft ?? `rgba(${r}, ${g}, ${b}, ${softAlpha})`
  );
  root.style.setProperty(
    '--aether-accent-ring',
    studioTokens?.accentRing ?? `rgba(${r}, ${g}, ${b}, ${ringAlpha})`
  );
  root.style.setProperty('--aether-accent-fg', accentFg);
  root.style.setProperty('--aether-accent-text', accentText);
  root.style.setProperty(
    '--aether-accent-text-rgb',
    `${accentTextRgb.r} ${accentTextRgb.g} ${accentTextRgb.b}`
  );
  root.style.setProperty('--aether-tonal-indigo', tonalPrimary);
  root.style.setProperty('--aether-tonal-indigo-hover', tonalPrimaryHover);
  root.style.setProperty('--aether-tonal-on-indigo', tonalPrimaryFg);
  root.style.setProperty('--aether-tonal-teal', tonalSecondary);
  root.style.setProperty('--aether-tonal-on-teal', tonalOnSecondary);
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

  root.classList.toggle('eco-reduced-motion', resolvedEcoReducedMotion);
  root.classList.toggle('aether-eco', resolvedEcoReducedMotion);
}
