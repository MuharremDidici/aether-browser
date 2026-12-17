// @vitest-environment happy-dom
import React, { useRef, useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_RESOURCE_LIMITER,
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type { Bookmark, BrowserSettings, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { sanitizeBoostCustomCss } from '../src/renderer/src/services/boostUtils';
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
import { useFocusTrap } from '../src/renderer/src/hooks/useFocusTrap';
import { Checkbox } from '../src/renderer/src/components/Checkbox';
import { ShortcutsSection } from '../src/renderer/src/components/settings/ShortcutsSection';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { ErrorPage } from '../src/renderer/src/components/pages/ErrorPage';
import { VaultPage } from '../src/renderer/src/components/pages/VaultPage';
import { EcoPopover } from '../src/renderer/src/components/popovers/EcoPopover';
import { BookmarksPage } from '../src/renderer/src/components/pages/BookmarksPage';
import { SafeMarkdownPreview } from '../src/renderer/src/components/panels/SafeMarkdownPreview';
import {
  DEFAULT_QUICK_DIALS,
  QUICK_DIALS_KEY,
  loadQuickDials,
} from '../src/renderer/src/components/pages/newtab/ntpTypes';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example',
    url: 'https://example.com/page',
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
    workspaceId: 'ws-default',
    ...overrides,
  };
}

interface TestHarnessOptions {
  api?: AetherAPI;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  bookmarks?: Bookmark[];
  activePopover?: ActivePopover;
  omniboxDropdownOpen?: boolean;
}

function TestBrowserWrapper({
  children,
  options = {},
}: {
  children: React.ReactNode;
  options?: TestHarnessOptions;
}) {
  const api = React.useMemo(() => options.api ?? createPreviewFallbackAPI(), [options.api]);
  const [settings, setSettings] = useState<BrowserSettings>(() => ({
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...options.settings,
  }));
  const [accentId, setAccentId] = useState('indigo');
  const [customAccentHex, setCustomAccentHex] = useState('#6366f1');
  const [activePopover, setActivePopover] = useState<ActivePopover>(
    options.activePopover ?? 'none'
  );
  const [omniboxDropdownOpen, setOmniboxDropdownOpen] = useState<boolean>(
    options.omniboxDropdownOpen ?? false
  );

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
                          omniboxDropdownOpen,
                          setOmniboxDropdownOpen,
                          omniboxFocusTrigger: 0,
                          focusOmnibox: vi.fn(),
                        }}
                      >
                        <OverlayCoreContext.Provider value={overlayCoreValue}>
                          <OverlayContext.Provider value={overlayFullValue}>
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
                                      bookmarks: options.bookmarks ?? [],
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
                                                <I18nProvider>
                                                  {/* Expose setSettings implicitly via api.settings.update if needed */}
                                                  {React.useMemo(() => {
                                                    void setSettings;
                                                    return children;
                                                  }, [children])}
                                                </I18nProvider>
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

describe('VER-01: Interactive DOM Behavior Tests (happy-dom)', () => {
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

  it('1. useFocusTrap: Escape fires only inner nested trap and skips [inert] and [aria-hidden="true"] descendants', () => {
    const outerEscape = vi.fn();
    const innerEscape = vi.fn();

    function TrapModal({
      isOpen,
      onEscape,
      children,
    }: {
      isOpen: boolean;
      onEscape: () => void;
      children: React.ReactNode;
    }) {
      const ref = useRef<HTMLDivElement>(null);
      useFocusTrap(isOpen, ref, { onEscape, autoFocus: false });
      return (
        <div ref={ref} data-testid="trap-box">
          {children}
        </div>
      );
    }

    function NestedHarness({ innerOpen }: { innerOpen: boolean }) {
      return (
        <>
          <TrapModal isOpen onEscape={outerEscape}>
            <button type="button" style={{ position: 'fixed' }}>
              OuterBtn
            </button>
          </TrapModal>
          {innerOpen && (
            <TrapModal isOpen onEscape={innerEscape}>
              <button type="button" style={{ position: 'fixed' }}>
                InnerBtn
              </button>
            </TrapModal>
          )}
        </>
      );
    }

    const { rerender, unmount } = render(<NestedHarness innerOpen={false} />);
    rerender(<NestedHarness innerOpen={true} />);

    const escEvent = new KeyboardEvent('keydown', {
      key: 'Escape',
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(escEvent);

    expect(innerEscape).toHaveBeenCalledTimes(1);
    expect(outerEscape).not.toHaveBeenCalled();

    unmount();

    // Now test [inert] and [aria-hidden="true"] skipping on Tab / Shift+Tab
    function InertHarness() {
      const ref = useRef<HTMLDivElement>(null);
      useFocusTrap(true, ref, { autoFocus: false });
      return (
        <div ref={ref}>
          <button type="button" data-testid="first" style={{ position: 'fixed' }}>
            First
          </button>
          <div inert>
            <button type="button" data-testid="inert-btn" style={{ position: 'fixed' }}>
              Inert
            </button>
          </div>
          <div aria-hidden="true">
            <button type="button" data-testid="hidden-btn" style={{ position: 'fixed' }}>
              Hidden
            </button>
          </div>
          <button type="button" data-testid="second" style={{ position: 'fixed' }}>
            Second
          </button>
          <div aria-hidden="true">
            <button type="button" data-testid="trailing-hidden" style={{ position: 'fixed' }}>
              TrailingHidden
            </button>
          </div>
        </div>
      );
    }

    render(<InertHarness />);
    const first = screen.getByTestId('first');
    const second = screen.getByTestId('second');
    const inertBtn = screen.getByTestId('inert-btn');
    const hiddenBtn = screen.getByTestId('hidden-btn');
    const trailingHidden = screen.getByTestId('trailing-hidden');

    first.focus();
    expect(document.activeElement).toBe(first);

    // Shift+Tab from first must wrap directly to second, skipping trailing-hidden/inert/hidden
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true })
    );
    expect(document.activeElement).toBe(second);
    expect(document.activeElement).not.toBe(inertBtn);
    expect(document.activeElement).not.toBe(hiddenBtn);
    expect(document.activeElement).not.toBe(trailingHidden);

    // Tab from second must wrap back to first, skipping trailing-hidden
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })
    );
    expect(document.activeElement).toBe(first);
  });

  it('2. Checkbox: binds aria-labelledby to label text and toggles checked state + callback on click', () => {
    const onChangeSpy = vi.fn();

    function ControlledCheckbox() {
      const [checked, setChecked] = useState(false);
      return (
        <Checkbox
          checked={checked}
          onChange={(next) => {
            setChecked(next);
            onChangeSpy(next);
          }}
          label="Block third-party trackers"
        />
      );
    }

    render(<ControlledCheckbox />);
    const checkbox = screen.getByRole('checkbox');
    const labelledBy = checkbox.getAttribute('aria-labelledby');
    expect(labelledBy).toBeTruthy();
    const labelEl = document.getElementById(labelledBy!);
    expect(labelEl?.textContent).toBe('Block third-party trackers');
    expect(checkbox.getAttribute('aria-checked')).toBe('false');

    fireEvent.click(checkbox);
    expect(onChangeSpy).toHaveBeenCalledWith(true);
    expect(checkbox.getAttribute('aria-checked')).toBe('true');
  });

  it('3. ShortcutsSection: unmodified Tab exits recording mode without calling preventDefault', () => {
    render(
      <TestBrowserWrapper>
        <ShortcutsSection />
      </TestBrowserWrapper>
    );

    const newTabLabel = translateCached('en', 'settings.scNewTab');
    const shortcutBtn = screen.getByRole('button', {
      name: new RegExp(`^${newTabLabel}:`, 'i'),
    });

    fireEvent.click(shortcutBtn);
    const pressKeysText = translateCached('en', 'settings.shortcutPressKeys');
    expect(screen.getByText(pressKeysText)).toBeTruthy();

    const tabEvent = new KeyboardEvent('keydown', {
      key: 'Tab',
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      shortcutBtn.dispatchEvent(tabEvent);
    });

    expect(tabEvent.defaultPrevented).toBe(false);
    expect(screen.queryByText(pressKeysText)).toBeNull();
  });

  it('4. Omnibox: Tab does not hijack focus when no inline autofill and IME composition Enter does not navigate', () => {
    const api = createPreviewFallbackAPI();
    const navigateSpy = vi.spyOn(api.tabs, 'navigate');
    const createSpy = vi.spyOn(api.tabs, 'create');

    render(
      <TestBrowserWrapper
        options={{
          api,
          omniboxDropdownOpen: true,
          tabs: [makeTab({ id: 'tab-1', url: 'https://example.com/page' })],
          bookmarks: [
            {
              id: 'b1',
              title: 'Rust Docs',
              url: 'https://doc.rust-lang.org/',
              folder: 'Bookmarks Bar',
              createdAt: 1,
            },
          ],
        }}
      >
        <Omnibox />
      </TestBrowserWrapper>
    );

    const input = screen.getByRole('combobox') as HTMLInputElement;
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: 'nonmatching query' } });

    const tabEvent = new KeyboardEvent('keydown', {
      key: 'Tab',
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      input.dispatchEvent(tabEvent);
    });
    expect(tabEvent.defaultPrevented).toBe(false);

    const imeEnterEvent = new KeyboardEvent('keydown', {
      key: 'Enter',
      bubbles: true,
      cancelable: true,
    });
    Object.defineProperty(imeEnterEvent, 'isComposing', { value: true });
    act(() => {
      input.dispatchEvent(imeEnterEvent);
    });

    expect(navigateSpy).not.toHaveBeenCalled();
    expect(createSpy).not.toHaveBeenCalled();
  });

  it('5. ErrorPage: cert Proceed Unsafe shows confirmation modal with host before allowCertBypass, Cancel aborts, Confirm calls allowCertBypass', async () => {
    const api = createPreviewFallbackAPI();
    const securityWithBypass = api.security as typeof api.security & {
      allowCertBypass: NonNullable<AetherAPI['security']['allowCertBypass']>;
    };
    const allowCertBypassSpy = vi
      .spyOn(securityWithBypass, 'allowCertBypass')
      .mockResolvedValue({ ok: true });
    const navigateSpy = vi.spyOn(api.tabs, 'navigate').mockResolvedValue(undefined);

    render(
      <TestBrowserWrapper
        options={{
          api,
          tabs: [makeTab({ id: 'tab-1', url: 'aether://error' })],
        }}
      >
        <ErrorPage url="aether://error?kind=cert&url=https%3A%2F%2Funtrusted.example%2Fpath" />
      </TestBrowserWrapper>
    );

    const proceedBtn = screen.getByRole('button', {
      name: translateCached('en', 'error.proceedUnsafe'),
    });
    fireEvent.click(proceedBtn);

    const dialog = screen.getByRole('dialog');
    expect(dialog.textContent).toContain('untrusted.example');
    expect(allowCertBypassSpy).not.toHaveBeenCalled();

    const cancelBtn = screen.getByRole('button', {
      name: translateCached('en', 'common.cancel'),
    });
    fireEvent.click(cancelBtn);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(allowCertBypassSpy).not.toHaveBeenCalled();

    fireEvent.click(proceedBtn);
    const confirmLabel = translateCached('en', 'error.certConfirmAction', {
      host: 'untrusted.example',
    });
    const confirmBtn = screen.getByRole('button', { name: confirmLabel });
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(allowCertBypassSpy).toHaveBeenCalledTimes(1);
    });
    expect(allowCertBypassSpy).toHaveBeenCalledWith('https://untrusted.example/path');
    expect(navigateSpy).toHaveBeenCalledWith('tab-1', 'https://untrusted.example/path');
  });

  it('6. VaultPage: unlocked auto-lock <select> includes option "0" and selects it when vaultAutoLockMinutes === 0', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.vault, 'getStatus').mockResolvedValue({
      initialized: true,
      unlocked: true,
      entryCount: 0,
      usesSafeStorage: false,
      autoLockMinutes: 0,
      failedAttempts: 0,
      lockedUntil: null,
    });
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

    render(
      <TestBrowserWrapper
        options={{
          api,
          settings: { vaultAutoLockMinutes: 0 },
        }}
      >
        <VaultPage />
      </TestBrowserWrapper>
    );

    const settingsMenuBtn = await screen.findByRole('button', {
      name: translateCached('en', 'vault.settingsMenu'),
    });
    fireEvent.click(settingsMenuBtn);

    const select = (await screen.findByLabelText(
      translateCached('en', 'vault.autoLock')
    )) as HTMLSelectElement;

    const optionValues = Array.from(select.options).map((opt) => opt.value);
    expect(optionValues).toContain('0');
    expect(select.value).toBe('0');
  });

  it('7. EcoPopover: Unlimited preset button is inactive when upload-only limit is active (down=0, up=500)', () => {
    render(
      <TestBrowserWrapper
        options={{
          activePopover: 'eco',
          settings: {
            resourceLimiter: {
              ...DEFAULT_RESOURCE_LIMITER,
              networkLimitEnabled: true,
              networkDownloadKbps: 0,
              networkUploadKbps: 500,
            },
          },
        }}
      >
        <EcoPopover />
      </TestBrowserWrapper>
    );

    const unlimitedBtn = screen.getByRole('button', {
      name: translateCached('en', 'limiter.unlimited'),
    });
    expect(unlimitedBtn.getAttribute('aria-pressed')).toBe('false');
    expect(unlimitedBtn.className).not.toContain('bg-accent ');
    expect(unlimitedBtn.className).toContain('bg-chrome-surface');
  });

  it('8. BookmarksPage: creating a custom folder persists to localStorage and survives unmount/remount', () => {
    const firstRender = render(
      <TestBrowserWrapper>
        <BookmarksPage />
      </TestBrowserWrapper>
    );

    const newFolderBtn = screen.getByRole('button', {
      name: translateCached('en', 'bookmarks.folderNew'),
    });
    fireEvent.click(newFolderBtn);

    const folderInput = screen.getByLabelText(
      translateCached('en', 'bookmarks.folderNamePlaceholder')
    ) as HTMLInputElement;
    fireEvent.change(folderInput, { target: { value: 'Research Archive' } });
    fireEvent.submit(folderInput.closest('form')!);

    const stored = JSON.parse(localStorage.getItem('aether.bookmarks.customFolders') ?? '[]');
    expect(stored).toContain('Research Archive');

    firstRender.unmount();

    render(
      <TestBrowserWrapper>
        <BookmarksPage />
      </TestBrowserWrapper>
    );

    expect(screen.getByText('Research Archive')).toBeTruthy();
  });

  it('9. SafeMarkdownPreview: renders balanced Wikipedia links, bare > blockquote lines, and zero executable XSS elements', () => {
    const { container, rerender } = render(
      <SafeMarkdownPreview content="[Rust](https://en.wikipedia.org/wiki/Rust_(programming_language))" />
    );

    const anchor = container.querySelector('a');
    expect(anchor).not.toBeNull();
    expect(anchor?.getAttribute('href')).toBe(
      'https://en.wikipedia.org/wiki/Rust_(programming_language)'
    );
    expect(anchor?.textContent).toBe('Rust');

    rerender(<SafeMarkdownPreview content={'> First line\n>\n> Second line'} />);
    const blockquote = container.querySelector('blockquote');
    expect(blockquote).not.toBeNull();
    const paragraphs = blockquote?.querySelectorAll('p');
    expect(paragraphs?.length).toBe(2);
    expect(paragraphs?.[0]?.textContent).toBe('First line');
    expect(paragraphs?.[1]?.textContent).toBe('Second line');

    rerender(
      <SafeMarkdownPreview
        content={'<script>alert(1)</script><img src=x onerror=alert(1)> [click](javascript:alert(1))'}
      />
    );
    expect(container.querySelectorAll('script, img, iframe, svg, a').length).toBe(0);
  });

  it('10. boostUtils.sanitizeBoostCustomCss & ntpTypes.loadQuickDials neutralize nested XSS/CSS vectors and malformed dials', () => {
    const maliciousCss = [
      '<sty</style>le>body{color:red}</style>',
      '@import url("https://evil.example/payload.css");',
      'div { behavior: url(xss.htc); -moz-binding: url(xss.xml#x); }',
      'p { width: expression(alert(1)); background: url(javascript:alert(1)); }',
    ].join('\n');

    const sanitized = sanitizeBoostCustomCss(maliciousCss);
    expect(sanitized.toLowerCase()).not.toContain('<style');
    expect(sanitized.toLowerCase()).not.toContain('</style');
    expect(sanitized).not.toMatch(/@import/i);
    expect(sanitized).not.toMatch(/behavior\s*:/i);
    expect(sanitized).not.toMatch(/-moz-binding\s*:/i);
    expect(sanitized).not.toMatch(/expression\s*\(/i);
    expect(sanitized).not.toMatch(/javascript\s*:/i);

    localStorage.setItem(
      QUICK_DIALS_KEY,
      JSON.stringify([
        { id: 'bad-js', title: 'Evil', url: 'javascript:alert(1)' },
        { id: 'bad-data', title: 'Data', url: 'data:text/html,<script>alert(1)</script>' },
        { id: 'bad-shape', title: '', url: 'https://valid.example' },
        null,
        { id: 'good-1', title: 'Docs', url: 'https://docs.example.com' },
      ])
    );

    const loaded = loadQuickDials();
    expect(loaded).toHaveLength(1);
    expect(loaded[0]?.id).toBe('good-1');
    expect(loaded[0]?.url).toBe('https://docs.example.com/');

    localStorage.setItem(
      QUICK_DIALS_KEY,
      JSON.stringify([{ id: 'only-bad', title: 'Bad', url: 'javascript:void(0)' }])
    );
    expect(loadQuickDials()).toEqual(DEFAULT_QUICK_DIALS);

    localStorage.setItem(QUICK_DIALS_KEY, '{invalid-json');
    expect(loadQuickDials()).toEqual(DEFAULT_QUICK_DIALS);
  });
});
