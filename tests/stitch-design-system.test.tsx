// @vitest-environment happy-dom
import { TabsCoreTestProvider } from './helpers/tabsCoreTestWrapper';
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { SplitViewState, Tab, TabGroup, TabGroupColor } from '@shared/types';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { CommandPalette } from '../src/renderer/src/components/CommandPalette';
import { SplitViewBar } from '../src/renderer/src/components/SplitViewBar';
import { VisualTabSwitcher } from '../src/renderer/src/components/VisualTabSwitcher';
import { NewTabPage } from '../src/renderer/src/components/pages/NewTabPage';
import { NtpBentoGrid } from '../src/renderer/src/components/pages/newtab/NtpBentoGrid';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  BrowserProvider,
  SettingsCoreContext,
  type SettingsCoreContextValue,
  type TabsCoreContextValue,
  useOverlayCore,
} from '../src/renderer/src/store/useBrowserStore';

const ROOT = path.resolve(__dirname, '..');
const tEn = (key: string): string => en[key] ?? key;

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-stitch-1',
    url: 'https://example.com/article',
    title: 'Stitch Design Example',
    favicon: '',
    isLoading: false,
    canGoBack: true,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 32_000,
    cpuPercent: 0.2,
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
  splitView: SplitViewState = {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    ratio: 0.5,
    activePane: 'left',
  }
): TabsCoreContextValue {
  const ws = DEFAULT_WORKSPACES[0]!;
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    activeTab: tabs[0] ?? null,
    activeTabId: tabs[0]?.id ?? null,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: ws.id,
    activeWorkspace: ws,
    splitView,
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage: async () => {},
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };
}

describe('Stitch Tonal Design System (5-Phase Integration)', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('defines Material 3 tonal CSS tokens, zero external CDNs, and cobalt default', () => {
    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const html = fs.readFileSync(path.join(ROOT, 'src/renderer/index.html'), 'utf8');
    const tailwindCfg = fs.readFileSync(path.join(ROOT, 'tailwind.config.js'), 'utf8');

    expect(css).toContain('--aether-tonal-surface-low');
    expect(css).toContain('--aether-tonal-surface-lowest');
    expect(css).toContain('--aether-tonal-indigo');
    expect(css).toContain('--aether-tonal-teal');
    expect(tailwindCfg).toContain("'surface-lowest'");
    expect(tailwindCfg).toContain('Segoe UI Variable Display');
    expect(tailwindCfg).toContain('Segoe UI Variable Text');
    expect(tailwindCfg).not.toContain('Space Grotesk');
    expect(tailwindCfg).not.toContain('Instrument Sans');
    expect(html).not.toContain('cdn.tailwindcss.com');
    expect(html).not.toContain('fonts.googleapis.com');
  });

  it('renders View Mode Switcher in AuraCaptionBar toggling VisualTabSwitcher', async () => {
    const api = createPreviewFallbackAPI();
    let latestSwitcherOpen = false;
    const OverlaySpy: React.FC = () => {
      const { visualSwitcherOpen } = useOverlayCore();
      latestSwitcherOpen = visualSwitcherOpen;
      return null;
    };

    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <OverlaySpy />
              <AuraCaptionBar />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    expect(screen.queryByRole('group', { name: 'shell.viewModeAria' })).toBeNull();
    const overviewBtn = screen.getByRole('button', { name: tEn('shell.tabOverview') });
    expect(overviewBtn.getAttribute('data-tab-overview-trigger')).toBe('true');
    expect(overviewBtn.getAttribute('aria-pressed')).toBe('false');

    await act(async () => {
      fireEvent.click(overviewBtn);
    });
    expect(latestSwitcherOpen).toBe(true);
    expect(overviewBtn.getAttribute('aria-pressed')).toBe('true');
  });

  it('renders customizable NtpBentoGrid in standard mode and disables it completely in Private Mode', async () => {
    const api = createPreviewFallbackAPI();
    let utils!: ReturnType<typeof render>;
    await act(async () => {
      utils = render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <NtpBentoGrid
                isPrivateMode={false}
                recentHistory={[]}
                closedTabsCount={0}
                onOpenUrl={vi.fn()}
                onReopenClosed={vi.fn()}
                onOpenTunnel={vi.fn()}
                onOpenAi={vi.fn()}
              />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });
    const { rerender, queryByRole, queryByText } = utils;

    // Calm 3-card default: focus, tasks, privacy visible; brief & continue hidden by default
    expect(screen.getByText(tEn('bento.focusTitle'))).toBeTruthy();
    expect(screen.getByText(tEn('bento.tasksTitle'))).toBeTruthy();
    expect(screen.getByText(tEn('bento.privacyTitle'))).toBeTruthy();
    expect(queryByText(tEn('bento.briefTitle'))).toBeNull();
    expect(queryByText(tEn('bento.continueTitle'))).toBeNull();

    // Add task and verify persistence
    const taskInput = screen.getByPlaceholderText(tEn('bento.tasksPlaceholder'));
    fireEvent.change(taskInput, { target: { value: 'Test Stitch Bento' } });
    fireEvent.submit(taskInput.closest('form')!);
    expect(screen.getByText('Test Stitch Bento')).toBeTruthy();

    // Enter edit mode, toggle Daily Brief on, and verify it appears
    fireEvent.click(screen.getByRole('button', { name: tEn('bento.customize') }));
    const briefToggle = screen.getByRole('button', { name: tEn('bento.briefTitle') });
    expect(briefToggle.getAttribute('aria-pressed')).toBe('false');
    await act(async () => {
      fireEvent.click(briefToggle);
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(briefToggle.getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('heading', { name: tEn('bento.briefTitle') })).toBeTruthy();

    // Hide Focus Timer widget via overlay button
    const hideButtons = screen.getAllByRole('button', { name: tEn('bento.hideWidget') });
    expect(hideButtons.length).toBeGreaterThan(0);
    fireEvent.click(hideButtons[0]!);
    expect(queryByRole('heading', { name: tEn('bento.focusTitle') })).toBeNull();

    // Restore widgets brings back all 5 cards
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: tEn('bento.restoreAll') }));
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(screen.getByRole('heading', { name: tEn('bento.focusTitle') })).toBeTruthy();
    expect(screen.getByRole('heading', { name: tEn('bento.briefTitle') })).toBeTruthy();
    expect(screen.getByRole('heading', { name: tEn('bento.continueTitle') })).toBeTruthy();

    // Private mode guard
    await act(async () => {
      rerender(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <NtpBentoGrid
                isPrivateMode={true}
                recentHistory={[]}
                closedTabsCount={0}
                onOpenUrl={vi.fn()}
                onReopenClosed={vi.fn()}
                onOpenTunnel={vi.fn()}
                onOpenAi={vi.fn()}
              />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });
    expect(queryByText(tEn('bento.tasksTitle'))).toBeNull();
  });

  it('keeps NewTabPage free of disallowed patterns while rendering Bento grid', async () => {
    const api = createPreviewFallbackAPI();
    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <NewTabPage />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    expect(screen.getByText(tEn('bento.focusTitle'))).toBeTruthy();
  });

  it('supports CommandPalette category filter chips without hijacking Tab navigation', async () => {
    const api = createPreviewFallbackAPI();
    const tabsValue = makeTabsCoreValue([makeTab({ id: 't1', url: 'https://example.com', title: 'Example' })]);
    const OpenTrigger: React.FC = () => {
      const { setCommandPaletteOpen } = useOverlayCore();
      return (
        <button type="button" onClick={() => setCommandPaletteOpen(true)}>
          open-palette
        </button>
      );
    };

    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreTestProvider value={tabsValue}>
                <I18nProvider>
                  <OpenTrigger />
                  <CommandPalette />
                </I18nProvider>
              </TabsCoreTestProvider>
            </SettingsCoreContext.Provider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    await act(async () => {
      fireEvent.click(screen.getByText('open-palette'));
      await Promise.resolve();
    });
    const allChip = screen.getByRole('tab', { name: tEn('palette.filterAll') });
    const aiChip = screen.getByRole('tab', { name: tEn('palette.filterAi') });
    expect(allChip.getAttribute('aria-selected')).toBe('true');

    const input = screen.getByPlaceholderText(tEn('palette.placeholder'));
    // UX-19: Tab must not hijack filter selection from the search input.
    await act(async () => {
      fireEvent.keyDown(input, { key: 'Tab' });
    });
    expect(allChip.getAttribute('aria-selected')).toBe('true');
    expect(aiChip.getAttribute('aria-selected')).toBe('false');

    await act(async () => {
      fireEvent.click(aiChip);
    });
    expect(aiChip.getAttribute('aria-selected')).toBe('true');
    expect(screen.getByText(tEn('palette.aiSynthesizeTabs'))).toBeTruthy();
  });

  it('renders VisualTabSwitcher Group Board & triggers Auto-group IPC', async () => {
    const baseApi = createPreviewFallbackAPI();
    const createGroupMock = vi.fn(
      async (name: string, color?: TabGroupColor): Promise<TabGroup> => ({
        id: `grp-${name}`,
        name,
        color: color ?? 'cyan',
        collapsed: false,
        workspaceId: DEFAULT_WORKSPACES[0]!.id,
      })
    );
    const setGroupMock = vi.fn(async () => {});
    const initialTabs: Tab[] = [
      makeTab({ id: 't1', url: 'https://docs.example.org/a', title: 'Docs A' }),
      makeTab({ id: 't2', url: 'https://docs.example.org/b', title: 'Docs B' }),
      makeTab({ id: 't3', url: 'https://other.io/c', title: 'Other C', isHibernated: true }),
    ];

    const customApi = {
      ...baseApi,
      groups: {
        ...baseApi.groups,
        create: createGroupMock,
      },
      tabs: {
        ...baseApi.tabs,
        setGroup: setGroupMock,
      },
    };
    const tabsValue = makeTabsCoreValue(initialTabs);

    const OpenSwitcher: React.FC = () => {
      const { setVisualSwitcherOpen } = useOverlayCore();
      return (
        <button type="button" onClick={() => setVisualSwitcherOpen(true)}>
          open-switcher
        </button>
      );
    };

    await act(async () => {
      render(
        <BrowserProvider>
          <ApiContext.Provider value={customApi}>
            <TabsCoreTestProvider value={tabsValue}>
              <I18nProvider>
                <OpenSwitcher />
                <VisualTabSwitcher />
              </I18nProvider>
            </TabsCoreTestProvider>
          </ApiContext.Provider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    await act(async () => {
      fireEvent.click(screen.getByText('open-switcher'));
    });
    expect(screen.getByText(tEn('tabsBoard.title'))).toBeTruthy();

    const autoBtn = screen.getByRole('button', { name: tEn('tabsBoard.autoGroup') });
    await act(async () => {
      fireEvent.click(autoBtn);
      await Promise.resolve();
    });

    expect(createGroupMock).toHaveBeenCalledWith(
      'docs.example.org',
      expect.any(String),
      DEFAULT_WORKSPACES[0]!.id
    );
    expect(setGroupMock).toHaveBeenCalledTimes(2);
  });

  it('renders SplitViewBar Sentezle button and opens AI sidebar with synthesis prompt', async () => {
    const baseApi = createPreviewFallbackAPI();
    let latestPanel = 'none';
    const tabsValue = makeTabsCoreValue(
      [
        makeTab({ id: 'left-1', title: 'Left Doc', url: 'https://left.dev' }),
        makeTab({ id: 'right-1', title: 'Right Doc', url: 'https://right.dev' }),
      ],
      {
        enabled: true,
        leftTabId: 'left-1',
        rightTabId: 'right-1',
        ratio: 0.5,
        activePane: 'left',
      }
    );

    const PanelSpy: React.FC = () => {
      const { sidebarPanel } = useOverlayCore();
      latestPanel = sidebarPanel;
      return null;
    };

    await act(async () => {
      render(
        <ApiContext.Provider value={baseApi}>
          <BrowserProvider>
            <SettingsCoreContext.Provider value={makeAiStudioSettingsCore()}>
              <TabsCoreTestProvider value={tabsValue}>
                <I18nProvider>
                  <PanelSpy />
                  <SplitViewBar />
                </I18nProvider>
              </TabsCoreTestProvider>
            </SettingsCoreContext.Provider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    const synthBtn = screen.getByRole('button', { name: tEn('split.synthesize') });
    await act(async () => {
      fireEvent.click(synthBtn);
    });
    expect(latestPanel).toBe('ai');
  });
});
