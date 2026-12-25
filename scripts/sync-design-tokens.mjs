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
  lines.push(`  --aether-shadow-card: var(--aether-shadow-raised);`);
  lines.push(`  --aether-shadow-popover: var(--aether-shadow-flyout);`);
  lines.push(`  --aether-text: ${theme.text};`);
  lines.push(`  --aether-text-rgb: ${hexToRgbTriplet(theme.text)};`);
  lines.push(`  --aether-text-secondary: ${theme.textSecondary};`);
  lines.push(`  --aether-text-secondary-rgb: ${hexToRgbTriplet(theme.textSecondary)};`);
  lines.push(`  --aether-text-muted: ${theme.textMuted};`);
  lines.push(`  --aether-text-muted-rgb: ${hexToRgbTriplet(theme.textMuted)};`);
  lines.push(`  --aether-accent: ${theme.accent};`);
  lines.push(`  --aether-accent-rgb: ${hexToRgbTriplet(theme.accent)};`);
  lines.push(`  --aether-accent-hover: ${theme.accentHover};`);
  lines.push(`  --aether-accent-soft: ${theme.accentSoft};`);
  lines.push(`  --aether-accent-ring: ${theme.accentRing};`);
  lines.push(`  --aether-accent-fg: ${theme.accentFg};`);
  lines.push(`  --aether-accent-text: ${theme.accentText};`);
  lines.push(`  --aether-workspace-tint: ${theme.workspaceTint};`);
  lines.push(`  --aether-ambient: ${theme.ambient};`);
  lines.push(`  --aether-danger-fg: ${theme.dangerFg};`);
  lines.push(`  --aether-danger-bg: ${theme.dangerBg};`);
  lines.push(`  --aether-danger-border: ${theme.dangerBorder};`);
  lines.push(`  --aether-warning-fg: ${theme.warningFg};`);
  lines.push(`  --aether-warning-bg: ${theme.warningBg};`);
  lines.push(`  --aether-warning-border: ${theme.warningBorder};`);
  lines.push(`  --aether-success-fg: ${theme.successFg};`);
  lines.push(`  --aether-success-bg: ${theme.successBg};`);
  lines.push(`  --aether-success-border: ${theme.successBorder};`);
  lines.push(`  --aether-info-fg: ${theme.infoFg};`);
  lines.push(`  --aether-info-bg: ${theme.infoBg};`);
  lines.push(`  --aether-info-border: ${theme.infoBorder};`);
  lines.push(`  --aether-private-fg: ${theme.privateFg};`);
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

  if (spec.key === 'light') {
    const chromeTop = tokens.layout.classicTitlebarHeight + tokens.layout.classicToolbarHeight;
    lines.push(`  --aether-chrome-top: ${chromeTop}px;`);
    lines.push(`  --aether-tab-h: ${tokens.layout.horizontalTabHeight}px;`);
    lines.push(`  --r-xs: ${tokens.radius.xs}px;`);
    lines.push(`  --r-sm: ${tokens.radius.sm}px;`);
    lines.push(`  --r-md: ${tokens.radius.md}px;`);
    lines.push(`  --r-lg: ${tokens.radius.lg}px;`);
    lines.push(`  --r-xl: ${tokens.radius.xl}px;`);
    lines.push(`  --r-2xl: ${tokens.radius['2xl']}px;`);
    lines.push(`  --r-pill: ${tokens.radius.pill}px;`);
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
    const shellLayoutRs = normalizeEol(fs.readFileSync(SHELL_LAYOUT_RS_PATH, 'utf8'));
    const compactTitlebarMatch = shellLayoutRs.match(
      /pub\s+const\s+CLASSIC_COMPACT_TITLEBAR_HEIGHT\s*:\s*f32\s*=\s*([0-9]+(?:\.[0-9]+)?)\s*;/
    );
    if (!compactTitlebarMatch) {
      stale.push('crates/aether-shell-native/src/layout/mod.rs (missing CLASSIC_COMPACT_TITLEBAR_HEIGHT)');
    } else if (Number(compactTitlebarMatch[1]) !== Number(tokens.layout.classicCompactTitlebarHeight)) {
      stale.push(
        `crates/aether-shell-native/src/layout/mod.rs (CLASSIC_COMPACT_TITLEBAR_HEIGHT=${compactTitlebarMatch[1]} != design-tokens.json classicCompactTitlebarHeight=${tokens.layout.classicCompactTitlebarHeight})`
      );
    }
    if (stale.length > 0) {
      console.error(`Design token artifacts are out of sync: ${stale.join(', ')}. Run \`pnpm run tokens:sync\`.`);
      process.exit(1);
    }
    console.log('Design tokens are in sync.');
    return;
  }

  const nextCssOut = cssEol === '\r\n' ? expectedCss.replace(/\n/g, '\r\n') : expectedCss;
  fs.writeFileSync(INDEX_CSS_PATH, nextCssOut, 'utf8');
  fs.writeFileSync(GENERATED_TS_PATH, expectedTs, 'utf8');
  console.log('Synced design tokens to src/renderer/src/index.css and src/shared/generatedTokens.ts');
}

main();
