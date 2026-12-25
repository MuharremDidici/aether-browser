// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_NTP_BACKDROP, DEFAULT_SETTINGS } from '@shared/constants';
import { getSavedAccentId, shouldReduceMotionForEco } from '../src/renderer/src/utils/theme';

const RENDERER_SRC = path.resolve(__dirname, '../src/renderer/src');

function collectSourceFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectSourceFiles(full));
    } else if (entry.isFile() && /\.(ts|tsx|css)$/.test(entry.name)) {
      results.push(full);
    }
  }
  return results;
}

function stripBlockComments(text: string): string {
  return text.replace(/\/\*[\s\S]*?\*\//g, '');
}

describe('v3.1 Quiet Native Craft & 120Hz Anti-AI-Slop Guardrail (P2-3)', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    window.localStorage.clear();
  });

  it('keeps zero transition-all, transition-[width], active backdrop-filter: blur, and ambient-newtab across src/renderer/src', () => {
    const files = collectSourceFiles(RENDERER_SRC);
    expect(files.length).toBeGreaterThan(40);

    const transitionAllHits: string[] = [];
    const transitionWidthHits: string[] = [];
    const backdropBlurHits: string[] = [];
    const ambientNewtabHits: string[] = [];
    const sparklesUsages: Array<{ file: string; count: number }> = [];

    for (const file of files) {
      const rel = path.relative(RENDERER_SRC, file).replace(/\\/g, '/');
      const raw = fs.readFileSync(file, 'utf8');
      const code = stripBlockComments(raw);

      if (/\btransition-all\b/.test(code) || /transition\s*:\s*all\b/.test(code)) {
        transitionAllHits.push(rel);
      }
      if (/transition-\[width\]/.test(code)) {
        transitionWidthHits.push(rel);
      }
      if (/backdrop-filter\s*:\s*blur\(/i.test(code)) {
        backdropBlurHits.push(rel);
      }
      if (/ambient-newtab/.test(code)) {
        ambientNewtabHits.push(rel);
      }

      const sparklesMatches = raw.match(/<Sparkles\b/g);
      if (sparklesMatches && sparklesMatches.length > 0) {
        sparklesUsages.push({ file: rel, count: sparklesMatches.length });
      }
    }

    expect(transitionAllHits).toEqual([]);
    expect(transitionWidthHits).toEqual([]);
    expect(backdropBlurHits).toEqual([]);
    expect(ambientNewtabHits).toEqual([]);

    const totalSparkles = sparklesUsages.reduce((sum, entry) => sum + entry.count, 0);
    expect(totalSparkles).toBeLessThanOrEqual(2);
    for (const usage of sparklesUsages) {
      expect(usage.file).toBe('components/panels/AiAssistantPanel.tsx');
    }
  });

  it('preserves 120Hz motion in standard eco mode and only disables it in ultra-eco or reduced-motion', () => {
    vi.spyOn(window, 'matchMedia').mockImplementation((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false,
    }));

    expect(shouldReduceMotionForEco('off')).toBe(false);
    expect(shouldReduceMotionForEco('balanced')).toBe(false);
    expect(shouldReduceMotionForEco('eco')).toBe(false);
    expect(shouldReduceMotionForEco('ultra-eco')).toBe(true);
  });

  it('defaults accent to cobalt and New Tab backdrop to minimal', () => {
    window.localStorage.removeItem('aether.accent');
    expect(DEFAULT_SETTINGS.accentId).toBe('cobalt');
    expect(getSavedAccentId()).toBe('cobalt');
    expect(DEFAULT_NTP_BACKDROP).toBe('minimal');
    expect('showRecent' in DEFAULT_SETTINGS.ntpWidgets).toBe(false);
  });
});
