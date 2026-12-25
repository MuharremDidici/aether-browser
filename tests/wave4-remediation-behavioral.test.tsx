// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type {
  PermissionPromptPayload,
  ShieldStats,
  TunnelConfig,
  VaultCardSummary,
} from '@shared/security-types';
import type { BrowserSettings, CheckpointChallenge, SplitViewState, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  AppUpdateContext,
  BookmarksContext,
  DEFAULT_APP_UPDATE_STATE,
  DEFAULT_SHIELD_STATS,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  OmniboxOverlayContext,
  OverlayCoreContext,
  PermissionPromptContext,
  SettingsCoreContext,
  ShieldStatsContext,
  SiteSecurityContext,
  StatusBarContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
  TunnelContext,
  VaultAutofillContext,
} from '../src/renderer/src/store/contexts';
import type { ToastItem } from '../src/renderer/src/store/types';
import { VaultAutofillProvider } from '../src/renderer/src/store/providers/VaultAutofillProvider';
import { PermissionPromptProvider } from '../src/renderer/src/store/auxiliaryProviders';
import { useAiStreams } from '../src/renderer/src/components/panels/ai/useAiStreams';
import { usePointerResize } from '../src/renderer/src/components/SidebarUtilityParts';
import { SplitViewStage } from '../src/renderer/src/shell/SplitViewStage';
import { ShellOverlaysLayer } from '../src/renderer/src/shell/ShellOverlaysLayer';
import { HorizontalTabStrip } from '../src/renderer/src/components/chrome/HorizontalTabStrip';
import { VerticalTabScrollBody } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalTabScrollBody';
import { VaultRecoveryKeyModal } from '../src/renderer/src/components/vault/VaultRecoveryKeyModal';
import { PermissionPromptBanner } from '../src/renderer/src/components/PermissionPromptBanner';
import { ShieldPopover } from '../src/renderer/src/components/popovers/ShieldPopover';
import { DomainRulesCards } from '../src/renderer/src/components/settings/privacy/DomainRulesCards';
import { TunnelPopover } from '../src/renderer/src/components/popovers/TunnelPopover';
import {
  getIgnoredErrorsForTests,
  logIgnoredError,
  resetIgnoredErrorsForTests,
} from '../src/renderer/src/utils/logIgnoredError';
import {
  resetTabIslandsForTests,
  ungroupIslandDomain,
} from '../src/renderer/src/store/tabIslands';

function makeTab(id: string, overrides: Partial<Tab> = {}): Tab {
  return {
    id,
    title: `Tab ${id}`,
    url: `https://example.com/${id}`,
    favicon: '',
    isLoading: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isPrivate: false,
    isHibernated: false,
    canGoBack: false,
    canGoForward: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 24_000,
    cpuPercent: 0,
    lastActiveAt: 1000,
    zoomFactor: 1,
    pinTier: 'none',
    essentialContainerId: null,
    folderId: null,
    lastTouchedAt: 1000,
    ...overrides,
  };
}

function makeDeferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function Harness({
  children,
  api: customApi,
  tabs = [makeTab('t1')],
  activeTabId,
  settings: settingsOverride = {},
  overlay = {},
  toasts = [],
  showToast = vi.fn(),
  dismissToast = vi.fn(),
  shieldStats = DEFAULT_SHIELD_STATS,
  splitView,
  tunnelConfig = DEFAULT_TUNNEL_CONFIG,
  tunnelStatus = DEFAULT_TUNNEL_STATUS,
  updateTunnelConfig = vi.fn(async (patch: Partial<TunnelConfig>) => ({
    ...DEFAULT_TUNNEL_STATUS,
    ...patch,
  })),
  pilotEnabled = true,
}: {
  children: React.ReactNode;
  api?: AetherAPI;
  tabs?: Tab[];
  activeTabId?: string | null;
  settings?: Partial<BrowserSettings>;
  overlay?: Record<string, unknown>;
  toasts?: ToastItem[];
  showToast?: ReturnType<typeof vi.fn>;
  dismissToast?: ReturnType<typeof vi.fn>;
  shieldStats?: ShieldStats;
  splitView?: SplitViewState;
  tunnelConfig?: TunnelConfig;
  tunnelStatus?: typeof DEFAULT_TUNNEL_STATUS;
  updateTunnelConfig?: ReturnType<typeof vi.fn>;
  pilotEnabled?: boolean;
}) {
  const api = React.useMemo(() => customApi ?? createPreviewFallbackAPI(), [customApi]);
  const settings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    aiPosture: pilotEnabled ? 'pilot' : 'pure',
    ...settingsOverride,
  };
  const resolvedActiveId = activeTabId === undefined ? (tabs[0]?.id ?? null) : activeTabId;
  const activeTab = tabs.find((t) => t.id === resolvedActiveId) ?? null;
  const sv: SplitViewState = splitView ?? {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  };
  const overlayVal = {
    activePopover: 'none' as const,
    setActivePopover: vi.fn(),
    sidebarPanel: 'none' as const,
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    glassDrawerOpen: false,
    setGlassDrawerOpen: vi.fn(),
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
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    focusOmnibox: vi.fn(),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    openGlance: vi.fn(),
    closeGlance: vi.fn(),
    glance: { open: false, url: null, title: null, sourceTabId: null, workspaceId: null, loading: false },
    ...overlay,
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId: 'cobalt',
          setAccentId: vi.fn(),
          customAccentHex: '',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
          <TabsCoreContext.Provider
            value={{
              ready: true,
              tabs,
              workspaceTabs: tabs,
              activeTabId: resolvedActiveId,
              activeTab,
              workspaces: DEFAULT_WORKSPACES,
              activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
              activeWorkspace: DEFAULT_WORKSPACES[0]!,
              tabGroups: [],
              splitView: sv,
              uncleanShutdown: false,
              dismissCrashBanner: vi.fn(),
              openInternalPage: vi.fn(async () => {}),
              toggleReaderMode: vi.fn(async () => {}),
              closeTabsToRight: vi.fn(async () => 0),
            }}
          >
            <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: vi.fn(async () => {}) }}>
              <OmniboxOverlayContext.Provider value={{ omniboxDropdownOpen: false } as never}>
                <AppUpdateContext.Provider
                  value={{
                    updateState: DEFAULT_APP_UPDATE_STATE,
                    checkForUpdates: async () => DEFAULT_APP_UPDATE_STATE,
                    downloadUpdate: async () => DEFAULT_APP_UPDATE_STATE,
                    installAndRestart: async () => true,
                    bannerDismissed: true,
                    dismissBanner: vi.fn(),
                  }}
                >
                  <ShieldStatsContext.Provider
                    value={{ shieldStats, recentBlocked: [] } as never}
                  >
                    <SiteSecurityContext.Provider
                      value={{ activeSiteSecurity: null, refreshSiteSecurity: vi.fn(async () => {}) } as never}
                    >
                      <TunnelContext.Provider
                        value={{
                          tunnelStatus,
                          tunnelConfig,
                          tunnelTesting: false,
                          lastTestResult: null,
                          setTunnelMode: vi.fn(async () => tunnelStatus),
                          quickToggleTunnel: vi.fn(async () => tunnelStatus),
                          updateTunnelConfig,
                          newTorCircuit: vi.fn(async () => true),
                          testTunnelConnection: vi.fn(async () => ({
                            ok: true,
                            mode: tunnelStatus.mode,
                            dohOk: true,
                            message: '',
                          })),
                        }}
                      >
                        <PermissionPromptContext.Provider
                          value={{ currentPrompt: null, toggleForgetfulDomain: vi.fn() } as never}
                        >
                          <StatusBarContext.Provider value={{ statusBarText: '' }}>
                            <VaultAutofillContext.Provider value={{ inlineAutofillPrompt: null } as never}>
                              <OverlayCoreContext.Provider value={overlayVal as never}>
                                <ToastListContext.Provider value={{ toasts }}>
                                  <ToastActionsContext.Provider value={{ showToast, dismissToast }}>
                                    <I18nProvider>{children}</I18nProvider>
                                  </ToastActionsContext.Provider>
                                </ToastListContext.Provider>
                              </OverlayCoreContext.Provider>
                            </VaultAutofillContext.Provider>
                          </StatusBarContext.Provider>
                        </PermissionPromptContext.Provider>
                      </TunnelContext.Provider>
                    </SiteSecurityContext.Provider>
                  </ShieldStatsContext.Provider>
                </AppUpdateContext.Provider>
              </OmniboxOverlayContext.Provider>
            </BookmarksContext.Provider>
          </TabsCoreContext.Provider>
        </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('Wave 4 Remediation Behavioral Regressions (FE-01/04/07/08, UX-01/02/03/04/07, DES-03, WIRE-05/06)', () => {
  beforeEach(async () => {
    document.documentElement.dir = 'ltr';
    localStorage.clear();
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetLocaleCache();
    document.documentElement.dir = 'ltr';
  });

  it('FE-01: VaultAutofillProvider guards against post-unmount state updates when in-flight fetches settle', async () => {
    const deferredCards = makeDeferred<VaultCardSummary[]>();
    const deferredAddrs = makeDeferred<never[]>();
    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      vault: {
        ...base.vault,
        getCards: () => deferredCards.promise,
        getAddresses: () => deferredAddrs.promise,
      },
      on: {
        ...base.on,
        vaultStatus: (cb) => {
          queueMicrotask(() =>
            cb({
              initialized: true,
              unlocked: true,
              entryCount: 0,
              usesSafeStorage: true,
              autoLockMinutes: 15,
            })
          );
          return () => {};
        },
      },
    };
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    const { unmount } = render(
      <ApiContext.Provider value={api}>
        <VaultAutofillProvider api={api}>
          <div data-testid="vf-child">ok</div>
        </VaultAutofillProvider>
      </ApiContext.Provider>
    );

    await act(async () => {
      await Promise.resolve();
    });
    unmount();

    await act(async () => {
      deferredCards.resolve([
        {
          id: 'c1',
          label: 'Card',
          cardholderName: 'Test User',
          brand: 'visa',
          last4: '4242',
          expMonth: 12,
          expYear: 2030,
          createdAt: 1,
          updatedAt: 1,
        },
      ]);
      deferredAddrs.resolve([]);
      await Promise.resolve();
    });

    expect(errorSpy).not.toHaveBeenCalled();
  });

  it('FE-04: useAiStreams cancels active stream on unmount and keeps subscription alive across locale switch', async () => {
    const cancelSpy = vi.fn(async () => true);
    let capturedRequestId = '';
    let chunkCb: ((p: { requestId: string; seq: number; delta: string; fullText: string }) => void) | null = null;
    let doneCb: ((p: { requestId: string; ok: boolean; fullText: string; error?: string }) => void) | null = null;
    let subMountCount = 0;
    let unsubCount = 0;

    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      ai: {
        ...base.ai,
        cancel: cancelSpy,
        chatStream: vi.fn(async (_messages, options) => {
          capturedRequestId = options?.requestId ?? '';
          return { ok: true, streaming: true, requestId: capturedRequestId };
        }),
      },
      on: {
        ...base.on,
        aiStreamChunk: (cb) => {
          subMountCount += 1;
          chunkCb = cb;
          return () => {
            unsubCount += 1;
            chunkCb = null;
          };
        },
        aiStreamDone: (cb) => {
          doneCb = cb;
          return () => {
            doneCb = null;
          };
        },
      },
    };

    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const tabs = [makeTab('t1')];
    let runChat!: ReturnType<typeof useAiStreams>['runChatRequest'];

    const StreamHarness: React.FC<{ tFn: (k: string) => string }> = ({ tFn }) => {
      const state = useAiStreams({
        api,
        tabs,
        workspaces: DEFAULT_WORKSPACES,
        activeTabId: 't1',
        isPrivateMode: false,
        isWebPage: true,
        includeContext: false,
        sessionKey: 'normal',
        privateSessionKey: 'priv',
        showToast: vi.fn(),
        t: tFn,
      });
      runChat = state.runChatRequest;
      return (
        <div data-testid="ai-text">
          {state.messages.map((m) => m.content).join('|')}
        </div>
      );
    };

    const tEn = (k: string) => `en:${k}`;
    const tTr = (k: string) => `tr:${k}`;
    const { rerender, unmount } = render(<StreamHarness tFn={tEn} />);
    expect(subMountCount).toBe(1);

    await act(async () => {
      await runChat([{ role: 'user', content: 'hello', timestamp: 1 }], 'normal', false);
    });

    // Locale switch swaps `t` identity — must NOT tear down live stream subscription
    rerender(<StreamHarness tFn={tTr} />);
    expect(subMountCount).toBe(1);
    expect(unsubCount).toBe(0);

    // Emit chunk while mounted after locale change
    expect(capturedRequestId).toBeTruthy();
    await act(async () => {
      chunkCb?.({ requestId: capturedRequestId, seq: 1, delta: 'Streaming...', fullText: 'Streaming...' });
      await new Promise((r) => setTimeout(r, 20));
    });

    // Unmount with active stream -> cancels via api.ai.cancel and avoids setState error
    unmount();
    expect(cancelSpy).toHaveBeenCalledWith(capturedRequestId);
    expect(doneCb).toBeNull();
    expect(errorSpy).not.toHaveBeenCalled();
  });

  it('FE-07 & FE-08: Sidebar usePointerResize and SplitViewStage gutter drag ignore foreign pointerId and clean up', () => {
    const origRaf = window.requestAnimationFrame;
    const origCancelRaf = window.cancelAnimationFrame;
    window.requestAnimationFrame = (cb: FrameRequestCallback) => {
      cb(0);
      return 1;
    };
    window.cancelAnimationFrame = () => {};

    try {
      const onDragWidth = vi.fn();
      const onCommit = vi.fn();
      const SidebarResizeHarness: React.FC = () => {
        const resizingRef = React.useRef(false);
        const startResize = usePointerResize(resizingRef);
        return (
          <div
            data-testid="sidebar-handle"
            onPointerDown={(e) =>
              startResize(e, {
                enabled: true,
                startWidth: 360,
                clamp: (w) => Math.max(280, Math.min(560, w)),
                onDragWidth,
                onCommit,
              })
            }
          />
        );
      };

      const s = render(<SidebarResizeHarness />);
      const handle = screen.getByTestId('sidebar-handle');
      fireEvent.pointerDown(handle, { button: 0, clientX: 500, pointerId: 10 });
      // Foreign pointer must be ignored
      fireEvent.pointerMove(window, { clientX: 400, pointerId: 99 });
      fireEvent.pointerUp(window, { clientX: 400, pointerId: 99 });
      expect(onDragWidth).not.toHaveBeenCalled();
      expect(onCommit).not.toHaveBeenCalled();
      // Matching pointer resizes & commits
      fireEvent.pointerMove(window, { clientX: 440, pointerId: 10 });
      expect(onDragWidth).toHaveBeenCalledWith(420);
      fireEvent.pointerUp(window, { clientX: 440, pointerId: 10 });
      expect(onCommit).toHaveBeenCalledWith(420);
      s.unmount();

      // SplitViewStage cols-2 gutter drag filters pointerId
      const api = createPreviewFallbackAPI();
      const setRatioSpy = vi.spyOn(api.splitView, 'setRatio').mockResolvedValue({} as never);
      const t1 = makeTab('left', { url: 'aether://bookmarks' });
      const t2 = makeTab('right', { url: 'aether://history' });
      const vpRef = React.createRef<HTMLDivElement>();
      const splitView: SplitViewState = {
        enabled: true,
        layout: 'cols-2',
        leftTabId: 'left',
        rightTabId: 'right',
        activePane: 'left',
        ratio: 0.5,
      };
      const { container } = render(
        <Harness api={api} tabs={[t1, t2]} splitView={splitView}>
          <SplitViewStage
            edgeToEdge={false}
            useFramedCanvas
            isPrivateMode={false}
            isFullScreen={false}
            isSplitActive
            splitView={splitView}
            splitPaneSlots={[
              { paneIndex: 0, tab: t1 },
              { paneIndex: 1, tab: t2 },
            ]}
            activeTab={t1}
            leftSplitTab={t1}
            rightSplitTab={t2}
            showInternalPage={false}
            readerContent={null}
            viewportRef={vpRef}
            bindViewportRef={(el) => {
              (vpRef as React.MutableRefObject<HTMLDivElement | null>).current = el;
              if (el) {
                Object.defineProperty(el, 'getBoundingClientRect', {
                  configurable: true,
                  value: () => ({ left: 0, top: 0, width: 1000, height: 600, right: 1000, bottom: 600 }),
                });
              }
            }}
          />
        </Harness>
      );
      const gutter = container.querySelector('[data-split-gutter="cols-2"]')!;
      expect(gutter).toBeTruthy();
      fireEvent.pointerDown(gutter, { button: 0, clientX: 500, pointerId: 7 });
      fireEvent.pointerMove(window, { clientX: 300, pointerId: 88 });
      fireEvent.pointerUp(window, { clientX: 300, pointerId: 88 });
      expect(setRatioSpy).not.toHaveBeenCalled();
      fireEvent.pointerMove(window, { clientX: 600, pointerId: 7 });
      fireEvent.pointerUp(window, { clientX: 600, pointerId: 7 });
      expect(setRatioSpy).toHaveBeenCalledTimes(1);
    } finally {
      window.requestAnimationFrame = origRaf;
      window.cancelAnimationFrame = origCancelRaf;
    }
  });

  it('UX-01: F11 fullscreen keeps CheckpointModalRegion, PermissionPromptRegion, and ToastContainer mounted', async () => {
    let checkpointCb: ((c: CheckpointChallenge | null) => void) | null = null;
    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      on: {
        ...base.on,
        pilotCheckpoint: (cb) => {
          checkpointCb = cb;
          return () => {
            checkpointCb = null;
          };
        },
      },
    };
    const prompt: PermissionPromptPayload = {
      requestId: 'perm-fs-1',
      tabId: 't1',
      origin: 'https://meet.example.com',
      permission: 'camera',
    };
    const overlayRef = React.createRef<HTMLDivElement>();
    const vpRef = React.createRef<HTMLDivElement>();
    const toast: ToastItem = { id: 42, message: 'Fullscreen Toast', tone: 'info' };

    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <SettingsCoreContext.Provider
            value={{
              settings: { ...DEFAULT_SETTINGS, language: 'en', aiPosture: 'pilot' },
              accentId: 'cobalt',
              setAccentId: vi.fn(),
              customAccentHex: '',
              setCustomAccentHex: vi.fn(),
              hydrated: true,
            }}
          >
            <TunnelContext.Provider
              value={{
                tunnelStatus: DEFAULT_TUNNEL_STATUS,
                tunnelConfig: DEFAULT_TUNNEL_CONFIG,
                tunnelTesting: false,
                lastTestResult: null,
                setTunnelMode: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                quickToggleTunnel: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                updateTunnelConfig: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                newTorCircuit: vi.fn(async () => true),
                testTunnelConnection: vi.fn(async () => ({
                  ok: true,
                  mode: 'off' as const,
                  dohOk: true,
                  message: '',
                })),
              }}
            >
              <TabsCoreContext.Provider
                value={{
                  ready: true,
                  tabs: [makeTab('t1')],
                  workspaceTabs: [makeTab('t1')],
                  activeTabId: 't1',
                  activeTab: makeTab('t1'),
                  workspaces: DEFAULT_WORKSPACES,
                  activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
                  activeWorkspace: DEFAULT_WORKSPACES[0]!,
                  tabGroups: [],
                  splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
                  uncleanShutdown: false,
                  dismissCrashBanner: vi.fn(),
                  openInternalPage: vi.fn(async () => {}),
                  toggleReaderMode: vi.fn(async () => {}),
                  closeTabsToRight: vi.fn(async () => 0),
                }}
              >
                <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: vi.fn(async () => {}) }}>
                  <OmniboxOverlayContext.Provider value={{ omniboxDropdownOpen: false } as never}>
                    <AppUpdateContext.Provider
                      value={{
                        updateState: DEFAULT_APP_UPDATE_STATE,
                        checkForUpdates: async () => DEFAULT_APP_UPDATE_STATE,
                        downloadUpdate: async () => DEFAULT_APP_UPDATE_STATE,
                        installAndRestart: async () => true,
                        bannerDismissed: true,
                        dismissBanner: vi.fn(),
                      }}
                    >
                      <PermissionPromptContext.Provider
                        value={{
                          currentPrompt: prompt,
                          respondPermission: vi.fn(),
                          toggleForgetfulDomain: vi.fn(),
                        } as never}
                      >
                        <StatusBarContext.Provider value={{ statusBarText: '' }}>
                          <VaultAutofillContext.Provider value={{ inlineAutofillPrompt: null } as never}>
                            <OverlayCoreContext.Provider
                              value={{
                                activePopover: 'none',
                                setActivePopover: vi.fn(),
                                sidebarPanel: 'none',
                                setSidebarPanel: vi.fn(),
                                findBarOpen: false,
                                setFindBarOpen: vi.fn(),
                                commandPaletteOpen: false,
                                setCommandPaletteOpen: vi.fn(),
                                visualSwitcherOpen: false,
                                setVisualSwitcherOpen: vi.fn(),
                                clearDataModalOpen: false,
                                setClearDataModalOpen: vi.fn(),
                                qrModalOpen: false,
                                setQrModalOpen: vi.fn(),
                                regionCaptureOpen: false,
                                setRegionCaptureOpen: vi.fn(),
                                zenMode: false,
                                setZenMode: vi.fn(),
                                focusOmnibox: vi.fn(),
                              } as never}
                            >
                              <ToastListContext.Provider value={{ toasts: [toast] }}>
                                <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
                                  <I18nProvider>
                                    <ShellOverlaysLayer
                                      overlayRegionRef={overlayRef}
                                      viewportRef={vpRef}
                                      isFullScreen
                                      fullscreenChromeRevealed={false}
                                      setFullscreenChromeRevealed={vi.fn()}
                                      useVerticalAura
                                      useIslandHeader={false}
                                      zenMode={false}
                                      findBarOpen={false}
                                      activePopover="none"
                                      qrModalOpen={false}
                                      regionCaptureOpen={false}
                                      visualSwitcherOpen={false}
                                      clearDataModalOpen={false}
                                      commandPaletteOpen={false}
                                      tabContextMenu={null}
                                      showOnboarding={false}
                                      mouseGesturesEnabled={false}
                                      hasVisibleWebTab
                                      hasBlockingOverlay={false}
                                    />
                                  </I18nProvider>
                                </ToastActionsContext.Provider>
                              </ToastListContext.Provider>
                            </OverlayCoreContext.Provider>
                          </VaultAutofillContext.Provider>
                        </StatusBarContext.Provider>
                      </PermissionPromptContext.Provider>
                    </AppUpdateContext.Provider>
                  </OmniboxOverlayContext.Provider>
                </BookmarksContext.Provider>
              </TabsCoreContext.Provider>
            </TunnelContext.Provider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    // ToastContainer visible during F11 fullscreen
    expect(screen.getByText('Fullscreen Toast')).toBeTruthy();
    // PermissionPromptBanner visible during F11 fullscreen
    await waitFor(() => {
      expect(screen.getByText(/https:\/\/meet\.example\.com/)).toBeTruthy();
    });
    // Trigger CheckpointModal during F11 fullscreen
    await act(async () => {
      checkpointCb?.({
        id: 'cp-fs-1',
        runId: 'run-1',
        tabId: 't1',
        action: 'click',
        tier: 'T3',
        reason: 'Confirm payment in fullscreen',
        expiresAtUnix: Math.floor(Date.now() / 1000) + 60,
      } as unknown as CheckpointChallenge);
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(screen.getByRole('alertdialog')).toBeTruthy();
    });
  });

  it('UX-02 / DES-03: RTL HorizontalTabStrip mirrors ArrowLeft/ArrowRight focus navigation and scroll chevrons', async () => {
    const tabs = [makeTab('a'), makeTab('b'), makeTab('c')];
    render(
      <Harness tabs={tabs} activeTabId="a">
        <HorizontalTabStrip />
      </Harness>
    );
    // Apply RTL after I18nProvider en mount effect so dir stays 'rtl'
    document.documentElement.dir = 'rtl';

    const tabEls = screen.getAllByRole('tab');
    expect(tabEls).toHaveLength(3);
    tabEls[0]!.focus();
    // In RTL, ArrowLeft moves forward (0 -> 1) and ArrowRight wraps backward (0 -> 2)
    fireEvent.keyDown(tabEls[0]!, { key: 'ArrowLeft' });
    expect(document.activeElement).toBe(tabEls[1]);
    fireEvent.keyDown(tabEls[1]!, { key: 'ArrowRight' });
    expect(document.activeElement).toBe(tabEls[0]);
    fireEvent.keyDown(tabEls[0]!, { key: 'ArrowRight' });
    expect(document.activeElement).toBe(tabEls[2]);
  });

  it('UX-03: VaultRecoveryKeyModal keeps Confirm disabled after Copy until Download or Acknowledge', async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    render(
      <Harness>
        <VaultRecoveryKeyModal open recoveryKey="AETHER-KEY-ONLY-COPY" onConfirm={vi.fn()} />
      </Harness>
    );

    const confirmBtn = screen.getByRole('button', {
      name: translateCached('en', 'vault.recoveryKeyConfirmed'),
    }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.copy') }));
    });
    expect(writeText).toHaveBeenCalledWith('AETHER-KEY-ONLY-COPY');
    expect(confirmBtn.disabled).toBe(true);

    fireEvent.click(screen.getByRole('checkbox'));
    expect(confirmBtn.disabled).toBe(false);
  });

  it('UX-04: HorizontalTabStrip and VerticalTabScrollBody support Alt+Shift+Arrow reorder and Delete close (skipping pinned)', async () => {
    const base = createPreviewFallbackAPI();
    const reorderSpy = vi.spyOn(base.tabs, 'reorder').mockResolvedValue({} as never);
    const closeSpy = vi.spyOn(base.tabs, 'close').mockResolvedValue(true as never);
    const pinned = makeTab('pin', { isPinned: true });
    const t1 = makeTab('t1');
    const t2 = makeTab('t2');

    const h = render(
      <Harness api={base} tabs={[pinned, t1, t2]} activeTabId="t1">
        <HorizontalTabStrip />
      </Harness>
    );
    const tabEls = screen.getAllByRole('tab');
    // Alt+Shift+ArrowRight moves t1 right
    await act(async () => {
      fireEvent.keyDown(tabEls[1]!, { key: 'ArrowRight', altKey: true, shiftKey: true });
    });
    await waitFor(() => {
      expect(reorderSpy).toHaveBeenCalled();
    });
    // Delete on pinned tab must NOT close it
    await act(async () => {
      fireEvent.keyDown(tabEls[0]!, { key: 'Delete' });
    });
    expect(closeSpy).not.toHaveBeenCalled();
    // Delete on non-pinned tab closes it
    await act(async () => {
      fireEvent.keyDown(tabEls[1]!, { key: 'Delete' });
    });
    await waitFor(() => {
      expect(closeSpy).toHaveBeenCalledWith('t1');
    });
    h.unmount();

    // VerticalTabScrollBody Alt+Shift+ArrowDown reorder + Delete
    reorderSpy.mockClear();
    closeSpy.mockClear();
    const onReorder = vi.fn();
    const onClose = vi.fn();
    const listRef = React.createRef<HTMLDivElement>();
    render(
      <Harness api={base} tabs={[t1, t2]} activeTabId="t1">
        <VerticalTabScrollBody
          listRef={listRef}
          verticalTabsCollapsed={false}
          externalDropPreview={{ active: false }}
          filter=""
          autoTabIslands={false}
          ungroupedDomains={[]}
          onRegroupAllIslands={vi.fn()}
          filteredTabs={[t1, t2]}
          todayTabCount={0}
          essentialsTabs={[]}
          pinnedTabs={[]}
          pinnedIds={[]}
          essentialsAndTodayEnabled={false}
          nestedAndLiveFoldersEnabled={false}
          todayAutoArchiveHours={24}
          folderTree={[]}
          workspaceFoldersCount={0}
          verticalUnpinnedEntries={[
            { kind: 'single', key: 't1', tab: t1 },
            { kind: 'single', key: 't2', tab: t2 },
          ]}
          visibleUnpinnedIds={['t1', 't2']}
          collapsedDomains={{}}
          pairedSplitTabs={null}
          splitView={{ enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 }}
          activeWorkspace={DEFAULT_WORKSPACES[0]!}
          activeWorkspaceId={DEFAULT_WORKSPACES[0]!.id}
          activeTab={t1}
          activeTabId="t1"
          isNarrowWidth={false}
          shared={{
            activeTabId: 't1',
            activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
            selectedSet: new Set<string>(),
            verticalTabsCollapsed: false,
            isUnifiedStrip: false,
            isNarrowWidth: false,
            ecoReducedMotion: true,
            dragState: null,
            splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 },
            workspaceColorHex: '#3b82f6',
            workspaceColorById: new Map(),
            focusableTabId: 't1',
            onActivate: vi.fn(),
            onMultiSelect: vi.fn(),
            onClose,
            onToggleMute: vi.fn(),
            onContextMenu: vi.fn(),
            onPointerDownTab: vi.fn(),
            onReorder,
            t: (k: string) => translateCached('en', k),
          } as never}
          onToggleIslandCollapsed={vi.fn()}
          onUngroupIslandDomain={vi.fn()}
          onOpenGroupContextMenu={vi.fn()}
          onNewTab={vi.fn(async () => {})}
        />
      </Harness>
    );
    const vTabs = screen.getAllByRole('tab');
    fireEvent.keyDown(vTabs[0]!, { key: 'ArrowDown', altKey: true, shiftKey: true });
    expect(onReorder).toHaveBeenCalledWith('t1', 't2', true);
    fireEvent.keyDown(vTabs[0]!, { key: 'Delete' });
    expect(onClose).toHaveBeenCalledWith('t1');
  });

  it('UX-07: PermissionPromptBanner defaults remember=false and resets on prompt change', async () => {
    let promptCb: ((p: PermissionPromptPayload) => void) | null = null;
    const respondPermissionPrompt = vi.fn().mockResolvedValue({ ok: true });
    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      security: { ...base.security, respondPermissionPrompt },
      on: {
        ...base.on,
        permissionPrompt: (cb) => {
          promptCb = cb;
          return () => {
            promptCb = null;
          };
        },
      },
    };

    render(
      <Harness api={api}>
        <PermissionPromptProvider api={api}>
          <PermissionPromptBanner />
        </PermissionPromptProvider>
      </Harness>
    );

    act(() => {
      promptCb?.({
        requestId: 'p1',
        tabId: 't1',
        origin: 'https://a.example',
        permission: 'notifications',
      });
    });
    const rememberBox = await screen.findByRole('checkbox');
    expect(rememberBox.getAttribute('aria-checked')).toBe('false');

    // Enqueue a second prompt, check remember on p1, respond to p1 -> queue advances to p2 and remember resets to false
    act(() => {
      promptCb?.({
        requestId: 'p2',
        tabId: 't1',
        origin: 'https://b.example',
        permission: 'geolocation',
      });
    });
    fireEvent.click(rememberBox);
    expect(rememberBox.getAttribute('aria-checked')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'permissions.allow') }));
    await waitFor(() => {
      expect(respondPermissionPrompt).toHaveBeenCalledWith({
        requestId: 'p1',
        origin: 'https://a.example',
        permission: 'notifications',
        decision: 'allow',
        remember: true,
      });
    });
    await waitFor(() => {
      expect(screen.getByText(/https:\/\/b\.example/)).toBeTruthy();
    });
    expect((await screen.findByRole('checkbox')).getAttribute('aria-checked')).toBe('false');

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'permissions.allow') }));
    await waitFor(() => {
      expect(respondPermissionPrompt).toHaveBeenCalledWith({
        requestId: 'p2',
        origin: 'https://b.example',
        permission: 'geolocation',
        decision: 'allow',
        remember: false,
      });
    });
  });

  it('WIRE-05 & WIRE-06: ShieldPopover resetStats calls resetShieldStats and DomainRulesCards adds/removes customWhitelist', async () => {
    const base = createPreviewFallbackAPI();
    const resetShieldStats = vi.fn(async () => {});
    const updateShieldConfig = vi.fn(async () => DEFAULT_SETTINGS.shield);
    const api: AetherAPI = {
      ...base,
      security: {
        ...base.security,
        resetShieldStats,
        updateShieldConfig,
        getShieldStats: vi.fn(async () => ({ ...DEFAULT_SHIELD_STATS, totalBlocked: 0 })),
      },
    };
    const showToast = vi.fn();

    const sp = render(
      <Harness
        api={api}
        overlay={{ activePopover: 'shield' }}
        shieldStats={{ ...DEFAULT_SHIELD_STATS, totalBlocked: 42 }}
        showToast={showToast}
      >
        <ShieldPopover />
      </Harness>
    );

    const resetBtn = await screen.findByRole('button', {
      name: translateCached('en', 'shield.resetStats'),
    });
    await act(async () => {
      fireEvent.click(resetBtn);
    });
    await waitFor(() => {
      expect(resetShieldStats).toHaveBeenCalledTimes(1);
    });
    sp.unmount();

    const onUpdateShield = vi.fn(async () => {});
    const { rerender } = render(
      <Harness api={api} showToast={showToast}>
        <DomainRulesCards
          forgetfulDomains={[]}
          customWhitelist={[]}
          customBlocklist={[]}
          neverSaveOrigins={[]}
          onUpdateShield={onUpdateShield}
        />
      </Harness>
    );
    const wlInput = screen.getByLabelText(translateCached('en', 'settings.whitelistTitle'));
    fireEvent.change(wlInput, { target: { value: 'docs.example.org' } });
    await act(async () => {
      fireEvent.submit(wlInput.closest('form')!);
    });
    await waitFor(() => {
      expect(updateShieldConfig).toHaveBeenCalledWith({
        customWhitelist: ['docs.example.org'],
      });
    });

    rerender(
      <Harness api={api} showToast={showToast}>
        <DomainRulesCards
          forgetfulDomains={[]}
          customWhitelist={['docs.example.org']}
          customBlocklist={[]}
          neverSaveOrigins={[]}
          onUpdateShield={onUpdateShield}
        />
      </Harness>
    );
    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', {
          name: `${translateCached('en', 'common.delete')} docs.example.org`,
        })
      );
    });
    await waitFor(() => {
      expect(onUpdateShield).toHaveBeenCalledWith({
        customWhitelist: [],
      });
    });
  });

  it('TunnelPopover dirty-draft guard preserves user torBridges edits when async getConfig resolves stale data', async () => {
    const deferredCfg = makeDeferred<TunnelConfig>();
    const updateTunnelConfig = vi.fn(async (patch: Partial<TunnelConfig>) => ({
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'tor' as const,
      state: 'connected' as const,
      ...patch,
    }));
    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      tunnel: {
        ...base.tunnel,
        getConfig: () => deferredCfg.promise,
      },
    };

    render(
      <Harness
        api={api}
        overlay={{ activePopover: 'tunnel' }}
        tunnelStatus={{
          ...DEFAULT_TUNNEL_STATUS,
          mode: 'tor',
          state: 'connected',
          onionSupported: true,
        }}
        tunnelConfig={{
          ...DEFAULT_TUNNEL_CONFIG,
          mode: 'tor',
          torBridges: ['obfs4 192.0.2.1:443'],
        }}
        updateTunnelConfig={updateTunnelConfig}
      >
        <TunnelPopover />
      </Harness>
    );

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'tunnel.advancedTor') })
    );
    const bridgesInput = screen.getByLabelText(
      translateCached('en', 'tunnel.torBridgesLabel')
    ) as HTMLTextAreaElement;
    fireEvent.change(bridgesInput, {
      target: { value: 'obfs4 192.0.2.1:443\nsnowflake 192.0.2.2:80' },
    });

    // Late stale getConfig response must NOT overwrite the user's dirty draft
    await act(async () => {
      deferredCfg.resolve({ ...DEFAULT_TUNNEL_CONFIG, mode: 'tor', torBridges: [] });
      await Promise.resolve();
    });
    expect(bridgesInput.value).toBe('obfs4 192.0.2.1:443\nsnowflake 192.0.2.2:80');

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.save') }));
    });
    await waitFor(() => {
      expect(updateTunnelConfig).toHaveBeenCalledWith({
        torBridges: ['obfs4 192.0.2.1:443', 'snowflake 192.0.2.2:80'],
      });
    });
  });

  it('resetIgnoredErrorsForTests/getIgnoredErrorsForTests and resetTabIslandsForTests reset module state cleanly', () => {
    resetIgnoredErrorsForTests();
    logIgnoredError('wave6.testScope', new Error('boom'));
    const entries = getIgnoredErrorsForTests();
    expect(entries.length).toBe(1);
    expect(entries[0]?.scope).toBe('wave6.testScope');
    resetIgnoredErrorsForTests();
    expect(getIgnoredErrorsForTests().length).toBe(0);

    resetTabIslandsForTests();
    ungroupIslandDomain('example.com');
    expect(localStorage.getItem('aether.ungroupedIslands')).toContain('example.com');
    resetTabIslandsForTests();
    expect(localStorage.getItem('aether.ungroupedIslands')).toBeNull();
  });
});
