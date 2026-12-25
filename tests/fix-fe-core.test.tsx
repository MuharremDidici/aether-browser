// @vitest-environment happy-dom
import React, { useRef, useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import { IPC_EVENTS, IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import type { BrowserSettings, Tab, WindowState, Workspace } from '@shared/types';
import { App } from '../src/renderer/src/App';
import { I18nProvider, loadLocale, resetLocaleCache, useI18n } from '../src/renderer/src/i18n';
import tr from '../src/renderer/src/i18n/locales/tr';
import { useFocusTrap, hasActiveFocusTrap } from '../src/renderer/src/hooks/useFocusTrap';
import { useTabDrag } from '../src/renderer/src/hooks/useTabDrag';
import { useVirtualList } from '../src/renderer/src/hooks/useVirtualList';
import {
  createNativeRustAPI,
  getChannelTimeoutMs,
  type NativeIpcWindow,
} from '../src/renderer/src/services/nativeTransport';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  BrowserProvider,
  normalizeShellSettings,
  useBookmarks,
  useOverlayCore,
  useSettingsCore,
} from '../src/renderer/src/store/useBrowserStore';
import {
  clipboardAutoClear,
  flushClipboardAutoClear,
  registerNativeClipboardBridge,
} from '../src/renderer/src/utils/clipboard';
import { cancelClipboardAutoClear } from './helpers/clipboard';
import { isSafeHttpUrl, openUrlInBrowser } from '../src/renderer/src/utils/navigation';
import { applyThemeToDocument } from '../src/renderer/src/utils/theme';
import {
  GROUP_COLOR_I18N_KEYS,
  getLocalizedWorkspaceName,
} from '../src/renderer/src/utils/workspace';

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
    cpuPercent: 0.1,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

function createHarnessNativeApi(initial?: {
  settings?: Partial<BrowserSettings>;
  tabs?: Tab[];
  activeTabId?: string | null;
  workspaces?: Workspace[];
  activeWorkspaceId?: string;
  windowState?: Partial<WindowState>;
}) {
  let settings: BrowserSettings = structuredClone({
    ...DEFAULT_SETTINGS,
    onboardingCompleted: true,
    ...(initial?.settings ?? {}),
  });
  let tabs: Tab[] = initial?.tabs ?? [makeTab()];
  let activeTabId: string | null = initial?.activeTabId ?? tabs[0]?.id ?? null;
  let workspaces: Workspace[] = structuredClone(initial?.workspaces ?? DEFAULT_WORKSPACES);
  let activeWorkspaceId = initial?.activeWorkspaceId ?? workspaces[0]!.id;
  let windowState: WindowState = {
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
    ...(initial?.windowState ?? {}),
  };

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

  const bookmarks = [
    {
      id: 'bm-1',
      title: 'Init',
      url: 'https://init.example',
      folder: 'Bookmarks Bar',
      createdAt: 1,
    },
  ];

  const base = createPreviewFallbackAPI();
  const api: AetherAPI = {
    ...base,
    app: {
      ...base.app,
      getSnapshot: vi.fn(async () => ({
        tabs,
        activeTabId,
        tabGroups: [],
        workspaces,
        activeWorkspaceId,
        splitView: {
          enabled: false,
          leftTabId: null,
          rightTabId: null,
          activePane: 'left' as const,
          ratio: 0.5,
        },
        settings,
        windowState,
        shieldStats: {
          totalBlocked: 0,
          adBlockCount: 0,
          trackerBlockCount: 0,
          cryptominerBlockCount: 0,
          malwareBlockCount: 0,
          httpsUpgrades: 0,
          trackingParamsStripped: 0,
          popupsBlocked: 0,
          cookieBannersBlocked: 0,
          estimatedBytesSaved: 0,
          estimatedTimeSavedMs: 0,
          perTabBlocked: {},
        },
      })),
    },
    settings: {
      get: vi.fn(async () => settings),
      update: vi.fn(async (patch: Partial<BrowserSettings>) => {
        settings = { ...settings, ...patch };
        emit(IPC_EVENTS.SETTINGS_UPDATED, settings);
        return settings;
      }),
    },
    bookmarks: {
      ...base.bookmarks,
      list: vi.fn(async () => [...bookmarks]),
      isBookmarked: vi.fn(async (url: string) => bookmarks.some((b) => b.url === url)),
      add: vi.fn(async (entry) => {
        const created = { ...entry, id: `bm-${bookmarks.length + 1}`, createdAt: Date.now() };
        bookmarks.push(created);
        return created;
      }),
    },
    on: {
      ...base.on,
      tabsUpdated: sub(IPC_EVENTS.TABS_UPDATED),
      workspacesUpdated: sub(IPC_EVENTS.WORKSPACES_UPDATED),
      windowStateUpdated: sub(IPC_EVENTS.WINDOW_STATE_UPDATED),
      settingsUpdated: sub(IPC_EVENTS.SETTINGS_UPDATED),
      shortcutTriggered: sub(IPC_EVENTS.SHORTCUT_TRIGGERED),
      vaultStatus: sub(IPC_EVENTS.VAULT_STATUS),
      tunnelStatusChanged: sub(IPC_EVENTS.TUNNEL_STATUS_CHANGED),
    },
  };

  return {
    api,
    emit,
    setWindowFullScreen(fs: boolean) {
      windowState = { ...windowState, isFullScreen: fs };
      emit(IPC_EVENTS.WINDOW_STATE_UPDATED, windowState);
    },
    getBookmarks: () => bookmarks,
  };
}

function installHarnessApi(api: AetherAPI): void {
  vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);
}

describe('fix-fe-core regression & behavioral suite', () => {
  beforeEach(async () => {
    await loadLocale('en');
    await loadLocale('tr');
    document.documentElement.className = '';
    document.documentElement.lang = 'en';
    document.documentElement.removeAttribute('data-private-mode');
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
    cancelClipboardAutoClear();
    registerNativeClipboardBridge(null);
    resetAetherAPICache();
    resetLocaleCache();
    vi.useRealTimers();
    vi.restoreAllMocks();
    delete (window as unknown as { aether?: unknown }).aether;
  });

  it('1. normalizes horizontal+spatial and updates BOTH tabLayout and chromeStyle on Alt+Shift+V', async () => {
    expect(
      normalizeShellSettings({
        ...DEFAULT_SETTINGS,
        tabLayout: 'horizontal',
        chromeStyle: 'spatial',
      }).chromeStyle
    ).toBe('island');

    const harness = createHarnessNativeApi({
      settings: { tabLayout: 'horizontal', chromeStyle: 'spatial' },
    });
    installHarnessApi(harness.api);

    function Probe() {
      const { settings } = useSettingsCore();
      return (
        <div
          data-testid="shell-probe"
          data-layout={settings.tabLayout}
          data-style={settings.chromeStyle}
        />
      );
    }

    render(<App />);
    // Wait for bootstrap
    await waitFor(() => {
      expect(harness.api.app.getSnapshot).toHaveBeenCalled();
    });

    // Trigger Alt+Shift+V -> switches to vertical + spatial
    await act(async () => {
      fireEvent.keyDown(window, { key: 'V', altKey: true, shiftKey: true });
    });

    await waitFor(() => {
      expect(harness.api.settings.update).toHaveBeenCalledWith({
        tabLayout: 'vertical',
        chromeStyle: 'spatial',
      });
    });

    // Trigger Alt+Shift+V again -> switches to horizontal + island (never horizontal + spatial)
    await act(async () => {
      fireEvent.keyDown(window, { key: 'V', altKey: true, shiftKey: true });
    });

    await waitFor(() => {
      expect(harness.api.settings.update).toHaveBeenLastCalledWith({
        tabLayout: 'horizontal',
        chromeStyle: 'island',
      });
    });

    // Also verify Probe normalization inside BrowserProvider
    cleanup();
    render(
      <BrowserProvider>
        <Probe />
      </BrowserProvider>
    );
    await waitFor(() => {
      const el = screen.getByTestId('shell-probe');
      expect(el.getAttribute('data-layout')).toBe('horizontal');
      expect(el.getAttribute('data-style')).toBe('island');
    });
  });

  it('2. blocks overlay shortcuts & closes open floating overlays during fullscreen', async () => {
    const harness = createHarnessNativeApi({
      windowState: { isFullScreen: false },
    });
    installHarnessApi(harness.api);

    render(<App />);
    await waitFor(() => {
      expect(harness.api.app.getSnapshot).toHaveBeenCalled();
    });

    // Open Command Palette via Ctrl+K while not fullscreen
    await act(async () => {
      fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    });
    await waitFor(
      () => {
        expect(document.querySelector('[role="dialog"]')).not.toBeNull();
      },
      { timeout: 5000 }
    );

    // Enter fullscreen -> overlay closes and does not stay mounted invisibly
    await act(async () => {
      harness.setWindowFullScreen(true);
    });
    await waitFor(() => {
      expect(document.querySelector('[role="dialog"]')).toBeNull();
    });

    // Shortcuts for toolbar-anchored popovers / ClearData / VisualSwitcher stay blocked in fullscreen
    await act(async () => {
      fireEvent.keyDown(window, { key: 'Delete', ctrlKey: true, shiftKey: true });
      fireEvent.keyDown(window, { key: 'Y', ctrlKey: true, shiftKey: true });
      fireEvent.keyDown(window, { key: 'U', ctrlKey: true, shiftKey: true });
    });
    expect(document.querySelector('[role="dialog"]')).toBeNull();

    // Core navigation/search shortcuts (Ctrl+K, Ctrl+F, Ctrl+L) remain ergonomic in F11 fullscreen
    await act(async () => {
      fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    });
    await waitFor(
      () => {
        expect(document.querySelector('[role="dialog"]')).not.toBeNull();
      },
      { timeout: 5000 }
    );
  });

  it('3. useFocusTrap maintains LIFO stack, supports escapeDisabled, and App defers Escape to active child trap', async () => {
    function TrapHarness() {
      const outerRef = useRef<HTMLDivElement>(null);
      const innerRef = useRef<HTMLDivElement>(null);
      const [outerEscapes, setOuterEscapes] = useState(0);
      const [innerEscapes, setInnerEscapes] = useState(0);
      const [innerOpen, setInnerOpen] = useState(true);
      const [escapeDisabled, setEscapeDisabled] = useState(true);

      useFocusTrap(true, outerRef, {
        onEscape: () => setOuterEscapes((n) => n + 1),
        autoFocus: false,
      });
      useFocusTrap(innerOpen, innerRef, {
        onEscape: () => setInnerEscapes((n) => n + 1),
        escapeDisabled,
        autoFocus: false,
      });

      return (
        <div>
          <div ref={outerRef}>
            <button type="button" onClick={() => setEscapeDisabled(false)}>
              enable-esc
            </button>
            <button type="button" onClick={() => setInnerOpen(false)}>
              close-inner
            </button>
          </div>
          {innerOpen && (
            <div ref={innerRef}>
              <button type="button">inner-btn</button>
            </div>
          )}
          <span data-testid="counts">
            {outerEscapes}:{innerEscapes}
          </span>
        </div>
      );
    }

    expect(hasActiveFocusTrap()).toBe(false);
    render(<TrapHarness />);
    expect(hasActiveFocusTrap()).toBe(true);

    // Topmost trap has escapeDisabled=true -> blocks Escape without calling inner or outer onEscape
    const ev1 = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      window.dispatchEvent(ev1);
    });
    expect(ev1.defaultPrevented).toBe(true);
    expect(screen.getByTestId('counts').textContent).toBe('0:0');
    expect(hasActiveFocusTrap()).toBe(true);

    // Enable Escape on inner trap -> Escape calls inner ONLY, not outer
    fireEvent.click(screen.getByText('enable-esc'));
    const ev2 = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      window.dispatchEvent(ev2);
    });
    expect(screen.getByTestId('counts').textContent).toBe('0:1');

    // Close inner -> outer becomes topmost and receives Escape
    fireEvent.click(screen.getByText('close-inner'));
    const ev3 = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    act(() => {
      window.dispatchEvent(ev3);
    });
    expect(screen.getByTestId('counts').textContent).toBe('1:1');
    expect(hasActiveFocusTrap()).toBe(true);

    cleanup();
    expect(hasActiveFocusTrap()).toBe(false);
  });

  it('4. Ctrl+D fallback invokes refreshBookmarks via BookmarksActionsContext even when Omnibox is unmounted', async () => {
    const harness = createHarnessNativeApi({
      tabs: [makeTab({ id: 'tab-1', url: 'https://docs.example', title: 'Docs' })],
    });
    installHarnessApi(harness.api);

    function BookmarkObserver() {
      const { bookmarks } = useBookmarks();
      const { setZenMode } = useOverlayCore();
      return (
        <div>
          <button type="button" onClick={() => setZenMode(true)}>
            zen
          </button>
          <span data-testid="bm-count">{bookmarks.length}</span>
        </div>
      );
    }

    render(
      <BrowserProvider>
        <I18nProvider>
          <BookmarkObserver />
        </I18nProvider>
      </BrowserProvider>
    );

    // Wait for initial bookmarks load (1 item)
    await waitFor(() => {
      expect(screen.getByTestId('bm-count').textContent).toBe('1');
    });

    // Now render full App in zenMode (Omnibox unmounted) and press Ctrl+D
    cleanup();
    render(<App />);
    await waitFor(() => {
      expect(harness.api.app.getSnapshot).toHaveBeenCalled();
    });

    // Toggle zen mode via Alt+Z so Omnibox is unmounted
    await act(async () => {
      fireEvent.keyDown(window, { key: 'z', altKey: true });
    });

    const beforeListCalls = (harness.api.bookmarks.list as ReturnType<typeof vi.fn>).mock.calls.length;
    await act(async () => {
      fireEvent.keyDown(window, { key: 'd', ctrlKey: true });
    });

    await waitFor(() => {
      expect(harness.api.bookmarks.add).toHaveBeenCalledTimes(1);
      expect((harness.api.bookmarks.list as ReturnType<typeof vi.fn>).mock.calls.length).toBeGreaterThan(
        beforeListCalls
      );
    });
  });

  it('5. exposes AI_CANCEL / api.ai.cancel, removes duplicate/dead IPC members, and sets 120s timeout on clear/translate', async () => {
    expect(IPC_INVOKE.AI_CANCEL).toBe('ai:cancel');
    expect('TABS_REORDER' in IPC_INVOKE).toBe(false);
    expect('TAB_PRINT_TO_PDF' in IPC_INVOKE).toBe(false);
    expect('SECURITY_CLEAR_BROWSING_DATA' in IPC_INVOKE).toBe(false);

    expect(getChannelTimeoutMs(IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA)).toBe(120_000);
    expect(getChannelTimeoutMs(IPC_INVOKE.TRANSLATE_TEXT)).toBe(120_000);

    const previewApi = createPreviewFallbackAPI();
    expect('perf' in previewApi).toBe(false);
    expect('onStatusChanged' in previewApi.tunnel).toBe(false);
    await expect(previewApi.ai.cancel('req-1')).resolves.toBe(true);

    // SavedTab session snapshot roundtrip
    const saved = await previewApi.sessions.save('Work');
    expect(saved?.tabs[0]).toHaveProperty('workspaceId');
    expect(saved?.tabs[0]).toHaveProperty('zoomFactor');

    // nativeTransport ai.cancel dispatch
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const listeners = new Set<(ev: { data: unknown }) => void>();
    const mockWin: NativeIpcWindow = {
      chrome: {
        webview: {
          addEventListener: (_t, l) => listeners.add(l),
          removeEventListener: (_t, l) => listeners.delete(l),
        },
      },
    };
    const nativeApi = createNativeRustAPI(
      {
        postMessage(raw) {
          const msg = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          sent.push(msg);
          queueMicrotask(() => {
            listeners.forEach((l) => l({ data: { t: 'res', id: msg.id, ok: true, p: true } }));
          });
        },
      },
      mockWin
    );
    expect('perf' in nativeApi).toBe(false);
    expect('onStatusChanged' in nativeApi.tunnel).toBe(false);
    await expect(nativeApi.ai.cancel('req-42')).resolves.toBe(true);
    expect(sent[0]?.channel).toBe('ai:cancel');
    expect(sent[0]?.args[0]).toEqual({ requestId: 'req-42' });
  });

  it('6. eliminates double renders on workspace theme switch in SettingsProvider', async () => {
    const ws1: Workspace = {
      ...DEFAULT_WORKSPACES[0]!,
      themeOverride: 'light',
      accentOverride: 'indigo',
    };
    const ws2: Workspace = {
      ...DEFAULT_WORKSPACES[1]!,
      themeOverride: 'nord',
      accentOverride: 'emerald',
    };
    const harness = createHarnessNativeApi({
      workspaces: [ws1, ws2],
      activeWorkspaceId: ws1.id,
      tabs: [
        makeTab({ id: 't1', workspaceId: ws1.id }),
        makeTab({ id: 't2', workspaceId: ws2.id }),
      ],
      activeTabId: 't1',
    });
    installHarnessApi(harness.api);

    let coreRenderCount = 0;
    function ThemeRenderCounter() {
      useSettingsCore();
      coreRenderCount += 1;
      return <div data-testid="renders">{coreRenderCount}</div>;
    }

    render(
      <BrowserProvider>
        <ThemeRenderCounter />
      </BrowserProvider>
    );

    await waitFor(() => {
      expect(document.documentElement.classList.contains('dark')).toBe(false);
    });
    const baselineRenders = coreRenderCount;

    await act(async () => {
      harness.emit(IPC_EVENTS.WORKSPACES_UPDATED, {
        workspaces: [ws1, ws2],
        activeWorkspaceId: ws2.id,
      });
    });

    await waitFor(() => {
      expect(document.documentElement.classList.contains('theme-nord')).toBe(true);
    });
    // Zero extra SettingsCoreContext re-renders on workspace theme switch
    expect(coreRenderCount - baselineRenders).toBe(0);
  });

  it('7. flushes clipboard auto-clear immediately on flushClipboardAutoClear and on vault lock event', async () => {
    vi.useFakeTimers();
    const clearIfMatches = vi.fn(async () => true);
    const writeSensitive = vi.fn(async () => true);
    registerNativeClipboardBridge({ writeSensitive, clearIfMatches });

    await clipboardAutoClear('s3cr3t-pw', 30_000);
    expect(writeSensitive).toHaveBeenCalledWith('s3cr3t-pw');
    expect(clearIfMatches).not.toHaveBeenCalled();

    await flushClipboardAutoClear();
    expect(clearIfMatches).toHaveBeenCalledTimes(1);
    expect(clearIfMatches).toHaveBeenCalledWith('s3cr3t-pw');

    // Advancing the old timer should NOT trigger a duplicate scrub
    await vi.advanceTimersByTimeAsync(35_000);
    expect(clearIfMatches).toHaveBeenCalledTimes(1);

    // Also test automatic flush when vault transitions to locked via api.on.vaultStatus
    const harness = createHarnessNativeApi();
    installHarnessApi(harness.api);
    await act(async () => {
      render(
        <BrowserProvider>
          <div />
        </BrowserProvider>
      );
    });

    await clipboardAutoClear('totp-123456', 30_000);
    await act(async () => {
      harness.emit(IPC_EVENTS.VAULT_STATUS, {
        initialized: true,
        unlocked: false,
        entryCount: 1,
        usesSafeStorage: false,
        autoLockMinutes: 15,
      });
    });

    expect(clearIfMatches).toHaveBeenCalledWith('totp-123456');
  });

  it('8. ignores editable targets in mouse gestures and invalidates useTabDrag candidates when tab count changes', async () => {
    // Part A: Mouse gestures ignore right-click drag on <input>
    const harness = createHarnessNativeApi({
      settings: { mouseGesturesEnabled: true },
    });
    installHarnessApi(harness.api);

    function GestureHarness() {
      return <input data-testid="editable-input" />;
    }

    render(
      <BrowserProvider>
        <I18nProvider>
          <App />
          <GestureHarness />
        </I18nProvider>
      </BrowserProvider>
    );

    const input = screen.getByTestId('editable-input');
    fireEvent.mouseDown(input, { button: 2, clientX: 200, clientY: 200 });
    fireEvent.mouseMove(window, { buttons: 2, clientX: 80, clientY: 200 });
    expect(document.body.textContent).not.toContain('gestures.');
    fireEvent.mouseUp(window, { button: 2, clientX: 80, clientY: 200 });

    // Part B: useTabDrag invalidates baselineCandidates when totalWindowTabCount changes
    cleanup();
    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });
    const flushRaf = () => {
      const pending = rafCallbacks.splice(0, rafCallbacks.length);
      for (const cb of pending) cb(0);
    };

    const tab1 = makeTab({ id: 't1' });
    const tab2 = makeTab({ id: 't2' });
    let currentTabNodes: HTMLElement[] = [];

    function DragHarness({ count }: { count: number }) {
      const stripRef = useRef<HTMLDivElement>(null);
      const { dragState, handleTabPointerDown } = useTabDrag({
        orientation: 'horizontal',
        stripRef,
        totalWindowTabCount: count,
        onReorder: vi.fn(),
        onDetachToWindow: vi.fn(),
        onStartWindowDrag: vi.fn(),
      });
      return (
        <div>
          <div
            ref={(el) => {
              (stripRef as React.MutableRefObject<HTMLDivElement | null>).current = el;
              if (el) {
                el.getBoundingClientRect = () =>
                  ({ left: 0, right: 500, top: 0, bottom: 40, width: 500, height: 40 }) as DOMRect;
                currentTabNodes = Array.from(el.querySelectorAll<HTMLElement>('[data-tab-id]'));
                currentTabNodes.forEach((node, idx) => {
                  node.getBoundingClientRect = () =>
                    ({
                      left: idx * 100,
                      right: (idx + 1) * 100,
                      top: 0,
                      bottom: 40,
                      width: 100,
                      height: 40,
                    }) as DOMRect;
                });
              }
            }}
          >
            <div
              data-testid="tab-1"
              data-tab-id="t1"
              data-tab-pinned="false"
              onPointerDown={(e) => handleTabPointerDown(e, tab1)}
            />
            <div
              data-testid="tab-2"
              data-tab-id="t2"
              data-tab-pinned="false"
              onPointerDown={(e) => handleTabPointerDown(e, tab2)}
            />
            {count >= 3 && <div data-testid="tab-3" data-tab-id="t3" data-tab-pinned="false" />}
          </div>
          <span data-testid="drag-target">{dragState?.targetIndex ?? -1}</span>
        </div>
      );
    }

    const { rerender } = render(<DragHarness count={2} />);
    const t1El = screen.getByTestId('tab-1');
    act(() => {
      fireEvent.pointerDown(t1El, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
      fireEvent.pointerMove(window, { buttons: 1, clientX: 160, clientY: 20, pointerId: 1 });
      flushRaf();
    });
    expect(screen.getByTestId('drag-target').textContent).toBe('1');

    // Add a 3rd tab mid-drag and move pointer over the 3rd tab slot (250px)
    rerender(<DragHarness count={3} />);
    act(() => {
      fireEvent.pointerMove(window, { buttons: 1, clientX: 260, clientY: 20, pointerId: 1 });
      flushRaf();
    });
    expect(screen.getByTestId('drag-target').textContent).toBe('2');
    act(() => {
      fireEvent.pointerUp(window, { button: 0, clientX: 260, clientY: 20, pointerId: 1 });
    });
  });

  it('9. ensures Private Mode + High Contrast always applies .dark and never leaks light theme classes', () => {
    applyThemeToDocument('paper', 'indigo', false, undefined, true, undefined, true);
    const root = document.documentElement;
    expect(root.classList.contains('aether-private-mode')).toBe(true);
    expect(root.classList.contains('high-contrast')).toBe(true);
    expect(root.classList.contains('dark')).toBe(true);
    expect(root.classList.contains('theme-paper')).toBe(false);

    // Exiting private mode restores light paper high-contrast polarity
    applyThemeToDocument('paper', 'indigo', false, undefined, true, undefined, false);
    expect(root.classList.contains('aether-private-mode')).toBe(false);
    expect(root.classList.contains('high-contrast')).toBe(true);
    expect(root.classList.contains('dark')).toBe(false);
    expect(root.classList.contains('theme-paper')).toBe(true);
  });

  it('10. syncs <html lang> with active locale and polishes Turkish phrasing', async () => {
    expect(tr['workspace.appearanceSection']).toBe('Tema ve Vurgu Özelleştirme');
    expect(tr['settings.workspaceThemeOverrideNotice']).toContain('{workspace}');
    expect(tr['settings.workspaceThemeOverrideNotice']).not.toContain('geçersiz kılıyor');
    expect(tr['controlCenter.layoutTopGlass']).toBeUndefined();
    expect(tr['controlCenter.switchToTopGlass']).toBe('Üst Cam düzenine geç');
    expect(tr['controlCenter.quickZen']).toBe('Zen Modu');

    const harness = createHarnessNativeApi({ settings: { language: 'tr' } });
    installHarnessApi(harness.api);

    function LangControls() {
      const { lang, setLang } = useI18n();
      return (
        <div>
          <span data-testid="lang">{lang}</span>
          <button type="button" onClick={() => setLang('de')}>
            to-de
          </button>
        </div>
      );
    }

    render(
      <BrowserProvider>
        <I18nProvider>
          <LangControls />
        </I18nProvider>
      </BrowserProvider>
    );

    await waitFor(() => {
      expect(document.documentElement.lang).toBe('tr');
    });

    fireEvent.click(screen.getByText('to-de'));
    await waitFor(() => {
      expect(document.documentElement.lang).toBe('de');
    });
  });

  it('11a. useVirtualList falls back to 800px when clientHeight===0 and slices window on scroll', () => {
    const items = Array.from({ length: 100 }, (_, i) => `Row ${i}`);

    function VirtualProbe() {
      const { containerRef, totalHeight, startIndex, endIndex, offsetY, visibleItems, onScroll } =
        useVirtualList({
          items,
          itemHeight: 50,
          overscan: 2,
        });
      return (
        <div
          ref={containerRef}
          data-testid="vlist"
          onScroll={onScroll}
          data-total={totalHeight}
          data-start={startIndex}
          data-end={endIndex}
          data-offset={offsetY}
        >
          {visibleItems.map((entry) => (
            <div key={entry.index} data-row={entry.index}>
              {entry.item}
            </div>
          ))}
        </div>
      );
    }

    render(<VirtualProbe />);
    const el = screen.getByTestId('vlist');
    // clientHeight === 0 in happy-dom -> 800px fallback => 16 visible + 2 overscan = 18 items
    expect(el.getAttribute('data-total')).toBe('5000');
    expect(el.getAttribute('data-start')).toBe('0');
    expect(el.getAttribute('data-end')).toBe('18');
    expect(el.getAttribute('data-offset')).toBe('0');
    expect(el.querySelectorAll('[data-row]').length).toBe(18);

    // Scroll to 1000px (index 20)
    Object.defineProperty(el, 'scrollTop', { value: 1000, writable: true });
    fireEvent.scroll(el);
    expect(Number(el.getAttribute('data-start'))).toBe(18); // 20 - overscan(2)
    expect(el.getAttribute('data-offset')).toBe('900'); // 18 * 50
  });

  it('11b. navigation & workspace helpers validate URLs strictly and localize workspaces', async () => {
    expect(isSafeHttpUrl('https://github.com/releases')).toBe('https://github.com/releases');
    expect(isSafeHttpUrl('  http://localhost:3000/test  ')).toBe('http://localhost:3000/test');
    expect(isSafeHttpUrl('javascript:alert(1)')).toBeNull();
    expect(isSafeHttpUrl('data:text/html,<script>')).toBeNull();
    expect(isSafeHttpUrl('file:///C:/Windows')).toBeNull();
    expect(isSafeHttpUrl('https://example.com/\nfoo')).toBeNull();
    expect(isSafeHttpUrl('https://')).toBeNull();
    expect(isSafeHttpUrl('about:blank')).toBeNull();

    const tabsApi = {
      create: vi.fn(async () => makeTab()),
      navigate: vi.fn(async () => {}),
    };
    const onError = vi.fn();

    expect(
      await openUrlInBrowser({ tabs: tabsApi as unknown as AetherAPI['tabs'] }, 'javascript:evil()', {
        onError,
      })
    ).toBe(false);
    expect(onError).toHaveBeenCalledTimes(1);
    expect(tabsApi.navigate).not.toHaveBeenCalled();

    expect(
      await openUrlInBrowser(
        { tabs: tabsApi as unknown as AetherAPI['tabs'] },
        'https://aether.dev',
        { activeTabId: 'tab-1' }
      )
    ).toBe(true);
    expect(tabsApi.navigate).toHaveBeenCalledWith('tab-1', 'https://aether.dev');

    expect(
      await openUrlInBrowser(
        { tabs: tabsApi as unknown as AetherAPI['tabs'] },
        'https://aether.dev/bg',
        { activeTabId: 'tab-1', background: true }
      )
    ).toBe(true);
    expect(tabsApi.create).toHaveBeenCalledWith({
      url: 'https://aether.dev/bg',
      activate: false,
    });

    expect(GROUP_COLOR_I18N_KEYS.indigo).toBe('groups.colorIndigo');
    expect(
      getLocalizedWorkspaceName(DEFAULT_WORKSPACES[0], (k) => (k === 'containers.personal' ? 'Kişisel' : k))
    ).toBe('Kişisel');
    expect(
      getLocalizedWorkspaceName(
        { ...DEFAULT_WORKSPACES[0]!, id: 'ws-custom', name: 'Gaming' },
        (k) => k
      )
    ).toBe('Gaming');
  });
});
