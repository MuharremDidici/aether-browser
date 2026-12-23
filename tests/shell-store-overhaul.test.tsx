// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { AetherAPI } from '../src/shared/ipc';
import type {
  AppUpdateState,
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  DownloadItem,
  ExtensionsManifest,
  ProfilesManifest,
  SidebarAppState,
  SiteBoostConfig,
  SplitViewState,
  Tab,
  WindowState,
} from '../src/shared/types';
import type { SiteSecurityInfo, TunnelStatus, VaultStatus } from '../src/shared/security-types';
import { App } from '../src/renderer/src/App';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  BrowserProvider,
  DEFAULT_SHIELD_STATS,
  reconcileTabsPreservingRefs,
  useAppUpdate,
  useBookmarks,
  useBoosts,
  useDownloads,
  useExtensions,
  useOverlayCore,
  useProfiles,
  useSidebarApp,
  useSiteSecurity,
  useTabsCore,
  useTunnel,
} from '../src/renderer/src/store/useBrowserStore';
import { loadLocale, resetLocaleCache } from '../src/renderer/src/i18n/localeCache';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: overrides.id ?? 'tab-1',
    url: overrides.url ?? 'https://example.com',
    title: overrides.title ?? 'Example',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 32_768,
    cpuPercent: 0.4,
    lastActiveAt: 1_700_000_000_000,
    isPrivate: false,
    zoomFactor: 1,
    ...overrides,
  };
}

function createEventBus() {
  const listeners = new Map<string, Set<(p: unknown) => void>>();
  const emit = (ch: string, payload: unknown) => {
    listeners.get(ch)?.forEach((cb) => cb(payload));
  };
  const sub =
    <T,>(ch: string) =>
    (cb: (payload: T) => void) => {
      let set = listeners.get(ch);
      if (!set) {
        set = new Set();
        listeners.set(ch, set);
      }
      const wrapped = cb as (p: unknown) => void;
      set.add(wrapped);
      return () => {
        set?.delete(wrapped);
      };
    };
  return { emit, sub };
}

function createMockApiWithSpies(options?: {
  snapshot?: Partial<BrowserSnapshot>;
  includeBootstrap?: boolean;
  includeActiveSiteSecurity?: boolean;
  settings?: Partial<BrowserSettings>;
  windowState?: Partial<WindowState>;
  splitView?: Partial<SplitViewState>;
  tabs?: Tab[];
}) {
  const bus = createEventBus();
  const base = createPreviewFallbackAPI();
  const initialTabs = options?.tabs ?? [
    makeTab({ id: 'tab-1', url: 'https://alpha.example', title: 'Alpha' }),
    makeTab({ id: 'tab-2', url: 'https://beta.example', title: 'Beta' }),
  ];
  const initialSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    onboardingCompleted: true,
    ...(options?.settings ?? {}),
  };
  let windowState: WindowState = {
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
    ...(options?.windowState ?? {}),
  };
  let splitView: SplitViewState = {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
    ...(options?.splitView ?? {}),
  };

  const bootBookmarks: Bookmark[] = [
    {
      id: 'bm-boot-1',
      title: 'Boot Bookmark',
      url: 'https://boot.example',
      folder: 'Bookmarks Bar',
      createdAt: 1000,
    },
  ];
  const bootDownloads: DownloadItem[] = [
    {
      id: 'dl-boot-1',
      filename: 'boot.zip',
      url: 'https://boot.example/boot.zip',
      savePath: 'C:\\Downloads\\boot.zip',
      mimeType: 'application/zip',
      totalBytes: 1024,
      receivedBytes: 1024,
      speedBytesPerSec: 0,
      state: 'completed',
      startedAt: 1000,
      completedAt: 1500,
      isDangerous: false,
    },
  ];
  const bootBoosts: Record<string, SiteBoostConfig> = {
    'alpha.example': {
      host: 'alpha.example',
      enabled: true,
      forceDark: true,
      fontScale: 110,
      sepiaTint: false,
      grayscale: false,
      hideImages: false,
      customCss: 'body { color: #eee; }',
    },
  };
  const bootUpdater: AppUpdateState = {
    status: 'up-to-date',
    currentVersion: '3.1.0',
    latestVersion: '3.1.0',
    downloadedBytes: 0,
    totalBytes: 0,
    percent: 0,
    sha256Verified: true,
  };
  const bootTunnel: TunnelStatus = {
    mode: 'doh',
    state: 'connected',
    proxyPort: 49200,
    torBootstrapPercent: 0,
    torStatusText: 'DoH Active',
    activeConnections: 1,
    bytesProxied: 4096,
    dohProvider: 'cloudflare',
    lastError: null,
    torExitCountry: '',
    customProxyDisplay: '',
  };
  const bootExtensions: ExtensionsManifest = {
    extensions: [
      {
        id: 'ext-boot-1',
        name: 'Boot Ext',
        version: '1.0.0',
        description: 'Bundled',
        enabled: true,
        manifestVersion: 3,
        permissions: ['tabs'],
        installPath: 'C:\\ext\\boot',
        installedAt: 1000,
      },
    ],
  };
  const bootProfiles: ProfilesManifest = {
    activeProfileId: 'prof-boot',
    profiles: [
      {
        id: 'prof-boot',
        name: 'Boot Profile',
        avatarColor: '#2563eb',
        avatarEmoji: '⚡',
        createdAt: 1000,
        lastUsedAt: 2000,
      },
    ],
  };
  const bootSidebar: SidebarAppState = {
    open: true,
    appId: 'notes-app',
    url: 'https://notes.example',
    width: 340,
  };
  const bootVaultStatus: VaultStatus = {
    initialized: true,
    unlocked: false,
    entryCount: 3,
    usesSafeStorage: true,
    autoLockMinutes: 15,
  };
  const activeSiteSecurity: SiteSecurityInfo = {
    url: initialTabs[0]!.url,
    origin: 'https://alpha.example',
    state: 'secure',
    isHttps: true,
    isWhitelisted: false,
    blockedOnPage: 2,
    permissions: [],
    mixedContent: false,
    certificate: {
      subjectName: 'alpha.example',
      issuerName: "Let's Encrypt",
      validStart: 1_700_000_000,
      validExpiry: 1_800_000_000,
      fingerprint: 'AA:BB:CC:DD',
      protocol: 'TLS 1.3',
      isVerified: true,
    },
  };

  const spies = {
    getSnapshot: vi.fn(async (): Promise<BrowserSnapshot> => ({
      tabs: initialTabs,
      activeTabId: initialTabs[0]?.id ?? null,
      tabGroups: [],
      workspaces: DEFAULT_WORKSPACES,
      activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
      splitView,
      settings: initialSettings,
      windowState,
      shieldStats: { ...DEFAULT_SHIELD_STATS },
      uncleanShutdown: false,
      ...(options?.includeActiveSiteSecurity ? { activeSiteSecurity } : {}),
      ...(options?.includeBootstrap
        ? {
            bootstrap: {
              bookmarks: bootBookmarks,
              downloads: bootDownloads,
              boosts: bootBoosts,
              updater: bootUpdater,
              tunnel: bootTunnel,
              extensions: bootExtensions,
              profiles: bootProfiles,
              sidebar: bootSidebar,
              vaultStatus: bootVaultStatus,
            },
          }
        : {}),
      ...(options?.snapshot ?? {}),
    })),
    bookmarksList: vi.fn(async () => bootBookmarks),
    downloadsList: vi.fn(async () => bootDownloads),
    boostsList: vi.fn(async () => bootBoosts),
    updaterGetState: vi.fn(async () => bootUpdater),
    tunnelGetStatus: vi.fn(async () => bootTunnel),
    extensionsList: vi.fn(async () => bootExtensions),
    profilesList: vi.fn(async () => bootProfiles),
    sidebarGetState: vi.fn(async () => bootSidebar),
    vaultGetStatus: vi.fn(async () => bootVaultStatus),
    securityGetSiteInfo: vi.fn(async () => activeSiteSecurity),
    setOverlayVisible: vi.fn(async () => {}),
    setOverlayCutouts: vi.fn(async () => {}),
    toggleFullScreen: vi.fn(async () => {
      windowState = { ...windowState, isFullScreen: !windowState.isFullScreen };
      bus.emit('windowStateUpdated', windowState);
      return windowState;
    }),
    setSplitRatio: vi.fn(async (ratio: number) => {
      splitView = { ...splitView, ratio };
      return splitView;
    }),
  };

  const api: AetherAPI = {
    ...base,
    app: {
      ...base.app,
      getSnapshot: spies.getSnapshot,
    },
    window: {
      ...base.window,
      setOverlayVisible: spies.setOverlayVisible,
      setOverlayCutouts: spies.setOverlayCutouts,
      toggleFullScreen: spies.toggleFullScreen,
    },
    splitView: {
      ...base.splitView,
      setRatio: spies.setSplitRatio,
    },
    bookmarks: {
      ...base.bookmarks,
      list: spies.bookmarksList,
    },
    downloads: {
      ...base.downloads,
      list: spies.downloadsList,
    },
    boosts: {
      ...base.boosts,
      list: spies.boostsList,
    },
    updater: {
      ...base.updater,
      getState: spies.updaterGetState,
    },
    tunnel: {
      ...base.tunnel,
      getStatus: spies.tunnelGetStatus,
    },
    extensions: {
      ...base.extensions,
      list: spies.extensionsList,
    },
    profiles: {
      ...base.profiles,
      list: spies.profilesList,
    },
    sidebar: {
      ...base.sidebar,
      getState: spies.sidebarGetState,
    },
    vault: {
      ...base.vault,
      getStatus: spies.vaultGetStatus,
    },
    security: {
      ...base.security,
      getSiteInfo: spies.securityGetSiteInfo,
    },
    on: {
      ...base.on,
      tabsUpdated: bus.sub('tabsUpdated'),
      groupsUpdated: bus.sub('groupsUpdated'),
      workspacesUpdated: bus.sub('workspacesUpdated'),
      splitViewUpdated: bus.sub('splitViewUpdated'),
      windowStateUpdated: bus.sub('windowStateUpdated'),
      settingsUpdated: bus.sub('settingsUpdated'),
      metricsUpdated: bus.sub('metricsUpdated'),
      tabMetricsUpdated: bus.sub('tabMetricsUpdated'),
      downloadsUpdated: bus.sub('downloadsUpdated'),
      shieldStatsUpdated: bus.sub('shieldStatsUpdated'),
      shieldBlockedRequest: bus.sub('shieldBlockedRequest'),
      findInPageResult: bus.sub('findInPageResult'),
      shortcutTriggered: bus.sub('shortcutTriggered'),
      statusBarText: bus.sub('statusBarText'),
      dismissOverlays: bus.sub('dismissOverlays'),
      translateState: bus.sub('translateState'),
      vaultStatus: bus.sub('vaultStatus'),
      vaultPasswordPrompt: bus.sub('vaultPasswordPrompt'),
      vaultAutofillState: bus.sub('vaultAutofillState'),
      vaultCardsUpdated: bus.sub('vaultCardsUpdated'),
      vaultAddressesUpdated: bus.sub('vaultAddressesUpdated'),
      inlineAutofillRequested: bus.sub('inlineAutofillRequested'),
      extensionsUpdated: bus.sub('extensionsUpdated'),
      profilesUpdated: bus.sub('profilesUpdated'),
      sidebarUpdated: bus.sub('sidebarUpdated'),
      permissionPrompt: bus.sub('permissionPrompt'),
      appUpdateState: bus.sub('appUpdateState'),
      tunnelStatusChanged: bus.sub('tunnelStatusChanged'),
      tabDropPreview: bus.sub('tabDropPreview'),
      tabUnresponsive: bus.sub('tabUnresponsive'),
      aiStreamChunk: bus.sub('aiStreamChunk'),
      aiStreamDone: bus.sub('aiStreamDone'),
      syncStatusUpdated: bus.sub('syncStatusUpdated'),
    },
  };

  vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

  return {
    api,
    bus,
    spies,
    setFullScreen(fs: boolean) {
      windowState = { ...windowState, isFullScreen: fs };
      bus.emit('windowStateUpdated', windowState);
    },
  };
}

describe('Shell & Store v3.1.0 Overhaul Behavioral Suite', () => {
  beforeEach(async () => {
    await loadLocale('en');
    document.documentElement.className = '';
    document.documentElement.removeAttribute('data-private-mode');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetAetherAPICache();
    resetLocaleCache();
  });

  describe('Structural Tab Sharing', () => {
    it('reuses exact object references for unchanged tabs and array reference for identical snapshots', () => {
      const t1 = makeTab({ id: 'tab-1', title: 'One', url: 'https://one.example' });
      const t2 = makeTab({ id: 'tab-2', title: 'Two', url: 'https://two.example' });
      const prev = [t1, t2];

      // Identical payload clones -> returns exact same array & item references
      const clonedIdentical = [{ ...t1 }, { ...t2 }];
      const sameResult = reconcileTabsPreservingRefs(prev, clonedIdentical);
      expect(sameResult).toBe(prev);
      expect(sameResult[0]).toBe(t1);
      expect(sameResult[1]).toBe(t2);

      // Single tab title update -> unchanged tab keeps exact === reference, updated tab gets new reference
      const singleUpdated = [{ ...t1 }, { ...t2, title: 'Two (Updated)' }];
      const partialResult = reconcileTabsPreservingRefs(prev, singleUpdated);
      expect(partialResult).not.toBe(prev);
      expect(partialResult[0]).toBe(t1);
      expect(partialResult[1]).not.toBe(t2);
      expect(partialResult[1]!.title).toBe('Two (Updated)');

      // Reorder without mutating fields -> new array, both item references preserved
      const reordered = [{ ...t2 }, { ...t1 }];
      const reorderResult = reconcileTabsPreservingRefs(prev, reordered);
      expect(reorderResult).not.toBe(prev);
      expect(reorderResult[0]).toBe(t2);
      expect(reorderResult[1]).toBe(t1);
    });

    it('prevents React.memo tab rows from re-rendering when an unrelated tab updates', async () => {
      const harness = createMockApiWithSpies({ includeBootstrap: true, includeActiveSiteSecurity: true });
      const renderCounts: Record<string, number> = {};
      const seenRefs: Record<string, Tab[]> = {};

      const MemoTabRow = React.memo(({ tab }: { tab: Tab }) => {
        renderCounts[tab.id] = (renderCounts[tab.id] ?? 0) + 1;
        seenRefs[tab.id] = [...(seenRefs[tab.id] ?? []), tab];
        return <div data-testid={`row-${tab.id}`}>{tab.title}</div>;
      });
      MemoTabRow.displayName = 'MemoTabRow';

      function TabListProbe() {
        const { tabs, ready } = useTabsCore();
        return (
          <div data-testid="list-ready" data-ready={String(ready)}>
            {tabs.map((tab) => (
              <MemoTabRow key={tab.id} tab={tab} />
            ))}
          </div>
        );
      }

      render(
        <BrowserProvider>
          <TabListProbe />
        </BrowserProvider>
      );

      await waitFor(() => {
        expect(screen.getByTestId('list-ready').getAttribute('data-ready')).toBe('true');
      });

      const tab1RendersBefore = renderCounts['tab-1'] ?? 0;
      const tab2RendersBefore = renderCounts['tab-2'] ?? 0;
      const tab1RefBefore = seenRefs['tab-1']![seenRefs['tab-1']!.length - 1];

      // Push cloned tabs array where ONLY tab-2 changed title
      act(() => {
        harness.bus.emit('tabsUpdated', {
          tabs: [
            makeTab({ id: 'tab-1', url: 'https://alpha.example', title: 'Alpha' }),
            makeTab({ id: 'tab-2', url: 'https://beta.example', title: 'Beta Updated' }),
          ],
          activeTabId: 'tab-1',
        });
      });

      await waitFor(() => {
        expect(screen.getByTestId('row-tab-2').textContent).toBe('Beta Updated');
      });

      expect(renderCounts['tab-2']).toBe(tab2RendersBefore + 1);
      expect(renderCounts['tab-1']).toBe(tab1RendersBefore);
      expect(seenRefs['tab-1']![seenRefs['tab-1']!.length - 1]).toBe(tab1RefBefore);
    });
  });

  describe('Cold-Start snapshot.bootstrap Hydration', () => {
    it('hydrates all 9 collections + activeSiteSecurity in 1 IPC with 0 extra boot calls', async () => {
      const harness = createMockApiWithSpies({
        includeBootstrap: true,
        includeActiveSiteSecurity: true,
      });

      function BootstrapProbe() {
        const { ready } = useTabsCore();
        const { bookmarks } = useBookmarks();
        const { downloads } = useDownloads();
        const { boosts } = useBoosts();
        const { updateState } = useAppUpdate();
        const { tunnelStatus } = useTunnel();
        const { extensions } = useExtensions();
        const { activeProfile } = useProfiles();
        const { sidebarAppState } = useSidebarApp();
        const { activeSiteSecurity } = useSiteSecurity();

        return (
          <div
            data-testid="boot-probe"
            data-ready={String(ready)}
            data-bm={bookmarks[0]?.title ?? ''}
            data-dl={downloads[0]?.filename ?? ''}
            data-boost={boosts['alpha.example']?.forceDark ? 'dark' : ''}
            data-upd={updateState.status}
            data-tunnel={tunnelStatus.mode}
            data-ext={extensions[0]?.id ?? ''}
            data-profile={activeProfile?.id ?? ''}
            data-sidebar={sidebarAppState.appId ?? ''}
            data-sec={activeSiteSecurity?.state ?? ''}
          />
        );
      }

      render(
        <BrowserProvider>
          <BootstrapProbe />
        </BrowserProvider>
      );

      await waitFor(() => {
        const probe = screen.getByTestId('boot-probe');
        expect(probe.getAttribute('data-ready')).toBe('true');
        expect(probe.getAttribute('data-bm')).toBe('Boot Bookmark');
        expect(probe.getAttribute('data-dl')).toBe('boot.zip');
        expect(probe.getAttribute('data-boost')).toBe('dark');
        expect(probe.getAttribute('data-upd')).toBe('up-to-date');
        expect(probe.getAttribute('data-tunnel')).toBe('doh');
        expect(probe.getAttribute('data-ext')).toBe('ext-boot-1');
        expect(probe.getAttribute('data-profile')).toBe('prof-boot');
        expect(probe.getAttribute('data-sidebar')).toBe('notes-app');
        expect(probe.getAttribute('data-sec')).toBe('secure');
      });

      expect(harness.spies.getSnapshot).toHaveBeenCalledTimes(1);
      expect(harness.spies.bookmarksList).not.toHaveBeenCalled();
      expect(harness.spies.downloadsList).not.toHaveBeenCalled();
      expect(harness.spies.boostsList).not.toHaveBeenCalled();
      expect(harness.spies.updaterGetState).not.toHaveBeenCalled();
      expect(harness.spies.tunnelGetStatus).not.toHaveBeenCalled();
      expect(harness.spies.extensionsList).not.toHaveBeenCalled();
      expect(harness.spies.profilesList).not.toHaveBeenCalled();
      expect(harness.spies.sidebarGetState).not.toHaveBeenCalled();
      expect(harness.spies.vaultGetStatus).not.toHaveBeenCalled();
      expect(harness.spies.securityGetSiteInfo).not.toHaveBeenCalled();
    });

    it('falls back cleanly to individual IPC calls when snapshot.bootstrap is absent', async () => {
      const harness = createMockApiWithSpies({
        includeBootstrap: false,
        includeActiveSiteSecurity: false,
      });

      function FallbackProbe() {
        const { ready } = useTabsCore();
        const { bookmarks } = useBookmarks();
        const { tunnelStatus } = useTunnel();
        const { extensions } = useExtensions();
        const { activeSiteSecurity } = useSiteSecurity();
        return (
          <div
            data-testid="fallback-probe"
            data-ready={String(ready)}
            data-bm={bookmarks[0]?.title ?? ''}
            data-tunnel={tunnelStatus.mode}
            data-ext={extensions[0]?.id ?? ''}
            data-sec={activeSiteSecurity?.state ?? ''}
          />
        );
      }

      render(
        <BrowserProvider>
          <FallbackProbe />
        </BrowserProvider>
      );

      await waitFor(() => {
        const probe = screen.getByTestId('fallback-probe');
        expect(probe.getAttribute('data-ready')).toBe('true');
        expect(probe.getAttribute('data-bm')).toBe('Boot Bookmark');
        expect(probe.getAttribute('data-tunnel')).toBe('doh');
        expect(probe.getAttribute('data-ext')).toBe('ext-boot-1');
        expect(probe.getAttribute('data-sec')).toBe('secure');
      });

      expect(harness.spies.bookmarksList).toHaveBeenCalledTimes(1);
      expect(harness.spies.downloadsList).toHaveBeenCalledTimes(1);
      expect(harness.spies.boostsList).toHaveBeenCalledTimes(1);
      expect(harness.spies.updaterGetState).toHaveBeenCalledTimes(1);
      expect(harness.spies.tunnelGetStatus).toHaveBeenCalledTimes(1);
      expect(harness.spies.extensionsList).toHaveBeenCalledTimes(1);
      expect(harness.spies.profilesList).toHaveBeenCalledTimes(1);
      expect(harness.spies.sidebarGetState).toHaveBeenCalledTimes(1);
      expect(harness.spies.vaultGetStatus).toHaveBeenCalledTimes(1);
      expect(harness.spies.securityGetSiteInfo).toHaveBeenCalledTimes(1);
    });
  });

  describe('Modal Overlay Visibility (No Click-Through Over Live Webpages)', () => {
    it('calls setOverlayVisible(true) for blocking modals and leaves non-blocking popovers on cutouts', async () => {
      const harness = createMockApiWithSpies({ includeBootstrap: true, includeActiveSiteSecurity: true });

      function ModalController() {
        const overlay = useOverlayCore();
        return (
          <div>
            <button type="button" onClick={() => overlay.setActivePopover('shield')}>
              open-popover
            </button>
            <button type="button" onClick={() => overlay.setCommandPaletteOpen(true)}>
              open-palette
            </button>
            <button type="button" onClick={() => overlay.setCommandPaletteOpen(false)}>
              close-palette
            </button>
            <button type="button" onClick={() => overlay.setClearDataModalOpen(true)}>
              open-clear
            </button>
            <button type="button" onClick={() => overlay.setClearDataModalOpen(false)}>
              close-clear
            </button>
            <button type="button" onClick={() => overlay.setVisualSwitcherOpen(true)}>
              open-switcher
            </button>
            <button type="button" onClick={() => overlay.setVisualSwitcherOpen(false)}>
              close-switcher
            </button>
            <button type="button" onClick={() => overlay.setQrModalOpen(true)}>
              open-qr
            </button>
            <button type="button" onClick={() => overlay.setQrModalOpen(false)}>
              close-qr
            </button>
          </div>
        );
      }

      render(
        <BrowserProvider>
          <ModalController />
        </BrowserProvider>
      );

      await waitFor(() => {
        expect(harness.spies.getSnapshot).toHaveBeenCalledTimes(1);
      });

      // Non-blocking popover & live VisualTabSwitcher must NOT call setOverlayVisible(true)
      await act(async () => {
        fireEvent.click(screen.getByText('open-popover'));
      });
      expect(harness.spies.setOverlayVisible).not.toHaveBeenCalled();

      await act(async () => {
        fireEvent.click(screen.getByText('open-switcher'));
      });
      expect(harness.spies.setOverlayVisible).not.toHaveBeenCalled();
      await act(async () => {
        fireEvent.click(screen.getByText('close-switcher'));
      });
      expect(harness.spies.setOverlayVisible).not.toHaveBeenCalled();

      // Blocking modals toggle setOverlayVisible(true) -> false cleanly
      for (const [openBtn, closeBtn] of [
        ['open-palette', 'close-palette'],
        ['open-clear', 'close-clear'],
        ['open-qr', 'close-qr'],
      ] as const) {
        harness.spies.setOverlayVisible.mockClear();
        await act(async () => {
          fireEvent.click(screen.getByText(openBtn));
        });
        expect(harness.spies.setOverlayVisible).toHaveBeenCalledWith(true);

        await act(async () => {
          fireEvent.click(screen.getByText(closeBtn));
        });
        expect(harness.spies.setOverlayVisible).toHaveBeenCalledWith(false);
      }
    });

    it('calls setOverlayVisible(true) while OnboardingModal is open', async () => {
      const harness = createMockApiWithSpies({
        includeBootstrap: true,
        includeActiveSiteSecurity: true,
        settings: { onboardingCompleted: false },
      });

      render(
        <BrowserProvider>
          <div />
        </BrowserProvider>
      );

      await waitFor(() => {
        expect(harness.spies.setOverlayVisible).toHaveBeenCalledWith(true);
      });
    });
  });

  describe('Live Split-View Resizing & Fullscreen (F11) Ergonomics', () => {
    it('sends rAF-throttled splitView.setRatio during drag and rolls back cleanly on pointercancel', async () => {
      const harness = createMockApiWithSpies({
        includeBootstrap: true,
        includeActiveSiteSecurity: true,
        splitView: {
          enabled: true,
          leftTabId: 'tab-1',
          rightTabId: 'tab-2',
          activePane: 'left',
          ratio: 0.5,
        },
      });

      const rafQueue: FrameRequestCallback[] = [];
      vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
        rafQueue.push(cb);
        return rafQueue.length;
      });
      vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});

      const { container } = render(<App />);

      const separator = await screen.findByRole('separator', { name: /split/i });
      const viewport = separator.parentElement as HTMLDivElement;
      vi.spyOn(viewport, 'getBoundingClientRect').mockReturnValue({
        left: 0,
        top: 0,
        width: 1000,
        height: 700,
        right: 1000,
        bottom: 700,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      } as DOMRect);

      // Drag to 0.65 -> rAF flush triggers live setRatio DURING drag before pointerup
      await act(async () => {
        fireEvent.pointerDown(separator, { button: 0, pointerId: 1, clientX: 500 });
        fireEvent.pointerMove(window, { pointerId: 1, clientX: 650 });
        while (rafQueue.length > 0) {
          rafQueue.shift()?.(16);
        }
      });

      expect(harness.spies.setSplitRatio).toHaveBeenCalledWith(0.65);

      // Move further to 0.72 and release -> final ratio synced cleanly
      await act(async () => {
        fireEvent.pointerMove(window, { pointerId: 1, clientX: 720 });
        fireEvent.pointerUp(window, { pointerId: 1, clientX: 720 });
      });

      expect(harness.spies.setSplitRatio).toHaveBeenLastCalledWith(0.72);
      expect(container.querySelector('[role="separator"]')?.getAttribute('aria-valuenow')).toBe('72');

      // Start another drag and cancel -> rolls back to ratio before drag
      harness.spies.setSplitRatio.mockClear();
      await act(async () => {
        fireEvent.pointerDown(separator, { button: 0, pointerId: 2, clientX: 500 });
        fireEvent.pointerMove(window, { pointerId: 2, clientX: 300 });
        while (rafQueue.length > 0) {
          rafQueue.shift()?.(32);
        }
        fireEvent.pointerCancel(window, { pointerId: 2 });
      });

      expect(harness.spies.setSplitRatio).toHaveBeenCalledWith(0.3);
      expect(harness.spies.setSplitRatio).toHaveBeenLastCalledWith(0.5);
    });

    it('supports Ctrl+F, Ctrl+K, Ctrl+L, Ctrl+Shift+A, top-edge reveal, and dismissible F11 hint in fullscreen', async () => {
      const harness = createMockApiWithSpies({
        includeBootstrap: true,
        includeActiveSiteSecurity: true,
      });

      const { container } = render(<App />);

      await waitFor(() => {
        expect(harness.spies.getSnapshot).toHaveBeenCalledTimes(1);
      });

      // Enter F11 fullscreen -> subtle dismissible exit hint & top-edge hover trigger appear
      await act(async () => {
        harness.setFullScreen(true);
      });

      const hint = await waitFor(() => {
        const el = container.querySelector('[data-fullscreen-exit-hint="true"]');
        expect(el).not.toBeNull();
        return el as HTMLElement;
      });
      expect(container.querySelector('[data-fullscreen-trigger="true"]')).not.toBeNull();

      // Dismiss the exit hint cleanly
      const closeBtn = hint.querySelector('button[aria-label="Close"]') as HTMLButtonElement;
      expect(closeBtn).not.toBeNull();
      await act(async () => {
        fireEvent.click(closeBtn);
      });
      expect(container.querySelector('[data-fullscreen-exit-hint="true"]')).toBeNull();

      // Ctrl+F opens floating FindBar in fullscreen
      await act(async () => {
        fireEvent.keyDown(window, { key: 'f', ctrlKey: true });
      });
      await waitFor(() => {
        expect(container.querySelector('[data-fullscreen-findbar="true"]')).not.toBeNull();
      });

      // Ctrl+K opens CommandPalette in fullscreen
      await act(async () => {
        fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
      });
      await waitFor(
        () => {
          expect(document.querySelector('[role="dialog"]')).not.toBeNull();
        },
        { timeout: 5000 }
      );
      await act(async () => {
        fireEvent.keyDown(window, { key: 'Escape' });
      });

      // Ctrl+L reveals floating fullscreen chrome header
      await act(async () => {
        fireEvent.keyDown(window, { key: 'l', ctrlKey: true });
      });
      await waitFor(() => {
        expect(container.querySelector('[data-fullscreen-chrome="true"]')).not.toBeNull();
      });

      // Ctrl+Shift+A opens TabSearchPopover in fullscreen
      await act(async () => {
        fireEvent.keyDown(window, { key: 'A', ctrlKey: true, shiftKey: true });
      });
      await waitFor(() => {
        expect(document.getElementById('aether-tabsearch-listbox')).not.toBeNull();
      });
    });

    it('restores light polarity cleanly after exiting private mode without leaking dark class', async () => {
      const harness = createMockApiWithSpies({
        includeBootstrap: true,
        includeActiveSiteSecurity: true,
        settings: { theme: 'light' },
      });

      render(<App />);

      await waitFor(() => {
        expect(harness.spies.getSnapshot).toHaveBeenCalledTimes(1);
        expect(document.documentElement.classList.contains('dark')).toBe(false);
      });

      // Switch to a private tab -> private mode activates dark polarity
      await act(async () => {
        harness.bus.emit('tabsUpdated', {
          tabs: [makeTab({ id: 'tab-priv', url: 'https://private.example', isPrivate: true })],
          activeTabId: 'tab-priv',
        });
      });
      await waitFor(() => {
        expect(document.documentElement.classList.contains('aether-private-mode')).toBe(true);
        expect(document.documentElement.classList.contains('dark')).toBe(true);
      });

      // Switch back to normal light tab -> dark class MUST be removed cleanly
      await act(async () => {
        harness.bus.emit('tabsUpdated', {
          tabs: [makeTab({ id: 'tab-1', url: 'https://alpha.example', isPrivate: false })],
          activeTabId: 'tab-1',
        });
      });
      await waitFor(() => {
        expect(document.documentElement.classList.contains('aether-private-mode')).toBe(false);
        expect(document.documentElement.classList.contains('dark')).toBe(false);
      });
    });
  });
});
