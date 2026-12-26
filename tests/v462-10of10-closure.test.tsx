// @vitest-environment happy-dom
import React, { act, useRef } from 'react';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  CheckpointChallenge,
  GlanceState,
  HistoryEntry,
  SearchEngine,
  SyncTier,
  Tab,
  Workspace,
} from '@shared/types';
import type {
  FolderPickResult,
  PermissionPromptPayload,
  SyncStatus,
  TunnelStatus,
} from '@shared/security-types';
import { DEFAULT_SETTINGS, DEFAULT_TUNNEL_CONFIG, DEFAULT_WORKSPACES } from '@shared/constants';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import tr from '../src/renderer/src/i18n/locales/tr';
import de from '../src/renderer/src/i18n/locales/de';
import fr from '../src/renderer/src/i18n/locales/fr';
import es from '../src/renderer/src/i18n/locales/es';
import ar from '../src/renderer/src/i18n/locales/ar';
import he from '../src/renderer/src/i18n/locales/he';
import fa from '../src/renderer/src/i18n/locales/fa';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { sanitizeBoostCustomCss } from '../src/renderer/src/services/boostUtils';
import {
  ApiContext,
  BrowserProvider,
  DEFAULT_SHIELD_STATS,
  FullscreenStateContext,
  ModalOverlayStateContext,
  OmniboxOverlayContext,
  OverlayActionsContext,
  OverlayContext,
  PermissionPromptContext,
  PopoverStateContext,
  SettingsCoreContext,
  ShieldStatsContext,
  SidebarStateContext,
  TabsRefContext,
  ToastActionsContext,
  ToastListContext,
  TunnelContext,
  useOverlayActions,
} from '../src/renderer/src/store/useBrowserStore';
import type {
  ModalOverlayStateContextValue,
  OverlayActionsContextValue,
  OverlayContextValue,
  PermissionPromptContextValue,
  SettingsCoreContextValue,
  SidebarStateContextValue,
  TabsCoreContextValue,
  TunnelContextValue,
} from '../src/renderer/src/store/types';
import { OverlayProvider } from '../src/renderer/src/store/providers/OverlayProviders';
import { useFocusTrap } from '../src/renderer/src/hooks/useFocusTrap';
import { ShellOverlaysLayer } from '../src/renderer/src/shell/ShellOverlaysLayer';
import { ToastContainer } from '../src/renderer/src/components/ToastContainer';
import { LockedSpaceGate } from '../src/renderer/src/components/LockedSpaceGate';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import { Sidebar } from '../src/renderer/src/components/Sidebar';
import { ControlCenterPill } from '../src/renderer/src/components/chrome/ControlCenterPill';
import { StartupSection } from '../src/renderer/src/components/settings/StartupSection';
import { ShortcutsSection } from '../src/renderer/src/components/settings/ShortcutsSection';
import { VaultHeader } from '../src/renderer/src/components/pages/vault/VaultHeader';
import { NtpSearchBar } from '../src/renderer/src/components/pages/newtab/NtpSearchBar';
import { HistoryPage } from '../src/renderer/src/components/pages/HistoryPage';
import { useSyncController } from '../src/renderer/src/components/settings/sync/useSyncController';
import { BrowserMenuPopover } from '../src/renderer/src/components/popovers/BrowserMenuPopover';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { TabsCoreTestProvider } from './helpers/tabsCoreTestWrapper';

vi.mock('../src/renderer/src/shell/lazyComponents', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('../src/renderer/src/shell/lazyComponents')>();
  return {
    ...actual,
    QrCodeModal: () => {
      throw new Error('qr-modal-boom');
    },
    CheckpointModal: ({ challenge }: { challenge: CheckpointChallenge }) => (
      <div data-testid="sentinel-checkpoint-modal">{challenge.summary}</div>
    ),
    PermissionPromptBanner: () => (
      <div data-testid="sentinel-permission-banner">permission-banner-live</div>
    ),
  };
});

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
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
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 24_000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

function makeSettingsCore(overrides: Partial<BrowserSettings> = {}): SettingsCoreContextValue {
  return {
    settings: { ...DEFAULT_SETTINGS, language: 'en', ...overrides },
    accentId: 'cobalt',
    setAccentId: vi.fn(),
    customAccentHex: '',
    setCustomAccentHex: vi.fn(),
    hydrated: true,
  };
}

function makeTabsCore(
  tabs: Tab[] = [makeTab()],
  workspaces: Workspace[] = DEFAULT_WORKSPACES
): TabsCoreContextValue {
  const activeWs = workspaces[0]!;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs.filter((tab) => tab.workspaceId === activeWs.id),
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
    tabGroups: [],
    workspaces,
    activeWorkspaceId: activeWs.id,
    activeWorkspace: activeWs,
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
    glance: { open: false, url: null, sourceTabId: null },
    openGlance: vi.fn(async () => {}),
    closeGlance: vi.fn(async () => {}),
    promoteGlanceToTab: vi.fn(async () => {}),
    promoteGlanceToSplit: vi.fn(async () => {}),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    cutoutCacheVersion: 0,
    invalidateCutouts: vi.fn(),
    ...overrides,
  };
}

function makeOverlayActions(
  overrides: Partial<OverlayActionsContextValue> = {}
): OverlayActionsContextValue {
  return {
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    setVerticalTabsCollapsed: vi.fn(),
    setGlassDrawerOpen: vi.fn(),
    setActivePopover: vi.fn(),
    focusOmnibox: vi.fn(),
    setCommandPaletteOpen: vi.fn(),
    setFindBarOpen: vi.fn(),
    setClearDataModalOpen: vi.fn(),
    setZenMode: vi.fn(),
    setVisualSwitcherOpen: vi.fn(),
    setQrModalOpen: vi.fn(),
    setRegionCaptureOpen: vi.fn(),
    setReaderContent: vi.fn(),
    setTabContextMenu: vi.fn(),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    invalidateCutouts: vi.fn(),
    openGlance: vi.fn(async () => {}),
    closeGlance: vi.fn(async () => {}),
    promoteGlanceToTab: vi.fn(async () => {}),
    promoteGlanceToSplit: vi.fn(async () => {}),
    ...overrides,
  };
}

function makeTunnelStatus(overrides: Partial<TunnelStatus> = {}): TunnelStatus {
  return {
    mode: 'off',
    state: 'off',
    proxyPort: 0,
    torBootstrapPercent: 0,
    torStatusText: '',
    activeConnections: 0,
    bytesProxied: 0,
    dohProvider: 'cloudflare',
    lastError: null,
    torExitCountry: '',
    customProxyDisplay: '',
    ...overrides,
  };
}

function makeSyncStatus(overrides: Partial<SyncStatus> = {}): SyncStatus {
  return {
    configured: false,
    deviceId: 'dev-1',
    namespaceId: null,
    revision: 1,
    collections: {
      bookmarks: true,
      settings: true,
      workspaces: true,
      readingList: true,
    },
    endpointUrl: null,
    hasBearerToken: false,
    unauthenticatedEndpoint: false,
    autoSyncEnabled: false,
    lastSyncAt: null,
    lastError: null,
    syncing: false,
    ...overrides,
  };
}

describe('v4.6.2 10/10 Closure Regressions', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    localStorage.clear();
    let floatingLayer = document.getElementById('aether-floating-layer');
    if (!floatingLayer) {
      floatingLayer = document.createElement('div');
      floatingLayer.id = 'aether-floating-layer';
      document.body.appendChild(floatingLayer);
    }
  });

  afterEach(() => {
    cleanup();
    document.getElementById('aether-floating-layer')?.remove();
    vi.useRealTimers();
    vi.restoreAllMocks();
    resetLocaleCache();
    localStorage.clear();
  });

  it('1. isolates modal error boundaries so CheckpointModalRegion and PermissionPromptRegion survive QrCodeModal crashing', async () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const baseApi = createPreviewFallbackAPI();
    let emitCheckpoint: ((payload: CheckpointChallenge | null) => void) | null = null;
    const api: AetherAPI = {
      ...baseApi,
      on: {
        ...baseApi.on,
        pilotCheckpoint: (cb) => {
          emitCheckpoint = cb;
          return () => {
            emitCheckpoint = null;
          };
        },
      },
    };
    const prompt: PermissionPromptPayload = {
      requestId: 'req-1',
      tabId: 'tab-1',
      origin: 'https://example.com',
      permission: 'notifications',
    };
    const permissionCtx: PermissionPromptContextValue = {
      currentPrompt: prompt,
      pendingCount: 1,
      respondPermissionPrompt: vi.fn(async () => {}),
      dismissPermissionPrompt: vi.fn(),
      toggleForgetfulDomain: vi.fn(async () => ({
        domain: 'example.com',
        enabled: false,
        forgetfulDomains: [],
      })),
    };

    const overlayRef = React.createRef<HTMLDivElement>();
    const viewportRef = React.createRef<HTMLDivElement>();

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <SettingsCoreContext.Provider
              value={makeSettingsCore({ personaPreset: 'ai-studio', aiPosture: 'pilot' })}
            >
              <FullscreenStateContext.Provider value={{ isFullscreen: false }}>
                <PermissionPromptContext.Provider value={permissionCtx}>
                  <I18nProvider>
                    <ShellOverlaysLayer
                      overlayRegionRef={overlayRef}
                      viewportRef={viewportRef}
                      isFullScreen={false}
                      fullscreenChromeRevealed={false}
                      setFullscreenChromeRevealed={vi.fn()}
                      useVerticalAura={false}
                      useIslandHeader={false}
                      zenMode={false}
                      findBarOpen={false}
                      activePopover="none"
                      qrModalOpen={true}
                      regionCaptureOpen={false}
                      visualSwitcherOpen={false}
                      clearDataModalOpen={false}
                      commandPaletteOpen={false}
                      tabContextMenu={null}
                      showOnboarding={false}
                      mouseGesturesEnabled={false}
                      hasVisibleWebTab={true}
                      hasBlockingOverlay={false}
                    />
                  </I18nProvider>
                </PermissionPromptContext.Provider>
              </FullscreenStateContext.Provider>
            </SettingsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    await act(async () => {
      emitCheckpoint?.({
        id: 'cp-1',
        tabId: 'tab-1',
        origin: 'https://example.com',
        actionKind: 'FormSubmit',
        riskTier: 3,
        summary: 'Confirm isolated checkpoint',
        createdAt: Date.now(),
        expiresAt: Date.now() + 60_000,
      });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(screen.getByTestId('sentinel-checkpoint-modal').textContent).toBe(
        'Confirm isolated checkpoint'
      );
      expect(screen.getByTestId('sentinel-permission-banner')).toBeTruthy();
    });
    expect(consoleErrorSpy).toHaveBeenCalled();
  });

  it('2. guards ToastContainer Escape against editable fields and active focus traps, and stops Escape propagation in LockedSpaceGate', () => {
    const dismissToast = vi.fn();
    const TrapToggle: React.FC<{ active: boolean }> = ({ active }) => {
      const trapRef = useRef<HTMLDivElement>(null);
      useFocusTrap(active, trapRef, { escapeDisabled: true });
      return <div ref={trapRef} tabIndex={-1} data-testid="trap-host" />;
    };

    const renderToasts = (trapActive: boolean) => (
      <ApiContext.Provider value={createPreviewFallbackAPI()}>
        <SettingsCoreContext.Provider value={makeSettingsCore()}>
          <SidebarStateContext.Provider
            value={{
              sidebarPanel: 'none',
              setSidebarPanel: vi.fn(),
              toggleSidebarPanel: vi.fn(),
              verticalTabsCollapsed: false,
              setVerticalTabsCollapsed: vi.fn(),
              glassDrawerOpen: false,
              setGlassDrawerOpen: vi.fn(),
            }}
          >
            <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast }}>
              <ToastListContext.Provider
                value={{ toasts: [{ id: 99, message: 'Heads up', tone: 'info' }] }}
              >
                <I18nProvider>
                  <input data-testid="editable-input" />
                  <TrapToggle active={trapActive} />
                  <ToastContainer />
                </I18nProvider>
              </ToastListContext.Provider>
            </ToastActionsContext.Provider>
          </SidebarStateContext.Provider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    const { rerender } = render(renderToasts(false));
    const input = screen.getByTestId('editable-input');
    fireEvent.keyDown(input, { key: 'Escape' });
    expect(dismissToast).not.toHaveBeenCalled();

    rerender(renderToasts(true));
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(dismissToast).not.toHaveBeenCalled();

    rerender(renderToasts(false));
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(dismissToast).toHaveBeenCalledWith(99);

    cleanup();
    const parentKeySpy = vi.fn();
    const lockedWs: Workspace = {
      ...DEFAULT_WORKSPACES[0]!,
      lockedByBiometric: true,
    };
    render(
      <ApiContext.Provider value={createPreviewFallbackAPI()}>
        <SettingsCoreContext.Provider value={makeSettingsCore()}>
          <TabsCoreTestProvider value={makeTabsCore([makeTab()], [lockedWs])}>
            <SidebarStateContext.Provider
              value={{
                sidebarPanel: 'none',
                setSidebarPanel: vi.fn(),
                toggleSidebarPanel: vi.fn(),
                verticalTabsCollapsed: false,
                setVerticalTabsCollapsed: vi.fn(),
                glassDrawerOpen: false,
                setGlassDrawerOpen: vi.fn(),
              }}
            >
              <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
                <I18nProvider>
                  <div onKeyDown={parentKeySpy}>
                    <LockedSpaceGate workspace={lockedWs} />
                  </div>
                </I18nProvider>
              </ToastActionsContext.Provider>
            </SidebarStateContext.Provider>
          </TabsCoreTestProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    const dialog = screen.getByRole('dialog', { name: en['spaces.lockedTitle'] });
    const escapeEvent = new KeyboardEvent('keydown', {
      key: 'Escape',
      bubbles: true,
      cancelable: true,
    });
    dialog.dispatchEvent(escapeEvent);
    expect(escapeEvent.defaultPrevented).toBe(true);
    expect(parentKeySpy).not.toHaveBeenCalled();
  });

  it('3. opens reading-list instead of PureAiDormantState when aiPosture is pure in UnifiedIslandBar and Sidebar', async () => {
    const setSidebarPanel = vi.fn();
    const pureSettings = makeSettingsCore({ personaPreset: 'minimal', aiPosture: 'pure' });
    const islandSidebar: SidebarStateContextValue = {
      sidebarPanel: 'none',
      setSidebarPanel,
      toggleSidebarPanel: vi.fn(),
      verticalTabsCollapsed: false,
      setVerticalTabsCollapsed: vi.fn(),
      glassDrawerOpen: false,
      setGlassDrawerOpen: vi.fn(),
    };

    render(
      <BrowserProvider>
        <SettingsCoreContext.Provider value={pureSettings}>
          <SidebarStateContext.Provider value={islandSidebar}>
            <I18nProvider>
              <UnifiedIslandBar />
            </I18nProvider>
          </SidebarStateContext.Provider>
        </SettingsCoreContext.Provider>
      </BrowserProvider>
    );

    fireEvent.click(screen.getByRole('button', { name: en['toolbar.sidebar'] }));
    expect(setSidebarPanel).toHaveBeenCalledWith('reading-list');

    cleanup();
    setSidebarPanel.mockClear();

    let setControlledPanel!: React.Dispatch<
      React.SetStateAction<SidebarStateContextValue['sidebarPanel']>
    >;
    const SidebarHarness: React.FC = () => {
      const [panel, setPanel] = React.useState<SidebarStateContextValue['sidebarPanel']>('none');
      setControlledPanel = setPanel;
      const handleSetSidebarPanel = React.useCallback(
        (next: SidebarStateContextValue['sidebarPanel']) => {
          setSidebarPanel(next);
          setPanel(next);
        },
        []
      );
      return (
        <BrowserProvider>
          <SettingsCoreContext.Provider value={pureSettings}>
            <SidebarStateContext.Provider
              value={{
                ...islandSidebar,
                sidebarPanel: panel,
                setSidebarPanel: handleSetSidebarPanel,
              }}
            >
              <I18nProvider>
                <Sidebar />
              </I18nProvider>
            </SidebarStateContext.Provider>
          </SettingsCoreContext.Provider>
        </BrowserProvider>
      );
    };

    let container!: HTMLElement;
    await act(async () => {
      const rendered = render(<SidebarHarness />);
      container = rendered.container;
      await Promise.resolve();
    });
    await act(async () => {
      setControlledPanel('ai');
      await Promise.resolve();
    });

    const readingTab = screen.getByRole('tab', { name: en['menu.readingList'] });
    expect(readingTab.getAttribute('aria-selected')).toBe('true');
    expect(setSidebarPanel).toHaveBeenCalledWith('reading-list');
    expect(container.querySelector('[data-ai-dormant="true"]')).toBeNull();
  });

  it('4. exposes WCAG 1.4.1 status text via both aria-label and sr-only span in ControlCenterPill', () => {
    const cases: Array<{
      shieldEnabled: boolean;
      tunnel: TunnelStatus;
      ecoMode: BrowserSettings['eco']['mode'];
      expectedKey: string;
    }> = [
      {
        shieldEnabled: true,
        tunnel: makeTunnelStatus(),
        ecoMode: 'balanced',
        expectedKey: 'controlCenter.statusNormal',
      },
      {
        shieldEnabled: false,
        tunnel: makeTunnelStatus(),
        ecoMode: 'balanced',
        expectedKey: 'controlCenter.statusShieldOff',
      },
      {
        shieldEnabled: true,
        tunnel: makeTunnelStatus({ mode: 'tor', state: 'error', lastError: 'fail' }),
        ecoMode: 'balanced',
        expectedKey: 'controlCenter.statusTunnelError',
      },
      {
        shieldEnabled: true,
        tunnel: makeTunnelStatus(),
        ecoMode: 'ultra-eco',
        expectedKey: 'controlCenter.statusUltraEco',
      },
    ];

    for (const c of cases) {
      const tunnelCtx: TunnelContextValue = {
        tunnelStatus: c.tunnel,
        tunnelConfig: DEFAULT_TUNNEL_CONFIG,
        tunnelTesting: false,
        lastTestResult: null,
        setTunnelMode: vi.fn(async () => c.tunnel),
        quickToggleTunnel: vi.fn(async () => c.tunnel),
        updateTunnelConfig: vi.fn(async () => c.tunnel),
        newTorCircuit: vi.fn(async () => true),
        testTunnelConnection: vi.fn(async () => null),
      };
      const settings = makeSettingsCore({
        shield: { ...DEFAULT_SETTINGS.shield, enabled: c.shieldEnabled },
        eco: { ...DEFAULT_SETTINGS.eco, mode: c.ecoMode },
      });
      const expectedStatus = en[c.expectedKey]!;
      const expectedAria = `${en['controlCenter.title']} — ${expectedStatus}`;

      const { container, unmount } = render(
        <ApiContext.Provider value={createPreviewFallbackAPI()}>
          <SettingsCoreContext.Provider value={settings}>
            <TunnelContext.Provider value={tunnelCtx}>
              <PopoverStateContext.Provider
                value={{ activePopover: 'none', setActivePopover: vi.fn() }}
              >
                <I18nProvider>
                  <ControlCenterPill anchorSource="toolbar" />
                </I18nProvider>
              </PopoverStateContext.Provider>
            </TunnelContext.Provider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      );

      const btn = screen.getByRole('button', { name: expectedAria });
      expect(btn.getAttribute('aria-label')).toBe(expectedAria);
      const srOnly = container.querySelector('.sr-only');
      expect(srOnly?.textContent).toBe(expectedStatus);
      unmount();
    }
  });

  it('5. localizes all 7 StartupSection capability badges in tr and ar with zero hardcoded English', async () => {
    const allCaps = {
      spacesEnabled: true,
      spaceRouterEnabled: true,
      tunnelUiEnabled: true,
      aggressiveShieldDefault: true,
      ecoHudEnabled: true,
      gameDetectionEnabled: true,
      workCanvasEnabled: true,
    };
    const badgeKeys = [
      'startup.capability.spaces',
      'startup.capability.spaceRouter',
      'startup.capability.tunnelUi',
      'startup.capability.aggressiveShield',
      'startup.capability.ecoHud',
      'startup.capability.gameDetection',
      'startup.capability.workCanvas',
    ] as const;

    for (const [localeCode, dict] of [
      ['tr', tr],
      ['ar', ar],
    ] as const) {
      await loadLocale(localeCode);
      const { unmount } = render(
        <ApiContext.Provider value={createPreviewFallbackAPI()}>
          <BrowserProvider>
            <SettingsCoreContext.Provider
              value={makeSettingsCore({
                language: localeCode,
                featureCapabilitiesOverride: allCaps,
              })}
            >
              <I18nProvider>
                <StartupSection />
              </I18nProvider>
            </SettingsCoreContext.Provider>
          </BrowserProvider>
        </ApiContext.Provider>
      );

      for (const key of badgeKeys) {
        expect(screen.getByText(dict[key]!)).toBeTruthy();
        if (dict[key] !== en[key]) {
          expect(screen.queryByText(en[key]!)).toBeNull();
        }
      }
      unmount();
    }
  });

  it('6. gates ShortcutsSection Reset All behind ModalShell alertdialog and shows webReservedHint badge', async () => {
    const baseApi = createPreviewFallbackAPI();
    const updateSpy = vi.fn(async () => DEFAULT_SETTINGS);
    const api: AetherAPI = {
      ...baseApi,
      settings: { ...baseApi.settings, update: updateSpy },
    };

    render(
      <BrowserProvider>
        <ApiContext.Provider value={api}>
          <SettingsCoreContext.Provider
            value={makeSettingsCore({ shortcutOverrides: { 'tab.new': 'Ctrl+Alt+T' } })}
          >
            <I18nProvider>
              <ShortcutsSection />
            </I18nProvider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      </BrowserProvider>
    );

    expect(screen.getAllByText(en['shortcuts.webReservedHint']!).length).toBeGreaterThan(0);

    fireEvent.click(screen.getByRole('button', { name: en['settings.shortcutResetAll'] }));
    const alertDialog = screen.getByRole('alertdialog');
    expect(alertDialog).toBeTruthy();
    expect(updateSpy).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: en['common.cancel'] }));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(updateSpy).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: en['settings.shortcutResetAll'] }));
    const confirmDialog = screen.getByRole('alertdialog');
    const confirmButton = within(confirmDialog).getByRole('button', {
      name: en['settings.shortcutResetAll'],
    });
    await act(async () => {
      fireEvent.click(confirmButton);
      await Promise.resolve();
    });
    expect(updateSpy).toHaveBeenCalledWith({ shortcutOverrides: {} });
  });

  it('7. supports arrow-key roving focus and Escape stopPropagation in VaultHeader and NtpSearchBar menus', async () => {
    const outerKeySpy = vi.fn();
    render(
      <ApiContext.Provider value={createPreviewFallbackAPI()}>
        <BrowserProvider>
          <I18nProvider>
            <div onKeyDown={outerKeySpy}>
              <VaultHeader
                entriesCount={2}
                actionError=""
                autoLockMinutes={15}
                helloStatus={{
                  available: true,
                  enabled: false,
                  biometricType: 'windows-hello',
                  hardwareBacked: true,
                }}
                helloBusy={false}
                onAdd={vi.fn()}
                onLock={vi.fn()}
                onToggleGenerator={vi.fn()}
                onOpenChangeMaster={vi.fn()}
                onOpenImportExport={vi.fn()}
                onOpenSecurity={vi.fn()}
                onToggleHello={vi.fn()}
                onChangeAutoLock={vi.fn()}
                onDismissActionError={vi.fn()}
              />
            </div>
          </I18nProvider>
        </BrowserProvider>
      </ApiContext.Provider>
    );

    const vaultTrigger = screen.getByRole('button', { name: en['vault.settingsMenu'] });
    expect(vaultTrigger.getAttribute('aria-haspopup')).toBe('menu');
    await act(async () => {
      fireEvent.click(vaultTrigger);
      await Promise.resolve();
    });

    const vaultMenu = screen.getByRole('menu', { name: en['vault.settingsMenu'] });
    const vaultItems = Array.from(
      vaultMenu.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')
    );
    expect(vaultItems.length).toBeGreaterThanOrEqual(3);

    fireEvent.keyDown(vaultMenu, { key: 'Home' });
    expect(document.activeElement).toBe(vaultItems[0]);
    fireEvent.keyDown(vaultMenu, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(vaultItems[1]);
    fireEvent.keyDown(vaultMenu, { key: 'End' });
    expect(document.activeElement).toBe(vaultItems[vaultItems.length - 1]);
    fireEvent.keyDown(vaultMenu, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(vaultItems[vaultItems.length - 2]);

    outerKeySpy.mockClear();
    const vaultEsc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      vaultMenu.dispatchEvent(vaultEsc);
    });
    expect(vaultEsc.defaultPrevented).toBe(true);
    expect(outerKeySpy).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(vaultTrigger);

    cleanup();

    const engines: SearchEngine[] = [
      { id: 'ddg', name: 'DuckDuckGo', keyword: 'd', searchUrl: 'https://duckduckgo.com/?q=%s' },
      { id: 'google', name: 'Google', keyword: 'g', searchUrl: 'https://www.google.com/search?q=%s' },
      { id: 'brave', name: 'Brave', keyword: 'b', searchUrl: 'https://search.brave.com/search?q=%s' },
    ];
    const ntpOuterSpy = vi.fn();
    const NtpHarness: React.FC = () => {
      const [open, setOpen] = React.useState(false);
      return (
        <div onKeyDown={ntpOuterSpy}>
          <NtpSearchBar
            isPrivateMode={false}
            query=""
            searchFocused={false}
            activeEngine={engines[0]!}
            allSearchEngines={engines}
            engineMenuOpen={open}
            ntpSuggestions={[]}
            safeSelectedIndex={0}
            activeWorkspaceId="ws-default"
            workspaceMap={new Map()}
            searchPlaceholder="Search web"
            commandPaletteShortcut="Ctrl+K"
            onQueryChange={vi.fn()}
            onSearchFocusedChange={vi.fn()}
            onEngineMenuOpenChange={setOpen}
            onSelectEngine={vi.fn()}
            onSelectedIndexChange={vi.fn()}
            onManualSelection={vi.fn()}
            onSubmit={vi.fn()}
            onExecuteSuggestion={vi.fn()}
            onOpenCommandPalette={vi.fn()}
            t={(k) => en[k] ?? k}
          />
        </div>
      );
    };

    render(<NtpHarness />);
    const engineTrigger = screen.getByRole('button', {
      name: `${en['settings.defaultSearch']}: DuckDuckGo`,
    });
    expect(engineTrigger.getAttribute('aria-haspopup')).toBe('menu');
    fireEvent.click(engineTrigger);

    const engineMenu = screen.getByRole('menu', { name: en['settings.defaultSearch'] });
    const engineItems = Array.from(
      engineMenu.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]:not(:disabled)')
    );
    expect(document.activeElement).toBe(engineItems[0]);

    fireEvent.keyDown(engineMenu, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(engineItems[1]);
    fireEvent.keyDown(engineMenu, { key: 'End' });
    expect(document.activeElement).toBe(engineItems[2]);
    fireEvent.keyDown(engineMenu, { key: 'Home' });
    expect(document.activeElement).toBe(engineItems[0]);

    ntpOuterSpy.mockClear();
    const ntpEsc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      engineMenu.dispatchEvent(ntpEsc);
    });
    expect(ntpEsc.defaultPrevented).toBe(true);
    expect(ntpOuterSpy).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(engineTrigger);
  });

  it('8. defers single HistoryPage deletion with an Undo toast/bar and restores entry on Undo', async () => {
    const entry: HistoryEntry = {
      id: 'h-1',
      url: 'https://example.org/docs',
      title: 'Example Docs',
      visitCount: 2,
      lastVisitedAt: Date.now(),
      workspaceId: DEFAULT_WORKSPACES[0]!.id,
    };
    const baseApi = createPreviewFallbackAPI();
    const deleteSpy = vi.fn(async (_id: string) => true);
    const showToast = vi.fn();
    const api: AetherAPI = {
      ...baseApi,
      history: {
        ...baseApi.history,
        query: vi.fn(async () => [entry]),
        delete: deleteSpy,
      },
    };

    render(
      <BrowserProvider>
        <ApiContext.Provider value={api}>
          <TabsCoreTestProvider value={makeTabsCore([makeTab()])}>
            <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
              <I18nProvider>
                <HistoryPage />
              </I18nProvider>
            </ToastActionsContext.Provider>
          </TabsCoreTestProvider>
        </ApiContext.Provider>
      </BrowserProvider>
    );

    await waitFor(() => {
      expect(screen.getByText('Example Docs')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: en['common.delete'] }));
    expect(showToast).toHaveBeenCalledWith(en['history.entryDeletedUndo'], 'info');
    expect(deleteSpy).not.toHaveBeenCalled();
    expect(screen.getByText(new RegExp(en['history.entryDeletedUndo']!))).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: en['common.undo'] }));
    expect(deleteSpy).not.toHaveBeenCalled();
    expect(screen.getByText('Example Docs')).toBeTruthy();
  });

  it('9. prevents BYOC picker sequence race and guards handleDisconnect against stale responses in useSyncController', async () => {
    const baseApi = createPreviewFallbackAPI();
    let emitSync: ((status: SyncStatus) => void) | null = null;
    let resolvePick!: (val: { canceled: boolean; path?: string }) => void;
    let resolveDisconnect!: (val: SyncStatus) => void;
    const setTierSpy = vi.fn(
      async (
        _tier: SyncTier,
        cfg?: Parameters<NonNullable<AetherAPI['sync']['setTier']>>[1]
      ) =>
        makeSyncStatus({
          configured: true,
          tier: 'tier2-byoc',
          byocProvider: 'onedrive',
          byocPath: cfg?.byocPath ?? null,
          revision: 5,
        })
    );
    const api: AetherAPI = {
      ...baseApi,
      sync: {
        ...baseApi.sync,
        getStatus: vi.fn(async () => makeSyncStatus({ configured: true, revision: 1 })),
        byocPickFolder: vi.fn(
          () =>
            new Promise<FolderPickResult>((resolve) => {
              resolvePick = resolve;
            })
        ),
        setTier: setTierSpy,
        disconnect: vi.fn(
          () =>
            new Promise<SyncStatus>((resolve) => {
              resolveDisconnect = resolve;
            })
        ),
      },
      on: {
        ...baseApi.on,
        syncStatusUpdated: (cb) => {
          emitSync = cb;
          return () => {
            emitSync = null;
          };
        },
      },
    };

    let controller!: ReturnType<typeof useSyncController>;
    const Probe: React.FC = () => {
      controller = useSyncController();
      return null;
    };

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
              <I18nProvider>
                <Probe />
              </I18nProvider>
            </ToastActionsContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    // Race 1: push arrives while OS BYOC folder picker is open
    let pickPromise!: Promise<void>;
    act(() => {
      pickPromise = controller.handlePickByocFolder();
    });
    await act(async () => {
      emitSync?.(makeSyncStatus({ configured: true, revision: 2, byocPath: 'C:\\Old' }));
      await Promise.resolve();
    });
    await act(async () => {
      resolvePick({ canceled: false, path: 'C:\\ChosenByUser' });
      await pickPromise;
    });
    expect(setTierSpy).toHaveBeenCalledWith('tier2-byoc', {
      byocProvider: 'onedrive',
      byocPath: 'C:\\ChosenByUser',
    });
    expect(controller.status.byocPath).toBe('C:\\ChosenByUser');

    // Race 2: newer push arrives while disconnect is in flight
    let disconnectPromise!: Promise<void>;
    act(() => {
      disconnectPromise = controller.handleDisconnect();
    });
    await act(async () => {
      emitSync?.(makeSyncStatus({ configured: true, revision: 9, byocPath: 'C:\\FreshPush' }));
      await Promise.resolve();
    });
    await act(async () => {
      resolveDisconnect(makeSyncStatus({ configured: false, revision: 0 }));
      await disconnectPromise;
    });
    expect(controller.status.revision).toBe(9);
    expect(controller.status.configured).toBe(true);
  });

  it('10. updates glanceOpenRef synchronously so openGlance -> closeAllOverlays closes native Glance in the same tick', async () => {
    const baseApi = createPreviewFallbackAPI();
    const glanceCloseSpy = vi.fn(async () => ({
      open: false,
      url: null,
      title: null,
      sourceTabId: null,
      loading: false,
    }));
    const api: AetherAPI = {
      ...baseApi,
      glance: {
        ...baseApi.glance!,
        open: vi.fn(
          () =>
            new Promise<GlanceState>(() => {
              // stay pending to prove synchronous ref update before resolve/commit
            })
        ),
        close: glanceCloseSpy,
      },
    };

    let actions!: OverlayActionsContextValue;
    const Probe: React.FC = () => {
      actions = useOverlayActions();
      return null;
    };

    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <SettingsCoreContext.Provider value={makeSettingsCore()}>
            <OverlayProvider api={api}>
              <Probe />
            </OverlayProvider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
      await Promise.resolve();
    });

    act(() => {
      void actions.openGlance?.('https://example.com', 'tab-1');
      actions.closeAllOverlays('tab-1');
    });

    expect(glanceCloseSpy).toHaveBeenCalledTimes(1);
  });

  it('11. maintains 6/6 previewFallback parity with native Rust runtime contracts', async () => {
    const api = createPreviewFallbackAPI();
    const tunnelEvents: TunnelStatus[] = [];
    api.on.tunnelStatusChanged((s) => tunnelEvents.push(s));

    // (1) Persistent workspace lanes
    const { setWorkspaceLane, getWorkspaceLanes } = api.tunnel;
    const pilot = api.pilot;
    if (!setWorkspaceLane || !getWorkspaceLanes || !pilot) {
      throw new Error('Expected optional previewFallback tunnel/pilot APIs to be defined');
    }
    await setWorkspaceLane({
      workspaceId: 'ws-work',
      mode: 'tor',
      torExitCountry: 'CH',
      customProxyUrl: 'socks5://user:pass@proxy.test:1080',
    });
    const lanes = await getWorkspaceLanes();
    expect(lanes).toHaveLength(1);
    expect(lanes[0]?.customProxyUrl).toBe('socks5://proxy.test:1080');
    expect(lanes[0]?.customProxyUrl).not.toContain('pass');

    // (2) autoSyncEnabled honored by sync.configure
    const syncCfg = await api.sync.configure({ autoSyncEnabled: true });
    expect(syncCfg.autoSyncEnabled).toBe(true);

    // (3) pilot.tidyTabs(apply=true) groups matching hosts & rejects private/read-only workspaces
    await api.tabs.create({ url: 'https://docs.example/a' });
    await api.tabs.create({ url: 'https://docs.example/b' });
    const tidyApplied = await pilot.tidyTabs('ws-default', true);
    expect(tidyApplied.ok).toBe(true);
    expect(tidyApplied.applied).toBe(true);
    expect(tidyApplied.groups.length).toBeGreaterThanOrEqual(1);
    const readOnlyWs = await api.workspaces.create('ReadOnly', 'shield', 'indigo');
    const tidyBlocked = await pilot.tidyTabs(readOnlyWs.id, true);
    expect(tidyBlocked.ok).toBe(false);
    expect(tidyBlocked.applied).toBe(false);

    // (4) ai.captureTabScreenshot blocks private tabs
    const privTab = await api.tabs.create({ url: 'https://secret.example', isPrivate: true });
    const shot = await api.ai.captureTabScreenshot?.(privTab.id);
    expect(shot?.ok).toBe(false);
    expect(shot?.isPrivate).toBe(true);

    // (5) workspaces.create populates full v4.6.2 contract fields
    expect(readOnlyWs.routeMode).toBe('direct');
    expect(readOnlyWs.externalAgentPolicy).toBe('read-only');
    expect(readOnlyWs.lockedByBiometric).toBe(false);
    expect(readOnlyWs.biometricAutoLockMinutes).toBe(0);
    expect(readOnlyWs.biometricLockOnBlur).toBe(false);
    expect(Array.isArray(readOnlyWs.routingRules)).toBe(true);

    // (6) newTorCircuit emits tunnelStatusChanged event and bumps generation
    await api.tunnel.setMode('tor');
    const countBefore = tunnelEvents.length;
    const rotated = await api.tunnel.newTorCircuit();
    expect(rotated.ok).toBe(true);
    expect(tunnelEvents.length).toBe(countBefore + 1);
    expect((tunnelEvents[tunnelEvents.length - 1]?.torCircuitGeneration ?? 0)).toBeGreaterThan(1);
  });

  it('12. hardens boostUtils CSS sanitizer (non-convergence, image()/src(), bad-string, data:image allowlist, hex escapes)', () => {
    // Non-convergence (> 32 iterative peeling passes) fails closed to ""
    let nonConverging = '-moz-binding';
    for (let i = 0; i < 40; i++) {
      nonConverging = `-moz-bind${nonConverging}ing`;
    }
    expect(sanitizeBoostCustomCss(`body { ${nonConverging}: url(x); }`)).toBe('');

    // image() and src() stripping
    expect(sanitizeBoostCustomCss('body { background: image("https://evil.test/x.png"); }')).not.toContain(
      'evil.test'
    );
    expect(sanitizeBoostCustomCss('body { background: src("https://evil.test/y.png"); }')).not.toContain(
      'evil.test'
    );

    // Unescaped newline terminates quoted string (<bad-string-token>)
    expect(
      sanitizeBoostCustomCss('body::before { content: "open\nurl(https://evil.test/bad.png); }')
    ).not.toContain('evil.test');

    // data:image/ raster allowlist vs SVG/HTML blocked
    const pngData = 'body { background: url(data:image/png;base64,AAAA); }';
    expect(sanitizeBoostCustomCss(pngData)).toContain('data:image/png;base64,AAAA');
    expect(
      sanitizeBoostCustomCss('body { background: url(data:image/svg+xml;base64,PHN2Zz4=); }')
    ).not.toContain('svg+xml');
    expect(
      sanitizeBoostCustomCss('body { background: url(data:text/html,<script>alert(1)</script>); }')
    ).not.toContain('text/html');

    // CSS hex escape decoding
    expect(
      sanitizeBoostCustomCss('body { background: \\75\\72\\6c(https://evil.test/hex.png); }')
    ).not.toContain('evil.test');
    expect(sanitizeBoostCustomCss('body { color: \\6a avascript:alert(1); }')).not.toContain(
      'javascript:'
    );
  });

  it('13. exposes Extensions, Glance, and Sync discoverability in BrowserMenuPopover and CommandPalette', async () => {
    const webTab = makeTab({ url: 'https://example.com', title: 'Example' });
    const settingsCore = makeSettingsCore({
      personaPreset: 'spatial',
      featureCapabilitiesOverride: { glanceEnabled: true },
    });
    const tabsCore = makeTabsCore([webTab]);

    const menuOverlay = makeOverlayValue({ activePopover: 'menu' });
    const { unmount: unmountMenu } = render(
      <ApiContext.Provider value={createPreviewFallbackAPI()}>
        <BrowserProvider>
          <SettingsCoreContext.Provider value={settingsCore}>
            <TabsCoreTestProvider value={tabsCore}>
              <ShieldStatsContext.Provider
                value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}
              >
                <OverlayContext.Provider value={menuOverlay}>
                  <OverlayActionsContext.Provider value={makeOverlayActions()}>
                    <PopoverStateContext.Provider
                      value={{ activePopover: 'menu', setActivePopover: vi.fn() }}
                    >
                      <ModalOverlayStateContext.Provider
                        value={{
                          commandPaletteOpen: false,
                          clearDataModalOpen: false,
                          zenMode: false,
                          visualSwitcherOpen: false,
                          qrModalOpen: false,
                          regionCaptureOpen: false,
                          readerContent: null,
                          tabContextMenu: null,
                          hasOverlay: false,
                        } satisfies ModalOverlayStateContextValue}
                      >
                        <ToastActionsContext.Provider
                          value={{ showToast: vi.fn(), dismissToast: vi.fn() }}
                        >
                          <I18nProvider>
                            <BrowserMenuPopover />
                          </I18nProvider>
                        </ToastActionsContext.Provider>
                      </ModalOverlayStateContext.Provider>
                    </PopoverStateContext.Provider>
                  </OverlayActionsContext.Provider>
                </OverlayContext.Provider>
              </ShieldStatsContext.Provider>
            </TabsCoreTestProvider>
          </SettingsCoreContext.Provider>
        </BrowserProvider>
      </ApiContext.Provider>
    );
    expect(screen.getByText(en['extensions.title']!)).toBeTruthy();
    expect(screen.getByText(en['glance.title']!)).toBeTruthy();
    expect(screen.getByText(en['settings.sync']!)).toBeTruthy();
    unmountMenu();

    await act(async () => {
      render(
        <ApiContext.Provider value={createPreviewFallbackAPI()}>
          <BrowserProvider>
            <SettingsCoreContext.Provider value={settingsCore}>
              <TabsCoreTestProvider value={tabsCore}>
                <TabsRefContext.Provider value={{ current: [webTab] }}>
                  <OmniboxOverlayContext.Provider
                    value={{
                      omniboxDropdownOpen: false,
                      setOmniboxDropdownOpen: vi.fn(),
                      omniboxFocusTrigger: 0,
                      focusOmnibox: vi.fn(),
                    }}
                  >
                    <OverlayContext.Provider value={makeOverlayValue({ commandPaletteOpen: true })}>
                      <I18nProvider>
                        <CommandPalette />
                      </I18nProvider>
                    </OverlayContext.Provider>
                  </OmniboxOverlayContext.Provider>
                </TabsRefContext.Provider>
              </TabsCoreTestProvider>
            </SettingsCoreContext.Provider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(screen.getByText(en['extensions.title']!)).toBeTruthy();
    expect(screen.getByText(en['glance.title']!)).toBeTruthy();
    expect(screen.getByText(en['settings.sync']!)).toBeTruthy();
  });

  it('14. preserves 8-locale parity and verifies all 7 German fixes in de.ts', () => {
    const locales: Record<string, Record<string, string>> = {
      en,
      tr,
      de,
      fr,
      es,
      ar,
      he,
      fa,
    };
    const enKeys = Object.keys(en).sort();
    for (const [code, dict] of Object.entries(locales)) {
      expect(Object.keys(dict).sort(), `locale ${code} keys must match en`).toEqual(enKeys);
      for (const key of enKeys) {
        expect(dict[key]?.trim().length, `${code}:${key} must be non-empty`).toBeGreaterThan(0);
      }
    }

    expect(de['translate.providerLabel']).toBe('Anbieter: {provider}');
    expect(de['spaces.essentials']).toBe('Grundlagen');
    expect(de['pilot.posturePilot']).toBe('Pilot (Agenten-Studio)');
    expect(de['vault.importExportBtn']).toBe('Importieren / Exportieren');
    expect(de['work.openCanvas']).toBe('Arbeitsfläche');
    expect(de['vault.pkPubKeyBtn']).toBe('Öff. Schlüssel');
    expect(de['aiPhase4.schedulePlaceholder']).toBe('every:60m (alle 60 Min.)');
  });
});
