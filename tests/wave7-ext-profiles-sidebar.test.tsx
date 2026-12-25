// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React, { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  BrowserProfile,
  BrowserSettings,
  InstalledExtension,
  SidebarAppState,
  SidebarPanel,
  Tab,
} from '@shared/types';
import type { InlineAutofillRequest } from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  BookmarksContext,
  BoostsContext,
  DEFAULT_SHIELD_STATS,
  DEFAULT_SIDEBAR_APP_STATE,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  DownloadsContext,
  ExtensionsContext,
  FindResultContext,
  FocusTimerContext,
  MetricsContext,
  OmniboxOverlayContext,
  OverlayContext,
  OverlayCoreContext,
  ProfilesContext,
  SettingsCoreContext,
  ShieldStatsContext,
  SidebarAppContext,
  SiteSecurityContext,
  StatusBarContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
  TranslateStatesContext,
  TunnelContext,
  WindowStateContext,
} from '../src/renderer/src/store/contexts';
import type {
  ExtensionsContextValue,
  ProfilesContextValue,
  SidebarAppContextValue,
} from '../src/renderer/src/store/types';
import { ExtensionsPage } from '../src/renderer/src/components/pages/ExtensionsPage';
import { InternalPageRouter } from '../src/renderer/src/components/pages/InternalPageRouter';
import { ProfileSwitcherPopover } from '../src/renderer/src/components/popovers/ProfileSwitcherPopover';
import { Sidebar } from '../src/renderer/src/components/Sidebar';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import { Toolbar } from '../src/renderer/src/components/Toolbar';
import { App } from '../src/renderer/src/App';

const REPO_ROOT = path.resolve(__dirname, '..');

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example Tab',
    url: 'https://example.com',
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
    cpuPercent: 0.1,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

interface WrapperProps {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  extensionsCtx?: Partial<ExtensionsContextValue>;
  profilesCtx?: Partial<ProfilesContextValue>;
  sidebarAppCtx?: Partial<SidebarAppContextValue>;
  showToast?: ReturnType<typeof vi.fn>;
  children: React.ReactNode;
}

function Wave7TestWrapper({
  api: apiProp,
  settings: settingsOverride,
  extensionsCtx,
  profilesCtx,
  sidebarAppCtx,
  showToast = vi.fn(),
  children,
}: WrapperProps) {
  const api = React.useMemo(() => apiProp ?? createPreviewFallbackAPI(), [apiProp]);
  const [settings] = useState<BrowserSettings>(() => ({
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...settingsOverride,
  }));
  const [sidebarPanel, setSidebarPanel] = useState<SidebarPanel>('none');
  const tabs = [makeTab()];
  const activeWorkspace = DEFAULT_WORKSPACES[0]!;

  const defaultProfiles: BrowserProfile[] = [
    {
      id: 'default',
      name: 'Default',
      avatarColor: '#6366f1',
      avatarEmoji: '🌐',
      createdAt: 1000,
      lastUsedAt: 2000,
    },
    {
      id: 'work',
      name: 'Work',
      avatarColor: '#10b981',
      avatarEmoji: '💼',
      createdAt: 1500,
      lastUsedAt: 1800,
    },
  ];

  const resolvedProfiles: ProfilesContextValue = {
    profilesManifest: {
      activeProfileId: profilesCtx?.activeProfileId ?? 'default',
      profiles: profilesCtx?.profiles ?? defaultProfiles,
    },
    profiles: profilesCtx?.profiles ?? defaultProfiles,
    activeProfileId: profilesCtx?.activeProfileId ?? 'default',
    activeProfile:
      profilesCtx?.activeProfile ??
      (profilesCtx?.profiles ?? defaultProfiles).find(
        (p) => p.id === (profilesCtx?.activeProfileId ?? 'default')
      ) ??
      defaultProfiles[0]!,
    refreshProfiles: vi.fn(async () => null),
    createProfile: vi.fn(async () => null),
    updateProfile: vi.fn(async () => null),
    deleteProfile: vi.fn(async () => true),
    switchProfile: vi.fn(async () => null),
    ...profilesCtx,
  };

  const resolvedExtensions: ExtensionsContextValue = {
    extensions: [],
    extensionsLoading: false,
    refreshExtensions: vi.fn(async () => []),
    installUnpackedExtension: vi.fn(async () => null),
    installArchiveExtension: vi.fn(async () => null),
    toggleExtension: vi.fn(async () => true),
    removeExtension: vi.fn(async () => true),
    ...extensionsCtx,
  };

  const resolvedSidebarApp: SidebarAppContextValue = {
    sidebarAppState: DEFAULT_SIDEBAR_APP_STATE,
    openSidebarApp: vi.fn(async () => null),
    closeSidebarApp: vi.fn(async () => null),
    resizeSidebarApp: vi.fn(async () => null),
    navigateSidebarApp: vi.fn(async () => null),
    ...sidebarAppCtx,
  };

  const overlayCoreValue = {
    sidebarPanel,
    setSidebarPanel,
    toggleSidebarPanel: (p: Exclude<SidebarPanel, 'none'>) =>
      setSidebarPanel((prev) => (prev === p ? 'none' : p)),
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
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    closeAllOverlays: vi.fn(),
    registerDismissHandler: vi.fn(() => () => {}),
    invalidateCutouts: vi.fn(),
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId: 'indigo',
          setAccentId: vi.fn(),
          customAccentHex: '#6366f1',
          setCustomAccentHex: vi.fn(),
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
                                downloads: [],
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
                                      <TranslateStatesContext.Provider value={{ translateStates: {} }}>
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
                                          <ExtensionsContext.Provider value={resolvedExtensions}>
                                            <ProfilesContext.Provider value={resolvedProfiles}>
                                              <SidebarAppContext.Provider value={resolvedSidebarApp}>
                                                <TabsCoreContext.Provider
                                                  value={{
                                                    ready: true,
                                                    tabs,
                                                    workspaceTabs: tabs,
                                                    activeTabId: tabs[0]!.id,
                                                    activeTab: tabs[0]!,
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
                                              </SidebarAppContext.Provider>
                                            </ProfilesContext.Provider>
                                          </ExtensionsContext.Provider>
                                        </TunnelContext.Provider>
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

describe('Wave 7B Part 1: ExtensionsPage, ProfileSwitcherPopover, Docked Sidebar, App Mica & Inline Autofill', () => {
  beforeEach(async () => {
    localStorage.clear();
    document.documentElement.className = '';
    resetLocaleCache();
    resetAetherAPICache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    localStorage.clear();
    document.documentElement.className = '';
    resetLocaleCache();
    resetAetherAPICache();
    vi.restoreAllMocks();
  });

  it('routes aether://extensions and aether://profiles cleanly in InternalPageRouter', async () => {
    const r1 = render(
      <Wave7TestWrapper>
        <InternalPageRouter url="aether://extensions" />
      </Wave7TestWrapper>
    );
    await waitFor(() => {
      expect(screen.getByText(translateCached('en', 'extensions.title'))).toBeTruthy();
    });
    r1.unmount();

    render(
      <Wave7TestWrapper>
        <InternalPageRouter url="aether://profiles" />
      </Wave7TestWrapper>
    );
    await waitFor(() => {
      expect(screen.getByText(translateCached('en', 'profiles.title'))).toBeTruthy();
    });
  });

  it('renders ExtensionsPage with MV3 cards, inline unpacked/archive install (no prompt()), toggle, permissions, and remove', async () => {
    const sampleExt: InstalledExtension = {
      id: 'ext-ublock',
      name: 'uBlock Origin Lite',
      version: '2026.1.0',
      description: 'MV3 content blocker',
      enabled: true,
      manifestVersion: 3,
      permissions: ['declarativeNetRequest', 'storage'],
      installPath: 'C:\\Extensions\\ublock',
      installedAt: Date.now(),
    };
    const api = createPreviewFallbackAPI();
    const settingsSpy = vi.spyOn(api.settings, 'update').mockResolvedValue({
      ...DEFAULT_SETTINGS,
      extensionsEnabled: false,
    });
    const promptSpy = vi.spyOn(window, 'prompt').mockImplementation(() => null);
    const installUnpackedSpy = vi.fn(async (p?: string) => ({
      canceled: false,
      extension: { ...sampleExt, id: 'ext-custom', name: 'Custom Unpacked', installPath: p ?? '' },
    }));
    const installArchiveSpy = vi.fn(async (p?: string) => ({
      canceled: false,
      extension: { ...sampleExt, id: 'ext-zip', name: 'Zip Ext', installPath: p ?? '' },
    }));
    const toggleSpy = vi.fn(async () => true);
    const removeSpy = vi.fn(async () => true);

    render(
      <Wave7TestWrapper
        api={api}
        extensionsCtx={{
          extensions: [sampleExt],
          installUnpackedExtension: installUnpackedSpy,
          installArchiveExtension: installArchiveSpy,
          toggleExtension: toggleSpy,
          removeExtension: removeSpy,
        }}
      >
        <ExtensionsPage />
      </Wave7TestWrapper>
    );

    expect(screen.getByText('uBlock Origin Lite')).toBeTruthy();
    expect(screen.getByText('MV3')).toBeTruthy();
    expect(screen.getByText('declarativeNetRequest')).toBeTruthy();
    expect(screen.getByText('storage')).toBeTruthy();

    // Global extensions toggle
    fireEvent.click(
      screen.getByRole('switch', { name: translateCached('en', 'extensions.globalToggle') })
    );
    await waitFor(() => {
      expect(settingsSpy).toHaveBeenCalledWith({ extensionsEnabled: false });
    });

    // Toggle individual extension
    fireEvent.click(screen.getByRole('switch', { name: /uBlock Origin Lite/i }));
    await waitFor(() => {
      expect(toggleSpy).toHaveBeenCalledWith('ext-ublock', false);
    });

    // Install unpacked via clean inline input
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'extensions.installUnpacked') })
    );
    const pathInput = screen.getByLabelText(translateCached('en', 'extensions.installPath'));
    fireEvent.change(pathInput, { target: { value: 'C:\\Ext\\my-unpacked' } });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.add') }));
    await waitFor(() => {
      expect(installUnpackedSpy).toHaveBeenCalledWith('C:\\Ext\\my-unpacked');
    });

    // Install archive (.zip / .crx) via clean inline input
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'extensions.installArchive') })
    );
    const archiveInput = screen.getByLabelText(translateCached('en', 'extensions.installPath'));
    fireEvent.change(archiveInput, { target: { value: 'C:\\Downloads\\addon.crx' } });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.add') }));
    await waitFor(() => {
      expect(installArchiveSpy).toHaveBeenCalledWith('C:\\Downloads\\addon.crx');
    });

    // Remove extension (two-step inline confirmation)
    fireEvent.click(screen.getByRole('button', { name: /Remove uBlock Origin Lite/i }));
    expect(screen.getByRole('alert').textContent).toContain(
      translateCached('en', 'extensions.removeConfirmDesc')
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: translateCached('en', 'extensions.removeConfirm', { name: 'uBlock Origin Lite' }),
      })
    );
    await waitFor(() => {
      expect(removeSpy).toHaveBeenCalledWith('ext-ublock');
    });
    expect(promptSpy).not.toHaveBeenCalled();
  });

  it('renders ProfileSwitcherPopover with create, edit, protected default delete, non-default delete, and 1-click switch', async () => {
    const portalHost = document.createElement('div');
    portalHost.id = 'aether-floating-layer';
    document.body.appendChild(portalHost);

    const createSpy = vi.fn(async (input) => ({
      id: 'gaming',
      name: typeof input === 'string' ? input : input.name,
      avatarColor: typeof input === 'string' ? '#6366f1' : input.avatarColor ?? '#6366f1',
      avatarEmoji: typeof input === 'string' ? '🌐' : input.avatarEmoji ?? '🌐',
      createdAt: Date.now(),
      lastUsedAt: Date.now(),
    }));
    const updateSpy = vi.fn(async (patch) => ({
      id: patch.id,
      name: patch.name ?? 'Default',
      avatarColor: patch.avatarColor ?? '#6366f1',
      avatarEmoji: patch.avatarEmoji ?? '🌐',
      createdAt: 1000,
      lastUsedAt: 2000,
    }));
    const deleteSpy = vi.fn(async () => true);
    const switchSpy = vi.fn(async () => ({
      ok: true,
      profileId: 'work',
      pid: 1234,
      manifest: { activeProfileId: 'work', profiles: [] },
    }));
    const onClose = vi.fn();

    render(
      <Wave7TestWrapper
        profilesCtx={{
          createProfile: createSpy,
          updateProfile: updateSpy,
          deleteProfile: deleteSpy,
          switchProfile: switchSpy,
        }}
      >
        <ProfileSwitcherPopover isOpen={true} onClose={onClose} />
      </Wave7TestWrapper>
    );

    const dialog = screen.getByRole('dialog', { name: translateCached('en', 'profiles.title') });
    expect(dialog).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'profiles.activeBadge'))).toBeTruthy();
    expect(screen.getAllByText(translateCached('en', 'profiles.defaultBadge')).length).toBeGreaterThanOrEqual(1);

    // Default profile delete button is disabled and never calls deleteProfile
    const defaultDeleteBtn = screen.getByRole('button', {
      name: `${translateCached('en', 'profiles.delete')} Default`,
    }) as HTMLButtonElement;
    expect(defaultDeleteBtn.disabled).toBe(true);
    fireEvent.click(defaultDeleteBtn);
    expect(deleteSpy).not.toHaveBeenCalled();

    // Delete non-default profile (two-step inline confirmation)
    fireEvent.click(
      screen.getByRole('button', { name: `${translateCached('en', 'profiles.delete')} Work` })
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: /Confirm delete: Work/i,
      })
    );
    await waitFor(() => {
      expect(deleteSpy).toHaveBeenCalledWith('work');
    });

    // Edit default profile name
    fireEvent.click(
      screen.getByRole('button', { name: `${translateCached('en', 'profiles.edit')} Default` })
    );
    const editInput = screen.getByLabelText(translateCached('en', 'profiles.nameLabel'));
    fireEvent.change(editInput, { target: { value: 'Personal' } });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.save') }));
    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        expect.objectContaining({ id: 'default', name: 'Personal' })
      );
    });

    // Create new profile with custom emoji & color
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'profiles.create') }));
    fireEvent.change(screen.getByLabelText(translateCached('en', 'profiles.nameLabel')), {
      target: { value: 'Gaming' },
    });
    fireEvent.click(screen.getByRole('button', { name: '🎮' }));
    fireEvent.click(screen.getByRole('button', { name: '#10b981' }));
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.add') }));
    await waitFor(() => {
      expect(createSpy).toHaveBeenCalledWith({
        name: 'Gaming',
        avatarColor: '#10b981',
        avatarEmoji: '🎮',
      });
    });

    // 1-click switch profile
    fireEvent.click(
      screen.getByRole('button', { name: `${translateCached('en', 'profiles.switch')}: Work` })
    );
    await waitFor(() => {
      expect(switchSpy).toHaveBeenCalledWith('work');
    });
    expect(onClose).toHaveBeenCalled();

    portalHost.remove();
  });

  it('renders profile avatar trigger in UnifiedIslandBar and Toolbar and opens lazy ProfileSwitcherPopover', async () => {
    const portalHost = document.createElement('div');
    portalHost.id = 'aether-floating-layer';
    document.body.appendChild(portalHost);

    const r1 = render(
      <Wave7TestWrapper>
        <UnifiedIslandBar />
      </Wave7TestWrapper>
    );
    const islandTrigger = screen.getByRole('button', {
      name: translateCached('en', 'profiles.title'),
    });
    fireEvent.click(islandTrigger);
    expect(
      await screen.findByRole('dialog', { name: translateCached('en', 'profiles.title') })
    ).toBeTruthy();
    r1.unmount();

    render(
      <Wave7TestWrapper>
        <Toolbar />
      </Wave7TestWrapper>
    );
    const toolbarTrigger = screen.getByRole('button', {
      name: translateCached('en', 'profiles.title'),
    });
    fireEvent.click(toolbarTrigger);
    expect(
      await screen.findByRole('dialog', { name: translateCached('en', 'profiles.title') })
    ).toBeTruthy();

    portalHost.remove();
  });

  it('wires Sidebar docked web apps (open, clamped width 260..=640, resize, navigate, reload, open in tab, close)', async () => {
    const api = createPreviewFallbackAPI();
    const createTabSpy = vi.spyOn(api.tabs, 'create').mockResolvedValue(makeTab({ id: 'tab-ext' }));
    const openSpy = vi.fn(async () => null);
    const closeSpy = vi.fn(async () => null);
    const resizeSpy = vi.fn(async () => null);
    const navigateSpy = vi.fn(async () => null);
    const showToast = vi.fn();

    const enabledApps = DEFAULT_SETTINGS.sidebarApps.map((a) =>
      a.id === 'whatsapp' ? { ...a, enabled: true } : a
    );

    const dockedState: SidebarAppState = {
      open: true,
      appId: 'whatsapp',
      url: 'https://web.whatsapp.com',
      width: 900, // deliberately above 640 to verify clamping
    };

    // Calm right-rail default: unpinned closed rail stays hidden even with enabled apps
    localStorage.removeItem('aether.sidebarRailPinned');
    localStorage.removeItem('aether.sidebarRailCollapsed');
    const unpinned = render(
      <Wave7TestWrapper
        api={api}
        settings={{ sidebarApps: enabledApps }}
        showToast={showToast}
        sidebarAppCtx={{
          sidebarAppState: DEFAULT_SIDEBAR_APP_STATE,
          openSidebarApp: openSpy,
          closeSidebarApp: closeSpy,
          resizeSidebarApp: resizeSpy,
          navigateSidebarApp: navigateSpy,
        }}
      >
        <Sidebar />
      </Wave7TestWrapper>
    );
    expect(screen.queryByRole('button', { name: 'WhatsApp' })).toBeNull();
    unpinned.unmount();

    // Pin rail explicitly to verify docked sidebar apps
    localStorage.setItem('aether.sidebarRailPinned', 'true');
    try {
      const { rerender } = render(
        <Wave7TestWrapper
          api={api}
          settings={{ sidebarApps: enabledApps }}
          showToast={showToast}
          sidebarAppCtx={{
            sidebarAppState: DEFAULT_SIDEBAR_APP_STATE,
            openSidebarApp: openSpy,
            closeSidebarApp: closeSpy,
            resizeSidebarApp: resizeSpy,
            navigateSidebarApp: navigateSpy,
          }}
        >
          <Sidebar />
        </Wave7TestWrapper>
      );

      // Clicking sidebar app opens docked sidebar app via useSidebarApp()
      fireEvent.click(screen.getByRole('button', { name: 'WhatsApp' }));
      await waitFor(() => {
        expect(openSpy).toHaveBeenCalledWith('whatsapp', 'https://web.whatsapp.com');
      });

      // Re-render with open docked sidebar state (width clamped to 640)
      rerender(
        <Wave7TestWrapper
          api={api}
          settings={{ sidebarApps: enabledApps }}
          showToast={showToast}
          sidebarAppCtx={{
            sidebarAppState: dockedState,
            openSidebarApp: openSpy,
            closeSidebarApp: closeSpy,
            resizeSidebarApp: resizeSpy,
            navigateSidebarApp: navigateSpy,
          }}
        >
          <Sidebar />
        </Wave7TestWrapper>
      );

      const aside = document.querySelector('[data-aether-sidebar-app="true"]') as HTMLElement;
      expect(aside).not.toBeNull();
      expect(aside.style.width).toBe('640px');
      expect(aside.style.maxWidth).toBe('85vw');

      // Resize separator keyboard controls
      const separator = screen.getByRole('separator', {
        name: translateCached('en', 'sidebarPanel.resizeHint'),
      });
      expect(separator.getAttribute('aria-valuenow')).toBe('640');
      fireEvent.keyDown(separator, { key: 'Home' });
      expect(resizeSpy).toHaveBeenCalledWith(260);
      fireEvent.keyDown(separator, { key: 'ArrowRight' });
      expect(resizeSpy).toHaveBeenCalledWith(624);

      // URL navigation (valid & invalid)
      const urlInput = screen.getByLabelText(translateCached('en', 'sidebarPanel.urlPlaceholder'));
      fireEvent.change(urlInput, { target: { value: 'javascript:alert(1)' } });
      fireEvent.submit(urlInput.closest('form')!);
      expect(showToast).toHaveBeenCalledWith(
        translateCached('en', 'sidebarPanel.invalidUrl'),
        'error'
      );
      expect(navigateSpy).not.toHaveBeenCalled();

      fireEvent.change(urlInput, { target: { value: 'https://chat.openai.com' } });
      fireEvent.submit(urlInput.closest('form')!);
      await waitFor(() => {
        expect(navigateSpy).toHaveBeenCalledWith('https://chat.openai.com/');
      });

      // Reload
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sidebarPanel.reload') })
      );
      expect(navigateSpy).toHaveBeenCalledWith('https://web.whatsapp.com');

      // Open in Tab
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sidebarPanel.openExternal') })
      );
      await waitFor(() => {
        expect(createTabSpy).toHaveBeenCalledWith(
          expect.objectContaining({ url: 'https://web.whatsapp.com', activate: true })
        );
      });

      // Close
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sidebarPanel.closeApp') })
      );
      expect(closeSpy).toHaveBeenCalled();
    } finally {
      localStorage.removeItem('aether.sidebarRailPinned');
    }
  });

  it('toggles aether-mica class on documentElement and displays InlineAutofillBanner in App', async () => {
    const api = createPreviewFallbackAPI();
    let inlineCb: ((req: InlineAutofillRequest) => void) | undefined;
    const origOnInline = api.on.inlineAutofillRequested;
    vi.spyOn(api.on, 'inlineAutofillRequested').mockImplementation((cb) => {
      inlineCb = cb;
      return origOnInline(cb);
    });
    const autofillSpy = vi
      .spyOn(api.vault, 'autofillInline')
      .mockResolvedValue({ ok: true, kind: 'card' });

    await api.settings.update({ micaBackdrop: true, onboardingCompleted: true });

    // Inject preview fallback as active API for <App />
    vi.spyOn(await import('../src/renderer/src/services/aetherClient'), 'getAetherAPI').mockReturnValue(
      api
    );

    render(<App />);

    await waitFor(() => {
      expect(document.documentElement.classList.contains('aether-mica')).toBe(true);
    });

    // Turning off micaBackdrop removes aether-mica
    await act(async () => {
      await api.settings.update({ micaBackdrop: false });
    });
    await waitFor(() => {
      expect(document.documentElement.classList.contains('aether-mica')).toBe(false);
    });

    // Locked inline autofill prompt
    act(() => {
      inlineCb?.({
        tabId: 'tab-1',
        origin: 'https://checkout.example',
        kind: 'address',
        locked: true,
      });
    });

    await waitFor(
      () => {
        expect(
          screen.getByRole('region', { name: translateCached('en', 'vault.inlineTitle') })
        ).toBeTruthy();
        expect(screen.getByText(translateCached('en', 'vault.inlineLocked'))).toBeTruthy();
      },
      { timeout: 5000 }
    );

    // Unlocked card inline autofill prompt -> 1-click autofill
    act(() => {
      inlineCb?.({
        tabId: 'tab-1',
        origin: 'https://checkout.example',
        kind: 'card',
        locked: false,
        cards: [
          {
            id: 'card-1',
            label: 'Personal Visa',
            cardholderName: 'Alice',
            brand: 'Visa',
            last4: '4242',
            expMonth: 12,
            expYear: 2029,
            createdAt: 1000,
            updatedAt: 1000,
          },
        ],
      });
    });

    const fillCardBtn = await screen.findByRole('button', { name: /Personal Visa/i });
    fireEvent.click(fillCardBtn);
    await waitFor(() => {
      expect(autofillSpy).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'card',
        itemId: 'card-1',
      });
    });
  });

  it('enforces zero banned transition-all, transition-[width], and backdrop-filter: blur across Wave 7B owned files', () => {
    const ownedFiles = [
      'src/renderer/src/components/pages/ExtensionsPage.tsx',
      'src/renderer/src/components/pages/InternalPageRouter.tsx',
      'src/renderer/src/components/popovers/ProfileSwitcherPopover.tsx',
      'src/renderer/src/components/Sidebar.tsx',
      'src/renderer/src/components/UnifiedIslandBar.tsx',
      'src/renderer/src/components/Toolbar.tsx',
      'src/renderer/src/App.tsx',
      'src/renderer/src/shell/FullscreenChromeOverlay.tsx',
      'src/renderer/src/shell/ShellOverlaysLayer.tsx',
      'src/renderer/src/shell/ShellRegions.tsx',
      'src/renderer/src/shell/SplitViewStage.tsx',
    ];

    for (const rel of ownedFiles) {
      const content = fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
      expect(content, `${rel} must not use transition-all`).not.toMatch(/\btransition-all\b/);
      expect(content, `${rel} must not use transition-[width]`).not.toMatch(
        /\btransition-\[(?:max-)?width\]/
      );
      expect(content, `${rel} must not use backdrop-filter: blur`).not.toMatch(
        /backdrop-filter:\s*blur/i
      );
    }
  });
});
