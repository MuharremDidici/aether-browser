import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { Tab } from '../src/shared/types';
import {
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  SettingsContext,
  TunnelContext,
  type SettingsContextValue,
} from '../src/renderer/src/store/contexts';
import {
  BrowserProvider,
  OverlayContext,
  TabsCoreContext,
  type OverlayContextValue,
  type TabsCoreContextValue,
} from '../src/renderer/src/store/useBrowserStore';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { I18nProvider } from '../src/renderer/src/i18n';
import { TRANSLATIONS } from '../src/renderer/src/i18n/translations';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { validateBookmarkUrl } from '../src/renderer/src/components/BookmarksBar';
import { ModalShell } from '../src/renderer/src/components/ModalShell';
import { SplitViewBar } from '../src/renderer/src/components/SplitViewBar';
import { renderWorkspaceIcon } from '../src/renderer/src/components/chrome/ToolbarPrimitives';
import { SafeMarkdownPreview } from '../src/renderer/src/components/panels/SafeMarkdownPreview';
import { GlassDrawer } from '../src/renderer/src/components/GlassDrawer';
import { NtpTelemetryBar } from '../src/renderer/src/components/pages/newtab/NtpTelemetryBar';
import { QuickDialGrid } from '../src/renderer/src/components/pages/newtab/QuickDialGrid';
import { validateCustomWallpaperUrl } from '../src/renderer/src/components/pages/newtab/ntpTypes';
import { VaultEntryCard } from '../src/renderer/src/components/vault/VaultEntryCard';
import { VaultUnlockScreen } from '../src/renderer/src/components/vault/VaultUnlockScreen';

const ROOT = path.resolve(__dirname, '..');

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: () => {},
    toggleSidebarPanel: () => {},
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: () => {},
    glassDrawerOpen: false,
    setGlassDrawerOpen: () => {},
    activePopover: 'none',
    setActivePopover: () => {},
    focusOmnibox: () => {},
    commandPaletteOpen: false,
    setCommandPaletteOpen: () => {},
    findBarOpen: false,
    setFindBarOpen: () => {},
    clearDataModalOpen: false,
    setClearDataModalOpen: () => {},
    zenMode: false,
    setZenMode: () => {},
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: () => {},
    qrModalOpen: false,
    setQrModalOpen: () => {},
    regionCaptureOpen: false,
    setRegionCaptureOpen: () => {},
    lastScreenshot: null,
    setLastScreenshot: () => {},
    readerContent: null,
    setReaderContent: () => {},
    tabContextMenu: null,
    setTabContextMenu: () => {},
    hasOverlay: false,
    passwordPrompt: null,
    setPasswordPrompt: () => {},
    autofillState: null,
    setAutofillState: () => {},
    closeAllOverlays: () => {},
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: () => {},
    ...overrides,
  };
}

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-audit-1',
    url: 'https://example.com',
    title: 'Example',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: 'ws-personal',
    memoryKB: 32000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1.0,
    mediaPaused: false,
    ...overrides,
  };
}

function walkTsxFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walkTsxFiles(full));
    } else if (entry.isFile() && entry.name.endsWith('.tsx')) {
      out.push(full);
    }
  }
  return out;
}

describe('UI/UX, Security, Accessibility & Performance Audit', () => {
  it('validates bookmark URLs strictly in BookmarksBar (blocks javascript:/data:/file:)', () => {
    expect(validateBookmarkUrl('https://example.com/docs')).toBe('https://example.com/docs');
    expect(validateBookmarkUrl('http://localhost:3000/app')).toBe('http://localhost:3000/app');
    expect(validateBookmarkUrl('aether://vault')).toBe('aether://vault');
    expect(validateBookmarkUrl('example.org/path')).toBe('https://example.org/path');

    expect(validateBookmarkUrl('')).toBeNull();
    expect(validateBookmarkUrl('   ')).toBeNull();
    expect(validateBookmarkUrl('javascript:alert(1)')).toBeNull();
    expect(validateBookmarkUrl('JAVASCRIPT:void(0)')).toBeNull();
    expect(validateBookmarkUrl('data:text/html,<script>alert(1)</script>')).toBeNull();
    expect(validateBookmarkUrl('file:///C:/Windows/System32/calc.exe')).toBeNull();
    expect(validateBookmarkUrl('vbscript:msgbox(1)')).toBeNull();
    expect(validateBookmarkUrl('https://example.com\njavascript:alert(1)')).toBeNull();
  });

  it('sanitizes markdown links and avoids unsafe href schemes in SafeMarkdownPreview', () => {
    const html = renderToStaticMarkup(
      <SafeMarkdownPreview
        content={
          '[Evil](javascript:alert(1)) and [Data](data:text/html,hi) and [Good](https://aether.dev)'
        }
      />
    );
    expect(html).not.toContain('href="javascript:');
    expect(html).not.toContain('href="data:');
    expect(html).toContain('Evil');
    expect(html).toContain('Good');
  });

  it('validates custom NTP wallpapers strictly against XSS and unsafe schemes', () => {
    expect(validateCustomWallpaperUrl('https://images.example.com/wall.png')).toBe(
      'https://images.example.com/wall.png'
    );
    expect(validateCustomWallpaperUrl('data:image/png;base64,iVBORw0KGgo=')).toBe(
      'data:image/png;base64,iVBORw0KGgo='
    );
    expect(validateCustomWallpaperUrl('http://insecure.example.com/a.png')).toBeNull();
    expect(validateCustomWallpaperUrl('javascript:alert(1)')).toBeNull();
    expect(validateCustomWallpaperUrl('data:image/svg+xml;base64,PHN2Zz4=')).toBeNull();
    expect(validateCustomWallpaperUrl('https://a.com/x.png");background:red')).toBeNull();
  });

  it('masks passwords by default in VaultUnlockScreen and VaultEntryCard', () => {
    const unlockHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <VaultUnlockScreen
            isSetup={false}
            busy={false}
            lockoutSecs={0}
            error=""
            onSetError={() => {}}
            onSetup={async () => true}
            onUnlock={async () => true}
          />
        </I18nProvider>
      </BrowserProvider>
    );
    expect(unlockHtml).toContain('type="password"');

    const cardHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <VaultEntryCard
            entry={{
              id: 'e1',
              title: 'GitHub',
              origin: 'https://github.com',
              username: 'alice',
              hasTotp: false,
              updatedAt: Date.now(),
            }}
            confirmingDelete={false}
            onCopyUsername={() => {}}
            onCopyPassword={() => {}}
            onCopyTotp={() => {}}
            onEdit={() => {}}
            onToggleReveal={() => {}}
            onRequestDelete={() => {}}
            onConfirmDelete={() => {}}
            onCancelDelete={() => {}}
          />
        </I18nProvider>
      </BrowserProvider>
    );
    expect(cardHtml).toContain('GitHub');
    expect(cardHtml).toContain('alice');
    expect(cardHtml).not.toContain('select-text break-all');
  });

  it('renders distinct icons for all 10 WorkspacePopover workspace icons', () => {
    const icons = [
      'globe',
      'briefcase',
      'book-open',
      'layers',
      'shield',
      'code',
      'home',
      'sparkles',
      'music',
      'gamepad',
    ] as const;

    const rendered = icons.map((id) => renderToStaticMarkup(<>{renderWorkspaceIcon(id)}</>));
    const uniqueCount = new Set(rendered).size;
    expect(uniqueCount).toBe(icons.length);
  });

  it('makes GlassDrawer tab close buttons keyboard focus-visible and supports Escape dismissal', () => {
    const tab = makeTab();
    const tabsValue: TabsCoreContextValue = {
      tabs: [tab],
      workspaceTabs: [tab],
      activeTab: tab,
      activeTabId: tab.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: DEFAULT_WORKSPACES[0].id,
      activeWorkspace: DEFAULT_WORKSPACES[0],
      splitView: { enabled: false, leftTabId: null, rightTabId: null, ratio: 0.5 },
      openInternalPage: async () => {},
      scrollToActiveTab: () => {},
    };

    const html = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <TabsCoreContext.Provider value={tabsValue}>
            <OverlayContext.Provider value={makeOverlayValue({ glassDrawerOpen: true })}>
              <GlassDrawer />
            </OverlayContext.Provider>
          </TabsCoreContext.Provider>
        </I18nProvider>
      </BrowserProvider>
    );

    expect(html).toContain('group-focus-within:opacity-100');
    expect(html).toContain('focus:opacity-100');

    const appSource = fs.readFileSync(path.join(ROOT, 'src/renderer/src/App.tsx'), 'utf8');
    expect(appSource).toContain('setGlassDrawerOpen?.(false)');
    expect(appSource).toContain('verticalRegionRef');
    expect(appSource).toContain('LocalizedErrorBoundary');
  });

  it('exposes keyboard-accessible resize separators in App, VerticalTabBar, and Sidebar', () => {
    for (const rel of [
      'src/renderer/src/App.tsx',
      'src/renderer/src/components/VerticalTabBar.tsx',
      'src/renderer/src/components/Sidebar.tsx',
    ]) {
      const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
      expect(src, `${rel} separator must have tabIndex={0}`).toContain('tabIndex={0}');
      expect(src, `${rel} separator must handle ArrowLeft`).toContain("e.key === 'ArrowLeft'");
      expect(src, `${rel} separator must handle ArrowRight`).toContain("e.key === 'ArrowRight'");
      expect(src, `${rel} separator must expose aria-valuenow`).toContain('aria-valuenow={');
    }
  });

  it('gives focus-trapped dialogs and menus tabIndex={-1} and cleans up l10n/events', () => {
    for (const rel of [
      'src/renderer/src/components/ReaderOverlay.tsx',
      'src/renderer/src/components/TabContextMenu.tsx',
      'src/renderer/src/components/TabGroupContextMenu.tsx',
      'src/renderer/src/components/pages/newtab/NtpCustomizer.tsx',
    ]) {
      const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
      expect(src, `${rel} container should have tabIndex={-1}`).toContain('tabIndex={-1}');
    }

    const omniboxActionsSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/omnibox/OmniboxActions.tsx'),
      'utf8'
    );
    expect(omniboxActionsSrc).toContain("new CustomEvent('aether:reading-list-updated')");

    const menuPopoverSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/popovers/BrowserMenuPopover.tsx'),
      'utf8'
    );
    expect(menuPopoverSrc).toContain("t('controlCenter.quickAi')");

    const regionCaptureSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/RegionCaptureOverlay.tsx'),
      'utf8'
    );
    expect(regionCaptureSrc).toContain("t('common.copied')");
  });

  it('memoizes high-frequency subcomponents and eliminates transition-all across components', () => {
    const memoSymbol = Symbol.for('react.memo');
    expect((NtpTelemetryBar as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);
    expect((QuickDialGrid as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);
    expect((VaultEntryCard as unknown as { $$typeof?: symbol }).$$typeof).toBe(memoSymbol);

    const componentFiles = walkTsxFiles(path.join(ROOT, 'src/renderer/src/components'));
    const offenders: string[] = [];
    for (const file of componentFiles) {
      const content = fs.readFileSync(file, 'utf8');
      if (/\btransition-all\b/.test(content)) {
        offenders.push(path.relative(ROOT, file));
      }
    }
    expect(offenders, 'Components should use explicit CSS transition properties').toEqual([]);

    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const reducedMotionMatch = css.match(/@media\s*\(prefers-reduced-motion:\s*reduce\)\s*\{([\s\S]*?)\n\}/);
    expect(reducedMotionMatch).toBeTruthy();
    const block = reducedMotionMatch?.[1] ?? '';
    expect(block).toContain('.aether-pop-in');
    expect(block).toContain('.aether-loading-bar');
    expect(block).toContain('.download-pulse');
  });

  it('eliminates fullscreen bottom bars, clears cutouts, resets insets, and exposes maxButtonRect', () => {
    const appSrc = fs.readFileSync(path.join(ROOT, 'src/renderer/src/App.tsx'), 'utf8');
    expect(appSrc).toContain('{!isFullScreen && currentPrompt && <PermissionPromptBanner />}');
    expect(appSrc).toContain('{!isFullScreen && showUpdateBanner && <UpdateBanner />}');
    expect(appSrc).toContain('{!isFullScreen && zenMode && <ZenCommandIsland />}');
    expect(appSrc).toContain('{!isFullScreen && <StatusBarPill />}');
    expect(appSrc).toContain('{!isFullScreen && <ToastContainer />}');

    // OverlayCutoutSync clears cutouts and returns early in fullscreen
    expect(appSrc).toMatch(/if\s*\(isFullScreen\)\s*\{[\s\S]*?setOverlayCutouts\(\[\],\s*false\)/);
    // syncInsets sends zeroed insets unconditionally in fullscreen and queries maxButtonRect otherwise
    expect(appSrc).toMatch(
      /if\s*\(isFullScreenRef\.current\)\s*\{[\s\S]*?top:\s*0,\s*left:\s*0,\s*right:\s*0,\s*bottom:\s*0,\s*cornerRadius:\s*0,\s*maxButtonRect:\s*null/
    );
    expect(appSrc).toContain('[data-aether-max-button="true"]');
    // Split divider stays usable in Zen mode (when not fullscreen)
    expect(appSrc).toContain('{isSplitActive && !isFullScreen && (');
    // GlassDrawer enables live performance telemetry
    expect(appSrc).toMatch(/const isPerfOpen =[\s\S]*glassDrawerOpen/);

    for (const rel of [
      'src/renderer/src/components/Titlebar.tsx',
      'src/renderer/src/components/UnifiedIslandBar.tsx',
      'src/renderer/src/components/AuraCaptionBar.tsx',
      'src/renderer/src/components/Toolbar.tsx',
    ]) {
      const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
      expect(src, `${rel} must tag maximize button`).toContain('data-aether-max-button="true"');
    }
  });

  it('fixes GlassDrawer internal tab titles, framed card styling, shield indicator, and reading-list refresh', () => {
    const settingsTab = makeTab({
      id: 'tab-settings',
      url: 'aether://settings',
      title: '',
    });
    const newTab = makeTab({
      id: 'tab-newtab',
      url: 'aether://newtab',
      title: '',
    });
    const webTab = makeTab({
      id: 'tab-web',
      url: 'https://aether.dev/docs',
      title: 'Aether Docs',
    });

    const tabsValue: TabsCoreContextValue = {
      tabs: [settingsTab, newTab, webTab],
      workspaceTabs: [settingsTab, newTab, webTab],
      activeTab: settingsTab,
      activeTabId: settingsTab.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: DEFAULT_WORKSPACES[0].id,
      activeWorkspace: DEFAULT_WORKSPACES[0],
      splitView: { enabled: false, leftTabId: null, rightTabId: null, ratio: 0.5 },
      openInternalPage: async () => {},
      scrollToActiveTab: () => {},
    };

    const settingsValue: SettingsContextValue = {
      api: createPreviewFallbackAPI(),
      settings: {
        ...DEFAULT_SETTINGS,
        language: 'tr',
        framedCanvas: true,
        shield: { ...DEFAULT_SETTINGS.shield, enabled: false },
      },
      accentId: 'indigo',
      setAccentId: () => {},
      customAccentHex: '',
      setCustomAccentHex: () => {},
      boosts: {},
      updateSiteBoost: async () => {},
      resetSiteBoost: async () => {},
    };

    const html = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={settingsValue}>
          <I18nProvider>
            <TabsCoreContext.Provider value={tabsValue}>
              <OverlayContext.Provider value={makeOverlayValue({ glassDrawerOpen: true })}>
                <GlassDrawer />
              </OverlayContext.Provider>
            </TabsCoreContext.Provider>
          </I18nProvider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );

    expect(html).toContain(TRANSLATIONS.tr['settings.title']);
    expect(html).not.toContain(`>${TRANSLATIONS.tr['tabs.newTab']}</span><span class="block text-[10px] text-chrome-muted truncate">aether://settings`);
    expect(html).toContain('rounded-[14px]');
    expect(html).toContain('var(--aether-danger-fg)');

    const drawerSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/GlassDrawer.tsx'),
      'utf8'
    );
    expect(drawerSrc).toContain("window.addEventListener('aether:reading-list-updated'");
    expect(drawerSrc).toContain('getDisplayTabTitle(tab, t)');
  });

  it('makes AuraCaptionBar workspace pill interactive, reflects shield/tunnel/eco state in status dot, and enforces 4px drag threshold', () => {
    const baseSettings: SettingsContextValue = {
      api: createPreviewFallbackAPI(),
      settings: {
        ...DEFAULT_SETTINGS,
        shield: { ...DEFAULT_SETTINGS.shield, enabled: false },
      },
      accentId: 'indigo',
      setAccentId: () => {},
      customAccentHex: '',
      setCustomAccentHex: () => {},
      boosts: {},
      updateSiteBoost: async () => {},
      resetSiteBoost: async () => {},
    };

    const shieldOffHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider value={baseSettings}>
          <TunnelContext.Provider
            value={{
              tunnelStatus: DEFAULT_TUNNEL_STATUS,
              tunnelConfig: DEFAULT_TUNNEL_CONFIG,
              setTunnelMode: async () => {},
              updateTunnelConfig: async () => {},
              newTorCircuit: async () => false,
              testTunnelConnection: async () => ({ ok: false, message: '' }),
            }}
          >
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </TunnelContext.Provider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );

    expect(shieldOffHtml).not.toContain('bg-emerald-500');
    expect(shieldOffHtml).toContain('data-popover-trigger="workspace"');
    expect(shieldOffHtml).toContain('bg-[var(--aether-warning-fg)]');

    const tunnelErrorHtml = renderToStaticMarkup(
      <BrowserProvider>
        <SettingsContext.Provider
          value={{
            ...baseSettings,
            settings: { ...DEFAULT_SETTINGS, shield: { ...DEFAULT_SETTINGS.shield, enabled: true } },
          }}
        >
          <TunnelContext.Provider
            value={{
              tunnelStatus: { ...DEFAULT_TUNNEL_STATUS, mode: 'tor', state: 'error' },
              tunnelConfig: DEFAULT_TUNNEL_CONFIG,
              setTunnelMode: async () => {},
              updateTunnelConfig: async () => {},
              newTorCircuit: async () => false,
              testTunnelConnection: async () => ({ ok: false, message: '' }),
            }}
          >
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </TunnelContext.Provider>
        </SettingsContext.Provider>
      </BrowserProvider>
    );
    expect(tunnelErrorHtml).toContain('bg-[var(--aether-danger-fg)]');

    const auraSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/AuraCaptionBar.tsx'),
      'utf8'
    );
    expect(auraSrc).toContain('Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4');
    const verticalSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/VerticalTabBar.tsx'),
      'utf8'
    );
    expect(verticalSrc).toContain('Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4');
    expect(verticalSrc).toContain('data-popover-trigger="workspace"');
  });

  it('uses mousedown backdrop dismissal in ModalShell and responsive SplitViewBar layout + CSS @layer components', () => {
    const modalSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/ModalShell.tsx'),
      'utf8'
    );
    expect(modalSrc).toContain('onMouseDown={(e) => {');
    expect(modalSrc).toContain('if (e.target === e.currentTarget) onClose();');
    expect(modalSrc).not.toMatch(/\n\s*onClick=\{onClose\}\s*\n\s*>/);

    const modalHtml = renderToStaticMarkup(
      <ModalShell isOpen={true} onClose={() => {}} ariaLabel="Audit Modal" title="Audit Modal">
        <input defaultValue="selectable text" />
      </ModalShell>
    );
    expect(modalHtml).toContain('role="dialog"');

    const tabLeft = makeTab({ id: 'split-l', title: 'Very Long Left Tab Title That Truncates' });
    const tabRight = makeTab({ id: 'split-r', title: 'Very Long Right Tab Title That Truncates' });
    const splitTabsValue: TabsCoreContextValue = {
      tabs: [tabLeft, tabRight],
      workspaceTabs: [tabLeft, tabRight],
      activeTab: tabLeft,
      activeTabId: tabLeft.id,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: DEFAULT_WORKSPACES[0].id,
      activeWorkspace: DEFAULT_WORKSPACES[0],
      splitView: {
        enabled: true,
        leftTabId: tabLeft.id,
        rightTabId: tabRight.id,
        activePane: 'left',
        ratio: 0.5,
      },
      openInternalPage: async () => {},
      scrollToActiveTab: () => {},
    };
    const splitHtml = renderToStaticMarkup(
      <BrowserProvider>
        <I18nProvider>
          <TabsCoreContext.Provider value={splitTabsValue}>
            <SplitViewBar />
          </TabsCoreContext.Provider>
        </I18nProvider>
      </BrowserProvider>
    );
    expect(splitHtml).toContain('flex-wrap');
    expect(splitHtml).toContain('min-w-0 flex-1');
    expect(splitHtml).toContain('50/50');

    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    expect(css).toMatch(/@layer components\s*\{[\s\S]*\.btn-ghost\s*\{/);
    expect(css).toMatch(/@layer components\s*\{[\s\S]*\.aether-card\s*\{/);
  });
});
