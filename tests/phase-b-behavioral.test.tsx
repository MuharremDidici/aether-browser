// @vitest-environment happy-dom
import React, { useState } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { BrowserSettings, Tab } from '@shared/types';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { compileBoostCss, DEFAULT_BOOST_CONFIG, sanitizeBoostCustomCss } from '../src/renderer/src/services/boostUtils';
import { registerNativeClipboardBridge } from '../src/renderer/src/utils/clipboard';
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
  WindowStateContext,
} from '../src/renderer/src/store/contexts';
import type { ActivePopover } from '../src/renderer/src/store/types';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { ShortcutsSection } from '../src/renderer/src/components/settings/ShortcutsSection';
import { ErrorPage } from '../src/renderer/src/components/pages/ErrorPage';
import { PasswordPopover } from '../src/renderer/src/components/popovers/PasswordPopover';
import { VaultEntryCard } from '../src/renderer/src/components/vault/VaultEntryCard';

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

interface HarnessOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  activePopover?: ActivePopover;
  omniboxDropdownOpen?: boolean;
  autofillState?: NonNullable<React.ContextType<typeof AutofillOverlayContext>>['autofillState'];
  passwordPrompt?: NonNullable<React.ContextType<typeof AutofillOverlayContext>>['passwordPrompt'];
}

function PhaseBWrapper({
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
  const [activePopover, setActivePopover] = useState<ActivePopover>(options.activePopover ?? 'none');
  const [omniboxDropdownOpen, setOmniboxDropdownOpen] = useState<boolean>(
    options.omniboxDropdownOpen ?? false
  );
  const [passwordPrompt, setPasswordPrompt] = useState(options.passwordPrompt ?? null);
  const [autofillState, setAutofillState] = useState(options.autofillState ?? null);

  const tabs = options.tabs ?? [makeTab()];
  const activeTabId = options.activeTabId !== undefined ? options.activeTabId : (tabs[0]?.id ?? null);
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? null;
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
    hasOverlay: activePopover !== 'none',
    closeAllOverlays: vi.fn(),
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
                          omniboxDropdownOpen,
                          setOmniboxDropdownOpen,
                          omniboxFocusTrigger: 0,
                          focusOmnibox: vi.fn(),
                        }}
                      >
                        <AutofillOverlayContext.Provider
                          value={{
                            passwordPrompt,
                            setPasswordPrompt,
                            autofillState,
                            setAutofillState,
                            lastScreenshot: null,
                            setLastScreenshot: vi.fn(),
                          }}
                        >
                          <OverlayCoreContext.Provider value={overlayCoreValue}>
                            <OverlayContext.Provider
                              value={{
                                ...overlayCoreValue,
                                lastScreenshot: null,
                                setLastScreenshot: vi.fn(),
                                passwordPrompt,
                                setPasswordPrompt,
                                autofillState,
                                setAutofillState,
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
}

describe('Phase B Behavioral Tests (Wave 1 Critical & High Fixes)', () => {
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
    registerNativeClipboardBridge(null);
    vi.restoreAllMocks();
  });

  it('1. TabItem: separates audible/mute and close buttons cleanly and uses semantic light/dark private tokens', () => {
    const onActivate = vi.fn();
    const onClose = vi.fn();
    const onToggleMute = vi.fn();
    const privateAudibleTab = makeTab({
      id: 'tab-priv-audio',
      title: 'Private Stream',
      isPrivate: true,
      isAudible: true,
      isMuted: false,
    });

    const { container } = render(
      <PhaseBWrapper options={{ tabs: [privateAudibleTab], activeTabId: privateAudibleTab.id }}>
        <TabItem
          tab={privateAudibleTab}
          isActive={true}
          isInSplit={false}
          variant="horizontal"
          onActivate={onActivate}
          onClose={onClose}
          onToggleMute={onToggleMute}
          onContextMenu={vi.fn()}
        />
      </PhaseBWrapper>
    );

    const tabEl = container.querySelector('[data-tab-private="true"]') as HTMLElement;
    expect(tabEl).not.toBeNull();
    expect(tabEl.className).toContain('border-status-private-border');
    expect(tabEl.className).toContain('--aether-private-bg-active');

    const muteBtn = screen.getByRole('button', { name: translateCached('en', 'tabs.muteTab') });
    const closeBtn = screen.getByRole('button', {
      name: `${translateCached('en', 'tabs.closeTab')}: Private Stream`,
    });
    expect(muteBtn).not.toBe(closeBtn);
    expect(muteBtn.contains(closeBtn)).toBe(false);
    expect(closeBtn.contains(muteBtn)).toBe(false);

    fireEvent.click(muteBtn);
    expect(onToggleMute).toHaveBeenCalledWith('tab-priv-audio');
    expect(onClose).not.toHaveBeenCalled();
    expect(onActivate).not.toHaveBeenCalled();

    fireEvent.click(closeBtn);
    expect(onClose).toHaveBeenCalledWith('tab-priv-audio');
    expect(onActivate).not.toHaveBeenCalled();
  });

  it('2. Omnibox: suppresses Enter navigation during IME composition, enforces dir="ltr", and keeps suggestions stable', async () => {
    const api = createPreviewFallbackAPI();
    const navSpy = vi.spyOn(api.tabs, 'navigate').mockResolvedValue();
    const suggestSpy = vi.spyOn(api.omnibox, 'suggest').mockResolvedValue([
      {
        type: 'search',
        title: 'Remote Suggestion',
        subtitle: 'Search',
        url: 'https://duckduckgo.com/?q=hello',
        score: 50,
      },
    ]);

    const tab = makeTab({ id: 'tab-omni', url: 'https://example.com' });
    const { container } = render(
      <PhaseBWrapper options={{ api, tabs: [tab], activeTabId: tab.id }}>
        <Omnibox />
      </PhaseBWrapper>
    );

    const input = screen.getByRole('combobox') as HTMLInputElement;
    expect(input.getAttribute('dir')).toBe('ltr');
    expect(container.querySelector('[dir="ltr"]')).not.toBeNull();

    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: 'hello world' } });

    // KeyDown during IME composition (keyCode 229 / isComposing) must NOT navigate
    fireEvent.compositionStart(input);
    fireEvent.keyDown(input, { key: 'Enter', keyCode: 229, isComposing: true });
    expect(navSpy).not.toHaveBeenCalled();

    // Ending composition and pressing Enter navigates cleanly
    fireEvent.compositionEnd(input);
    await waitFor(() => expect(suggestSpy).toHaveBeenCalled());
    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(navSpy).toHaveBeenCalled());
  });

  it('3. boostUtils: blocks image-set() and data:image/svg+xml vectors while preserving safe raster data URIs', () => {
    const sanitized = sanitizeBoostCustomCss(`
      .evil-svg { background-image: url("data:image/svg+xml,<svg onload=alert(1)></svg>"); }
      .evil-imgset { background-image: image-set("https://tracker.invalid/px.png" 1x, "data:image/svg+xml,<svg/>" 2x); }
      .evil-webkit { background-image: -webkit-image-set(url("javascript:alert(1)") 1x); }
      .safe-png { background-image: image-set("data:image/png;base64,iVBORw0KGgo=" 1x); }
    `);

    expect(sanitized).not.toContain('data:image/svg+xml');
    expect(sanitized).not.toContain('tracker.invalid');
    expect(sanitized).not.toContain('javascript:');
    expect(sanitized).toContain('data:image/png;base64,iVBORw0KGgo=');

    const compiled = compileBoostCss({
      ...DEFAULT_BOOST_CONFIG,
      customCss: '.x { background: image-set("data:image/svg+xml,<svg/>" 1x); }',
    });
    expect(compiled).not.toContain('data:image/svg+xml');
  });

  it('4. ShortcutsSection: surfaces conflict when resetting an overridden shortcut to an occupied combo and splits Ctrl+= badges', () => {
    const api = createPreviewFallbackAPI();
    const updateSpy = vi.spyOn(api.settings, 'update');

    // Override tab.new to 'Ctrl+Shift+Z', tab.close to 'Ctrl+T', and view.zoomIn to 'Ctrl++'
    render(
      <PhaseBWrapper
        options={{
          api,
          settings: {
            shortcutOverrides: {
              'tab.new': 'Ctrl+Shift+Z',
              'tab.close': 'Ctrl+T',
              'view.zoomIn': 'Ctrl++',
            },
          },
        }}
      >
        <ShortcutsSection />
      </PhaseBWrapper>
    );

    // Zoom In ('Ctrl++') renders distinct Ctrl and + kbd badges via splitShortcutCombo
    const kbds = Array.from(document.querySelectorAll('kbd')).map((el) => el.textContent);
    expect(kbds).toContain('Ctrl');
    expect(kbds).toContain('+');

    // Resetting tab.new back to 'Ctrl+T' conflicts with tab.close -> conflict alert appears, no save
    const resetNewTabBtn = screen.getByRole('button', {
      name: `${translateCached('en', 'settings.shortcutReset')}: ${translateCached('en', 'settings.scNewTab')}`,
    });
    fireEvent.click(resetNewTabBtn);
    expect(updateSpy).not.toHaveBeenCalled();
    expect(screen.getByRole('alert').textContent).toContain('Ctrl+T');
  });

  it('5. ErrorPage: targets explicit Split View tabId (resolvedTabId) instead of activeTabId', async () => {
    const api = createPreviewFallbackAPI();
    const navSpy = vi.spyOn(api.tabs, 'navigate').mockResolvedValue();
    const leftTab = makeTab({ id: 'tab-left', url: 'https://left.example' });
    const rightErrorTab = makeTab({
      id: 'tab-right',
      url: 'aether://error?kind=offline&url=https%3A%2F%2Fright.example%2Fpage',
    });

    render(
      <PhaseBWrapper
        options={{
          api,
          tabs: [leftTab, rightErrorTab],
          activeTabId: 'tab-left',
        }}
      >
        <ErrorPage tabId="tab-right" url={rightErrorTab.url} />
      </PhaseBWrapper>
    );

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'error.retry') }));
    await waitFor(() => {
      expect(navSpy).toHaveBeenCalledWith('tab-right', 'https://right.example/page');
    });
    expect(navSpy).not.toHaveBeenCalledWith('tab-left', expect.anything());
  });

  it('6. PasswordPopover: routes quick-generated passwords and TOTP codes through native sensitive clipboard bridge', async () => {
    const api = createPreviewFallbackAPI();
    const writeSensitive = vi.fn(async () => true);
    const clearIfMatches = vi.fn(async () => true);
    registerNativeClipboardBridge({ writeSensitive, clearIfMatches });

    vi.spyOn(api.vault, 'generatePassword').mockResolvedValue('S3cure-P@ss-2026!');
    vi.spyOn(api.vault, 'getTotp').mockResolvedValue({
      code: '492817',
      period: 30,
      remainingSecs: 22,
    });

    const { unmount } = render(
      <PhaseBWrapper
        options={{
          api,
          activePopover: 'password',
          autofillState: {
            tabId: 'tab-1',
            origin: 'https://example.com',
            hasForm: true,
            initialized: true,
            locked: false,
            showPicker: true,
            entries: [
              {
                id: 'entry-1',
                title: 'Example Account',
                origin: 'https://example.com',
                username: 'ada@example.com',
                hasTotp: true,
                createdAt: 1000,
                updatedAt: 2000,
              },
            ],
          },
        }}
      >
        <PasswordPopover />
      </PhaseBWrapper>
    );

    fireEvent.click(
      screen.getByRole('button', { name: `${translateCached('en', 'vault.copy2fa')}: ada@example.com` })
    );
    await waitFor(() => {
      expect(writeSensitive).toHaveBeenCalledWith('492817');
    });

    unmount();

    render(
      <PhaseBWrapper
        options={{
          api,
          activePopover: 'password',
          autofillState: {
            tabId: 'tab-1',
            origin: 'https://new-site.example',
            hasForm: true,
            initialized: true,
            locked: false,
            showPicker: false,
            entries: [],
          },
        }}
      >
        <PasswordPopover />
      </PhaseBWrapper>
    );

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.generate') }));
    await waitFor(() => {
      expect(writeSensitive).toHaveBeenCalledWith('S3cure-P@ss-2026!');
    });
  });

  it('7. VaultEntryCard: renders live TOTP countdown ring, formatted digits, and updates remaining seconds cleanly', async () => {
    const entry: VaultEntrySummary = {
      id: 'v-totp-1',
      title: 'GitHub',
      origin: 'https://github.com',
      username: 'ada@example.com',
      hasTotp: true,
      createdAt: 1000,
      updatedAt: 2000,
    };
    const totp: TotpCode = { code: '123456', period: 30, remainingSecs: 18 };
    const onCopyTotp = vi.fn(async () => true);

    const { rerender } = render(
      <PhaseBWrapper>
        <VaultEntryCard
          entry={entry}
          totp={totp}
          totpRemainingSecs={18}
          confirmingDelete={false}
          onCopyUsername={vi.fn()}
          onCopyPassword={vi.fn()}
          onCopyTotp={onCopyTotp}
          onEdit={vi.fn()}
          onToggleReveal={vi.fn()}
          onRequestDelete={vi.fn()}
          onConfirmDelete={vi.fn()}
          onCancelDelete={vi.fn()}
        />
      </PhaseBWrapper>
    );

    expect(screen.getByText('123 456')).toBeTruthy();
    expect(screen.getByText('18')).toBeTruthy();

    rerender(
      <PhaseBWrapper>
        <VaultEntryCard
          entry={entry}
          totp={totp}
          totpRemainingSecs={4}
          confirmingDelete={false}
          onCopyUsername={vi.fn()}
          onCopyPassword={vi.fn()}
          onCopyTotp={onCopyTotp}
          onEdit={vi.fn()}
          onToggleReveal={vi.fn()}
          onRequestDelete={vi.fn()}
          onConfirmDelete={vi.fn()}
          onCancelDelete={vi.fn()}
        />
      </PhaseBWrapper>
    );

    expect(screen.getByText('4')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.totpCopy') }));
    await waitFor(() => {
      expect(onCopyTotp).toHaveBeenCalledWith('123456');
    });
  });
});
