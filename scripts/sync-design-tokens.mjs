import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..');

const TOKENS_PATH = path.join(REPO_ROOT, 'src/shared/design-tokens.json');
const INDEX_CSS_PATH = path.join(REPO_ROOT, 'src/renderer/src/index.css');
const GENERATED_TS_PATH = path.join(REPO_ROOT, 'src/shared/generatedTokens.ts');
const SHELL_LAYOUT_RS_PATH = path.join(REPO_ROOT, 'crates/aether-shell-native/src/layout/mod.rs');
const SHELL_THEME_TOKENS_RS_PATH = path.join(REPO_ROOT, 'crates/aether-shell-native/src/theme/tokens.rs');

const START_MARKER = '/* @aether-tokens:start */';
const END_MARKER = '/* @aether-tokens:end */';

const THEME_SPECS = [
  { key: 'light', selector: ':root', comment: 'Crisp Light Theme (Default Light Polarity — Porcelain / Alabaster Surface Hierarchy)' },
  { key: 'paper', selector: '.theme-paper', comment: 'Warm Paper Theme (Light Polarity)' },
  { key: 'dark', selector: '.dark', comment: 'Deep Layered Obsidian-Slate Dark Theme (Quiet Native Craft)' },
  { key: 'midnight', selector: '.theme-midnight', comment: 'Pure Midnight OLED Theme' },
  { key: 'nord', selector: '.theme-nord', comment: 'Nord Arctic Theme (Dark Polarity)' },
  { key: 'rose-pine', selector: '.theme-rose-pine', comment: 'Rosé Pine Theme (Dark Polarity)' },
  { key: 'forest', selector: '.theme-forest', comment: 'Deep Forest Theme (Dark Polarity)' },
  { key: 'private', selector: 'html.aether-private-mode', comment: 'Incognito Graphite-Plum Private Mode Theme (zero !important; coordinated with applyThemeToDocument)' },
  { key: 'high-contrast-light', selector: '.high-contrast:not(.dark)', comment: 'High-Contrast AAA Mode (Light Polarity: >=7:1 text/muted contrast, crisp borders)' },
  { key: 'high-contrast-dark', selector: '.dark.high-contrast', comment: 'High-Contrast AAA Mode (Dark Polarity: >=7:1 text/muted contrast, crisp borders)' },
  { key: 'private-high-contrast', selector: 'html.aether-private-mode.high-contrast', comment: 'Preserve High-Contrast AAA crisp borders and flat surfaces while staying Graphite-Plum in Private Mode' },
];

function hexToRgbTriplet(hex) {
  const cleaned = String(hex).trim().replace(/^#/, '');
  if (!/^[0-9a-f]{6}$/i.test(cleaned)) {
    throw new Error(`Expected 6-digit hex color, got: ${hex}`);
  }
  const intVal = parseInt(cleaned, 16);
  const r = (intVal >> 16) & 255;
  const g = (intVal >> 8) & 255;
  const b = intVal & 255;
  return `${r} ${g} ${b}`;
}

function renderThemeBlock(spec, theme, tokens) {
  const lines = [];
  lines.push(`/* ${spec.comment} */`);
  lines.push(`${spec.selector} {`);
  lines.push(`  color-scheme: ${theme.isDark ? 'dark' : 'light'};`);
  lines.push(`  --aether-bg: ${theme.bg};`);
  lines.push(`  --aether-bg-rgb: ${hexToRgbTriplet(theme.bg)};`);
  lines.push(`  --aether-surface: ${theme.surface};`);
  lines.push(`  --aether-surface-rgb: ${hexToRgbTriplet(theme.surface)};`);
  lines.push(`  --aether-input: ${theme.input};`);
  lines.push(`  --aether-input-rgb: ${hexToRgbTriplet(theme.input)};`);
  lines.push(`  --aether-elevated: ${theme.elevated};`);
  lines.push(`  --aether-elevated-rgb: ${hexToRgbTriplet(theme.elevated)};`);
  lines.push(`  --aether-hover: ${theme.hover};`);
  lines.push(`  --aether-hover-rgb: ${hexToRgbTriplet(theme.hover)};`);
  lines.push(`  --aether-tonal-surface-low: ${theme.tonalSurfaceLow};`);
  lines.push(`  --aether-tonal-surface: ${theme.tonalSurface};`);
  lines.push(`  --aether-tonal-surface-high: ${theme.tonalSurfaceHigh};`);
  lines.push(`  --aether-tonal-surface-highest: ${theme.tonalSurfaceHighest};`);
  lines.push(`  --aether-tonal-surface-lowest: ${theme.tonalSurfaceLowest};`);
  lines.push(`  --aether-tonal-tile: ${theme.tonalTile};`);
  lines.push(`  --aether-tonal-indigo: ${theme.tonalIndigo};`);
  lines.push(`  --aether-tonal-indigo-hover: ${theme.tonalIndigoHover};`);
  lines.push(`  --aether-tonal-on-indigo: ${theme.tonalOnIndigo};`);
  lines.push(`  --aether-tonal-teal: ${theme.tonalTeal};`);
  lines.push(`  --aether-tonal-on-teal: ${theme.tonalOnTeal};`);
  lines.push(`  --aether-tonal-teal-soft: ${theme.tonalTealSoft};`);
  lines.push(`  --aether-tonal-on-teal-soft: ${theme.tonalOnTealSoft};`);
  lines.push(`  --aether-favicon-bg: ${theme.faviconBg};`);
  lines.push(`  --aether-favicon-border: ${theme.faviconBorder};`);
  lines.push(`  --aether-sidebar-bg: ${theme.sidebarBg};`);
  lines.push(`  --aether-border: ${theme.border};`);
  lines.push(`  --aether-border-strong: ${theme.borderStrong};`);
  lines.push(`  --aether-stage-ring: ${theme.stageRing};`);
  lines.push(`  --aether-specular: ${theme.specular};`);
  lines.push(`  --aether-glass-bg: ${theme.glassBg};`);
  lines.push(`  --aether-glass-elevated: ${theme.glassElevated};`);
  lines.push(`  --aether-glass-popover: ${theme.glassPopover};`);
  lines.push(`  --aether-glass-specular: ${theme.glassSpecular};`);
  lines.push(`  --aether-mica-top-bg: ${theme.micaTopBg};`);
  lines.push(`  --aether-mica-top-highlight: ${theme.micaTopHighlight};`);
  lines.push(`  --aether-shadow-rest: ${theme.shadowRest};`);
  lines.push(`  --aether-shadow-raised: ${theme.shadowRaised};`);
  lines.push(`  --aether-shadow-flyout: ${theme.shadowFlyout};`);
  lines.push(`  --aether-shadow-modal: ${theme.shadowModal};`);
  lines.push(`  --aether-shadow-bento: ${theme.shadowBento};`);
  lines.push(`  --aether-shadow-focus: ${theme.shadowFocus};`);
  lines.push(`  --aether-shadow-card: var(--aether-shadow-raised);`);
  lines.push(`  --aether-shadow-popover: var(--aether-shadow-flyout);`);
  lines.push(`  --aether-text: ${theme.text};`);
  lines.push(`  --aether-text-rgb: ${hexToRgbTriplet(theme.text)};`);
  lines.push(`  --aether-text-secondary: ${theme.textSecondary};`);
  lines.push(`  --aether-text-secondary-rgb: ${hexToRgbTriplet(theme.textSecondary)};`);
  lines.push(`  --aether-text-muted: ${theme.textMuted};`);
  lines.push(`  --aether-text-muted-rgb: ${hexToRgbTriplet(theme.textMuted)};`);
  lines.push(`  --aether-text-hibernated: ${theme.textHibernated};`);
  lines.push(`  --aether-text-hibernated-rgb: ${hexToRgbTriplet(theme.textHibernated)};`);
  lines.push(`  --aether-text-protocol: ${theme.textProtocol};`);
  lines.push(`  --aether-text-protocol-rgb: ${hexToRgbTriplet(theme.textProtocol)};`);
  lines.push(`  --aether-accent: ${theme.accent};`);
  lines.push(`  --aether-accent-rgb: ${hexToRgbTriplet(theme.accent)};`);
  lines.push(`  --aether-accent-hover: ${theme.accentHover};`);
  lines.push(`  --aether-accent-soft: ${theme.accentSoft};`);
  lines.push(`  --aether-accent-ring: ${theme.accentRing};`);
  lines.push(`  --aether-accent-fg: ${theme.accentFg};`);
  lines.push(`  --aether-accent-text: ${theme.accentText};`);
  lines.push(`  --aether-accent-text-rgb: ${hexToRgbTriplet(theme.accentText)};`);
  lines.push(`  --aether-workspace-tint: ${theme.workspaceTint};`);
  lines.push(`  --aether-ambient: ${theme.ambient};`);
  lines.push(`  --aether-danger-fg: ${theme.dangerFg};`);
  lines.push(`  --aether-status-danger-fg-rgb: ${hexToRgbTriplet(theme.dangerFg)};`);
  lines.push(`  --aether-danger-bg: ${theme.dangerBg};`);
  lines.push(`  --aether-danger-border: ${theme.dangerBorder};`);
  lines.push(`  --aether-warning-fg: ${theme.warningFg};`);
  lines.push(`  --aether-status-warning-fg-rgb: ${hexToRgbTriplet(theme.warningFg)};`);
  lines.push(`  --aether-warning-bg: ${theme.warningBg};`);
  lines.push(`  --aether-warning-border: ${theme.warningBorder};`);
  lines.push(`  --aether-warning-dot: ${theme.warningDot};`);
  lines.push(`  --aether-warning-dot-rgb: ${hexToRgbTriplet(theme.warningDot)};`);
  lines.push(`  --aether-success-fg: ${theme.successFg};`);
  lines.push(`  --aether-status-success-fg-rgb: ${hexToRgbTriplet(theme.successFg)};`);
  lines.push(`  --aether-success-bg: ${theme.successBg};`);
  lines.push(`  --aether-success-border: ${theme.successBorder};`);
  lines.push(`  --aether-info-fg: ${theme.infoFg};`);
  lines.push(`  --aether-status-info-fg-rgb: ${hexToRgbTriplet(theme.infoFg)};`);
  lines.push(`  --aether-info-bg: ${theme.infoBg};`);
  lines.push(`  --aether-info-border: ${theme.infoBorder};`);
  lines.push(`  --aether-private-fg: ${theme.privateFg};`);
  lines.push(`  --aether-status-private-fg-rgb: ${hexToRgbTriplet(theme.privateFg)};`);
  lines.push(`  --aether-private-bg: ${theme.privateBg};`);
  lines.push(`  --aether-private-bg-hover: ${theme.privateBgHover};`);
  lines.push(`  --aether-private-bg-active: ${theme.privateBgActive};`);
  lines.push(`  --aether-private-border: ${theme.privateBorder};`);
  lines.push(`  --aether-private-badge-bg: ${theme.privateBadgeBg};`);
  lines.push(`  --aether-private-accent: ${theme.privateAccent};`);
  lines.push(`  --aether-switch-track-off: ${theme.switchTrackOff};`);
  lines.push(`  --aether-switch-thumb-off: ${theme.switchThumbOff};`);
  lines.push(`  --reader-bg: ${theme.readerBg};`);
  lines.push(`  --reader-fg: ${theme.readerFg};`);
  lines.push(`  --reader-border: ${theme.readerBorder};`);
  lines.push(`  --reader-hover: ${theme.readerHover};`);
  lines.push(`  --reader-pill: ${theme.readerPill};`);
  lines.push(`  --aether-group-blue: ${theme.groupColors.blue};`);
  lines.push(`  --aether-group-indigo: var(--aether-group-blue);`);
  lines.push(`  --aether-group-purple: ${theme.groupColors.purple};`);
  lines.push(`  --aether-group-violet: var(--aether-group-purple);`);
  lines.push(`  --aether-group-emerald: ${theme.groupColors.emerald};`);
  lines.push(`  --aether-group-amber: ${theme.groupColors.amber};`);
  lines.push(`  --aether-group-rose: ${theme.groupColors.rose};`);
  lines.push(`  --aether-group-cyan: ${theme.groupColors.cyan};`);
  lines.push(`  --aether-group-orange: ${theme.groupColors.orange};`);
  lines.push(`  --aether-group-slate: ${theme.groupColors.slate};`);

  if (spec.key === 'light') {
    const chromeTop = tokens.layout.classicTitlebarHeight + tokens.layout.classicToolbarHeight;
    lines.push(`  --aether-chrome-top: ${chromeTop}px;`);
    lines.push(`  --aether-tab-h: ${tokens.layout.horizontalTabHeight}px;`);
    lines.push(`  --aether-aura-caption-h: 38px;`);
    lines.push(`  --aether-bookmarks-bar-h: ${tokens.layout.bookmarksBarHeight}px;`);
    lines.push(`  --aether-vertical-row-h: ${tokens.layout.verticalTabHeight}px;`);
    lines.push(`  --aether-sidebar-surface-bg: var(--aether-sidebar-bg);`);
    lines.push(`  --aether-frame-bg: var(--aether-bg);`);
    lines.push(`  --aether-chrome-bar-bg: var(--aether-bg);`);
    lines.push(`  --aether-surface-glass-bg: var(--aether-glass-bg, var(--aether-surface));`);
    lines.push(`  --aether-surface-popover-bg: var(--aether-glass-popover, var(--aether-surface));`);
    lines.push(`  --aether-surface-capsule-bg: var(--aether-glass-elevated, var(--aether-elevated));`);
    lines.push(`  --r-xs: ${tokens.radius.xs}px;`);
    lines.push(`  --r-sm: ${tokens.radius.sm}px;`);
    lines.push(`  --r-md: ${tokens.radius.md}px;`);
    lines.push(`  --r-lg: ${tokens.radius.lg}px;`);
    lines.push(`  --r-xl: ${tokens.radius.xl}px;`);
    lines.push(`  --r-2xl: ${tokens.radius['2xl']}px;`);
    lines.push(`  --r-pill: ${tokens.radius.pill}px;`);
    lines.push(`  --z-chrome-overlay: ${tokens.zIndex.chromeOverlay};`);
    lines.push(`  --z-popover: ${tokens.zIndex.popover};`);
    lines.push(`  --z-modal: ${tokens.zIndex.modal};`);
    lines.push(`  --z-omnibox: ${tokens.zIndex.omnibox};`);
    lines.push(`  --z-toast: ${tokens.zIndex.toast};`);
    lines.push(`  --aether-ease-out: ${tokens.motion.easeOut};`);
    lines.push(`  --aether-ease-snappy: ${tokens.motion.easeSnappy};`);
    lines.push(`  --aether-dur-instant: ${tokens.motion.durInstant};`);
    lines.push(`  --aether-dur-micro: ${tokens.motion.durMicro};`);
    lines.push(`  --aether-dur-state: ${tokens.motion.durState};`);
    lines.push('');
    lines.push('  /* Declarative Aether Mods (--mod-*) CSS variable hooks */');
    lines.push('  --mod-radius-scale: 1;');
    lines.push('  --mod-radius: calc(var(--r-md, 8px) * var(--mod-radius-scale, 1));');
    lines.push('  --mod-tab-height: var(--aether-tab-h);');
    lines.push('  --mod-surface-tint: transparent;');
    lines.push('  --mod-border-width: 1px;');
    lines.push('  --aether-grain-opacity: 0;');
  }

  lines.push('}');
  return lines.join('\n');
}

function buildCssSection(tokens) {
  const blocks = THEME_SPECS.map((spec) => {
    const theme = tokens.themes[spec.key];
    if (!theme) {
      throw new Error(`Missing theme definition in design-tokens.json: ${spec.key}`);
    }
    return renderThemeBlock(spec, theme, tokens);
  });
  return `${START_MARKER}\n${blocks.join('\n\n')}\n${END_MARKER}`;
}

function formatTsValue(value, indent = 0) {
  const pad = '  '.repeat(indent);
  const innerPad = '  '.repeat(indent + 1);
  if (Array.isArray(value)) {
    if (value.length === 0) return '[]';
    return `[\n${value.map((item) => `${innerPad}${formatTsValue(item, indent + 1)},`).join('\n')}\n${pad}]`;
  }
  if (value !== null && typeof value === 'object') {
    const entries = Object.entries(value);
    if (entries.length === 0) return '{}';
    if (indent >= 2) {
      const compact = entries.map(([k, v]) => {
        const keyStr = /^[a-zA-Z_$][a-zA-Z0-9_$]*$/.test(k) ? k : JSON.stringify(k);
        return `${keyStr}: ${formatTsValue(v, indent + 1)}`;
      });
      return `{ ${compact.join(', ')} }`;
    }
    const body = entries.map(([k, v]) => {
      const keyStr = /^[a-zA-Z_$][a-zA-Z0-9_$]*$/.test(k) ? k : JSON.stringify(k);
      return `${innerPad}${keyStr}: ${formatTsValue(v, indent + 1)},`;
    });
    return `{\n${body.join('\n')}\n${pad}}`;
  }
  return JSON.stringify(value);
}

function buildGeneratedTs(tokens) {
  const surfaceThemes = ['light', 'paper', 'dark', 'midnight', 'nord', 'rose-pine', 'forest'];
  const surfaceHex = Object.fromEntries(surfaceThemes.map((k) => [k, tokens.themes[k].surface]));
  const elevatedHex = Object.fromEntries(surfaceThemes.map((k) => [k, tokens.themes[k].elevated]));

  return `// AUTO-GENERATED by scripts/sync-design-tokens.mjs from src/shared/design-tokens.json.
// Do not edit directly. Run \`pnpm run tokens:sync\` after changing design-tokens.json.

import type { ThemeMode } from './types';

export interface GeneratedAccentPreset {
  id: string;
  label: string;
  hex: string;
  lightHex: string;
  hover: string;
  soft: string;
}

export const DESIGN_TOKENS = ${formatTsValue(tokens)} as const;

export const LAYOUT_TOKENS = DESIGN_TOKENS.layout;

export const POPOVER_WIDTHS = DESIGN_TOKENS.popoverWidths;

export const TYPOGRAPHY_TOKENS = DESIGN_TOKENS.typography;

export const MOTION_TOKENS = DESIGN_TOKENS.motion;

export const ACCENT_PRESET_TOKENS: readonly GeneratedAccentPreset[] = DESIGN_TOKENS.accentPresets;

export const THEME_SURFACE_HEX: Record<Exclude<ThemeMode, 'system'>, string> = ${formatTsValue(surfaceHex)};

export const THEME_ELEVATED_HEX: Record<Exclude<ThemeMode, 'system'>, string> = ${formatTsValue(elevatedHex)};
`;
}

function normalizeEol(text) {
  return text.replace(/\r\n/g, '\n');
}

const RUST_LAYOUT_CONST_MAP = [
  ['islandCaptionHeight', 'ISLAND_CAPTION_HEIGHT'],
  ['islandCompactCaptionHeight', 'ISLAND_COMPACT_CAPTION_HEIGHT'],
  ['spatialCaptionHeight', 'SPATIAL_CAPTION_HEIGHT'],
  ['classicTitlebarHeight', 'CLASSIC_TITLEBAR_HEIGHT'],
  ['classicCompactTitlebarHeight', 'CLASSIC_COMPACT_TITLEBAR_HEIGHT'],
  ['classicToolbarHeight', 'CLASSIC_TOOLBAR_HEIGHT'],
  ['classicCompactToolbarHeight', 'CLASSIC_COMPACT_TOOLBAR_HEIGHT'],
  ['verticalToolbarHeight', 'VERTICAL_TOOLBAR_HEIGHT'],
  ['bookmarksBarHeight', 'BOOKMARKS_BAR_HEIGHT'],
  ['windowControlWidth', 'WINDOW_CONTROL_WIDTH'],
  ['verticalRailDefaultWidth', 'VERTICAL_RAIL_DEFAULT_WIDTH'],
  ['verticalRailMinWidth', 'VERTICAL_RAIL_MIN_WIDTH'],
  ['verticalRailMaxWidth', 'VERTICAL_RAIL_MAX_WIDTH'],
  ['verticalRailCollapsedWidth', 'VERTICAL_RAIL_COLLAPSED_WIDTH'],
  ['horizontalTabHeight', 'HORIZONTAL_TAB_HEIGHT'],
  ['verticalTabHeight', 'VERTICAL_TAB_HEIGHT'],
  ['splitDividerWidth', 'SPLIT_DIVIDER_WIDTH'],
];

function verifyRustLayoutConstants(tokens, stale) {
  const shellLayoutRs = normalizeEol(fs.readFileSync(SHELL_LAYOUT_RS_PATH, 'utf8'));
  const mappedKeys = new Set(RUST_LAYOUT_CONST_MAP.map(([k]) => k));
  for (const key of Object.keys(tokens.layout)) {
    if (!mappedKeys.has(key)) {
      stale.push(`scripts/sync-design-tokens.mjs (unmapped design-tokens.json layout key: ${key})`);
    }
  }
  for (const [tokenKey, rustConst] of RUST_LAYOUT_CONST_MAP) {
    if (!(tokenKey in tokens.layout)) {
      stale.push(`src/shared/design-tokens.json (missing layout key: ${tokenKey})`);
      continue;
    }
    const re = new RegExp(`pub\\s+const\\s+${rustConst}\\s*:\\s*f32\\s*=\\s*([0-9]+(?:\\.[0-9]+)?)\\s*;`);
    const match = shellLayoutRs.match(re);
    if (!match) {
      stale.push(`crates/aether-shell-native/src/layout/mod.rs (missing ${rustConst})`);
    } else if (Number(match[1]) !== Number(tokens.layout[tokenKey])) {
      stale.push(
        `crates/aether-shell-native/src/layout/mod.rs (${rustConst}=${match[1]} != design-tokens.json ${tokenKey}=${tokens.layout[tokenKey]})`
      );
    }
  }
}

const RUST_THEME_COLOR_FIELDS = [
  ['bg', 'bg'],
  ['surface', 'surface'],
  ['input', 'input'],
  ['elevated', 'elevated'],
  ['hover', 'hover'],
  ['text', 'text'],
  ['text_secondary', 'textSecondary'],
  ['text_muted', 'textMuted'],
  ['border', 'border'],
  ['border_strong', 'borderStrong'],
  ['accent', 'accent'],
  ['accent_hover', 'accentHover'],
  ['accent_fg', 'accentFg'],
  ['danger_fg', 'dangerFg'],
  ['warning_fg', 'warningFg'],
  ['success_fg', 'successFg'],
  ['info_fg', 'infoFg'],
  ['private_accent', 'privateAccent'],
];

const RUST_THEME_BLOCK_SPECS = [
  {
    label: 'Light',
    tokenKey: 'light',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::Light => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'Paper',
    tokenKey: 'paper',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::Paper => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'Dark',
    tokenKey: 'dark',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::Dark => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'Midnight',
    tokenKey: 'midnight',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::Midnight => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'Nord',
    tokenKey: 'nord',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::Nord => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'RosePine',
    tokenKey: 'rose-pine',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::RosePine => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'Forest',
    tokenKey: 'forest',
    checkGlassOpacity: true,
    pattern: /(ThemePreset::Forest => ShellThemeTokens \{)([\s\S]*?)(\n        \},)/,
    sep: ':',
  },
  {
    label: 'private',
    tokenKey: 'private',
    checkGlassOpacity: true,
    pattern: /(fn base_private_tokens\([^)]*\) -> ShellThemeTokens \{\s*ShellThemeTokens \{)([\s\S]*?)(\n    \})/,
    sep: ':',
  },
  {
    label: 'private-high-contrast',
    tokenKey: 'private-high-contrast',
    checkGlassOpacity: false,
    pattern: /(if tokens\.is_private \{)([\s\S]*?)(\n        return;\n    \})/,
    sep: '=',
  },
  {
    label: 'high-contrast-dark',
    tokenKey: 'high-contrast-dark',
    checkGlassOpacity: false,
    pattern: /(if tokens\.is_dark \{)([\s\S]*?)(\n    \} else \{)/,
    sep: '=',
  },
  {
    label: 'high-contrast-light',
    tokenKey: 'high-contrast-light',
    checkGlassOpacity: false,
    pattern: /(if tokens\.is_dark \{[\s\S]*?\} else \{)([\s\S]*?)(\n    \}\n\})/,
    sep: '=',
  },
];

function formatRustColorExpr(cssColor) {
  const cleaned = String(cssColor).trim();
  const hexMatch = cleaned.match(/^#([0-9a-f]{6})$/i);
  if (hexMatch) {
    const h = hexMatch[1].toUpperCase();
    return `Rgba8::rgb(0x${h.slice(0, 2)}, 0x${h.slice(2, 4)}, 0x${h.slice(4, 6)})`;
  }
  const rgbaMatch = cleaned.match(/^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)$/i);
  if (rgbaMatch) {
    const alphaByte = Math.round(Number(rgbaMatch[4]) * 255);
    return `Rgba8::rgba(${rgbaMatch[1]}, ${rgbaMatch[2]}, ${rgbaMatch[3]}, ${alphaByte})`;
  }
  throw new Error(`Unsupported color token format for Rust theme sync: ${cssColor}`);
}

function extractGlassAlpha(glassBg) {
  const m = String(glassBg).match(/\/\s*([0-9]+(?:\.[0-9]+)?)\s*\)/);
  if (!m) {
    throw new Error(`Could not extract glass opacity alpha from: ${glassBg}`);
  }
  return Number(m[1]);
}

function formatRustFloat(value) {
  return Number(value).toFixed(2);
}

function syncOrVerifyRustThemeTokens(tokens, mode, stale) {
  let content = normalizeEol(fs.readFileSync(SHELL_THEME_TOKENS_RS_PATH, 'utf8'));
  let updated = false;

  for (const spec of RUST_THEME_BLOCK_SPECS) {
    const theme = tokens.themes[spec.tokenKey];
    if (!theme) {
      stale.push(`src/shared/design-tokens.json (missing theme: ${spec.tokenKey})`);
      continue;
    }
    const blockMatch = content.match(spec.pattern);
    if (!blockMatch) {
      stale.push(`crates/aether-shell-native/src/theme/tokens.rs (missing block: ${spec.label})`);
      continue;
    }

    let body = blockMatch[2];
    const fieldPrefix = spec.sep === '=' ? 'tokens\\.' : '';

    for (const [rustField, jsonKey] of RUST_THEME_COLOR_FIELDS) {
      if (!(jsonKey in theme)) {
        stale.push(`src/shared/design-tokens.json (missing ${spec.tokenKey}.${jsonKey})`);
        continue;
      }
      const expectedExpr = formatRustColorExpr(theme[jsonKey]);
      const fieldRe = new RegExp(`(${fieldPrefix}${rustField}\\s*${spec.sep}\\s*)Rgba8::(?:rgb|rgba)\\([^)]+\\)`);
      const fieldMatch = body.match(fieldRe);
      if (!fieldMatch) {
        stale.push(`crates/aether-shell-native/src/theme/tokens.rs (${spec.label}.${rustField} missing)`);
      } else {
        const currentExpr = fieldMatch[0].slice(fieldMatch[1].length);
        if (currentExpr !== expectedExpr) {
          if (mode === 'sync') {
            body = body.replace(fieldRe, `$1${expectedExpr}`);
            updated = true;
          } else {
            stale.push(
              `crates/aether-shell-native/src/theme/tokens.rs (${spec.label}.${rustField}=${currentExpr} != ${expectedExpr})`
            );
          }
        }
      }
    }

    if (spec.checkGlassOpacity) {
      const expectedAlpha = extractGlassAlpha(theme.glassBg);
      const glassRe = /(glass_opacity\s*:\s*)([0-9]+(?:\.[0-9]+)?)/;
      const glassMatch = body.match(glassRe);
      if (!glassMatch) {
        stale.push(`crates/aether-shell-native/src/theme/tokens.rs (${spec.label}.glass_opacity missing)`);
      } else if (Number(glassMatch[2]) !== expectedAlpha) {
        const expectedLiteral = formatRustFloat(expectedAlpha);
        if (mode === 'sync') {
          body = body.replace(glassRe, `$1${expectedLiteral}`);
          updated = true;
        } else {
          stale.push(
            `crates/aether-shell-native/src/theme/tokens.rs (${spec.label}.glass_opacity=${glassMatch[2]} != ${expectedLiteral})`
          );
        }
      }
    }

    if (mode === 'sync' && body !== blockMatch[2]) {
      content = content.replace(spec.pattern, `$1${body}$3`);
    }
  }

  return { content, updated };
}

function main() {
  const isCheck = process.argv.includes('--check');
  const tokens = JSON.parse(fs.readFileSync(TOKENS_PATH, 'utf8'));

  const currentCssRaw = fs.readFileSync(INDEX_CSS_PATH, 'utf8');
  const cssEol = currentCssRaw.includes('\r\n') ? '\r\n' : '\n';
  const currentCss = normalizeEol(currentCssRaw);

  const startIdx = currentCss.indexOf(START_MARKER);
  const endIdx = currentCss.indexOf(END_MARKER);
  if (startIdx === -1 || endIdx === -1 || endIdx < startIdx) {
    throw new Error(`Could not find ${START_MARKER} .. ${END_MARKER} markers in src/renderer/src/index.css`);
  }

  const nextCssBlock = buildCssSection(tokens);
  const expectedCss =
    currentCss.slice(0, startIdx) +
    nextCssBlock +
    currentCss.slice(endIdx + END_MARKER.length);

  const expectedTs = buildGeneratedTs(tokens);
  const currentTsRaw = fs.existsSync(GENERATED_TS_PATH)
    ? fs.readFileSync(GENERATED_TS_PATH, 'utf8')
    : null;
  const currentTs = currentTsRaw === null ? null : normalizeEol(currentTsRaw);

  if (isCheck) {
    const stale = [];
    if (currentCss !== expectedCss) stale.push('src/renderer/src/index.css');
    if (currentTs !== expectedTs) stale.push('src/shared/generatedTokens.ts');
    verifyRustLayoutConstants(tokens, stale);
    syncOrVerifyRustThemeTokens(tokens, 'check', stale);
    if (stale.length > 0) {
      console.error(`Design token artifacts are out of sync: ${stale.join(', ')}. Run \`pnpm run tokens:sync\`.`);
      process.exit(1);
    }
    console.log(
      `Design tokens are in sync (${RUST_LAYOUT_CONST_MAP.length}/${RUST_LAYOUT_CONST_MAP.length} Rust layout constants, ${RUST_THEME_BLOCK_SPECS.length}/${RUST_THEME_BLOCK_SPECS.length} Rust theme blocks verified).`
    );
    return;
  }

  const nextCssOut = cssEol === '\r\n' ? expectedCss.replace(/\n/g, '\r\n') : expectedCss;
  fs.writeFileSync(INDEX_CSS_PATH, nextCssOut, 'utf8');
  fs.writeFileSync(GENERATED_TS_PATH, expectedTs, 'utf8');

  const syncStale = [];
  const currentTokensRsRaw = fs.readFileSync(SHELL_THEME_TOKENS_RS_PATH, 'utf8');
  const tokensRsEol = currentTokensRsRaw.includes('\r\n') ? '\r\n' : '\n';
  const { content: nextTokensRs, updated: tokensRsUpdated } = syncOrVerifyRustThemeTokens(tokens, 'sync', syncStale);
  if (syncStale.length > 0) {
    console.error(`Could not sync Rust theme tokens: ${syncStale.join(', ')}.`);
    process.exit(1);
  }
  if (tokensRsUpdated) {
    const outTokensRs = tokensRsEol === '\r\n' ? nextTokensRs.replace(/\n/g, '\r\n') : nextTokensRs;
    fs.writeFileSync(SHELL_THEME_TOKENS_RS_PATH, outTokensRs, 'utf8');
  }
  console.log(
    `Synced design tokens to src/renderer/src/index.css, src/shared/generatedTokens.ts${tokensRsUpdated ? ', and crates/aether-shell-native/src/theme/tokens.rs' : ''}`
  );
}

main();
