import { describe, expect, it } from 'vitest';
import designTokens from '../src/shared/design-tokens.json';
import {
  computeAccessibleAccentText,
  getContrastRatio,
  getContrastTextColor,
} from '../src/renderer/src/utils/theme';

type ThemeKey = keyof typeof designTokens.themes;

const THEME_KEYS = Object.keys(designTokens.themes) as ThemeKey[];
const HIGH_CONTRAST_THEMES = new Set<ThemeKey>([
  'high-contrast-light',
  'high-contrast-dark',
  'private-high-contrast',
]);

describe('WCAG 11 themes x 9 accent presets contrast matrix', () => {
  it('covers exactly 11 themes and 9 accent presets (99 combinations)', () => {
    expect(THEME_KEYS).toHaveLength(11);
    expect(designTokens.accentPresets).toHaveLength(9);
    expect(THEME_KEYS.length * designTokens.accentPresets.length).toBe(99);
    for (const hc of HIGH_CONTRAST_THEMES) {
      expect(THEME_KEYS).toContain(hc);
    }
  });

  it('guarantees WCAG AA (>=4.5:1 text, >=3.0:1 UI) for all 99 combos and AAA (>=7.0:1) for all 3 High-Contrast themes', () => {
    const failures: string[] = [];

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const darkPolarity = tokens.isDark;
      const isHc = HIGH_CONTRAST_THEMES.has(themeKey);
      const minTextRatio = isHc ? 7.0 : 4.5;
      const minUiRatio = isHc ? 7.0 : 3.0;

      const surfaces: Array<[string, string]> = [
        ['surface', tokens.surface],
        ['elevated', tokens.elevated],
        ['tonalTile', tokens.tonalTile],
        ['tonalSurfaceHighest', tokens.tonalSurfaceHighest],
      ];

      for (const preset of designTokens.accentPresets) {
        const seedHex = !darkPolarity && preset.lightHex ? preset.lightHex : preset.hex;

        const effectiveUiAccent = computeAccessibleAccentText(
          seedHex,
          darkPolarity,
          tokens.surface,
          minUiRatio,
          tokens.elevated,
          tokens.tonalSurfaceHighest
        );
        const effectiveAccentText = computeAccessibleAccentText(
          effectiveUiAccent,
          darkPolarity,
          tokens.surface,
          minTextRatio,
          tokens.elevated,
          tokens.tonalSurfaceHighest
        );

        for (const [surfaceName, surfaceHex] of surfaces) {
          const textRatio = getContrastRatio(effectiveAccentText, surfaceHex);
          if (textRatio < minTextRatio) {
            failures.push(
              `${themeKey}+${preset.id} effectiveAccentText (${effectiveAccentText}) on ${surfaceName} (${surfaceHex}) = ${textRatio.toFixed(2)}:1 < ${minTextRatio}:1`
            );
          }

          const uiRatio = getContrastRatio(effectiveUiAccent, surfaceHex);
          if (uiRatio < minUiRatio) {
            failures.push(
              `${themeKey}+${preset.id} effectiveUiAccent (${effectiveUiAccent}) on ${surfaceName} (${surfaceHex}) = ${uiRatio.toFixed(2)}:1 < ${minUiRatio}:1`
            );
          }
        }

        // Foreground text chosen on solid effectiveAccentText / effectiveUiAccent fills must remain readable
        const onUiFg = isHc
          ? darkPolarity
            ? '#000000'
            : '#ffffff'
          : getContrastTextColor(effectiveUiAccent);
        const onUiRatio = getContrastRatio(onUiFg, effectiveUiAccent);
        if (onUiRatio < (isHc ? 4.5 : 3.0)) {
          failures.push(
            `${themeKey}+${preset.id} fg (${onUiFg}) on effectiveUiAccent (${effectiveUiAccent}) = ${onUiRatio.toFixed(2)}:1`
          );
        }
      }
    }

    expect(failures).toEqual([]);
  });

  it('explicitly guarantees nord + rose, cobalt, and indigo pass WCAG AA across all nord surfaces', () => {
    const nord = designTokens.themes.nord;
    const targetIds = ['rose', 'cobalt', 'indigo'] as const;

    for (const id of targetIds) {
      const preset = designTokens.accentPresets.find((p) => p.id === id);
      expect(preset, `Missing accent preset ${id}`).toBeDefined();

      const uiAccent = computeAccessibleAccentText(
        preset!.hex,
        true,
        nord.surface,
        3.0,
        nord.elevated,
        nord.tonalSurfaceHighest
      );
      const textAccent = computeAccessibleAccentText(
        uiAccent,
        true,
        nord.surface,
        4.5,
        nord.elevated,
        nord.tonalSurfaceHighest
      );

      for (const surfaceHex of [
        nord.surface,
        nord.elevated,
        nord.tonalTile,
        nord.tonalSurfaceHighest,
      ]) {
        expect(
          getContrastRatio(textAccent, surfaceHex),
          `nord+${id} textAccent ${textAccent} on ${surfaceHex}`
        ).toBeGreaterThanOrEqual(4.5);
        expect(
          getContrastRatio(uiAccent, surfaceHex),
          `nord+${id} uiAccent ${uiAccent} on ${surfaceHex}`
        ).toBeGreaterThanOrEqual(3.0);
      }
    }
  });

  it('verifies authored semantic and base text tokens pass AA (and AAA on all 3 High-Contrast themes)', () => {
    const failures: string[] = [];

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const isHc = HIGH_CONTRAST_THEMES.has(themeKey);
      const minRatio = isHc ? 7.0 : 4.5;

      const checks: Array<[string, string, string]> = [
        ['text/bg', tokens.text, tokens.bg],
        ['text/surface', tokens.text, tokens.surface],
        ['textSecondary/surface', tokens.textSecondary, tokens.surface],
        ['textMuted/surface', tokens.textMuted, tokens.surface],
        ['accentText/surface', tokens.accentText, tokens.surface],
        ['accentText/elevated', tokens.accentText, tokens.elevated],
        ['tonalOnIndigo/tonalIndigo', tokens.tonalOnIndigo, tokens.tonalIndigo],
        ['tonalOnTeal/tonalTeal', tokens.tonalOnTeal, tokens.tonalTeal],
      ];

      if (!tokens.tonalTealSoft.startsWith('rgba(')) {
        checks.push(['tonalOnTealSoft/tonalTealSoft', tokens.tonalOnTealSoft, tokens.tonalTealSoft]);
      }

      for (const [label, fg, bg] of checks) {
        const ratio = getContrastRatio(fg, bg);
        if (ratio < minRatio) {
          failures.push(`${themeKey} ${label} (${fg} on ${bg}) = ${ratio.toFixed(2)}:1 < ${minRatio}:1`);
        }
      }
    }

    expect(failures).toEqual([]);
  });
});
