// @vitest-environment happy-dom
import React from 'react';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { BrowserSettings, MemoryFact, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import { buildOmniboxSuggestions } from '../src/renderer/src/components/omnibox/omniboxUtils';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { AiMemoryDrawer } from '../src/renderer/src/components/panels/ai/AiMemoryDrawer';
import en from '../src/renderer/src/i18n/locales/en';

function makeTab(id: string, title: string, url: string, overrides: Partial<Tab> = {}): Tab {
  return {
    id,
    title,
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
    zoomFactor: 1,
    memoryKB: 32_000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    ...overrides,
  };
}

function PanelHarness({
  api,
  tabs,
  activeTabId,
  settings,
  children,
}: {
  api: AetherAPI;
  tabs: Tab[];
  activeTabId: string | null;
  settings?: Partial<BrowserSettings>;
  children: React.ReactNode;
}) {
  const activeTab = tabs.find((tab) => tab.id === activeTabId) ?? null;
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeTab?.workspaceId) ?? DEFAULT_WORKSPACES[0]!;
  const effectiveSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    personaPreset: 'ai-studio',
    aiPosture: 'pilot',
    language: 'en',
    ...settings,
  };

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings: effectiveSettings,
          accentId: 'indigo',
          setAccentId: vi.fn(),
          customAccentHex: '#6366f1',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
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
        </ToastActionsContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('Faz 1 AI upgrades', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('generates Omnibox @ai and /ai suggestions only when aiEnabled is true and keeps ? forcing web search', () => {
    const wsMap = new Map(DEFAULT_WORKSPACES.map((ws) => [ws.id, ws]));
    const base = {
      bookmarks: [],
      tabs: [],
      activeTabId: null,
      activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
      activeWorkspace: DEFAULT_WORKSPACES[0]!,
      workspaceMap: wsMap,
      remoteSuggestions: [],
      defaultSearchEngineId: 'duckduckgo',
      customSearchEngines: [],
    };

    const atEnabled = buildOmniboxSuggestions({ ...base, query: '@ai summarize rust', aiEnabled: true });
    expect(atEnabled[0]?.type).toBe('ai');
    expect(atEnabled[0]?.url).toBe('summarize rust');
    expect(atEnabled[0]?.score).toBe(1600);

    const slashEnabled = buildOmniboxSuggestions({ ...base, query: '/ai explain ownership', aiEnabled: true });
    expect(slashEnabled[0]?.type).toBe('ai');
    expect(slashEnabled[0]?.url).toBe('explain ownership');

    const atDisabled = buildOmniboxSuggestions({ ...base, query: '@ai summarize rust', aiEnabled: false });
    expect(atDisabled.some((item) => item.type === 'ai')).toBe(false);

    const forcedSearch = buildOmniboxSuggestions({ ...base, query: '? @ai summarize rust', aiEnabled: true });
    expect(forcedSearch).toHaveLength(1);
    expect(forcedSearch[0]?.type).toBe('search');
    expect(forcedSearch[0]?.url).toContain(encodeURIComponent('@ai summarize rust'));
  });

  it('supports @tab multi-tab picker add/remove, caps at 4 tabs, and sends contextTabIds & includeMemory', async () => {
    const tabs = [
      makeTab('t1', 'Alpha Docs', 'https://alpha.example.com/docs'),
      makeTab('t2', 'Beta Spec', 'https://beta.example.com/spec'),
      makeTab('t3', 'Gamma Guide', 'https://gamma.example.com/guide'),
      makeTab('t4', 'Delta Notes', 'https://delta.example.com/notes'),
      makeTab('t5', 'Epsilon Extra', 'https://epsilon.example.com/extra'),
    ];
    const baseApi = createPreviewFallbackAPI();
    const chatStreamSpy = vi.fn<AetherAPI['ai']['chatStream']>(async () => ({
      ok: true,
      requestId: 'req-mt-1',
      streaming: true,
      provider: 'ollama',
      model: 'llama3.2',
    }));
    const api: AetherAPI = {
      ...baseApi,
      ai: { ...baseApi.ai, chatStream: chatStreamSpy },
    };

    render(
      <PanelHarness api={api} tabs={tabs} activeTabId="t1">
        <AiAssistantPanel />
      </PanelHarness>
    );

    const attachBtn = await screen.findByRole('button', { name: /Attach tab/i });
    const selectOption = async (labelRe: RegExp) => {
      if (attachBtn.getAttribute('aria-expanded') !== 'true') {
        fireEvent.click(attachBtn);
      }
      const listbox = await screen.findByRole('listbox', { name: /Select tabs for context/i });
      fireEvent.click(within(listbox).getByRole('option', { name: labelRe }));
    };

    await selectOption(/Alpha Docs/i);
    await selectOption(/Beta Spec/i);
    await selectOption(/Gamma Guide/i);
    await selectOption(/Delta Notes/i);

    fireEvent.click(attachBtn);
    const listboxAtCap = await screen.findByRole('listbox', { name: /Select tabs for context/i });
    const fifthOption = within(listboxAtCap).getByRole('option', { name: /Epsilon Extra/i });
    expect((fifthOption as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(attachBtn);

    const removeDelta = await screen.findByRole('button', { name: /Remove tab context: Delta Notes/i });
    fireEvent.click(removeDelta);
    expect(screen.queryByRole('button', { name: /Remove tab context: Delta Notes/i })).toBeNull();

    // Open memory drawer and turn off includeMemory before sending
    fireEvent.click(screen.getByRole('button', { name: /Memory/i }));
    const includeMemoryCheckbox = await screen.findByRole('checkbox', {
      name: /Inject saved memory into prompts/i,
    });
    expect(includeMemoryCheckbox.getAttribute('aria-checked')).toBe('true');
    fireEvent.click(includeMemoryCheckbox);
    expect(includeMemoryCheckbox.getAttribute('aria-checked')).toBe('false');

    const composer = screen.getByPlaceholderText(/Ask anything/i);
    fireEvent.change(composer, { target: { value: 'Compare these tabs' } });
    fireEvent.click(screen.getByRole('button', { name: /Send/i }));

    await waitFor(() => {
      expect(chatStreamSpy).toHaveBeenCalledTimes(1);
    });
    const callOptions = chatStreamSpy.mock.calls[0]?.[1];
    expect(callOptions?.contextTabIds).toEqual(['t1', 't2', 't3']);
    expect(callOptions?.includeMemory).toBe(false);
  });

  it('supports AiMemoryDrawer add, edit, delete forms and includeMemory toggle', async () => {
    const initialFact: MemoryFact = {
      id: 'mem-1',
      key: 'tone',
      value: 'concise',
      tags: ['style'],
      userVerified: true,
      createdAtUnix: 100,
      updatedAtUnix: 100,
    };
    const onSaveMemory = vi.fn(async () => true);
    const onDeleteMemory = vi.fn();
    const onChangeIncludeMemory = vi.fn();
    const t = (key: string) => en[key] ?? key;

    render(
      <AiMemoryDrawer
        memories={[initialFact]}
        loadingMemories={false}
        includeMemory={true}
        onChangeIncludeMemory={onChangeIncludeMemory}
        onClose={vi.fn()}
        onSaveMemory={onSaveMemory}
        onDeleteMemory={onDeleteMemory}
        t={t}
      />
    );

    const toggle = screen.getByRole('checkbox', { name: /Inject saved memory into prompts/i });
    fireEvent.click(toggle);
    expect(onChangeIncludeMemory).toHaveBeenCalledWith(false);

    // Add memory
    fireEvent.click(screen.getByRole('button', { name: en['pilot.memoryAdd']! }));
    fireEvent.change(screen.getByLabelText(en['pilot.memoryKey']!), { target: { value: 'lang' } });
    fireEvent.change(screen.getByLabelText(en['pilot.memoryValue']!), { target: { value: 'Turkish' } });
    fireEvent.change(screen.getByLabelText(en['pilot.memoryTags']!), {
      target: { value: 'locale, ui, locale' },
    });
    fireEvent.click(screen.getByRole('button', { name: en['common.save']! }));

    await waitFor(() => {
      expect(onSaveMemory).toHaveBeenCalledWith({
        key: 'lang',
        value: 'Turkish',
        tags: ['locale', 'ui'],
      });
    });

    // Edit memory
    fireEvent.click(screen.getByRole('button', { name: `${en['common.edit']}: tone` }));
    fireEvent.change(screen.getByLabelText(en['pilot.memoryValue']!), { target: { value: 'bulleted' } });
    fireEvent.click(screen.getByRole('button', { name: en['common.save']! }));

    await waitFor(() => {
      expect(onSaveMemory).toHaveBeenCalledWith({
        id: 'mem-1',
        key: 'tone',
        value: 'bulleted',
        tags: ['style'],
      });
    });

    // Delete memory (two-step inline confirmation)
    fireEvent.click(screen.getByRole('button', { name: `${en['pilot.memoryDelete']}: tone` }));
    expect(onDeleteMemory).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: en['common.delete']! }));
    expect(onDeleteMemory).toHaveBeenCalledWith('mem-1');
  });
});
