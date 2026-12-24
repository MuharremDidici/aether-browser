import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  APP_NAME,
  APP_VERSION,
  BANG_DEFINITIONS,
  DANGEROUS_DOWNLOAD_EXTENSIONS,
  DEFAULT_NTP_WIDGETS,
  DEFAULT_RESOURCE_LIMITER,
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_SIDEBAR_APPS,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
  INTERNAL_NEW_TAB_URL,
  INTERNAL_PROTOCOL,
  KEYBOARD_SHORTCUTS,
  MAX_ZOOM_FACTOR,
  MIN_ZOOM_FACTOR,
  SEARCH_ENGINES,
  TAB_GROUP_COLORS,
} from '../src/shared/constants';
import { IPC_EVENTS, IPC_INVOKE } from '../src/shared/ipc';

describe('Shared v2 Constants & Rust Model Parity', () => {
  it('defines Aether Browser v4.5.1 identity constants', () => {
    expect(APP_NAME).toBe('Aether Browser');
    expect(APP_VERSION).toBe('4.5.1');
    expect(INTERNAL_NEW_TAB_URL).toBe('aether://newtab');
    expect(INTERNAL_PROTOCOL).toBe('aether:');
    expect(MIN_ZOOM_FACTOR).toBeLessThan(1.0);
    expect(MAX_ZOOM_FACTOR).toBeGreaterThan(1.0);
  });

  it('enables strong privacy defaults matching Rust ShieldConfig::default()', () => {
    expect(DEFAULT_SHIELD_CONFIG.enabled).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.antiFingerprint).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockAds).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockTrackers).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockCryptominers).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockMalware).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.httpsOnly).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockAnnoyances).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockCookieBanners).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.safeBrowsing).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.blockPopups).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.dohEnabled).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.dohProvider).toBe('cloudflare');
    expect(DEFAULT_SHIELD_CONFIG.forgetfulDomains).toEqual([]);
    expect(DEFAULT_SHIELD_CONFIG.siteOverrides).toEqual({});
  });

  it('provides 4 isolated default container workspaces matching Rust models.rs', () => {
    expect(DEFAULT_WORKSPACES).toHaveLength(4);
    expect(DEFAULT_WORKSPACES.map((w) => w.partition)).toEqual([
      'persist:personal',
      'persist:work',
      'persist:research',
      'private:ephemeral',
    ]);
    expect(DEFAULT_WORKSPACES.filter((w) => w.isPrivate)).toHaveLength(1);
    expect(DEFAULT_WORKSPACES[3]!.isPrivate).toBe(true);
  });

  it('defines all 4 EcoMode presets with valid suspension and memory trim policies', () => {
    expect(Object.keys(ECO_MODE_PRESETS)).toEqual([
      'performance',
      'balanced',
      'eco',
      'ultra-eco',
    ]);
    expect(ECO_MODE_PRESETS.performance.hibernateAfterMinutes).toBe(0);
    expect(ECO_MODE_PRESETS.balanced.trySuspendDelaySecs).toBe(30);
    expect(ECO_MODE_PRESETS.eco.trySuspendDelaySecs).toBe(10);
    expect(ECO_MODE_PRESETS.eco.memoryUsageTargetLow).toBe(true);
    expect(ECO_MODE_PRESETS['ultra-eco'].backgroundFrameRate).toBe(1);
    expect(ECO_MODE_PRESETS['ultra-eco'].blockHeavyMedia).toBe(true);
  });

  it('defines sensible ResourceLimiter, SidebarApps, NTP Widgets and BrowserSettings defaults', () => {
    expect(DEFAULT_RESOURCE_LIMITER.cpuLimitEnabled).toBe(false);
    expect(DEFAULT_RESOURCE_LIMITER.cpuLimitPercent).toBe(100);
    expect(DEFAULT_RESOURCE_LIMITER.ramLimitMb).toBe(4096);
    expect(DEFAULT_SIDEBAR_APPS.length).toBeGreaterThanOrEqual(4);
    expect(DEFAULT_NTP_WIDGETS.showClock).toBe(true);
    expect(DEFAULT_NTP_WIDGETS.showEcoStats).toBe(true);
    expect(DEFAULT_NTP_WIDGETS.showShieldStats).toBe(true);
    expect(DEFAULT_NTP_WIDGETS.showSpeedDial).toBe(true);
    expect(DEFAULT_SETTINGS.autoTabIslands).toBe(true);
    expect(DEFAULT_SETTINGS.aiProvider).toBe('ollama');
    expect(DEFAULT_SETTINGS.userAgentPreset).toBe('default');
    expect(DEFAULT_SETTINGS.highContrast).toBe(false);
    expect(DEFAULT_SETTINGS.themeScheduleEnabled).toBe(false);
    expect(DEFAULT_SETTINGS.themeScheduleLightStart).toBe('07:00');
    expect(DEFAULT_SETTINGS.themeScheduleDarkStart).toBe('20:00');
    expect(DEFAULT_SETTINGS.themeScheduleLightTheme).toBe('light');
    expect(DEFAULT_SETTINGS.themeScheduleDarkTheme).toBe('dark');
    expect(DEFAULT_SETTINGS.strictUpdateSignature).toBe(true);
  });

  it('includes valid search engines, bangs, shortcuts, group colors, and dangerous extensions', () => {
    for (const se of SEARCH_ENGINES) {
      expect(se.searchUrl).toContain('{query}');
    }
    for (const b of BANG_DEFINITIONS) {
      expect(b.bang.startsWith('!')).toBe(true);
      expect(b.urlTemplate).toContain('{query}');
    }
    expect(Object.keys(TAB_GROUP_COLORS)).toHaveLength(8);
    expect(KEYBOARD_SHORTCUTS.length).toBeGreaterThanOrEqual(20);
    expect(DANGEROUS_DOWNLOAD_EXTENSIONS.has('.exe')).toBe(true);
    expect(DANGEROUS_DOWNLOAD_EXTENSIONS.has('.ps1')).toBe(true);
  });

  it('keeps KEYBOARD_SHORTCUTS aligned with actual App.tsx & WebView2 accelerators', () => {
    const byId = new Map(KEYBOARD_SHORTCUTS.map((s) => [s.id, s.accelerator]));
    expect(byId.size).toBe(KEYBOARD_SHORTCUTS.length);
    const accelerators = KEYBOARD_SHORTCUTS.map((s) => s.accelerator);
    expect(new Set(accelerators).size).toBe(accelerators.length);

    expect(byId.get('tab.hibernateAll')).toBe('Ctrl+Shift+E');
    expect(byId.get('tab.visual-switcher')).toBe('Ctrl+Shift+Y');
    expect(byId.get('tab.search')).toBe('Ctrl+Shift+A');
    expect(byId.get('view.sidebar')).toBe('Ctrl+B');
    expect(byId.get('view.bookmarksBar')).toBe('Ctrl+Shift+B');
    expect(byId.get('ui.toggle-zen-mode')).toBe('Alt+Z');
    expect(byId.get('nav.copy-clean-url')).toBe('Ctrl+Shift+C');
    expect(byId.get('tools.screenshot')).toBe('Ctrl+Shift+S');
    expect(byId.get('privacy.shieldPanel')).toBe('Ctrl+Shift+U');
  });
});

describe('IPC Channel Registry', () => {
  it('registers all required Wave 1/2 invoke channels without duplicates', () => {
    const values = Object.values(IPC_INVOKE);
    const unique = new Set(values);
    expect(unique.size).toBe(values.length);

    const requiredChannels = [
      'workspace:update',
      'perf:update-limiter',
      'perf:trim-memory',
      'perf:kill-tab',
      'security:set-site-override',
      'security:panic-burn',
      'importer:detect',
      'importer:run',
      'media:list',
      'media:control',
      'screenshot:capture',
      'vault:totp',
      'vault:health',
      'vault:generate-password',
      'ai:chat',
      'ai:summarize-tab',
      'session:restore-crash',
      'boosts:save',
      'tabs:close-to-right',
      'privacy:clear-browsing-data',
      'window:set-overlay-cutouts',
      'dialog:pick-folder',
      'security:toggle-forgetful-domain',
      'security:respond-permission-prompt',
      'updater:get-state',
      'updater:check',
      'updater:download',
      'updater:install-and-restart',
      'downloads:delete',
      'history:delete-domain',
      'history:delete-batch',
      'vault:change-master-password',
    ];
    for (const ch of requiredChannels) {
      expect(unique.has(ch as (typeof values)[number])).toBe(true);
    }
  });

  it('registers all push event channels uniquely with event: prefix', () => {
    const values = Object.values(IPC_EVENTS);
    expect(new Set(values).size).toBe(values.length);
    expect(IPC_EVENTS.DISMISS_OVERLAYS).toBe('event:dismiss-overlays');
    expect(IPC_EVENTS.PERMISSION_PROMPT).toBe('event:permission-prompt');
    expect(IPC_EVENTS.APP_UPDATE_STATE).toBe('event:app-update-state');
    expect(DEFAULT_SETTINGS.autoCheckUpdates).toBe(true);
    for (const ev of values) {
      expect(ev.startsWith('event:')).toBe(true);
    }
  });
});

describe('Installer Data Preservation', () => {
  it('preserves user profile, bookmarks, vault, and settings across installs and upgrades', () => {
    const issPath = path.resolve(__dirname, '../installer/aether-setup.iss');
    const iss = fs.readFileSync(issPath, 'utf8');

    expect(iss).toContain(`#define AppVersion "${APP_VERSION}"`);
    expect(iss).toContain('UsePreviousAppDir=yes');
    expect(iss).toContain('UsePreviousPrivileges=yes');
    expect(iss).toContain('UsePreviousTasks=yes');
    expect(iss).toContain('UsePreviousLanguage=yes');
    expect(iss).toContain('runasoriginaluser');
    expect(iss).toContain('PrepareToInstall');

    // Must never delete %APPDATA%\AetherBrowser user data on install or uninstall
    expect(iss).not.toMatch(/\{userappdata\}\\AetherBrowser/i);
    expect(iss).not.toMatch(/\{localappdata\}\\AetherBrowser/i);
    expect(iss).not.toContain('[InstallDelete]');
  });
});
