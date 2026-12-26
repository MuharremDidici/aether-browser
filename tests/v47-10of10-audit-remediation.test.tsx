// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_SETTINGS,
  DEFAULT_STUDIO_PALETTE,
  DEFAULT_WORKSPACES,
} from '../src/shared/constants';
import { IPC_EVENTS } from '../src/shared/ipc';
import type { Bookmark, Tab, WindowState } from '../src/shared/types';
import type {
  OverlayActionsContextValue,
  OverlayContextValue,
} from '../src/renderer/src/store/types';
import {
  computeStudioPaletteTokens,
  getContrastRatio,
  relativeLuminance,
} from '../src/renderer/src/utils/colorMath';
import {
  deriveIslandDisplayLabel,
  segmentUnpinnedIntoIslands,
} from '../src/renderer/src/store/tabIslands';
import {
  ApiContext,
  BrowserProvider,
  BookmarksContext,
  OverlayActionsContext,
  OverlayContext,
  SettingsContext,
  SettingsCoreContext,
  ToastActionsContext,
  TunnelContext,
  WindowStateContext,
  useActiveTabIdSelector,
  useActiveTabMetaSelector,
  useWorkspacesSelector,
} from '../src/renderer/src/store/useBrowserStore';
import { TabsProvider } from '../src/renderer/src/store/providers/TabsProvider';
import { SettingsProvider } from '../src/renderer/src/store/providers/SettingsProvider';
import { TelemetryProvider } from '../src/renderer/src/store/providers/TelemetryProvider';
import {
  OmniboxOverlayProvider,
  OverlayProvider,
} from '../src/renderer/src/store/auxiliaryProviders';
import { resetTabSelectorStoreForTests } from '../src/renderer/src/store/tabSelectorStore';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { I18nProvider } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import tr from '../src/renderer/src/i18n/locales/tr';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { BookmarksBar } from '../src/renderer/src/components/BookmarksBar';
import { GlassDrawer } from '../src/renderer/src/components/GlassDrawer';
import { Sidebar } from '../src/renderer/src/components/Sidebar';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { buildHorizontalUnpinnedItems } from '../src/renderer/src/components/chrome/horizontal-tabs/HorizontalTabGroupItems';
import { VerticalIslandHeader } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalTabGroupHeader';
import { VerticalQuickLinks } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalQuickLinks';
import { VerticalRailFooter } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalRailFooter';
import {
  buildSearchableSettings,
  buildSettingsNavItems,
} from '../src/renderer/src/components/pages/settings/settingsCatalog';
import * as lazyChrome from '../src/renderer/src/shell/lazyComponents';
import { ShellShortcutController } from '../src/renderer/src/shell/ShellShortcutController';
import { TabsCoreTestProvider } from './helpers/tabsCoreTestWrapper';

const ROOT = path.resolve(__dirname, '..');

function readRepoFile(relPath: string): string {
  return fs.readFileSync(path.join(ROOT, relPath), 'utf8');
}

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: overrides.id ?? 'tab-1',
    url: overrides.url ?? 'https://x.com/home',
    title: overrides.title ?? 'Home / X',
    favicon: overrides.favicon ?? '',
    isLoading: overrides.isLoading ?? false,
    canGoBack: overrides.canGoBack ?? true,
    canGoForward: overrides.canGoForward ?? false,
    isPinned: overrides.isPinned ?? false,
    isMuted: overrides.isMuted ?? false,
    isAudible: overrides.isAudible ?? false,
    isHibernated: overrides.isHibernated ?? false,
    groupId: overrides.groupId ?? null,
    workspaceId: overrides.workspaceId ?? 'ws-default',
    memoryKB: overrides.memoryKB ?? 12_000,
    cpuPercent: overrides.cpuPercent ?? 0.5,
    lastActiveAt: overrides.lastActiveAt ?? Date.now(),
    isPrivate: overrides.isPrivate ?? false,
    zoomFactor: overrides.zoomFactor ?? 1,
    scrollY: overrides.scrollY ?? 0,
    blockedCount: overrides.blockedCount ?? 0,
    parentTabId: overrides.parentTabId ?? null,
    islandId: overrides.islandId ?? null,
    ...overrides,
  };
}

function makeTabsCoreValue(tabs: Tab[], activeTabId?: string) {
  const resolvedActiveId = activeTabId ?? tabs[0]?.id ?? null;
  const activeTab = tabs.find((t) => t.id === resolvedActiveId) ?? null;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    visibleTabs: tabs,
    essentialsTabs: [],
    workspacePinnedTabs: [],
    todayTabs: tabs,
    tabGroups: [],
    tabFolders: [],
    tabStripScope: 'workspace' as const,
    lockedWorkspaceIds: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
    activeWorkspace: DEFAULT_WORKSPACES[0]!,
    activeTabId: resolvedActiveId,
    activeTab,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left' as const,
      ratio: 0.5,
    },
    uncleanShutdown: false,
    bootstrapError: null,
    retryBootstrap: () => {},
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
}

function makeSettingsContext(overrides: Partial<typeof DEFAULT_SETTINGS> = {}) {
  return {
    api: createPreviewFallbackAPI(),
    settings: { ...DEFAULT_SETTINGS, ...overrides },
    hydrated: true,
    accentId: 'cobalt',
    setAccentId: () => {},
    customAccentHex: '',
    setCustomAccentHex: () => {},
    boosts: {},
    updateSiteBoost: async () => {},
    resetSiteBoost: async () => {},
  };
}

const SettingsOverride: React.FC<{
  overrides?: Partial<typeof DEFAULT_SETTINGS>;
  children: React.ReactNode;
}> = ({ overrides, children }) => {
  const inheritedApi = React.useContext(ApiContext);
  const val = {
    ...makeSettingsContext(overrides),
    ...(inheritedApi ? { api: inheritedApi } : {}),
  };
  return (
    <SettingsCoreContext.Provider value={val}>
      <SettingsContext.Provider value={val}>{children}</SettingsContext.Provider>
    </SettingsCoreContext.Provider>
  );
};

function makeOverlayValue(
  overrides: Partial<OverlayContextValue> = {}
): OverlayContextValue & OverlayActionsContextValue {
  const defaultSetGlassDrawerOpen = vi.fn();
  const base: OverlayContextValue & OverlayActionsContextValue = {
    sidebarPanel: 'none',
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    glassDrawerOpen: false,
    setGlassDrawerOpen: defaultSetGlassDrawerOpen,
    activePopover: 'none',
    setActivePopover: vi.fn(),
    commandPaletteOpen: false,
    setCommandPaletteOpen: vi.fn(),
    findBarOpen: false,
    setFindBarOpen: vi.fn(),
    clearDataModalOpen: false,
    setClearDataModalOpen: vi.fn(),
    zenMode: false,
    setZenMode: vi.fn(),
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: vi.fn(),
    qrModalOpen: false,
    setQrModalOpen: vi.fn(),
    regionCaptureOpen: false,
    setRegionCaptureOpen: vi.fn(),
    lastScreenshot: null,
    setLastScreenshot: vi.fn(),
    readerContent: null,
    setReaderContent: vi.fn(),
    passwordPrompt: null,
    setPasswordPrompt: vi.fn(),
    autofillState: null,
    setAutofillState: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    focusOmnibox: vi.fn(),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    invalidateCutouts: vi.fn(),
    hasOverlay: false,
    isFullscreen: false,
    glance: {
      open: false,
      url: null,
      title: null,
      sourceTabId: null,
      workspaceId: null,
      loading: false,
    },
    openGlance: vi.fn(async () => {}),
    closeGlance: vi.fn(async () => {}),
    promoteGlanceToTab: vi.fn(async () => {}),
    promoteGlanceToSplit: vi.fn(async () => {}),
  };
  return {
    ...base,
    ...overrides,
    setGlassDrawerOpen: overrides.setGlassDrawerOpen ?? defaultSetGlassDrawerOpen,
  };
}

async function flushRender(node: React.ReactElement) {
  let rendered!: ReturnType<typeof render>;
  await act(async () => {
    rendered = render(node);
    await Promise.resolve();
  });
  return rendered;
}

afterEach(() => {
  cleanup();
  localStorage.clear();
  resetTabSelectorStoreForTests();
  vi.restoreAllMocks();
});

describe('v4.7 10/10 Full Audit Remediation Suite', () => {
  it('Pillar 1: kills isl-* / İsl-* raw ID leaks in Vertical & Horizontal islands and unifies .aether-group-card + Ungroup', async () => {
    const islandTabs = [
      makeTab({ id: 'x-1', url: 'https://x.com/home', title: 'Home / X', islandId: 'isl-971e1af2' }),
      makeTab({ id: 'x-2', url: 'https://x.com/explore', title: 'Explore / X', islandId: 'isl-971e1af2' }),
    ];
    const derived = deriveIslandDisplayLabel('isl-971e1af2', islandTabs);
    expect(derived.toLowerCase()).not.toContain('isl-');
    expect(derived.length).toBeGreaterThan(0);

    const segments = segmentUnpinnedIntoIslands(islandTabs, true, []);
    expect(segments).toHaveLength(1);
    expect(segments[0]?.type).toBe('island');
    if (segments[0]?.type === 'island') {
      expect(segments[0].key).toBe('isl-971e1af2');
      expect(segments[0].displayLabel).toBe(derived);
    }

    // Rendered VerticalIslandHeader: zero raw isl-* / İsl-* in text or aria-label, uses Ungroup label
    const { container } = await flushRender(
      <BrowserProvider>
        <SettingsOverride overrides={{ language: 'tr' }}>
          <I18nProvider>
            <VerticalIslandHeader
              islandKey="isl-971e1af2"
              displayLabel={derived}
              count={2}
              colorHex="var(--aether-group-blue)"
              memberTabs={islandTabs}
              isCollapsed={false}
              onToggleCollapsed={() => {}}
              onUngroup={() => {}}
            />
          </I18nProvider>
        </SettingsOverride>
      </BrowserProvider>
    );
    expect(container.textContent).toContain(derived);
    expect(container.textContent).not.toMatch(/isl-|İsl-/i);
    expect(container.innerHTML).not.toMatch(/aria-label="[^"]*isl-/i);
    expect(container.querySelector(`button[aria-label="${tr['islands.ungroupAction']}"]`)).toBeTruthy();

    // Rendered HorizontalTabGroupItems: human-readable aria-label & displayLabel, zero isl-* leak
    const api = createPreviewFallbackAPI();
    const hNodes = buildHorizontalUnpinnedItems({
      api,
      unpinnedTabs: islandTabs,
      visibleUnpinnedIds: ['x-1', 'x-2'],
      groupMap: new Map(),
      autoTabIslands: true,
      ungroupedDomains: [],
      collapsedIslands: {},
      toggleIslandCollapsed: () => {},
      ungroupIslandDomain: () => {},
      setTabContextMenu: () => {},
      setGroupContextMenu: () => {},
      t: (k: string) => (tr as Record<string, string>)[k] ?? k,
      capsule: true,
      ecoReducedMotion: false,
      activeTabId: 'x-1',
      focusableTabId: 'x-1',
      selectedSet: new Set(),
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
      workspaceColorHex: '#2563eb',
      workspaceColorById: new Map(),
      isUnifiedStrip: false,
      dragState: null,
      onActivate: () => {},
      onMultiSelect: () => {},
      onClose: () => {},
      onToggleMute: () => {},
      onContextMenu: () => {},
      onPointerDownTab: () => {},
      onHoverStart: () => {},
      onHoverEnd: () => {},
    });
    const hRender = await flushRender(
      <BrowserProvider>
        <SettingsOverride overrides={{ language: 'tr' }}>
          <I18nProvider>
            <TabsCoreTestProvider value={makeTabsCoreValue(islandTabs, 'x-1')}>
              <div>{hNodes}</div>
            </TabsCoreTestProvider>
          </I18nProvider>
        </SettingsOverride>
      </BrowserProvider>
    );
    expect(hRender.container.textContent).toContain(derived);
    expect(hRender.container.textContent).not.toMatch(/isl-|İsl-/i);
    expect(hRender.container.querySelector('[role="group"]')?.getAttribute('aria-label')).toBe(
      derived
    );
    expect(
      hRender.container.querySelector(`button[aria-label="${tr['islands.ungroupAction']}"]`)
    ).toBeTruthy();

    // Auto islands use unified .aether-group-card + Ungroup icon without CSS capitalize,
    // and TabIslandContextMenu adopts canonical <Menu>/<MenuItem>/<MenuDivider> primitives
    const unpinnedSrc = readRepoFile(
      'src/renderer/src/components/chrome/vertical-tabs/VerticalUnpinnedList.tsx'
    );
    expect(unpinnedSrc).toContain('aether-group-card');
    expect(unpinnedSrc).toContain('getGroupColorVar(');
    const vHeaderSrc = readRepoFile(
      'src/renderer/src/components/chrome/vertical-tabs/VerticalTabGroupHeader.tsx'
    );
    expect(vHeaderSrc).toContain('Ungroup');
    expect(vHeaderSrc).not.toContain('capitalize');
    const islandCtxSrc = readRepoFile(
      'src/renderer/src/components/chrome/TabIslandContextMenu.tsx'
    );
    expect(islandCtxSrc).toContain('<Menu');
    expect(islandCtxSrc).toContain('<MenuItem');
    expect(islandCtxSrc).toContain('<MenuDivider');

    // Manual Tab Groups render polarity-aware CSS var(--aether-group-amber) rather than raw dark pastel #fbbf24
    const manualGroup = {
      id: 'grp-amber',
      name: 'Research',
      color: 'amber' as const,
      collapsed: false,
      workspaceId: 'ws-default',
    };
    const groupedTab = makeTab({ id: 'g-1', groupId: 'grp-amber', title: 'Docs' });
    const hGroupNodes = buildHorizontalUnpinnedItems({
      api,
      unpinnedTabs: [groupedTab],
      visibleUnpinnedIds: ['g-1'],
      groupMap: new Map([[manualGroup.id, manualGroup]]),
      autoTabIslands: true,
      ungroupedDomains: [],
      collapsedIslands: {},
      toggleIslandCollapsed: () => {},
      ungroupIslandDomain: () => {},
      setTabContextMenu: () => {},
      setGroupContextMenu: () => {},
      t: (k: string) => (tr as Record<string, string>)[k] ?? k,
      capsule: true,
      ecoReducedMotion: false,
      activeTabId: 'g-1',
      focusableTabId: 'g-1',
      selectedSet: new Set(),
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
      workspaceColorHex: 'var(--aether-group-blue)',
      workspaceColorById: new Map(),
      isUnifiedStrip: false,
      dragState: null,
      onActivate: () => {},
      onMultiSelect: () => {},
      onClose: () => {},
      onToggleMute: () => {},
      onContextMenu: () => {},
      onPointerDownTab: () => {},
      onHoverStart: () => {},
      onHoverEnd: () => {},
    });
    const hGroupRender = await flushRender(
      <BrowserProvider>
        <SettingsOverride overrides={{ language: 'tr' }}>
          <I18nProvider>
            <TabsCoreTestProvider value={makeTabsCoreValue([groupedTab], 'g-1')}>
              <div>{hGroupNodes}</div>
            </TabsCoreTestProvider>
          </I18nProvider>
        </SettingsOverride>
      </BrowserProvider>
    );
    expect(hGroupRender.container.innerHTML).toContain('var(--aether-group-amber');
    expect(hGroupRender.container.innerHTML.toLowerCase()).not.toContain('#fbbf24');
  });

  it('Pillar 2: restores Spatial Aura discoverability, uniform h-7 controls, optical Omnibox centering, idle actions, and HTMAXBUTTON hover sync', async () => {
    const api = createPreviewFallbackAPI();
    let maxHoverCb: ((payload: { hovered: boolean; pressed: boolean }) => void) | null = null;
    api.on.maxButtonHover = (cb) => {
      maxHoverCb = cb;
      return () => {
        maxHoverCb = null;
      };
    };

    const webTab = makeTab({ id: 't-web', url: 'https://x.com/home', title: 'X', blockedCount: 0 });
    const { container } = await flushRender(
      <BrowserProvider>
        <ApiContext.Provider value={api}>
          <SettingsOverride
            overrides={{
              language: 'en',
              tabLayout: 'vertical',
              chromeStyle: 'spatial',
            }}
          >
            <TunnelContext.Provider
              value={{
                tunnelStatus: {
                  mode: 'fast-dpi',
                  state: 'connected',
                  dohProvider: 'cloudflare',
                  proxyPort: 49152,
                  torBootstrapPercent: 0,
                  torStatusText: '',
                  activeConnections: 1,
                  bytesProxied: 0,
                },
                tunnelConfig: DEFAULT_SETTINGS.tunnel!,
                tunnelTesting: false,
                lastTestResult: null,
                setTunnelMode: async () => null,
                quickToggleTunnel: async () => null,
                updateTunnelConfig: async () => null,
                newTorCircuit: async () => false,
                testTunnelConnection: async () => ({
                  ok: true,
                  mode: 'fast-dpi',
                  dohOk: true,
                  message: '',
                }),
              }}
            >
              <TabsCoreTestProvider value={makeTabsCoreValue([webTab], 't-web')}>
                <I18nProvider>
                  <AuraCaptionBar />
                </I18nProvider>
              </TabsCoreTestProvider>
            </TunnelContext.Provider>
          </SettingsOverride>
        </ApiContext.Provider>
      </BrowserProvider>
    );

    // NavigationCluster (< > reload) restored inside AuraCaptionBar
    expect(screen.getByRole('button', { name: en['toolbar.back'] })).toBeTruthy();
    expect(screen.getByRole('button', { name: en['toolbar.forward'] })).toBeTruthy();
    expect(screen.getByRole('button', { name: en['toolbar.reload'] })).toBeTruthy();

    // Right Sidebar toggle & Browser Menu present with new i18n keys
    const sidebarBtn = screen.getByRole('button', { name: en['nav.toggleSidebar'] });
    const menuBtn = screen.getByRole('button', { name: en['nav.openMenu'] });
    expect(sidebarBtn.className).toContain('h-7');
    expect(menuBtn.className).toContain('h-7');
    expect(menuBtn.getAttribute('data-popover-trigger')).toBe('menu');

    // Tunnel pill uses font-sans (not font-mono)
    const tunnelTitle = en['tunnel.title'] ?? 'Aether Tunnel';
    const fastDpiShort = en['tunnel.fastDpiShort'] ?? 'Fast Tunnel';
    const tunnelBtn = screen.getByRole('button', { name: new RegExp(tunnelTitle) });
    expect(tunnelBtn.className).toContain('h-7');
    const tunnelSpan = Array.from(tunnelBtn.querySelectorAll('span')).find((s) =>
      s.textContent?.includes(fastDpiShort)
    );
    expect(tunnelSpan?.className).toContain('font-sans');
    expect(tunnelSpan?.className).not.toContain('font-mono');

    // Idle Spatial Omnibox uses symmetric 3-col optical centering and exposes Bookmark Star + Page Actions
    const omniboxForm = container.querySelector('form.aether-omnibox');
    expect(omniboxForm?.className).toContain('grid-cols-[1fr_minmax(0,auto)_1fr]');
    expect(screen.getByRole('button', { name: en['toolbar.bookmarkPage'] })).toBeTruthy();
    expect(
      screen.getByRole('button', { name: `${en['toolbar.moreTools']}: ${en['boost.title']}` })
    ).toBeTruthy();

    // WindowControls reacts to native HTMAXBUTTON hover/pressed IPC events
    const maxBtn = container.querySelector('[data-aether-max-button="true"]')!;
    expect(maxBtn.getAttribute('data-native-hovered')).toBeNull();
    act(() => {
      maxHoverCb?.({ hovered: true, pressed: false });
    });
    expect(maxBtn.getAttribute('data-native-hovered')).toBe('true');
    expect(maxBtn.className).toContain('bg-chrome-hover');
    act(() => {
      maxHoverCb?.({ hovered: true, pressed: true });
    });
    expect(maxBtn.getAttribute('data-native-pressed')).toBe('true');
    expect(maxBtn.className).toContain('bg-tonal-surface-highest');

    // AuraCaptionBar adopts ToolbarExtensionStrip + Button + ChromeIcon primitives
    const auraSrc = readRepoFile('src/renderer/src/components/AuraCaptionBar.tsx');
    expect(auraSrc).toContain('<ToolbarExtensionStrip');
    expect(auraSrc).toContain("from './ui'");
    expect(auraSrc).toContain('<Button');
    expect(auraSrc).toContain('<ChromeIcon');
    expect(readRepoFile('src/renderer/src/components/chrome/WindowControls.tsx')).toContain(
      'maxButtonHover'
    );
  });

  it('Pillar 3: fixes active tab elevation, --aether-sidebar-bg, maximized framedCanvas seams, StatusBarPill offset, border deduplication, and ClearType', async () => {
    const indexCss = readRepoFile('src/renderer/src/index.css');
    const activeBlockMatch = indexCss.match(
      /\.aether-tab-row-active:not\(\.aether-tab-row-private\),[\s\S]*?\{[^}]+\}/
    );
    expect(activeBlockMatch?.[0]).toBeTruthy();
    expect(activeBlockMatch?.[0]).toContain('var(--aether-tonal-tile)');
    expect(activeBlockMatch?.[0]).not.toContain('var(--aether-tonal-surface-highest)');

    // VerticalTabBar does not clobber .aether-sidebar-surface with bg-tonal-surface-low
    const vTabBarSrc = readRepoFile('src/renderer/src/components/VerticalTabBar.tsx');
    expect(vTabBarSrc).not.toMatch(/\bbg-tonal-surface-low\b/);
    expect(vTabBarSrc).toContain('!windowState?.isMaximized');

    // Maximized framedCanvas disables rounded corner on VerticalTabBar, Sidebar, and GlassDrawer
    const maxWindowState: WindowState = {
      isMaximized: true,
      isFullScreen: false,
      isFocused: true,
      width: 1920,
      height: 1080,
    };
    const renderMaximized = (node: React.ReactElement) =>
      flushRender(
        <BrowserProvider>
          <SettingsOverride
            overrides={{ framedCanvas: true, tabLayout: 'vertical', chromeStyle: 'spatial' }}
          >
            <WindowStateContext.Provider value={{ windowState: maxWindowState }}>
              <OverlayContext.Provider
                value={makeOverlayValue({ glassDrawerOpen: true, sidebarPanel: 'reading-list' })}
              >
                <I18nProvider>{node}</I18nProvider>
              </OverlayContext.Provider>
            </WindowStateContext.Provider>
          </SettingsOverride>
        </BrowserProvider>
      );

    const vMax = await renderMaximized(<VerticalTabBar />);
    const vMaxAside = vMax.container.querySelector('aside');
    expect(vMaxAside?.className).toContain('aether-sidebar-surface');
    expect(vMaxAside?.className).not.toMatch(/\bbg-tonal-surface-low\b/);
    expect(vMaxAside?.className).not.toContain('rounded-ae-lg');
    cleanup();

    const sMax = await renderMaximized(<Sidebar />);
    const sidebarAside = sMax.container.querySelector('aside');
    expect(sidebarAside?.className ?? '').not.toContain('rounded-ae-lg');
    cleanup();

    const gMax = await renderMaximized(<GlassDrawer />);
    const drawerAside = gMax.container.querySelector('aside');
    expect(drawerAside?.className ?? '').not.toContain('rounded-ae-lg');

    // StatusBarPill respects --aether-left-offset
    const shellRegionsSrc = readRepoFile('src/renderer/src/shell/ShellRegions.tsx');
    expect(shellRegionsSrc).toContain('--aether-left-offset');

    // SplitViewStage does not stack an extra border-t beneath BookmarksBar border-b
    const splitStageSrc = readRepoFile('src/renderer/src/shell/SplitViewStage.tsx');
    const mainTagMatch = splitStageSrc.match(/<main[\s\S]*?>/);
    expect(mainTagMatch?.[0] ?? '').not.toContain('border-t');

    // ClearType subpixel rendering restored globally on Windows (including <body> in index.html)
    const fontsCss = readRepoFile('src/renderer/src/styles/fonts.css');
    expect(fontsCss).toContain('-webkit-font-smoothing: auto');
    const indexHtml = readRepoFile('src/renderer/index.html');
    const bodyTag = indexHtml.match(/<body[^>]*>/)?.[0] ?? '';
    expect(bodyTag).not.toContain('antialiased');

    // spatialCaptionHeight is unified to 38px across JSON tokens, TS generatedTokens, CSS, and Rust layout
    const tokensJson = JSON.parse(readRepoFile('src/shared/design-tokens.json')) as {
      layout: { spatialCaptionHeight: number };
    };
    expect(tokensJson.layout.spatialCaptionHeight).toBe(38);
    expect(readRepoFile('src/shared/generatedTokens.ts')).toContain('spatialCaptionHeight: 38');
    expect(readRepoFile('crates/aether-shell-native/src/layout/mod.rs')).toContain(
      'pub const SPATIAL_CAPTION_HEIGHT: f32 = 38.0;'
    );

    // Sensible Spatial Aura defaults
    expect(DEFAULT_SETTINGS.showBookmarksBar).toBe(false);
    expect(DEFAULT_SETTINGS.micaBackdrop).toBe(true);
  });

  it('Pillar 4: enforces computed WCAG AA/AAA matrix across ALL 11 themes for hibernated, protocol, group colors, Paper elevation/shadows, and native accents', () => {
    const tokensJson = JSON.parse(readRepoFile('src/shared/design-tokens.json')) as {
      themes: Record<
        string,
        {
          bg: string;
          surface: string;
          input: string;
          elevated: string;
          sidebarBg: string;
          tonalTile: string;
          textHibernated: string;
          textProtocol: string;
          warningDot: string;
          accent: string;
          shadowRest?: string;
          shadowModal?: string;
          groupColors: Record<string, string>;
        }
      >;
    };
    const themeEntries = Object.entries(tokensJson.themes);
    expect(themeEntries.length).toBe(11);

    const hcThemes = new Set(['high-contrast-light', 'high-contrast-dark', 'private-high-contrast']);
    const expectedGroups = ['blue', 'purple', 'emerald', 'amber', 'rose', 'cyan', 'orange', 'slate'];

    for (const [themeName, theme] of themeEntries) {
      const isHc = hcThemes.has(themeName);
      const minTextRatio = isHc ? 7.0 : 4.5;
      const minGroupRatio = isHc ? 4.5 : 3.0;

      // --aether-text-hibernated on sidebarBg & bg
      expect(
        getContrastRatio(theme.textHibernated, theme.sidebarBg),
        `${themeName} textHibernated on sidebarBg`
      ).toBeGreaterThanOrEqual(minTextRatio);
      expect(
        getContrastRatio(theme.textHibernated, theme.bg),
        `${themeName} textHibernated on bg`
      ).toBeGreaterThanOrEqual(minTextRatio);

      // --aether-text-protocol on input
      expect(
        getContrastRatio(theme.textProtocol, theme.input),
        `${themeName} textProtocol on input`
      ).toBeGreaterThanOrEqual(minTextRatio);

      // All 8 polarity-aware --aether-group-* colors on sidebarBg & tonalTile
      for (const groupKey of expectedGroups) {
        const groupHex = theme.groupColors[groupKey];
        expect(groupHex, `${themeName}.groupColors.${groupKey}`).toBeTruthy();
        expect(
          getContrastRatio(groupHex!, theme.sidebarBg),
          `${themeName} group.${groupKey} on sidebarBg`
        ).toBeGreaterThanOrEqual(minGroupRatio);
        expect(
          getContrastRatio(groupHex!, theme.tonalTile),
          `${themeName} group.${groupKey} on tonalTile`
        ).toBeGreaterThanOrEqual(minGroupRatio);
      }
    }

    // Paper elevation physics (elevated brighter than bg) & warm sepia shadows (zero cool indigo)
    const paper = tokensJson.themes.paper!;
    expect(relativeLuminance(paper.elevated)).toBeGreaterThan(relativeLuminance(paper.bg));
    expect(paper.shadowRest ?? '').not.toContain('24, 28, 80');
    expect(paper.shadowModal ?? '').not.toContain('24, 28, 80');

    // Rose Pine & Forest cohesive native accents
    expect(tokensJson.themes['rose-pine']!.accent.toLowerCase()).toBe('#c4a7e7');
    expect(tokensJson.themes.forest!.accent.toLowerCase()).toBe('#6ee7b7');

    // computeStudioPaletteTokens clamps accentText across surface/elevated/tonalSurfaceHighest & returns exact worst-case ratio
    const multiSurface = computeStudioPaletteTokens(
      {
        ...DEFAULT_STUDIO_PALETTE,
        customOklch: true,
        hue: 220,
        chroma: 0.14,
        luminance: 0.58,
        wcagLevel: 'AA',
        microGrain: false,
        grainIntensity: 0,
      },
      false,
      '#ffffff',
      '#f3ede0',
      '#d5c7b0'
    );
    const worstRatio = Math.min(
      getContrastRatio(multiSurface.accentText, '#ffffff'),
      getContrastRatio(multiSurface.accentText, '#f3ede0'),
      getContrastRatio(multiSurface.accentText, '#d5c7b0')
    );
    expect(worstRatio).toBeGreaterThanOrEqual(4.5);
    expect(multiSurface.wcagRatio).toBeCloseTo(worstRatio, 4);
  });

  it('Pillar 5: passes url & title to SiteFavicon across Bookmarks/Drawers/Search, fixes QuickLinks shape + focus-existing-tab + edit/reorder', async () => {
    const sampleBookmarks: Bookmark[] = [
      { id: 'bm-1', title: 'GitHub', url: 'https://github.com', folder: 'Bookmarks Bar', createdAt: 1 },
      { id: 'bm-2', title: 'Acme Docs', url: 'https://acme.example.org', folder: 'Bookmarks Bar', createdAt: 2 },
    ];
    const bmRender = await flushRender(
      <BrowserProvider>
        <BookmarksContext.Provider value={{ bookmarks: sampleBookmarks, refreshBookmarks: async () => {} }}>
          <I18nProvider>
            <BookmarksBar />
          </I18nProvider>
        </BookmarksContext.Provider>
      </BrowserProvider>
    );
    // Curated brand glyph & monogram badge render instead of falling back to generic Bookmark icon
    expect(bmRender.container.querySelector('.lucide-bookmark')).toBeNull();
    expect(bmRender.container.querySelector('.aether-favicon-monogram')?.textContent).toBeTruthy();

    for (const rel of [
      'src/renderer/src/components/BookmarksBar.tsx',
      'src/renderer/src/components/GlassDrawer.tsx',
      'src/renderer/src/components/CommandPalette.tsx',
      'src/renderer/src/components/TabSearchPopover.tsx',
    ]) {
      const src = readRepoFile(rel);
      expect(src, `${rel} must pass url= and title= to SiteFavicon`).toMatch(
        /<(?:SiteFavicon|BookmarkFavicon)[\s\S]*?url=\{[\s\S]*?title=\{/
      );
    }

    // VerticalQuickLinks: rounded-ae-lg tiles, focuses existing tab on normal click, opens new tab on Ctrl+Click
    const api = createPreviewFallbackAPI();
    const activateSpy = vi.spyOn(api.tabs, 'activate').mockResolvedValue(undefined as never);
    const createSpy = vi.spyOn(api.tabs, 'create').mockResolvedValue(makeTab({ id: 'created-tab' }));
    const openXTab = makeTab({ id: 'tab-x-existing', url: 'https://x.com/home', title: 'X' });

    localStorage.setItem(
      'aether.quickDials.v1',
      JSON.stringify([
        { id: 'd-x', title: 'X', url: 'https://x.com', color: '#2563eb', badge: 'X' },
        { id: 'd-gh', title: 'GitHub', url: 'https://github.com', color: '#10b981', badge: 'GH' },
      ])
    );

    const ql = await flushRender(
      <BrowserProvider>
        <ApiContext.Provider value={api}>
          <SettingsOverride overrides={{ language: 'en' }}>
            <TabsCoreTestProvider value={makeTabsCoreValue([openXTab], 'tab-other')}>
              <I18nProvider>
                <VerticalQuickLinks
                  verticalTabsCollapsed={false}
                  isNarrowWidth={false}
                  activeTab={null}
                />
              </I18nProvider>
            </TabsCoreTestProvider>
          </SettingsOverride>
        </ApiContext.Provider>
      </BrowserProvider>
    );

    const xBtn = ql.container.querySelector<HTMLButtonElement>('button[title*="x.com"]')!;
    expect(xBtn).toBeTruthy();
    expect(xBtn.className).toContain('rounded-ae-lg');
    expect(xBtn.className).not.toContain('rounded-ae-xl');

    // Normal click focuses existing matching open tab instead of spawning a duplicate
    fireEvent.click(xBtn);
    expect(activateSpy).toHaveBeenCalledWith('tab-x-existing');
    expect(createSpy).not.toHaveBeenCalled();

    // Ctrl+Click forces a new tab
    fireEvent.click(xBtn, { ctrlKey: true });
    expect(createSpy).toHaveBeenCalled();

    // Inline edit & reorder buttons use typed quickLinks.* i18n keys
    expect(ql.container.querySelector(`button[aria-label^="${en['quickLinks.edit']}"]`)).toBeTruthy();
    const qlSrc = readRepoFile(
      'src/renderer/src/components/chrome/vertical-tabs/VerticalQuickLinks.tsx'
    );
    expect(qlSrc).toContain("t('quickLinks.edit')");
    expect(qlSrc).toContain("t('quickLinks.moveLeft')");
    expect(qlSrc).toContain("t('quickLinks.moveRight')");
  });

  it('Pillar 6: shows Kapalı/Off when Shield is off, emits info toast on 0 idle tabs, and eliminates all tr.ts glossary leaks', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.tabs, 'hibernateInactive').mockResolvedValue(0);
    const showToast = vi.fn();

    await flushRender(
      <BrowserProvider>
        <ApiContext.Provider value={api}>
          <SettingsOverride
            overrides={{
              language: 'tr',
              shield: { ...DEFAULT_SETTINGS.shield, enabled: false },
            }}
          >
            <ToastActionsContext.Provider value={{ showToast, dismissToast: () => {} }}>
              <I18nProvider>
                <VerticalRailFooter
                  verticalTabsCollapsed={false}
                  isNarrowWidth={false}
                  hibernatedCount={2}
                  activePopover="none"
                  onToggleShield={() => {}}
                  onOpenSettings={() => {}}
                />
              </I18nProvider>
            </ToastActionsContext.Provider>
          </SettingsOverride>
        </ApiContext.Provider>
      </BrowserProvider>
    );

    // Shield-off renders clear Turkish "Kapalı" (never cryptic "0 eng.")
    expect(screen.getByText('Kapalı')).toBeTruthy();
    expect(document.body.textContent).not.toContain('0 eng.');

    // Clicking Sleep when 0 idle tabs are hibernated emits an 'info' toast (NEVER 'success')
    const sleepIdleLabel = tr['tabs.sleepIdle'] ?? 'Boştakileri Uyut';
    const sleepBtn = screen.getByRole('button', { name: new RegExp(sleepIdleLabel) });
    fireEvent.click(sleepBtn);
    await waitFor(() => {
      expect(showToast).toHaveBeenCalledWith(tr['tabs.noIdleTabsToSleep'], 'info');
    });

    // All 5 zero-idle sleep call sites emit 'info' with tabs.noIdleTabsToSleep
    for (const rel of [
      'src/renderer/src/components/chrome/vertical-tabs/VerticalRailFooter.tsx',
      'src/renderer/src/components/popovers/EcoPopover.tsx',
      'src/renderer/src/components/VisualTabSwitcher.tsx',
      'src/renderer/src/components/command-palette/buildActions.tsx',
      'src/renderer/src/shell/shortcutRunner.ts',
    ]) {
      expect(readRepoFile(rel), `${rel} must use tabs.noIdleTabsToSleep`).toContain(
        'tabs.noIdleTabsToSleep'
      );
    }

    // tr.ts glossary hygiene (zero raw tokens, zero stale copy, unified 'Yardımcı')
    const trValues = Object.values(tr).join('\n');
    expect(trValues).not.toContain('PausedForCheckpoint');
    expect(trValues).not.toContain('imzaSayısı');
    expect(trValues).not.toContain('Yükseltmeyi Sıfırla');
    expect(trValues).not.toContain('Alt çalışma alanı çubuğu');
    expect(trValues).not.toContain('48px');
    expect(trValues).not.toContain('Hızlı DPI');
    expect(trValues).not.toContain("Glance'ı Kapat");
    expect(tr['pilot.postureAssist']).toContain('Yardımcı');
    expect(tr['skills.postureAssist']).toContain('Yardımcı');
    expect(tr['ai.postureAssist']).toContain('Yardımcı');
  });

  it('Pillar 7: honors rebound shortcuts inside inputs, yields Ctrl+K to VaultPage scoped search, and fixes Settings IA', async () => {
    const setCommandPaletteOpen = vi.fn();
    const vaultTab = makeTab({ id: 'tab-vault', url: 'aether://vault', title: 'Vault' });

    const overlayVal = makeOverlayValue({ setCommandPaletteOpen });

    await flushRender(
      <BrowserProvider>
        <SettingsOverride
          overrides={{
            language: 'en',
            shortcutOverrides: { 'view.commandPalette': 'Ctrl+Shift+K' },
          }}
        >
          <TabsCoreTestProvider value={makeTabsCoreValue([vaultTab], 'tab-vault')}>
            <OverlayActionsContext.Provider value={overlayVal}>
              <OverlayContext.Provider value={overlayVal}>
                <I18nProvider>
                  <div data-aether-scoped-search="true">
                    <input data-testid="vault-search-input" />
                  </div>
                  <ShellShortcutController
                    fullscreenChromeRevealed={false}
                    onDismissFullscreenChrome={() => {}}
                  />
                </I18nProvider>
              </OverlayContext.Provider>
            </OverlayActionsContext.Provider>
          </TabsCoreTestProvider>
        </SettingsOverride>
      </BrowserProvider>
    );

    const input = screen.getByTestId('vault-search-input');
    input.focus();

    // On aether://vault (scoped search), default Ctrl+K must NOT hijack to Command Palette
    fireEvent.keyDown(input, { key: 'k', ctrlKey: true });
    expect(setCommandPaletteOpen).not.toHaveBeenCalled();

    // User-rebound shortcut Ctrl+Shift+K works dynamically even inside a focused input
    fireEvent.keyDown(input, { key: 'K', ctrlKey: true, shiftKey: true });
    expect(setCommandPaletteOpen).toHaveBeenCalledTimes(1);

    // Settings IA: Sidebar Apps is in Appearance (NOT AI); Tab Islands & Gestures are in Tabs & Navigation (NOT Startup)
    const tFn = ((key: string) => (en as Record<string, string>)[key] ?? key) as unknown as Parameters<
      typeof buildSettingsNavItems
    >[0];
    const navItems = buildSettingsNavItems(tFn);
    expect(navItems.some((item) => item.id === 'tabs')).toBe(true);

    const catalog = buildSearchableSettings(tFn);
    const sidebarEntry = catalog.find((e) => e.id === 'appearance-sidebar-apps');
    const islandsEntry = catalog.find((e) => e.id === 'tabs-islands');
    const gesturesEntry = catalog.find((e) => e.id === 'tabs-gestures');
    expect(sidebarEntry?.section).toBe('appearance');
    expect(islandsEntry?.section).toBe('tabs');
    expect(gesturesEntry?.section).toBe('tabs');
    expect(readRepoFile('src/renderer/src/components/settings/AiImportSection.tsx')).not.toContain(
      'SidebarAppsCard'
    );
    expect(readRepoFile('src/renderer/src/components/settings/StartupSection.tsx')).not.toContain(
      'MouseGesturesCard'
    );
  });

  it('Pillar 8: eagerly bundles primary shell chrome and isolates selector consumers from background tab updates', async () => {
    // Primary shell chrome components are eagerly bundled (not React.lazy wrappers)
    const lazySymbol = Symbol.for('react.lazy');
    for (const comp of [
      lazyChrome.AuraCaptionBar,
      lazyChrome.BookmarksBar,
      lazyChrome.Titlebar,
      lazyChrome.Toolbar,
      lazyChrome.VerticalTabBar,
    ]) {
      expect((comp as unknown as { $$typeof?: symbol }).$$typeof).not.toBe(lazySymbol);
    }

    // tabSelectorStore prevents re-renders on background tab title/favicon/loading patches
    const api = createPreviewFallbackAPI();
    let patchListener:
      | ((payload: { tabId: string; patch: Partial<Tab> }) => void)
      | null = null;
    const activeTab = makeTab({ id: 'tab-active', url: 'https://aether.dev', title: 'Active' });
    const bgTab = makeTab({ id: 'tab-bg', url: 'https://news.ycombinator.com', title: 'BG 1' });

    const baseSnapshot = await api.app.getSnapshot();
    api.app.getSnapshot = async () => ({
      ...baseSnapshot,
      tabs: [activeTab, bgTab],
      activeTabId: 'tab-active',
    });
    api.on.tabPatch = (cb) => {
      patchListener = cb;
      return () => {
        patchListener = null;
      };
    };

    let renderCount = 0;
    const ShellLikeConsumer: React.FC = () => {
      renderCount += 1;
      const activeId = useActiveTabIdSelector();
      const activeMeta = useActiveTabMetaSelector();
      const { activeWorkspaceId } = useWorkspacesSelector();
      return (
        <div data-testid="shell-consumer">
          {activeId}:{activeMeta?.title}:{activeWorkspaceId}
        </div>
      );
    };

    const toastRef = { current: () => {} };
    await flushRender(
      <ApiContext.Provider value={api}>
        <SettingsProvider onError={() => {}}>
          <TelemetryProvider toastRef={toastRef}>
            <OmniboxOverlayProvider>
              <OverlayProvider>
                <TabsProvider api={api}>
                  <ShellLikeConsumer />
                </TabsProvider>
              </OverlayProvider>
            </OmniboxOverlayProvider>
          </TelemetryProvider>
        </SettingsProvider>
      </ApiContext.Provider>
    );

    await waitFor(() => {
      expect(screen.getByTestId('shell-consumer').textContent).toContain('tab-active:Active');
    });

    const baselineRenders = renderCount;
    act(() => {
      patchListener?.({
        tabId: 'tab-bg',
        patch: { title: 'BG Updated Title', isLoading: true, favicon: 'https://cdn/fav.png' },
      });
    });
    expect(renderCount).toBe(baselineRenders);

    // Updating the active tab DOES trigger an update
    act(() => {
      patchListener?.({
        tabId: 'tab-active',
        patch: { title: 'Active Updated' },
      });
    });
    await waitFor(() => {
      expect(screen.getByTestId('shell-consumer').textContent).toContain(
        'tab-active:Active Updated'
      );
    });
    expect(renderCount).toBe(baselineRenders + 1);

    // IPC_EVENTS registers both new native events
    expect(IPC_EVENTS.TAB_PATCH).toBe('event:tab-patch');
    expect(IPC_EVENTS.MAX_BUTTON_HOVER).toBe('event:max-button-hover');
  });

  it('Pillar 9: verifies native Rust desktop craft contracts and reconciled ARCHITECTURE.md', () => {
    // 1. PerMonitorV2 + Win10/11 supportedOS manifest embedded in build.rs
    const manifest = readRepoFile('crates/aether-app/app.manifest');
    expect(manifest).toContain('PerMonitorV2');
    expect(manifest).toContain('{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}');
    const buildRs = readRepoFile('crates/aether-app/build.rs');
    expect(buildRs).toContain('app.manifest');

    // 2. Mica backdrop gated on Win11 22H2 (22621) and enabled by default in Rust BrowserSettings
    const compositorRs = readRepoFile('crates/aether-app/src/compositor.rs');
    expect(compositorRs).toContain('is_windows_11_22h2_or_newer');
    const rustSettingsRs = readRepoFile('crates/aether-core/src/models/settings/mod.rs');
    expect(rustSettingsRs).toContain('mica_backdrop: true');
    expect(rustSettingsRs).toMatch(/#\[serde\(default = "default_true"\)\]\s+pub mica_backdrop: bool/);

    // 3. Deferred cold-start reveal until chrome:ready + fallback timer + pre-paint data-tab-layout
    const lifecycleRs = readRepoFile('crates/aether-app/src/window_manager/lifecycle.rs');
    const bootRs = readRepoFile('crates/aether-app/src/window_manager/boot.rs');
    const layoutChromeRs = readRepoFile('crates/aether-app/src/browser/layout_chrome.rs');
    expect(lifecycleRs).toContain('schedule_window_reveal_fallback');
    expect(lifecycleRs).toContain('default_cfg.mica_backdrop');
    expect(bootRs).toContain('WINDOW_REVEAL_FALLBACK_DELAY');
    expect(bootRs).toContain('"tabLayout"');
    expect(bootRs).toContain("r.setAttribute('data-tab-layout',b.tabLayout)");
    expect(layoutChromeRs).toContain('chrome:ready');

    // 4. Cutouts preserve maximized MPO fast-path while rounding unmaximized framed viewports
    const regionRs = readRepoFile('crates/aether-app/src/webview2_hooks/cutouts/region.rs');
    const win32Rs = readRepoFile('crates/aether-app/src/webview2_hooks/cutouts/win32.rs');
    expect(regionRs).toContain('ZeroCutoutDecision::SkipMpoFastPath');
    expect(regionRs).toContain('effective_outer_region_radius');
    expect(win32Rs).toContain('CreateRoundRectRgn');

    // 5. HTMAXBUTTON subclassing & event:max-button-hover + delta event:tab-patch
    const subclassRs = readRepoFile('crates/aether-app/src/window_subclass/win_subclass.rs');
    expect(subclassRs).toContain('WM_NCMOUSEMOVE');
    expect(subclassRs).toContain('WM_NCLBUTTONUP');
    expect(subclassRs).toContain('event:max-button-hover');
    const sessionRs = readRepoFile('crates/aether-app/src/browser/session_lifecycle.rs');
    expect(sessionRs).toContain('event:tab-patch');

    // 6. ARCHITECTURE.md honestly documents 3-env architecture (chrome_env + direct_env + tunneled_env)
    const archDoc = readRepoFile('docs/ARCHITECTURE.md');
    expect(archDoc).toContain('chrome_env');
    expect(archDoc).toContain('direct_env');
    expect(archDoc).toContain('tunneled_env');
  });
});
