import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import designTokens from '../src/shared/design-tokens.json';
import {
  computeAccessibleAccentText,
  getContrastRatio,
  getContrastTextColor,
} from '../src/renderer/src/utils/theme';

type ThemeKey = keyof typeof designTokens.themes;

const REPO_ROOT = path.resolve(__dirname, '..');
const INDEX_CSS_PATH = path.join(REPO_ROOT, 'src/renderer/src/index.css');
const FAVICONS_CSS_PATH = path.join(REPO_ROOT, 'src/renderer/src/styles/favicons.css');

const THEME_KEYS = Object.keys(designTokens.themes) as ThemeKey[];
const HIGH_CONTRAST_THEMES = new Set<ThemeKey>([
  'high-contrast-light',
  'high-contrast-dark',
  'private-high-contrast',
]);

interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a: number;
}

function parseCssColor(raw: string): RgbaColor {
  const value = raw.trim();
  if (value.startsWith('#')) {
    const hex = value.slice(1);
    if (!/^[0-9a-f]{6}$/i.test(hex)) {
      throw new Error(`Expected 6-digit hex color, got: ${raw}`);
    }
    const n = parseInt(hex, 16);
    return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255, a: 1 };
  }
  const rgbaMatch = value.match(
    /^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*,\s*([0-9.]+))?\s*\)$/i
  );
  if (!rgbaMatch) {
    throw new Error(`Unsupported CSS color: ${raw}`);
  }
  return {
    r: Number(rgbaMatch[1]),
    g: Number(rgbaMatch[2]),
    b: Number(rgbaMatch[3]),
    a: rgbaMatch[4] !== undefined ? Number(rgbaMatch[4]) : 1,
  };
}

function toHex(c: RgbaColor): string {
  return (
    '#' +
    [c.r, c.g, c.b]
      .map((v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, '0'))
      .join('')
  );
}

function compositeOver(overlay: string, base: string): string {
  const fg = parseCssColor(overlay);
  const bg = parseCssColor(base);
  const a = fg.a;
  return toHex({
    r: fg.r * a + bg.r * (1 - a),
    g: fg.g * a + bg.g * (1 - a),
    b: fg.b * a + bg.b * (1 - a),
    a: 1,
  });
}

function parseFaviconToneRule(
  css: string,
  selectorPrefix: string,
  toneIdx: number
): { bg: string; fg: string } {
  const escaped = selectorPrefix.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(
    `${escaped}\\.aether-favicon-tone-${toneIdx}\\s*\\{[^}]*background-color:\\s*([^;]+);[^}]*color:\\s*([^;]+);`,
    'm'
  );
  const match = css.match(re);
  if (!match) {
    throw new Error(`Missing CSS rule for ${selectorPrefix}.aether-favicon-tone-${toneIdx}`);
  }
  return { bg: match[1]!.trim(), fg: match[2]!.trim() };
}

function parseCssBlockColors(css: string, selector: string): { bg: string; fg: string } {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(
    `${escaped}\\s*\\{[^}]*background-color:\\s*([^;]+);[^}]*color:\\s*([^;]+);`,
    'm'
  );
  const match = css.match(re);
  if (!match) {
    throw new Error(`Missing CSS block for ${selector}`);
  }
  return { bg: match[1]!.trim(), fg: match[2]!.trim() };
}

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
        ['textMuted/tonalTile', tokens.textMuted, tokens.tonalTile],
        ['textMuted/tonalSurfaceHighest', tokens.textMuted, tokens.tonalSurfaceHighest],
        ['accentText/surface', tokens.accentText, tokens.surface],
        ['accentText/elevated', tokens.accentText, tokens.elevated],
        ['accentText/tonalTile', tokens.accentText, tokens.tonalTile],
        ['accentText/tonalSurfaceHighest', tokens.accentText, tokens.tonalSurfaceHighest],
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

  it('verifies composited semantic badges (danger/warning/success/info/private) on tonalSurfaceHighest, tonalTile, and sidebarBg across all 11 themes', () => {
    const failures: string[] = [];
    const semanticPairs = [
      ['dangerFg', 'dangerBg'],
      ['warningFg', 'warningBg'],
      ['successFg', 'successBg'],
      ['infoFg', 'infoBg'],
      ['privateFg', 'privateBg'],
    ] as const;
    const baseSurfaces = [
      'tonalSurfaceHighest',
      'tonalTile',
      'sidebarBg',
      'surface',
      'elevated',
      'tonalSurfaceLow',
    ] as const;

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const isHc = HIGH_CONTRAST_THEMES.has(themeKey);
      const minRatio = isHc ? 7.0 : 4.5;

      for (const [fgKey, bgKey] of semanticPairs) {
        const fgHex = tokens[fgKey];
        const overlayBg = tokens[bgKey];
        for (const baseKey of baseSurfaces) {
          const composited = compositeOver(overlayBg, tokens[baseKey]);
          const ratio = getContrastRatio(fgHex, composited);
          if (ratio < minRatio) {
            failures.push(
              `${themeKey} ${fgKey} (${fgHex}) on ${bgKey}@${baseKey} (${composited}) = ${ratio.toFixed(2)}:1 < ${minRatio}:1`
            );
          }
        }
      }
    }

    expect(failures).toEqual([]);
  });

  it('verifies switchTrackOff UI contrast across all 11 themes and surfaces', () => {
    const failures: string[] = [];
    const baseSurfaces = [
      'surface',
      'elevated',
      'tonalTile',
      'tonalSurfaceHighest',
      'sidebarBg',
    ] as const;

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const isHc = HIGH_CONTRAST_THEMES.has(themeKey);
      const minRatio = isHc ? 4.5 : 3.0;

      for (const baseKey of baseSurfaces) {
        const ratio = getContrastRatio(tokens.switchTrackOff, tokens[baseKey]);
        if (ratio < minRatio) {
          failures.push(
            `${themeKey} switchTrackOff (${tokens.switchTrackOff}) on ${baseKey} (${tokens[baseKey]}) = ${ratio.toFixed(2)}:1 < ${minRatio}:1`
          );
        }
      }

      const thumbRatio = getContrastRatio(tokens.switchTrackOff, tokens.switchThumbOff);
      if (thumbRatio < 3.0) {
        failures.push(
          `${themeKey} switchTrackOff (${tokens.switchTrackOff}) vs switchThumbOff (${tokens.switchThumbOff}) = ${thumbRatio.toFixed(2)}:1 < 3.0:1`
        );
      }
    }

    expect(failures).toEqual([]);
  });

  it('verifies active-tab luminance separation across all 11 themes', () => {
    const failures: string[] = [];

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const tileVsSidebar = getContrastRatio(tokens.tonalTile, tokens.sidebarBg);
      const tileVsLow = getContrastRatio(tokens.tonalTile, tokens.tonalSurfaceLow);
      const highVsLow = getContrastRatio(tokens.tonalSurfaceHighest, tokens.tonalSurfaceLow);
      const highVsSidebar = getContrastRatio(tokens.tonalSurfaceHighest, tokens.sidebarBg);

      if (tileVsSidebar < 1.10) {
        failures.push(
          `${themeKey} tonalTile/sidebarBg = ${tileVsSidebar.toFixed(2)}:1 < 1.10:1`
        );
      }
      if (tileVsLow < 1.08) {
        failures.push(
          `${themeKey} tonalTile/tonalSurfaceLow = ${tileVsLow.toFixed(2)}:1 < 1.08:1`
        );
      }
      if (highVsLow < 1.20) {
        failures.push(
          `${themeKey} tonalSurfaceHighest/tonalSurfaceLow = ${highVsLow.toFixed(2)}:1 < 1.20:1`
        );
      }
      if (highVsSidebar < 1.18) {
        failures.push(
          `${themeKey} tonalSurfaceHighest/sidebarBg = ${highVsSidebar.toFixed(2)}:1 < 1.18:1`
        );
      }
    }

    expect(failures).toEqual([]);
  });

  it('verifies --aether-text-hibernated, --aether-text-protocol, --aether-warning-dot, and all 8 polarity-aware --aether-group-* colors pass WCAG across all 11 themes', () => {
    const failures: string[] = [];
    const groupColorKeys = [
      'blue',
      'purple',
      'emerald',
      'amber',
      'rose',
      'cyan',
      'orange',
      'slate',
    ] as const;

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const isHc = HIGH_CONTRAST_THEMES.has(themeKey);
      const minTextRatio = isHc ? 7.0 : 4.6;
      const minGroupRatio = isHc ? 4.5 : 3.0;

      // --aether-text-hibernated on sidebarBg, bg, surface, tonalSurfaceLow
      for (const surfaceKey of ['sidebarBg', 'bg', 'surface', 'tonalSurfaceLow'] as const) {
        const ratio = getContrastRatio(tokens.textHibernated, tokens[surfaceKey]);
        if (ratio < minTextRatio) {
          failures.push(
            `${themeKey} textHibernated (${tokens.textHibernated}) on ${surfaceKey} (${tokens[surfaceKey]}) = ${ratio.toFixed(2)}:1 < ${minTextRatio}:1`
          );
        }
      }

      // --aether-text-protocol on input, bg, surface, tonalTile
      for (const surfaceKey of ['input', 'bg', 'surface', 'tonalTile'] as const) {
        const ratio = getContrastRatio(tokens.textProtocol, tokens[surfaceKey]);
        if (ratio < minTextRatio) {
          failures.push(
            `${themeKey} textProtocol (${tokens.textProtocol}) on ${surfaceKey} (${tokens[surfaceKey]}) = ${ratio.toFixed(2)}:1 < ${minTextRatio}:1`
          );
        }
      }

      // --aether-warning-dot vivid amber non-text UI contrast on tonalTile, surface, bg, sidebarBg
      for (const surfaceKey of ['tonalTile', 'surface', 'bg', 'sidebarBg'] as const) {
        const ratio = getContrastRatio(tokens.warningDot, tokens[surfaceKey]);
        if (ratio < 3.0) {
          failures.push(
            `${themeKey} warningDot (${tokens.warningDot}) on ${surfaceKey} (${tokens[surfaceKey]}) = ${ratio.toFixed(2)}:1 < 3.0:1`
          );
        }
      }

      // All 8 polarity-aware --aether-group-* tokens on sidebarBg, tonalTile, bg, surface
      for (const groupKey of groupColorKeys) {
        const groupHex = tokens.groupColors[groupKey];
        for (const surfaceKey of ['sidebarBg', 'tonalTile', 'bg', 'surface'] as const) {
          const ratio = getContrastRatio(groupHex, tokens[surfaceKey]);
          if (ratio < minGroupRatio) {
            failures.push(
              `${themeKey} groupColors.${groupKey} (${groupHex}) on ${surfaceKey} (${tokens[surfaceKey]}) = ${ratio.toFixed(2)}:1 < ${minGroupRatio}:1`
            );
          }
        }
      }
    }

    expect(failures).toEqual([]);
  });

  it('verifies .aether-favicon-tone-0..7 pass >=4.5:1 AA (and HC overrides >=7.0:1 AAA) across all 11 themes', () => {
    const css =
      fs.readFileSync(INDEX_CSS_PATH, 'utf8') +
      '\n' +
      fs.readFileSync(FAVICONS_CSS_PATH, 'utf8');
    const failures: string[] = [];
    const baseSurfaces = [
      'tonalTile',
      'tonalSurfaceHighest',
      'surface',
      'elevated',
      'tonalSurfaceLow',
      'sidebarBg',
    ] as const;

    const hcLightOverride = parseCssBlockColors(css, '.high-contrast:not(.dark) .aether-favicon-badge');
    const hcDarkOverride = parseCssBlockColors(
      css,
      'html.aether-private-mode.high-contrast .aether-favicon-badge'
    );

    for (const themeKey of THEME_KEYS) {
      const tokens = designTokens.themes[themeKey];
      const isHc = HIGH_CONTRAST_THEMES.has(themeKey);

      if (isHc) {
        const badgeRule = tokens.isDark ? hcDarkOverride : hcLightOverride;
        const ratio = getContrastRatio(badgeRule.fg, badgeRule.bg);
        if (ratio < 7.0) {
          failures.push(
            `${themeKey} high-contrast .aether-favicon-badge (${badgeRule.fg} on ${badgeRule.bg}) = ${ratio.toFixed(2)}:1 < 7.0:1`
          );
        }
        continue;
      }

      const selectorPrefix =
        themeKey === 'paper'
          ? '.theme-paper '
          : tokens.isDark
            ? 'html.aether-private-mode '
            : '';

      for (let toneIdx = 0; toneIdx <= 7; toneIdx++) {
        const rule = parseFaviconToneRule(css, selectorPrefix, toneIdx);
        for (const baseKey of baseSurfaces) {
          const composited = compositeOver(rule.bg, tokens[baseKey]);
          const ratio = getContrastRatio(rule.fg, composited);
          if (ratio < 4.5) {
            failures.push(
              `${themeKey} .aether-favicon-tone-${toneIdx} (${rule.fg}) on ${baseKey} (${composited}) = ${ratio.toFixed(2)}:1 < 4.5:1`
            );
          }
        }
      }
    }

    expect(failures).toEqual([]);
  });
});
