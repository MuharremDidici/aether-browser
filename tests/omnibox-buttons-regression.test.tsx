// @vitest-environment happy-dom
import React, { useRef } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { Bookmark, BrowserSettings, Tab } from '../src/shared/types';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { OverlayCutoutSync } from '../src/renderer/src/shell/OverlayCutoutSync';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { I18nProvider } from '../src/renderer/src/i18n';
import { loadLocale, resetLocaleCache } from '../src/renderer/src/i18n/localeCache';
import {
  ApiContext,
  AutofillOverlayContext,
  BookmarksContext,
  BoostsContext,
  CutoutVersionContext,
  OmniboxOverlayContext,
  OverlayCoreContext,
  SettingsCoreContext,
  ShieldStatsContext,
  SiteSecurityContext,
  TabsCoreContext,
  ToastActionsContext,
  TranslateStatesContext,
} from '../src/renderer/src/store/contexts';
import { DEFAULT_SHIELD_STATS } from '../src/renderer/src/store/useBrowserStore';
import type { ActivePopover } from '../src/renderer/src/store/types';

function makeYoutubeTab(): Tab {
  return {
    id: 'tab-yt',
    url: 'https://www.youtube.com/',
    title: 'YouTube',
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
    memoryKB: 64_000,
    cpuPercent: 0.5,
    lastActiveAt: 1_700_000_000_000,
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 15,
  };
}

function renderOmniboxHarness(opts?: {
  captionInline?: boolean;
  bookmarksAddImpl?: (payload: { title: string; url: string; favicon?: string; folder?: string }) => Promise<Bookmark>;
}) {
  const base = createPreviewFallbackAPI();
  const addBookmarkSpy = vi.fn(
    opts?.bookmarksAddImpl ??
      (async (payload) => ({
        id: 'bm-new',
        title: payload.title,
        url: payload.url,
        favicon: payload.favicon ?? '',
        folder: payload.folder ?? 'Bookmarks Bar',
        createdAt: Date.now(),
      }))
  );
  const api = {
    ...base,
    bookmarks: {
      ...base.bookmarks,
      add: addBookmarkSpy,
    },
  };
  const setActivePopoverSpy = vi.fn<(p: ActivePopover) => void>();
  const tab = makeYoutubeTab();
  const settings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    language: 'en',
    onboardingCompleted: true,
  };

  const Wrapper: React.FC = () => {
    const [activePopover, setActivePopoverState] = React.useState<ActivePopover>('none');
    const [omniboxDropdownOpen, setOmniboxDropdownOpen] = React.useState(false);
    const [bookmarks, setBookmarks] = React.useState<Bookmark[]>([]);
    const setActivePopover = React.useCallback((next: ActivePopover) => {
      setActivePopoverSpy(next);
      setActivePopoverState(next);
    }, []);
    const refreshBookmarks = React.useCallback(async () => {
      setBookmarks([
        {
          id: 'bm-new',
          title: 'YouTube',
          url: 'https://www.youtube.com/',
          favicon: '',
          folder: 'Bookmarks Bar',
          createdAt: 1,
        },
      ]);
    }, []);
    const noop = () => {};
    const asyncNoop = async () => {};

    return (
      <div id="aether-floating-layer">
        <ApiContext.Provider value={api}>
          <SettingsCoreContext.Provider
            value={{
              settings,
              accentId: 'cobalt',
              setAccentId: noop,
              customAccentHex: '#2563eb',
              setCustomAccentHex: noop,
              hydrated: true,
            }}
          >
            <I18nProvider>
              <BoostsContext.Provider
                value={{
                  boosts: {},
                  updateSiteBoost: asyncNoop,
                  resetSiteBoost: asyncNoop,
                }}
              >
                <TabsCoreContext.Provider
                  value={{
                    ready: true,
                    tabs: [tab],
                    workspaceTabs: [tab],
                    activeTab: tab,
                    activeTabId: tab.id,
                    tabGroups: [],
                    workspaces: DEFAULT_WORKSPACES,
                    activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
                    activeWorkspace: DEFAULT_WORKSPACES[0]!,
                    splitView: {
                      enabled: false,
                      leftTabId: null,
                      rightTabId: null,
                      ratio: 0.5,
                      activePane: 'left',
                    },
                    uncleanShutdown: false,
                    dismissCrashBanner: noop,
                    openInternalPage: asyncNoop,
                    toggleReaderMode: asyncNoop,
                    closeTabsToRight: async () => 0,
                  }}
                >
                  <SiteSecurityContext.Provider
                    value={{
                      activeSiteSecurity: {
                        url: 'https://www.youtube.com/',
                        origin: 'https://www.youtube.com',
                        state: 'secure',
                        isHttps: true,
                        isWhitelisted: false,
                        blockedOnPage: 15,
                        permissions: [],
                        mixedContent: false,
                      },
                      refreshSiteSecurity: asyncNoop,
                    }}
                  >
                    <BookmarksContext.Provider value={{ bookmarks, refreshBookmarks }}>
                      <TranslateStatesContext.Provider value={{ translateStates: {} }}>
                        <ShieldStatsContext.Provider
                          value={{ shieldStats: DEFAULT_SHIELD_STATS, recentBlocked: [] }}
                        >
                          <AutofillOverlayContext.Provider
                            value={{
                              autofillState: null,
                              setAutofillState: noop,
                              passwordPrompt: null,
                              setPasswordPrompt: noop,
                              lastScreenshot: null,
                              setLastScreenshot: noop,
                            }}
                          >
                            <ToastActionsContext.Provider
                              value={{ showToast: noop, dismissToast: noop }}
                            >
                              <OverlayCoreContext.Provider
                                value={{
                                  sidebarPanel: 'none',
                                  setSidebarPanel: noop,
                                  toggleSidebarPanel: noop,
                                  verticalTabsCollapsed: false,
                                  setVerticalTabsCollapsed: noop,
                                  glassDrawerOpen: false,
                                  setGlassDrawerOpen: noop,
                                  activePopover,
                                  setActivePopover,
                                  focusOmnibox: noop,
                                  commandPaletteOpen: false,
                                  setCommandPaletteOpen: noop,
                                  findBarOpen: false,
                                  setFindBarOpen: noop,
                                  clearDataModalOpen: false,
                                  setClearDataModalOpen: noop,
                                  zenMode: false,
                                  setZenMode: noop,
                                  visualSwitcherOpen: false,
                                  setVisualSwitcherOpen: noop,
                                  qrModalOpen: false,
                                  setQrModalOpen: noop,
                                  regionCaptureOpen: false,
                                  setRegionCaptureOpen: noop,
                                  readerContent: null,
                                  setReaderContent: noop,
                                  tabContextMenu: null,
                                  setTabContextMenu: noop,
                                  hasOverlay: false,
                                  closeAllOverlays: noop,
                                  registerDismissHandler: () => noop,
                                  invalidateCutouts: noop,
                                }}
                              >
                                <OmniboxOverlayContext.Provider
                                  value={{
                                    omniboxDropdownOpen,
                                    setOmniboxDropdownOpen,
                                    omniboxFocusTrigger: 0,
                                    focusOmnibox: noop,
                                  }}
                                >
                                  <Omnibox captionInline={opts?.captionInline} />
                                </OmniboxOverlayContext.Provider>
                              </OverlayCoreContext.Provider>
                            </ToastActionsContext.Provider>
                          </AutofillOverlayContext.Provider>
                        </ShieldStatsContext.Provider>
                      </TranslateStatesContext.Provider>
                    </BookmarksContext.Provider>
                  </SiteSecurityContext.Provider>
                </TabsCoreContext.Provider>
              </BoostsContext.Provider>
            </I18nProvider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      </div>
    );
  };

  return { ...render(<Wrapper />), addBookmarkSpy, setActivePopoverSpy };
}

describe('Omnibox inline action buttons & focus preservation regressions', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    resetAetherAPICache();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  for (const captionInline of [false, true]) {
    const modeLabel = captionInline ? 'captionInline' : 'standard';

    it(`[${modeLabel}] Clear button clears input on mouseDown and stays focused without reverting`, async () => {
      renderOmniboxHarness({ captionInline });
      const input = screen.getByRole('combobox') as HTMLInputElement;

      await act(async () => {
        fireEvent.focus(input);
      });
      expect(input.value).toBe('https://www.youtube.com/');

      const clearBtn = screen.getByRole('button', { name: 'Clear' });
      await act(async () => {
        const md = fireEvent.mouseDown(clearBtn, { button: 0 });
        expect(md).toBe(false); // preventDefault keeps focus on input
        fireEvent.mouseUp(clearBtn, { button: 0 });
        fireEvent.click(clearBtn);
      });

      expect(input.value).toBe('');
      expect(document.activeElement).toBe(input);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(input.value).toBe('');
    });

    it(`[${modeLabel}] Bookmark button adds bookmark and opens popover even across blur/async add`, async () => {
      let resolveAdd!: (bm: Bookmark) => void;
      const pendingAdd = new Promise<Bookmark>((resolve) => {
        resolveAdd = resolve;
      });
      const { addBookmarkSpy } = renderOmniboxHarness({
        captionInline,
        bookmarksAddImpl: () => pendingAdd,
      });
      const input = screen.getByRole('combobox') as HTMLInputElement;

      await act(async () => {
        fireEvent.focus(input);
      });

      const bookmarkBtn = screen.getByRole('button', { name: /Bookmark Page/i });
      await act(async () => {
        const md = fireEvent.mouseDown(bookmarkBtn, { button: 0 });
        expect(md).toBe(false);
        fireEvent.blur(input, { relatedTarget: bookmarkBtn });
        fireEvent.mouseUp(bookmarkBtn, { button: 0 });
        fireEvent.click(bookmarkBtn);
      });

      expect(addBookmarkSpy).toHaveBeenCalledTimes(1);
      // Even if input loses focus while async add is in flight, captionInline must stay active.
      await act(async () => {
        fireEvent.blur(input, { relatedTarget: document.body });
      });
      expect(screen.getByRole('button', { name: /Bookmark Page/i })).toBeTruthy();

      await act(async () => {
        resolveAdd({
          id: 'bm-new',
          title: 'YouTube',
          url: 'https://www.youtube.com/',
          favicon: '',
          folder: 'Bookmarks Bar',
          createdAt: 1,
        });
        await Promise.resolve();
      });

      await waitFor(() => {
        expect(screen.getByRole('dialog', { name: /Edit Bookmark/i })).toBeTruthy();
      });
    });

    it(`[${modeLabel}] Page Actions, Site Security, and Shield buttons activate cleanly without blur collapse`, async () => {
      const { setActivePopoverSpy } = renderOmniboxHarness({ captionInline });
      const input = screen.getByRole('combobox') as HTMLInputElement;

      await act(async () => {
        fireEvent.focus(input);
      });

      const pageActionsBtn = screen.getByRole('button', { name: /More Tools/i });
      await act(async () => {
        expect(fireEvent.mouseDown(pageActionsBtn, { button: 0 })).toBe(false);
        fireEvent.blur(input, { relatedTarget: pageActionsBtn });
        fireEvent.mouseUp(pageActionsBtn, { button: 0 });
        fireEvent.click(pageActionsBtn);
      });

      const dialog = await screen.findByRole('dialog', { name: /Site Boosts/i });
      expect(dialog).toBeTruthy();
      // Moving focus inside the popover must NOT collapse captionInline or unmount the popover.
      await act(async () => {
        fireEvent.blur(input, { relatedTarget: dialog });
      });
      expect(screen.getByRole('dialog', { name: /Site Boosts/i })).toBeTruthy();

      const lockBtn = screen.getByRole('button', { name: /Site Security/i });
      await act(async () => {
        expect(fireEvent.mouseDown(lockBtn, { button: 0 })).toBe(false);
        fireEvent.click(lockBtn);
      });
      expect(setActivePopoverSpy).toHaveBeenCalledWith('site-info');

      const shieldBtn = screen.getByRole('button', { name: /Aether Shield/i });
      await act(async () => {
        expect(fireEvent.mouseDown(shieldBtn, { button: 0 })).toBe(false);
        fireEvent.click(shieldBtn);
      });
      expect(setActivePopoverSpy).toHaveBeenCalledWith('shield');
    });
  }

  it('OverlayCutoutSync preserves chrome focus while lazy popover UI is active or focus is inside .aether-omnibox', async () => {
    const base = createPreviewFallbackAPI();
    const setOverlayCutouts = vi.fn(async () => {});
    const api = {
      ...base,
      window: {
        ...base.window,
        setOverlayCutouts,
      },
    };
    const noop = () => {};

    const Harness: React.FC<{ hasStaticFloatingUi: boolean }> = ({ hasStaticFloatingUi }) => {
      const ref = useRef<HTMLDivElement>(null);
      const cacheRef = useRef(new WeakMap<HTMLElement, number>());
      return (
        <ApiContext.Provider value={api}>
          <OmniboxOverlayContext.Provider
            value={{
              omniboxDropdownOpen: false,
              setOmniboxDropdownOpen: noop,
              omniboxFocusTrigger: 0,
              focusOmnibox: noop,
            }}
          >
            <CutoutVersionContext.Provider value={{ cutoutCacheVersion: 0, invalidateCutouts: noop }}>
              <div className="aether-omnibox">
                <button type="button" data-testid="omnibox-btn">
                  Action
                </button>
              </div>
              <div ref={ref} />
              <OverlayCutoutSync
                hasVisibleWebTab
                hasBlockingOverlay={false}
                hasStaticFloatingUi={hasStaticFloatingUi}
                fullscreenChromeRevealed={false}
                showBookmarksBar={false}
                sidebarPanel="none"
                verticalTabsCollapsed={false}
                tabLayout="horizontal"
                chromeStyle="island"
                zenMode={false}
                splitViewEnabled={false}
                splitViewRatio={0.5}
                isFullScreen={false}
                viewportRef={ref}
                viewportEl={null}
                overlayRegionRef={ref}
                bookmarksRegionRef={ref}
                toolbarRegionRef={ref}
                verticalRegionRef={ref}
                radiusCacheRef={cacheRef}
              />
            </CutoutVersionContext.Provider>
          </OmniboxOverlayContext.Provider>
        </ApiContext.Provider>
      );
    };

    const { rerender } = render(<Harness hasStaticFloatingUi={false} />);
    await act(async () => {
      await new Promise((r) => window.requestAnimationFrame(() => window.requestAnimationFrame(r)));
    });
    const expectedMeta = expect.objectContaining({
      devicePixelRatio: expect.any(Number),
      viewportWidth: expect.any(Number),
      viewportHeight: expect.any(Number),
    });
    expect(setOverlayCutouts).toHaveBeenCalledWith([], false, false, expectedMeta);

    setOverlayCutouts.mockClear();
    rerender(<Harness hasStaticFloatingUi={true} />);
    await act(async () => {
      await new Promise((r) => window.requestAnimationFrame(() => window.requestAnimationFrame(r)));
    });
    expect(setOverlayCutouts).toHaveBeenCalledWith([], false, true, expectedMeta);

    // Transitioning back to false while focus is on an Omnibox button must emit/keep preserveChromeFocus=true.
    setOverlayCutouts.mockClear();
    const btn = screen.getByTestId('omnibox-btn');
    btn.focus();
    rerender(<Harness hasStaticFloatingUi={false} />);
    await act(async () => {
      await new Promise((r) => window.requestAnimationFrame(() => window.requestAnimationFrame(r)));
    });
    expect(setOverlayCutouts).not.toHaveBeenCalledWith([], false, false, expect.anything());
    expect(setOverlayCutouts).not.toHaveBeenCalledWith([], false, false);
  });
});
