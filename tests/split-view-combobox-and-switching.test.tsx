// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import { IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import type { SplitPaneSlot, SplitViewState, Tab } from '@shared/types';
import {
  buildReplacedPaneSlots,
  getSplitPaneTabIds,
  isSplitViewShowingForTab,
} from '../src/renderer/src/utils/splitView';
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
  SettingsCoreContext,
  type SettingsCoreContextValue,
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

function makeAiStudioSettingsCore(): SettingsCoreContextValue {
  return {
    settings: {
      ...DEFAULT_SETTINGS,
      personaPreset: 'ai-studio',
      aiPosture: 'assist',
    },
    accentId: 'indigo',
    setAccentId: () => {},
    customAccentHex: '',
    setCustomAccentHex: () => {},
    hydrated: true,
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
  const setPanes = vi.fn(async (panes: SplitPaneSlot[]): Promise<SplitViewState> => ({
    enabled: true,
    leftTabId: panes[0]?.tabId ?? null,
    rightTabId: panes[1]?.tabId ?? null,
    activePane: 'left',
    ratio: 0.5,
    panes,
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
  const activate = vi.fn(async () => {});

  const api: AetherAPI = {
    ...base,
    tabs: {
      ...base.tabs,
      activate,
    },
    splitView: {
      ...base.splitView,
      setPanes,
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
    setPanes,
    setActivePane,
    disable,
    activate,
    emitDismissOverlays: () => {
      for (const cb of dismissListeners) cb();
    },
  };
}

describe('splitView renderer utils helpers', () => {
  it('evaluates isSplitViewShowingForTab and getSplitPaneTabIds across legacy and N-pane states', () => {
    const enabledPair: SplitViewState = {
      enabled: true,
      leftTabId: 'a',
      rightTabId: 'b',
      activePane: 'left',
      ratio: 0.5,
    };
    expect(getSplitPaneTabIds(enabledPair)).toEqual(['a', 'b']);
    expect(isSplitViewShowingForTab(enabledPair, 'a')).toBe(true);
    expect(isSplitViewShowingForTab(enabledPair, 'b')).toBe(true);
    expect(isSplitViewShowingForTab(enabledPair, 'c')).toBe(false);
    expect(isSplitViewShowingForTab(enabledPair, null)).toBe(false);
    expect(isSplitViewShowingForTab(enabledPair, undefined)).toBe(false);
    expect(isSplitViewShowingForTab({ ...enabledPair, enabled: false }, 'a')).toBe(false);

    const triPane: SplitViewState = {
      enabled: true,
      leftTabId: 'a',
      rightTabId: 'b',
      activePane: 'left',
      ratio: 0.33,
      layout: 'cols-3',
      panes: [
        { tabId: 'a', workspaceId: 'ws-1' },
        { tabId: 'b', workspaceId: 'ws-1' },
        { tabId: 'c', workspaceId: 'ws-2' },
      ],
    };
    expect(getSplitPaneTabIds(triPane)).toEqual(['a', 'b', 'c']);
    expect(isSplitViewShowingForTab(triPane, 'c')).toBe(true);
    expect(isSplitViewShowingForTab(triPane, 'd')).toBe(false);
  });

  it('replaces or swaps slots cleanly via buildReplacedPaneSlots while preserving workspaceId', () => {
    const ws1 = DEFAULT_WORKSPACES[0]!.id;
    const ws2 = DEFAULT_WORKSPACES[1]!.id;
    const t1 = makeTab({ id: 't1', workspaceId: ws1 });
    const t2 = makeTab({ id: 't2', workspaceId: ws2 });
    const t3 = makeTab({ id: 't3', workspaceId: ws1 });
    const current: SplitPaneSlot[] = [
      { tabId: 't1', workspaceId: ws1 },
      { tabId: 't2', workspaceId: ws2 },
    ];

    expect(buildReplacedPaneSlots(current, 1, 't3', [t1, t2, t3])).toEqual([
      { tabId: 't1', workspaceId: ws1 },
      { tabId: 't3', workspaceId: ws1 },
    ]);

    expect(buildReplacedPaneSlots(current, 0, 't2', [t1, t2, t3])).toEqual([
      { tabId: 't2', workspaceId: ws2 },
      { tabId: 't1', workspaceId: ws1 },
    ]);
  });
});

describe('SplitViewBar N-pane searchable combobox & scoped visibility', () => {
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

  it('hides SplitViewBar when activeTab is outside the split session and shows it for any pane tab', async () => {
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
      layout: 'cols-2',
      panes: [
        { tabId: 'left-1', workspaceId: ws },
        { tabId: 'right-1', workspaceId: ws },
      ],
    };
    const { api } = createHarnessApi();

    let utils!: ReturnType<typeof render>;
    await act(async () => {
      utils = render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, thirdTab], 'third-1', splitView)}>
                <I18nProvider>
                  <SplitViewBar />
                </I18nProvider>
              </TabsCoreContext.Provider>
            </SettingsCoreContext.Provider>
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
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, thirdTab], 'left-1', splitView)}>
                <I18nProvider>
                  <SplitViewBar />
                </I18nProvider>
              </TabsCoreContext.Provider>
            </SettingsCoreContext.Provider>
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
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreContext.Provider value={makeTabsCoreValue([leftTab, rightTab, thirdTab], 'right-1', splitView)}>
                <I18nProvider>
                  <SplitViewBar />
                </I18nProvider>
              </TabsCoreContext.Provider>
            </SettingsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });
    expect(screen.getByText(/Right Doc/)).toBeTruthy();
  });

  it('opens searchable combobox without calling setActivePane, filters by title/URL/host, supports keyboard nav, Escape, and dismissOverlays', async () => {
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
      makeTab({ id: 'other-ws', title: 'Work Cross-Space', url: 'https://work.internal', workspaceId: ws2 }),
      makeTab({ id: 'priv-1', title: 'Private Tab', url: 'https://private.example', workspaceId: ws1, isPrivate: true }),
    ];
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 'left-1',
      rightTabId: 'right-1',
      activePane: 'right',
      ratio: 0.5,
      layout: 'cols-2',
      panes: [
        { tabId: 'left-1', workspaceId: ws1 },
        { tabId: 'right-1', workspaceId: ws1 },
      ],
    };
    const { api, setPanes, setActivePane, activate, emitDismissOverlays } = createHarnessApi();

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreContext.Provider value={makeTabsCoreValue(tabs, 'right-1', splitView)}>
                <I18nProvider>
                  <SplitViewBar />
                </I18nProvider>
              </TabsCoreContext.Provider>
            </SettingsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    const leftPickerTrigger = document.querySelector(
      'button[data-split-pane-picker="0"]'
    ) as HTMLButtonElement;
    const rightPickerTrigger = document.querySelector(
      'button[data-split-pane-picker="1"]'
    ) as HTMLButtonElement;
    expect(leftPickerTrigger.getAttribute('aria-haspopup')).toBe('listbox');
    expect(leftPickerTrigger.getAttribute('aria-expanded')).toBe('false');
    expect(leftPickerTrigger.getAttribute('aria-controls')).toBeNull();

    // Open left combobox — must NOT invoke setActivePane
    await act(async () => {
      fireEvent.click(leftPickerTrigger);
      await Promise.resolve();
    });
    expect(setActivePane).not.toHaveBeenCalled();
    expect(leftPickerTrigger.getAttribute('aria-expanded')).toBe('true');

    const listboxId = leftPickerTrigger.getAttribute('aria-controls');
    expect(listboxId).toBeTruthy();
    const listbox = screen.getByRole('listbox');
    expect(listbox.id).toBe(listboxId);

    // Non-private tabs across spaces are eligible (4), private tab is excluded
    const options = within(listbox).getAllByRole('option');
    expect(options).toHaveLength(4);
    expect(within(listbox).getByText('Work Cross-Space')).toBeTruthy();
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

    // Filter by URL substring 'github.com/aether' -> ArrowDown + Enter swaps panes via setPanes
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
    expect(setPanes).toHaveBeenCalledWith([
      { tabId: 'right-1', workspaceId: ws1 },
      { tabId: 'left-1', workspaceId: ws1 },
    ]);
    expect(activate).toHaveBeenCalledWith('right-1');
    expect(screen.queryByRole('listbox')).toBeNull();

    // Open right combobox, verify End/Home/ArrowUp + Escape closes and restores focus to trigger
    await act(async () => {
      fireEvent.click(rightPickerTrigger);
      await Promise.resolve();
    });
    expect(setActivePane).not.toHaveBeenCalled();
    const rightSearch = screen.getByPlaceholderText(tEn('split.searchTabsPlaceholder'));
    await act(async () => {
      fireEvent.keyDown(rightSearch, { key: 'End' });
    });
    expect(rightSearch.getAttribute('aria-activedescendant')).toContain('-option-3');
    await act(async () => {
      fireEvent.keyDown(rightSearch, { key: 'Home' });
    });
    expect(rightSearch.getAttribute('aria-activedescendant')).toContain('-option-0');
    await act(async () => {
      fireEvent.keyDown(rightSearch, { key: 'Escape' });
      await Promise.resolve();
    });
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(document.activeElement).toBe(rightPickerTrigger);

    // Reopen and verify dismissOverlays closes popover
    await act(async () => {
      fireEvent.click(rightPickerTrigger);
      await Promise.resolve();
    });
    expect(screen.getByRole('listbox')).toBeTruthy();
    await act(async () => {
      emitDismissOverlays();
      await Promise.resolve();
    });
    expect(screen.queryByRole('listbox')).toBeNull();

    // Clicking an opposite-pane option calls setPanes with swapped slots
    await act(async () => {
      fireEvent.click(rightPickerTrigger);
      await Promise.resolve();
    });
    const leftOption = within(screen.getByRole('listbox')).getByRole('option', {
      name: /github\.com\/aether\/alpha/i,
    });
    await act(async () => {
      fireEvent.click(leftOption);
      await Promise.resolve();
    });
    expect(setPanes).toHaveBeenLastCalledWith([
      { tabId: 'right-1', workspaceId: ws1 },
      { tabId: 'left-1', workspaceId: ws1 },
    ]);
  });

  it('supports N-pane (cols-3) picker replacement via api.splitView.setPanes', async () => {
    const ws1 = DEFAULT_WORKSPACES[0]!.id;
    const ws2 = DEFAULT_WORKSPACES[1]!.id;
    const tabs = [
      makeTab({ id: 'p1', title: 'Pane One', url: 'https://one.dev', workspaceId: ws1 }),
      makeTab({ id: 'p2', title: 'Pane Two', url: 'https://two.dev', workspaceId: ws1 }),
      makeTab({ id: 'p3', title: 'Pane Three', url: 'https://three.dev', workspaceId: ws1 }),
      makeTab({ id: 'p4', title: 'Replacement', url: 'https://four.dev', workspaceId: ws2 }),
    ];
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 'p1',
      rightTabId: 'p2',
      activePane: 'left',
      activePaneIndex: 2,
      ratio: 0.33,
      secondaryRatio: 0.66,
      layout: 'cols-3',
      panes: [
        { tabId: 'p1', workspaceId: ws1 },
        { tabId: 'p2', workspaceId: ws1 },
        { tabId: 'p3', workspaceId: ws1 },
      ],
    };
    const { api, setPanes, setActivePane, activate } = createHarnessApi();

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={api}>
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreContext.Provider value={makeTabsCoreValue(tabs, 'p3', splitView, ws1)}>
                <I18nProvider>
                  <SplitViewBar />
                </I18nProvider>
              </TabsCoreContext.Provider>
            </SettingsCoreContext.Provider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    const thirdPicker = document.querySelector(
      'button[data-split-pane-picker="2"]'
    ) as HTMLButtonElement;
    expect(thirdPicker).not.toBeNull();
    await act(async () => {
      fireEvent.click(thirdPicker);
    });
    expect(setActivePane).not.toHaveBeenCalled();

    const searchInput = screen.getByPlaceholderText(tEn('split.searchTabsPlaceholder'));
    await act(async () => {
      fireEvent.change(searchInput, { target: { value: 'four.dev' } });
    });
    await act(async () => {
      fireEvent.keyDown(searchInput, { key: 'Enter' });
      await Promise.resolve();
    });

    expect(setPanes).toHaveBeenCalledWith([
      { tabId: 'p1', workspaceId: ws1 },
      { tabId: 'p2', workspaceId: ws1 },
      { tabId: 'p4', workspaceId: ws2 },
    ]);
    expect(activate).toHaveBeenCalledWith('p4');
  });

  it('wires nativeTransport splitView.setPanes to IPC split:set-panes', async () => {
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
              panes: [
                { tabId: 't-new', workspaceId: 'ws-default' },
                { tabId: 't-2', workspaceId: 'ws-default' },
              ],
            });
          });
        },
      },
    };

    const nativeApi = createNativeRustAPI(fakeWindow.ipc, fakeWindow);
    const nextSlots: SplitPaneSlot[] = [
      { tabId: 't-new', workspaceId: 'ws-default' },
      { tabId: 't-2', workspaceId: 'ws-default' },
    ];
    const result = await nativeApi.splitView.setPanes?.(nextSlots);
    expect(posted).toHaveLength(1);
    expect(posted[0]?.channel).toBe(IPC_INVOKE.SPLIT_SET_PANES);
    expect(posted[0]?.args).toEqual([nextSlots]);
    expect(result?.leftTabId).toBe('t-new');
  });

  it('supports previewFallback splitView.setPanes for updating pane slots', async () => {
    const api = createPreviewFallbackAPI();
    const snap0 = await api.app.getSnapshot();
    const ws1 = snap0.workspaces[0]!.id;
    const t1 = snap0.tabs[0]!;
    const t2 = await api.tabs.create({ url: 'https://two.example', workspaceId: ws1, activate: false });
    const t3 = await api.tabs.create({ url: 'https://three.example', workspaceId: ws1, activate: false });

    await api.splitView.enable(t1.id, t2.id);
    const updated = await api.splitView.setPanes?.([
      { tabId: t1.id, workspaceId: ws1 },
      { tabId: t3.id, workspaceId: ws1 },
    ]);
    expect(updated).toMatchObject({
      enabled: true,
      leftTabId: t1.id,
      rightTabId: t3.id,
    });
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
    const isSplitActive = isSplitViewShowingForTab(splitView, settingsTab.id);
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
