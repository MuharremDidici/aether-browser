// @vitest-environment happy-dom
import React, { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_NTP_WIDGETS,
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type { BrowserSettings, Tab, Workspace } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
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
import type { ActivePopover } from '../src/renderer/src/store/types';
import { App } from '../src/renderer/src/App';
import { PrivateModeBadge } from '../src/renderer/src/components/chrome/PrivateModeBadge';
import { NewTabPage } from '../src/renderer/src/components/pages/NewTabPage';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { BrowserMenuPopover } from '../src/renderer/src/components/popovers/BrowserMenuPopover';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { UnifiedIslandBar } from '../src/renderer/src/components/UnifiedIslandBar';
import { Titlebar } from '../src/renderer/src/components/Titlebar';
import { Toolbar } from '../src/renderer/src/components/Toolbar';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { ZenCommandIsland } from '../src/renderer/src/components/ZenCommandIsland';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example Page',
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

interface HarnessOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  workspaces?: Workspace[];
  activeWorkspaceId?: string;
  activePopover?: ActivePopover;
  commandPaletteOpen?: boolean;
  verticalTabsCollapsed?: boolean;
  zenMode?: boolean;
  setActivePopover?: (p: ActivePopover) => void;
  focusOmnibox?: () => void;
}

function PrivateTestWrapper({
  children,
  options = {},
}: {
  children: React.ReactNode;
  options?: HarnessOptions;
}) {
  const api = React.useMemo(() => options.api ?? createPreviewFallbackAPI(), [options.api]);
  const [settings] = useState<BrowserSettings>(() => ({
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...options.settings,
  }));
  const [activePopover, setActivePopoverState] = useState<ActivePopover>(
    options.activePopover ?? 'none'
  );
  const setActivePopover = options.setActivePopover ?? setActivePopoverState;
  const focusOmnibox = React.useMemo(() => options.focusOmnibox ?? vi.fn(), [options.focusOmnibox]);

  const workspaces = options.workspaces ?? DEFAULT_WORKSPACES;
  const activeWorkspaceId = options.activeWorkspaceId ?? workspaces[0]!.id;
  const activeWorkspace = workspaces.find((w) => w.id === activeWorkspaceId) ?? workspaces[0]!;
  const tabs = options.tabs ?? [makeTab({ workspaceId: activeWorkspaceId })];
  const activeTabId = options.activeTabId !== undefined ? options.activeTabId : (tabs[0]?.id ?? null);
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? null;

  const overlayCoreValue = {
    sidebarPanel: 'none' as const,
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: options.verticalTabsCollapsed ?? false,
    setVerticalTabsCollapsed: vi.fn(),
    activePopover,
    setActivePopover,
    focusOmnibox,
    commandPaletteOpen: options.commandPaletteOpen ?? false,
    setCommandPaletteOpen: vi.fn(),
    findBarOpen: false,
    setFindBarOpen: vi.fn(),
    clearDataModalOpen: false,
    setClearDataModalOpen: vi.fn(),
    zenMode: options.zenMode ?? false,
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
    hasOverlay: activePopover !== 'none' || Boolean(options.commandPaletteOpen),
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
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
                          focusOmnibox,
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
                                                  workspaceTabs: tabs.filter(
                                                    (t) => t.workspaceId === activeWorkspaceId
                                                  ),
                                                  activeTabId,
                                                  activeTab,
                                                  tabGroups: [],
                                                  workspaces,
                                                  activeWorkspaceId,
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

describe('Private Mode UI, App Shell & NewTabPage Overhaul', () => {
  beforeEach(async () => {
    localStorage.clear();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetLocaleCache();
    resetAetherAPICache();
    document.documentElement.classList.remove('aether-private-mode');
    document.documentElement.removeAttribute('data-private-mode');
  });

  describe('PrivateModeBadge', () => {
    it('renders nothing when neither activeTab nor activeWorkspace is private', async () => {
      let container!: HTMLElement;
      await act(async () => {
        const rendered = render(
          <PrivateTestWrapper options={{ tabs: [makeTab({ isPrivate: false })] }}>
            <PrivateModeBadge />
          </PrivateTestWrapper>
        );
        container = rendered.container;
        await Promise.resolve();
      });
      expect(container.querySelector('[data-private-mode-badge="true"]')).toBeNull();
    });

    it('renders default variant with badge label and live count when privateTabCount > 1', async () => {
      const privateWs = DEFAULT_WORKSPACES.find((w) => w.isPrivate)!;
      const tabs = [
        makeTab({ id: 'norm-1', isPrivate: false }),
        makeTab({ id: 'priv-1', isPrivate: true }),
        makeTab({ id: 'priv-2', isPrivate: false, workspaceId: privateWs.id }),
      ];

      let rerender!: ReturnType<typeof render>['rerender'];
      await act(async () => {
        const rendered = render(
          <PrivateTestWrapper options={{ tabs: [tabs[1]!], activeTabId: 'priv-1' }}>
            <PrivateModeBadge />
          </PrivateTestWrapper>
        );
        rerender = rendered.rerender;
        await Promise.resolve();
      });

      const singleBadge = screen.getByRole('button', {
        name: translateCached('en', 'private.badge'),
      });
      expect(singleBadge.textContent).toContain(translateCached('en', 'private.badge'));
      expect(singleBadge.querySelector('[data-private-tab-count="true"]')).toBeNull();

      await act(async () => {
        rerender(
          <PrivateTestWrapper options={{ tabs, activeTabId: 'priv-1' }}>
            <PrivateModeBadge />
          </PrivateTestWrapper>
        );
        await Promise.resolve();
      });

      const multiBadge = screen.getByRole('button', {
        name: translateCached('en', 'private.badge'),
      });
      const countEl = multiBadge.querySelector('[data-private-tab-count="true"]');
      expect(countEl?.textContent).toBe('2');
    });

    it('renders compact variant as icon-only pill without label or inline count', async () => {
      const tabs = [
        makeTab({ id: 'priv-1', isPrivate: true }),
        makeTab({ id: 'priv-2', isPrivate: true }),
      ];

      await act(async () => {
        render(
          <PrivateTestWrapper options={{ tabs, activeTabId: 'priv-1' }}>
            <PrivateModeBadge variant="compact" />
          </PrivateTestWrapper>
        );
        await Promise.resolve();
      });

      const compactBtn = screen.getByRole('button', {
        name: translateCached('en', 'private.badge'),
      });
      expect(compactBtn.className).toContain('w-7 h-7');
      expect(compactBtn.textContent?.trim()).toBe('');
      expect(compactBtn.querySelector('[data-private-tab-count="true"]')).toBeNull();
    });

    it('opens popover and executes New Private Tab and Close Private Session in mixed vs all-private windows', async () => {
      const apiMixed = createPreviewFallbackAPI();
      const createSpy = vi.spyOn(apiMixed.tabs, 'create');
      const closeManySpy = vi.spyOn(apiMixed.tabs, 'closeMany');
      const closeWinMixedSpy = vi.spyOn(apiMixed.window, 'close');
      const focusOmnibox = vi.fn();

      const mixedTabs = [
        makeTab({ id: 'norm-1', isPrivate: false }),
        makeTab({ id: 'priv-1', isPrivate: true }),
        makeTab({ id: 'priv-2', isPrivate: true }),
      ];

      let unmount!: ReturnType<typeof render>['unmount'];
      await act(async () => {
        const rendered = render(
          <PrivateTestWrapper
            options={{
              api: apiMixed,
              tabs: mixedTabs,
              activeTabId: 'priv-1',
              focusOmnibox,
            }}
          >
            <PrivateModeBadge />
          </PrivateTestWrapper>
        );
        unmount = rendered.unmount;
        await Promise.resolve();
      });

      await act(async () => {
        fireEvent.click(
          screen.getByRole('button', { name: translateCached('en', 'private.badge') })
        );
        await Promise.resolve();
      });

      const dialog = screen.getByRole('dialog', {
        name: translateCached('en', 'newtab.privateBannerTitle'),
      });
      expect(dialog.getAttribute('data-aether-cutout')).toBe('true');
      expect(dialog.getAttribute('data-cutout-interactive')).toBe('true');
      expect(dialog.textContent).toContain(
        translateCached('en', 'private.tabsCount', { count: 2 })
      );
      expect(dialog.textContent).toContain(translateCached('en', 'private.sessionDesc'));

      await act(async () => {
        fireEvent.click(
          screen.getByRole('button', { name: translateCached('en', 'private.newPrivateTab') })
        );
        await Promise.resolve();
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(createSpy).toHaveBeenCalledWith({ isPrivate: true, activate: true });
      });
      expect(focusOmnibox).toHaveBeenCalledTimes(1);

      // Reopen popover and close private session in mixed window -> closeMany(['priv-1', 'priv-2'])
      await act(async () => {
        fireEvent.click(
          screen.getByRole('button', { name: translateCached('en', 'private.badge') })
        );
        await Promise.resolve();
      });
      await act(async () => {
        fireEvent.click(
          screen.getByRole('button', { name: translateCached('en', 'private.closePrivateSession') })
        );
        await Promise.resolve();
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(closeManySpy).toHaveBeenCalledWith(['priv-1', 'priv-2']);
      });
      expect(closeWinMixedSpy).not.toHaveBeenCalled();

      await act(async () => {
        unmount();
        await Promise.resolve();
      });

      // All-private window -> closes the window itself
      const apiAllPrivate = createPreviewFallbackAPI();
      const closeManyAllSpy = vi.spyOn(apiAllPrivate.tabs, 'closeMany');
      const closeWinAllSpy = vi.spyOn(apiAllPrivate.window, 'close');

      await act(async () => {
        render(
          <PrivateTestWrapper
            options={{
              api: apiAllPrivate,
              tabs: [makeTab({ id: 'priv-only-1', isPrivate: true })],
              activeTabId: 'priv-only-1',
            }}
          >
            <PrivateModeBadge />
          </PrivateTestWrapper>
        );
        await Promise.resolve();
      });

      await act(async () => {
        fireEvent.click(
          screen.getByRole('button', { name: translateCached('en', 'private.badge') })
        );
        await Promise.resolve();
      });
      await act(async () => {
        fireEvent.click(
          screen.getByRole('button', { name: translateCached('en', 'private.closePrivateSession') })
        );
        await Promise.resolve();
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(closeWinAllSpy).toHaveBeenCalledTimes(1);
      });
      expect(closeManyAllSpy).not.toHaveBeenCalled();
    });
  });

  describe('App.tsx Private Mode Class, Ctrl+Shift+N & Maximized cornerRadius: 0', () => {
    it('toggles html.aether-private-mode, opens Private Window on Ctrl+Shift+N, and sends cornerRadius: 0 when maximized', async () => {
      const api = createPreviewFallbackAPI();
      await api.settings.update({ onboardingCompleted: true });
      const newWindowSpy = vi.spyOn(api.window, 'newWindow');
      const setInsetsSpy = vi.spyOn(api.window, 'setInsets');
      let shortcutHandler: ((shortcutId: string) => void) | null = null;
      vi.spyOn(api.on, 'shortcutTriggered').mockImplementation((cb) => {
        shortcutHandler = cb;
        return () => {
          shortcutHandler = null;
        };
      });

      vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

      Object.defineProperty(window, 'innerWidth', { value: 1280, configurable: true });
      Object.defineProperty(window, 'innerHeight', { value: 800, configurable: true });
      vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
        this: HTMLElement
      ) {
        return {
          x: 8,
          y: 64,
          left: 8,
          top: 64,
          right: 1272,
          bottom: 792,
          width: 1264,
          height: 728,
          toJSON: () => ({}),
        } as DOMRect;
      });
      vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
        return window.setTimeout(() => cb(0), 0);
      });
      vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => {
        window.clearTimeout(id);
      });

      let container!: HTMLElement;
      await act(async () => {
        const rendered = render(<App />);
        container = rendered.container;
        await Promise.resolve();
        await Promise.resolve();
      });

      await waitFor(() => {
        expect(setInsetsSpy).toHaveBeenCalled();
      });

      // Initially normal tab & unmaximized -> cornerRadius: 12, no aether-private-mode
      expect(document.documentElement.classList.contains('aether-private-mode')).toBe(false);
      expect(document.documentElement.getAttribute('data-private-mode')).toBeNull();
      expect(setInsetsSpy.mock.calls.at(-1)?.[0]?.cornerRadius).toBe(12);

      // Maximize -> syncInsets must send cornerRadius: 0
      await act(async () => {
        await api.window.toggleMaximize();
      });
      await waitFor(() => {
        expect(setInsetsSpy.mock.calls.at(-1)?.[0]?.cornerRadius).toBe(0);
      });

      // Ctrl+Shift+N keydown -> dedicated Private Window
      await act(async () => {
        window.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: 'N',
            ctrlKey: true,
            shiftKey: true,
            bubbles: true,
            cancelable: true,
          })
        );
      });
      await waitFor(() => {
        expect(newWindowSpy).toHaveBeenCalledWith({ isPrivate: true });
      });

      // Native shortcutTriggered('privacy.privateTab') -> dedicated Private Window
      await act(async () => {
        shortcutHandler?.('privacy.privateTab');
      });
      await waitFor(() => {
        expect(newWindowSpy).toHaveBeenCalledTimes(2);
      });

      // Activate a private tab -> adds html.aether-private-mode, data-private-mode="true", and hairline
      const snapshotBefore = await api.app.getSnapshot();
      const initialTabId = snapshotBefore.activeTabId!;

      await act(async () => {
        await api.tabs.create({ isPrivate: true, activate: true });
      });
      await waitFor(() => {
        expect(document.documentElement.classList.contains('aether-private-mode')).toBe(true);
      });
      expect(document.documentElement.getAttribute('data-private-mode')).toBe('true');
      expect(container.querySelector('[data-private-hairline="true"]')).not.toBeNull();

      // Switch back to normal tab -> removes html.aether-private-mode & data-private-mode
      await act(async () => {
        await api.tabs.activate(initialTabId);
      });
      await waitFor(() => {
        expect(document.documentElement.classList.contains('aether-private-mode')).toBe(false);
      });
      expect(document.documentElement.getAttribute('data-private-mode')).toBeNull();
      expect(container.querySelector('[data-private-hairline="true"]')).toBeNull();
    });
  });

  describe('NewTabPage Private Mode', () => {
    it('suppresses normal wallpaper, renders hero + 2-column transparency card, and opens tunnel popover', async () => {
      const setActivePopover = vi.fn();
      const privateTab = makeTab({ id: 'priv-ntp', url: 'aether://newtab', isPrivate: true });

      let container!: HTMLElement;
      await act(async () => {
        const rendered = render(
          <PrivateTestWrapper
            options={{
              tabs: [privateTab],
              activeTabId: 'priv-ntp',
              setActivePopover,
              settings: {
                newTabPage: 'blank',
                ntpWidgets: {
                  ...DEFAULT_NTP_WIDGETS,
                  customWallpaperUrl: 'https://images.example.com/custom-wall.png',
                },
              },
            }}
          >
            <NewTabPage />
          </PrivateTestWrapper>
        );
        container = rendered.container;
        await Promise.resolve();
        await Promise.resolve();
      });

      const stage = container.querySelector('[data-private-ntp="true"]') as HTMLElement | null;
      expect(stage).not.toBeNull();
      expect(stage?.style.backgroundImage ?? '').not.toContain('custom-wall.png');

      // Hero & 2-column transparency card
      expect(screen.getByText(translateCached('en', 'private.ntpTitle'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.ntpSubtitle'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.wontSaveTitle'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.wontSaveHistory'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.wontSaveCookies'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.wontSaveForms'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.wontSaveAi'))).toBeTruthy();

      expect(screen.getByText(translateCached('en', 'private.stillVisibleTitle'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.visibleSites'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.visibleNetwork'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.visibleIsp'))).toBeTruthy();
      expect(screen.getByText(translateCached('en', 'private.torHint'))).toBeTruthy();

      // Calm Private NTP: no loud banner card; suppressed normal customizer
      expect(screen.queryByText(translateCached('en', 'newtab.privateBannerTitle'))).toBeNull();
      expect(
        screen.queryByRole('button', { name: translateCached('en', 'newtab.customize') })
      ).toBeNull();

      // 1-click Tunnel button opens 'tunnel' popover
      const tunnelBtn = screen.getByRole('button', {
        name: translateCached('en', 'private.openTunnel'),
      });
      await act(async () => {
        fireEvent.click(tunnelBtn);
        await Promise.resolve();
      });
      expect(setActivePopover).toHaveBeenCalledWith('tunnel');
    });
  });

  describe('Chrome, Menus & Omnibox Private Mode Contracts', () => {
    it('renders private pill in Omnibox, data-tab-private in TabItem, and Private Window + Private Tab actions in BrowserMenuPopover and CommandPalette', async () => {
      const api = createPreviewFallbackAPI();
      await api.settings.update({ onboardingCompleted: true });
      const newWindowSpy = vi.spyOn(api.window, 'newWindow');
      const createTabSpy = vi.spyOn(api.tabs, 'create');

      const privateTab = makeTab({ id: 'priv-1', isPrivate: true, url: 'https://private.example' });

      let container!: HTMLElement;
      let rerender!: ReturnType<typeof render>['rerender'];
      await act(async () => {
        const rendered = render(
          <PrivateTestWrapper
            options={{
              api,
              tabs: [privateTab],
              activeTabId: 'priv-1',
              activePopover: 'menu',
              commandPaletteOpen: true,
            }}
          >
            <div>
              <Omnibox />
              <TabItem
                tab={privateTab}
                isActive={true}
                isInSplit={false}
                variant="horizontal"
                onActivate={vi.fn()}
                onClose={vi.fn()}
                onToggleMute={vi.fn()}
                onContextMenu={vi.fn()}
              />
              <BrowserMenuPopover />
              <CommandPalette />
            </div>
          </PrivateTestWrapper>
        );
        container = rendered.container;
        rerender = rendered.rerender;
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(container.querySelector('[data-omnibox-private-pill="true"]')).not.toBeNull();
      expect(container.querySelector('[data-tab-private="true"]')).not.toBeNull();

      const newWinButtons = screen.getAllByText(translateCached('en', 'private.newWindow'));
      expect(newWinButtons.length).toBeGreaterThanOrEqual(2);
      const newTabButtons = screen.getAllByText(translateCached('en', 'private.newPrivateTab'));
      expect(newTabButtons.length).toBeGreaterThanOrEqual(2);

      // Click CommandPalette's New Private Tab first (stays mounted because setCommandPaletteOpen is a spy),
      // then BrowserMenuPopover's New Private Window (which closes the popover on click).
      await act(async () => {
        fireEvent.click(newTabButtons[1]!);
        await Promise.resolve();
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(createTabSpy).toHaveBeenCalledWith({ isPrivate: true, activate: true });
      });

      await act(async () => {
        fireEvent.click(newWinButtons[0]!);
        await Promise.resolve();
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(newWindowSpy).toHaveBeenCalledWith({ isPrivate: true });
      });

      // Normal tab omits Omnibox private pill and TabItem data-tab-private
      const normalTab = makeTab({ id: 'norm-1', isPrivate: false });
      await act(async () => {
        rerender(
          <PrivateTestWrapper options={{ api, tabs: [normalTab], activeTabId: 'norm-1' }}>
            <div>
              <Omnibox />
              <TabItem
                tab={normalTab}
                isActive={true}
                isInSplit={false}
                variant="horizontal"
                onActivate={vi.fn()}
                onClose={vi.fn()}
                onToggleMute={vi.fn()}
                onContextMenu={vi.fn()}
              />
            </div>
          </PrivateTestWrapper>
        );
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(container.querySelector('[data-omnibox-private-pill="true"]')).toBeNull();
      expect(container.querySelector('[data-tab-private="true"]')).toBeNull();
    });

    it('renders PrivateModeBadge across every chrome bar layout when activeTab is private', async () => {
      const privateTab = makeTab({ id: 'priv-chrome-1', isPrivate: true });

      const layouts: Array<{
        name: string;
        ui: React.ReactElement;
        opts?: HarnessOptions;
        expectAbsent?: boolean;
      }> = [
        { name: 'UnifiedIslandBar', ui: <UnifiedIslandBar /> },
        {
          name: 'Titlebar (classic horizontal)',
          ui: <Titlebar />,
          opts: { settings: { tabLayout: 'horizontal', chromeStyle: 'classic' } },
        },
        {
          name: 'Toolbar (vertical)',
          ui: <Toolbar />,
          opts: { settings: { tabLayout: 'vertical', chromeStyle: 'classic' } },
        },
        {
          name: 'AuraCaptionBar (deduped when VerticalTabBar expanded)',
          ui: <AuraCaptionBar />,
          opts: { verticalTabsCollapsed: false },
          expectAbsent: true,
        },
        {
          name: 'AuraCaptionBar (shown when VerticalTabBar collapsed)',
          ui: <AuraCaptionBar />,
          opts: { verticalTabsCollapsed: true },
        },
        {
          name: 'VerticalTabBar (expanded)',
          ui: <VerticalTabBar />,
          opts: { settings: { tabLayout: 'vertical', chromeStyle: 'spatial' } },
        },
        {
          name: 'VerticalTabBar (collapsed)',
          ui: <VerticalTabBar />,
          opts: {
            settings: { tabLayout: 'vertical', chromeStyle: 'spatial' },
            verticalTabsCollapsed: true,
          },
        },
        { name: 'ZenCommandIsland', ui: <ZenCommandIsland />, opts: { zenMode: true } },
      ];

      for (const layout of layouts) {
        let container!: HTMLElement;
        let unmount!: ReturnType<typeof render>['unmount'];
        await act(async () => {
          const rendered = render(
            <PrivateTestWrapper
              options={{
                tabs: [privateTab],
                activeTabId: privateTab.id,
                ...layout.opts,
              }}
            >
              {layout.ui}
            </PrivateTestWrapper>
          );
          container = rendered.container;
          unmount = rendered.unmount;
          await Promise.resolve();
          await Promise.resolve();
        });
        const badge = container.querySelector('[data-private-mode-badge="true"]');
        if (layout.expectAbsent) {
          expect(badge, `${layout.name} should dedupe PrivateModeBadge`).toBeNull();
        } else {
          expect(badge, `${layout.name} should render PrivateModeBadge`).not.toBeNull();
        }
        await act(async () => {
          unmount();
          await Promise.resolve();
        });
      }
    });
  });
});
