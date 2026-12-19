// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React, { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_NTP_WIDGETS,
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type { BrowserSettings, DownloadItem, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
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
import { BrowserProvider } from '../src/renderer/src/store/useBrowserStore';
import type { ActivePopover } from '../src/renderer/src/store/types';

// All 19 previously unreferenced components + FloatingLayerPortal
import { BoostPopover } from '../src/renderer/src/components/BoostPopover';
import { ClearDataModal } from '../src/renderer/src/components/ClearDataModal';
import { FloatingLayerPortal } from '../src/renderer/src/components/FloatingLayerPortal';
import { QrCodeModal } from '../src/renderer/src/components/QrCodeModal';
import { TabHoverCard } from '../src/renderer/src/components/TabHoverCard';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { ToggleSwitch } from '../src/renderer/src/components/ToggleSwitch';
import { TranslatePopover } from '../src/renderer/src/components/TranslatePopover';
import { DownloadsPage } from '../src/renderer/src/components/pages/DownloadsPage';
import { InternalPageRouter } from '../src/renderer/src/components/pages/InternalPageRouter';
import { NtpQuickControls } from '../src/renderer/src/components/pages/newtab/NtpQuickControls';
import { PerformancePage } from '../src/renderer/src/components/pages/PerformancePage';
import { SettingsPage } from '../src/renderer/src/components/pages/SettingsPage';
import {
  SectionTitle,
  SettingCard,
  SettingRow,
} from '../src/renderer/src/components/settings/SettingsPrimitives';
import {
  StartupSection,
  UpdaterAboutSection,
} from '../src/renderer/src/components/settings/StartupUpdaterSection';
import { ThemeAppearanceSection } from '../src/renderer/src/components/settings/ThemeAppearanceSection';
import { PasswordStrengthMeter } from '../src/renderer/src/components/vault/PasswordStrengthMeter';
import { TotpCountdownRing } from '../src/renderer/src/components/vault/TotpCountdownRing';
import { VaultChangePasswordModal } from '../src/renderer/src/components/vault/VaultChangePasswordModal';
import { VaultEntryForm } from '../src/renderer/src/components/vault/VaultEntryForm';
import { VaultGeneratorDrawer } from '../src/renderer/src/components/vault/VaultGeneratorDrawer';
import { AetherMonogram } from '../src/renderer/src/components/chrome/AetherMonogram';
import { HorizontalTabStrip } from '../src/renderer/src/components/chrome/HorizontalTabStrip';
import { NavigationCluster } from '../src/renderer/src/components/chrome/NavigationCluster';
import { SiteFavicon } from '../src/renderer/src/components/chrome/SiteFavicon';
import { WindowControls } from '../src/renderer/src/components/chrome/WindowControls';
import { InlineAutofillBanner } from '../src/renderer/src/components/shell/InlineAutofillBanner';
import { MouseGestureOverlay } from '../src/renderer/src/components/shell/MouseGestureOverlay';
import { ShellBanners } from '../src/renderer/src/components/shell/ShellBanners';
import { VaultAddressesTab } from '../src/renderer/src/components/pages/vault/VaultAddressesTab';
import { VaultAuditSection } from '../src/renderer/src/components/pages/vault/VaultAuditSection';
import { VaultCardsTab } from '../src/renderer/src/components/pages/vault/VaultCardsTab';
import { VaultEntriesList } from '../src/renderer/src/components/pages/vault/VaultEntriesList';
import { VaultEntryDetail } from '../src/renderer/src/components/pages/vault/VaultEntryDetail';
import { VaultHeader } from '../src/renderer/src/components/pages/vault/VaultHeader';
import type { VaultAddressesController } from '../src/renderer/src/components/pages/vault/useVaultAddresses';
import type { VaultCardsController } from '../src/renderer/src/components/pages/vault/useVaultCards';
import type { VaultEntriesController } from '../src/renderer/src/components/pages/vault/useVaultEntries';

const REPO_ROOT = path.resolve(__dirname, '..');

function listFilesRecursive(dir: string, exts: string[]): string[] {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...listFilesRecursive(full, exts));
    } else if (entry.isFile() && exts.some((e) => entry.name.endsWith(e))) {
      files.push(full);
    }
  }
  return files;
}

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example Site',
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
    memoryKB: 42_000,
    cpuPercent: 0,
    lastActiveAt: Date.now(),
    workspaceId: 'ws-default',
    ...overrides,
  };
}

interface CoverageHarnessOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  downloads?: DownloadItem[];
  activePopover?: ActivePopover;
  clearDataModalOpen?: boolean;
  qrModalOpen?: boolean;
}

function CoverageBrowserWrapper({
  children,
  options = {},
}: {
  children: React.ReactNode;
  options?: CoverageHarnessOptions;
}) {
  const api = React.useMemo(() => options.api ?? createPreviewFallbackAPI(), [options.api]);
  const [settings] = useState<BrowserSettings>(() => ({
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...options.settings,
  }));
  const [accentId, setAccentId] = useState('indigo');
  const [customAccentHex, setCustomAccentHex] = useState('#6366f1');
  const [activePopover, setActivePopover] = useState<ActivePopover>(
    options.activePopover ?? 'none'
  );
  const [clearDataModalOpen, setClearDataModalOpen] = useState<boolean>(
    options.clearDataModalOpen ?? false
  );
  const [qrModalOpen, setQrModalOpen] = useState<boolean>(options.qrModalOpen ?? false);

  const tabs = options.tabs ?? [makeTab()];
  const activeTab = tabs[0] ?? null;
  const activeTabId = activeTab?.id ?? null;
  const activeWorkspace = DEFAULT_WORKSPACES[0]!;

  const overlayCoreValue = {
    sidebarPanel: 'none' as const,
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    activePopover,
    setActivePopover,
    focusOmnibox: vi.fn(),
    commandPaletteOpen: false,
    setCommandPaletteOpen: vi.fn(),
    findBarOpen: false,
    setFindBarOpen: vi.fn(),
    clearDataModalOpen,
    setClearDataModalOpen,
    zenMode: false,
    setZenMode: vi.fn(),
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: vi.fn(),
    qrModalOpen,
    setQrModalOpen,
    regionCaptureOpen: false,
    setRegionCaptureOpen: vi.fn(),
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: activePopover !== 'none' || clearDataModalOpen || qrModalOpen,
    closeAllOverlays: vi.fn(),
  };

  const overlayFullValue = {
    ...overlayCoreValue,
    lastScreenshot: null,
    setLastScreenshot: vi.fn(),
    passwordPrompt: null,
    setPasswordPrompt: vi.fn(),
    autofillState: null,
    setAutofillState: vi.fn(),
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
          <MetricsContext.Provider
            value={{
              metrics: {
                timestamp: Date.now(),
                totalCpuPercent: 8.5,
                totalMemoryMB: 512,
                gpuCpuPercent: 1.2,
                gpuMemoryMB: 96,
                activeTabCount: tabs.length,
                hibernatedTabCount: 1,
                estimatedMemorySavedMB: 128,
                estimatedCpuSavedPercent: 12,
                ecoMode: 'balanced',
                processes: [],
              },
            }}
          >
            <ShieldStatsContext.Provider
              value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}
            >
              <ToastActionsContext.Provider
                value={{ showToast: vi.fn(), dismissToast: vi.fn() }}
              >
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
                        <OverlayCoreContext.Provider value={overlayCoreValue}>
                          <OverlayContext.Provider value={overlayFullValue}>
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
                                          <AppUpdateContext.Provider
                                            value={{
                                              updateState: DEFAULT_APP_UPDATE_STATE,
                                              bannerDismissed: false,
                                              dismissBanner: vi.fn(),
                                              checkForUpdates: vi.fn(async () => null),
                                              downloadUpdate: vi.fn(async () => null),
                                              installAndRestart: vi.fn(async () => false),
                                            }}
                                          >
                                            <TunnelContext.Provider
                                              value={{
                                                tunnelStatus: DEFAULT_TUNNEL_STATUS,
                                                tunnelConfig: DEFAULT_TUNNEL_CONFIG,
                                                tunnelTesting: false,
                                                lastTestResult: null,
                                                setTunnelMode: vi.fn(async () => null),
                                                quickToggleTunnel: vi.fn(async () => null),
                                                updateTunnelConfig: vi.fn(async () => null),
                                                newTorCircuit: vi.fn(async () => true),
                                                testTunnelConnection: vi.fn(async () => null),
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
                                            </TunnelContext.Provider>
                                          </AppUpdateContext.Provider>
                                        </PermissionPromptContext.Provider>
                                      </TranslateStatesContext.Provider>
                                    </FindResultContext.Provider>
                                  </BookmarksContext.Provider>
                                </SiteSecurityContext.Provider>
                              </WindowStateContext.Provider>
                            </DownloadsContext.Provider>
                          </OverlayContext.Provider>
                        </OverlayCoreContext.Provider>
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

describe('VER-02: Full Component Rendering Coverage & Static Guardrail', () => {
  beforeEach(async () => {
    localStorage.clear();
    resetLocaleCache();
    resetAetherAPICache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    localStorage.clear();
    resetLocaleCache();
    resetAetherAPICache();
    vi.restoreAllMocks();
  });

  it('renders BoostPopover, TranslatePopover, and ClearDataModal cleanly', () => {
    const r1 = render(
      <CoverageBrowserWrapper options={{ activePopover: 'boost' }}>
        <BoostPopover />
      </CoverageBrowserWrapper>
    );
    expect(screen.getByRole('dialog', { name: translateCached('en', 'boost.title') })).toBeTruthy();
    r1.unmount();

    const r2 = render(
      <CoverageBrowserWrapper options={{ activePopover: 'translate' }}>
        <TranslatePopover />
      </CoverageBrowserWrapper>
    );
    expect(
      screen.getByRole('dialog', { name: translateCached('en', 'translate.title') })
    ).toBeTruthy();
    r2.unmount();

    render(
      <CoverageBrowserWrapper options={{ clearDataModalOpen: true }}>
        <ClearDataModal />
      </CoverageBrowserWrapper>
    );
    expect(
      screen.getByRole('dialog', { name: translateCached('en', 'settings.clearDataTitle') })
    ).toBeTruthy();
  });

  it('renders QrCodeModal with single SVG <path>, ISO -4 -4 viewBox, and over-capacity error banner without truncation', () => {
    const validRender = render(
      <CoverageBrowserWrapper
        options={{
          qrModalOpen: true,
          tabs: [makeTab({ url: 'https://example.com/aether-browser' })],
        }}
      >
        <QrCodeModal />
      </CoverageBrowserWrapper>
    );

    const dialog = screen.getByRole('dialog', { name: translateCached('en', 'qr.title') });
    const qrSvg = dialog.querySelector('svg[viewBox^="-4 -4 "]');
    expect(qrSvg).not.toBeNull();
    expect(qrSvg?.getAttribute('viewBox')).toMatch(/^-4 -4 \d+ \d+$/);
    expect(qrSvg?.querySelectorAll('path')).toHaveLength(1);
    validRender.unmount();

    const oversizedUrl = `https://example.com/${'x'.repeat(300)}`;
    render(
      <CoverageBrowserWrapper
        options={{
          qrModalOpen: true,
          tabs: [makeTab({ url: oversizedUrl })],
        }}
      >
        <QrCodeModal />
      </CoverageBrowserWrapper>
    );

    const exceededText = translateCached('en', 'qr.capacityExceeded', { max: 271 });
    expect(screen.getByText(exceededText)).toBeTruthy();
    expect(document.querySelector('svg[viewBox^="-4 -4 "]')).toBeNull();
  });

  it('renders DownloadsPage, PerformancePage, SettingsPage, and lazy InternalPageRouter cleanly', async () => {
    const sampleDownloads: DownloadItem[] = [
      {
        id: 'dl-1',
        filename: 'aether-setup.exe',
        url: 'https://example.com/aether-setup.exe',
        savePath: 'C:\\Downloads\\aether-setup.exe',
        mimeType: 'application/x-msdownload',
        totalBytes: 2048,
        receivedBytes: 2048,
        state: 'completed',
        startedAt: Date.now() - 5000,
        completedAt: Date.now(),
        speedBytesPerSec: 0,
        isDangerous: false,
      },
    ];

    const dRender = render(
      <CoverageBrowserWrapper options={{ downloads: sampleDownloads }}>
        <DownloadsPage />
      </CoverageBrowserWrapper>
    );
    expect(screen.getByText('aether-setup.exe')).toBeTruthy();
    dRender.unmount();

    const pRender = render(
      <CoverageBrowserWrapper>
        <div>
          <PerformancePage />
          <NtpQuickControls />
        </div>
      </CoverageBrowserWrapper>
    );
    expect(
      screen.getAllByText(translateCached('en', 'perf.totalCpu')).length
    ).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(translateCached('en', 'newtab.quickControls'))).toBeTruthy();
    pRender.unmount();

    const sRender = render(
      <CoverageBrowserWrapper>
        <SettingsPage initialSection="appearance" />
      </CoverageBrowserWrapper>
    );
    expect(screen.getByText(translateCached('en', 'settings.theme'))).toBeTruthy();
    sRender.unmount();

    render(
      <CoverageBrowserWrapper>
        <InternalPageRouter url="aether://error?kind=offline" />
      </CoverageBrowserWrapper>
    );
    await waitFor(() => {
      expect(screen.getByText(translateCached('en', 'error.offlineTitle'))).toBeTruthy();
    });
  });

  it('renders SettingsPrimitives, StartupUpdaterSection (StartupSection & UpdaterAboutSection), and ThemeAppearanceSection cleanly', async () => {
    await loadLocale('tr');

    const api = createPreviewFallbackAPI();
    vi.spyOn(api.sessions, 'list').mockResolvedValue([]);
    vi.spyOn(api.app, 'getInstallStatus').mockResolvedValue({
      installed: false,
      installPath: '',
      isRunningInstalled: false,
      hasStartMenuShortcut: false,
      hasDesktopShortcut: false,
      isRegisteredBrowser: false,
    });

    const { container } = render(
      <CoverageBrowserWrapper options={{ api, settings: { language: 'tr' } }}>
        <div>
          <SectionTitle title="Görünüm" desc="Tema ayarları" />
          <SettingCard title="Tema Kartı" description="Açıklama">
            <SettingRow label="Satır" description="Alt bilgi">
              <span>Değer</span>
            </SettingRow>
          </SettingCard>
          <StartupSection />
          <UpdaterAboutSection />
          <ThemeAppearanceSection
            ntpWidgets={DEFAULT_NTP_WIDGETS}
            onUpdateNtpWidgets={vi.fn(async () => {})}
          />
        </div>
      </CoverageBrowserWrapper>
    );

    await waitFor(() => {
      expect(screen.getByText(translateCached('tr', 'settings.about'))).toBeTruthy();
    });
    expect(container.innerHTML.trim().length).toBeGreaterThan(0);
    expect(screen.getByText('Görünüm')).toBeTruthy();
    expect(screen.getByText('Tema Kartı')).toBeTruthy();
    expect(screen.getByText('Satır')).toBeTruthy();
    expect(screen.getByText(translateCached('tr', 'settings.startup'))).toBeTruthy();
    expect(screen.getByText(translateCached('tr', 'updater.cardTitle'))).toBeTruthy();
    expect(screen.getByText(translateCached('tr', 'settings.theme'))).toBeTruthy();
  });

  it('renders TabHoverCard, TabItem, ToggleSwitch, and FloatingLayerPortal cleanly', () => {
    const portalHost = document.createElement('div');
    portalHost.id = 'aether-floating-layer';
    document.body.appendChild(portalHost);

    const onToggle = vi.fn();
    const tab = makeTab({ id: 'tab-hover', title: 'Portal Tab', isAudible: true });
    const rect = {
      left: 10,
      top: 10,
      right: 160,
      bottom: 42,
      width: 150,
      height: 32,
      x: 10,
      y: 10,
      toJSON: () => ({}),
    } as DOMRect;

    const { container } = render(
      <CoverageBrowserWrapper options={{ tabs: [tab] }}>
        <div>
          <FloatingLayerPortal>
            <span data-testid="portaled-badge">LayerContent</span>
          </FloatingLayerPortal>
          <TabHoverCard
            tab={tab}
            anchorRect={rect}
            orientation="horizontal"
            workspace={DEFAULT_WORKSPACES[0]}
            isInSplit={false}
          />
          <TabItem
            tab={tab}
            isActive={true}
            isInSplit={false}
            variant="horizontal"
            onActivate={vi.fn()}
            onClose={vi.fn()}
            onToggleMute={vi.fn()}
            onContextMenu={vi.fn()}
          />
          <ToggleSwitch checked={true} onChange={onToggle} ariaLabel="Coverage Switch" />
        </div>
      </CoverageBrowserWrapper>
    );

    expect(container.innerHTML.trim().length).toBeGreaterThan(0);
    expect(portalHost.querySelector('[data-testid="portaled-badge"]')?.textContent).toBe(
      'LayerContent'
    );
    expect(portalHost.textContent).toContain('Portal Tab');

    const sw = screen.getByRole('switch', { name: 'Coverage Switch' });
    expect(sw.getAttribute('aria-checked')).toBe('true');
    fireEvent.click(sw);
    expect(onToggle).toHaveBeenCalledWith(false);

    portalHost.remove();
  });

  it('renders PasswordStrengthMeter, TotpCountdownRing, VaultChangePasswordModal, VaultEntryForm, and VaultGeneratorDrawer cleanly', () => {
    const onCloseModal = vi.fn();
    const { container } = render(
      <CoverageBrowserWrapper>
        <div>
          <PasswordStrengthMeter length={16} level={4} bits={96} />
          <TotpCountdownRing remainingSecs={12} period={30} />
          <VaultChangePasswordModal open={true} onClose={onCloseModal} />
          <VaultEntryForm
            title="GitHub"
            origin="https://github.com"
            username="alice"
            password="CorrectHorseBattery99!"
            showFormPassword={false}
            notes=""
            totpSecret=""
            onChangeTitle={vi.fn()}
            onChangeOrigin={vi.fn()}
            onChangeUsername={vi.fn()}
            onChangePassword={vi.fn()}
            onToggleShowFormPassword={vi.fn()}
            onChangeNotes={vi.fn()}
            onChangeTotpSecret={vi.fn()}
            onGeneratePassword={vi.fn()}
            onSubmit={vi.fn()}
            onCancel={vi.fn()}
          />
          <VaultGeneratorDrawer
            genLength={20}
            genUpper={true}
            genLower={true}
            genNumbers={true}
            genSymbols={true}
            generatedPreview="A1b2C3d4E5f6!@#$"
            showForm={true}
            onChangeLength={vi.fn()}
            onChangeUpper={vi.fn()}
            onChangeLower={vi.fn()}
            onChangeNumbers={vi.fn()}
            onChangeSymbols={vi.fn()}
            onGenerate={vi.fn()}
            onCopy={vi.fn()}
            onClose={vi.fn()}
          />
        </div>
      </CoverageBrowserWrapper>
    );

    expect(container.innerHTML.trim().length).toBeGreaterThan(0);
    expect(
      screen.getAllByText(translateCached('en', 'vault.strengthStrong')).length
    ).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('12')).toBeTruthy();
    expect(
      screen.getByRole('dialog', { name: translateCached('en', 'vault.changeMaster') })
    ).toBeTruthy();
    expect(screen.getByDisplayValue('GitHub')).toBeTruthy();
    expect(
      screen.getAllByText(translateCached('en', 'vault.generate')).length
    ).toBeGreaterThanOrEqual(1);
  });

  it('renders extracted chrome subcomponents (HorizontalTabStrip, NavigationCluster, SiteFavicon, WindowControls) cleanly', () => {
    const api = createPreviewFallbackAPI();
    const minSpy = vi.spyOn(api.window, 'minimize').mockResolvedValue();
    const maxSpy = vi.spyOn(api.window, 'toggleMaximize').mockResolvedValue({
      isMaximized: false,
      isFullScreen: false,
      isFocused: true,
      width: 1280,
      height: 800,
    });
    const tab = makeTab({
      id: 'tab-chrome-1',
      title: 'Chrome Strip Tab',
      url: 'https://example.com',
      canGoBack: true,
    });

    const { container } = render(
      <CoverageBrowserWrapper options={{ api, tabs: [tab] }}>
        <div>
          <SiteFavicon src="aether://favicon/example.com" />
          <SiteFavicon src="https://untrusted.example/icon.png" />
          <NavigationCluster />
          <HorizontalTabStrip />
          <WindowControls />
        </div>
      </CoverageBrowserWrapper>
    );

    expect(container.querySelector('img[src="aether://favicon/example.com"]')).not.toBeNull();
    expect(container.querySelector('img[src="https://untrusted.example/icon.png"]')).toBeNull();
    expect(screen.getByText('Chrome Strip Tab')).toBeTruthy();
    expect(screen.getByRole('button', { name: translateCached('en', 'toolbar.back') })).toBeTruthy();
    expect(container.querySelector('[data-aether-max-button="true"]')).not.toBeNull();

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'titlebar.minimize') }));
    expect(minSpy).toHaveBeenCalledTimes(1);
    fireEvent.click(container.querySelector('[data-aether-max-button="true"]')!);
    expect(maxSpy).toHaveBeenCalledTimes(1);
  });

  it('renders extracted v3.1 chrome/shell components (AetherMonogram, MouseGestureOverlay, ShellBanners, InlineAutofillBanner) cleanly', async () => {
    const dismissHungTab = vi.fn();
    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <CoverageBrowserWrapper>
          <div>
            <AetherMonogram size={18} className="text-accent" />
            <MouseGestureOverlay isFullScreen={false} />
            <ShellBanners
              edgeToEdge={false}
              unresponsiveTabIds={[]}
              onDismissHungTab={dismissHungTab}
            />
            <BrowserProvider>
              <I18nProvider>
                <InlineAutofillBanner isFullScreen={false} />
              </I18nProvider>
            </BrowserProvider>
          </div>
        </CoverageBrowserWrapper>
      ));
      await Promise.resolve();
    });

    const svg = container.querySelector('svg[width="18"][height="18"]');
    expect(svg).not.toBeNull();
  });

  it('renders modularized VaultPage subcomponents (VaultHeader, VaultCardsTab, VaultAddressesTab, VaultAuditSection, VaultEntryDetail, VaultEntriesList)', async () => {
    const sampleEntry = {
      id: 've-1',
      title: 'Example Account',
      origin: 'https://example.com',
      username: 'alice@example.com',
      notes: 'Primary account',
      hasTotp: false,
      passwordLength: 16,
      strengthScore: 4,
      createdAt: 1,
      updatedAt: 2,
    };
    const sampleCard = {
      id: 'vc-1',
      label: 'Personal Visa',
      cardholderName: 'Alice Doe',
      brand: 'Visa',
      last4: '4242',
      expMonth: 12,
      expYear: 2029,
      createdAt: 1,
      updatedAt: 2,
    };
    const sampleAddress = {
      id: 'va-1',
      label: 'Home',
      fullName: 'Alice Doe',
      email: 'alice@example.com',
      phone: '555-0100',
      line1: '123 Main St',
      line2: '',
      city: 'Seattle',
      state: 'WA',
      postalCode: '98101',
      country: 'US',
      createdAt: 1,
      updatedAt: 2,
    };
    const noop = () => {};
    const asyncNoop = async () => {};
    const asyncFalse = async () => false;
    const asyncNull = async () => null;
    const cardsCtrl: VaultCardsController = {
      vaultCards: [sampleCard],
      filteredCards: [sampleCard],
      revealedCards: {},
      confirmDeleteCardId: null,
      setConfirmDeleteCardId: noop,
      showCardForm: false,
      cardEditId: undefined,
      cardLabel: '',
      setCardLabel: noop,
      cardholderName: '',
      setCardholderName: noop,
      cardNumber: '',
      setCardNumber: noop,
      cardExpMonth: '',
      setCardExpMonth: noop,
      cardExpYear: '',
      setCardExpYear: noop,
      cardCvc: '',
      setCardCvc: noop,
      showCardNumberInput: false,
      toggleShowCardNumberInput: noop,
      getFullVaultCard: asyncNull,
      openNewCardForm: noop,
      openEditCardForm: asyncNoop,
      closeCardForm: noop,
      handleSaveCard: asyncNoop,
      handleDeletePaymentCard: asyncNoop,
      toggleRevealPaymentCard: asyncNoop,
      resetCardsState: noop,
    };
    const addressesCtrl: VaultAddressesController = {
      vaultAddresses: [sampleAddress],
      filteredAddresses: [sampleAddress],
      confirmDeleteAddressId: null,
      setConfirmDeleteAddressId: noop,
      showAddressForm: false,
      addressEditId: undefined,
      addrLabel: '',
      setAddrLabel: noop,
      addrFullName: '',
      setAddrFullName: noop,
      addrEmail: '',
      setAddrEmail: noop,
      addrPhone: '',
      setAddrPhone: noop,
      addrLine1: '',
      setAddrLine1: noop,
      addrLine2: '',
      setAddrLine2: noop,
      addrCity: '',
      setAddrCity: noop,
      addrState: '',
      setAddrState: noop,
      addrPostal: '',
      setAddrPostal: noop,
      addrCountry: '',
      setAddrCountry: noop,
      openNewAddressForm: noop,
      openEditAddressForm: noop,
      closeAddressForm: noop,
      handleSaveAddress: asyncNoop,
      handleDeleteAddress: asyncNoop,
      resetAddressesState: noop,
    };
    const virtualStub = {
      containerRef: { current: null },
      totalHeight: 80,
      startIndex: 0,
      endIndex: 1,
      offsetY: 0,
      visibleItems: [{ item: sampleEntry, index: 0, offsetTop: 0 }],
      onScroll: noop,
    };
    const entriesCtrl: VaultEntriesController = {
      filtered: [sampleEntry],
      selectedEntry: sampleEntry,
      useMasterDetail: true,
      compactVirtual: virtualStub,
      masterVirtual: virtualStub,
      activeTotpTargets: [],
      openEditForm: asyncNoop,
      handleSaveEntry: asyncNoop,
      handleDeleteEntry: asyncNoop,
      handleSelectCard: noop,
      handleCopyCardUsername: asyncFalse,
      handleCopyCardTotp: asyncFalse,
      handleEditCard: noop,
      handleToggleRevealCard: noop,
      handleRequestDeleteCard: noop,
      handleConfirmDeleteCard: asyncNoop,
      handleCancelDeleteCard: noop,
    };
    const onSelectView = vi.fn();

    await act(async () => {
      render(
        <CoverageBrowserWrapper>
          <VaultHeader
            view="entries"
            entriesCount={1}
            cardsCount={1}
            addressesCount={1}
            health={null}
            scoreColor="var(--aether-accent)"
            search=""
            actionError=""
            autoLockMinutes={15}
            helloStatus={null}
            helloBusy={false}
            onAdd={noop}
            onLock={noop}
            onToggleGenerator={noop}
            onOpenChangeMaster={noop}
            onToggleHello={noop}
            onChangeAutoLock={noop}
            onDismissActionError={noop}
            onSelectView={onSelectView}
            onChangeSearch={noop}
          />
          <VaultCardsTab
            compact={false}
            cards={cardsCtrl}
            onClearSearch={noop}
            onCopySecret={asyncFalse}
          />
          <VaultAddressesTab
            compact={false}
            addresses={addressesCtrl}
            onClearSearch={noop}
            onCopySecret={asyncFalse}
          />
          <VaultAuditSection
            compact={false}
            entries={[sampleEntry]}
            health={null}
            scoreColor="var(--aether-accent)"
            breachReport={null}
            checkingBreaches={false}
            breachError={false}
            neverSaveOrigins={[]}
            onCheckBreaches={noop}
            onEditEntry={noop}
            onClearedNeverSave={noop}
          />
          <VaultEntriesList
            compact={false}
            entriesCount={1}
            showForm={false}
            entryFormSlot={null}
            entriesCtrl={entriesCtrl}
            totpMap={{}}
            totpExpiresAtMap={{}}
            revealed={{}}
            confirmDeleteId={null}
            detailCopied={null}
            onOpenNewForm={noop}
            onClearSearch={noop}
            onCopyPassword={asyncFalse}
            onFlashDetailCopy={noop}
          />
          <VaultEntryDetail
            entry={sampleEntry}
            revealedPassword={undefined}
            confirmingDelete={false}
            detailCopied={null}
            onEdit={noop}
            onRequestDelete={noop}
            onConfirmDelete={asyncNoop}
            onCancelDelete={noop}
            onCopyUsername={asyncFalse}
            onToggleReveal={noop}
            onCopyPassword={asyncFalse}
            onFlashDetailCopy={noop}
          />
        </CoverageBrowserWrapper>
      );
      await new Promise((r) => setTimeout(r, 20));
    });

    expect(screen.getByText('Personal Visa')).toBeTruthy();
    expect(screen.getByText('Home')).toBeTruthy();
    expect(screen.getAllByText('Example Account').length).toBeGreaterThanOrEqual(2);
    const cardsToggle = screen
      .getAllByRole('button')
      .find((btn) => btn.hasAttribute('aria-pressed') && /Cards/i.test(btn.textContent ?? ''));
    expect(cardsToggle).toBeTruthy();
    fireEvent.click(cardsToggle!);
    expect(onSelectView).toHaveBeenCalledWith('cards');
  });

  it('static guardrail: every .tsx component under src/renderer/src/components is referenced directly or via a tested parent entry component', () => {
    const componentsDir = path.join(REPO_ROOT, 'src/renderer/src/components');
    const testsDir = path.join(REPO_ROOT, 'tests');

    const componentFiles = listFilesRecursive(componentsDir, ['.tsx']);
    expect(componentFiles.length).toBeGreaterThan(50);

    const testFiles = listFilesRecursive(testsDir, ['.ts', '.tsx']);
    const allTestSources = testFiles.map((f) => fs.readFileSync(f, 'utf8')).join('\n');

    // Seed with components directly referenced in tests, then propagate coverage through
    // relative imports inside components/ so decomposed subcomponents stay tied to live tested entries.
    const coveredFiles = new Set<string>();
    const normalizedPath = (p: string) => path.resolve(p).replace(/\\/g, '/');
    const componentSet = new Set(componentFiles.map(normalizedPath));

    for (const file of componentFiles) {
      const baseName = path.basename(file, '.tsx');
      if (allTestSources.includes(baseName)) {
        coveredFiles.add(normalizedPath(file));
      }
    }

    const importPattern = /(?:from\s+|import\s*\(\s*)['"](\.[^'"]+)['"]/g;
    const queue = Array.from(coveredFiles);
    while (queue.length > 0) {
      const current = queue.pop()!;
      const source = fs.readFileSync(current, 'utf8');
      const dir = path.dirname(current);
      for (const match of source.matchAll(importPattern)) {
        const spec = match[1];
        if (!spec) continue;
        const base = path.resolve(dir, spec);
        const candidates = [
          base,
          `${base}.tsx`,
          `${base}.ts`,
          path.join(base, 'index.tsx'),
          path.join(base, 'index.ts'),
        ].map(normalizedPath);
        for (const cand of candidates) {
          if (componentSet.has(cand) && !coveredFiles.has(cand)) {
            coveredFiles.add(cand);
            queue.push(cand);
            break;
          }
        }
      }
    }

    const unreferenced: string[] = [];
    for (const file of componentFiles) {
      const norm = normalizedPath(file);
      if (!coveredFiles.has(norm)) {
        const baseName = path.basename(file, '.tsx');
        const relPath = path.relative(REPO_ROOT, file).replace(/\\/g, '/');
        unreferenced.push(`${baseName} (${relPath})`);
      }
    }

    expect(unreferenced).toEqual([]);
  });
});
