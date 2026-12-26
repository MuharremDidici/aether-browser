import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  ACCENT_PRESET_TOKENS,
  DESIGN_TOKENS,
  LAYOUT_TOKENS,
  POPOVER_WIDTHS,
} from '@shared/generatedTokens';
import { DEFAULT_SETTINGS, TAB_GROUP_COLORS } from '@shared/constants';
import {
  applyThemeToDocument,
  computeStudioPaletteTokens,
  getContrastRatio,
  getGroupColorHex,
  getGroupColorVar,
  relativeLuminance,
} from '../src/renderer/src/utils/theme';

const REPO_ROOT = path.resolve(__dirname, '..');
const TOKENS_JSON_PATH = path.join(REPO_ROOT, 'src/shared/design-tokens.json');
const SYNC_SCRIPT_PATH = path.join(REPO_ROOT, 'scripts/sync-design-tokens.mjs');

describe('Design tokens single-source-of-truth & WCAG contrast', () => {
  it('passes `node scripts/sync-design-tokens.mjs --check` with exit code 0', () => {
    const out = execFileSync(process.execPath, [SYNC_SCRIPT_PATH, '--check'], {
      cwd: REPO_ROOT,
      encoding: 'utf8',
    });
    expect(out).toContain('in sync');
  });

  it('keeps canonical verticalRailCollapsedWidth at 56 and popover widths defined', () => {
    const raw = JSON.parse(fs.readFileSync(TOKENS_JSON_PATH, 'utf8'));
    expect(raw.layout.verticalRailCollapsedWidth).toBe(56);
    expect(LAYOUT_TOKENS.verticalRailCollapsedWidth).toBe(56);
    expect(POPOVER_WIDTHS).toEqual({ sm: 320, md: 356, lg: 384 });
  });

  it('enforces WCAG AA/AAA base contrast across all 11 themes and nord.accent >= 4.5:1', () => {
    const themeEntries = Object.entries(DESIGN_TOKENS.themes);
    expect(themeEntries).toHaveLength(11);

    for (const [name, theme] of themeEntries) {
      const isHc = name.includes('high-contrast');
      const textThreshold = isHc ? 7.0 : 4.5;

      expect(
        getContrastRatio(theme.text, theme.bg),
        `${name}: text/bg contrast`
      ).toBeGreaterThanOrEqual(textThreshold);
      expect(
        getContrastRatio(theme.text, theme.surface),
        `${name}: text/surface contrast`
      ).toBeGreaterThanOrEqual(textThreshold);
      expect(
        getContrastRatio(theme.textSecondary, theme.surface),
        `${name}: textSecondary/surface contrast`
      ).toBeGreaterThanOrEqual(textThreshold);
      expect(
        getContrastRatio(theme.textMuted, theme.surface),
        `${name}: textMuted/surface contrast`
      ).toBeGreaterThanOrEqual(textThreshold);
      expect(
        getContrastRatio(theme.tonalIndigo, theme.tonalOnIndigo),
        `${name}: tonalIndigo/tonalOnIndigo contrast`
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        getContrastRatio(theme.accentText, theme.surface),
        `${name}: accentText/surface contrast`
      ).toBeGreaterThanOrEqual(textThreshold);
      expect(theme.tonalIndigoHover).toMatch(/^#[0-9a-f]{6}$/i);
      expect(theme.tonalSurfaceLowest).toMatch(/^#[0-9a-f]{6}$/i);
      expect(theme.tonalTile).toMatch(/^#[0-9a-f]{6}$/i);
      expect(theme.stageRing).toBeTruthy();
    }

    const nord = DESIGN_TOKENS.themes.nord;
    expect(getContrastRatio(nord.accent, nord.surface)).toBeGreaterThanOrEqual(4.5);
    expect(getContrastRatio(nord.accent, '#0f172a')).toBeGreaterThanOrEqual(4.5);
  });

  it('defines all 9 accent presets with WCAG AA lightHex on white and hex on dark #191c1f', () => {
    expect(ACCENT_PRESET_TOKENS).toHaveLength(9);
    for (const preset of ACCENT_PRESET_TOKENS) {
      expect(preset.lightHex, `${preset.id} lightHex`).toMatch(/^#[0-9a-f]{6}$/i);
      expect(
        getContrastRatio(preset.lightHex, '#ffffff'),
        `${preset.id}: lightHex vs #ffffff`
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        getContrastRatio(preset.hex, '#191c1f'),
        `${preset.id}: hex vs #191c1f`
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        getContrastRatio(preset.hex, '#0f172a'),
        `${preset.id}: hex vs #0f172a`
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('enforces Light/Paper elevation physics, warm Paper shadows, and cohesive rose-pine/forest signature accents', () => {
    const { light, paper, 'rose-pine': rosePine, forest } = DESIGN_TOKENS.themes;

    // Paper: elevated > surface > bg > input > sidebarBg (non-inverted elevation physics)
    expect(paper.surface).toBe('#f8f3e8');
    expect(paper.elevated).toBe('#fdfaf3');
    expect(relativeLuminance(paper.elevated)).toBeGreaterThan(relativeLuminance(paper.surface));
    expect(relativeLuminance(paper.surface)).toBeGreaterThan(relativeLuminance(paper.bg));
    expect(relativeLuminance(paper.bg)).toBeGreaterThan(relativeLuminance(paper.input));
    expect(paper.shadowRest).toContain('rgba(31, 28, 24,');
    expect(paper.shadowModal).toContain('rgba(31, 28, 24,');
    expect(paper.shadowRest).not.toContain('rgba(24, 28, 80,');
    expect(paper.shadowModal).not.toContain('rgba(24, 28, 80,');

    // Light: real elevation step surface (#f8f9fc) < elevated (#ffffff), distinct tonalSurfaceLow, clear secondary vs muted
    expect(light.surface).toBe('#f8f9fc');
    expect(light.elevated).toBe('#ffffff');
    expect(relativeLuminance(light.elevated)).toBeGreaterThan(relativeLuminance(light.surface));
    expect(light.tonalSurfaceLow).not.toBe(light.bg);
    expect(light.textSecondary).toBe('#46464f');
    expect(light.textMuted).toBe('#5c5e6b');
    expect(getContrastRatio(light.textMuted, light.bg)).toBeGreaterThanOrEqual(5.0);
    expect(getContrastRatio(light.textMuted, light.surface)).toBeGreaterThanOrEqual(5.0);
    expect(getContrastRatio(light.textMuted, light.input)).toBeGreaterThanOrEqual(5.0);

    // Cohesive signature accents on rose-pine & forest (no cobalt split-personality)
    expect(rosePine.accent).toBe('#c4a7e7');
    expect(forest.accent).toBe('#6ee7b7');
    expect(getContrastRatio(rosePine.accentText, rosePine.surface)).toBeGreaterThanOrEqual(4.5);
    expect(getContrastRatio(rosePine.accentText, rosePine.elevated)).toBeGreaterThanOrEqual(4.5);
    expect(getContrastRatio(forest.accentText, forest.surface)).toBeGreaterThanOrEqual(4.5);
    expect(getContrastRatio(forest.accentText, forest.elevated)).toBeGreaterThanOrEqual(4.5);

    // applyThemeToDocument preserves rose-pine & forest signature accents when default cobalt is active
    const origDocument = globalThis.document;
    const props = new Map<string, string>();
    const classes = new Set<string>();
    const attrs = new Map<string, string>();
    Object.defineProperty(globalThis, 'document', {
      value: {
        documentElement: {
          classList: {
            add: (...cs: string[]) => cs.forEach((c) => classes.add(c)),
            remove: (...cs: string[]) => cs.forEach((c) => classes.delete(c)),
            contains: (c: string) => classes.has(c),
            toggle: (c: string, force?: boolean) => {
              const next = force ?? !classes.has(c);
              if (next) classes.add(c);
              else classes.delete(c);
              return next;
            },
          },
          setAttribute: (k: string, v: string) => attrs.set(k, v),
          removeAttribute: (k: string) => attrs.delete(k),
          style: {
            setProperty: (k: string, v: string) => props.set(k, v),
          },
        },
      },
      configurable: true,
    });
    try {
      applyThemeToDocument('rose-pine', 'cobalt', false);
      expect(props.get('--aether-accent')).toBe('#c4a7e7');
      expect(props.get('--aether-tonal-indigo')).toBe('#c4a7e7');

      applyThemeToDocument('forest', 'cobalt', false);
      expect(props.get('--aether-accent')).toBe('#6ee7b7');
      expect(props.get('--aether-tonal-indigo')).toBe('#6ee7b7');
    } finally {
      Object.defineProperty(globalThis, 'document', { value: origDocument, configurable: true });
    }
  });

  it('verifies clean defaults, polarity-aware TAB_GROUP_COLORS, Studio worst-case WCAG ratio, ClearType, and compact Aura CSS tokens', () => {
    expect(DEFAULT_SETTINGS.showBookmarksBar).toBe(false);
    expect(DEFAULT_SETTINGS.micaBackdrop).toBe(true);

    for (const [key, entry] of Object.entries(TAB_GROUP_COLORS)) {
      expect(entry.hex).toMatch(/^#[0-9a-f]{6}$/i);
      expect(entry.lightHex).toMatch(/^#[0-9a-f]{6}$/i);
      expect(entry.darkHex).toMatch(/^#[0-9a-f]{6}$/i);
      expect(entry.cssVar).toMatch(/^var\(--aether-group-[a-z]+\)$/);
      expect(getGroupColorHex(key)).toBe(entry.hex);
      expect(getGroupColorHex(key, false)).toBe(entry.lightHex);
      expect(getGroupColorHex(key, true)).toBe(entry.darkHex);
      expect(getGroupColorVar(key)).toBe(entry.cssVar);
    }

    // computeStudioPaletteTokens checks surface + elevated + tonalSurfaceHighest and reports worst-case wcagRatio
    const nord = DESIGN_TOKENS.themes.nord;
    const studio = computeStudioPaletteTokens(
      {
        customOklch: true,
        hue: 260,
        chroma: 0.16,
        luminance: 0.56,
        microGrain: false,
        grainIntensity: 0,
        wcagLevel: 'AA',
      },
      true,
      nord.surface,
      nord.elevated,
      nord.tonalSurfaceHighest
    );
    const expectedWorstCase = Math.min(
      getContrastRatio(studio.accentText, nord.surface),
      getContrastRatio(studio.accentText, nord.elevated),
      getContrastRatio(studio.accentText, nord.tonalSurfaceHighest)
    );
    expect(studio.wcagRatio).toBeCloseTo(expectedWorstCase, 5);
    expect(studio.wcagRatio).toBeGreaterThanOrEqual(4.5);

    // CSS contracts: unified elevated active tab, ClearType auto rendering, compactMode Aura height custom properties
    const indexCss = fs.readFileSync(path.join(REPO_ROOT, 'src/renderer/src/index.css'), 'utf8');
    const fontsCss = fs.readFileSync(path.join(REPO_ROOT, 'src/renderer/src/styles/fonts.css'), 'utf8');
    expect(indexCss).toContain('--aether-aura-caption-h: 38px;');
    expect(indexCss).toContain('--aether-bookmarks-bar-h: 32px;');
    expect(indexCss).toContain('--aether-vertical-row-h: 36px;');
    expect(fontsCss).toContain('--aether-aura-caption-h: 34px;');
    expect(fontsCss).toContain('--aether-bookmarks-bar-h: 28px;');
    expect(fontsCss).toContain('--aether-vertical-row-h: 30px;');
    expect(fontsCss).toContain('-webkit-font-smoothing: auto;');
    expect(indexCss).not.toMatch(/\.aether-tab-row-active\s*\{[^}]*--aether-tonal-surface-highest/);
  });
});
