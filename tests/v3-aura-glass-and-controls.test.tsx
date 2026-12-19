import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { readSourceOrDir } from './sourceReadUtils';
import { pinNavigatorLanguage } from './localeTestUtils';
import { DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { Tab } from '../src/shared/types';
import {
  BrowserProvider,
  OverlayContext,
  TabsCoreContext,
  type OverlayContextValue,
  type TabsCoreContextValue,
} from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { TRANSLATIONS } from '../src/renderer/src/i18n/translations';
import { IPC_INVOKE } from '../src/shared/ipc';
import {
  createNativeRustAPI,
  preserveAetherChromeLocalStorage,
} from '../src/renderer/src/services/nativeTransport';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { ControlCenterPopover } from '../src/renderer/src/components/popovers/ControlCenterPopover';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import { Toolbar } from '../src/renderer/src/components/Toolbar';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { ZenCommandIsland } from '../src/renderer/src/components/ZenCommandIsland';
import { GlassDrawer } from '../src/renderer/src/components/GlassDrawer';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { NewTabPage } from '../src/renderer/src/components/pages/NewTabPage';

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: () => {},
    toggleSidebarPanel: () => {},
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: () => {},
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
    id: 'tab-media-1',
    url: 'https://www.youtube.com/watch?v=123',
    title: 'Tokyo 4K Night',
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
    memoryKB: 42000,
    cpuPercent: 0.4,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1.0,
    mediaPaused: false,
    ...overrides,
  };
}

function makeTabsCoreValue(tabs: Tab[]): TabsCoreContextValue {
  const ws = DEFAULT_WORKSPACES[0]!;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: ws.id,
    activeWorkspace: ws,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
    },
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
}

describe('Aether v3.0 Aura + Glass + Controls + Media & CSS Contracts', () => {
  let restoreNavigator: (() => void) | null = null;

  beforeEach(async () => {
    restoreNavigator = pinNavigatorLanguage('tr-TR');
    await loadLocale('tr');
  });

  afterEach(() => {
    restoreNavigator?.();
    restoreNavigator = null;
    resetLocaleCache();
    resetAetherAPICache();
  });

  it('renders ControlCenterPopover with interactive Liquid Glass cutout, quick toggles, and layout/theme switchers', () => {
    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            OverlayContext.Provider,
            { value: makeOverlayValue({ activePopover: 'control-center' }) },
            React.createElement(ControlCenterPopover)
          )
        )
      )
    );

    expect(html).toContain('role="dialog"');
    expect(html).toContain('data-aether-cutout="true"');
    expect(html).toContain('data-cutout-interactive="true"');
    expect(html).toContain('aether-glass-popover');
    expect(html).toContain(TRANSLATIONS.tr['controlCenter.title']);
    expect(html).toContain(TRANSLATIONS.tr['controlCenter.layoutIsland']);
    expect(html).toContain(TRANSLATIONS.tr['controlCenter.layoutSpatial']);
    expect(html).toContain(TRANSLATIONS.tr['controlCenter.layoutClassic']);
    expect(html).toContain(TRANSLATIONS.tr['controlCenter.themeDark']);
    expect(html).toContain(TRANSLATIONS.tr['controlCenter.themeLight']);
  });

  it('keeps media trigger visible in UnifiedIslandBar and Toolbar when playback is paused (mediaPaused)', () => {
    const pausedTab = makeTab({ isAudible: false, isMuted: false, mediaPaused: true });
    const tabsCore = makeTabsCoreValue([pausedTab]);

    const islandHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreContext.Provider,
            { value: tabsCore },
            React.createElement(UnifiedIslandBar)
          )
        )
      )
    );
    expect(islandHtml).toContain(`aria-label="${TRANSLATIONS.tr['media.title']}"`);
    expect(islandHtml).toContain(`aria-label="${TRANSLATIONS.tr['controlCenter.title']}"`);

    const toolbarHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreContext.Provider,
            { value: tabsCore },
            React.createElement(Toolbar)
          )
        )
      )
    );
    expect(toolbarHtml).toContain(`aria-label="${TRANSLATIONS.tr['media.title']}"`);
    expect(toolbarHtml).toContain(`aria-label="${TRANSLATIONS.tr['controlCenter.title']}"`);
  });

  it('renders Live Now Playing mini-card in VerticalTabBar only when an audible or paused media tab exists', () => {
    const audibleTab = makeTab({ isAudible: true, title: 'Lo-Fi Radio Stream' });
    const silentTab = makeTab({ id: 'tab-plain', isAudible: false, isMuted: false, mediaPaused: false });

    const withMediaHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreContext.Provider,
            { value: makeTabsCoreValue([audibleTab]) },
            React.createElement(VerticalTabBar)
          )
        )
      )
    );
    expect(withMediaHtml).toContain('Lo-Fi Radio Stream');
    expect(withMediaHtml).toContain(TRANSLATIONS.tr['controlCenter.mediaPlaying']);
    expect(withMediaHtml).not.toContain(TRANSLATIONS.tr['controlCenter.quickSplit']);
    expect(withMediaHtml).not.toContain(TRANSLATIONS.tr['controlCenter.quickZen']);

    const withoutMediaHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            TabsCoreContext.Provider,
            { value: makeTabsCoreValue([silentTab]) },
            React.createElement(VerticalTabBar)
          )
        )
      )
    );
    expect(withoutMediaHtml).not.toContain(TRANSLATIONS.tr['controlCenter.mediaPlaying']);
    expect(withoutMediaHtml).not.toContain(TRANSLATIONS.tr['controlCenter.mediaPaused']);
  });

  it('keeps ZenCommandIsland persistent without interactive focus lock at rest and uses aether-glass-popover', () => {
    const zenHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(
            OverlayContext.Provider,
            { value: makeOverlayValue({ zenMode: true }) },
            React.createElement(ZenCommandIsland)
          )
        )
      )
    );

    expect(zenHtml).toContain('data-aether-cutout="true"');
    expect(zenHtml).toContain('data-aether-cutout-persistent="true"');
    expect(zenHtml).toContain('aether-glass-popover');
    expect(zenHtml).not.toContain('data-cutout-interactive="true"');
  });

  it('defines Liquid Glass classes in index.css while disabling backdrop-filter in Eco and High-Contrast modes', () => {
    const css = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/index.css'),
      'utf8'
    );
    expect(css).toContain('.aether-glass');
    expect(css).toContain('.aether-glass-popover');
    expect(css).toContain('.aether-glass-capsule');
    expect(css).toContain('.aether-ntp-glass-bg');
    expect(css).toContain('backdrop-filter: blur(');
    expect(css).toMatch(/\.eco-reduced-motion[\s\S]*backdrop-filter:\s*none\s*!important/);
    expect(css).toMatch(/\.high-contrast[\s\S]*backdrop-filter:\s*none\s*!important/);
  });

  it('renders GlassDrawer and AuraCaptionBar with expected Aura & Glass controls', () => {
    const drawerHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(GlassDrawer))
      )
    );
    expect(drawerHtml).toContain(TRANSLATIONS.tr['glassDrawer.title']);
    expect(drawerHtml).toContain(TRANSLATIONS.tr['glassDrawer.openTabs']);
    expect(drawerHtml).toContain(TRANSLATIONS.tr['glassDrawer.readingList']);

    const captionHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(AuraCaptionBar))
      )
    );
    expect(captionHtml).toContain(TRANSLATIONS.tr['controlCenter.title']);
    expect(captionHtml).toContain(TRANSLATIONS.tr['titlebar.minimize']);
    expect(captionHtml).toContain('aether-omnibox');
    expect(captionHtml).toContain('role="combobox"');
    expect(captionHtml).toContain('data-no-drag="true"');
  });

  it('hosts captionInline Omnibox in AuraCaptionBar with cutout ref and declutters VerticalTabBar/UnifiedIslandBar', () => {
    const verticalHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(VerticalTabBar))
      )
    );
    expect(verticalHtml).not.toContain('aether-omnibox');
    expect(verticalHtml).not.toContain(TRANSLATIONS.tr['controlCenter.switchToTopGlass']);

    const appSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/App.tsx'),
      'utf8'
    );
    expect(appSrc).toMatch(
      /useVerticalAura[\s\S]*ref=\{verticalRegionRef\}[\s\S]*<VerticalTabBar \/>/
    );
    expect(appSrc).toMatch(
      /useVerticalAura\s*\?[\s\S]*ref=\{toolbarRegionRef\}[\s\S]*<AuraCaptionBar \/>/
    );

    const islandHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(UnifiedIslandBar))
      )
    );
    expect(islandHtml).toContain(TRANSLATIONS.tr['controlCenter.title']);
    expect(islandHtml).not.toContain(TRANSLATIONS.tr['controlCenter.glassDrawer']);
    expect(islandHtml).not.toContain(TRANSLATIONS.tr['controlCenter.toggleTheme']);

    const ntpHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(NewTabPage))
      )
    );
    expect(ntpHtml).toContain('backdrop-minimal');
    expect(ntpHtml).toContain('aether-glass-capsule');
  });

  it('re-attaches viewport ResizeObserver across shell remounts and dispatches aether:sync-insets on vertical sidebar resize', () => {
    const appSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/App.tsx'),
      'utf8'
    );
    expect(appSrc).toContain('bindViewportRef');
    expect(appSrc).toContain('setViewportEl(node)');
    expect(appSrc).toContain("window.addEventListener('aether:sync-insets', onSyncInsets)");
    expect(appSrc).toContain('[syncInsets, viewportEl]');

    const verticalSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/components/VerticalTabBar.tsx'),
      'utf8'
    );
    expect(verticalSrc).toContain("window.dispatchEvent(new CustomEvent('aether:sync-insets'))");
  });

  it('bypasses tao WM_NCCALCSIZE rcWork clamping during fullscreen and syncs monitor bounds', () => {
    const subclassSrc = readSourceOrDir(
      path.resolve(__dirname, '../crates/aether-app/src/window_subclass.rs')
    );
    expect(subclassSrc).toContain('should_bypass_nccalcsize_for_fullscreen');
    expect(subclassSrc).toContain('WM_NCCALCSIZE');
    expect(subclassSrc).toContain('WM_WINDOWPOSCHANGING');
    expect(subclassSrc).toContain('mark_taskbar_fullscreen');
    expect(subclassSrc).toContain('sync_borderless_fullscreen_bounds');
    expect(subclassSrc).toContain('refresh_window_frame_after_fullscreen_exit');

    const fullscreenSrc = readSourceOrDir(
      path.resolve(__dirname, '../crates/aether-app/src/browser/fullscreen_split.rs')
    );
    expect(fullscreenSrc).toContain('prepare_borderless_fullscreen(window)');
    expect(fullscreenSrc).toContain('sync_borderless_fullscreen_bounds(window)');
    expect(fullscreenSrc).toContain('exit_borderless_fullscreen_win32(window, restore_maximized)');
  });

  it('keeps unified <main> stage mounted, wires chrome:ready IPC, and defers eager getMetrics from startup bootstrap', async () => {
    const appSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/App.tsx'),
      'utf8'
    );
    const stageSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/shell/SplitViewStage.tsx'),
      'utf8'
    );
    expect(appSrc.match(/<SplitViewStage\b/g)).toHaveLength(1);
    expect(stageSrc.match(/^\s*<main\b/gm)).toHaveLength(1);
    expect(appSrc).toContain('api.window.chromeReady?.()');

    const tabsProviderSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/store/providers/TabsProvider.tsx'),
      'utf8'
    );
    expect(tabsProviderSrc).not.toContain('api.performance.getMetrics()');

    expect(IPC_INVOKE.CHROME_READY).toBe('chrome:ready');

    const previewApi = createPreviewFallbackAPI();
    expect(await previewApi.window.chromeReady()).toBe(true);

    const sent: Array<{ id: string; channel: string }> = [];
    const win: { __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void } = {};
    const nativeApi = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const parsed = JSON.parse(raw) as { id: string; channel: string };
          sent.push(parsed);
          queueMicrotask(() => win.__aetherResolve?.(parsed.id, true, true));
        },
      },
      win
    );
    expect(await nativeApi.window.chromeReady()).toBe(true);
    expect(sent.some((m) => m.channel === 'chrome:ready')).toBe(true);
  });

  it('avoids transition-all on shell bars, adapts VerticalTabBar at narrow widths, and defines specular/frame polish across themes', () => {
    const shellFiles = [
      '../src/renderer/src/index.css',
      '../src/renderer/src/components/AuraCaptionBar.tsx',
      '../src/renderer/src/components/VerticalTabBar.tsx',
      '../src/renderer/src/components/UnifiedIslandBar.tsx',
      '../src/renderer/src/components/pages/NewTabPage.tsx',
      '../src/renderer/src/components/popovers/ControlCenterPopover.tsx',
    ];
    for (const relPath of shellFiles) {
      const content = fs.readFileSync(path.resolve(__dirname, relPath), 'utf8');
      expect(content, `${relPath} must not use transition-all`).not.toMatch(
        /\btransition-all\b|transition\s*:\s*all\b/
      );
    }

    const css = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/index.css'),
      'utf8'
    );
    expect(css).toContain('.theme-paper .unified-frame');
    expect(css).toContain('.theme-midnight .unified-frame');
    expect(css).toContain('.theme-nord .unified-frame');
    expect(css).toContain('.theme-rose-pine .unified-frame');
    expect(css).toContain('.theme-forest .unified-frame');
    expect(css).toContain('.high-contrast .unified-frame');
    expect(css).toContain('background-clip: padding-box;');

    const verticalSrc = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/components/VerticalTabBar.tsx'),
      'utf8'
    );
    expect(verticalSrc).toContain('isNarrowWidth');
    expect(verticalSrc).not.toContain('isCompactQuickRow');
    expect(verticalSrc).toContain('aria-valuenow={widthPx}');
  });

  it('preserves aether.* Chrome UI localStorage preferences across privacy.clearData localStorage/storage wipes', async () => {
    function createMockStorage(initial: Record<string, string>) {
      const store = new Map<string, string>(Object.entries(initial));
      return {
        store,
        get length() {
          return store.size;
        },
        key(index: number) {
          return Array.from(store.keys())[index] ?? null;
        },
        getItem(key: string) {
          return store.get(key) ?? null;
        },
        setItem(key: string, value: string) {
          store.set(key, value);
        },
        removeItem(key: string) {
          store.delete(key);
        },
        clear() {
          store.clear();
        },
      };
    }

    const chromePrefs: Record<string, string> = {
      'aether.verticalTabsWidth': '260',
      'aether.sidebarWidth': '380',
      'aether.accent': 'emerald',
      'aether.customAccent': '#10b981',
      'aether.ungroupedIslands': '["github.com"]',
      'aether.readerPrefs': '{"fontSize":18}',
      'aether.pomodoro.state': '{"remaining":1500}',
      'aether.sidebar.pinned': 'true',
    };

    const helperStorage = createMockStorage({
      ...chromePrefs,
      'site.sessionToken': 'drop-me',
    });

    await preserveAetherChromeLocalStorage(async () => {
      helperStorage.clear();
    }, helperStorage);

    for (const [key, value] of Object.entries(chromePrefs)) {
      expect(helperStorage.getItem(key)).toBe(value);
    }
    expect(helperStorage.getItem('site.sessionToken')).toBeNull();

    // Also restores cleanly via finally when native clear fails after wiping
    helperStorage.setItem('site.temp', 'temp');
    await expect(
      preserveAetherChromeLocalStorage(async () => {
        helperStorage.clear();
        throw new Error('wipe failed');
      }, helperStorage)
    ).rejects.toThrow('wipe failed');
    for (const [key, value] of Object.entries(chromePrefs)) {
      expect(helperStorage.getItem(key)).toBe(value);
    }
    expect(helperStorage.getItem('site.temp')).toBeNull();

    // End-to-end via createNativeRustAPI().security.clearBrowsingData
    const origDesc = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
    const globalMock = createMockStorage({
      ...chromePrefs,
      'external.trackerId': 'wipe-on-clear',
    });
    Object.defineProperty(globalThis, 'localStorage', {
      value: globalMock,
      configurable: true,
    });

    try {
      const win: { __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void } = {};
      const nativeApi = createNativeRustAPI(
        {
          postMessage(raw: string) {
            const parsed = JSON.parse(raw) as {
              id: string;
              channel: string;
              args: Array<{ localStorage?: boolean; storage?: boolean }>;
            };
            if (
              parsed.channel === IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA &&
              (parsed.args[0]?.localStorage || parsed.args[0]?.storage)
            ) {
              globalMock.clear();
            }
            queueMicrotask(() => win.__aetherResolve?.(parsed.id, true, true));
          },
        },
        win
      );

      await nativeApi.security.clearBrowsingData({ storage: true, range: 'all' });
      for (const [key, value] of Object.entries(chromePrefs)) {
        expect(globalMock.getItem(key)).toBe(value);
      }
      expect(globalMock.getItem('external.trackerId')).toBeNull();
    } finally {
      if (origDesc) {
        Object.defineProperty(globalThis, 'localStorage', origDesc);
      } else {
        delete (globalThis as { localStorage?: unknown }).localStorage;
      }
    }
  });

  it('avoids stacked backdrop-filter blur targets on static NewTabPage cards while keeping floating glass contracts', () => {
    const ntpHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(NewTabPage))
      )
    );
    expect(ntpHtml).toContain('aether-ntp-stage');
    expect(ntpHtml).toContain('backdrop-minimal');
    expect(ntpHtml).toContain('aether-glass-capsule');
    expect(ntpHtml).not.toContain('aether-ntp-surface');
    expect(ntpHtml).not.toMatch(/class="[^"]*\baether-glass\b(?![-_])/);

    const css = fs.readFileSync(
      path.resolve(__dirname, '../src/renderer/src/index.css'),
      'utf8'
    );
    expect(css).toContain('.aether-ntp-surface');
    expect(css).toMatch(/\.aether-ntp-stage\s+\.aether-glass-capsule[\s\S]*backdrop-filter:\s*none/);
  });
});
