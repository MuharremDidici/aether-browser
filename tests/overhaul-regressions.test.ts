import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { isSafeChromeImageSrc } from '../src/renderer/src/utils/format';
import { readSourceOrDir } from './sourceReadUtils';

const ROOT = resolve(__dirname, '..');
const COMPONENTS_DIR = join(ROOT, 'src', 'renderer', 'src', 'components');
const STORE_DIR = join(ROOT, 'src', 'renderer', 'src', 'store');

function collectTsFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir)) {
    const fullPath = join(dir, entry);
    const st = statSync(fullPath);
    if (st.isDirectory()) {
      results.push(...collectTsFiles(fullPath));
    } else if (entry.endsWith('.ts') || entry.endsWith('.tsx')) {
      results.push(fullPath);
    }
  }
  return results;
}

describe('Overhaul Regressions', () => {
  it('has zero inline Record<LanguageCode> or inline tr: translation maps under components/', () => {
    const files = collectTsFiles(COMPONENTS_DIR);
    expect(files.length).toBeGreaterThan(10);

    const violations: string[] = [];
    for (const file of files) {
      const content = readFileSync(file, 'utf8');
      if (/Record<\s*LanguageCode\b/.test(content) || /\btr:\s*['"]/.test(content)) {
        violations.push(file);
      }
    }

    expect(violations).toEqual([]);
  });

  it('wires PrivacySecuritySection filter list toggles and custom URLs through IPC instead of localStorage placebo', () => {
    const file = join(COMPONENTS_DIR, 'settings', 'PrivacySecuritySection.tsx');
    const content = readFileSync(file, 'utf8');

    expect(content).not.toContain('FILTER_LIST_PREFS_KEY');
    expect(content).not.toContain('CUSTOM_FILTER_URLS_KEY');
    expect(content).toContain('setFilterListEnabled');
    expect(content).toContain('addCustomFilterUrl');
    expect(content).toContain('removeCustomFilterUrl');
  });

  it('imports TabGroupContextMenu from its dedicated split module in HorizontalTabStrip and VerticalTabBar', () => {
    const titlebar = readFileSync(join(COMPONENTS_DIR, 'Titlebar.tsx'), 'utf8');
    const unifiedIslandBar = readFileSync(join(COMPONENTS_DIR, 'UnifiedIslandBar.tsx'), 'utf8');
    const horizontalTabStrip = readFileSync(join(COMPONENTS_DIR, 'chrome', 'HorizontalTabStrip.tsx'), 'utf8');
    const verticalTabBar = readFileSync(join(COMPONENTS_DIR, 'VerticalTabBar.tsx'), 'utf8');
    const groupMenu = readFileSync(join(COMPONENTS_DIR, 'TabGroupContextMenu.tsx'), 'utf8');
    const tabMenu = readFileSync(join(COMPONENTS_DIR, 'TabContextMenu.tsx'), 'utf8');

    expect(titlebar).toMatch(/from\s+['"]\.\/chrome\/HorizontalTabStrip['"]/);
    expect(unifiedIslandBar).toMatch(/from\s+['"]\.\/chrome\/HorizontalTabStrip['"]/);
    expect(horizontalTabStrip).toMatch(/from\s+['"]\.\.\/TabGroupContextMenu['"]/);
    expect(verticalTabBar).toMatch(/from\s+['"]\.\/TabGroupContextMenu['"]/);
    expect(titlebar).not.toMatch(/TabGroupContextMenu.*from\s+['"]\.\/TabContextMenu['"]/);
    expect(horizontalTabStrip).not.toMatch(/TabGroupContextMenu.*from\s+['"]\.\.\/TabContextMenu['"]/);
    expect(verticalTabBar).not.toMatch(/TabGroupContextMenu.*from\s+['"]\.\/TabContextMenu['"]/);
    expect(groupMenu).toContain('export const TabGroupContextMenu');
    expect(tabMenu).not.toContain('TabGroupContextMenu');
  });

  it('uses persistent cutouts without focus stealing on UpdateBanner and PermissionPromptBanner', () => {
    const updateBanner = readFileSync(join(COMPONENTS_DIR, 'UpdateBanner.tsx'), 'utf8');
    const permissionBanner = readFileSync(join(COMPONENTS_DIR, 'PermissionPromptBanner.tsx'), 'utf8');

    expect(updateBanner).toContain('data-aether-cutout-persistent="true"');
    expect(updateBanner).not.toContain('data-cutout-interactive="true"');
    expect(permissionBanner).toContain('data-aether-cutout-persistent="true"');
    expect(permissionBanner).not.toContain('data-cutout-interactive="true"');
  });

  it('allows only CHROME_CSP-compatible image schemes in isSafeChromeImageSrc', () => {
    expect(isSafeChromeImageSrc('data:image/png;base64,iVBORw0KGgo=')).toBe(true);
    expect(isSafeChromeImageSrc('  data:image/svg+xml;utf8,<svg></svg>  ')).toBe(true);
    expect(isSafeChromeImageSrc('blob:http://127.0.0.1:5173/abc-123')).toBe(true);
    expect(isSafeChromeImageSrc('aether://favicon/example.com')).toBe(true);
    expect(isSafeChromeImageSrc('/assets/icon.png')).toBe(true);

    expect(isSafeChromeImageSrc('https://example.com/favicon.ico')).toBe(false);
    expect(isSafeChromeImageSrc('http://example.com/favicon.ico')).toBe(false);
    expect(isSafeChromeImageSrc('javascript:alert(1)')).toBe(false);
    expect(isSafeChromeImageSrc('data:text/html,<script>alert(1)</script>')).toBe(false);
    expect(isSafeChromeImageSrc('')).toBe(false);
    expect(isSafeChromeImageSrc(null)).toBe(false);
    expect(isSafeChromeImageSrc(undefined)).toBe(false);
  });

  it('registers store push event listeners before initial bootstrap fetches and guards stale snapshots with epochs', () => {
    const tabsProviderSrc = readFileSync(join(STORE_DIR, 'providers', 'TabsProvider.tsx'), 'utf8');
    const appUpdateSrc = readFileSync(join(STORE_DIR, 'providers', 'AppUpdateProvider.tsx'), 'utf8');
    const tunnelSrc = readFileSync(join(STORE_DIR, 'providers', 'TunnelProvider.tsx'), 'utf8');

    // TabsProvider: api.on.* subscriptions appear before void bootstrap() inside useEffect
    const onTabsUpdatedIdx = tabsProviderSrc.indexOf('api.on.tabsUpdated(');
    const bootstrapCallIdx = tabsProviderSrc.indexOf('void bootstrap();');
    expect(onTabsUpdatedIdx).toBeGreaterThan(-1);
    expect(bootstrapCallIdx).toBeGreaterThan(onTabsUpdatedIdx);
    expect(tabsProviderSrc).toContain('bookmarksEpochRef');
    expect(tabsProviderSrc).toContain('secReqSeqRef');

    // AppUpdateProvider & TunnelProvider: push listeners registered before getState / getStatus
    const onAppUpdateIdx = appUpdateSrc.indexOf('api.on.appUpdateState(');
    const getAppUpdateMatch = /api\.updater\s*\.getState\(\)/.exec(appUpdateSrc);
    expect(onAppUpdateIdx).toBeGreaterThan(-1);
    expect(getAppUpdateMatch).not.toBeNull();
    expect(getAppUpdateMatch!.index).toBeGreaterThan(onAppUpdateIdx);
    expect(appUpdateSrc).toContain('updateEpochRef');

    const onTunnelStatusIdx = tunnelSrc.indexOf('api.on.tunnelStatusChanged(');
    const getTunnelStatusMatch = /api\.tunnel\s*\.getStatus\(\)/.exec(tunnelSrc);
    expect(onTunnelStatusIdx).toBeGreaterThan(-1);
    expect(getTunnelStatusMatch).not.toBeNull();
    expect(getTunnelStatusMatch!.index).toBeGreaterThan(onTunnelStatusIdx);
    expect(tunnelSrc).toContain('statusEpochRef');
  });

  it('never renders a full-viewport cutout scrim that blanks out the live WebView2 page behind popovers', () => {
    const appSrc = readFileSync(join(ROOT, 'src', 'renderer', 'src', 'App.tsx'), 'utf8');
    const cutoutSyncSrc = readFileSync(
      join(ROOT, 'src', 'renderer', 'src', 'shell', 'OverlayCutoutSync.tsx'),
      'utf8'
    );
    const cutoutsSrc = readSourceOrDir(
      join(ROOT, 'crates', 'aether-app', 'src', 'webview2_hooks', 'cutouts.rs')
    );

    expect(appSrc).not.toMatch(
      /<div[^>]*data-aether-cutout="true"[^>]*className="[^"]*fixed inset-0/
    );
    expect(appSrc).not.toMatch(
      /<div[^>]*className="[^"]*fixed inset-0[^"]*"[^>]*data-aether-cutout="true"/
    );
    expect(cutoutSyncSrc).toContain('vpRect.right - 4');
    expect(cutoutsSrc).toContain('is_full_viewport_cutout');
  });
});
