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
  applyThemeToDocument,
  getSavedAccentId,
  saveAccentId,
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

    expect(getSavedAccentId()).toBe('indigo');
    saveAccentId('emerald');
    expect(getSavedAccentId()).toBe('emerald');
  });

  it('applies dark, midnight, light, system, accent, and eco-reduced-motion classes to documentElement', () => {
    const classes = new Set<string>();
    const props = new Map<string, string>();
    Object.defineProperty(globalThis, 'document', {
      value: {
        documentElement: {
          classList: {
            add: (...cs: string[]) => cs.forEach((c) => classes.add(c)),
            remove: (...cs: string[]) => cs.forEach((c) => classes.delete(c)),
          },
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
    expect(props.get('--aether-accent')).toBe('#f43f5e');

    applyThemeToDocument('system', 'unknown-id', false);
    expect(classes.has('dark')).toBe(true);
    expect(props.get('--aether-accent')).toBe(ACCENT_PRESETS[0].hex);
  });
});
