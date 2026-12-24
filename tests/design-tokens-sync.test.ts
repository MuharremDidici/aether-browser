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
import { getContrastRatio } from '../src/renderer/src/utils/theme';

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
});
