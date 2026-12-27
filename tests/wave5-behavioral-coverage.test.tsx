// @vitest-environment happy-dom
import React, { useRef } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import { type AetherAPI } from '@shared/ipc';
import type { BrowserSettings, ReaderModeContent, Tab, WindowState } from '@shared/types';
import { App } from '../src/renderer/src/App';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  AutofillOverlayContext,
  DEFAULT_SHIELD_STATS,
  OverlayCoreContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/useBrowserStore';
import type {
  AutofillOverlayContextValue,
  OverlayCoreContextValue,
  SettingsCoreContextValue,
  TabsCoreContextValue,
} from '../src/renderer/src/store/types';
import {
  getTabDragTransformStyle,
  useTabDrag,
} from '../src/renderer/src/hooks/useTabDrag';
import { useWindowDragHandle } from '../src/renderer/src/hooks/useWindowDragHandle';
import { ReaderOverlay, parseSafeReaderBlocks } from '../src/renderer/src/components/ReaderOverlay';
import { RegionCaptureOverlay } from '../src/renderer/src/components/RegionCaptureOverlay';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com',
    title: 'Example',
    favicon: '',
    isLoading: false,
    canGoBack: true,
    canGoForward: true,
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

function makeOverlayCore(overrides: Partial<OverlayCoreContextValue> = {}): OverlayCoreContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    glassDrawerOpen: false,
    setGlassDrawerOpen: vi.fn(),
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
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    ...overrides,
  };
}

function makeTabsCore(tabs: Tab[] = [makeTab()]): TabsCoreContextValue {
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
    activeWorkspace: DEFAULT_WORKSPACES[0]!,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
    },
    uncleanShutdown: false,
    dismissCrashBanner: vi.fn(),
    closeTabsToRight: vi.fn(async () => 0),
    openInternalPage: vi.fn(async () => {}),
    toggleReaderMode: vi.fn(async () => {}),
  };
}

function makeSettingsCore(overrides: Partial<BrowserSettings> = {}): SettingsCoreContextValue {
  return {
    settings: { ...DEFAULT_SETTINGS, language: 'en', ...overrides },
    accentId: 'indigo',
    setAccentId: vi.fn(),
    customAccentHex: '',
    setCustomAccentHex: vi.fn(),
    hydrated: true,
  };
}

function makeRect(left: number, top: number, width: number, height: number): DOMRect {
  return {
    x: left,
    y: top,
    left,
    top,
    width,
    height,
    right: left + width,
    bottom: top + height,
    toJSON: () => ({}),
  } as DOMRect;
}

describe('Wave 5 Behavioral DOM Coverage', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetAetherAPICache();
    resetLocaleCache();
  });

  describe('useTabDrag reordering and cancellation', () => {
    const TabDragHarness: React.FC<{
      tabs: Tab[];
      onReorder: (fromId: string, toId: string, placeAfter: boolean) => void;
      onDetachToWindow: (tabId: string, pos: { screenX: number; screenY: number }) => void;
      onStartWindowDrag: (tabId?: string) => void;
    }> = ({ tabs, onReorder, onDetachToWindow, onStartWindowDrag }) => {
      const stripRef = useRef<HTMLDivElement>(null);
      const { dragState, handleTabPointerDown } = useTabDrag({
        orientation: 'horizontal',
        stripRef,
        totalWindowTabCount: tabs.length,
        onReorder,
        onDetachToWindow,
        onStartWindowDrag,
      });
      const orderedIds = tabs.map((t) => t.id);

      return (
        <div
          ref={(el) => {
            stripRef.current = el;
            if (el) {
              el.getBoundingClientRect = () => makeRect(0, 0, 400, 40);
            }
          }}
          data-testid="tab-strip"
          data-dragging-id={dragState?.tabId ?? ''}
        >
          {tabs.map((tab, idx) => (
            <div
              key={tab.id}
              data-tab-id={tab.id}
              data-tab-pinned={String(tab.isPinned)}
              style={getTabDragTransformStyle(
                dragState,
                tab.id,
                tab.isPinned,
                'horizontal',
                orderedIds
              )}
              ref={(el) => {
                if (el) {
                  const left = idx * 122;
                  el.getBoundingClientRect = () => makeRect(left, 0, 120, 36);
                }
              }}
              onPointerDown={(e) => handleTabPointerDown(e, tab)}
            >
              {tab.title}
            </div>
          ))}
        </div>
      );
    };

    it('reorders tabs after pointer drag past threshold and resets transforms on pointerUp', async () => {
      const tabs = [
        makeTab({ id: 't1', title: 'One' }),
        makeTab({ id: 't2', title: 'Two' }),
        makeTab({ id: 't3', title: 'Three' }),
      ];
      const onReorder = vi.fn();
      const onDetach = vi.fn();
      const onWinDrag = vi.fn();

      const { container } = render(
        <TabDragHarness
          tabs={tabs}
          onReorder={onReorder}
          onDetachToWindow={onDetach}
          onStartWindowDrag={onWinDrag}
        />
      );

      const strip = screen.getByTestId('tab-strip');
      const tab1 = container.querySelector('[data-tab-id="t1"]') as HTMLElement;
      const tab2 = container.querySelector('[data-tab-id="t2"]') as HTMLElement;

      fireEvent.pointerDown(tab1, { button: 0, buttons: 1, clientX: 40, clientY: 18, pointerId: 1 });
      await act(async () => {
        fireEvent.pointerMove(window, { buttons: 1, clientX: 320, clientY: 18, pointerId: 1 });
        await new Promise((r) => setTimeout(r, 30));
      });

      expect(strip.getAttribute('data-dragging-id')).toBe('t1');
      expect(tab1.style.transform).toContain('translate3d(');
      expect(tab2.style.transform).toContain('translate3d(-');

      await act(async () => {
        fireEvent.pointerUp(window, {
          button: 0,
          buttons: 0,
          clientX: 320,
          clientY: 18,
          screenX: 320,
          screenY: 18,
          pointerId: 1,
        });
      });

      expect(onReorder).toHaveBeenCalledTimes(1);
      expect(onReorder).toHaveBeenCalledWith('t1', 't3', true);
      expect(onDetach).not.toHaveBeenCalled();
      expect(strip.getAttribute('data-dragging-id')).toBe('');
    });

    it('cancels active drag cleanly on Escape or pointercancel without reordering', async () => {
      const tabs = [
        makeTab({ id: 't1', title: 'One' }),
        makeTab({ id: 't2', title: 'Two' }),
      ];
      const onReorder = vi.fn();
      const onDetach = vi.fn();
      const onWinDrag = vi.fn();

      const { container } = render(
        <TabDragHarness
          tabs={tabs}
          onReorder={onReorder}
          onDetachToWindow={onDetach}
          onStartWindowDrag={onWinDrag}
        />
      );

      const strip = screen.getByTestId('tab-strip');
      const tab1 = container.querySelector('[data-tab-id="t1"]') as HTMLElement;

      // Cancel via Escape
      fireEvent.pointerDown(tab1, { button: 0, buttons: 1, clientX: 30, clientY: 18, pointerId: 1 });
      await act(async () => {
        fireEvent.pointerMove(window, { buttons: 1, clientX: 160, clientY: 18, pointerId: 1 });
        await new Promise((r) => setTimeout(r, 30));
      });
      expect(strip.getAttribute('data-dragging-id')).toBe('t1');

      act(() => {
        fireEvent.keyDown(window, { key: 'Escape' });
      });
      expect(strip.getAttribute('data-dragging-id')).toBe('');
      expect(onReorder).not.toHaveBeenCalled();

      // Cancel via pointercancel
      fireEvent.pointerDown(tab1, { button: 0, buttons: 1, clientX: 30, clientY: 18, pointerId: 2 });
      await act(async () => {
        fireEvent.pointerMove(window, { buttons: 1, clientX: 160, clientY: 18, pointerId: 2 });
        await new Promise((r) => setTimeout(r, 30));
      });
      expect(strip.getAttribute('data-dragging-id')).toBe('t1');

      act(() => {
        fireEvent.pointerCancel(window, { pointerId: 2 });
      });
      expect(strip.getAttribute('data-dragging-id')).toBe('');
      expect(onReorder).not.toHaveBeenCalled();
      expect(onDetach).not.toHaveBeenCalled();
    });
  });

  describe('ReaderOverlay extraction and TTS read-aloud', () => {
    it('extracts direct <td> and <div> text safely and strips unsafe scripts/javascript links', () => {
      const blocks = parseSafeReaderBlocks(
        '<div>Lead div summary <a href="javascript:alert(1)">Bad</a> and <a href="https://aether.dev">Good</a><script>evil()</script><table><tr><td>Cell Alpha</td><td>Cell Beta</td></tr></table></div>',
        ''
      );
      const texts = blocks.map((b) => b.plainText);
      expect(texts).toContain('Lead div summary Bad and Good');
      expect(texts).toContain('Cell Alpha');
      expect(texts).toContain('Cell Beta');
      expect(texts.join(' ')).not.toContain('evil()');
      const leadBlock = blocks.find((b) => b.plainText.includes('Lead div summary'));
      expect(leadBlock && 'nodes' in leadBlock ? leadBlock.nodes : []).toEqual([
        { kind: 'text', text: 'Lead div summary ' },
        { kind: 'text', text: 'Bad' },
        { kind: 'text', text: ' and ' },
        { kind: 'link', href: 'https://aether.dev', children: [{ kind: 'text', text: 'Good' }] },
      ]);
    });

    it('plays, pauses, resumes, cycles rate, and stops Web Speech API TTS inside ReaderOverlay', () => {
      const spoken: Array<{ text: string; rate: number; onend?: (() => void) | null }> = [];
      class MockUtterance {
        text: string;
        rate = 1;
        onend: (() => void) | null = null;
        onerror: (() => void) | null = null;
        constructor(text: string) {
          this.text = text;
        }
      }
      const mockSynth = {
        speak: vi.fn((u: MockUtterance) => {
          spoken.push(u);
        }),
        pause: vi.fn(),
        resume: vi.fn(),
        cancel: vi.fn(),
      };
      Object.defineProperty(globalThis, 'SpeechSynthesisUtterance', {
        configurable: true,
        value: MockUtterance,
      });
      Object.defineProperty(window, 'speechSynthesis', {
        configurable: true,
        value: mockSynth,
      });

      const readerContent: ReaderModeContent = {
        tabId: 'tab-reader',
        url: 'https://aether.dev/article',
        title: 'Aether Reader Title',
        byline: 'Staff',
        siteName: 'Aether',
        contentHtml: '<div>First div block<table><tr><td>Cell One</td></tr></table></div>',
        textContent: '',
        wordCount: 5,
        readingTimeMinutes: 1,
      };

      const setReaderContent = vi.fn();
      render(
        <ApiContext.Provider value={createPreviewFallbackAPI()}>
          <SettingsCoreContext.Provider value={makeSettingsCore()}>
            <OverlayCoreContext.Provider
              value={makeOverlayCore({ readerContent, setReaderContent })}
            >
              <ToastActionsContext.Provider
                value={{ showToast: vi.fn(), dismissToast: vi.fn() }}
              >
                <I18nProvider>
                  <ReaderOverlay />
                </I18nProvider>
              </ToastActionsContext.Provider>
            </OverlayCoreContext.Provider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      );

      expect(screen.getByText('First div block')).toBeTruthy();
      expect(screen.getByText('Cell One')).toBeTruthy();

      // Play
      fireEvent.click(screen.getByRole('button', { name: en['media.play'] }));
      expect(mockSynth.speak).toHaveBeenCalledTimes(1);
      expect(spoken[0]!.text).toBe('Aether Reader Title');
      expect(spoken[0]!.rate).toBe(1);

      // Advance to next queued block
      act(() => {
        spoken[0]!.onend?.();
      });
      expect(mockSynth.speak).toHaveBeenCalledTimes(2);
      expect(spoken[1]!.text).toBe('First div block');

      // Pause & Resume
      fireEvent.click(screen.getByRole('button', { name: en['media.pause'] }));
      expect(mockSynth.pause).toHaveBeenCalledTimes(1);

      fireEvent.click(screen.getByRole('button', { name: en['media.play'] }));
      expect(mockSynth.resume).toHaveBeenCalledTimes(1);

      // Cycle rate while playing -> re-speaks current index at 1.25x
      fireEvent.click(screen.getByText('1x'));
      expect(screen.getByText('1.25x')).toBeTruthy();
      expect(mockSynth.speak).toHaveBeenCalledTimes(3);
      expect(spoken[2]!.text).toBe('First div block');
      expect(spoken[2]!.rate).toBe(1.25);

      // Stop
      fireEvent.click(screen.getByRole('button', { name: en['toolbar.stop'] }));
      expect(mockSynth.cancel).toHaveBeenCalled();
      expect(screen.getByRole('button', { name: en['media.play'] })).toBeTruthy();
    });
  });

  describe('RegionCaptureOverlay drag selection and failure retention', () => {
    it('drags a selection box, retains selection when capture fails, and closes after retry succeeds', async () => {
      const base = createPreviewFallbackAPI();
      const captureMock = vi
        .fn()
        .mockResolvedValueOnce({
          ok: false,
          mode: 'region' as const,
          dataUrl: '',
          width: 0,
          height: 0,
        })
        .mockResolvedValueOnce({
          ok: true,
          mode: 'region' as const,
          dataUrl: 'data:image/png;base64,AAAA',
          width: 200,
          height: 160,
        });

      const api: AetherAPI = {
        ...base,
        screenshot: {
          ...base.screenshot,
          capture: captureMock,
        },
      };

      const setRegionCaptureOpen = vi.fn();
      const setActivePopover = vi.fn();
      const setLastScreenshot = vi.fn();
      const showToast = vi.fn();

      const autofillValue: AutofillOverlayContextValue = {
        autofillState: null,
        setAutofillState: vi.fn(),
        passwordPrompt: null,
        setPasswordPrompt: vi.fn(),
        lastScreenshot: null,
        setLastScreenshot,
      };

      const { container } = render(
        <ApiContext.Provider value={api}>
          <SettingsCoreContext.Provider value={makeSettingsCore()}>
            <TabsCoreContext.Provider value={makeTabsCore([makeTab()])}>
              <OverlayCoreContext.Provider
                value={makeOverlayCore({
                  regionCaptureOpen: true,
                  setRegionCaptureOpen,
                  setActivePopover,
                })}
              >
                <AutofillOverlayContext.Provider value={autofillValue}>
                  <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
                    <I18nProvider>
                      <RegionCaptureOverlay />
                    </I18nProvider>
                  </ToastActionsContext.Provider>
                </AutofillOverlayContext.Provider>
              </OverlayCoreContext.Provider>
            </TabsCoreContext.Provider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      );

      const dialog = container.querySelector('[role="dialog"]')!;
      fireEvent.pointerDown(dialog, { button: 0, clientX: 40, clientY: 100, pointerId: 1 });
      fireEvent.pointerMove(window, { clientX: 240, clientY: 260, pointerId: 1 });
      fireEvent.pointerUp(window, { clientX: 240, clientY: 260, pointerId: 1 });

      expect(screen.getByText('200 × 160')).toBeTruthy();

      // First capture fails: selection & overlay stay open so user doesn't lose region
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: en['common.save'] }));
        await new Promise((r) => setTimeout(r, 40));
      });
      expect(captureMock).toHaveBeenCalledTimes(1);
      expect(showToast).toHaveBeenCalledWith(en['common.actionFailed'], 'error');
      expect(setRegionCaptureOpen).not.toHaveBeenCalledWith(false);
      expect(screen.getByText('200 × 160')).toBeTruthy();

      // Retry succeeds: updates lastScreenshot, opens screenshot popover, and closes region capture
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: en['common.save'] }));
        await new Promise((r) => setTimeout(r, 40));
      });
      expect(captureMock).toHaveBeenCalledTimes(2);
      expect(setLastScreenshot).toHaveBeenCalledWith(
        expect.objectContaining({ ok: true, width: 200, height: 160 })
      );
      expect(setActivePopover).toHaveBeenCalledWith('screenshot');
      expect(setRegionCaptureOpen).toHaveBeenCalledWith(false);
    });
  });

  describe('App.tsx fullscreen, Escape, and mouse-gesture behavior', () => {
    beforeAll(async () => {
      await Promise.all([
        import('../src/renderer/src/components/AuraCaptionBar'),
        import('../src/renderer/src/components/Titlebar'),
        import('../src/renderer/src/components/Toolbar'),
        import('../src/renderer/src/components/VerticalTabBar'),
        import('../src/renderer/src/components/GlassDrawer'),
        import('../src/renderer/src/components/shell/ShellBanners'),
        import('../src/renderer/src/components/shell/InlineAutofillBanner'),
        import('../src/renderer/src/components/shell/MouseGestureOverlay'),
      ]);
    });
    function setupAppHarness(initialSettings: Partial<BrowserSettings> = {}) {
      let settings: BrowserSettings = structuredClone({
        ...DEFAULT_SETTINGS,
        language: 'en',
        onboardingCompleted: true,
        ...initialSettings,
      });
      let windowState: WindowState = {
        isMaximized: false,
        isFullScreen: false,
        isFocused: true,
        width: 1280,
        height: 800,
      };
      const tabs = [makeTab({ id: 'tab-app-1', url: 'https://example.com', canGoBack: true })];
      const listeners = new Map<string, Set<(p: unknown) => void>>();
      const emit = (ch: string, payload: unknown) => {
        listeners.get(ch)?.forEach((cb) => cb(payload));
      };
      const sub = <T,>(ch: string) => (cb: (payload: T) => void) => {
        let set = listeners.get(ch);
        if (!set) {
          set = new Set();
          listeners.set(ch, set);
        }
        const wrapped = cb as (p: unknown) => void;
        set.add(wrapped);
        return () => set!.delete(wrapped);
      };

      const base = createPreviewFallbackAPI();
      const setOverlayCutouts = vi.fn(async () => {});
      const toggleMaximize = vi.fn(async () => windowState);
      const goBack = vi.fn(async () => {});

      const api: AetherAPI = {
        ...base,
        app: {
          ...base.app,
          getSnapshot: vi.fn(async () => ({
            tabs,
            activeTabId: 'tab-app-1',
            tabGroups: [],
            workspaces: DEFAULT_WORKSPACES,
            activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
            splitView: {
              enabled: false,
              leftTabId: null,
              rightTabId: null,
              activePane: 'left' as const,
              ratio: 0.5,
            },
            settings,
            windowState,
            shieldStats: { ...DEFAULT_SHIELD_STATS },
            bookmarks: [],
            downloads: [],
            boosts: {},
            uncleanShutdown: false,
          })),
        },
        tabs: {
          ...base.tabs,
          goBack,
        },
        window: {
          ...base.window,
          setOverlayCutouts,
          toggleMaximize,
        },
        on: {
          ...base.on,
          tabsUpdated: sub('tabsUpdated'),
          groupsUpdated: sub('groupsUpdated'),
          workspacesUpdated: sub('workspacesUpdated'),
          splitViewUpdated: sub('splitViewUpdated'),
          windowStateUpdated: sub('windowStateUpdated'),
          settingsUpdated: sub('settingsUpdated'),
          metricsUpdated: sub('metricsUpdated'),
          downloadsUpdated: sub('downloadsUpdated'),
          shieldStatsUpdated: sub('shieldStatsUpdated'),
          shieldBlockedRequest: sub('shieldBlockedRequest'),
          findInPageResult: sub('findInPageResult'),
          shortcutTriggered: sub('shortcutTriggered'),
          statusBarText: sub('statusBarText'),
          dismissOverlays: sub('dismissOverlays'),
          translateState: sub('translateState'),
          vaultStatus: sub('vaultStatus'),
          vaultPasswordPrompt: sub('vaultPasswordPrompt'),
          vaultAutofillState: sub('vaultAutofillState'),
          permissionPrompt: sub('permissionPrompt'),
          appUpdateState: sub('appUpdateState'),
          tunnelStatusChanged: sub('tunnelStatusChanged'),
          tabDropPreview: sub('tabDropPreview'),
          tabUnresponsive: sub('tabUnresponsive'),
        },
      };

      vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);
      return {
        api,
        emit,
        goBack,
        setOverlayCutouts,
        toggleMaximize,
        setWindowState: (next: Partial<WindowState>) => {
          windowState = { ...windowState, ...next };
          emit('windowStateUpdated', windowState);
        },
      };
    }

    it('closes open sidebar/overlays on Escape and hides status pill + clears cutouts on fullscreen', async () => {
      const harness = setupAppHarness();
      await act(async () => {
        render(<App />);
        await new Promise((r) => setTimeout(r, 30));
      });

      await waitFor(() => {
        expect(screen.getByRole('button', { name: en['toolbar.sidebar'] })).toBeTruthy();
      });

      // Open sidebar, then press Escape to close it
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: en['toolbar.sidebar'] }));
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(screen.getByRole('complementary')).toBeTruthy();
      });
      await act(async () => {
        fireEvent.keyDown(window, { key: 'Escape' });
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(screen.queryByRole('complementary')).toBeNull();
      });

      // Emit status bar link preview, then enter fullscreen -> status pill hidden & cutouts cleared
      await act(async () => {
        harness.emit('statusBarText', { text: 'https://hover.example', tabId: 'tab-app-1' });
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(screen.getByText('https://hover.example')).toBeTruthy();
      });

      await act(async () => {
        harness.setWindowState({ isFullScreen: true });
        await Promise.resolve();
      });
      await waitFor(() => {
        expect(screen.queryByText('https://hover.example')).toBeNull();
      });
      expect(harness.setOverlayCutouts).toHaveBeenCalledWith(
        [],
        false,
        false,
        expect.objectContaining({
          devicePixelRatio: expect.any(Number),
          viewportWidth: expect.any(Number),
          viewportHeight: expect.any(Number),
        })
      );
    });

    it('shows gesture HUD on right-button drag, dispatches nav.back, and suppresses contextmenu once', async () => {
      const harness = setupAppHarness({ mouseGesturesEnabled: true });
      await act(async () => {
        render(<App />);
        await new Promise((r) => setTimeout(r, 30));
      });

      await waitFor(() => {
        expect(screen.getByRole('button', { name: en['toolbar.sidebar'] })).toBeTruthy();
      });

      // Right-drag left (> 48px threshold)
      await act(async () => {
        fireEvent.mouseDown(window, { button: 2, clientX: 300, clientY: 200 });
        fireEvent.mouseMove(window, { buttons: 2, clientX: 200, clientY: 200 });
        await new Promise((r) => setTimeout(r, 20));
      });
      await waitFor(() => {
        expect(screen.getByText(en['gestures.back']!)).toBeTruthy();
      });

      await act(async () => {
        fireEvent.mouseUp(window, { button: 2, clientX: 200, clientY: 200 });
        await Promise.resolve();
      });

      expect(screen.queryByText(en['gestures.back']!)).toBeNull();
      await waitFor(() => {
        expect(harness.goBack).toHaveBeenCalledWith('tab-app-1');
      });

      // First contextmenu after gesture is suppressed, second is allowed
      const ev1 = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
      window.dispatchEvent(ev1);
      expect(ev1.defaultPrevented).toBe(true);

      const ev2 = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
      window.dispatchEvent(ev2);
      expect(ev2.defaultPrevented).toBe(false);
    });

    it('toggles maximize on double-clicking empty AuraCaptionBar flex-1 space without triggering inside Omnibox', async () => {
      const harness = setupAppHarness({ tabLayout: 'vertical', chromeStyle: 'spatial' });
      let container!: HTMLElement;
      await act(async () => {
        ({ container } = render(<App />));
        await new Promise((r) => setTimeout(r, 30));
      });

      await waitFor(() => {
        expect(container.querySelector('form.aether-omnibox[data-caption-inline="true"]')).toBeTruthy();
      });

      const header = container.querySelector('header.app-drag');
      expect(header).toBeTruthy();
      const form = header?.querySelector('form.aether-omnibox[data-caption-inline="true"]');
      expect(form).toBeTruthy();
      const slotWrapper = form?.parentElement;
      expect(slotWrapper).toBeTruthy();
      expect(slotWrapper?.getAttribute('data-no-drag')).toBeNull();
      expect(form?.getAttribute('data-no-drag')).toBe('true');

      // Double-clicking inside the Omnibox pill must NOT maximize the window
      await act(async () => {
        fireEvent.mouseDown(form!, { button: 0, detail: 2, clientX: 120, clientY: 16 });
        await Promise.resolve();
      });
      expect(harness.toggleMaximize).not.toHaveBeenCalled();

      // Double-clicking the empty caption grid cell outside the Omnibox form MUST toggle maximize
      await act(async () => {
        fireEvent.mouseDown(slotWrapper!, { button: 0, detail: 2, clientX: 480, clientY: 16 });
        await Promise.resolve();
      });
      expect(harness.toggleMaximize).toHaveBeenCalledTimes(1);
    });

    it('handles rapid consecutive double-clicks and WebView2 detail resets while preventing post-drag toggles', () => {
      const onToggleMaximize = vi.fn();
      const dragSpy = vi.spyOn(aetherClient, 'startWindowDrag').mockImplementation(() => {});

      const DragSurface: React.FC = () => {
        const handleMouseDown = useWindowDragHandle({ onToggleMaximize });
        return (
          <div data-testid="drag-surface" onMouseDown={handleMouseDown}>
            empty
          </div>
        );
      };

      render(<DragSurface />);
      const surface = screen.getByTestId('drag-surface');

      // First double-click (detail: 2) and rapid follow-up double-click (detail: 4)
      fireEvent.mouseDown(surface, { button: 0, detail: 2, clientX: 200, clientY: 12 });
      fireEvent.mouseDown(surface, { button: 0, detail: 4, clientX: 200, clientY: 12 });
      expect(onToggleMaximize).toHaveBeenCalledTimes(2);

      // WebView2 focus jitter resetting detail back to 1 on rapid 2nd click (<= 450ms, <= 8px)
      fireEvent.mouseDown(surface, { button: 0, detail: 1, clientX: 240, clientY: 14 });
      fireEvent.mouseDown(surface, { button: 0, detail: 1, clientX: 242, clientY: 15 });
      expect(onToggleMaximize).toHaveBeenCalledTimes(3);

      // Dragging >= 4px clears lastClick so an immediate single click does not maximize
      fireEvent.mouseDown(surface, { button: 0, detail: 1, clientX: 300, clientY: 12 });
      fireEvent.mouseMove(window, { buttons: 1, clientX: 310, clientY: 12 });
      expect(dragSpy).toHaveBeenCalledTimes(1);
      fireEvent.mouseDown(surface, { button: 0, detail: 1, clientX: 302, clientY: 12 });
      expect(onToggleMaximize).toHaveBeenCalledTimes(3);
    });
  });
});
