// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_NTP_WIDGETS, DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import { DESIGN_TOKENS } from '@shared/generatedTokens';
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  MemoryFact,
  SplitViewState,
  Tab,
  TabFolder,
  TabGroup,
} from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { SUPPORTED_LANGUAGES, TRANSLATIONS } from './helpers/translations';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { ApiContext, BrowserProvider } from '../src/renderer/src/store/useBrowserStore';
import {
  AppUpdateContext,
  AutofillOverlayContext,
  BookmarksContext,
  BoostsContext,
  DEFAULT_APP_UPDATE_STATE,
  DEFAULT_SHIELD_STATS,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  DownloadsContext,
  FocusTimerContext,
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
  TranslateStatesContext,
  TunnelContext,
  VaultAutofillContext,
  WindowStateContext,
} from '../src/renderer/src/store/contexts';
import type { ToastItem } from '../src/renderer/src/store/types';
import { areTabsShallowEqual } from '../src/renderer/src/store/tabSharing';
import { ToggleSwitch } from '../src/renderer/src/components/ToggleSwitch';
import { VaultRecoveryKeyModal } from '../src/renderer/src/components/vault/VaultRecoveryKeyModal';
import { ToastContainer } from '../src/renderer/src/components/ToastContainer';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { AiMemoryDrawer } from '../src/renderer/src/components/panels/ai/AiMemoryDrawer';
import { VerticalFoldersSection } from '../src/renderer/src/components/chrome/vertical-tabs/VerticalFoldersSection';
import {
  buildVerticalUnpinnedEntries,
  computeVisibleUnpinnedIds,
  type VerticalTabRowSharedProps,
} from '../src/renderer/src/components/chrome/vertical-tabs/types';
import { buildHorizontalUnpinnedItems } from '../src/renderer/src/components/chrome/horizontal-tabs/HorizontalTabGroupItems';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { useVerticalTabResize } from '../src/renderer/src/components/chrome/vertical-tabs/useVerticalTabResize';
import { OnboardingModal } from '../src/renderer/src/components/OnboardingModal';
import { ThemeAppearanceSection } from '../src/renderer/src/components/settings/ThemeAppearanceSection';
import { ClearDataModal } from '../src/renderer/src/components/ClearDataModal';
import { FullscreenChromeOverlay } from '../src/renderer/src/shell/FullscreenChromeOverlay';
import { ShellOverlaysLayer } from '../src/renderer/src/shell/ShellOverlaysLayer';
import { SplitViewStage } from '../src/renderer/src/shell/SplitViewStage';

const REPO_ROOT = path.resolve(__dirname, '..');

const routerSpy = vi.fn();
vi.mock('../src/renderer/src/components/pages/InternalPageRouter', () => ({
  InternalPageRouter: ({ url, tabId }: { url: string; tabId?: string }) => {
    routerSpy({ url, tabId });
    return (
      <div
        data-testid={`mock-router-${tabId ?? 'missing'}`}
        data-router-url={url}
        data-router-tab-id={tabId ?? ''}
      />
    );
  },
}));

function makeTab(id: string, url = 'aether://newtab', ws = 'ws-default'): Tab {
  return {
    id,
    title: `Tab ${id}`,
    url,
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
    workspaceId: ws,
    memoryKB: 24000,
    cpuPercent: 0,
    lastActiveAt: 1000,
    zoomFactor: 1,
    pinTier: 'none',
    essentialContainerId: null,
    folderId: null,
    lastTouchedAt: 1000,
  };
}

function makeOverlayValue(overrides: Record<string, unknown> = {}) {
  return {
    activePopover: 'none' as const,
    setActivePopover: vi.fn(),
    sidebarPanel: 'none' as const,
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
    openGlance: vi.fn(),
    closeGlance: vi.fn(),
    glance: { open: false, url: null, title: null, sourceTabId: null, workspaceId: null, loading: false },
    ...overrides,
  };
}

function TestShell({
  children,
  api: customApi,
  toasts = [],
  showToast = vi.fn(),
  dismissToast = vi.fn(),
  overlay = {},
  settings: settingsOverride = {},
  tabs = [makeTab('t1')],
  aiPosture = 'assist' as const,
}: {
  children: React.ReactNode;
  api?: AetherAPI;
  toasts?: ToastItem[];
  showToast?: ReturnType<typeof vi.fn>;
  dismissToast?: ReturnType<typeof vi.fn>;
  overlay?: Record<string, unknown>;
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  aiPosture?: 'pure' | 'assist' | 'pilot';
}) {
  const api = React.useMemo(() => customApi ?? createPreviewFallbackAPI(), [customApi]);
  const settings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    aiPosture,
    ...settingsOverride,
  };
  const splitView: SplitViewState = {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId: 'cobalt',
          setAccentId: vi.fn(),
          customAccentHex: '#3b82f6',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <TabsCoreContext.Provider
          value={{
            ready: true,
            tabs,
            workspaceTabs: tabs,
            activeTabId: tabs[0]?.id ?? null,
            activeTab: tabs[0] ?? null,
            workspaces: DEFAULT_WORKSPACES,
            activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
            activeWorkspace: DEFAULT_WORKSPACES[0]!,
            tabGroups: [],
            splitView,
            uncleanShutdown: false,
            dismissCrashBanner: vi.fn(),
            openInternalPage: vi.fn(async () => {}),
            toggleReaderMode: vi.fn(async () => {}),
            closeTabsToRight: vi.fn(async () => 0),
          }}
        >
          <BookmarksContext.Provider value={{ bookmarks: [], refreshBookmarks: vi.fn(async () => {}) }}>
            <OmniboxOverlayContext.Provider value={{ omniboxDropdownOpen: false, setOmniboxDropdownOpen: vi.fn() } as never}>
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
                <PermissionPromptContext.Provider value={{ currentPrompt: null } as never}>
                  <StatusBarContext.Provider value={{ statusBarText: '' }}>
                    <VaultAutofillContext.Provider value={{ inlineAutofillPrompt: null } as never}>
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
                        <DownloadsContext.Provider value={{ downloads: [], refreshDownloads: vi.fn(async () => {}) } as never}>
                          <FocusTimerContext.Provider value={{ focusTimer: { active: false, phase: 'focus', remainingSecs: 1500, totalSecs: 1500, completedCount: 0 } } as never}>
                            <ShieldStatsContext.Provider value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] } as never}>
                              <WindowStateContext.Provider value={{ windowState: { isMaximized: false, isFullScreen: true, isFocused: true } } as never}>
                                <SiteSecurityContext.Provider
                                  value={{ activeSiteSecurity: null, refreshSiteSecurity: vi.fn(async () => {}) } as never}
                                >
                                  <BoostsContext.Provider
                                    value={{ boosts: {}, updateSiteBoost: vi.fn(async () => {}), resetSiteBoost: vi.fn(async () => {}) }}
                                  >
                                    <TranslateStatesContext.Provider value={{ translateStates: {} } as never}>
                                      <AutofillOverlayContext.Provider value={{ passwordPrompt: null, autofillState: null } as never}>
                                        <OverlayCoreContext.Provider value={makeOverlayValue(overlay) as never}>
                                          <ToastListContext.Provider value={{ toasts }}>
                                            <ToastActionsContext.Provider value={{ showToast, dismissToast }}>
                                              <I18nProvider>{children}</I18nProvider>
                                            </ToastActionsContext.Provider>
                                          </ToastListContext.Provider>
                                        </OverlayCoreContext.Provider>
                                      </AutofillOverlayContext.Provider>
                                    </TranslateStatesContext.Provider>
                                  </BoostsContext.Provider>
                                </SiteSecurityContext.Provider>
                              </WindowStateContext.Provider>
                            </ShieldStatsContext.Provider>
                          </FocusTimerContext.Provider>
                        </DownloadsContext.Provider>
                      </TunnelContext.Provider>
                    </VaultAutofillContext.Provider>
                  </StatusBarContext.Provider>
                </PermissionPromptContext.Provider>
              </AppUpdateContext.Provider>
            </OmniboxOverlayContext.Provider>
          </BookmarksContext.Provider>
        </TabsCoreContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('Wave 4 Remediation Regressions (14 Wave 1-2B fixes)', () => {
  beforeEach(async () => {
    routerSpy.mockClear();
    document.documentElement.dir = 'ltr';
    localStorage.clear();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetLocaleCache();
    document.documentElement.dir = 'ltr';
  });

  it('1. ToggleSwitch checks --aether-switch-track-off / --aether-switch-thumb-off before tonal fallbacks', () => {
    render(<ToggleSwitch checked={false} onChange={() => {}} ariaLabel="SwitchOff" />);
    const btn = screen.getByRole('switch', { name: 'SwitchOff' });
    const thumb = btn.querySelector('span')!;
    expect(btn.className).toContain(
      'bg-[var(--aether-switch-track-off,var(--aether-tonal-surface-highest))]'
    );
    expect(thumb.className).toContain(
      'bg-[var(--aether-switch-thumb-off,var(--aether-tonal-surface-lowest))]'
    );
  });

  it('2. index.css uses low-specificity :where(.btn-ghost):hover:where(:not(:disabled))', () => {
    const css = fs.readFileSync(path.join(REPO_ROOT, 'src/renderer/src/index.css'), 'utf8');
    expect(css).toContain(':where(.btn-ghost):hover:where(:not(:disabled))');
    expect(css).not.toContain('.btn-ghost:hover:not(:disabled)');
  });

  it('3. FullscreenChromeOverlay pins when popover open & ShellOverlaysLayer keeps ToastContainer mounted in F11 fullscreen', async () => {
    const setRevealed = vi.fn();
    let container!: HTMLElement;
    let rerender!: ReturnType<typeof render>['rerender'];
    const webTabs = [makeTab('t1', 'https://example.com')];
    await act(async () => {
      const res = render(
        <TestShell tabs={webTabs}>
          <FullscreenChromeOverlay
            isFullScreen
            chromeRevealed
            setChromeRevealed={setRevealed}
            useVerticalAura
            useIslandHeader={false}
            pinned
          />
        </TestShell>
      );
      container = res.container;
      rerender = res.rerender;
      await Promise.resolve();
    });
    const chrome = container.querySelector('[data-fullscreen-chrome="true"]')!;
    fireEvent.mouseLeave(chrome);
    expect(setRevealed).not.toHaveBeenCalled();

    await act(async () => {
      rerender(
        <TestShell tabs={webTabs}>
          <FullscreenChromeOverlay
            isFullScreen
            chromeRevealed
            setChromeRevealed={setRevealed}
            useVerticalAura
            useIslandHeader={false}
            pinned={false}
          />
        </TestShell>
      );
      await Promise.resolve();
    });
    fireEvent.mouseLeave(container.querySelector('[data-fullscreen-chrome="true"]')!);
    expect(setRevealed).toHaveBeenCalledWith(false);

    // UX-01: ShellOverlaysLayer keeps ToastContainer mounted even during F11 fullscreen when chrome is hidden
    const overlayRef = React.createRef<HTMLDivElement>();
    const viewportRef = React.createRef<HTMLDivElement>();
    const toast: ToastItem = { id: 1, message: 'Hello fullscreen', tone: 'info' };
    let rerenderLayer!: ReturnType<typeof render>['rerender'];
    await act(async () => {
      const mounted = render(
        <TestShell toasts={[toast]}>
          <ShellOverlaysLayer
            overlayRegionRef={overlayRef}
            viewportRef={viewportRef}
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
        </TestShell>
      );
      rerenderLayer = mounted.rerender;
      await Promise.resolve();
    });
    expect(screen.getByText('Hello fullscreen')).toBeTruthy();

    await act(async () => {
      rerenderLayer(
        <TestShell toasts={[toast]}>
          <ShellOverlaysLayer
            overlayRegionRef={overlayRef}
            viewportRef={viewportRef}
            isFullScreen
            fullscreenChromeRevealed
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
        </TestShell>
      );
      await Promise.resolve();
    });
    expect(screen.getByText('Hello fullscreen')).toBeTruthy();
  });

  it('4. VaultRecoveryKeyModal keeps confirm disabled on Copy alone until Download or Acknowledge (UX-03)', async () => {
    const onConfirm = vi.fn();
    const { unmount } = render(
      <TestShell>
        <VaultRecoveryKeyModal open recoveryKey="AETHER-REC-1234-5678" onConfirm={onConfirm} />
      </TestShell>
    );
    const confirmBtn = screen.getByRole('button', {
      name: translateCached('en', 'vault.recoveryKeyConfirmed'),
    }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);

    // Acknowledge enables confirm
    fireEvent.click(screen.getByRole('checkbox'));
    expect(confirmBtn.disabled).toBe(false);
    fireEvent.click(confirmBtn);
    expect(onConfirm).toHaveBeenCalledTimes(1);
    unmount();

    // Download enables confirm
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    URL.createObjectURL = vi.fn(() => 'blob:mock-recovery');
    URL.revokeObjectURL = vi.fn();
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    try {
      const dl = render(
        <TestShell>
          <VaultRecoveryKeyModal open recoveryKey="AETHER-REC-DL" onConfirm={vi.fn()} />
        </TestShell>
      );
      const dlConfirm = screen.getByRole('button', {
        name: translateCached('en', 'vault.recoveryKeyConfirmed'),
      }) as HTMLButtonElement;
      expect(dlConfirm.disabled).toBe(true);
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'vault.recoveryKeyDownload') })
      );
      expect(dlConfirm.disabled).toBe(false);
      dl.unmount();
    } finally {
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
    }

    // UX-03: Copy alone must NOT enable confirm (clipboard warning + confirm hint shown)
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    render(
      <TestShell>
        <VaultRecoveryKeyModal open recoveryKey="AETHER-REC-COPY" onConfirm={vi.fn()} />
      </TestShell>
    );
    const copyConfirm = screen.getByRole('button', {
      name: translateCached('en', 'vault.recoveryKeyConfirmed'),
    }) as HTMLButtonElement;
    expect(copyConfirm.disabled).toBe(true);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.copy') }));
    });
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('AETHER-REC-COPY'));
    expect(copyConfirm.disabled).toBe(true);
    expect(
      screen.getByText(translateCached('en', 'vault.recoveryKeyClipboardWarning'))
    ).toBeTruthy();
    expect(
      screen.getByText(translateCached('en', 'vault.recoveryKeyConfirmHint'))
    ).toBeTruthy();
  });

  it('5. ToastContainer keeps empty aria-live polite & assertive regions permanently mounted', () => {
    render(
      <TestShell toasts={[]}>
        <ToastContainer />
      </TestShell>
    );
    const polite = screen.getByRole('status');
    const assertive = screen.getByRole('alert');
    expect(polite.getAttribute('aria-live')).toBe('polite');
    expect(polite.childElementCount).toBe(0);
    expect(assertive.getAttribute('aria-live')).toBe('assertive');
    expect(assertive.childElementCount).toBe(0);
  });

  it('6. CommandPalette lets Tab/Shift+Tab traverse naturally without hijacking filter selection (UX-19)', async () => {
    render(
      <TestShell overlay={{ commandPaletteOpen: true }} aiPosture="assist">
        <CommandPalette />
      </TestShell>
    );
    const input = screen.getByRole('combobox');
    const getSelectedTabLabel = () =>
      screen
        .getAllByRole('tab')
        .find((tab) => tab.getAttribute('aria-selected') === 'true')?.textContent;

    expect(getSelectedTabLabel()).toBe(translateCached('en', 'palette.filterAll'));

    await act(async () => {
      fireEvent.keyDown(input, { key: 'Tab', shiftKey: true });
    });
    expect(getSelectedTabLabel()).toBe(translateCached('en', 'palette.filterAll'));

    await act(async () => {
      fireEvent.keyDown(input, { key: 'Tab', shiftKey: false });
    });
    expect(getSelectedTabLabel()).toBe(translateCached('en', 'palette.filterAll'));

    await act(async () => {
      fireEvent.click(
        screen.getByRole('tab', { name: translateCached('en', 'palette.filterActions') })
      );
    });
    expect(getSelectedTabLabel()).toBe(translateCached('en', 'palette.filterActions'));
  });

  it('7. AiMemoryDrawer requires 2-step inline delete confirm and Escape clears confirm before closing drawer', () => {
    const onDelete = vi.fn();
    const onClose = vi.fn();
    const memories: MemoryFact[] = [
      {
        id: 'mem-1',
        key: 'lang',
        value: 'Rust',
        sourceOrigin: null,
        tags: ['code'],
        userVerified: true,
        createdAtUnix: 100,
        updatedAtUnix: 100,
      },
    ];
    render(
      <AiMemoryDrawer
        memories={memories}
        loadingMemories={false}
        onClose={onClose}
        onDeleteMemory={onDelete}
        t={(k) => translateCached('en', k)}
      />
    );

    const deleteTrigger = screen.getByRole('button', {
      name: `${translateCached('en', 'pilot.memoryDelete')}: lang`,
    });
    fireEvent.click(deleteTrigger);
    expect(onDelete).not.toHaveBeenCalled();

    const confirmBtn = screen.getByRole('button', { name: translateCached('en', 'common.delete') });
    // First Escape dismisses confirmation state only — drawer stays open
    fireEvent.keyDown(confirmBtn, { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: translateCached('en', 'common.delete') })).toBeNull();

    // Re-trigger delete and confirm -> calls onDeleteMemory
    fireEvent.click(
      screen.getByRole('button', { name: `${translateCached('en', 'pilot.memoryDelete')}: lang` })
    );
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.delete') }));
    expect(onDelete).toHaveBeenCalledWith('mem-1');

    // Second Escape with no active confirm closes the drawer
    const closeBtn = screen.getByRole('button', { name: translateCached('en', 'common.close') });
    fireEvent.keyDown(closeBtn, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('8. VerticalFoldersSection renders real liveItems count (never maxItems) and 2-step delete confirm', async () => {
    const api = createPreviewFallbackAPI();
    const deleteSpy = vi.spyOn(api.folders!, 'delete');
    const shared: VerticalTabRowSharedProps = {
      activeTabId: 't1',
      activeWorkspaceId: 'ws-default',
      selectedTabIds: new Set<string>(),
      verticalTabsCollapsed: false,
      isUnifiedStrip: false,
      isDragging: false,
      dragTabId: null,
      dropTarget: null,
      onTabClick: vi.fn(),
      onTabClose: vi.fn(),
      onTabMuteToggle: vi.fn(),
      onTabContextMenu: vi.fn(),
      onTabPointerDown: vi.fn(),
      onStartRename: vi.fn(),
      t: (k: string) => translateCached('en', k),
    } as unknown as VerticalTabRowSharedProps;

    const liveFolder: TabFolder = {
      id: 'fld-live-1',
      name: 'Release Feed',
      workspaceId: 'ws-default',
      parentFolderId: null,
      color: 'teal',
      collapsed: false,
      order: 0,
      liveConfig: {
        sourceType: 'rss',
        feedUrl: 'https://feeds.example.org/rss.xml',
        pollIntervalSecs: 300,
        lastPolledAt: 1000,
        maxItems: 10,
        enabled: true,
      },
      liveItems: [
        { id: 'li-1', folderId: 'fld-live-1', title: 'Unread Item', url: 'https://example.org/1', publishedAt: 1000, unread: true },
        { id: 'li-2', folderId: 'fld-live-1', title: 'Read Item', url: 'https://example.org/2', publishedAt: 900, unread: false },
      ],
    };

    const { container, rerender } = render(
      <TestShell api={api}>
        <VerticalFoldersSection
          nestedAndLiveFoldersEnabled
          folderTree={[{ folder: liveFolder, depth: 0, visualDepth: 0, children: [] }]}
          workspaceFoldersCount={1}
          filteredTabs={[]}
          activeWorkspace={DEFAULT_WORKSPACES[0]!}
          activeWorkspaceId="ws-default"
          isNarrowWidth={false}
          shared={shared}
        />
      </TestShell>
    );

    // 1 unread item -> badge is "1", NEVER fake maxItems "10"
    expect(container.querySelector('[data-folder-badge="live"]')?.textContent).toBe('1');

    // 0 liveItems -> badge omitted (NEVER fake maxItems "10")
    rerender(
      <TestShell api={api}>
        <VerticalFoldersSection
          nestedAndLiveFoldersEnabled
          folderTree={[{ folder: { ...liveFolder, liveItems: [] }, depth: 0, visualDepth: 0, children: [] }]}
          workspaceFoldersCount={1}
          filteredTabs={[]}
          activeWorkspace={DEFAULT_WORKSPACES[0]!}
          activeWorkspaceId="ws-default"
          isNarrowWidth={false}
          shared={shared}
        />
      </TestShell>
    );
    expect(container.querySelector('[data-folder-badge]')).toBeNull();

    // 2-step delete confirm
    fireEvent.click(screen.getByRole('button', { name: `${translateCached('en', 'common.delete')} Release Feed` }));
    expect(deleteSpy).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.delete') }));
    });
    expect(deleteSpy).toHaveBeenCalledWith('fld-live-1');
  });

  it('9. SplitViewStage passes tabId to InternalPageRouter with data-split-pane indices 0..3', () => {
    const api = createPreviewFallbackAPI();
    const setActivePaneSpy = vi.spyOn(api.splitView, 'setActivePane');
    const tabs = [0, 1, 2, 3].map((i) => makeTab(`p-${i}`, `aether://bookmarks?p=${i}`));
    const splitView: SplitViewState = {
      enabled: true,
      layout: 'grid-4',
      leftTabId: tabs[0]!.id,
      rightTabId: tabs[1]!.id,
      activePane: 'left',
      activePaneIndex: 0,
      ratio: 0.5,
      crossRatio: 0.5,
    };
    const vpRef = React.createRef<HTMLDivElement>();
    const { container } = render(
      <TestShell api={api} tabs={tabs}>
        <SplitViewStage
          edgeToEdge={false}
          useFramedCanvas
          isPrivateMode={false}
          isFullScreen={false}
          isSplitActive
          splitView={splitView}
          splitPaneSlots={tabs.map((tab, paneIndex) => ({ paneIndex, tab }))}
          activeTab={tabs[0]!}
          leftSplitTab={tabs[0]!}
          rightSplitTab={tabs[1]!}
          showInternalPage={false}
          readerContent={null}
          viewportRef={vpRef}
          bindViewportRef={() => {}}
        />
      </TestShell>
    );

    for (const idx of [0, 1, 2, 3]) {
      const pane = container.querySelector(`[data-split-pane="${idx}"]`);
      expect(pane).toBeTruthy();
      expect(pane?.getAttribute('data-pane-tab-id')).toBe(`p-${idx}`);
      const routerNode = screen.getByTestId(`mock-router-p-${idx}`);
      expect(routerNode.getAttribute('data-router-tab-id')).toBe(`p-${idx}`);
    }

    fireEvent.mouseDown(container.querySelector('[data-split-pane="2"]')!);
    expect(setActivePaneSpy).toHaveBeenCalledWith(2);
  });

  it('10. areTabsShallowEqual detects changes to pinTier, essentialContainerId, folderId, and lastTouchedAt', () => {
    const base = makeTab('t-eq');
    expect(areTabsShallowEqual(base, { ...base })).toBe(true);
    expect(areTabsShallowEqual(base, { ...base, pinTier: 'essential' })).toBe(false);
    expect(areTabsShallowEqual(base, { ...base, essentialContainerId: 'ess-1' })).toBe(false);
    expect(areTabsShallowEqual(base, { ...base, folderId: 'fld-9' })).toBe(false);
    expect(areTabsShallowEqual(base, { ...base, lastTouchedAt: 9999 })).toBe(false);
  });

  it('11. OnboardingModal 0-count import error avoids green checkmark and allows Retry', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.importer, 'detect').mockResolvedValue([
      {
        id: 'chrome',
        name: 'Chrome',
        profilePath: 'C:\\Users\\Demo\\Chrome\\Default',
        hasBookmarks: true,
        hasHistory: false,
        hasPasswords: false,
        bookmarkCountEstimate: 12,
        historyCountEstimate: 0,
      },
    ]);
    const runSpy = vi
      .spyOn(api.importer, 'run')
      .mockResolvedValueOnce({
        browserId: 'chrome',
        bookmarksImported: 0,
        historyImported: 0,
        passwordsImported: 0,
        skippedDuplicates: 0,
        errors: ['Database locked'],
      })
      .mockResolvedValueOnce({
        browserId: 'chrome',
        bookmarksImported: 5,
        historyImported: 0,
        passwordsImported: 0,
        skippedDuplicates: 0,
        errors: [],
      });

    render(
      <TestShell api={api}>
        <OnboardingModal isOpen />
      </TestShell>
    );

    // Advance 0 -> 1 -> 2 (Import step)
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'onboarding.next') }));
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'onboarding.next') }));
    const importBtn = await screen.findByRole('button', {
      name: translateCached('en', 'onboarding.importNow'),
    });

    await act(async () => {
      fireEvent.click(importBtn);
    });
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(screen.getByRole('alert').textContent).toContain('Database locked');
    // Must NOT show completed checkmark badge on 0-count error
    expect(screen.queryByText(translateCached('en', 'onboarding.importDone', { count: 0 }))).toBeNull();

    // Retry button must be available and succeed on retry
    const retryBtn = screen.getByRole('button', {
      name: translateCached('en', 'onboarding.importRetry'),
    });
    await act(async () => {
      fireEvent.click(retryBtn);
    });
    expect(runSpy).toHaveBeenCalledTimes(2);
    expect(
      await screen.findByText(translateCached('en', 'onboarding.importDone', { count: 5 }))
    ).toBeTruthy();
  });

  it('12. ClearDataModal toasts clearData.doneToast and never panic.doneToast', async () => {
    const api = createPreviewFallbackAPI();
    const clearSpy = vi.spyOn(api.security, 'clearBrowsingData').mockResolvedValue({ ok: true } as never);
    const showToast = vi.fn();
    render(
      <TestShell api={api} overlay={{ clearDataModalOpen: true }} showToast={showToast}>
        <ClearDataModal />
      </TestShell>
    );

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'settings.clearDataBtn') }));
    });
    expect(clearSpy).toHaveBeenCalledTimes(1);
    const expected = translateCached('en', 'clearData.doneToast');
    const forbidden = translateCached('en', 'panic.doneToast');
    expect(expected).not.toBe(forbidden);
    expect(showToast).toHaveBeenCalledWith(expected, 'success');
    expect(showToast).not.toHaveBeenCalledWith(forbidden, expect.anything());
  });

  it('13. useVerticalTabResize inverts pointer delta in RTL mode', () => {
    const origRaf = window.requestAnimationFrame;
    const origCancelRaf = window.cancelAnimationFrame;
    window.requestAnimationFrame = (cb: FrameRequestCallback) => {
      cb(0);
      return 1;
    };
    window.cancelAnimationFrame = () => {};
    try {
      const ResizeHarness = () => {
        const { widthPx, handleResizePointerDown } = useVerticalTabResize({
          verticalTabsCollapsed: false,
          onResizeCommitted: () => {},
        });
        return (
          <div
            data-testid="resizer"
            data-width={widthPx}
            onPointerDown={handleResizePointerDown}
          />
        );
      };

      document.documentElement.dir = 'rtl';
      const { rerender } = render(<ResizeHarness />);
      const el = screen.getByTestId('resizer');
      const startW = Number(el.getAttribute('data-width'));

      fireEvent.pointerDown(el, { button: 0, clientX: 300, pointerId: 1 });
      fireEvent.pointerMove(window, { clientX: 250, pointerId: 1 });
      // 60fps drag mutates --aether-rail-width directly without per-frame React state re-renders
      expect(document.documentElement.style.getPropertyValue('--aether-rail-width')).toBe(
        `${startW + 50}px`
      );
      expect(Number(el.getAttribute('data-width'))).toBe(startW);
      fireEvent.pointerUp(window, { clientX: 250, pointerId: 1 });
      expect(Number(el.getAttribute('data-width'))).toBe(startW + 50);

      // Verify LTR direction goes opposite way
      document.documentElement.dir = 'ltr';
      rerender(<ResizeHarness />);
      const afterRtlW = Number(el.getAttribute('data-width'));
      fireEvent.pointerDown(el, { button: 0, clientX: 300, pointerId: 2 });
      fireEvent.pointerMove(window, { clientX: 250, pointerId: 2 });
      expect(document.documentElement.style.getPropertyValue('--aether-rail-width')).toBe(
        `${afterRtlW - 50}px`
      );
      fireEvent.pointerUp(window, { clientX: 250, pointerId: 2 });
      expect(Number(el.getAttribute('data-width'))).toBe(afterRtlW - 50);
    } finally {
      window.requestAnimationFrame = origRaf;
      window.cancelAnimationFrame = origCancelRaf;
    }
  });

  it('14. all 8 locales exclude all 11 pruned dead i18n keys', () => {
    const prunedKeys = [
      'shell.quickSwitch',
      'newtab.modeSearch',
      'newtab.modeAi',
      'newtab.modeCommands',
      'newtab.modeTabs',
      'newtab.recentlyClosed',
      'newtab.openTabsCount',
      'controlCenter.layoutTopGlass',
      'controlCenter.glassDrawer',
      'controlCenter.toggleTheme',
      'shell.viewModeAria',
    ];
    const locales = SUPPORTED_LANGUAGES.map((l) => l.code);
    expect(locales).toEqual(['tr', 'en', 'de', 'fr', 'es', 'ar', 'he', 'fa']);

    for (const loc of locales) {
      const dict = TRANSLATIONS[loc];
      for (const deadKey of prunedKeys) {
        expect(deadKey in dict, `locale ${loc} must not contain pruned key ${deadKey}`).toBe(false);
      }
    }
  });

  it('15. UI-01: all 11 themes pass WCAG 1.4.11 (>= 3.0) for switchTrackOff across 6 surfaces and switchThumbOff/switchTrackOff', () => {
    const srgbToLinear = (channel: number): number => {
      const s = channel / 255;
      return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    };
    const relativeLuminance = (hex: string): number => {
      const clean = hex.trim().replace(/^#/, '');
      expect(clean).toMatch(/^[0-9a-f]{6}$/i);
      const r = parseInt(clean.slice(0, 2), 16);
      const g = parseInt(clean.slice(2, 4), 16);
      const b = parseInt(clean.slice(4, 6), 16);
      return 0.2126 * srgbToLinear(r) + 0.7152 * srgbToLinear(g) + 0.0722 * srgbToLinear(b);
    };
    const contrastRatio = (a: string, b: string): number => {
      const l1 = relativeLuminance(a);
      const l2 = relativeLuminance(b);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    };

    const surfaces = [
      'bg',
      'surface',
      'tonalTile',
      'elevated',
      'tonalSurfaceHigh',
      'tonalSurfaceHighest',
    ] as const;

    const themeEntries = Object.entries(DESIGN_TOKENS.themes);
    expect(themeEntries).toHaveLength(11);

    for (const [themeName, tokens] of themeEntries) {
      for (const surfaceKey of surfaces) {
        const ratio = contrastRatio(tokens.switchTrackOff, tokens[surfaceKey]);
        expect(
          ratio,
          `${themeName}: switchTrackOff (${tokens.switchTrackOff}) vs ${surfaceKey} (${tokens[surfaceKey]}) = ${ratio.toFixed(2)}:1`
        ).toBeGreaterThanOrEqual(3.0);
      }
      const thumbRatio = contrastRatio(tokens.switchThumbOff, tokens.switchTrackOff);
      expect(
        thumbRatio,
        `${themeName}: switchThumbOff (${tokens.switchThumbOff}) vs switchTrackOff (${tokens.switchTrackOff}) = ${thumbRatio.toFixed(2)}:1`
      ).toBeGreaterThanOrEqual(3.0);
    }
  });

  it('16. UI-04: ThemeAppearanceSection flushes pending debounced studioPalette update on unmount', async () => {
    const api = createPreviewFallbackAPI();
    const updateSpy = vi.spyOn(api.settings, 'update').mockResolvedValue(DEFAULT_SETTINGS);
    const onUpdateNtpWidgets = vi.fn(async () => {});

    const { unmount } = render(
      <TestShell api={api}>
        <ThemeAppearanceSection
          ntpWidgets={DEFAULT_NTP_WIDGETS}
          onUpdateNtpWidgets={onUpdateNtpWidgets}
        />
      </TestShell>
    );

    const hueSlider = screen.getByRole('slider', {
      name: translateCached('en', 'studio.hue'),
    });

    vi.useFakeTimers();
    try {
      fireEvent.change(hueSlider, { target: { value: '210' } });
      expect(updateSpy).not.toHaveBeenCalled();

      unmount();
      expect(updateSpy).toHaveBeenCalledTimes(1);
      expect(updateSpy).toHaveBeenCalledWith({
        studioPalette: expect.objectContaining({
          customOklch: true,
          hue: 210,
        }),
      });

      // Advancing past the debounce interval must not double-flush.
      vi.advanceTimersByTime(300);
      expect(updateSpy).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('17. UI-17: OnboardingModal shows role="alert" error banner and Retry when importer.detect() rejects', async () => {
    const api = createPreviewFallbackAPI();
    const detectSpy = vi
      .spyOn(api.importer, 'detect')
      .mockRejectedValueOnce(new Error('Profile scan failed'))
      .mockResolvedValueOnce([
        {
          id: 'firefox',
          name: 'Firefox',
          profilePath: 'C:\\Users\\Demo\\Firefox\\default',
          hasBookmarks: true,
          hasHistory: false,
          hasPasswords: false,
          bookmarkCountEstimate: 8,
          historyCountEstimate: 0,
        },
      ]);

    render(
      <TestShell api={api}>
        <OnboardingModal isOpen />
      </TestShell>
    );

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'onboarding.next') }));
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'onboarding.next') }));

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain(translateCached('en', 'common.actionFailed'));
    expect(screen.queryByText(translateCached('en', 'importer.noneFound'))).toBeNull();
    expect(detectSpy).toHaveBeenCalledTimes(1);

    const retryBtn = screen.getByRole('button', {
      name: translateCached('en', 'onboarding.importRetry'),
    });
    await act(async () => {
      fireEvent.click(retryBtn);
    });

    expect(detectSpy).toHaveBeenCalledTimes(2);
    expect(await screen.findByText('Firefox')).toBeTruthy();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('18. AuraCaptionBar reserves minmax(max-content,1fr) for WindowControls and hides pill labels until 2xl', async () => {
    const api = createPreviewFallbackAPI();
    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <TunnelContext.Provider
              value={{
                tunnelStatus: {
                  mode: 'doh',
                  state: 'connected',
                  message: '',
                  torBootstrapPercent: 0,
                },
              } as never}
            >
              <I18nProvider>
                <AuraCaptionBar />
              </I18nProvider>
            </TunnelContext.Provider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    const header = document.querySelector('header')!;
    expect(header.className).toContain(
      'grid-cols-[minmax(max-content,1fr)_minmax(140px,560px)_minmax(max-content,1fr)]'
    );
    expect(header.className).toContain('pe-0');

    const controlCenterBtn = document.querySelector('[data-control-center-anchor="caption"]')!;
    const controlCenterLabel = Array.from(controlCenterBtn.querySelectorAll('span')).find((el) =>
      el.textContent?.includes(translateCached('en', 'controlCenter.title'))
    );
    expect(controlCenterLabel?.className).toContain('hidden 2xl:inline');
    expect(controlCenterBtn.parentElement?.className).toContain('gap-1');

    const tunnelBtn = screen.getByRole('button', {
      name: new RegExp(translateCached('en', 'tunnel.title')),
    });
    const tunnelLabel = Array.from(tunnelBtn.querySelectorAll('span')).find((el) =>
      el.className.includes('2xl:inline')
    );
    expect(tunnelLabel?.className).toContain('hidden 2xl:inline');
    expect(tunnelLabel?.className).toContain('font-sans');
  });

  it('19. buildVerticalUnpinnedEntries coalesces fragmented tab groups at first occurrence', () => {
    const groups: TabGroup[] = [
      { id: 'test', name: 'Test', color: 'indigo', collapsed: false, workspaceId: 'ws-default' },
      { id: 'debenem', name: 'debenem', color: 'emerald', collapsed: false, workspaceId: 'ws-default' },
    ];
    const groupMap = new Map(groups.map((g) => [g.id, g]));
    const tabA = { ...makeTab('A', 'https://a.example'), groupId: 'test' };
    const tabB = { ...makeTab('B', 'https://b.example'), groupId: 'debenem' };
    const tabC = { ...makeTab('C', 'https://c.example'), groupId: 'test' };
    const tabD = { ...makeTab('D', 'https://d.example'), groupId: null };

    const entries = buildVerticalUnpinnedEntries([tabA, tabB, tabC, tabD], groupMap, '', false, []);
    const groupEntries = entries.filter((e) => e.kind === 'group');
    expect(groupEntries).toHaveLength(2);
    expect(groupEntries[0]).toMatchObject({
      kind: 'group',
      key: 'v-grp-test',
      totalCount: 2,
      collapsed: false,
    });
    if (groupEntries[0]?.kind === 'group') {
      expect(groupEntries[0].tabs.map((t) => t.id)).toEqual(['A', 'C']);
      expect(groupEntries[0].previewTabs?.map((t) => t.id)).toEqual(['A', 'C']);
    }
    expect(groupEntries[1]).toMatchObject({
      kind: 'group',
      key: 'v-grp-debenem',
      totalCount: 1,
      collapsed: false,
    });
    if (groupEntries[1]?.kind === 'group') {
      expect(groupEntries[1].tabs.map((t) => t.id)).toEqual(['B']);
    }
    expect(entries[2]).toMatchObject({ kind: 'single', key: 'D' });
    expect(computeVisibleUnpinnedIds(entries, 'A', {}, false)).toEqual(['A', 'C', 'B', 'D']);

    const collapsedMap = new Map<string, TabGroup>([
      ['test', { ...groups[0]!, collapsed: true }],
      ['debenem', groups[1]!],
    ]);
    const collapsedEntries = buildVerticalUnpinnedEntries(
      [tabA, tabB, tabC, tabD],
      collapsedMap,
      '',
      false,
      []
    );
    const collapsedGroups = collapsedEntries.filter((e) => e.kind === 'group');
    expect(collapsedGroups).toHaveLength(2);
    expect(collapsedGroups[0]).toMatchObject({ kind: 'group', totalCount: 2, collapsed: true });
    expect(computeVisibleUnpinnedIds(collapsedEntries, 'B', {}, false)).toEqual(['B', 'D']);
  });

  it('20. buildHorizontalUnpinnedItems coalesces fragmented tab groups into a single header per group', () => {
    const api = createPreviewFallbackAPI();
    const groups: TabGroup[] = [
      { id: 'test', name: 'Test', color: 'indigo', collapsed: false, workspaceId: 'ws-default' },
      { id: 'debenem', name: 'debenem', color: 'emerald', collapsed: false, workspaceId: 'ws-default' },
    ];
    const groupMap = new Map(groups.map((g) => [g.id, g]));
    const tabA = { ...makeTab('A', 'https://a.example'), groupId: 'test' };
    const tabB = { ...makeTab('B', 'https://b.example'), groupId: 'debenem' };
    const tabC = { ...makeTab('C', 'https://c.example'), groupId: 'test' };

    const items = buildHorizontalUnpinnedItems({
      api,
      capsule: false,
      ecoReducedMotion: true,
      unpinnedTabs: [tabA, tabB, tabC],
      visibleUnpinnedIds: ['A', 'C', 'B'],
      groupMap,
      activeTabId: 'A',
      focusableTabId: 'A',
      selectedSet: new Set<string>(),
      splitView: {
        enabled: false,
        leftTabId: null,
        rightTabId: null,
        activePane: 'left',
        ratio: 0.5,
      },
      autoTabIslands: false,
      ungroupedDomains: [],
      collapsedIslands: {},
      toggleIslandCollapsed: vi.fn(),
      ungroupIslandDomain: vi.fn(),
      workspaceColorHex: '#2563eb',
      workspaceColorById: new Map<string, string>(),
      isUnifiedStrip: false,
      onActivate: vi.fn(),
      onMultiSelect: vi.fn(),
      onClose: vi.fn(),
      onToggleMute: vi.fn(),
      onContextMenu: vi.fn(),
      setTabContextMenu: vi.fn(),
      setGroupContextMenu: vi.fn(),
      dragState: null,
      onPointerDownTab: vi.fn(),
      onHoverStart: vi.fn(),
      onHoverEnd: vi.fn(),
      t: (k) => translateCached('en', k),
    });

    const { container } = render(
      <TestShell api={api} tabs={[tabA, tabB, tabC]}>
        <div>{items}</div>
      </TestShell>
    );

    const headers = Array.from(container.querySelectorAll('button[aria-expanded]'));
    expect(headers.map((el) => el.getAttribute('title'))).toEqual(['Test (2)', 'debenem (1)']);
    expect(
      Array.from(container.querySelectorAll('[data-tab-id]')).map((el) =>
        el.getAttribute('data-tab-id')
      )
    ).toEqual(['A', 'C', 'B']);
    expect(headers[0]?.querySelector('.font-mono')).toBeNull();
  });

  it('21. TabItem suppresses redundant inner active accent pip inside expanded group cards and index.css refines active group pill', () => {
    const tab = { ...makeTab('grp-active', 'https://example.com'), groupId: 'test' };
    const sharedProps = {
      tab,
      isActive: true,
      isInSplit: false,
      variant: 'vertical' as const,
      groupColorHex: '#3b82f6',
      onActivate: vi.fn(),
      onClose: vi.fn(),
      onToggleMute: vi.fn(),
      onContextMenu: vi.fn(),
    };

    const { container, rerender } = render(
      <TestShell tabs={[tab]}>
        <TabItem {...sharedProps} inGroupContainer={true} collapsed={false} />
      </TestShell>
    );
    expect(
      container.querySelector('[data-tab-id="grp-active"] > span.rounded-full.w-\\[3px\\]')
    ).toBeNull();

    rerender(
      <TestShell tabs={[tab]}>
        <TabItem {...sharedProps} inGroupContainer={true} collapsed={true} />
      </TestShell>
    );
    expect(
      container.querySelector('[data-tab-id="grp-active"] > span.rounded-full.w-\\[3px\\]')
    ).toBeTruthy();

    rerender(
      <TestShell tabs={[tab]}>
        <TabItem {...sharedProps} inGroupContainer={false} collapsed={false} />
      </TestShell>
    );
    expect(
      container.querySelector('[data-tab-id="grp-active"] > span.rounded-full.w-\\[3px\\]')
    ).toBeTruthy();

    rerender(
      <TestShell tabs={[tab]}>
        <TabItem {...sharedProps} inGroupContainer={true} collapsed={false} isInSplit={true} />
      </TestShell>
    );
    expect(
      container.querySelector('[data-tab-id="grp-active"] > span.rounded-full.w-\\[3px\\]')
    ).toBeTruthy();

    const css = fs.readFileSync(path.join(REPO_ROOT, 'src/renderer/src/index.css'), 'utf8');
    expect(css).toContain('.aether-group-card .aether-tab-row-active:not(.aether-tab-row-private)');
    expect(css).toContain('--aether-tab-fade-bg: var(--aether-tonal-tile)');
  });
});
