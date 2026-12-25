import { execSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { beforeAll, describe, expect, it } from 'vitest';

const REPO_ROOT = path.resolve(__dirname, '..');
const RENDERER_DIR = path.join(REPO_ROOT, 'src/renderer');
const RENDERER_SRC_DIR = path.join(REPO_ROOT, 'src/renderer/src');
const SHARED_DIR = path.join(REPO_ROOT, 'src/shared');
const OUT_RENDERER_INDEX = path.join(REPO_ROOT, 'out/renderer/index.html');
const OUT_ASSETS_DIR = path.join(REPO_ROOT, 'out/renderer/assets');

function latestMtimeMs(targetPath: string): number {
  if (!fs.existsSync(targetPath)) return 0;
  const stat = fs.statSync(targetPath);
  if (stat.isFile()) return stat.mtimeMs;
  let latest = stat.mtimeMs;
  for (const entry of fs.readdirSync(targetPath, { withFileTypes: true })) {
    const childMtime = latestMtimeMs(path.join(targetPath, entry.name));
    if (childMtime > latest) latest = childMtime;
  }
  return latest;
}

function rendererBundleIsStale(): boolean {
  if (!fs.existsSync(OUT_RENDERER_INDEX) || !fs.existsSync(OUT_ASSETS_DIR)) {
    return true;
  }
  const assets = fs.readdirSync(OUT_ASSETS_DIR);
  if (!assets.some((f) => f.endsWith('.css')) || !assets.some((f) => f.endsWith('.js'))) {
    return true;
  }
  const outMtime = Math.min(
    fs.statSync(OUT_RENDERER_INDEX).mtimeMs,
    ...assets.map((f) => fs.statSync(path.join(OUT_ASSETS_DIR, f)).mtimeMs)
  );
  const srcMtime = Math.max(
    latestMtimeMs(RENDERER_DIR),
    latestMtimeMs(SHARED_DIR),
    latestMtimeMs(path.join(REPO_ROOT, 'vite.config.ts'))
  );
  return srcMtime > outMtime;
}

function listFiles(dir: string, exts: string[]): string[] {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...listFiles(full, exts));
    } else if (entry.isFile() && exts.some((e) => entry.name.endsWith(e))) {
      files.push(full);
    }
  }
  return files;
}

const RUN_BUILD_AUDIT = process.env.AETHER_BUILD_AUDIT === '1';

describe('Wave 3 Build Audit: Compiled CSS & Production Bundle', () => {
  beforeAll(() => {
    if (RUN_BUILD_AUDIT && rendererBundleIsStale()) {
      execSync('pnpm run build:renderer', {
        cwd: REPO_ROOT,
        stdio: 'pipe',
        env: { ...process.env, NODE_ENV: 'production' },
      });
    }
  }, 60_000);

  it('contains zero dropped or invalid Tailwind utility classes across src/renderer/src', () => {
    const bannedPatterns: Array<{ name: string; pattern: RegExp }> = [
      { name: 'border-current/<opacity>', pattern: /\bborder-current\/\d+/ },
      { name: 'bg-current/<opacity>', pattern: /\bbg-current\/\d+/ },
      { name: 'bg-violet-600/12', pattern: /\bbg-violet-600\/12\b/ },
      { name: 'w-13 (non-existent spacing)', pattern: /\bw-13\b/ },
      { name: 'h-4.5 (non-existent Tailwind v3 spacing)', pattern: /\bh-4\.5\b/ },
      { name: 'bg-accent-soft/30', pattern: /\bbg-accent-soft\/30\b/ },
      { name: 'border-chrome/80', pattern: /\bborder-chrome\/80\b/ },
      {
        name: 'border-[var(--aether-border-strong)]/45',
        pattern: /border-\[var\(--aether-border-strong\)\]\/45/,
      },
      {
        name: 'tailwind v3 dropped var() opacity',
        pattern: /\[var\(--[^)]+\)\]\/\d+/,
      },
      {
        name: 'invalid rgba(var(--aether-surface-rgb), ...)',
        pattern: /rgba\(\s*var\(--aether-surface-rgb\)\s*,/,
      },
      {
        name: 'transition-all (banned non-compositor transition)',
        pattern: /\btransition-all\b/,
      },
      {
        name: 'transition-[width] (banned layout-thrashing width transition)',
        pattern: /\btransition-\[(?:max-)?width\]/,
      },
      {
        name: 'sub-11px text-[10px]/text-[10.5px] font size',
        pattern: /\btext-\[10(?:\.5)?px\]/,
      },
      {
        name: 'raw var(--aether-tonal-tile,var(--aether-tonal-surface-lowest)) fallback',
        pattern: /var\(--aether-tonal-tile,\s*var\(--aether-tonal-surface-lowest\)\)/,
      },
    ];

    const files = listFiles(RENDERER_SRC_DIR, ['.ts', '.tsx', '.css']);
    expect(files.length).toBeGreaterThan(20);

    const violations: Array<{ file: string; rule: string }> = [];
    for (const file of files) {
      const rel = path.relative(REPO_ROOT, file).replace(/\\/g, '/');
      const content = fs.readFileSync(file, 'utf8');
      for (const { name, pattern } of bannedPatterns) {
        if (pattern.test(content)) {
          violations.push({ file: rel, rule: name });
        }
      }
    }

    expect(violations).toEqual([]);
  });

  it.skipIf(!RUN_BUILD_AUDIT)(
    'verifies compiled out/renderer/assets/*.css contains core design tokens & opacity-only aether-pop-in',
    () => {
    expect(fs.existsSync(OUT_ASSETS_DIR)).toBe(true);
    const cssFiles = fs.readdirSync(OUT_ASSETS_DIR).filter((f) => f.endsWith('.css'));
    expect(cssFiles.length).toBeGreaterThanOrEqual(1);

    const css = cssFiles
      .map((f) => fs.readFileSync(path.join(OUT_ASSETS_DIR, f), 'utf8'))
      .join('\n');

    expect(css.length).toBeGreaterThan(10_000);
    expect(css).toContain('.aether-btn-primary');
    expect(css).toContain('.aether-pop-in');
    expect(css).toContain('.surface-popover');
    expect(css).toContain('.tab-active-connected');
    expect(css).toContain('--aether-bg');
    expect(css).toContain('--aether-surface');
    expect(css).toContain('--aether-danger-border');
    expect(css).toContain('--reader-bg');

    // .aether-pop-in animation must remain opacity-only (no transform shifting Win32 cutouts)
    const keyframeMatch = css.match(/@keyframes\s+aetherPopIn\s*\{[\s\S]*?\}\s*\}/);
    if (keyframeMatch) {
      expect(keyframeMatch[0]).not.toContain('transform');
    }
    const popInRuleMatch = css.match(/\.aether-pop-in\s*\{[^}]*\}/);
    expect(popInRuleMatch?.[0]).toBeTruthy();
    expect(popInRuleMatch?.[0]).not.toContain('transform');

    // WCP-03 / DES-07: Tailwind accent text utilities use WCAG contrast-adjusted --aether-accent-text-rgb with <alpha-value>
    expect(css).toMatch(
      /\.text-accent\{--tw-text-opacity:\s*1;color:rgb\(var\(--aether-accent-text-rgb\)\s*\/\s*var\(--tw-text-opacity,\s*1\)\)\}/
    );
    expect(css).toMatch(
      /\.hover\\:text-accent:hover\{--tw-text-opacity:\s*1;color:rgb\(var\(--aether-accent-text-rgb\)\s*\/\s*var\(--tw-text-opacity,\s*1\)\)\}/
    );
    expect(css).toMatch(
      /\.group:hover \.group-hover\\:text-accent\{--tw-text-opacity:\s*1;color:rgb\(var\(--aether-accent-text-rgb\)\s*\/\s*var\(--tw-text-opacity,\s*1\)\)\}/
    );
    expect(css.match(/\.border-chrome\{border-color:var\(--aether-border\)\}/g)).toHaveLength(1);

    // WCP-04: button/input/select avoid implicit `all` transitions and glass disables blur in eco/reduced-motion
    expect(css).not.toMatch(/button,\s*input,\s*select\s*\{[^}]*transition/);
    expect(css).toMatch(/\.btn-ghost\{[^}]*transition:background-color /);
    expect(css).toContain('.eco-reduced-motion .aether-glass');
    expect(css).toContain('.eco-reduced-motion .aether-glass-popover');
    expect(css).toContain('.eco-reduced-motion .aether-glass-capsule');
    expect(css).toContain('.high-contrast .aether-glass');

    // Wave 2/3 CSS audit: bundle is fresh and zero-blur floating popovers/capsules never invoke backdrop-filter: blur()
    expect(rendererBundleIsStale()).toBe(false);
    const glassPopoverRule = css.match(/\.aether-glass-popover\{[^}]+\}/)?.[0] ?? '';
    const glassCapsuleRule = css.match(/\.aether-glass-capsule\{[^}]+\}/)?.[0] ?? '';
    expect(glassPopoverRule).toBeTruthy();
    expect(glassCapsuleRule).toBeTruthy();
    expect(glassPopoverRule).not.toMatch(/backdrop-filter:\s*blur/i);
    expect(glassCapsuleRule).not.toMatch(/backdrop-filter:\s*blur/i);

    // Eco & OS prefers-reduced-motion suppress .animate-spin and .animate-pulse
    expect(css).toMatch(
      /\.eco-reduced-motion\s+\.aether-pop-in[\s\S]*?\.eco-reduced-motion\s+\.animate-spin[\s\S]*?\.eco-reduced-motion\s+\.animate-pulse\{animation:\s*none\s*!important\}/
    );
    const prmBlock =
      css.match(/@media\s*\(prefers-reduced-motion:\s*reduce\)\{[\s\S]*?\}\s*\}/)?.[0] ?? '';
    expect(prmBlock).toContain('.animate-spin');
    expect(prmBlock).toContain('.animate-pulse');
    expect(prmBlock).toMatch(/\.aether-glass,[\s\S]*?\.aether-glass-popover,[\s\S]*?\.aether-glass-capsule[\s\S]*?backdrop-filter:\s*none\s*!important/);

    // Wave 2 design-system layer & semantic z-index token guarantees
    const indexCss = fs.readFileSync(path.join(RENDERER_SRC_DIR, 'index.css'), 'utf8');
    const layerStart = indexCss.indexOf('@layer components');
    expect(layerStart).toBeGreaterThanOrEqual(0);
    const layerSlice = indexCss.slice(layerStart);
    expect(layerSlice).toContain('.aether-glass');
    expect(layerSlice).toContain('.surface-popover');
    for (const zToken of ['--z-popover', '--z-modal', '--z-omnibox', '--z-toast']) {
      expect(css, `compiled CSS missing ${zToken}`).toContain(zToken);
    }
  });

  it.skipIf(!RUN_BUILD_AUDIT)(
    'verifies production JS bundle excludes previewFallback mock completely',
    () => {
    expect(fs.existsSync(OUT_ASSETS_DIR)).toBe(true);
    const jsFiles = fs.readdirSync(OUT_ASSETS_DIR).filter((f) => f.endsWith('.js'));
    expect(jsFiles.length).toBeGreaterThan(5);

    for (const file of jsFiles) {
      const code = fs.readFileSync(path.join(OUT_ASSETS_DIR, file), 'utf8');
      expect(code, `${file} must not bundle previewFallback`).not.toContain(
        'createPreviewFallbackAPI'
      );
      expect(code, `${file} must not bundle previewFallback mock data`).not.toContain(
        'previewFallback'
      );
    }
  });
});
