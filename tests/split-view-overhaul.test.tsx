// @vitest-environment happy-dom
import React, { act } from 'react';
void React;
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserSettings, SplitViewState, Tab, Workspace } from '@shared/types';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '../src/shared/constants';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { CapabilityGate } from '../src/renderer/src/store/CapabilityGate';
import {
  ApiContext,
  OverlayContext,
  SettingsCoreContext,
  TabsCoreContext,
} from '../src/renderer/src/store/contexts';
import type {
  OverlayContextValue,
  SettingsCoreContextValue,
  TabsCoreContextValue,
} from '../src/renderer/src/store/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { SplitViewBar } from '../src/renderer/src/components/SplitViewBar';
import { SplitViewStage } from '../src/renderer/src/shell/SplitViewStage';
import {
  buildReplacedPaneSlots,
  isSplitViewShowingForTab,
} from '../src/renderer/src/utils/splitView';

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 't1',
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
    workspaceId: 'ws-default',
    memoryKB: 0,
    cpuPercent: 0,
    lastActiveAt: Date.now(),
    lastTouchedAt: Date.now(),
    zoomFactor: 1,
    isPrivate: false,
    ...overrides,
  };
}

function renderSplitBar(opts: {
  tabs: Tab[];
  activeTab: Tab;
  splitView: SplitViewState;
  api?: AetherAPI;
}) {
  const api = opts.api ?? createPreviewFallbackAPI();
  const settingsValue: SettingsCoreContextValue = {
    settings: { ...DEFAULT_SETTINGS, personaPreset: 'ai-studio', aiPosture: 'assist' } as BrowserSettings,
    accentId: 'indigo',
    setAccentId: () => {},
    customAccentHex: '#6366f1',
    setCustomAccentHex: () => {},
  };
  const workspaces: Workspace[] = DEFAULT_WORKSPACES;
  const tabsValue: TabsCoreContextValue = {
    ready: true,
    tabs: opts.tabs,
    workspaceTabs: opts.tabs,
    activeTab: opts.activeTab,
    activeTabId: opts.activeTab.id,
    tabGroups: [],
    workspaces,
    activeWorkspaceId: workspaces[0]!.id,
    activeWorkspace: workspaces[0]!,
    splitView: opts.splitView,
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
  const overlayValue = {
    sidebarPanel: 'none',
    setSidebarPanel: () => {},
    toggleSidebarPanel: () => {},
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: () => {},
    activePopover: 'none',
    setActivePopover: () => {},
    focusOmnibox: () => {},
    commandPaletteOpen: false,
    setCommandPaletteOpen: () => {},
    findBarOpen: false,
    setFindBarOpen: () => {},
    clearDataModalOpen: false,
    setClearDataModalOpen: () => {},
    zenMode: false,
    setZenMode: () => {},
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: () => {},
    qrModalOpen: false,
    setQrModalOpen: () => {},
    regionCaptureOpen: false,
    setRegionCaptureOpen: () => {},
    lastScreenshot: null,
    setLastScreenshot: () => {},
    readerContent: null,
    setReaderContent: () => {},
    tabContextMenu: null,
    setTabContextMenu: () => {},
    hasOverlay: false,
    passwordPrompt: null,
    setPasswordPrompt: () => {},
    autofillState: null,
    setAutofillState: () => {},
    closeAllOverlays: () => {},
    registerDismissHandler: () => () => {},
    invalidateCutouts: () => {},
  } as OverlayContextValue;

  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider value={settingsValue}>
          <CapabilityGate>
            <TabsCoreContext.Provider value={tabsValue}>
              <OverlayContext.Provider value={overlayValue}>
                <I18nProvider>
                  <SplitViewBar />
                </I18nProvider>
              </OverlayContext.Provider>
            </TabsCoreContext.Provider>
          </CapabilityGate>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
  });

  return {
    container,
    unmount: () => {
      act(() => root.unmount());
      container.remove();
    },
  };
}

describe('Split View Overhaul (Visibility, Per-Pane Picker & Swap)', () => {
  const cleanups: Array<() => void> = [];

  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    while (cleanups.length > 0) cleanups.pop()?.();
  });

  it('hides SplitViewBar when a non-split tab is active and shows when a split pane tab is active', () => {
    const t1 = makeTab({ id: 't1', title: 'One', url: 'https://one.example' });
    const t2 = makeTab({ id: 't2', title: 'Two', url: 'https://two.example' });
    const t3 = makeTab({ id: 't3', title: 'Three', url: 'https://three.example' });
    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 't1',
      rightTabId: 't2',
      activePane: 'left',
      ratio: 0.5,
      layout: 'cols-2',
      panes: [
        { tabId: 't1', workspaceId: 'ws-default' },
        { tabId: 't2', workspaceId: 'ws-default' },
      ],
    };

    expect(isSplitViewShowingForTab(splitView, 't1')).toBe(true);
    expect(isSplitViewShowingForTab(splitView, 't2')).toBe(true);
    expect(isSplitViewShowingForTab(splitView, 't3')).toBe(false);

    const hiddenView = renderSplitBar({ tabs: [t1, t2, t3], activeTab: t3, splitView });
    cleanups.push(hiddenView.unmount);
    expect(hiddenView.container.innerHTML).toBe('');

    const visibleView = renderSplitBar({ tabs: [t1, t2, t3], activeTab: t1, splitView });
    cleanups.push(visibleView.unmount);
    expect(visibleView.container.textContent).toContain('One');
    expect(visibleView.container.textContent).toContain('Two');
  });

  it('buildReplacedPaneSlots replaces target pane or swaps cleanly when choosing an already-split tab', () => {
    const t1 = makeTab({ id: 't1', workspaceId: 'ws-default' });
    const t2 = makeTab({ id: 't2', workspaceId: 'ws-work' });
    const t3 = makeTab({ id: 't3', workspaceId: 'ws-research' });
    const current = [
      { tabId: 't1', workspaceId: 'ws-default' },
      { tabId: 't2', workspaceId: 'ws-work' },
    ];

    const replaced = buildReplacedPaneSlots(current, 1, 't3', [t1, t2, t3]);
    expect(replaced).toEqual([
      { tabId: 't1', workspaceId: 'ws-default' },
      { tabId: 't3', workspaceId: 'ws-research' },
    ]);

    const swapped = buildReplacedPaneSlots(current, 1, 't1', [t1, t2, t3]);
    expect(swapped).toEqual([
      { tabId: 't2', workspaceId: 'ws-work' },
      { tabId: 't1', workspaceId: 'ws-default' },
    ]);
  });

  it('opens per-pane picker popover, switches pane page via setPanes, and opens New Tab in pane', async () => {
    const t1 = makeTab({ id: 't1', title: 'Alpha', url: 'https://alpha.test' });
    const t2 = makeTab({ id: 't2', title: 'Beta', url: 'https://beta.test' });
    const t3 = makeTab({ id: 't3', title: 'Gamma', url: 'https://gamma.test' });
    const createdTab = makeTab({ id: 't4', title: 'New Tab', url: 'aether://newtab' });

    const api = createPreviewFallbackAPI();
    const setPanesSpy = vi.fn(async () => ({
      enabled: true,
      leftTabId: 't1',
      rightTabId: 't3',
      activePane: 'right' as const,
      ratio: 0.5,
    }));
    const activateSpy = vi.fn(async () => {});
    const createSpy = vi.fn(async () => createdTab);
    api.splitView.setPanes = setPanesSpy;
    api.tabs.activate = activateSpy;
    api.tabs.create = createSpy;

    const splitView: SplitViewState = {
      enabled: true,
      leftTabId: 't1',
      rightTabId: 't2',
      activePane: 'left',
      ratio: 0.5,
      layout: 'cols-2',
      panes: [
        { tabId: 't1', workspaceId: 'ws-default' },
        { tabId: 't2', workspaceId: 'ws-default' },
      ],
    };

    const view = renderSplitBar({ tabs: [t1, t2, t3], activeTab: t1, splitView, api });
    cleanups.push(view.unmount);

    const rightPickerBtn = view.container.querySelector(
      'button[data-split-pane-picker="1"]'
    ) as HTMLButtonElement | null;
    expect(rightPickerBtn).not.toBeNull();

    await act(async () => {
      rightPickerBtn?.click();
    });

    const gammaBtn = Array.from(document.body.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Gamma')
    );
    expect(gammaBtn).toBeDefined();

    await act(async () => {
      gammaBtn?.click();
    });

    expect(setPanesSpy).toHaveBeenCalledWith([
      { tabId: 't1', workspaceId: 'ws-default' },
      { tabId: 't3', workspaceId: 'ws-default' },
    ]);
    expect(activateSpy).toHaveBeenCalledWith('t3');

    // Re-open picker and click "New tab in this pane"
    await act(async () => {
      rightPickerBtn?.click();
    });
    const newTabBtn = Array.from(document.body.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('New tab in this pane')
    );
    expect(newTabBtn).toBeDefined();

    await act(async () => {
      newTabBtn?.click();
    });

    expect(createSpy).toHaveBeenCalledWith({
      workspaceId: 'ws-default',
      isPrivate: false,
      activate: false,
    });
    expect(setPanesSpy).toHaveBeenLastCalledWith([
      { tabId: 't1', workspaceId: 'ws-default' },
      { tabId: 't4', workspaceId: 'ws-default' },
    ]);
    expect(activateSpy).toHaveBeenLastCalledWith('t4');
  });

  it('renders opaque split backdrops and dividers in both 2-col and multi-pane modes', () => {
    const t1 = makeTab({ id: 't1', title: 'YouTube', url: 'https://youtube.com' });
    const t2 = makeTab({ id: 't2', title: 'Stitch', url: 'https://stitch.withgoogle.com' });
    const t3 = makeTab({ id: 't3', title: 'Docs', url: 'https://docs.example' });
    const api = createPreviewFallbackAPI();
    const settingsValue: SettingsCoreContextValue = {
      settings: { ...DEFAULT_SETTINGS, personaPreset: 'ai-studio', aiPosture: 'assist' } as BrowserSettings,
      accentId: 'indigo',
      setAccentId: () => {},
      customAccentHex: '#6366f1',
      setCustomAccentHex: () => {},
    };
    const viewportRef = { current: null as HTMLDivElement | null };

    const renderStage = (splitView: SplitViewState, slots: Array<{ paneIndex: number; tab: Tab | null }>) => {
      const container = document.createElement('div');
      document.body.appendChild(container);
      const root = createRoot(container);
      act(() => {
        root.render(
          <ApiContext.Provider value={api}>
            <SettingsCoreContext.Provider value={settingsValue}>
              <CapabilityGate>
                <I18nProvider>
                  <SplitViewStage
                    edgeToEdge={false}
                    useFramedCanvas={true}
                    isPrivateMode={false}
                    isFullScreen={false}
                    isSplitActive={true}
                    splitView={splitView}
                    splitPaneSlots={slots}
                    activeTab={t1}
                    leftSplitTab={t1}
                    rightSplitTab={t2}
                    showInternalPage={false}
                    readerContent={null}
                    viewportRef={viewportRef}
                    bindViewportRef={(node) => {
                      viewportRef.current = node;
                    }}
                  />
                </I18nProvider>
              </CapabilityGate>
            </SettingsCoreContext.Provider>
          </ApiContext.Provider>
        );
      });
      cleanups.push(() => {
        act(() => root.unmount());
        container.remove();
      });
      return container;
    };

    const twoCol = renderStage(
      {
        enabled: true,
        leftTabId: 't1',
        rightTabId: 't2',
        activePane: 'left',
        ratio: 0.5,
        layout: 'cols-2',
        panes: [
          { tabId: 't1', workspaceId: 'ws-default' },
          { tabId: 't2', workspaceId: 'ws-default' },
        ],
      },
      [
        { paneIndex: 0, tab: t1 },
        { paneIndex: 1, tab: t2 },
      ]
    );
    const mainTwoCol = twoCol.querySelector('main');
    expect(mainTwoCol?.getAttribute('data-aether-split-backdrop')).toBe('true');
    expect(mainTwoCol?.className).toContain('bg-[var(--aether-bg)]');
    const twoColGutter = twoCol.querySelector('[data-split-gutter="cols-2"]');
    expect(twoColGutter).not.toBeNull();
    expect(twoColGutter?.className).toContain('bg-[var(--aether-bg)]');
    expect(twoColGutter?.className).not.toContain('bg-chrome-bg/80');
    expect(twoColGutter?.className).not.toContain('hover:bg-accent/25');
    expect(twoColGutter?.className).not.toContain('focus-visible:bg-accent/35');

    const threeCol = renderStage(
      {
        enabled: true,
        leftTabId: 't1',
        rightTabId: 't2',
        activePane: 'left',
        ratio: 0.33,
        secondaryRatio: 0.66,
        layout: 'cols-3',
        panes: [
          { tabId: 't1', workspaceId: 'ws-default' },
          { tabId: 't2', workspaceId: 'ws-default' },
          { tabId: 't3', workspaceId: 'ws-default' },
        ],
      },
      [
        { paneIndex: 0, tab: t1 },
        { paneIndex: 1, tab: t2 },
        { paneIndex: 2, tab: t3 },
      ]
    );
    const multiGutters = threeCol.querySelectorAll('[data-split-gutter]');
    expect(multiGutters.length).toBe(2);
    for (const gutter of Array.from(multiGutters)) {
      expect(gutter.className).toContain('bg-[var(--aether-bg)]');
      expect(gutter.className).not.toContain('bg-chrome-bg/80');
      expect(gutter.className).not.toContain('hover:bg-accent/25');
      expect(gutter.className).not.toContain('focus-visible:bg-accent/35');
    }
  });
});
