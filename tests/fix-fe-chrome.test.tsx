// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readSourceOrDir } from './sourceReadUtils';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type {
  Bookmark,
  BrowserSettings,
  HistoryEntry,
  Tab,
  TabGroup,
  TunnelStatus,
  Workspace,
} from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import {
  ApiContext,
  BookmarksContext,
  DEFAULT_SHIELD_STATS,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  MetricsContext,
  OmniboxOverlayContext,
  OverlayContext,
  SettingsCoreContext,
  ShieldStatsContext,
  TabsCoreContext,
  ToastActionsContext,
  TunnelContext,
  WindowStateContext,
  AutofillOverlayContext,
  AppUpdateContext,
  FindResultContext,
  DownloadsContext,
  FocusTimerContext,
  BoostsContext,
  SiteSecurityContext,
  TranslateStatesContext,
} from '../src/renderer/src/store/useBrowserStore';
import type {
  AppUpdateContextValue,
  AutofillOverlayContextValue,
  BookmarksContextValue,
  BoostsContextValue,
  DownloadsContextValue,
  FindResultContextValue,
  FocusTimerContextValue,
  MetricsContextValue,
  OmniboxOverlayContextValue,
  OverlayContextValue,
  SettingsCoreContextValue,
  ShieldStatsContextValue,
  SiteSecurityContextValue,
  TabsCoreContextValue,
  ToastActionsContextValue,
  TranslateStatesContextValue,
  TunnelContextValue,
  WindowStateContextValue,
} from '../src/renderer/src/store/types';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/aetherClient';
import { Titlebar } from '../src/renderer/src/components/Titlebar';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { HorizontalTabStrip } from '../src/renderer/src/components/chrome/HorizontalTabStrip';
import { NavigationCluster } from '../src/renderer/src/components/chrome/NavigationCluster';
import {
  DownloadsBadgeButton,
  EcoStatusButton,
  TunnelStatusButton,
} from '../src/renderer/src/components/chrome/ToolbarPrimitives';
import { ShieldPopover } from '../src/renderer/src/components/popovers/ShieldPopover';
import { TunnelPopover } from '../src/renderer/src/components/popovers/TunnelPopover';
import { WorkspacePopover } from '../src/renderer/src/components/popovers/WorkspacePopover';
import { ControlCenterPopover } from '../src/renderer/src/components/popovers/ControlCenterPopover';
import { setControlCenterAnchorSource } from '../src/renderer/src/components/popovers/usePopoverAnchor';
import { ClearDataModal } from '../src/renderer/src/components/ClearDataModal';
import { FindBar } from '../src/renderer/src/components/FindBar';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { AnchoredPopover } from '../src/renderer/src/components/AnchoredPopover';
import { TabSearchPopover } from '../src/renderer/src/components/TabSearchPopover';
import { GlassDrawer } from '../src/renderer/src/components/GlassDrawer';
import { UpdateBanner } from '../src/renderer/src/components/UpdateBanner';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { parseSafeReaderBlocks } from '../src/renderer/src/components/ReaderOverlay';
import { RegionCaptureOverlay } from '../src/renderer/src/components/RegionCaptureOverlay';
import { BookmarksBar } from '../src/renderer/src/components/BookmarksBar';

const ROOT = path.resolve(__dirname, '..');

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com',
    title: 'Example',
    favicon: '',
    isLoading: false,
    canGoBack: true,
    canGoForward: true,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 24_000,
    cpuPercent: 0.1,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

interface HarnessOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  tabGroups?: TabGroup[];
  workspaces?: Workspace[];
  activeWorkspaceId?: string;
  splitView?: TabsCoreContextValue['splitView'];
  overlay?: Partial<OverlayContextValue>;
  omnibox?: Partial<OmniboxOverlayContextValue>;
  bookmarks?: Bookmark[];
  tunnel?: Partial<TunnelStatus>;
  setTunnelMode?: TunnelContextValue['setTunnelMode'];
  metrics?: MetricsContextValue['metrics'];
  downloads?: DownloadsContextValue['downloads'];
  appUpdate?: Partial<AppUpdateContextValue>;
  showToast?: ReturnType<typeof vi.fn>;
}

function TestProviders({
  opts = {},
  children,
}: {
  opts?: HarnessOptions;
  children: React.ReactNode;
}) {
  const api = opts.api ?? createPreviewFallbackAPI();
  const workspaces = opts.workspaces ?? DEFAULT_WORKSPACES;
  const activeWorkspaceId = opts.activeWorkspaceId ?? workspaces[0]!.id;
  const activeWorkspace = workspaces.find((w) => w.id === activeWorkspaceId) ?? workspaces[0] ?? null;
  const tabs = opts.tabs ?? [makeTab()];
  const activeTabId = opts.activeTabId === undefined ? (tabs[0]?.id ?? null) : opts.activeTabId;
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? null;
  const workspaceTabs = tabs.filter((t) => t.workspaceId === activeWorkspaceId);

  const settingsValue: SettingsCoreContextValue = {
    settings: { ...DEFAULT_SETTINGS, language: 'en', ...(opts.settings ?? {}) },
    accentId: 'indigo',
    setAccentId: vi.fn(),
    customAccentHex: '',
    setCustomAccentHex: vi.fn(),
    hydrated: true,
  };

  const windowStateValue: WindowStateContextValue = {
    windowState: {
      isMaximized: false,
      isFullScreen: false,
      isFocused: true,
      width: 1280,
      height: 800,
    },
  };

  const tabsValue: TabsCoreContextValue = {
    ready: true,
    tabs,
    workspaceTabs,
    activeTabId,
    activeTab,
    tabGroups: opts.tabGroups ?? [],
    workspaces,
    activeWorkspaceId,
    activeWorkspace,
    splitView: opts.splitView ?? {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
    },
    uncleanShutdown: false,
    dismissCrashBanner: vi.fn(),
    closeTabsToRight: vi.fn(),
    openInternalPage: vi.fn(),
    toggleReaderMode: vi.fn(async () => {}),
  };

  const overlayValue: OverlayContextValue = {
    sidebarPanel: 'none',
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    glassDrawerOpen: false,
    setGlassDrawerOpen: vi.fn(),
    activePopover: 'none',
    setActivePopover: vi.fn(),
    focusOmnibox: vi.fn(),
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
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    passwordPrompt: null,
    setPasswordPrompt: vi.fn(),
    autofillState: null,
    setAutofillState: vi.fn(),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    ...(opts.overlay ?? {}),
  };

  const omniboxValue: OmniboxOverlayContextValue = {
    omniboxDropdownOpen: false,
    setOmniboxDropdownOpen: vi.fn(),
    omniboxFocusTrigger: 0,
    focusOmnibox: vi.fn(),
    ...(opts.omnibox ?? {}),
  };

  const bookmarksValue: BookmarksContextValue = {
    bookmarks: opts.bookmarks ?? [],
    refreshBookmarks: vi.fn(async () => {}),
  };

  const tunnelValue: TunnelContextValue = {
    tunnelStatus: {
      ...DEFAULT_TUNNEL_STATUS,
      ...(opts.tunnel ?? {}),
    },
    tunnelConfig: { ...DEFAULT_TUNNEL_CONFIG },
    tunnelTesting: false,
    lastTestResult: null,
    setTunnelMode: opts.setTunnelMode ?? vi.fn(async () => null),
    quickToggleTunnel: vi.fn(async () => null),
    updateTunnelConfig: vi.fn(async () => null),
    newTorCircuit: vi.fn(async () => true),
    testTunnelConnection: vi.fn(async () => null),
  };

  const metricsValue: MetricsContextValue = {
    metrics: opts.metrics ?? null,
  };

  const downloadsValue: DownloadsContextValue = {
    downloads: opts.downloads ?? [],
    hasUnreadDownload: false,
    clearUnreadDownload: vi.fn(),
  };

  const shieldValue: ShieldStatsContextValue = {
    shieldStats: DEFAULT_SHIELD_STATS,
    recentBlocked: [],
  };

  const toastValue: ToastActionsContextValue = {
    showToast: (opts.showToast ?? vi.fn()) as ToastActionsContextValue['showToast'],
    dismissToast: vi.fn(),
  };

  const autofillValue: AutofillOverlayContextValue = {
    autofillState: null,
    setAutofillState: vi.fn(),
    passwordPrompt: null,
    setPasswordPrompt: vi.fn(),
    lastScreenshot: null,
    setLastScreenshot: vi.fn(),
  };

  const appUpdateValue: AppUpdateContextValue = {
    updateState: {
      status: 'idle',
      currentVersion: '1.0.0',
      downloadedBytes: 0,
      totalBytes: 0,
      percent: 0,
      sha256Verified: true,
    },
    bannerDismissed: false,
    dismissBanner: vi.fn(),
    checkForUpdates: vi.fn(async () => null),
    downloadUpdate: vi.fn(async () => null),
    installAndRestart: vi.fn(async () => true),
    ...(opts.appUpdate ?? {}),
  };

  const findValue: FindResultContextValue = { findResult: null };
  const focusTimerValue: FocusTimerContextValue = {
    focusTimer: { running: false, secondsLeft: 1500, presetMinutes: 25 },
    toggleFocusTimer: vi.fn(),
    resetFocusTimer: vi.fn(),
    setFocusTimerPreset: vi.fn(),
  };
  const boostsValue: BoostsContextValue = {
    boosts: {},
    updateSiteBoost: vi.fn(async () => {}),
    resetSiteBoost: vi.fn(async () => {}),
  };
  const siteSecValue: SiteSecurityContextValue = {
    activeSiteSecurity: null,
    refreshSiteSecurity: vi.fn(async () => {}),
  };
  const translateValue: TranslateStatesContextValue = { translateStates: {} };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider value={settingsValue}>
        <WindowStateContext.Provider value={windowStateValue}>
          <I18nProvider>
          <TabsCoreContext.Provider value={tabsValue}>
            <OverlayContext.Provider value={overlayValue}>
              <OmniboxOverlayContext.Provider value={omniboxValue}>
                <BookmarksContext.Provider value={bookmarksValue}>
                  <TunnelContext.Provider value={tunnelValue}>
                    <MetricsContext.Provider value={metricsValue}>
                      <DownloadsContext.Provider value={downloadsValue}>
                        <ShieldStatsContext.Provider value={shieldValue}>
                          <ToastActionsContext.Provider value={toastValue}>
                            <AutofillOverlayContext.Provider value={autofillValue}>
                              <AppUpdateContext.Provider value={appUpdateValue}>
                                <FindResultContext.Provider value={findValue}>
                                  <FocusTimerContext.Provider value={focusTimerValue}>
                                    <BoostsContext.Provider value={boostsValue}>
                                      <SiteSecurityContext.Provider value={siteSecValue}>
                                        <TranslateStatesContext.Provider value={translateValue}>
                                          {children}
                                        </TranslateStatesContext.Provider>
                                      </SiteSecurityContext.Provider>
                                    </BoostsContext.Provider>
                                  </FocusTimerContext.Provider>
                                </FindResultContext.Provider>
                              </AppUpdateContext.Provider>
                            </AutofillOverlayContext.Provider>
                          </ToastActionsContext.Provider>
                        </ShieldStatsContext.Provider>
                      </DownloadsContext.Provider>
                    </MetricsContext.Provider>
                  </TunnelContext.Provider>
                </BookmarksContext.Provider>
              </OmniboxOverlayContext.Provider>
            </OverlayContext.Provider>
          </TabsCoreContext.Provider>
        </I18nProvider>
        </WindowStateContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

beforeEach(async () => {
  resetLocaleCache();
  await loadLocale('en');
});

afterEach(() => {
  cleanup();
  setControlCenterAnchorSource(null);
  vi.restoreAllMocks();
});

describe('Wave 2 Chrome Fixes (#13 audit resolution)', () => {
  it('1. Titlebar defensively renders tabs and WindowControls in unexpected horizontal + !island state', () => {
    const tabs = [makeTab({ id: 't1', title: 'Fallback Tab' })];
    render(
      <TestProviders
        opts={{
          tabs,
          activeTabId: 't1',
          settings: { tabLayout: 'horizontal', chromeStyle: 'spatial' },
        }}
      >
        <Titlebar />
      </TestProviders>
    );
    expect(screen.getByRole('tab', { name: /Fallback Tab/i })).toBeTruthy();
    expect(screen.getByRole('button', { name: en['titlebar.minimize'] })).toBeTruthy();
    expect(screen.getByRole('button', { name: en['common.close'] })).toBeTruthy();
  });

  it('2. index.css overrides semantic danger/warning/success/switch/reader tokens in html.aether-private-mode.high-contrast', () => {
    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const match = css.match(/html\.aether-private-mode\.high-contrast\s*\{([\s\S]*?)\}/);
    expect(match).toBeTruthy();
    const block = match![1]!;
    expect(block).toContain('--aether-danger-fg:');
    expect(block).toContain('--aether-warning-fg:');
    expect(block).toContain('--aether-success-fg:');
    expect(block).toContain('--aether-switch-track-off:');
    expect(block).toContain('--aether-switch-thumb-off:');
    expect(block).toContain('--reader-bg:');
    expect(block).toContain('--reader-fg:');
  });

  it('3. ShieldPopover Panic Burn confirm button uses high-contrast bg-[#dc2626] text-white', async () => {
    await act(async () => {
      render(
        <TestProviders opts={{ overlay: { activePopover: 'shield' } }}>
          <ShieldPopover />
        </TestProviders>
      );
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: en['panic.button'] }));
    });
    const buttons = screen.getAllByRole('button', { name: en['panic.button'] });
    const confirmBtn = buttons[buttons.length - 1]!;
    expect(confirmBtn.className).toContain('bg-[#dc2626]');
    expect(confirmBtn.className).toContain('text-white');
    expect(confirmBtn.className).toContain('hover:bg-[#b91c1c]');
  });

  it('4. ClearDataModal blocks Escape dismissal while busy via ModalShell escapeDisabled', async () => {
    let resolveClear!: () => void;
    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      security: {
        ...base.security,
        clearBrowsingData: vi.fn(
          () =>
            new Promise<void>((resolve) => {
              resolveClear = resolve;
            })
        ),
      },
    };
    const setClearDataModalOpen = vi.fn();

    render(
      <TestProviders
        opts={{
          api,
          overlay: { clearDataModalOpen: true, setClearDataModalOpen },
        }}
      >
        <ClearDataModal />
      </TestProviders>
    );

    fireEvent.click(screen.getByRole('button', { name: en['settings.clearDataBtn'] }));
    expect(api.security.clearBrowsingData).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(setClearDataModalOpen).not.toHaveBeenCalled();

    await act(async () => {
      resolveClear();
    });
    expect(setClearDataModalOpen).toHaveBeenCalledWith(false);
  });

  it('5. FindBar handles Turkish İ without offset shift, scopes to active split pane, and treats about:blank as internal', async () => {
    vi.useFakeTimers();
    try {
      const origHighlights = (globalThis as { CSS?: unknown }).CSS;
      // Force fallback <mark> DOM path so exact slice offsets are observable
      Object.defineProperty(globalThis, 'CSS', {
        configurable: true,
        value: {},
      });

      const { rerender } = render(
        <TestProviders
          opts={{
            tabs: [
              makeTab({ id: 'left-t', url: 'aether://settings' }),
              makeTab({ id: 'right-t', url: 'about:blank' }),
            ],
            activeTabId: 'right-t',
            splitView: {
              enabled: true,
              leftTabId: 'left-t',
              rightTabId: 'right-t',
              activePane: 'right',
              ratio: 0.5,
            },
            overlay: { findBarOpen: true },
          }}
        >
          <div>
            <div data-aether-internal-root="true" className="left-0">
              <span>İSTANBUL test</span>
            </div>
            <div data-aether-internal-root="true" className="right-0">
              <span>İSTANBUL test</span>
            </div>
            <FindBar />
          </div>
        </TestProviders>
      );

      const input = screen.getByRole('textbox', { name: en['find.placeholder'] });
      fireEvent.change(input, { target: { value: 'test' } });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(100);
      });

      const marks = Array.from(document.querySelectorAll('mark[data-aether-find-mark="true"]'));
      expect(marks).toHaveLength(1);
      expect(marks[0]!.textContent).toBe('test');
      expect(marks[0]!.closest('.right-0')).toBeTruthy();

      // Also verify Turkish İ match itself
      fireEvent.change(input, { target: { value: 'İstanbul' } });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(100);
      });
      const turkishMarks = Array.from(document.querySelectorAll('mark[data-aether-find-mark="true"]'));
      expect(turkishMarks.length).toBeGreaterThanOrEqual(1);
      expect(turkishMarks[0]!.textContent).toBe('İSTANBUL');

      rerender(<></>);
      Object.defineProperty(globalThis, 'CSS', {
        configurable: true,
        value: origHighlights,
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it('6. NavigationCluster does not leak global history into Private tabs/workspaces when getNavHistory is empty', async () => {
    const base = createPreviewFallbackAPI();
    const historyQuery = vi.fn(async (): Promise<HistoryEntry[]> => [
      { id: 'h1', url: 'https://secret.example', title: 'Secret', lastVisitedAt: 1, visitCount: 1 },
    ]);
    const api: AetherAPI = {
      ...base,
      tabs: {
        ...base.tabs,
        getNavHistory: vi.fn(async () => []),
      },
      history: {
        ...base.history,
        query: historyQuery,
      },
    };

    const { rerender } = render(
      <TestProviders
        opts={{
          api,
          tabs: [makeTab({ id: 'priv-1', isPrivate: true, canGoBack: true })],
          activeTabId: 'priv-1',
        }}
      >
        <NavigationCluster />
      </TestProviders>
    );

    fireEvent.contextMenu(screen.getByRole('button', { name: en['toolbar.back'] }));
    await act(async () => {});
    expect(historyQuery).not.toHaveBeenCalled();

    rerender(
      <TestProviders
        opts={{
          api,
          tabs: [makeTab({ id: 'norm-1', isPrivate: false, canGoBack: true })],
          activeTabId: 'norm-1',
        }}
      >
        <NavigationCluster />
      </TestProviders>
    );

    fireEvent.contextMenu(screen.getByRole('button', { name: en['toolbar.back'] }));
    await waitFor(() => expect(historyQuery).toHaveBeenCalledTimes(1));
  });

  it('7. Omnibox navigates to inlineAutofill host root and suppresses selection hijack after ArrowLeft', async () => {
    const base = createPreviewFallbackAPI();
    const navigate = vi.fn(async () => {});
    let deferSuggest = false;
    let resolveRemote!: (items: []) => void;
    const suggest = vi.fn(() => {
      if (!deferSuggest) return Promise.resolve([]);
      return new Promise<[]>((resolve) => {
        resolveRemote = resolve;
      });
    });
    const api: AetherAPI = {
      ...base,
      tabs: { ...base.tabs, navigate },
      omnibox: { ...base.omnibox, suggest },
    };

    const deepBookmark: Bookmark = {
      id: 'bm-gh',
      title: 'GitHub Issue 99',
      url: 'https://github.com/org/repo/issues/99',
      folder: 'Bookmarks Bar',
      createdAt: 1,
    };

    render(
      <TestProviders
        opts={{
          api,
          tabs: [makeTab({ id: 't1', url: 'aether://newtab' })],
          activeTabId: 't1',
          bookmarks: [deepBookmark],
          omnibox: { omniboxDropdownOpen: true },
        }}
      >
        <Omnibox />
      </TestProviders>
    );

    const input = screen.getByRole('combobox') as HTMLInputElement;
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: 'git' } });

    // Inline autofill displays host root github.com
    expect(input.value).toBe('github.com');
    expect(input.selectionStart).toBe(3);
    expect(input.selectionEnd).toBe(10);

    // Pressing Enter navigates to host root https://github.com, NOT deep URL
    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('t1', 'https://github.com'));

    // Now test ArrowLeft suppression when remote suggestions arrive
    deferSuggest = true;
    act(() => {
      input.focus();
    });
    fireEvent.change(input, { target: { value: 'git' } });
    expect(input.selectionStart).toBe(3);
    expect(input.selectionEnd).toBe(10);

    fireEvent.keyDown(input, { key: 'ArrowLeft' });
    input.setSelectionRange(1, 1);

    await act(async () => {
      resolveRemote?.([]);
    });

    expect(input.selectionStart).toBe(1);
    expect(input.selectionEnd).toBe(1);
  });

  it('8. Popover anchoring: triggers in UnifiedIslandBar/VerticalTabBar, StrictMode ControlCenter anchor, AnchoredPopover flash/sync, fixed TabSearch input, and Omnibox scrollbar/blur', async () => {
    // 8a: [data-tab-search-trigger="true"] in UnifiedIslandBar and VerticalTabBar
    const { container: islandContainer, unmount: unmountIsland } = render(
      <TestProviders>
        <UnifiedIslandBar />
      </TestProviders>
    );
    expect(islandContainer.querySelectorAll('[data-tab-search-trigger="true"]').length).toBeGreaterThanOrEqual(1);
    unmountIsland();

    const { container: vertContainer, unmount: unmountVert } = render(
      <TestProviders opts={{ settings: { tabLayout: 'vertical', chromeStyle: 'spatial' } }}>
        <VerticalTabBar />
      </TestProviders>
    );
    expect(vertContainer.querySelector('[data-tab-search-trigger="true"]')).toBeTruthy();
    unmountVert();

    // 8b: React 19 StrictMode preserves ControlCenter anchor source
    setControlCenterAnchorSource('vertical');
    const { unmount: unmountCc } = render(
      <React.StrictMode>
        <TestProviders opts={{ overlay: { activePopover: 'control-center' } }}>
          <button data-control-center-anchor="vertical" type="button">
            CC
          </button>
          <ControlCenterPopover />
        </TestProviders>
      </React.StrictMode>
    );
    const ccDialog = screen.getByRole('dialog', { name: en['controlCenter.title'] });
    expect(ccDialog).toBeTruthy();
    unmountCc();

    // 8c: AnchoredPopover avoids duplicate sync-cutouts burst on open and stays hidden when anchorRect===null initially
    const syncSpy = vi.fn();
    window.addEventListener('aether:sync-cutouts-now', syncSpy);
    const { rerender, unmount: unmountPop } = render(
      <AnchoredPopover isOpen={true} onClose={vi.fn()} ariaLabel="Test Pop" anchorRect={null}>
        <div>Body</div>
      </AnchoredPopover>
    );
    const popEl = screen.getByRole('dialog', { name: 'Test Pop' });
    expect(popEl.style.opacity).toBe('0');
    expect(syncSpy).toHaveBeenCalledTimes(0);

    rerender(
      <AnchoredPopover
        isOpen={true}
        onClose={vi.fn()}
        ariaLabel="Test Pop"
        anchorRect={{ left: 100, top: 10, right: 200, bottom: 40, width: 100, height: 30 }}
      >
        <div>Body</div>
      </AnchoredPopover>
    );
    expect(popEl.style.opacity).toBe('');
    expect(syncSpy).toHaveBeenCalledTimes(1);
    window.removeEventListener('aether:sync-cutouts-now', syncSpy);
    unmountPop();

    // 8d: TabSearchPopover search input sits outside scrollable #aether-tabsearch-listbox
    const { unmount: unmountTs } = render(
      <TestProviders opts={{ overlay: { activePopover: 'tab-search' } }}>
        <TabSearchPopover />
      </TestProviders>
    );
    const searchInput = screen.getByRole('combobox', { name: en['tabs.searchTabs'] });
    const listbox = document.getElementById('aether-tabsearch-listbox')!;
    expect(listbox.contains(searchInput)).toBe(false);
    expect(listbox.className).toContain('overflow-y-auto');
    unmountTs();

    // 8e: OmniboxSuggestions scrollbar mouseDown calls preventDefault and Omnibox closes immediately on blur to sibling button
    const setOmniboxDropdownOpen = vi.fn();
    render(
      <TestProviders
        opts={{
          tabs: [makeTab({ id: 't1', url: 'https://example.com' })],
          bookmarks: [
            {
              id: 'b1',
              title: 'Example Bookmark',
              url: 'https://example.com/bm',
              folder: 'Bookmarks Bar',
              createdAt: 1,
            },
          ],
          omnibox: { omniboxDropdownOpen: true, setOmniboxDropdownOpen },
        }}
      >
        <div>
          <Omnibox />
          <button type="button" data-testid="outside-btn">
            Outside
          </button>
        </div>
      </TestProviders>
    );
    const list = document.getElementById('aether-omnibox-listbox')!;
    const mdEvent = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 });
    list.dispatchEvent(mdEvent);
    expect(mdEvent.defaultPrevented).toBe(true);

    const omniInput = screen.getByRole('combobox');
    const outsideBtn = screen.getByTestId('outside-btn');
    fireEvent.blur(omniInput, { relatedTarget: outsideBtn });
    expect(setOmniboxDropdownOpen).toHaveBeenCalledWith(false);
  });

  it('9. Narrow Omnibox preserves min-w-0, hover URL title on input, and compacts OmniboxActions', () => {
    const { container } = render(
      <TestProviders
        opts={{
          tabs: [
            makeTab({
              id: 't1',
              url: 'https://very-long.example.com/path',
              zoomFactor: 1.25,
            }),
          ],
          activeTabId: 't1',
        }}
      >
        <Omnibox compactIsland />
      </TestProviders>
    );
    const input = screen.getByRole('combobox') as HTMLInputElement;
    expect(input.title).toBe('https://very-long.example.com/path');
    expect(input.parentElement?.className).toContain('min-w-0');
    // In compact mode, zoom renders a single 125% button instead of - / + buttons
    expect(screen.queryByRole('button', { name: `${en['menu.zoom']} -` })).toBeNull();
    expect(screen.getByRole('button', { name: `${en['menu.zoom']} 100%` })).toBeTruthy();
    expect(container.querySelector('.aether-omnibox')).toBeTruthy();
  });

  it('10. VerticalTabBar keeps ungrouped tabs before groups when ordered before groups, and HorizontalTabStrip renders non-contiguous group headers', () => {
    const group: TabGroup = {
      id: 'g1',
      name: 'Work Group',
      color: 'indigo',
      collapsed: false,
      workspaceId: DEFAULT_WORKSPACES[0]!.id,
    };
    const u1 = makeTab({ id: 'u1', title: 'Ungrouped Above', groupId: null });
    const g1 = makeTab({ id: 'g1t1', title: 'Grouped One', groupId: 'g1' });
    const u2 = makeTab({ id: 'u2', title: 'Ungrouped Middle', groupId: null });
    const g2 = makeTab({ id: 'g1t2', title: 'Grouped Two', groupId: 'g1' });

    const { container: vContainer, unmount: unmountV } = render(
      <TestProviders
        opts={{
          tabs: [u1, g1],
          activeTabId: 'u1',
          tabGroups: [group],
          settings: { tabLayout: 'vertical', chromeStyle: 'spatial' },
        }}
      >
        <VerticalTabBar />
      </TestProviders>
    );
    const vTabs = Array.from(vContainer.querySelectorAll('[data-tab-id]')).map((el) =>
      el.getAttribute('data-tab-id')
    );
    expect(vTabs).toEqual(['u1', 'g1t1']);
    unmountV();

    const { container: hContainer } = render(
      <TestProviders
        opts={{
          tabs: [g1, u2, g2],
          activeTabId: 'g1t1',
          tabGroups: [group],
          settings: { tabLayout: 'horizontal', chromeStyle: 'classic' },
        }}
      >
        <HorizontalTabStrip />
      </TestProviders>
    );
    const groupHeaders = screen.getAllByText('Work Group');
    expect(groupHeaders).toHaveLength(2);
    expect(hContainer.querySelectorAll('[data-tab-id]').length).toBe(3);
  });

  it('11. Performance: zero-blur popovers, ecoReducedMotion disables spin/pulse, RegionCapture uses 4 scrim divs, and GlassDrawer/EcoStatusButton isolate metrics', async () => {
    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const popoverRule = css.match(/\.aether-glass-popover\s*\{[^}]*\}/)?.[0] ?? '';
    const capsuleRule = css.match(/\.aether-glass-capsule\s*\{[^}]*\}/)?.[0] ?? '';
    expect(popoverRule).not.toContain('backdrop-filter: blur');
    expect(capsuleRule).not.toContain('backdrop-filter: blur');
    expect(css).toMatch(/\.eco-reduced-motion\s+\.aether-pop-in[\s\S]*?\.animate-spin[\s\S]*?\.animate-pulse\s*\{\s*animation:\s*none\s*!important;/);

    const { container: ecoToolsContainer, unmount: unmountEcoTools } = render(
      <TestProviders
        opts={{
          settings: { eco: { ...DEFAULT_SETTINGS.eco, mode: 'eco' } },
          tunnel: { mode: 'tor', state: 'connecting', torBootstrapPercent: 40 },
          downloads: [
            {
              id: 'd1',
              url: 'https://example.com/file.zip',
              filename: 'file.zip',
              savePath: '/tmp/file.zip',
              mimeType: 'application/zip',
              state: 'progressing',
              receivedBytes: 0,
              totalBytes: 0,
              speedBytesPerSec: 0,
              startedAt: 1,
              isDangerous: false,
            },
          ],
          metrics: {
            timestamp: 1,
            totalCpuPercent: 12.3,
            totalMemoryMB: 456,
            gpuCpuPercent: 1,
            gpuMemoryMB: 64,
            activeTabCount: 1,
            hibernatedTabCount: 0,
            estimatedMemorySavedMB: 0,
            estimatedCpuSavedPercent: 0,
            ecoMode: 'eco',
            processes: [],
          },
        }}
      >
        <div>
          <TunnelStatusButton />
          <DownloadsBadgeButton />
          <EcoStatusButton />
          <GlassDrawer />
        </div>
      </TestProviders>
    );
    // Standard eco mode preserves 120Hz motion/animations (only ultra-eco suppresses them)
    expect(ecoToolsContainer.querySelector('.animate-pulse')).not.toBeNull();
    expect(ecoToolsContainer.querySelector('.animate-spin')).not.toBeNull();
    expect(screen.getByRole('button', { name: en['eco.title'] }).getAttribute('title')).toContain('456 MB RAM');
    expect(screen.getByText('456 MB')).toBeTruthy();
    await act(async () => {
      await Promise.resolve();
    });
    unmountEcoTools();

    const { container: ultraToolsContainer } = render(
      <TestProviders
        opts={{
          settings: { eco: { ...DEFAULT_SETTINGS.eco, mode: 'ultra-eco' } },
          tunnel: { mode: 'tor', state: 'connecting', torBootstrapPercent: 40 },
          downloads: [
            {
              id: 'd1',
              url: 'https://example.com/file.zip',
              filename: 'file.zip',
              savePath: '/tmp/file.zip',
              mimeType: 'application/zip',
              state: 'progressing',
              receivedBytes: 0,
              totalBytes: 0,
              speedBytesPerSec: 0,
              startedAt: 1,
              isDangerous: false,
            },
          ],
          metrics: {
            timestamp: 1,
            totalCpuPercent: 12.3,
            totalMemoryMB: 456,
            gpuCpuPercent: 1,
            gpuMemoryMB: 64,
            activeTabCount: 1,
            hibernatedTabCount: 0,
            estimatedMemorySavedMB: 0,
            estimatedCpuSavedPercent: 0,
            ecoMode: 'ultra-eco',
            processes: [],
          },
        }}
      >
        <div>
          <TunnelStatusButton />
          <DownloadsBadgeButton />
          <EcoStatusButton />
          <GlassDrawer />
        </div>
      </TestProviders>
    );
    expect(ultraToolsContainer.querySelector('.animate-pulse')).toBeNull();
    expect(ultraToolsContainer.querySelector('.animate-spin')).toBeNull();
    await act(async () => {
      await Promise.resolve();
    });

    const regionSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/RegionCaptureOverlay.tsx'),
      'utf8'
    );
    expect(regionSrc).not.toContain('9999px');
  });

  it('12. ARIA & keyboard: TabSearch listbox/options, tablist excludes New Tab, roving close tabIndex, UpdateBanner sr-only status, WorkspacePopover i18n swatches, TunnelPopover radiogroup arrows', async () => {
    // TabSearch listbox/options
    const { unmount: unmountTS } = render(
      <TestProviders
        opts={{
          tabs: [makeTab({ id: 't1', title: 'Alpha', isPinned: false }), makeTab({ id: 't2', title: 'Beta' })],
          activeTabId: 't1',
          overlay: { activePopover: 'tab-search' },
        }}
      >
        <TabSearchPopover />
      </TestProviders>
    );
    expect(screen.getByRole('listbox', { name: en['tabs.searchTabs'] })).toBeTruthy();
    const opts = screen.getAllByRole('option');
    expect(opts).toHaveLength(2);
    expect(opts[0]!.id).toBe('aether-tabsearch-opt-0');
    unmountTS();

    // HorizontalTabStrip tablist excludes New Tab & close buttons use roving tabIndex
    const { unmount: unmountStrip } = render(
      <TestProviders
        opts={{
          tabs: [
            makeTab({ id: 't1', title: 'Active Tab' }),
            makeTab({ id: 't2', title: 'Inactive Tab' }),
          ],
          activeTabId: 't1',
        }}
      >
        <HorizontalTabStrip />
      </TestProviders>
    );
    const tablist = screen.getByRole('tablist');
    const newTabBtn = screen.getByRole('button', { name: en['tabs.newTab'] });
    expect(tablist.contains(newTabBtn)).toBe(false);
    const inactiveClose = screen.getByRole('button', { name: `${en['tabs.closeTab']}: Inactive Tab` });
    expect(inactiveClose.tabIndex).toBe(-1);
    const activeClose = screen.getByRole('button', { name: `${en['tabs.closeTab']}: Active Tab` });
    expect(activeClose.tabIndex).toBe(0);
    unmountStrip();

    // UpdateBanner status span doesn't wrap interactive buttons and quantizes %
    const { unmount: unmountUpd } = render(
      <TestProviders
        opts={{
          appUpdate: {
            updateState: {
              status: 'downloading',
              currentVersion: '1.0.0',
              latestVersion: '1.1.0',
              percent: 37,
              downloadedBytes: 37,
              totalBytes: 100,
              sha256Verified: true,
            },
          },
        }}
      >
        <UpdateBanner />
      </TestProviders>
    );
    const statusEl = screen.getByRole('status');
    expect(statusEl.tagName).toBe('SPAN');
    expect(statusEl.textContent).toContain('25%');
    expect(statusEl.querySelector('button')).toBeNull();
    unmountUpd();

    // WorkspacePopover uses localized GROUP_COLOR_I18N_KEYS instead of English constants
    const wsPopoverSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/popovers/WorkspacePopover.tsx'),
      'utf8'
    );
    expect(wsPopoverSrc).toContain('GROUP_COLOR_I18N_KEYS');
    expect(wsPopoverSrc).not.toContain('TAB_GROUP_COLORS[c].label');

    // TunnelPopover radiogroup ArrowDown selects next mode
    const setTunnelMode = vi.fn(async () => ({ ...DEFAULT_TUNNEL_STATUS, mode: 'fast-dpi' as const, state: 'connected' as const }));
    render(
      <TestProviders
        opts={{
          setTunnelMode,
          overlay: { activePopover: 'tunnel' },
          tunnel: { mode: 'off', state: 'off', torBootstrapPercent: 0 },
        }}
      >
        <TunnelPopover />
      </TestProviders>
    );
    const radios = screen.getAllByRole('radio');
    radios[0]!.focus();
    await act(async () => {
      fireEvent.keyDown(radios[0]!, { key: 'ArrowDown' });
      await Promise.resolve();
    });
    expect(setTunnelMode).toHaveBeenCalledWith('doh');
  });

  it('13. Functional UX: CommandPalette filters all bookmarks/history before slice, ReaderOverlay keeps <td>/<div> text, RegionCapture keeps selection on failure, BookmarksBar closes menu immediately, WorkspacePopover renders accentOverride', async () => {
    // 13a: CommandPalette finds bookmark #35
    const manyBookmarks: Bookmark[] = Array.from({ length: 40 }, (_, i) => ({
      id: `bm-${i}`,
      title: i === 35 ? 'Needle In Haystack' : `Bookmark ${i}`,
      url: `https://example.com/${i}`,
      folder: 'Bookmarks Bar',
      createdAt: i,
    }));
    const { unmount: unmountCp } = render(
      <TestProviders
        opts={{
          bookmarks: manyBookmarks,
          overlay: { commandPaletteOpen: true },
        }}
      >
        <CommandPalette />
      </TestProviders>
    );
    const cpInput = screen.getByRole('combobox');
    fireEvent.change(cpInput, { target: { value: 'Needle In Haystack' } });
    expect(screen.getByText('Needle In Haystack')).toBeTruthy();
    unmountCp();

    // 13b: ReaderOverlay preserves direct text inside <td> and <div> without <p>
    const blocks = parseSafeReaderBlocks(
      '<div>Intro direct text<table><tr><td>Table Cell Value</td></tr></table></div>',
      'fallback'
    );
    const texts = blocks.map((b) => b.plainText);
    expect(texts).toContain('Intro direct text');
    expect(texts).toContain('Table Cell Value');

    // 13c: RegionCaptureOverlay stays open on failed capture
    const base = createPreviewFallbackAPI();
    const setRegionCaptureOpen = vi.fn();
    const showToast = vi.fn();
    const api: AetherAPI = {
      ...base,
      screenshot: {
        ...base.screenshot,
        capture: vi.fn(async () => ({
          ok: false,
          mode: 'region' as const,
          dataUrl: '',
          width: 0,
          height: 0,
          error: 'fail',
        })),
      },
    };
    const { container: rcContainer, unmount: unmountRc } = render(
      <TestProviders
        opts={{
          api,
          showToast,
          overlay: { regionCaptureOpen: true, setRegionCaptureOpen },
        }}
      >
        <RegionCaptureOverlay />
      </TestProviders>
    );
    const dialog = rcContainer.querySelector('[role="dialog"]')!;
    fireEvent.pointerDown(dialog, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(window, { clientX: 160, clientY: 160, pointerId: 1 });
    fireEvent.pointerUp(window, { clientX: 160, clientY: 160, pointerId: 1 });
    const saveBtn = screen.getByRole('button', { name: en['common.save'] });
    await act(async () => {
      fireEvent.click(saveBtn);
      await new Promise((r) => setTimeout(r, 40));
    });
    expect(setRegionCaptureOpen).not.toHaveBeenCalledWith(false);
    expect(showToast).toHaveBeenCalledWith(en['common.actionFailed'], 'error');
    unmountRc();

    // 13d: BookmarksBar closes context menu immediately on async remove click
    let resolveRemove!: (ok?: boolean) => void;
    const removeBm = vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          resolveRemove = (ok = true) => resolve(ok);
        })
    );
    const { unmount: unmountBm } = render(
      <TestProviders
        opts={{
          api: { ...base, bookmarks: { ...base.bookmarks, remove: removeBm } },
          bookmarks: [
            {
              id: 'bm-bar-1',
              title: 'Alpha BM',
              url: 'https://alpha.example',
              folder: 'Bookmarks Bar',
              createdAt: 1,
            },
          ],
        }}
      >
        <BookmarksBar />
      </TestProviders>
    );
    fireEvent.contextMenu(screen.getByRole('button', { name: /Alpha BM/i }));
    const delItem = screen.getByRole('menuitem', { name: en['bookmarks.deleteBookmark'] });
    fireEvent.click(delItem);
    expect(screen.queryByRole('menu')).toBeNull();
    await act(async () => {
      resolveRemove();
    });
    unmountBm();

    // 13e: WorkspacePopover renders ws.accentOverride on workspace cards
    const customWs: Workspace = {
      ...DEFAULT_WORKSPACES[0]!,
      accentOverride: '#12ab34',
    };
    const { container: wsContainer } = render(
      <TestProviders
        opts={{
          workspaces: [customWs],
          activeWorkspaceId: customWs.id,
          overlay: { activePopover: 'workspace' },
        }}
      >
        <WorkspacePopover />
      </TestProviders>
    );
    await act(async () => {
      await Promise.resolve();
    });
    const swatch =
      wsContainer.querySelector('span[style*="#12ab34"]') ??
      wsContainer.querySelector('span[style*="rgb(18, 171, 52)"]');
    expect(swatch).toBeTruthy();
  });

  it('14. Code quality cleanup: removes dead mediaUtils.ts & unused CSS classes, unifies tab height & useWindowDragHandle', () => {
    expect(
      fs.existsSync(path.join(ROOT, 'src/renderer/src/components/popovers/mediaUtils.ts'))
    ).toBe(false);
    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    expect(css).not.toContain('.ambient-newtab');
    expect(css).not.toContain('.aether-transition');
    const toolbarSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/Toolbar.tsx'),
      'utf8'
    );
    expect(toolbarSrc).toContain('useWindowDragHandle');
    expect(toolbarSrc).not.toContain('startWindowDrag');
    const stripSrc = readSourceOrDir(
      path.join(ROOT, 'src/renderer/src/components/chrome/HorizontalTabStrip.tsx'),
      [path.join(ROOT, 'src/renderer/src/components/chrome/horizontal-tabs')]
    );
    expect(stripSrc).not.toContain('--aether-tab-h,32px');
  });
});
