// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React, { useRef, useState } from 'react';
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type {
  BrowserSettings,
  DownloadItem,
  SearchEngine,
  Tab,
} from '@shared/types';
import type {
  InlineAutofillRequest,
  ShieldConfig,
  TotpCode,
  TunnelTestResult,
  VaultEntry,
  VaultEntrySummary,
  VaultStatus,
} from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  AppUpdateContext,
  AutofillOverlayContext,
  BookmarksContext,
  BoostsContext,
  DEFAULT_APP_UPDATE_STATE,
  DEFAULT_SHIELD_STATS,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  DownloadsContext,
  FindResultContext,
  FocusTimerContext,
  MetricsContext,
  OmniboxOverlayContext,
  OverlayContext,
  OverlayCoreContext,
  PermissionPromptContext,
  SettingsCoreContext,
  ShieldStatsContext,
  SiteSecurityContext,
  StatusBarContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
  TranslateStatesContext,
  TunnelContext,
  VaultAutofillContext,
  WindowStateContext,
} from '../src/renderer/src/store/contexts';
import { INERT_DEPTH_ATTR, useModalInert } from '../src/renderer/src/hooks/useModalInert';
import {
  AI_PENDING_CONTEXT_TABS_KEY,
  AI_PENDING_PROMPT_KEY,
  AI_PREFILL_PROMPT_EVENT,
  AI_SUBMIT_PROMPT_EVENT,
  clearPendingAiPrompt,
  consumePendingAiPrompt,
  handoffAiPrompt,
  type AiSubmitPromptDetail,
} from '../src/renderer/src/utils/aiPromptHandoff';
import { registerNativeClipboardBridge } from '../src/renderer/src/utils/clipboard';
import { VaultPage } from '../src/renderer/src/components/pages/VaultPage';
import { ShieldPopover } from '../src/renderer/src/components/popovers/ShieldPopover';
import { DownloadsPopover } from '../src/renderer/src/components/popovers/DownloadsPopover';
import { NtpBentoGrid } from '../src/renderer/src/components/pages/newtab/NtpBentoGrid';
import { BENTO_TASKS_KEY } from '../src/renderer/src/components/pages/newtab/bento/bentoStorage';
import { useNtpSearch } from '../src/renderer/src/components/pages/newtab/useNtpSearch';
import { InlineAutofillBanner } from '../src/renderer/src/components/shell/InlineAutofillBanner';
import { SyncTierCard } from '../src/renderer/src/components/settings/sync/SyncTierCard';
import { MouseGestureOverlay } from '../src/renderer/src/components/shell/MouseGestureOverlay';
import { AiPhase4Card } from '../src/renderer/src/components/settings/ai-import/AiPhase4Card';

const ROOT = path.resolve(__dirname, '..');

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example',
    url: 'https://example.com',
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
    zoomFactor: 1,
    memoryKB: 32_000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    ...overrides,
  };
}

function makeDownload(overrides: Partial<DownloadItem> = {}): DownloadItem {
  return {
    id: 'dl-1',
    filename: 'report.pdf',
    url: 'https://example.com/report.pdf',
    savePath: 'C:/Downloads/report.pdf',
    mimeType: 'application/pdf',
    totalBytes: 1024,
    receivedBytes: 512,
    speedBytesPerSec: 128,
    state: 'progressing',
    startedAt: Date.now(),
    isDangerous: false,
    ...overrides,
  };
}

interface WrapperOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  activePopover?: 'none' | 'shield' | 'downloads';
  downloads?: DownloadItem[];
  inlineAutofillPrompt?: InlineAutofillRequest | null;
  showToast?: (message: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  workCanvasEnabled?: boolean;
}

const TestWrapper: React.FC<{ options?: WrapperOptions; children: React.ReactNode }> = ({
  options = {},
  children,
}) => {
  const api = React.useMemo(() => options.api ?? createPreviewFallbackAPI(), [options.api]);
  const settings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...options.settings,
    ...(options.workCanvasEnabled !== undefined
      ? {
          featureCapabilitiesOverride: {
            ...options.settings?.featureCapabilitiesOverride,
            workCanvasEnabled: options.workCanvasEnabled,
          },
        }
      : {}),
  };
  const [accentId, setAccentId] = useState('cobalt');
  const [customAccentHex, setCustomAccentHex] = useState('#5b8def');
  const [activePopover, setActivePopover] = useState<'none' | 'shield' | 'downloads'>(
    options.activePopover ?? 'none'
  );
  const tabs = options.tabs ?? [makeTab()];
  const activeTabId =
    options.activeTabId !== undefined ? options.activeTabId : (tabs[0]?.id ?? null);
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? null;
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeTab?.workspaceId) ?? DEFAULT_WORKSPACES[0]!;
  const showToast = options.showToast ?? vi.fn();

  const overlayCoreValue = {
    sidebarPanel: 'none' as const,
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    activePopover,
    setActivePopover: (p: typeof activePopover | string) => {
      if (p === 'none' || p === 'shield' || p === 'downloads') {
        setActivePopover(p);
      }
    },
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
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    closeAllOverlays: vi.fn(),
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId,
          setAccentId,
          customAccentHex,
          setCustomAccentHex,
          hydrated: true,
        }}
      >
        <BoostsContext.Provider
          value={{
            boosts: {},
            updateSiteBoost: vi.fn(async () => {}),
            resetSiteBoost: vi.fn(async () => {}),
          }}
        >
          <MetricsContext.Provider value={{ metrics: null }}>
            <ShieldStatsContext.Provider
              value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}
            >
              <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
                <ToastListContext.Provider value={{ toasts: [] }}>
                  <FocusTimerContext.Provider
                    value={{
                      focusTimer: { running: false, secondsLeft: 1500, presetMinutes: 25 },
                      toggleFocusTimer: vi.fn(),
                      resetFocusTimer: vi.fn(),
                      setFocusTimerPreset: vi.fn(),
                    }}
                  >
                    <StatusBarContext.Provider value={{ statusBarText: '' }}>
                      <OmniboxOverlayContext.Provider
                        value={{
                          omniboxDropdownOpen: false,
                          setOmniboxDropdownOpen: vi.fn(),
                          omniboxFocusTrigger: 0,
                          focusOmnibox: vi.fn(),
                        }}
                      >
                        <AutofillOverlayContext.Provider
                          value={{
                            passwordPrompt: null,
                            setPasswordPrompt: vi.fn(),
                            autofillState: null,
                            setAutofillState: vi.fn(),
                            lastScreenshot: null,
                            setLastScreenshot: vi.fn(),
                          }}
                        >
                          <VaultAutofillContext.Provider
                            value={{
                              vaultCards: [],
                              vaultAddresses: [],
                              inlineAutofillPrompt: options.inlineAutofillPrompt ?? null,
                              refreshVaultCardsAndAddresses: vi.fn(async () => {}),
                              getVaultCard: vi.fn(async () => null),
                              saveVaultCard: vi.fn(async () => null),
                              deleteVaultCard: vi.fn(async () => false),
                              saveVaultAddress: vi.fn(async () => null),
                              deleteVaultAddress: vi.fn(async () => false),
                              triggerInlineAutofill: vi.fn(async () => ({ ok: true })),
                              dismissInlineAutofillPrompt: vi.fn(),
                            }}
                          >
                            <OverlayCoreContext.Provider value={overlayCoreValue}>
                              <OverlayContext.Provider
                                value={{
                                  ...overlayCoreValue,
                                  lastScreenshot: null,
                                  setLastScreenshot: vi.fn(),
                                  passwordPrompt: null,
                                  setPasswordPrompt: vi.fn(),
                                  autofillState: null,
                                  setAutofillState: vi.fn(),
                                }}
                              >
                                <DownloadsContext.Provider
                                  value={{
                                    downloads: options.downloads ?? [],
                                    hasUnreadDownload: false,
                                    clearUnreadDownload: vi.fn(),
                                  }}
                                >
                                  <WindowStateContext.Provider
                                    value={{
                                      windowState: {
                                        isMaximized: false,
                                        isFullScreen: false,
                                        isFocused: true,
                                        width: 1280,
                                        height: 800,
                                      },
                                    }}
                                  >
                                    <SiteSecurityContext.Provider
                                      value={{
                                        activeSiteSecurity: {
                                          url: activeTab?.url ?? 'https://example.com',
                                          origin: 'https://example.com',
                                          state: 'secure',
                                          isHttps: true,
                                          isWhitelisted: false,
                                          blockedOnPage: 2,
                                          permissions: [],
                                          mixedContent: false,
                                        },
                                        refreshSiteSecurity: vi.fn(async () => {}),
                                      }}
                                    >
                                      <BookmarksContext.Provider
                                        value={{
                                          bookmarks: [],
                                          refreshBookmarks: vi.fn(async () => {}),
                                        }}
                                      >
                                        <FindResultContext.Provider value={{ findResult: null }}>
                                          <TranslateStatesContext.Provider
                                            value={{ translateStates: {} }}
                                          >
                                            <PermissionPromptContext.Provider
                                              value={{
                                                currentPrompt: null,
                                                pendingCount: 0,
                                                respondPermissionPrompt: vi.fn(async () => {}),
                                                dismissPermissionPrompt: vi.fn(),
                                                toggleForgetfulDomain: vi.fn(async () => ({
                                                  domain: '',
                                                  enabled: false,
                                                  forgetfulDomains: [],
                                                })),
                                              }}
                                            >
                                              <TunnelContext.Provider
                                                value={{
                                                  tunnelStatus: DEFAULT_TUNNEL_STATUS,
                                                  tunnelConfig: DEFAULT_TUNNEL_CONFIG,
                                                  tunnelTesting: false,
                                                  lastTestResult: null,
                                                  setTunnelMode: vi.fn(
                                                    async () => DEFAULT_TUNNEL_STATUS
                                                  ),
                                                  quickToggleTunnel: vi.fn(
                                                    async () => DEFAULT_TUNNEL_STATUS
                                                  ),
                                                  updateTunnelConfig: vi.fn(
                                                    async () => DEFAULT_TUNNEL_STATUS
                                                  ),
                                                  newTorCircuit: vi.fn(async () => true),
                                                  testTunnelConnection: vi.fn(
                                                    async (): Promise<TunnelTestResult> => ({
                                                      ok: true,
                                                      dohOk: true,
                                                      latencyMs: 10,
                                                      mode: 'off',
                                                      message: 'ok',
                                                    })
                                                  ),
                                                }}
                                              >
                                                <AppUpdateContext.Provider
                                                  value={{
                                                    updateState: DEFAULT_APP_UPDATE_STATE,
                                                    checkForUpdates: vi.fn(
                                                      async () => DEFAULT_APP_UPDATE_STATE
                                                    ),
                                                    downloadUpdate: vi.fn(
                                                      async () => DEFAULT_APP_UPDATE_STATE
                                                    ),
                                                    installAndRestart: vi.fn(async () => true),
                                                    bannerDismissed: false,
                                                    dismissBanner: vi.fn(),
                                                  }}
                                                >
                                                  <TabsCoreContext.Provider
                                                    value={{
                                                      ready: true,
                                                      tabs,
                                                      workspaceTabs: tabs,
                                                      activeTabId,
                                                      activeTab,
                                                      tabGroups: [],
                                                      workspaces: DEFAULT_WORKSPACES,
                                                      activeWorkspaceId: activeWorkspace.id,
                                                      activeWorkspace,
                                                      splitView: {
                                                        enabled: false,
                                                        leftTabId: null,
                                                        rightTabId: null,
                                                        activePane: 'left',
                                                        ratio: 0.5,
                                                      },
                                                      uncleanShutdown: false,
                                                      dismissCrashBanner: vi.fn(),
                                                      openInternalPage: vi.fn(async () => {}),
                                                      toggleReaderMode: vi.fn(async () => {}),
                                                      closeTabsToRight: vi.fn(async () => 0),
                                                    }}
                                                  >
                                                    <I18nProvider>{children}</I18nProvider>
                                                  </TabsCoreContext.Provider>
                                                </AppUpdateContext.Provider>
                                              </TunnelContext.Provider>
                                            </PermissionPromptContext.Provider>
                                          </TranslateStatesContext.Provider>
                                        </FindResultContext.Provider>
                                      </BookmarksContext.Provider>
                                    </SiteSecurityContext.Provider>
                                  </WindowStateContext.Provider>
                                </DownloadsContext.Provider>
                              </OverlayContext.Provider>
                            </OverlayCoreContext.Provider>
                          </VaultAutofillContext.Provider>
                        </AutofillOverlayContext.Provider>
                      </OmniboxOverlayContext.Provider>
                    </StatusBarContext.Provider>
                  </FocusTimerContext.Provider>
                </ToastListContext.Provider>
              </ToastActionsContext.Provider>
            </ShieldStatsContext.Provider>
          </MetricsContext.Provider>
        </BoostsContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
};

beforeEach(async () => {
  localStorage.clear();
  sessionStorage.clear();
  clearPendingAiPrompt(false);
  registerNativeClipboardBridge(null);
  resetAetherAPICache();
  resetLocaleCache();
  await loadLocale('en');
});

afterEach(() => {
  cleanup();
  registerNativeClipboardBridge(null);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('10/10 Remediation Behavioral Regression Suite', () => {
  it('1. useModalInert sets inert + ref-counted depth across overlapping overlays, cleans up on unmount, and is called by all 9 custom overlays', () => {
    const DualOverlays: React.FC<{ first: boolean; second: boolean }> = ({ first, second }) => {
      const refA = useRef<HTMLDivElement>(null);
      const refB = useRef<HTMLDivElement>(null);
      useModalInert(first, refA);
      useModalInert(second, refB);
      return (
        <div>
          <main data-testid="bg-main">Background Content</main>
          <div ref={refA} data-testid="overlay-a">Overlay A</div>
          <div ref={refB} data-testid="overlay-b">Overlay B</div>
        </div>
      );
    };

    const { rerender, unmount } = render(<DualOverlays first={false} second={false} />);
    const bg = screen.getByTestId('bg-main');
    expect(bg.hasAttribute('inert')).toBe(false);
    expect(bg.getAttribute(INERT_DEPTH_ATTR)).toBeNull();

    // Activate first overlay
    rerender(<DualOverlays first second={false} />);
    expect(bg.hasAttribute('inert')).toBe(true);
    expect(bg.getAttribute(INERT_DEPTH_ATTR)).toBe('1');

    // Overlap second overlay -> depth increments to 2
    rerender(<DualOverlays first second />);
    expect(bg.hasAttribute('inert')).toBe(true);
    expect(bg.getAttribute(INERT_DEPTH_ATTR)).toBe('2');

    // Close first overlay -> depth decrements to 1, inert remains
    rerender(<DualOverlays first={false} second />);
    expect(bg.hasAttribute('inert')).toBe(true);
    expect(bg.getAttribute(INERT_DEPTH_ATTR)).toBe('1');

    // Unmount with second active -> inert & depth cleanly removed
    unmount();
    expect(bg.hasAttribute('inert')).toBe(false);
    expect(bg.getAttribute(INERT_DEPTH_ATTR)).toBeNull();

    // Verify all 9 overlays call useModalInert directly or delegate to ModalShell (which invokes useModalInert)
    const modalShellSrc = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/ModalShell.tsx'),
      'utf8'
    );
    expect(modalShellSrc).toMatch(/markBackgroundInert\(/);

    const directCustomOverlays = [
      'src/renderer/src/components/BookmarksBar.tsx',
      'src/renderer/src/components/CommandPalette.tsx',
      'src/renderer/src/components/ReaderOverlay.tsx',
      'src/renderer/src/components/RegionCaptureOverlay.tsx',
      'src/renderer/src/components/TabContextMenu.tsx',
      'src/renderer/src/components/TabGroupContextMenu.tsx',
      'src/renderer/src/components/VisualTabSwitcher.tsx',
    ];
    for (const rel of directCustomOverlays) {
      const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
      expect(src, `${rel} must call useModalInert`).toMatch(/useModalInert\(/);
    }

    const modalShellOverlays = [
      'src/renderer/src/components/LockedSpaceGate.tsx',
      'src/renderer/src/components/pages/newtab/NtpCustomizer.tsx',
    ];
    for (const rel of modalShellOverlays) {
      const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
      expect(src, `${rel} must delegate inert/focus-trap to ModalShell`).toContain('<ModalShell');
    }
  });

  it('2. handoffAiPrompt works across all 4 states (Normal/Private x Closed/Open) and never writes Private prompts to storage', () => {
    const submitEvents: AiSubmitPromptDetail[] = [];
    const prefillEvents: string[] = [];
    const onSubmit = (e: Event) => {
      submitEvents.push((e as CustomEvent<AiSubmitPromptDetail>).detail);
    };
    const onPrefill = (e: Event) => {
      prefillEvents.push((e as CustomEvent<string>).detail);
    };
    window.addEventListener(AI_SUBMIT_PROMPT_EVENT, onSubmit);
    window.addEventListener(AI_PREFILL_PROMPT_EVENT, onPrefill);
    const setSidebarPanel = vi.fn();
    const setCommandPaletteOpen = vi.fn();

    try {
      // 1) Normal + Closed (persists in sessionStorage for panel mount consumption)
      handoffAiPrompt({
        prompt: 'normal closed query',
        isPrivate: false,
        submit: false,
        contextTabIds: ['tab-1'],
        setSidebarPanel,
        setCommandPaletteOpen,
      });
      expect(setCommandPaletteOpen).toHaveBeenCalledWith(false);
      expect(setSidebarPanel).toHaveBeenCalledWith('ai');
      expect(sessionStorage.getItem(AI_PENDING_PROMPT_KEY)).toBe('normal closed query');
      expect(sessionStorage.getItem(AI_PENDING_CONTEXT_TABS_KEY)).toBe('["tab-1"]');
      expect(prefillEvents.at(-1)).toBe('normal closed query');
      expect(consumePendingAiPrompt(false, 'tab-1')).toEqual({
        prompt: 'normal closed query',
        contextTabIds: ['tab-1'],
        submit: false,
      });

      // 2) Normal + Open (submit event fires with includeContext/contextTabIds)
      handoffAiPrompt({
        prompt: 'normal open query',
        isPrivate: false,
        submit: true,
        contextTabIds: ['tab-2'],
        setSidebarPanel,
      });
      expect(submitEvents.at(-1)).toEqual({
        prompt: 'normal open query',
        includeContext: true,
        contextTabIds: ['tab-2'],
      });
      expect(consumePendingAiPrompt(false, 'tab-2').submit).toBe(true);

      sessionStorage.clear();
      localStorage.clear();
      const sessionSetSpy = vi.spyOn(Storage.prototype, 'setItem');

      // 3) Private + Closed (in-memory only, NEVER storage)
      handoffAiPrompt({
        prompt: 'secret private closed',
        isPrivate: true,
        submit: false,
        tabId: 'priv-1',
        contextTabIds: ['priv-1'],
        setSidebarPanel,
      });
      expect(sessionSetSpy).not.toHaveBeenCalled();
      expect(sessionStorage.length).toBe(0);
      expect(localStorage.length).toBe(0);
      expect(consumePendingAiPrompt(true, 'priv-1')).toEqual({
        prompt: 'secret private closed',
        contextTabIds: [],
        submit: false,
      });

      // 4) Private + Open (in-memory + submit event with includeContext: false)
      handoffAiPrompt({
        prompt: 'secret private open',
        isPrivate: true,
        submit: true,
        tabId: 'priv-2',
        contextTabIds: ['priv-2'],
        setSidebarPanel,
      });
      expect(sessionSetSpy).not.toHaveBeenCalled();
      expect(sessionStorage.length).toBe(0);
      expect(localStorage.length).toBe(0);
      expect(submitEvents.at(-1)).toEqual({
        prompt: 'secret private open',
        includeContext: false,
      });
      expect(consumePendingAiPrompt(true, 'priv-2')).toEqual({
        prompt: 'secret private open',
        contextTabIds: [],
        submit: true,
      });
    } finally {
      window.removeEventListener(AI_SUBMIT_PROMPT_EVENT, onSubmit);
      window.removeEventListener(AI_PREFILL_PROMPT_EVENT, onPrefill);
      clearPendingAiPrompt(false);
    }
  });

  it('3. VaultPage lock-epoch blocks stale async toggleReveal, refreshTotpCodes, and openEditForm, and closes VaultRecoveryKeyModal on lock', async () => {
    const api = createPreviewFallbackAPI();
    let statusCb: ((s: VaultStatus) => void) | undefined;
    vi.spyOn(api.on, 'vaultStatus').mockImplementation((cb) => {
      statusCb = cb;
      return () => {};
    });

    const now = Date.now();
    const summary: VaultEntrySummary = {
      id: 'entry-1',
      title: 'Acme Prod',
      origin: 'https://acme.example',
      username: 'alice',
      hasTotp: true,
      createdAt: now,
      updatedAt: now,
      lastUsedAt: now,
      category: 'login',
      favorite: false,
      tags: [],
    };
    const fullEntry: VaultEntry = {
      ...summary,
      password: 'STALE-SECRET-PASSWORD',
      totpSecret: 'JBSWY3DPEHPK3PXP',
      notes: '',
    };

    const unlockedStatus: VaultStatus = {
      initialized: true,
      unlocked: true,
      usesSafeStorage: false,
      entryCount: 1,
      autoLockMinutes: 15,
      protectionMode: 'master-password',
    };

    vi.spyOn(api.vault, 'getStatus').mockResolvedValue(unlockedStatus);
    vi.spyOn(api.vault, 'list').mockResolvedValue([summary]);
    vi.spyOn(api.vault, 'getHealth').mockResolvedValue({
      totalEntries: 1,
      score: 90,
      weakCount: 0,
      shortCount: 0,
      reusedCount: 0,
      oldCount: 0,
      missingTotpCount: 0,
      weakIds: [],
      shortIds: [],
      reusedIds: [],
      oldIds: [],
      issues: [],
    });
    vi.spyOn(api.vault, 'getCards').mockResolvedValue([]);
    vi.spyOn(api.vault, 'getAddresses').mockResolvedValue([]);

    let resolveGet!: (v: VaultEntry | null) => void;
    let resolveTotp!: (v: TotpCode | null) => void;
    vi.spyOn(api.vault, 'get').mockImplementation(
      () => new Promise<VaultEntry | null>((r) => { resolveGet = r; })
    );
    vi.spyOn(api.vault, 'getTotp').mockImplementation(
      () => new Promise<TotpCode | null>((r) => { resolveTotp = r; })
    );

    render(
      <TestWrapper options={{ api }}>
        <VaultPage />
      </TestWrapper>
    );

    await screen.findAllByText('Acme Prod');

    // Start async reveal (api.vault.get) while TOTP fetch is pending
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.showPassword') })
    );

    // Emit lock event before async calls resolve
    await act(async () => {
      statusCb?.({
        initialized: true,
        unlocked: false,
        usesSafeStorage: false,
        entryCount: 1,
        autoLockMinutes: 15,
        protectionMode: 'master-password',
      });
    });

    // Resolve stale async promises after lock
    await act(async () => {
      resolveGet?.(fullEntry);
      resolveTotp?.({ code: '987654', remainingSecs: 28, period: 30 });
    });

    expect(screen.queryByText('STALE-SECRET-PASSWORD')).toBeNull();
    expect(screen.queryByText(/987\s*654/)).toBeNull();

    // Verify stale openEditForm after lock never opens edit form
    cleanup();
    let resolveEditGet!: (v: VaultEntry | null) => void;
    vi.spyOn(api.vault, 'get').mockImplementation(
      () => new Promise<VaultEntry | null>((r) => { resolveEditGet = r; })
    );
    vi.spyOn(api.vault, 'getTotp').mockResolvedValue({
      code: '123456',
      remainingSecs: 25,
      period: 30,
    });
    render(
      <TestWrapper options={{ api }}>
        <VaultPage />
      </TestWrapper>
    );
    await screen.findAllByText('Acme Prod');
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'common.edit') })
    );
    await act(async () => {
      statusCb?.({
        initialized: true,
        unlocked: false,
        usesSafeStorage: false,
        entryCount: 1,
        autoLockMinutes: 15,
        protectionMode: 'master-password',
      });
    });
    await act(async () => {
      resolveEditGet?.(fullEntry);
    });
    expect(screen.queryByDisplayValue('STALE-SECRET-PASSWORD')).toBeNull();

    // Verify VaultRecoveryKeyModal closes immediately when vault locks
    cleanup();
    let isUnlockedNow = false;
    vi.spyOn(api.vault, 'getStatus').mockImplementation(async () => ({
      initialized: isUnlockedNow,
      unlocked: isUnlockedNow,
      usesSafeStorage: false,
      entryCount: 0,
      autoLockMinutes: isUnlockedNow ? 0 : 15,
      ...(isUnlockedNow ? { protectionMode: 'device-seamless' as const } : {}),
    }));
    vi.spyOn(api.vault, 'list').mockResolvedValue([]);
    vi.spyOn(api.vault, 'setupMode').mockImplementation(async () => {
      isUnlockedNow = true;
      return {
        ok: true,
        status: {
          initialized: true,
          unlocked: true,
          usesSafeStorage: false,
          entryCount: 0,
          autoLockMinutes: 0,
          protectionMode: 'device-seamless',
        },
        recoveryKey: 'AETH-RECOV-MODAL-CLOSE',
      };
    });
    render(
      <TestWrapper options={{ api }}>
        <VaultPage />
      </TestWrapper>
    );
    const seamlessBtn = await screen.findByRole('button', {
      name: new RegExp(translateCached('en', 'vault.modeSeamlessCta'), 'i'),
    });
    fireEvent.click(seamlessBtn);
    await screen.findByTestId('recovery-key-value');
    expect(screen.getByTestId('recovery-key-value').textContent).toContain('AETH-RECOV-MODAL-CLOSE');

    await act(async () => {
      statusCb?.({
        initialized: true,
        unlocked: false,
        usesSafeStorage: false,
        entryCount: 0,
        autoLockMinutes: 15,
        protectionMode: 'device-seamless',
      });
    });
    await waitFor(() => {
      expect(screen.queryByTestId('recovery-key-value')).toBeNull();
    });
  });

  it('4. ShieldPopover preserves consecutive per-site override toggles without clobbering liveShieldConfig', async () => {
    const api = createPreviewFallbackAPI();
    const initialConfig: ShieldConfig = {
      ...DEFAULT_SETTINGS.shield,
      siteOverrides: {},
    };
    const setSiteOverrideSpy = vi
      .spyOn(api.security, 'setSiteOverride')
      .mockResolvedValue(initialConfig);
    vi.spyOn(api.security, 'getShieldConfig').mockResolvedValue(initialConfig);
    vi.spyOn(api.security, 'getFilterLists').mockResolvedValue({
      lists: [],
      totalRules: 1000,
    });
    api.security.getBounceStatus = vi.fn(async () => ({
      enabled: true,
      pendingCount: 0,
      totalFlagged: 0,
      totalPurged: 0,
      recentFlagged: [],
      protectedOrigins: [],
      windowMs: 2000,
    }));

    render(
      <TestWrapper options={{ api, activePopover: 'shield' }}>
        <ShieldPopover />
      </TestWrapper>
    );

    const expandBtn = await screen.findByRole('button', {
      name: translateCached('en', 'shield.siteOverrideTitle'),
    });
    await waitFor(() => {
      expect(api.security.getShieldConfig).toHaveBeenCalled();
    });
    fireEvent.click(expandBtn);

    const adsCheckbox = screen.getByRole('checkbox', {
      name: translateCached('en', 'settings.blockAds'),
    });
    const trackersCheckbox = screen.getByRole('checkbox', {
      name: translateCached('en', 'settings.blockTrackers'),
    });

    // Fire two consecutive toggles synchronously before any host refresh
    fireEvent.click(adsCheckbox);
    fireEvent.click(trackersCheckbox);

    await waitFor(() => {
      expect(setSiteOverrideSpy).toHaveBeenCalledTimes(2);
    });

    const [secondHost, secondOverride] = setSiteOverrideSpy.mock.calls[1] ?? [];
    expect(secondHost).toBe('example.com');
    expect(secondOverride?.blockAds).toBe(false);
    expect(secondOverride?.blockTrackers).toBe(false);
  });

  it('5. DownloadsPopover shows error toast when downloads.* IPC returns false', async () => {
    const api = createPreviewFallbackAPI();
    const showToast = vi.fn();
    vi.spyOn(api.downloads, 'pause').mockResolvedValue(false);
    vi.spyOn(api.downloads, 'open').mockResolvedValue(false);

    render(
      <TestWrapper
        options={{
          api,
          activePopover: 'downloads',
          showToast,
          downloads: [
            makeDownload({ id: 'dl-prog', filename: 'active.zip', state: 'progressing' }),
            makeDownload({ id: 'dl-done', filename: 'done.pdf', state: 'completed' }),
          ],
        }}
      >
        <DownloadsPopover />
      </TestWrapper>
    );

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'downloads.pause') }));
    await waitFor(() => {
      expect(showToast).toHaveBeenCalledWith(translateCached('en', 'common.actionFailed'), 'error');
    });

    showToast.mockClear();
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'downloads.openFile') })
    );
    await waitFor(() => {
      expect(showToast).toHaveBeenCalledWith(translateCached('en', 'common.actionFailed'), 'error');
    });
  });

  it('6. NtpBentoGrid QuickTasksCard renders and deletes tasks 6..20 (beyond 5)', async () => {
    const seeded = Array.from({ length: 20 }, (_, i) => ({
      id: `task-${i + 1}`,
      text: `Task number ${i + 1}`,
      done: false,
    }));
    localStorage.setItem(BENTO_TASKS_KEY, JSON.stringify(seeded));

    await act(async () => {
      render(
        <TestWrapper>
          <NtpBentoGrid
            isPrivateMode={false}
            recentHistory={[]}
            closedTabsCount={0}
            onOpenUrl={vi.fn()}
            onReopenClosed={vi.fn()}
            onOpenTunnel={vi.fn()}
            onOpenAi={vi.fn()}
          />
        </TestWrapper>
      );
    });

    for (let i = 6; i <= 20; i += 1) {
      expect(screen.getByText(`Task number ${i}`)).toBeTruthy();
    }

    const deleteButtons = screen.getAllByRole('button', {
      name: translateCached('en', 'common.delete'),
    });
    expect(deleteButtons).toHaveLength(20);

    // Delete task #20 (index 19)
    fireEvent.click(deleteButtons[19]!);
    expect(screen.queryByText('Task number 20')).toBeNull();
    const persisted = JSON.parse(localStorage.getItem(BENTO_TASKS_KEY) ?? '[]') as Array<{
      id: string;
    }>;
    expect(persisted).toHaveLength(19);
    expect(persisted.some((t) => t.id === 'task-20')).toBe(false);
  });

  it('7. useNtpSearch skips remote api.omnibox.suggest on direct URLs, ! bangs, and @ai', async () => {
    vi.useFakeTimers();
    const api = createPreviewFallbackAPI();
    const suggestSpy = vi.spyOn(api.omnibox, 'suggest').mockResolvedValue([]);
    const engine: SearchEngine = {
      id: 'ddg',
      name: 'DuckDuckGo',
      keyword: 'ddg',
      searchUrl: 'https://duckduckgo.com/?q={query}',
    };

    const { result } = renderHook(() =>
      useNtpSearch({
        api,
        bookmarks: [],
        tabs: [],
        resolvedTabId: 'tab-1',
        activeWorkspaceId: 'ws-default',
        activeWorkspace: DEFAULT_WORKSPACES[0]!,
        workspaces: DEFAULT_WORKSPACES,
        activeEngine: engine,
        allSearchEngines: [engine],
        openUrl: vi.fn(),
        showToast: vi.fn(),
        t: (k) => k,
      })
    );

    act(() => {
      result.current.setSearchFocused(true);
    });

    for (const q of ['https://example.com/path', 'example.org', '!g rust', '@ai summarize']) {
      act(() => {
        result.current.setQuery(q);
      });
      await act(async () => {
        vi.advanceTimersByTime(100);
      });
    }
    expect(suggestSpy).not.toHaveBeenCalled();

    // Sanity check: regular search query DOES call suggest
    act(() => {
      result.current.setQuery('hello world');
    });
    await act(async () => {
      vi.advanceTimersByTime(100);
    });
    expect(suggestSpy).toHaveBeenCalledWith('hello world');
  });

  it('8. InlineUnlockView inside InlineAutofillBanner resets typed password and recovery state when promptKey changes', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.vault, 'helloStatus').mockResolvedValue({ available: false, enabled: false });

    const promptA: InlineAutofillRequest = {
      tabId: 'tab-1',
      origin: 'https://site-a.example',
      kind: 'password',
      locked: true,
      initialized: true,
      protectionMode: 'master-password',
    };
    const promptB: InlineAutofillRequest = {
      tabId: 'tab-1',
      origin: 'https://site-b.example',
      kind: 'password',
      locked: true,
      initialized: true,
      protectionMode: 'master-password',
    };

    let rerender!: ReturnType<typeof render>['rerender'];
    await act(async () => {
      const rendered = render(
        <TestWrapper options={{ api, inlineAutofillPrompt: promptA }}>
          <InlineAutofillBanner isFullScreen={false} />
        </TestWrapper>
      );
      rerender = rendered.rerender;
    });

    const pwInput = screen.getByLabelText(
      translateCached('en', 'vault.masterPlaceholder')
    ) as HTMLInputElement;
    fireEvent.change(pwInput, { target: { value: 'typed-secret-for-a' } });
    expect(pwInput.value).toBe('typed-secret-for-a');

    await act(async () => {
      rerender(
        <TestWrapper options={{ api, inlineAutofillPrompt: promptB }}>
          <InlineAutofillBanner isFullScreen={false} />
        </TestWrapper>
      );
    });

    const pwInputAfter = screen.getByLabelText(
      translateCached('en', 'vault.masterPlaceholder')
    ) as HTMLInputElement;
    expect(pwInputAfter.value).toBe('');

    // Also verify recoveryKey resets when promptKey changes in device-hello mode
    const helloA: InlineAutofillRequest = {
      tabId: 'tab-1',
      origin: 'https://hello-a.example',
      kind: 'password',
      locked: true,
      initialized: true,
      protectionMode: 'device-hello',
    };
    const helloB: InlineAutofillRequest = {
      tabId: 'tab-1',
      origin: 'https://hello-b.example',
      kind: 'password',
      locked: true,
      initialized: true,
      protectionMode: 'device-hello',
    };
    await act(async () => {
      rerender(
        <TestWrapper options={{ api, inlineAutofillPrompt: helloA }}>
          <InlineAutofillBanner isFullScreen={false} />
        </TestWrapper>
      );
    });
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.unlockRecoveryToggle') })
    );
    const recoveryInput = screen.getByLabelText(
      translateCached('en', 'vault.recoveryKeyPlaceholder')
    ) as HTMLInputElement;
    fireEvent.change(recoveryInput, { target: { value: 'AETH-TEMP-RECOVERY' } });
    expect(recoveryInput.value).toBe('AETH-TEMP-RECOVERY');

    await act(async () => {
      rerender(
        <TestWrapper options={{ api, inlineAutofillPrompt: helloB }}>
          <InlineAutofillBanner isFullScreen={false} />
        </TestWrapper>
      );
    });
    expect(
      screen.queryByLabelText(translateCached('en', 'vault.recoveryKeyPlaceholder'))
    ).toBeNull();
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.unlockRecoveryToggle') })
    );
    const recoveryInputAfter = screen.getByLabelText(
      translateCached('en', 'vault.recoveryKeyPlaceholder')
    ) as HTMLInputElement;
    expect(recoveryInputAfter.value).toBe('');
  });

  it('9. SyncTierCard copies pairingCode through native privacy clipboard path (isSecret=true)', async () => {
    const writeSensitive = vi.fn(async () => true);
    const clearIfMatches = vi.fn(async () => true);
    registerNativeClipboardBridge({ writeSensitive, clearIfMatches });
    const showToast = vi.fn();

    render(
      <TestWrapper options={{ showToast }}>
        <SyncTierCard
          compact={false}
          selectedTier="tier1-spake2"
          busyAction={null}
          syncing={false}
          relayUrl="https://relay.example.com"
          relayAllowLoopback={false}
          pairingCode="ABCD-EFGH-IJKL-MNOP"
          pairingRoomId="room-1"
          pairingRoomToken={null}
          pairingMode="relay-x25519"
          pairingExpiresAt={null}
          joinCodeInput=""
          joinRoomIdInput=""
          joinRoomTokenInput=""
          sendTabUrl=""
          sendTabTitle=""
          sentTabs={[]}
          byocProvider="webdav"
          byocPath=""
          webdavUrl=""
          webdavUsername=""
          webdavPassword=""
          webdavToken=""
          hasWebdavPassword={false}
          hasWebdavToken={false}
          onSelectTier={vi.fn()}
          onRelayUrlChange={vi.fn()}
          onRelayAllowLoopbackChange={vi.fn()}
          onSaveRelay={vi.fn()}
          onCreatePairing={vi.fn()}
          onRelaySyncNow={vi.fn()}
          onJoinCodeChange={vi.fn()}
          onJoinRoomIdChange={vi.fn()}
          onJoinRoomTokenChange={vi.fn()}
          onJoinPairing={vi.fn()}
          onSendTabUrlChange={vi.fn()}
          onSendTabTitleChange={vi.fn()}
          onSendTab={vi.fn()}
          onPollSentTabs={vi.fn()}
          onByocProviderChange={vi.fn()}
          onByocPathChange={vi.fn()}
          onWebdavUrlChange={vi.fn()}
          onWebdavUsernameChange={vi.fn()}
          onWebdavPasswordChange={vi.fn()}
          onWebdavTokenChange={vi.fn()}
          onPickByocFolder={vi.fn()}
          onApplyByoc={vi.fn()}
          onByocSyncNow={vi.fn()}
        />
      </TestWrapper>
    );

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'sync.pairCodeCopy') })
    );
    await waitFor(() => {
      expect(writeSensitive).toHaveBeenCalledWith('ABCD-EFGH-IJKL-MNOP');
    });
  });

  it('10. MouseGestureOverlay respects settings.gestureTrailEnabled = false vs true', () => {
    const rDisabled = render(
      <TestWrapper
        options={{
          settings: { mouseGesturesEnabled: true, gestureTrailEnabled: false },
        }}
      >
        <MouseGestureOverlay isFullScreen={false} />
      </TestWrapper>
    );

    fireEvent.mouseDown(window, { button: 2, clientX: 100, clientY: 100, buttons: 2 });
    fireEvent.mouseMove(window, { clientX: 180, clientY: 100, buttons: 2 });
    expect(screen.queryByTestId('gesture-trail-svg')).toBeNull();
    fireEvent.mouseUp(window, { button: 2, clientX: 180, clientY: 100 });
    rDisabled.unmount();

    render(
      <TestWrapper
        options={{
          settings: { mouseGesturesEnabled: true, gestureTrailEnabled: true },
        }}
      >
        <MouseGestureOverlay isFullScreen={false} />
      </TestWrapper>
    );

    fireEvent.mouseDown(window, { button: 2, clientX: 100, clientY: 100, buttons: 2 });
    fireEvent.mouseMove(window, { clientX: 180, clientY: 100, buttons: 2 });
    expect(screen.getByTestId('gesture-trail-svg')).toBeTruthy();
    fireEvent.mouseUp(window, { button: 2, clientX: 180, clientY: 100 });
  });

  it('11. AiPhase4Card renders localized Work Canvas badge with no hardcoded English literal in component source', async () => {
    const api = createPreviewFallbackAPI();
    api.voice = {
      status: vi.fn(async () => ({
        ok: true,
        state: {
          enabled: false,
          localOnly: true as const,
          capturing: false,
          modelId: 'ggml-base.en.bin',
          modelInstalled: false,
          binaryAvailable: false,
          lastTranscript: '',
        },
      })),
      start: vi.fn(async () => ({ ok: true })),
      stop: vi.fn(async () => ({ ok: true })),
      modelDownload: vi.fn(async () => ({ ok: true })),
    };
    api.pilot = {
      ...api.pilot!,
      tasksList: vi.fn(async () => ({ ok: true, tasks: [] })),
      skillsList: vi.fn(async () => ({ ok: true, skills: [] })),
    };

    render(
      <TestWrapper
        options={{
          api,
          settings: { aiPosture: 'pilot' },
          workCanvasEnabled: true,
        }}
      >
        <AiPhase4Card compact={false} />
      </TestWrapper>
    );

    expect(
      await screen.findByText(translateCached('en', 'aiPhase4.workCanvasBadge'))
    ).toBeTruthy();

    const src = fs.readFileSync(
      path.join(ROOT, 'src/renderer/src/components/settings/ai-import/AiPhase4Card.tsx'),
      'utf8'
    );
    expect(src).toContain("t('aiPhase4.workCanvasBadge')");
    expect(src).not.toMatch(/['"`]Work Canvas['"`]/);
  });
});
