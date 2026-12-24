import { afterEach, describe, expect, it } from 'vitest';
import {
  evaluateSafeMath,
  formatBytes,
  formatKB,
  formatMB,
  formatRelativeTime,
  formatSpeed,
  fuzzyMatch,
  getHostname,
  isInternalUrl,
} from '../src/renderer/src/utils/format';
import {
  ACCENT_PRESETS,
  THEME_DEFINITIONS,
  applyThemeToDocument,
  computeAccessibleAccentText,
  computeAccentHover,
  getContrastRatio,
  getContrastTextColor,
  getSavedAccentId,
  getSavedCustomAccentHex,
  isDarkTheme,
  normalizeHexColor,
  parseTimeMinutes,
  resolveScheduledTheme,
  resolveThemePolarity,
  saveAccentId,
  saveCustomAccentHex,
} from '../src/renderer/src/utils/theme';

describe('format.ts utilities', () => {
  it('formats byte, KB, MB, and speed sizes cleanly', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(-5)).toBe('0 B');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1024)).toBe('1.0 KB');
    expect(formatBytes(1024 * 1024 * 2.5)).toBe('2.5 MB');
    expect(formatMB(512)).toBe('512 MB');
    expect(formatMB(2048)).toBe('2.00 GB');
    expect(formatKB(2048)).toBe('2 MB');
    expect(formatSpeed(0)).toBe('0 B/s');
    expect(formatSpeed(2048)).toBe('2.0 KB/s');
  });

  it('formats relative timestamps and extracts hostnames', () => {
    const now = Date.now();
    expect(formatRelativeTime(now - 5_000)).toBe('Just now');
    expect(formatRelativeTime(now - 5 * 60_000)).toBe('5m ago');
    expect(formatRelativeTime(now - 3 * 3_600_000)).toBe('3h ago');

    expect(getHostname('https://sub.example.com/path?x=1')).toBe('sub.example.com');
    expect(getHostname('aether://settings')).toBe('aether://settings');
    expect(getHostname('')).toBe('');
    expect(isInternalUrl('aether://newtab')).toBe(true);
    expect(isInternalUrl('https://aether.dev')).toBe(false);
  });

  it('evaluates safe math expressions and rejects unsafe or invalid input', () => {
    expect(evaluateSafeMath('= (128 * 4) / 16')).toBe('32');
    expect(evaluateSafeMath('2 + 3 * 4')).toBe('14');
    expect(evaluateSafeMath('2 ^ 10')).toBe('1024');
    expect(evaluateSafeMath('-5 + 12.5')).toBe('7.5');
    expect(evaluateSafeMath('10 % 3')).toBe('1');
    expect(evaluateSafeMath('10 / 0')).toBeNull();
    expect(evaluateSafeMath('alert(1)')).toBeNull();
    expect(evaluateSafeMath('process.exit()')).toBeNull();
    expect(evaluateSafeMath('(2 + 3')).toBeNull();
    expect(evaluateSafeMath('')).toBeNull();
  });

  it('scores fuzzyMatch results in sensible priority order', () => {
    const exact = fuzzyMatch('github', 'github');
    const prefix = fuzzyMatch('git', 'github');
    const substr = fuzzyMatch('hub', 'github');
    const subseq = fuzzyMatch('ghb', 'github');
    const miss = fuzzyMatch('xyz', 'github');

    expect(exact).toBeGreaterThan(prefix);
    expect(prefix).toBeGreaterThan(substr);
    expect(substr).toBeGreaterThan(subseq);
    expect(subseq).toBeGreaterThan(0);
    expect(miss).toBe(0);
  });
});

describe('theme.ts utilities', () => {
  const origDocument = globalThis.document;
  const origWindow = globalThis.window;
  const origStorage = globalThis.localStorage;

  afterEach(() => {
    Object.defineProperty(globalThis, 'document', { value: origDocument, configurable: true });
    Object.defineProperty(globalThis, 'window', { value: origWindow, configurable: true });
    Object.defineProperty(globalThis, 'localStorage', { value: origStorage, configurable: true });
  });

  it('exports valid accent presets with hex/hover/soft tokens', () => {
    expect(ACCENT_PRESETS.length).toBeGreaterThanOrEqual(6);
    for (const preset of ACCENT_PRESETS) {
      expect(preset.hex).toMatch(/^#[0-9a-f]{6}$/i);
      expect(preset.hover).toMatch(/^#[0-9a-f]{6}$/i);
      expect(preset.soft).toContain('rgba(');
    }
  });

  it('persists and retrieves saved accent id with safe fallback', () => {
    const map = new Map<string, string>();
    Object.defineProperty(globalThis, 'localStorage', {
      value: {
        getItem: (k: string) => map.get(k) ?? null,
        setItem: (k: string, v: string) => map.set(k, v),
      },
      configurable: true,
    });

    expect(getSavedAccentId()).toBe('cobalt');
    saveAccentId('emerald');
    expect(getSavedAccentId()).toBe('emerald');
  });

  it('applies dark, midnight, light, system, accent, and eco-reduced-motion classes to documentElement', () => {
    const classes = new Set<string>();
    const props = new Map<string, string>();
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
    Object.defineProperty(globalThis, 'window', {
      value: {
        matchMedia: () => ({ matches: true }),
      },
      configurable: true,
    });

    applyThemeToDocument('midnight', 'cyan', true);
    expect(classes.has('dark')).toBe(true);
    expect(classes.has('theme-midnight')).toBe(true);
    expect(classes.has('eco-reduced-motion')).toBe(true);
    expect(props.get('--aether-accent')).toBe('#06b6d4');

    applyThemeToDocument('light', 'rose', false);
    expect(classes.has('dark')).toBe(false);
    expect(classes.has('theme-midnight')).toBe(false);
    expect(classes.has('eco-reduced-motion')).toBe(false);
    expect(props.get('--aether-accent')).toBe('#be123c');

    applyThemeToDocument('system', 'unknown-id', false);
    expect(classes.has('dark')).toBe(true);
    expect(props.get('--aether-accent')).toBe(ACCENT_PRESETS[0]!.hex);
  });

  it('supports all 8 themes, polarity resolution, custom hex accent, and WCAG AA contrast tokens', () => {
    expect(THEME_DEFINITIONS.map((t) => t.id)).toEqual([
      'dark',
      'light',
      'midnight',
      'nord',
      'rose-pine',
      'forest',
      'paper',
      'system',
    ]);

    expect(resolveThemePolarity('paper')).toBe('light');
    expect(resolveThemePolarity('light')).toBe('light');
    expect(resolveThemePolarity('nord')).toBe('dark');
    expect(resolveThemePolarity('rose-pine')).toBe('dark');
    expect(resolveThemePolarity('forest')).toBe('dark');
    expect(isDarkTheme('paper')).toBe(false);
    expect(isDarkTheme('forest')).toBe(true);

    expect(normalizeHexColor('abc')).toBe('#aabbcc');
    expect(normalizeHexColor(' #10B981 ')).toBe('#10b981');
    expect(normalizeHexColor('not-a-hex')).toBeNull();

    expect(getContrastTextColor('#f59e0b')).toBe('#0f172a');
    expect(getContrastTextColor('#6366f1')).toBe('#ffffff');
    expect(getContrastRatio('#0f172a', '#f59e0b')).toBeGreaterThanOrEqual(4.5);

    const accessibleAmberOnLight = computeAccessibleAccentText('#f59e0b', false, '#ffffff');
    expect(getContrastRatio(accessibleAmberOnLight, '#ffffff')).toBeGreaterThanOrEqual(4.5);

    const lightHover = computeAccentHover('#6366f1', false);
    const darkHover = computeAccentHover('#6366f1', true);
    expect(lightHover).not.toBe(darkHover);

    const classes = new Set<string>();
    const props = new Map<string, string>();
    const attrs = new Map<string, string>();
    const map = new Map<string, string>();
    Object.defineProperty(globalThis, 'localStorage', {
      value: {
        getItem: (k: string) => map.get(k) ?? null,
        setItem: (k: string, v: string) => map.set(k, v),
        removeItem: (k: string) => map.delete(k),
      },
      configurable: true,
    });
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

    saveCustomAccentHex('#ff6b00');
    expect(getSavedCustomAccentHex()).toBe('#ff6b00');

    applyThemeToDocument('nord', 'custom', false, '#22d3ee');
    expect(classes.has('dark')).toBe(true);
    expect(classes.has('theme-nord')).toBe(true);
    expect(props.get('--aether-accent')).toBe('#22d3ee');
    expect(props.get('--aether-accent-rgb')).toBe('34 211 238');
    expect(props.get('--aether-accent-fg')).toBe('#0f172a');
    expect(props.get('--aether-ambient')).toContain('34, 211, 238');

    applyThemeToDocument('paper', 'amber', false);
    expect(classes.has('dark')).toBe(false);
    expect(classes.has('theme-paper')).toBe(true);
    expect(classes.has('high-contrast')).toBe(false);
    expect(props.get('--aether-accent-fg')).toBe('#ffffff');
    expect(getContrastRatio(props.get('--aether-accent-text') ?? '#000000', '#fdfaf3')).toBeGreaterThanOrEqual(4.5);
  });

  it('toggles .high-contrast and enforces WCAG AAA (>=7:1) accent text contrast', () => {
    const classes = new Set<string>();
    const props = new Map<string, string>();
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

    applyThemeToDocument('light', 'amber', false, undefined, true);
    expect(classes.has('dark')).toBe(false);
    expect(classes.has('high-contrast')).toBe(true);
    expect(getContrastRatio(props.get('--aether-accent-text') ?? '#000000', '#ffffff')).toBeGreaterThanOrEqual(7.0);

    applyThemeToDocument('dark', 'indigo', false, undefined, true);
    expect(classes.has('dark')).toBe(true);
    expect(classes.has('high-contrast')).toBe(true);
    expect(getContrastRatio(props.get('--aether-accent-text') ?? '#ffffff', '#050508')).toBeGreaterThanOrEqual(7.0);

    applyThemeToDocument('dark', 'indigo', false, undefined, false);
    expect(classes.has('high-contrast')).toBe(false);

    for (const preset of ACCENT_PRESETS) {
      const lightText = computeAccessibleAccentText(preset.hex, false, '#ffffff', 7.0);
      expect(getContrastRatio(lightText, '#ffffff')).toBeGreaterThanOrEqual(7.0);
      const darkText = computeAccessibleAccentText(preset.hex, true, '#050508', 7.0);
      expect(getContrastRatio(darkText, '#050508')).toBeGreaterThanOrEqual(7.0);
    }
  });

  it('parses HH:MM times and resolves scheduled day/night themes across boundaries and overnight wrap', () => {
    expect(parseTimeMinutes('00:00')).toBe(0);
    expect(parseTimeMinutes('07:30')).toBe(450);
    expect(parseTimeMinutes('20:00')).toBe(1200);
    expect(parseTimeMinutes('23:59')).toBe(1439);
    expect(parseTimeMinutes('24:00')).toBe(-1);
    expect(parseTimeMinutes('12:60')).toBe(-1);
    expect(parseTimeMinutes('invalid')).toBe(-1);

    const makeTime = (h: number, m: number) => new Date(2026, 0, 1, h, m, 0);

    // Disabled schedule always returns settings.theme
    expect(
      resolveScheduledTheme(
        {
          theme: 'rose-pine',
          themeScheduleEnabled: false,
          themeScheduleLightStart: '07:00',
          themeScheduleDarkStart: '20:00',
          themeScheduleLightTheme: 'paper',
          themeScheduleDarkTheme: 'nord',
        },
        makeTime(12, 0)
      )
    ).toBe('rose-pine');

    // Normal daytime schedule (07:00 - 20:00)
    const normalSchedule = {
      theme: 'dark' as const,
      themeScheduleEnabled: true,
      themeScheduleLightStart: '07:00',
      themeScheduleDarkStart: '20:00',
      themeScheduleLightTheme: 'paper' as const,
      themeScheduleDarkTheme: 'nord' as const,
    };
    expect(resolveScheduledTheme(normalSchedule, makeTime(6, 59))).toBe('nord');
    expect(resolveScheduledTheme(normalSchedule, makeTime(7, 0))).toBe('paper');
    expect(resolveScheduledTheme(normalSchedule, makeTime(13, 30))).toBe('paper');
    expect(resolveScheduledTheme(normalSchedule, makeTime(19, 59))).toBe('paper');
    expect(resolveScheduledTheme(normalSchedule, makeTime(20, 0))).toBe('nord');
    expect(resolveScheduledTheme(normalSchedule, makeTime(23, 30))).toBe('nord');
    expect(resolveScheduledTheme(normalSchedule, makeTime(2, 15))).toBe('nord');

    // Overnight wrap-around schedule (22:00 - 06:00 daytime)
    const overnightSchedule = {
      theme: 'dark' as const,
      themeScheduleEnabled: true,
      themeScheduleLightStart: '22:00',
      themeScheduleDarkStart: '06:00',
      themeScheduleLightTheme: 'light' as const,
      themeScheduleDarkTheme: 'forest' as const,
    };
    expect(resolveScheduledTheme(overnightSchedule, makeTime(21, 59))).toBe('forest');
    expect(resolveScheduledTheme(overnightSchedule, makeTime(22, 0))).toBe('light');
    expect(resolveScheduledTheme(overnightSchedule, makeTime(23, 45))).toBe('light');
    expect(resolveScheduledTheme(overnightSchedule, makeTime(0, 0))).toBe('light');
    expect(resolveScheduledTheme(overnightSchedule, makeTime(5, 59))).toBe('light');
    expect(resolveScheduledTheme(overnightSchedule, makeTime(6, 0))).toBe('forest');
    expect(resolveScheduledTheme(overnightSchedule, makeTime(12, 0))).toBe('forest');
  });
});
