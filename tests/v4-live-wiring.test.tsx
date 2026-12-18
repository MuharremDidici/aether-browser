// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IPC_EVENTS, IPC_INVOKE, type AetherAPI } from '../src/shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { BrowserSettings, SiteBoostConfig, Tab } from '../src/shared/types';
import {
  ApiContext,
  BookmarksContext,
  BoostsContext,
  BrowserProvider,
  ExtensionsContext,
  OverlayContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  useBoosts,
  useOverlayCore,
  type ExtensionsContextValue,
  type OverlayContextValue,
  type TabsCoreContextValue,
  type ToastTone,
} from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createNativeRustAPI,
  getChannelTimeoutMs,
  type NativeIpcWindow,
  type WebViewMessageListenerEvent,
} from '../src/renderer/src/services/nativeTransport';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { ShellShortcutController } from '../src/renderer/src/App';
import { BoostPopover } from '../src/renderer/src/components/BoostPopover';
import { MediaHubPopover } from '../src/renderer/src/components/popovers/MediaHubPopover';
import { SyncSection } from '../src/renderer/src/components/settings/SyncSection';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com/docs',
    title: 'Example Docs',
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
    memoryKB: 32768,
    cpuPercent: 0.3,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    ...overrides,
  };
}

function makeOverlayValue(overrides: Partial<OverlayContextValue> = {}): OverlayContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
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
    glassDrawerOpen: false,
    setGlassDrawerOpen: vi.fn(),
    regionCaptureOpen: false,
    setRegionCaptureOpen: vi.fn(),
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    glance: { open: false, url: '', title: '', loading: false, sourceTabId: null },
    openGlance: vi.fn(async () => {}),
    closeGlance: vi.fn(async () => {}),
    promoteGlanceToTab: vi.fn(async () => {}),
    closeAllOverlays: vi.fn(),
    lastScreenshot: null,
    setLastScreenshot: vi.fn(),
    hasOverlay: false,
    passwordPrompt: null,
    setPasswordPrompt: vi.fn(),
    autofillState: null,
    setAutofillState: vi.fn(),
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: vi.fn(),
    ...overrides,
  };
}

function makeTabsCoreValue(tabs: Tab[] = [makeTab()]): TabsCoreContextValue {
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    tabGroups: [],
    tabFolders: [],
    tabStripScope: 'workspace',
    workspaces: DEFAULT_WORKSPACES,
    lockedWorkspaceIds: [],
    activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
    activeWorkspace: DEFAULT_WORKSPACES[0]!,
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
    splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
    uncleanShutdown: false,
    bootstrapError: null,
    retryBootstrap: vi.fn(),
    dismissCrashBanner: vi.fn(),
    openInternalPage: vi.fn(async () => {}),
    toggleReaderMode: vi.fn(async () => {}),
    closeTabsToRight: vi.fn(async () => 0),
  };
}

function TestProviders({
  children,
  api = createPreviewFallbackAPI(),
  settings = {},
  tabs = [makeTab()],
  boosts = {},
  updateSiteBoost = vi.fn(async () => {}),
  resetSiteBoost = vi.fn(async () => {}),
  overlay = {},
  showToast = vi.fn(),
}: {
  children: React.ReactNode;
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  boosts?: Record<string, SiteBoostConfig>;
  updateSiteBoost?: (origin: string, config: SiteBoostConfig, tabId?: string | null) => Promise<void>;
  resetSiteBoost?: (origin: string, tabId?: string | null) => Promise<void>;
  overlay?: Partial<OverlayContextValue>;
  showToast?: (msg: string, tone?: ToastTone) => void;
}) {
  const mergedSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...settings,
  };
  const extValue: ExtensionsContextValue = {
    extensions: [],
    extensionsLoading: false,
    refreshExtensions: vi.fn(async () => []),
    installUnpackedExtension: vi.fn(async () => null),
    installArchiveExtension: vi.fn(async () => null),
    toggleExtension: vi.fn(async () => true),
    removeExtension: vi.fn(async () => true),
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings: mergedSettings,
          accentId: mergedSettings.accentId,
          setAccentId: vi.fn(),
          customAccentHex: mergedSettings.customAccentHex,
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <BoostsContext.Provider value={{ boosts, updateSiteBoost, resetSiteBoost }}>
          <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: vi.fn(async () => {}) }}>
            <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
              <TabsCoreContext.Provider value={makeTabsCoreValue(tabs)}>
                <OverlayContext.Provider value={makeOverlayValue(overlay)}>
                  <ExtensionsContext.Provider value={extValue}>
                    <I18nProvider>{children}</I18nProvider>
                  </ExtensionsContext.Provider>
                </OverlayContext.Provider>
              </TabsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </BookmarksContext.Provider>
        </BoostsContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('Stage 2 live wiring end-to-end verification', () => {
  beforeEach(async () => {
    localStorage.clear();
    resetLocaleCache();
    aetherClient.resetAetherAPICache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    localStorage.clear();
    aetherClient.resetAetherAPICache();
  });

  it('1. nativeTransport wires all Stage 2 invoke channels, timeouts, and WebView2 push events', async () => {
    expect(getChannelTimeoutMs(IPC_INVOKE.SYNC_BYOC_PICK_FOLDER)).toBe(0);
    expect(getChannelTimeoutMs(IPC_INVOKE.SYNC_BYOC_SYNC_NOW)).toBe(120_000);

    const posted: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const listeners = new Set<(event: WebViewMessageListenerEvent) => void>();

    const mockWin: NativeIpcWindow = {
      chrome: {
        webview: {
          addEventListener(_type, listener) {
            listeners.add(listener);
          },
          removeEventListener(_type, listener) {
            listeners.delete(listener);
          },
        },
      },
    };
    const mockIpc = {
      postMessage(raw: string) {
        const msg = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
        posted.push(msg);
        const payload =
          msg.channel === IPC_INVOKE.BOOST_START_ZAPPER
            ? { ok: true, active: true }
            : msg.channel === IPC_INVOKE.BOOST_STOP_ZAPPER
              ? { ok: true, active: false }
              : msg.channel === IPC_INVOKE.MEDIA_REDOCK_PIP
                ? { ok: true, tabId: 'tab-9', workspaceId: 'ws-2' }
                : msg.channel === IPC_INVOKE.SYNC_BYOC_PICK_FOLDER
                  ? { canceled: false, path: 'C:\\Users\\Demo\\OneDrive\\Apps\\Aether' }
                  : msg.channel === IPC_INVOKE.SYNC_BYOC_SYNC_NOW
                    ? { ok: true, revision: 3, deltasPulled: 1, deltaPushed: 'delta.enc' }
                    : {};
        mockWin.__aetherResolve?.(msg.id, true, payload);
      },
    };

    const api = createNativeRustAPI(mockIpc, mockWin);

    await expect(api.boosts.startZapper?.('tab-1')).resolves.toEqual({ ok: true, active: true });
    await expect(api.boosts.stopZapper?.('tab-1')).resolves.toEqual({ ok: true, active: false });
    await expect(api.media.redockPip?.('tab-9')).resolves.toEqual({
      ok: true,
      tabId: 'tab-9',
      workspaceId: 'ws-2',
    });
    await expect(api.sync.byocPickFolder?.('C:\\Sync')).resolves.toEqual({
      canceled: false,
      path: 'C:\\Users\\Demo\\OneDrive\\Apps\\Aether',
    });
    await expect(api.sync.byocSyncNow?.('C:\\Users\\Demo\\OneDrive\\Apps\\Aether')).resolves.toMatchObject({
      ok: true,
      revision: 3,
      deltasPulled: 1,
    });

    expect(posted.map((p) => p.channel)).toEqual([
      IPC_INVOKE.BOOST_START_ZAPPER,
      IPC_INVOKE.BOOST_STOP_ZAPPER,
      IPC_INVOKE.MEDIA_REDOCK_PIP,
      IPC_INVOKE.SYNC_BYOC_PICK_FOLDER,
      IPC_INVOKE.SYNC_BYOC_SYNC_NOW,
    ]);

    const paletteEvents: Array<{ source?: string } | undefined> = [];
    const zapperEvents: Array<{ selector: string; stopped?: boolean }> = [];
    const unsubPalette = api.on.openCommandPalette?.((p) => paletteEvents.push(p));
    const unsubZapper = api.on.zapperSelected?.((p) => zapperEvents.push(p));

    const emit = (ch: string, p: unknown) => {
      for (const l of listeners) {
        l({ data: JSON.stringify({ t: 'ev', ch, p }) });
      }
    };
    emit(IPC_EVENTS.OPEN_COMMAND_PALETTE, { source: 'global-hotkey' });
    emit(IPC_EVENTS.ZAPPER_SELECTED, {
      tabId: 'tab-1',
      origin: 'https://example.com',
      selector: '#promo-banner',
      stopped: true,
    });

    expect(paletteEvents).toEqual([{ source: 'global-hotkey' }]);
    expect(zapperEvents).toEqual([
      {
        tabId: 'tab-1',
        origin: 'https://example.com',
        selector: '#promo-banner',
        stopped: true,
      },
    ]);

    unsubPalette?.();
    unsubZapper?.();
  });

  it('2. Global launcher hotkey event opens CommandPalette and zapperSelected updates Boost store in ShellShortcutController', async () => {
    const baseApi = createPreviewFallbackAPI();
    let paletteCb: ((payload?: { source?: string }) => void) | null = null;
    let zapperCb:
      | ((payload: {
          tabId: string;
          origin: string;
          selector: string;
          stopped?: boolean;
          config?: SiteBoostConfig;
        }) => void)
      | null = null;

    baseApi.on.openCommandPalette = (cb) => {
      paletteCb = cb;
      return () => {
        paletteCb = null;
      };
    };
    baseApi.on.zapperSelected = (cb) => {
      zapperCb = cb;
      return () => {
        zapperCb = null;
      };
    };

    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(baseApi);

    const Probe: React.FC = () => {
      const { commandPaletteOpen } = useOverlayCore();
      const { boosts } = useBoosts();
      return (
        <div>
          <span data-testid="palette-state">{commandPaletteOpen ? 'open' : 'closed'}</span>
          <span data-testid="boost-selectors">
            {(boosts['https://example.com']?.hiddenSelectors ?? []).join(',')}
          </span>
        </div>
      );
    };

    render(
      <BrowserProvider>
        <I18nProvider>
          <ShellShortcutController />
          <Probe />
        </I18nProvider>
      </BrowserProvider>
    );

    await waitFor(() => {
      expect(paletteCb).not.toBeNull();
      expect(zapperCb).not.toBeNull();
    });
    expect(screen.getByTestId('palette-state').textContent).toBe('closed');

    act(() => {
      paletteCb?.({ source: 'global-hotkey' });
    });
    expect(screen.getByTestId('palette-state').textContent).toBe('open');

    await act(async () => {
      zapperCb?.({
        tabId: 'tab-1',
        origin: 'https://example.com',
        selector: '.cookie-banner',
        stopped: false,
      });
    });
    await waitFor(() => {
      expect(screen.getByTestId('boost-selectors').textContent).toContain('.cookie-banner');
    });
  });

  it('3. BoostPopover zapper toggle calls startZapper/stopZapper and handles zapperSelected events', async () => {
    const api = createPreviewFallbackAPI();
    let zapperCb:
      | ((payload: {
          tabId: string;
          origin: string;
          selector: string;
          stopped?: boolean;
          config?: SiteBoostConfig;
        }) => void)
      | null = null;
    api.on.zapperSelected = (cb) => {
      zapperCb = cb;
      return () => {
        zapperCb = null;
      };
    };
    const boostsRequired = api.boosts as Required<AetherAPI['boosts']>;
    const startSpy = vi.spyOn(boostsRequired, 'startZapper').mockResolvedValue({ ok: true, active: true });
    const stopSpy = vi.spyOn(boostsRequired, 'stopZapper').mockResolvedValue({ ok: true, active: false });
    const updateBoostSpy = vi.fn(async () => {});

    render(
      <TestProviders
        api={api}
        overlay={{ activePopover: 'boost' }}
        updateSiteBoost={updateBoostSpy}
      >
        <BoostPopover />
      </TestProviders>
    );

    const zapperBtn = screen.getByRole('button', { name: translateCached('en', 'boost.elementZapper') });
    fireEvent.click(zapperBtn);
    expect(startSpy).toHaveBeenCalledWith('tab-1');
    expect(zapperBtn.getAttribute('aria-pressed')).toBe('true');

    await act(async () => {
      zapperCb?.({
        tabId: 'tab-1',
        origin: 'https://example.com',
        selector: '#floating-ad',
        stopped: false,
      });
    });
    expect(updateBoostSpy).toHaveBeenCalledWith(
      'https://example.com',
      expect.objectContaining({ hiddenSelectors: ['#floating-ad'] }),
      'tab-1'
    );

    // Stopping via Escape / Done button in page resets toggle state cleanly
    await act(async () => {
      zapperCb?.({
        tabId: 'tab-1',
        origin: 'https://example.com',
        selector: '',
        stopped: true,
      });
    });
    expect(zapperBtn.getAttribute('aria-pressed')).toBe('false');

    // Re-enable and click again -> stopZapper
    fireEvent.click(zapperBtn);
    fireEvent.click(zapperBtn);
    expect(stopSpy).toHaveBeenCalledWith('tab-1');
  });

  it('4. MediaHubPopover Return to Tab directly invokes media.redockPip', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.media, 'list').mockResolvedValue([
      {
        tabId: 'tab-pip-1',
        title: 'Live Stream',
        url: 'https://stream.example/live',
        isAudible: true,
        isMuted: false,
        isPaused: false,
        isPip: true,
        workspaceId: DEFAULT_WORKSPACES[0]!.id,
      },
    ]);
    const redockSpy = vi
      .spyOn(api.media as Required<AetherAPI['media']>, 'redockPip')
      .mockResolvedValue({
        ok: true,
        tabId: 'tab-pip-1',
        workspaceId: DEFAULT_WORKSPACES[0]!.id,
      });
    const setActivePopover = vi.fn();
    const onSelectTab = vi.fn();

    render(
      <TestProviders api={api} overlay={{ activePopover: 'media', setActivePopover }}>
        <MediaHubPopover onSelectTab={onSelectTab} />
      </TestProviders>
    );

    const btn = await screen.findByRole('button', { name: /Return to Tab: Live Stream/i });
    await act(async () => {
      fireEvent.click(btn);
    });

    expect(redockSpy).toHaveBeenCalledWith('tab-pip-1');
    expect(onSelectTab).toHaveBeenCalledWith('tab-pip-1');
    expect(setActivePopover).toHaveBeenCalledWith('none');
  });

  it('5. SyncSection BYOC folder picker and Sync Now invoke byocPickFolder and byocSyncNow', async () => {
    const api = createPreviewFallbackAPI();
    await api.sync.setupKey('correct horse battery staple passphrase');
    const pickedFolder = 'C:\\Users\\Demo\\OneDrive\\Apps\\AetherSync';
    const syncRequired = api.sync as Required<AetherAPI['sync']>;
    const pickSpy = vi.spyOn(syncRequired, 'byocPickFolder').mockResolvedValue({
      canceled: false,
      path: pickedFolder,
    });
    const setTierSpy = vi.spyOn(api.sync, 'setTier');
    const syncNowSpy = vi.spyOn(syncRequired, 'byocSyncNow').mockResolvedValue({
      ok: true,
      revision: 4,
      mergedCounts: { bookmarks: 2, settings: 0, workspaces: 0, readingList: 0 },
      filePath: pickedFolder,
      deltasPulled: 1,
      deltaPushed: 'AetherSyncV2/deltas/dev-1/0001.delta.enc',
      checkpointApplied: null,
      status: {
        ...(await api.sync.getStatus()),
        tier: 'tier2-byoc',
        byocProvider: 'onedrive',
        revision: 4,
        lastSyncAt: Date.now(),
      },
    });
    const showToast = vi.fn();

    render(
      <TestProviders api={api} showToast={showToast}>
        <SyncSection />
      </TestProviders>
    );

    const tier2Btn = await screen.findByRole('button', {
      name: /Tier 2 · Your Own Cloud/i,
    });
    await act(async () => {
      fireEvent.click(tier2Btn);
    });

    const browseBtn = screen.getByRole('button', {
      name: translateCached('en', 'settings.browseFolder'),
    });
    await act(async () => {
      fireEvent.click(browseBtn);
    });

    expect(pickSpy).toHaveBeenCalledTimes(1);
    expect(setTierSpy).toHaveBeenCalledWith('tier2-byoc', {
      byocProvider: 'onedrive',
      byocPath: pickedFolder,
    });

    const byocInput = screen.getByLabelText(
      translateCached('en', 'sync.byocProviderLabel')
    ) as HTMLInputElement;
    expect(byocInput.value).toBe(pickedFolder);

    const syncButtons = screen.getAllByRole('button', {
      name: translateCached('en', 'sync.syncNowBtn'),
    });
    await act(async () => {
      fireEvent.click(syncButtons[0]!);
    });

    expect(syncNowSpy).toHaveBeenCalledWith(pickedFolder);
    expect(showToast).toHaveBeenCalledWith(
      translateCached('en', 'sync.syncSuccessToast', { rev: 4 }),
      'success'
    );
  });
});
