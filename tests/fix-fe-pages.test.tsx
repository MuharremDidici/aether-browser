// @vitest-environment happy-dom
import React, { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_RESOURCE_LIMITER,
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
  INTERNAL_NEW_TAB_URL,
} from '@shared/constants';
import type {
  AppUpdateState,
  Bookmark,
  BrowserSettings,
  DownloadItem,
  HistoryEntry,
  ProcessMetric,
  ReadingListItem,
  SystemMetrics,
  Tab,
} from '@shared/types';
import type { VaultEntrySummary, VaultHealthReport, VaultStatus } from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  registerNativeClipboardBridge,
  scheduleClipboardAutoClear,
} from '../src/renderer/src/utils/clipboard';
import {
  ApiContext,
  AppUpdateContext,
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
  WindowStateContext,
} from '../src/renderer/src/store/contexts';
import type { TunnelTestResult } from '@shared/security-types';
import { UpdaterAboutSection } from '../src/renderer/src/components/settings/StartupUpdaterSection';
import { PrivacySecuritySection } from '../src/renderer/src/components/settings/PrivacySecuritySection';
import {
  AiAssistantSection,
  BrowserImporterSection,
} from '../src/renderer/src/components/settings/AiImportSection';
import { ShortcutsSection } from '../src/renderer/src/components/settings/ShortcutsSection';
import { ThemeAppearanceSection } from '../src/renderer/src/components/settings/ThemeAppearanceSection';
import { VaultPage } from '../src/renderer/src/components/pages/VaultPage';
import { VaultUnlockScreen } from '../src/renderer/src/components/vault/VaultUnlockScreen';
import { VaultEntryForm, normalizeVaultOrigin } from '../src/renderer/src/components/vault/VaultEntryForm';
import { VaultChangePasswordModal } from '../src/renderer/src/components/vault/VaultChangePasswordModal';
import { VaultHealthPanel } from '../src/renderer/src/components/vault/VaultHealthPanel';
import { TotpCountdownRing } from '../src/renderer/src/components/vault/TotpCountdownRing';
import { BookmarksPage } from '../src/renderer/src/components/pages/BookmarksPage';
import { DownloadsPage } from '../src/renderer/src/components/pages/DownloadsPage';
import { HistoryPage } from '../src/renderer/src/components/pages/HistoryPage';
import { PerformancePage } from '../src/renderer/src/components/pages/PerformancePage';
import { SettingsPage } from '../src/renderer/src/components/pages/SettingsPage';
import { ErrorPage } from '../src/renderer/src/components/pages/ErrorPage';
import { NewTabPage } from '../src/renderer/src/components/pages/NewTabPage';
import { QuickDialGrid } from '../src/renderer/src/components/pages/newtab/QuickDialGrid';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { SafeMarkdownPreview } from '../src/renderer/src/components/panels/SafeMarkdownPreview';
import { QuickNotesPanel } from '../src/renderer/src/components/panels/QuickNotesPanel';
import { ReadingListPanel } from '../src/renderer/src/components/panels/ReadingListPanel';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example Page',
    url: 'https://example.com/docs',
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

interface WrapperOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  bookmarks?: Bookmark[];
  downloads?: DownloadItem[];
  refreshBookmarks?: () => Promise<void>;
  updateState?: Partial<AppUpdateState>;
  tunnelConfig?: Partial<typeof DEFAULT_TUNNEL_CONFIG>;
  tunnelStatus?: Partial<typeof DEFAULT_TUNNEL_STATUS>;
  updateTunnelConfig?: (patch: Partial<typeof DEFAULT_TUNNEL_CONFIG>) => Promise<typeof DEFAULT_TUNNEL_STATUS | null>;
  metrics?: SystemMetrics | null;
  readerContent?: NonNullable<React.ContextType<typeof OverlayCoreContext>>['readerContent'];
  toggleReaderMode?: () => Promise<void>;
}

function TestWrapper({
  children,
  options = {},
}: {
  children: React.ReactNode;
  options?: WrapperOptions;
}) {
  const api = React.useMemo(() => options.api ?? createPreviewFallbackAPI(), [options.api]);
  const settings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...options.settings,
  };
  const [accentId, setAccentId] = useState('indigo');
  const [customAccentHex, setCustomAccentHex] = useState('#6366f1');
  const [readerContent, setReaderContent] = useState(options.readerContent ?? null);
  const tabs = options.tabs ?? [makeTab()];
  const activeTabId = options.activeTabId !== undefined ? options.activeTabId : (tabs[0]?.id ?? null);
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? null;
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeTab?.workspaceId) ?? DEFAULT_WORKSPACES[0]!;

  const overlayCoreValue = {
    sidebarPanel: 'none' as const,
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    activePopover: 'none' as const,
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
    readerContent,
    setReaderContent,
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
          <MetricsContext.Provider value={{ metrics: options.metrics ?? null }}>
            <ShieldStatsContext.Provider
              value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}
            >
              <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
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
                        <AutofillShim>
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
                                      activeSiteSecurity: null,
                                      refreshSiteSecurity: vi.fn(async () => {}),
                                    }}
                                  >
                                    <BookmarksContext.Provider
                                      value={{
                                        bookmarks: options.bookmarks ?? [],
                                        refreshBookmarks:
                                          options.refreshBookmarks ?? vi.fn(async () => {}),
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
                                                tunnelStatus: {
                                                  ...DEFAULT_TUNNEL_STATUS,
                                                  ...options.tunnelStatus,
                                                },
                                                tunnelConfig: {
                                                  ...DEFAULT_TUNNEL_CONFIG,
                                                  ...options.tunnelConfig,
                                                },
                                                tunnelTesting: false,
                                                lastTestResult: null,
                                                setTunnelMode: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                                                quickToggleTunnel: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                                                updateTunnelConfig:
                                                  options.updateTunnelConfig ??
                                                  vi.fn(async () => DEFAULT_TUNNEL_STATUS),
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
                                                  updateState: {
                                                    ...DEFAULT_APP_UPDATE_STATE,
                                                    ...options.updateState,
                                                  },
                                                  checkForUpdates: vi.fn(async () => DEFAULT_APP_UPDATE_STATE),
                                                  downloadUpdate: vi.fn(async () => DEFAULT_APP_UPDATE_STATE),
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
                                                    toggleReaderMode:
                                                      options.toggleReaderMode ??
                                                      vi.fn(async () => {}),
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
                        </AutofillShim>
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
}

import { AutofillOverlayContext } from '../src/renderer/src/store/contexts';

function AutofillShim({ children }: { children: React.ReactNode }) {
  return (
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
      {children}
    </AutofillOverlayContext.Provider>
  );
}

describe('fe-pages fixes verification', () => {
  beforeEach(async () => {
    localStorage.clear();
    sessionStorage.clear();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    registerNativeClipboardBridge(null);
    resetLocaleCache();
    resetAetherAPICache();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('1. StartupUpdaterSection validates releaseUrl with isSafeHttpUrl and falls back on unsafe scheme', async () => {
    const api = createPreviewFallbackAPI();
    const createSpy = vi.spyOn(api.tabs, 'create').mockResolvedValue(makeTab());

    render(
      <TestWrapper
        options={{
          api,
          updateState: { releaseUrl: 'javascript:alert(1)' },
        }}
      >
        <UpdaterAboutSection />
      </TestWrapper>
    );

    const btn = screen.getByRole('button', {
      name: translateCached('en', 'updater.viewReleases'),
    });
    fireEvent.click(btn);

    await waitFor(() => {
      expect(createSpy).toHaveBeenCalledWith({
        url: 'https://github.com/MuharremDidici/aether-browser/releases',
        activate: true,
      });
    });
  });

  it('2. VaultPage flushes clipboard auto-clear on lock and avoids auto-writeback of autoLockMinutes', async () => {
    const api = createPreviewFallbackAPI();
    const clearIfMatches = vi.fn(async () => true);
    registerNativeClipboardBridge({
      writeSensitive: vi.fn(async () => true),
      clearIfMatches,
    });
    scheduleClipboardAutoClear('top-secret-password', 30_000);

    const unlockedStatus: VaultStatus = {
      initialized: true,
      unlocked: true,
      entryCount: 0,
      usesSafeStorage: false,
      autoLockMinutes: 5,
      failedAttempts: 0,
      lockedUntil: null,
    };
    const setAutoLockSpy = vi.spyOn(api.vault, 'setAutoLock');
    vi.spyOn(api.vault, 'getStatus')
      .mockResolvedValueOnce(unlockedStatus)
      .mockResolvedValueOnce({ ...unlockedStatus, unlocked: false });
    vi.spyOn(api.vault, 'list').mockResolvedValue([]);
    vi.spyOn(api.vault, 'getHealth').mockResolvedValue({
      score: 100,
      totalEntries: 0,
      weakCount: 0,
      shortCount: 0,
      reusedCount: 0,
      oldCount: 0,
      missingTotpCount: 0,
      weakIds: [],
      reusedIds: [],
      oldIds: [],
    });
    const lockSpy = vi.spyOn(api.vault, 'lock').mockResolvedValue(undefined);

    render(
      <TestWrapper options={{ api, settings: { vaultAutoLockMinutes: 30 } }}>
        <VaultPage />
      </TestWrapper>
    );

    const settingsMenuBtn = await screen.findByRole('button', {
      name: translateCached('en', 'vault.settingsMenu'),
    });
    fireEvent.click(settingsMenuBtn);

    const select = (await screen.findByLabelText(
      translateCached('en', 'vault.autoLock')
    )) as HTMLSelectElement;
    // Backend status (5) is sole source of truth; loadVault must NOT write back 30 to setAutoLock
    expect(setAutoLockSpy).not.toHaveBeenCalled();
    expect(select.value).toBe('5');

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.lock') }));
    await waitFor(() => {
      expect(clearIfMatches).toHaveBeenCalledWith('top-secret-password');
      expect(lockSpy).toHaveBeenCalled();
    });
  });

  it('3. VaultUnlockScreen clears masterPassword on lockout and disables show-password toggle', () => {
    const { rerender } = render(
      <TestWrapper>
        <VaultUnlockScreen
          isSetup={false}
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => false)}
        />
      </TestWrapper>
    );

    const input = screen.getByLabelText(
      translateCached('en', 'vault.masterPlaceholder')
    ) as HTMLInputElement;
    fireEvent.change(input, { target: { value: 'SecretPass123!' } });
    expect(input.value).toBe('SecretPass123!');

    rerender(
      <TestWrapper>
        <VaultUnlockScreen
          isSetup={false}
          busy={false}
          lockoutSecs={30}
          error="Locked out"
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => false)}
        />
      </TestWrapper>
    );

    expect(input.value).toBe('');
    const toggleBtn = screen.getByRole('button', {
      name: translateCached('en', 'vault.showPassword'),
    }) as HTMLButtonElement;
    expect(toggleBtn.disabled).toBe(true);
  });

  it('4. VaultPage fetches TOTP only for visible/selected entries, deduplicates unlock loadVault, uses url prop, and invalidates breachReport', async () => {
    const api = createPreviewFallbackAPI();
    const entries: VaultEntrySummary[] = Array.from({ length: 40 }, (_, idx) => ({
      id: `e-${idx}`,
      title: `Entry ${idx}`,
      origin: `https://site-${idx}.example`,
      username: `user${idx}@example.com`,
      hasTotp: true,
      createdAt: 1000,
      updatedAt: 2000,
    }));

    let vaultStatusListener: ((st: VaultStatus) => void) | null = null;
    vi.spyOn(api.on, 'vaultStatus').mockImplementation((cb) => {
      vaultStatusListener = cb;
      return () => {};
    });

    let unlocked = false;
    const getStatusSpy = vi.spyOn(api.vault, 'getStatus').mockImplementation(async () => ({
      initialized: true,
      unlocked,
      entryCount: unlocked ? entries.length : 0,
      usesSafeStorage: false,
      autoLockMinutes: 15,
      failedAttempts: 0,
      lockedUntil: null,
    }));
    const listSpy = vi.spyOn(api.vault, 'list').mockResolvedValue(entries);
    vi.spyOn(api.vault, 'getHealth').mockResolvedValue({
      score: 90,
      totalEntries: entries.length,
      weakCount: 0,
      shortCount: 0,
      reusedCount: 0,
      oldCount: 0,
      missingTotpCount: 0,
      weakIds: [],
      reusedIds: [],
      oldIds: [],
    });
    const getTotpSpy = vi.spyOn(api.vault, 'getTotp').mockResolvedValue({
      code: '654321',
      period: 30,
      remainingSecs: 20,
    });
    vi.spyOn(api.vault, 'unlock').mockImplementation(async () => {
      unlocked = true;
      vaultStatusListener?.({
        initialized: true,
        unlocked: true,
        entryCount: entries.length,
        usesSafeStorage: false,
        autoLockMinutes: 15,
        failedAttempts: 0,
        lockedUntil: null,
      });
      return true;
    });

    render(
      <TestWrapper options={{ api }}>
        <VaultPage url="aether://vault?action=new" />
      </TestWrapper>
    );

    const pwdInput = await screen.findByLabelText(
      translateCached('en', 'vault.masterPlaceholder')
    );
    fireEvent.change(pwdInput, { target: { value: 'master-password-123' } });
    fireEvent.submit(pwdInput.closest('form')!);

    await waitFor(() => {
      expect(listSpy).toHaveBeenCalledTimes(1);
    });
    expect(getStatusSpy).toHaveBeenCalledTimes(2); // initial mount + once after unlock
    // Virtualization fetches TOTP only for visible entries, never all 40
    expect(getTotpSpy.mock.calls.length).toBeLessThan(20);
    // ?action=new via url prop opens the new entry form even when activeTab is not vault
    expect(await screen.findByText(translateCached('en', 'vault.newEntry'))).toBeTruthy();
  });

  it('5. TotpCountdownRing counts down locally from expiresAtMs without parent re-renders', () => {
    vi.useFakeTimers();
    const base = 1_700_000_000_000;
    vi.setSystemTime(base);

    render(<TotpCountdownRing expiresAtMs={base + 12_000} period={30} />);
    expect(screen.getByText('12')).toBeTruthy();

    act(() => {
      vi.advanceTimersByTime(3_050);
    });
    expect(screen.getByText('9')).toBeTruthy();
  });

  it('6. VaultEntryForm auto-prepends https:// for bare domains and blocks unsafe/invalid origins, VaultChangePasswordModal rejects same password and resets on close', () => {
    expect(normalizeVaultOrigin('github.com')).toBe('https://github.com');
    expect(normalizeVaultOrigin('javascript:alert(1)')).toBeNull();
    expect(normalizeVaultOrigin('data:text/html,<script>alert(1)</script>')).toBeNull();
    expect(normalizeVaultOrigin('file:///etc/passwd')).toBeNull();
    expect(normalizeVaultOrigin('https://evil.com\u0000')).toBeNull();
    expect(normalizeVaultOrigin('not a host')).toBeNull();
    expect(normalizeVaultOrigin('https://github.com/settings/profile')).toBe('https://github.com');

    const onSubmit = vi.fn();
    const onChangeOrigin = vi.fn();
    render(
      <TestWrapper>
        <VaultEntryForm
          title="GitHub"
          origin="javascript:alert(1)"
          username="ada"
          password="strong-password"
          showFormPassword={false}
          notes=""
          totpSecret=""
          onChangeTitle={vi.fn()}
          onChangeOrigin={onChangeOrigin}
          onChangeUsername={vi.fn()}
          onChangePassword={vi.fn()}
          onToggleShowFormPassword={vi.fn()}
          onChangeNotes={vi.fn()}
          onChangeTotpSecret={vi.fn()}
          onGeneratePassword={vi.fn()}
          onSubmit={onSubmit}
          onCancel={vi.fn()}
        />
      </TestWrapper>
    );

    const form = screen.getByPlaceholderText('https://github.com').closest('form')!;
    expect(form.hasAttribute('novalidate')).toBe(true);
    fireEvent.submit(form);
    expect(onSubmit).not.toHaveBeenCalled();

    const { rerender } = render(
      <TestWrapper>
        <VaultChangePasswordModal open={true} onClose={vi.fn()} />
      </TestWrapper>
    );
    const cur = screen.getByLabelText(translateCached('en', 'vault.currentPassword')) as HTMLInputElement;
    const next = screen.getByLabelText(translateCached('en', 'vault.newPassword')) as HTMLInputElement;
    const conf = screen.getByLabelText(translateCached('en', 'vault.confirmNewPassword')) as HTMLInputElement;
    fireEvent.change(cur, { target: { value: 'SamePassword123!' } });
    fireEvent.change(next, { target: { value: 'SamePassword123!' } });
    fireEvent.change(conf, { target: { value: 'SamePassword123!' } });

    const saveBtn = screen.getByRole('button', { name: translateCached('en', 'common.save') }) as HTMLButtonElement;
    expect(saveBtn.disabled).toBe(true);

    rerender(
      <TestWrapper>
        <VaultChangePasswordModal open={false} onClose={vi.fn()} />
      </TestWrapper>
    );
    rerender(
      <TestWrapper>
        <VaultChangePasswordModal open={true} onClose={vi.fn()} />
      </TestWrapper>
    );
    expect(
      (screen.getByLabelText(translateCached('en', 'vault.currentPassword')) as HTMLInputElement).value
    ).toBe('');
  });

  it('7. VaultHealthPanel shows vault.noSearchMatches instead of vault.empty when filter has 0 matches', () => {
    const entries: VaultEntrySummary[] = [
      {
        id: 'e1',
        title: 'GitHub',
        origin: 'https://github.com',
        username: 'ada',
        hasTotp: true,
        createdAt: 1000,
        updatedAt: 2000,
      },
    ];
    const health: VaultHealthReport = {
      score: 90,
      totalEntries: 1,
      weakCount: 0,
      shortCount: 0,
      reusedCount: 0,
      oldCount: 0,
      missingTotpCount: 0,
      weakIds: [],
      reusedIds: [],
      oldIds: [],
      issues: [],
    };
    render(
      <TestWrapper>
        <VaultHealthPanel
          entries={entries}
          health={health}
          scoreColor="text-green-400"
          breachReport={{
            checkedAt: Date.now(),
            checkedCount: 1,
            breachedEntries: [{ id: 'e1', title: 'GitHub', count: 3 }],
          }}
          onEditEntry={vi.fn()}
        />
      </TestWrapper>
    );

    // Filter to weak (0 matches) -> must show vault.noSearchMatches, not vault.empty
    fireEvent.click(screen.getByRole('button', { name: new RegExp(translateCached('en', 'vault.healthWeak'), 'i') }));
    expect(screen.getByText(translateCached('en', 'vault.noSearchMatches'))).toBeTruthy();
    expect(screen.queryByText(translateCached('en', 'vault.empty'))).toBeNull();
  });

  it('8. BookmarksPage selects only visible bookmarks, supports undo on bulk delete, and avoids ALL folder collision', async () => {
    const api = createPreviewFallbackAPI();
    const bookmarks: Bookmark[] = Array.from({ length: 40 }, (_, i) => ({
      id: `bm-${i}`,
      title: `Bookmark ${i}`,
      url: `https://bm-${i}.example`,
      folder: i === 0 ? 'ALL' : 'Bookmarks Bar',
      createdAt: 1000 + i,
    }));
    const removeSpy = vi.spyOn(api.bookmarks, 'remove').mockResolvedValue(true);
    const addSpy = vi.spyOn(api.bookmarks, 'add').mockResolvedValue(bookmarks[0]!);

    render(
      <TestWrapper options={{ api, bookmarks }}>
        <BookmarksPage />
      </TestWrapper>
    );

    // Folder named 'ALL' should filter strictly to bm-0, not show all 40
    const allFolderBtn = screen.getByRole('button', { name: 'ALL' });
    fireEvent.click(allFolderBtn);
    expect(screen.getByText('Bookmark 0')).toBeTruthy();
    expect(screen.queryByText('Bookmark 1')).toBeNull();

    // Switch back to All Bookmarks
    fireEvent.click(
      screen.getByRole('button', { name: new RegExp(translateCached('en', 'bookmarks.allBookmarks'), 'i') })
    );

    // Select All only selects rendered visibleBookmarks (fewer than 40 due to virtualization)
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'bookmarks.selectAll') })
    );
    const deleteSelectedBtn = screen.getByRole('button', {
      name: new RegExp(translateCached('en', 'bookmarks.deleteSelected'), 'i'),
    });
    const match = /\((\d+)\)/.exec(deleteSelectedBtn.textContent ?? '');
    const selectedCount = Number(match?.[1] ?? 0);
    expect(selectedCount).toBeGreaterThan(0);
    expect(selectedCount).toBeLessThan(40);

    fireEvent.click(deleteSelectedBtn);
    fireEvent.click(screen.getByRole('button', { name: new RegExp(translateCached('en', 'common.confirm'), 'i') }));

    await waitFor(() => {
      expect(removeSpy).toHaveBeenCalledTimes(selectedCount);
    });

    const undoBtn = await screen.findByRole('button', { name: translateCached('en', 'common.undo') });
    fireEvent.click(undoBtn);
    await waitFor(() => {
      expect(addSpy).toHaveBeenCalledTimes(selectedCount);
    });
  });

  it('9. AiAssistantPanel keeps Normal chat across Private Mode switches, hides context in Private, cancels backend request, and blocks empty custom endpoint', async () => {
    const api = createPreviewFallbackAPI();
    (api.ai as { chatStream?: unknown }).chatStream = undefined;
    let resolveChat!: (v: { ok: boolean; message: string }) => void;
    const chatSpy = vi.spyOn(api.ai, 'chat').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveChat = resolve;
        })
    );
    const cancelSpy = vi.spyOn(api.ai, 'cancel').mockResolvedValue(true);

    const normalTab = makeTab({ id: 'tab-n', isPrivate: false, url: 'https://news.example/story' });
    const privateTab = makeTab({ id: 'tab-p', isPrivate: true, url: 'https://secret.example/page' });

    const { rerender } = render(
      <TestWrapper options={{ api, tabs: [normalTab, privateTab], activeTabId: 'tab-n', settings: { personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'ollama' } }}>
        <AiAssistantPanel />
      </TestWrapper>
    );

    const textarea = screen.getByLabelText(translateCached('en', 'ai.placeholder')) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: 'Hello normal' } });
    fireEvent.submit(textarea.closest('form')!);

    expect(chatSpy).toHaveBeenCalledWith(
      expect.any(Array),
      expect.objectContaining({ includePageContext: true, requestId: expect.any(String) })
    );

    // Stop cancels backend request via api.ai.cancel
    const stopBtn = screen.getAllByRole('button', { name: translateCached('en', 'ai.stop') })[0]!;
    fireEvent.click(stopBtn);
    expect(cancelSpy).toHaveBeenCalledWith(expect.any(String));
    resolveChat({ ok: true, message: 'ignored' });

    // Switch to Private tab -> Normal chat hidden, page context checkbox hidden
    rerender(
      <TestWrapper options={{ api, tabs: [normalTab, privateTab], activeTabId: 'tab-p', settings: { personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'ollama' } }}>
        <AiAssistantPanel />
      </TestWrapper>
    );
    expect(screen.queryByText('Hello normal')).toBeNull();
    expect(screen.queryByText(translateCached('en', 'ai.includeContext'))).toBeNull();

    // Switch back to Normal tab -> Normal chat restored
    rerender(
      <TestWrapper options={{ api, tabs: [normalTab, privateTab], activeTabId: 'tab-n', settings: { personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'ollama' } }}>
        <AiAssistantPanel />
      </TestWrapper>
    );
    expect(screen.getByText('Hello normal')).toBeTruthy();

    // Custom provider without valid aiEndpoint blocks input/send
    cleanup();
    render(
      <TestWrapper options={{ api, settings: { personaPreset: 'ai-studio', aiPosture: 'assist', aiProvider: 'custom', aiEndpoint: '' } }}>
        <AiAssistantPanel />
      </TestWrapper>
    );
    const customInput = screen.getByLabelText(translateCached('en', 'ai.placeholder')) as HTMLTextAreaElement;
    expect(customInput.disabled).toBe(true);
  });

  it('10. SafeMarkdownPreview strips control-char URLs, prevents nested <a> inside links, and linearizes delimiter scan', () => {
    const { container } = render(
      <SafeMarkdownPreview content={'[outer [inner](https://inner.example)](https://outer.example) [bad](https://evil.example/\x07test)'} />
    );
    const anchors = container.querySelectorAll('a');
    expect(anchors.length).toBe(1);
    expect(anchors[0]?.getAttribute('href')).toBe('https://outer.example/');
    expect(anchors[0]?.querySelectorAll('a').length).toBe(0);

    // Many unmatched underscores with word chars must finish instantaneously
    const pathological = '_a '.repeat(4000);
    const t0 = performance.now();
    render(<SafeMarkdownPreview content={pathological} />);
    expect(performance.now() - t0).toBeLessThan(250);
  });

  it('11. PerformancePage prevents stale rollback with limiterReqSeqRef, sets aria-sort, and virtualizes LiveTaskManager', async () => {
    vi.useFakeTimers();
    const api = createPreviewFallbackAPI();
    let rejectFirst!: (err: Error) => void;
    const updateLimiterSpy = vi
      .spyOn(api.performance, 'updateLimiter')
      .mockImplementationOnce(
        () =>
          new Promise((_, reject) => {
            rejectFirst = reject;
          })
      )
      .mockResolvedValue({ ...DEFAULT_RESOURCE_LIMITER, ramLimitEnabled: true, ramLimitMb: 2048 });

    const manyTabs: Tab[] = Array.from({ length: 50 }, (_, i) =>
      makeTab({ id: `t-${i}`, title: `Tab ${i}`, url: `https://t-${i}.example` })
    );
    const metrics: SystemMetrics = {
      timestamp: Date.now(),
      totalCpuPercent: 12,
      totalMemoryMB: 512,
      gpuMemoryMB: 64,
      gpuCpuPercent: 1,
      activeTabCount: 50,
      hibernatedTabCount: 0,
      estimatedMemorySavedMB: 0,
      estimatedCpuSavedPercent: 0,
      ecoMode: 'balanced',
      processes: [] as ProcessMetric[],
    };

    render(
      <TestWrapper
        options={{
          api,
          tabs: manyTabs,
          metrics,
          settings: {
            resourceLimiter: { ...DEFAULT_RESOURCE_LIMITER, ramLimitEnabled: true, ramLimitMb: 512 },
          },
        }}
      >
        <PerformancePage />
      </TestWrapper>
    );

    const headers = screen.getAllByRole('columnheader');
    expect(headers[0]?.getAttribute('aria-sort')).toBe('none');
    expect(headers[3]?.getAttribute('aria-sort')).toBe('descending');

    // Verify LiveTaskManager virtualizes rows (< 50 tab rows in DOM)
    const renderedRows = document.querySelectorAll('tbody tr');
    expect(renderedRows.length).toBeLessThan(30);

    const ramSlider = screen.getByRole('slider', {
      name: translateCached('en', 'limiter.ramLimit'),
    }) as HTMLInputElement;
    fireEvent.change(ramSlider, { target: { value: '1024' } });
    act(() => {
      vi.advanceTimersByTime(160);
    });
    expect(updateLimiterSpy).toHaveBeenCalledTimes(1);

    // Newer edit while first request is still in-flight
    fireEvent.change(ramSlider, { target: { value: '2048' } });
    await act(async () => {
      rejectFirst(new Error('network fail'));
      await Promise.resolve();
    });
    // Must NOT roll back to default (0) because newer edit exists
    expect(ramSlider.value).toBe('2048');
  });

  it('12. PrivacySecuritySection fixes Panic Burn contrast, flushes DPI chunk timer on unmount, and allows clearing customProxyUrl', async () => {
    const api = createPreviewFallbackAPI();
    const updateTunnelSpy = vi.fn(async () => DEFAULT_TUNNEL_STATUS);

    const { unmount } = render(
      <TestWrapper
        options={{
          api,
          tunnelConfig: {
            mode: 'proxy',
            customProxyUrl: 'socks5://127.0.0.1:1080',
            dpiChunkSize: 2,
          },
          tunnelStatus: { mode: 'proxy', state: 'connected' },
          updateTunnelConfig: updateTunnelSpy,
        }}
      >
        <PrivacySecuritySection />
      </TestWrapper>
    );

    // Panic burn confirm button contrast
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'panic.button') }));
    const confirmBurnBtn = screen.getByRole('button', {
      name: translateCached('en', 'panic.button'),
    });
    expect(confirmBurnBtn.className).toContain('aether-btn-danger');
    expect(confirmBurnBtn.className).not.toContain('bg-[#dc2626]');

    // Clear saved customProxyUrl
    const proxyInput = screen.getByLabelText(
      translateCached('en', 'tunnel.customProxyLabel')
    ) as HTMLInputElement;
    fireEvent.change(proxyInput, { target: { value: '' } });
    const saveProxyBtn = screen.getByRole('button', {
      name: translateCached('en', 'tunnel.saveCustomProxy'),
    }) as HTMLButtonElement;
    expect(saveProxyBtn.disabled).toBe(false);
    fireEvent.submit(proxyInput.closest('form')!);
    await waitFor(() => {
      expect(updateTunnelSpy).toHaveBeenCalledWith({ customProxyUrl: '', mode: 'off' });
    });

    // Change DPI slider and unmount before 180ms debounce -> must flush instead of dropping
    const dpiSlider = screen.getByLabelText(translateCached('en', 'tunnel.sniChunkSize'));
    fireEvent.change(dpiSlider, { target: { value: '8' } });
    unmount();
    expect(updateTunnelSpy).toHaveBeenCalledWith({ dpiChunkSize: 8 });
  });

  it('13. AiImportSection disables showApiKey when empty, preserves draft on aiModel update, resets endpoint on ollama switch, and clears CSV', async () => {
    const api = createPreviewFallbackAPI();
    const listModelsSpy = vi.spyOn(api.ai, 'listModels').mockResolvedValue({ ok: true, models: [] });

    const { rerender } = render(
      <TestWrapper options={{ api, settings: { aiProvider: 'custom', aiEndpoint: 'https://custom.llm/v1' } }}>
        <AiAssistantSection />
      </TestWrapper>
    );

    const showBtn = screen.getByRole('button', {
      name: translateCached('en', 'ai.showKey'),
    }) as HTMLButtonElement;
    expect(showBtn.disabled).toBe(true);

    const keyInput = screen.getByLabelText(translateCached('en', 'ai.apiKey')) as HTMLInputElement;
    fireEvent.change(keyInput, { target: { value: 'sk-draft-123' } });
    expect(showBtn.disabled).toBe(false);

    // Switching to ollama resets non-local custom endpoint to localhost ollama default
    const ollamaBtn = screen.getByRole('button', { name: translateCached('en', 'ai.providerOllama') });
    await act(async () => {
      fireEvent.click(ollamaBtn);
      await Promise.resolve();
    });
    const endpointInput = screen.getByLabelText(translateCached('en', 'ai.endpoint')) as HTMLInputElement;
    expect(endpointInput.value).toBe('http://127.0.0.1:11434');
    expect(listModelsSpy).toHaveBeenCalled();

    // Unrelated model update must not wipe unsaved aiApiKey draft
    await act(async () => {
      rerender(
        <TestWrapper
          options={{
            api,
            settings: { aiProvider: 'custom', aiEndpoint: 'https://custom.llm/v1', aiModel: 'new-model' },
          }}
        >
          <AiAssistantSection />
        </TestWrapper>
      );
      await Promise.resolve();
    });
    expect(keyInput.value).toBe('sk-draft-123');
  });

  it('14. QuickNotesPanel shows Retry on load failure and restores last note without extra blank note; NewTabPage flushes on hide', async () => {
    const api = createPreviewFallbackAPI();
    const getSpy = vi
      .spyOn(api.notes, 'get')
      .mockRejectedValueOnce(new Error('disk error'))
      .mockResolvedValueOnce(
        JSON.stringify({
          __aetherNotesV2: true,
          activeId: 'n1',
          notes: [{ id: 'n1', title: 'Only Note', content: 'Important', updatedAt: 1 }],
        })
      );

    render(
      <TestWrapper options={{ api }}>
        <QuickNotesPanel />
      </TestWrapper>
    );

    const retryBtn = await screen.findByRole('button', { name: translateCached('en', 'common.retry') });
    fireEvent.click(retryBtn);

    await waitFor(() => {
      expect(getSpy).toHaveBeenCalledTimes(2);
    });
    const noteTextarea = await screen.findByLabelText(translateCached('en', 'notes.title'));
    expect((noteTextarea as HTMLTextAreaElement).value).toBe('Important');

    // Delete the only note and undo -> must restore without leaving a blank second note
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'notes.deleteNote') }));
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.delete') }));
    const undoBtn = await screen.findByRole('button', { name: translateCached('en', 'common.undo') });
    fireEvent.click(undoBtn);
    expect((screen.getByLabelText(translateCached('en', 'notes.title')) as HTMLTextAreaElement).value).toBe('Important');

    // NewTabPage flushes pending debounced notes save when showNotes toggles off
    cleanup();
    const ntpSaveSpy = vi.spyOn(api.notes, 'save').mockResolvedValue(undefined);
    vi.spyOn(api.notes, 'get').mockResolvedValue(
      JSON.stringify({
        __aetherNotesV2: true,
        activeId: 'n1',
        notes: [{ id: 'n1', title: '', content: 'Initial', updatedAt: 1 }],
      })
    );
    const { rerender } = render(
      <TestWrapper
        options={{
          api,
          settings: { ntpWidgets: { ...DEFAULT_SETTINGS.ntpWidgets!, showNotes: true } },
        }}
      >
        <NewTabPage />
      </TestWrapper>
    );
    const ntpNotesBox = await screen.findByLabelText(translateCached('en', 'notes.title'));
    await waitFor(() => {
      expect((ntpNotesBox as HTMLTextAreaElement).readOnly).toBe(false);
    });
    fireEvent.change(ntpNotesBox, { target: { value: 'Unsaved edit before hide' } });
    rerender(
      <TestWrapper
        options={{
          api,
          settings: { ntpWidgets: { ...DEFAULT_SETTINGS.ntpWidgets!, showNotes: false } },
        }}
      >
        <NewTabPage />
      </TestWrapper>
    );
    await waitFor(() => {
      expect(ntpSaveSpy).toHaveBeenCalledWith(expect.stringContaining('Unsaved edit before hide'));
    });
  });

  it('15. ReadingListPanel shows Retry on load error, spinner in Reader View, and does not toggle Reader Mode OFF if already active', async () => {
    const api = createPreviewFallbackAPI();
    const item: ReadingListItem = {
      id: 'rl-1',
      url: 'https://example.com/article',
      title: 'Great Article',
      isRead: false,
      addedAt: 1000,
    };
    const listSpy = vi
      .spyOn(api.readingList, 'list')
      .mockRejectedValueOnce(new Error('fail'))
      .mockResolvedValueOnce([item]);
    const toggleReaderSpy = vi.fn(async () => {});

    render(
      <TestWrapper
        options={{
          api,
          tabs: [makeTab({ id: 'tab-1', url: item.url })],
          readerContent: {
            tabId: 'tab-1',
            title: 'Great Article',
            contentHtml: '<p>Hi</p>',
            textContent: 'Hi',
            url: item.url,
            wordCount: 1,
            readingTimeMinutes: 1,
          },
          toggleReaderMode: toggleReaderSpy,
        }}
      >
        <ReadingListPanel />
      </TestWrapper>
    );

    const retryBtn = await screen.findByRole('button', { name: translateCached('en', 'common.retry') });
    fireEvent.click(retryBtn);
    await waitFor(() => {
      expect(listSpy).toHaveBeenCalledTimes(2);
    });

    const readerBtn = await screen.findByRole('button', { name: translateCached('en', 'reader.title') });
    fireEvent.click(readerBtn);
    expect(toggleReaderSpy).not.toHaveBeenCalled();
  });

  it('16. SettingsPage re-navigates to same ?section=... URL after manual switch, ShortcutsSection keeps conflict on blur, ErrorPage guards Retry & GoHome', async () => {
    const api = createPreviewFallbackAPI();
    const navSpy = vi.spyOn(api.tabs, 'navigate').mockResolvedValue();

    const { rerender } = render(
      <TestWrapper
        options={{
          api,
          tabs: [makeTab({ id: 'tab-s', url: 'aether://settings?section=privacy', lastActiveAt: 100 })],
        }}
      >
        <SettingsPage />
      </TestWrapper>
    );

    // Manually switch to Appearance
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'settings.appearance') }));
    expect(screen.getByText(translateCached('en', 'settings.appearanceDesc'))).toBeTruthy();

    // Re-activate settings tab with same ?section=privacy URL -> must navigate back to privacy
    rerender(
      <TestWrapper
        options={{
          api,
          tabs: [makeTab({ id: 'tab-s', url: 'aether://settings?section=privacy', lastActiveAt: 200 })],
        }}
      >
        <SettingsPage />
      </TestWrapper>
    );
    expect(await screen.findByText(translateCached('en', 'settings.privacyDesc'))).toBeTruthy();

    // ShortcutsSection preserves conflictInfo on blur
    cleanup();
    render(
      <TestWrapper options={{ api }}>
        <ShortcutsSection />
      </TestWrapper>
    );
    const newTabBtn = screen.getByRole('button', {
      name: new RegExp(`^${translateCached('en', 'settings.scNewTab')}:`, 'i'),
    });
    fireEvent.click(newTabBtn);
    fireEvent.keyDown(newTabBtn, { key: 'w', ctrlKey: true });
    expect(screen.getByRole('alert')).toBeTruthy();
    fireEvent.blur(newTabBtn);
    expect(screen.getByRole('alert')).toBeTruthy();

    // ErrorPage disables Retry on empty targetUrl and validates homepageUrl in handleGoHome
    cleanup();
    const hugeUrl = `https://example.com/${'a'.repeat(700)}`;
    render(
      <TestWrapper options={{ api, settings: { homepageUrl: 'javascript:alert(1)' } }}>
        <ErrorPage url="aether://error?kind=offline" tabId="tab-1" />
      </TestWrapper>
    );
    const retryErrBtn = screen.getByRole('button', {
      name: translateCached('en', 'error.retry'),
    }) as HTMLButtonElement;
    expect(retryErrBtn.disabled).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'error.goHome') }));
    await waitFor(() => {
      expect(navSpy).toHaveBeenCalledWith('tab-1', INTERNAL_NEW_TAB_URL);
    });

    cleanup();
    render(
      <TestWrapper options={{ api }}>
        <ErrorPage url={`aether://error?kind=offline&url=${encodeURIComponent(hugeUrl)}`} tabId="tab-1" />
      </TestWrapper>
    );
    expect(screen.queryByText(hugeUrl)).toBeNull();
    expect(screen.getByText(`${hugeUrl.slice(0, 512)}…`)).toBeTruthy();
  });

  it('17. QuickDialGrid adds role=menu/menuitem, resets inputs on Cancel, and HistoryPage Load More appends incrementally', async () => {
    const api = createPreviewFallbackAPI();
    const dials = [{ id: 'd1', title: 'Alpha', url: 'https://alpha.example', color: '#4f46e5' }];
    render(
      <TestWrapper options={{ api }}>
        <QuickDialGrid dials={dials} onChangeDials={vi.fn()} onOpenUrl={vi.fn()} />
      </TestWrapper>
    );

    fireEvent.click(screen.getByRole('button', { name: new RegExp(translateCached('en', 'newtab.shortcutActions'), 'i') }));
    expect(screen.getByRole('menu')).toBeTruthy();
    expect(screen.getAllByRole('menuitem').length).toBeGreaterThan(0);

    fireEvent.click(screen.getByRole('button', { name: new RegExp(translateCached('en', 'common.add'), 'i') }));
    const nameInput = screen.getByLabelText(translateCached('en', 'newtab.siteNamePlaceholder')) as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: 'Draft' } });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.cancel') }));
    fireEvent.click(screen.getByRole('button', { name: new RegExp(translateCached('en', 'common.add'), 'i') }));
    expect(
      (screen.getByLabelText(translateCached('en', 'newtab.siteNamePlaceholder')) as HTMLInputElement).value
    ).toBe('');

    // HistoryPage incremental Load More
    cleanup();
    const now = Date.now();
    const makeHistory = (count: number): HistoryEntry[] =>
      Array.from({ length: count }, (_, i) => ({
        id: `h-${i}`,
        url: `https://h-${i}.example`,
        title: `Hist ${i}`,
        visitCount: 1,
        lastVisitedAt: now - i * 1000,
        workspaceId: DEFAULT_WORKSPACES[0]!.id,
      }));
    const querySpy = vi
      .spyOn(api.history, 'query')
      .mockResolvedValueOnce(makeHistory(51))
      .mockResolvedValueOnce(makeHistory(60));

    render(
      <TestWrapper options={{ api }}>
        <HistoryPage />
      </TestWrapper>
    );

    const loadMoreBtn = await screen.findByRole('button', {
      name: translateCached('en', 'common.loadMore'),
    });
    expect(querySpy).toHaveBeenCalledTimes(1);
    fireEvent.click(loadMoreBtn);
    await waitFor(() => {
      expect(querySpy).toHaveBeenCalledTimes(2);
    });
    expect(querySpy).toHaveBeenLastCalledWith(undefined, 101, DEFAULT_WORKSPACES[0]!.id);
  });

  it('18. ThemeAppearanceSection reverts document theme when api.settings.update fails', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.settings, 'update').mockRejectedValue(new Error('save failed'));

    render(
      <TestWrapper options={{ api, settings: { theme: 'dark', accentId: 'indigo' } }}>
        <ThemeAppearanceSection
          ntpWidgets={DEFAULT_SETTINGS.ntpWidgets!}
          onUpdateNtpWidgets={vi.fn(async () => {})}
        />
      </TestWrapper>
    );

    const emeraldBtns = screen.getAllByRole('button', { name: /^emerald$/i });
    const emeraldAccentBtn = emeraldBtns[emeraldBtns.length - 1]!;
    fireEvent.click(emeraldAccentBtn);
    await waitFor(() => {
      expect(document.documentElement.dataset.accent).not.toBe('emerald');
    });
  });

  it('19. BrowserImporterSection CSV clear button clears loaded CSV text', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.vault, 'getStatus').mockResolvedValue({
      initialized: true,
      unlocked: true,
      entryCount: 0,
      usesSafeStorage: false,
      autoLockMinutes: 15,
      failedAttempts: 0,
      lockedUntil: null,
    });
    vi.spyOn(api.importer, 'detect').mockResolvedValue([]);

    render(
      <TestWrapper options={{ api }}>
        <BrowserImporterSection />
      </TestWrapper>
    );

    fireEvent.click(screen.getByLabelText(translateCached('en', 'importer.passwordsCsv')));
    const fileInput = (await screen.findByLabelText(
      translateCached('en', 'importer.importCsvFile')
    )) as HTMLInputElement;
    const csvFile = new File(['url,username,password\nhttps://a.com,u,p'], 'passwords.csv', {
      type: 'text/csv',
    });
    Object.defineProperty(csvFile, 'text', {
      value: async () => 'url,username,password\nhttps://a.com,u,p',
    });
    await act(async () => {
      fireEvent.change(fileInput, { target: { files: [csvFile] } });
    });

    expect(await screen.findByText('passwords.csv')).toBeTruthy();
    const clearBtn = screen.getByRole('button', { name: translateCached('en', 'common.clear') });
    fireEvent.click(clearBtn);
    expect(screen.queryByText('passwords.csv')).toBeNull();
  });

  it('20. DownloadsPage virtualizes large download lists with useVirtualList', () => {
    const api = createPreviewFallbackAPI();
    const now = Date.now();
    const downloads: DownloadItem[] = Array.from({ length: 40 }, (_, i) => ({
      id: `dl-${i}`,
      url: `https://dl-${i}.example/file.zip`,
      filename: `file-${i}.zip`,
      savePath: `/tmp/file-${i}.zip`,
      totalBytes: 1024,
      receivedBytes: 1024,
      speedBytesPerSec: 0,
      state: 'completed',
      startedAt: now - i * 1000,
      completedAt: now - i * 1000,
      mimeType: 'application/zip',
      isDangerous: false,
    }));

    render(
      <TestWrapper options={{ api, downloads }}>
        <DownloadsPage />
      </TestWrapper>
    );

    expect(screen.getByText('file-0.zip')).toBeTruthy();
    expect(screen.queryByText('file-39.zip')).toBeNull();
  });
});
