// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_WORKSPACES } from '@shared/constants';
import { IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import { getEligibleSplitPaneTabs, isSplitViewShowing } from '@shared/splitView';
import type { SplitViewState, Tab } from '@shared/types';
import { SplitViewBar } from '../src/renderer/src/components/SplitViewBar';
import { VerticalTabBar } from '../src/renderer/src/components/VerticalTabBar';
import { SplitViewStage } from '../src/renderer/src/shell/SplitViewStage';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import {
  createNativeRustAPI,
  createPreviewFallbackAPI,
} from '../src/renderer/src/services/aetherClient';
import { resetNativeTransportRefs } from '../src/renderer/src/services/nativeTransport';
import {
  ApiContext,
  BrowserProvider,
  TabsCoreContext,
  type TabsCoreContextValue,
} from '../src/renderer/src/store/useBrowserStore';

const tEn = (key: string): string => en[key] ?? key;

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

function makeTabsCoreValue(
  tabs: Tab[],
  activeTabId: string | null,
  splitView: SplitViewState,
  activeWorkspaceId = DEFAULT_WORKSPACES[0]!.id
): TabsCoreContextValue {
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeWorkspaceId) ?? DEFAULT_WORKSPACES[0]!;
  const activeTab = activeTabId ? tabs.find((t) => t.id === activeTabId) ?? null : null;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs.filter((t) => t.workspaceId === activeWorkspaceId),
    activeTab,
    activeTabId,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId,
    activeWorkspace,
    splitView,
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
}

function createHarnessApi(overrides?: Partial<AetherAPI['splitView']>) {
  const base = createPreviewFallbackAPI();
  const dismissListeners = new Set<(payload: { keepPersistent?: boolean } | void) => void>();
  const setPaneTab = vi.fn(async (pane: 'left' | 'right', tabId: string): Promise<SplitViewState> => ({
    enabled: true,
    leftTabId: pane === 'left' ? tabId : 'left-1',
    rightTabId: pane === 'right' ? tabId : 'right-1',
    activePane: pane,
    ratio: 0.5,
  }));
  const setActivePane = vi.fn(async (pane: 'left' | 'right'): Promise<SplitViewState> => ({
    enabled: true,
    leftTabId: 'left-1',
    rightTabId: 'right-1',
    activePane: pane,
    ratio: 0.5,
  }));
  const disable = vi.fn(async (): Promise<SplitViewState> => ({
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  }));

  const api: AetherAPI = {
    ...base,
    splitView: {
      ...base.splitView,
      setPaneTab,
      setActivePane,
      disable,
      ...overrides,
    },
    on: {
      ...base.on,
      dismissOverlays: (cb) => {
        dismissListeners.add(cb);
        return () => {
          dismissListeners.delete(cb);
        };
      },
    },
  };

  return {
    api,
    setPaneTab,
    setActivePane,
    disable,
    emitDismissOverlays: () => {
      for (const cb of dismissListeners) cb();
    },
  };
}

describe('splitView shared helpers', () => {
  it('evaluates isSplitViewShowing across all edge cases', () => {
    const enabledPair = { enabled: true, leftTabId: 'a', rightTabId: 'b' };
    expect(isSplitViewShowing(enabledPair, 'a')).toBe(true);
    expect(isSplitViewShowing(enabledPair, 'b')).toBe(true);
    expect(isSplitViewShowing(enabledPair, 'c')).toBe(false);
    expect(isSplitViewShowing(enabledPair, null)).toBe(false);
    expect(isSplitViewShowing(enabledPair, undefined)).toBe(false);
    expect(isSplitViewShowing({ enabled: false, leftTabId: 'a', rightTabId: 'b' }, 'a')).toBe(false);
    expect(isSplitViewShowing({ enabled: true, leftTabId: 'a', rightTabId: null }, 'a')).toBe(false);
    expect(isSplitViewShowing({ enabled: true, leftTabId: null, rightTabId: 'b' }, 'b')).toBe(false);
    expect(isSplitViewShowing({ enabled: true, leftTabId: 'a', rightTabId: 'a' }, 'a')).toBe(false);
  });

  it('filters getEligibleSplitPaneTabs by anchor workspace and privacy parity in order', () => {
    const ws1 = DEFAULT_WORKSPACES[0]!.id;
    const ws2 = DEFAULT_WORKSPACES[1]!.id;
    const t1 = makeTab({ id: 't1', workspaceId: ws1, isPrivate: false });
    const t2 = makeTab({ id: 't2', workspaceId: ws2, isPrivate: false });
    const t3 = makeTab({ id: 't3', workspaceId: ws1, isPrivate: true });
    const t4 = makeTab({ id: 't4', workspaceId: ws1, isPrivate: false });
    const t5 = makeTab({ id: 't5', workspaceId: ws1, isPrivate: false });

    const eligible = getEligibleSplitPaneTabs(
      [t1, t2, t3, t4, t5],
      { enabled: true, leftTabId: 't1', rightTabId: 't4', activePane: 'left', ratio: 0.5 },
      ws2
    );
    expect(eligible.map((t) => t.id)).toEqual(['t1', 't4', 't5']);

    // Falls back to rightTabId when leftTabId is absent from tabs
    const fallbackRight = getEligibleSplitPaneTabs(
      [t2, t3, t4],
      { enabled: true, leftTabId: 'missing', rightTabId: 't3', activePane: 'right', ratio: 0.5 },
      ws1
    );
    expect(fallbackRight.map((t) => t.id)).toEqual(['t3']);

    // Falls back to activeWorkspaceId + non-private when neither anchor tab exists
    const fallbackWs = getEligibleSplitPaneTabs(
      [t1, t2, t3],
      { enabled: true, leftTabId: 'missing-l', rightTabId: 'missing-r', activePane: 'left', ratio: 0.5 },
      ws2
    );
    expect(fallbackWs.map((t) => t.id)).toEqual(['t2']);
  });
});

describe('SplitViewBar combobox & scoped visibility', () => {
  beforeAll(async () => {
    await import('../src/renderer/src/components/pages/SettingsPage');
  });

  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
    resetNativeTransportRefs();
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('hides SplitViewBar when activeTab is outside the pair and shows it for left or right tab', async () => {
    const ws = DEFAULT_WORKSPACES[0]!.id;
    const leftTab = makeTab({ id: 'left-1', title: 'Left Doc', url: 'https://left.dev', workspaceId: ws });
    const rightTab = makeTab({ id: 'right-1', title: 'Right Doc', url: 'https://right.dev', workspaceId: ws });
    const thirdTab = makeTab({ id: 'third-1', title: 'Settings', url: 'aether://settings', workspaceId: ws });
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 'left-1',
      rightTabId: 'right-1',
      activePane: 'left',
      ratio: 0.5,
    };
    const { api } = createHarnessApi();

    let utils!: ReturnType<typeof render>;
    await act(async () => {
      utils = render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, thirdTab], 'third-1', splitView)}>
              <I18nProvider>
                <SplitViewBar />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });
    expect(utils.container.innerHTML).toBe('');

    await act(async () => {
      utils.rerender(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, thirdTab], 'left-1', splitView)}>
              <I18nProvider>
                <SplitViewBar />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });
    expect(screen.getByText(/Left Doc/)).toBeTruthy();
    expect(screen.getByText('50/50')).toBeTruthy();

    await act(async () => {
      utils.rerender(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, thirdTab], 'right-1', splitView)}>
              <I18nProvider>
                <SplitViewBar />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });
    expect(screen.getByText(/Right Doc/)).toBeTruthy();
  });

  it('opens searchable combobox without calling setActivePane, filters by title/URL, supports ArrowDown+Enter, Escape, and dismissOverlays', async () => {
    const ws1 = DEFAULT_WORKSPACES[0]!.id;
    const ws2 = DEFAULT_WORKSPACES[1]!.id;
    const tabs = [
      makeTab({ id: 'left-1', title: 'Docs', url: 'https://github.com/aether/alpha', workspaceId: ws1 }),
      makeTab({ id: 'right-1', title: 'Docs', url: 'https://github.com/aether/beta', workspaceId: ws1 }),
      makeTab({
        id: 'third-1',
        title: 'API Reference',
        url: 'https://developer.mozilla.org/en-US/docs/Web',
        workspaceId: ws1,
        isHibernated: true,
      }),
      makeTab({ id: 'other-ws', title: 'Work Secret', url: 'https://work.internal', workspaceId: ws2 }),
      makeTab({ id: 'priv-1', title: 'Private Tab', url: 'https://private.example', workspaceId: ws1, isPrivate: true }),
    ];
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 'left-1',
      rightTabId: 'right-1',
      activePane: 'right',
      ratio: 0.5,
    };
    const { api, setPaneTab, setActivePane, emitDismissOverlays } = createHarnessApi();

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue(tabs, 'right-1', splitView)}>
              <I18nProvider>
                <SplitViewBar />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    const leftTrigger = screen.getByRole('button', { name: /Left: Docs/i });
    expect(leftTrigger.getAttribute('aria-haspopup')).toBe('listbox');
    expect(leftTrigger.getAttribute('aria-expanded')).toBe('false');
    expect(leftTrigger.getAttribute('aria-controls')).toBeNull();

    // Open left combobox — must NOT invoke setActivePane
    await act(async () => {
      fireEvent.click(leftTrigger);
      await Promise.resolve();
    });
    expect(setActivePane).not.toHaveBeenCalled();
    expect(leftTrigger.getAttribute('aria-expanded')).toBe('true');

    const listboxId = leftTrigger.getAttribute('aria-controls');
    expect(listboxId).toBeTruthy();
    const listbox = screen.getByRole('listbox');
    expect(listbox.id).toBe(listboxId);

    // Only same-workspace non-private tabs appear (3 eligible)
    const options = within(listbox).getAllByRole('option');
    expect(options).toHaveLength(3);
    expect(within(listbox).queryByText('Work Secret')).toBeNull();
    expect(within(listbox).queryByText('Private Tab')).toBeNull();

    // Clean URL subtitles distinguish duplicate titles, and badges reflect pane/sleep status
    expect(within(listbox).getByText('github.com/aether/alpha')).toBeTruthy();
    expect(within(listbox).getByText('github.com/aether/beta')).toBeTruthy();
    expect(within(listbox).getByText(tEn('split.currentPaneBadge'))).toBeTruthy();
    expect(within(listbox).getByText(tEn('split.swapWithOtherPane'))).toBeTruthy();
    expect(within(listbox).getByText(tEn('tabsBoard.sleepingLabel'))).toBeTruthy();

    // Filter by URL -> shows empty state when no match
    const searchInput = screen.getByPlaceholderText(tEn('split.searchTabsPlaceholder'));
    await act(async () => {
      fireEvent.change(searchInput, { target: { value: 'zzzz-no-match' } });
    });
    expect(screen.getByText(tEn('split.noMatchingTabs'))).toBeTruthy();

    // Filter by URL substring 'github.com/aether' -> ArrowDown + Enter swaps with right pane
    await act(async () => {
      fireEvent.change(searchInput, { target: { value: 'github.com/aether' } });
    });
    expect(within(screen.getByRole('listbox')).getAllByRole('option')).toHaveLength(2);
    await act(async () => {
      fireEvent.keyDown(searchInput, { key: 'ArrowDown' });
    });
    await act(async () => {
      fireEvent.keyDown(searchInput, { key: 'Enter' });
      await Promise.resolve();
    });
    expect(setPaneTab).toHaveBeenCalledWith('left', 'right-1');
    expect(screen.queryByRole('listbox')).toBeNull();

    // Open right combobox, verify Escape closes and restores focus to trigger
    const rightTrigger = screen.getByRole('button', { name: /Right: Docs/i });
    await act(async () => {
      fireEvent.click(rightTrigger);
      await Promise.resolve();
    });
    expect(setActivePane).not.toHaveBeenCalled();
    const rightSearch = screen.getByPlaceholderText(tEn('split.searchTabsPlaceholder'));
    await act(async () => {
      fireEvent.keyDown(rightSearch, { key: 'Escape' });
      await Promise.resolve();
    });
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(document.activeElement).toBe(rightTrigger);

    // Reopen and verify dismissOverlays closes popover
    await act(async () => {
      fireEvent.click(rightTrigger);
      await Promise.resolve();
    });
    expect(screen.getByRole('listbox')).toBeTruthy();
    await act(async () => {
      emitDismissOverlays();
      await Promise.resolve();
    });
    expect(screen.queryByRole('listbox')).toBeNull();

    // Clicking an opposite-pane option calls setPaneTab(pane, otherTabId)
    await act(async () => {
      fireEvent.click(rightTrigger);
      await Promise.resolve();
    });
    const leftOption = within(screen.getByRole('listbox')).getByRole('option', {
      name: /github\.com\/aether\/alpha/i,
    });
    await act(async () => {
      fireEvent.click(leftOption);
      await Promise.resolve();
    });
    expect(setPaneTab).toHaveBeenCalledWith('right', 'left-1');
  });

  it('wires nativeTransport splitView.setPaneTab to IPC split:set-pane-tab', async () => {
    const posted: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const fakeWindow: {
      ipc: { postMessage: (msg: string) => void };
      __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
    } = {
      ipc: {
        postMessage(msg: string) {
          const parsed = JSON.parse(msg) as { id: string; channel: string; args: unknown[] };
          posted.push(parsed);
          queueMicrotask(() => {
            fakeWindow.__aetherResolve?.(parsed.id, true, {
              enabled: true,
              leftTabId: 't-new',
              rightTabId: 't-2',
              activePane: 'left',
              ratio: 0.5,
            });
          });
        },
      },
    };

    const nativeApi = createNativeRustAPI(fakeWindow.ipc, fakeWindow);
    const result = await nativeApi.splitView.setPaneTab('left', 't-new');
    expect(posted).toHaveLength(1);
    expect(posted[0]?.channel).toBe(IPC_INVOKE.SPLIT_SET_PANE_TAB);
    expect(posted[0]?.args).toEqual(['left', 't-new']);
    expect(result.leftTabId).toBe('t-new');
  });

  it('enforces previewFallback splitView.setPaneTab replace, swap, focus, workspace and privacy guards', async () => {
    const api = createPreviewFallbackAPI();
    const splitEvents: SplitViewState[] = [];
    const tabEvents: Array<{ tabs: Tab[]; activeTabId: string | null }> = [];
    api.on.splitViewUpdated((s) => splitEvents.push(s));
    api.on.tabsUpdated((p) => tabEvents.push(p));

    const snap0 = await api.app.getSnapshot();
    const ws1 = snap0.workspaces[0]!.id;
    const t1 = snap0.tabs[0]!;
    const t2 = await api.tabs.create({ url: 'https://two.example', workspaceId: ws1, activate: false });
    const t3 = await api.tabs.create({ url: 'https://three.example', workspaceId: ws1, activate: false });
    await api.tabs.hibernate(t3.id);
    const tPriv = await api.tabs.create({
      url: 'https://secret.example',
      workspaceId: ws1,
      isPrivate: true,
      activate: false,
    });
    const ws2 = await api.workspaces.create('Work', 'briefcase', 'cyan', false);
    const tOtherWs = await api.tabs.create({
      url: 'https://work.example',
      workspaceId: ws2.id,
      activate: false,
    });

    // Rejects when split view is disabled
    await expect(api.splitView.setPaneTab('left', t2.id)).rejects.toThrow();

    await api.splitView.enable(t1.id, t2.id);
    splitEvents.length = 0;
    tabEvents.length = 0;

    // Same-pane focus
    const focused = await api.splitView.setPaneTab('right', t2.id);
    expect(focused).toMatchObject({
      enabled: true,
      leftTabId: t1.id,
      rightTabId: t2.id,
      activePane: 'right',
    });
    expect(tabEvents[tabEvents.length - 1]?.activeTabId).toBe(t2.id);

    // Opposite-pane swap
    const swapped = await api.splitView.setPaneTab('left', t2.id);
    expect(swapped).toMatchObject({
      enabled: true,
      leftTabId: t2.id,
      rightTabId: t1.id,
      activePane: 'left',
    });

    // Replace pane with hibernated eligible tab (wakes it and activates it)
    const replaced = await api.splitView.setPaneTab('right', t3.id);
    expect(replaced).toMatchObject({
      enabled: true,
      leftTabId: t2.id,
      rightTabId: t3.id,
      activePane: 'right',
    });
    const lastTabsEvent = tabEvents[tabEvents.length - 1]!;
    expect(lastTabsEvent.activeTabId).toBe(t3.id);
    expect(lastTabsEvent.tabs.find((t) => t.id === t3.id)?.isHibernated).toBe(false);
    expect(splitEvents.length).toBe(3);

    // Rejects cross-workspace, cross-private, and unknown tabs without mutating state
    await expect(api.splitView.setPaneTab('left', tOtherWs.id)).rejects.toThrow();
    await expect(api.splitView.setPaneTab('left', tPriv.id)).rejects.toThrow();
    await expect(api.splitView.setPaneTab('left', 'does-not-exist')).rejects.toThrow();

    const afterReject = await api.app.getSnapshot();
    expect(afterReject.splitView).toMatchObject({
      enabled: true,
      leftTabId: t2.id,
      rightTabId: t3.id,
      activePane: 'right',
    });
    expect(afterReject.activeTabId).toBe(t3.id);
  });

  it('shows paused badge & exit button in VerticalTabBar paired split card and scopes by workspace', async () => {
    const ws1 = DEFAULT_WORKSPACES[0]!.id;
    const ws2 = DEFAULT_WORKSPACES[1]!.id;
    const leftTab = makeTab({ id: 'l-1', title: 'Left Tab', url: 'https://l.dev', workspaceId: ws1 });
    const rightTab = makeTab({ id: 'r-1', title: 'Right Tab', url: 'https://r.dev', workspaceId: ws1 });
    const otherTab = makeTab({ id: 'o-1', title: 'Other Tab', url: 'https://o.dev', workspaceId: ws1 });
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 'l-1',
      rightTabId: 'r-1',
      activePane: 'left',
      ratio: 0.5,
    };
    const { api, disable } = createHarnessApi();

    let utils!: ReturnType<typeof render>;
    await act(async () => {
      utils = render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, otherTab], 'o-1', splitView, ws1)}>
              <I18nProvider>
                <VerticalTabBar />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    expect(screen.getByText(tEn('shell.pairedSplitTitle'))).toBeTruthy();
    expect(screen.getByText(tEn('split.pairedPaused'))).toBeTruthy();

    const exitBtn = screen.getByRole('button', { name: tEn('split.exit') });
    await act(async () => {
      fireEvent.click(exitBtn);
      await Promise.resolve();
    });
    expect(disable).toHaveBeenCalledTimes(1);

    // Switching to another workspace hides the paired split card belonging to ws1
    await act(async () => {
      utils.rerender(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, otherTab], 'o-1', splitView, ws2)}>
              <I18nProvider>
                <VerticalTabBar />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });
    expect(screen.queryByText(tEn('shell.pairedSplitTitle'))).toBeNull();
  });

  it('renders aether://settings in single-pane view when activeTab is outside the paired split', async () => {
    const ws = DEFAULT_WORKSPACES[0]!.id;
    const leftTab = makeTab({ id: 'l-1', title: 'Left', url: 'aether://newtab', workspaceId: ws });
    const rightTab = makeTab({ id: 'r-1', title: 'Right', url: 'aether://history', workspaceId: ws });
    const settingsTab = makeTab({ id: 'settings-1', title: 'Settings', url: 'aether://settings', workspaceId: ws });
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 'l-1',
      rightTabId: 'r-1',
      activePane: 'left',
      ratio: 0.5,
    };
    const isSplitActive = isSplitViewShowing(splitView, settingsTab.id);
    expect(isSplitActive).toBe(false);

    const { api } = createHarnessApi();
    const viewportRef = React.createRef<HTMLDivElement>();

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, settingsTab], 'settings-1', splitView)}>
              <I18nProvider>
                <SplitViewStage
                  edgeToEdge={false}
                  useFramedCanvas={true}
                  isPrivateMode={false}
                  isFullScreen={false}
                  isSplitActive={isSplitActive}
                  splitView={splitView}
                  activeTab={settingsTab}
                  leftSplitTab={null}
                  rightSplitTab={null}
                  showInternalPage={true}
                  readerContent={null}
                  viewportRef={viewportRef}
                  bindViewportRef={(node) => {
                    (viewportRef as React.MutableRefObject<HTMLDivElement | null>).current = node;
                  }}
                />
              </I18nProvider>
            </TabsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    expect(screen.queryByRole('separator')).toBeNull();
    const internalRoots = document.querySelectorAll('[data-aether-internal-root="true"]');
    expect(internalRoots).toHaveLength(1);
    expect(internalRoots[0]?.classList.contains('w-full')).toBe(true);
    expect(await screen.findByText(tEn('settings.title'))).toBeTruthy();
  });
});
