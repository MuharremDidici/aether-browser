// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  AiImageAttachment,
  BrowserSettings,
  PilotSkillManifest,
  Tab,
  WorkCanvas,
  WorkExpedition,
  WorkUpdatedPayload,
} from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import { WorkCanvasPage } from '../src/renderer/src/components/pages/WorkCanvasPage';
import { AiSkillsDrawer } from '../src/renderer/src/components/panels/ai/AiSkillsDrawer';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { AI_CHAT_STORAGE_KEY } from '../src/renderer/src/components/panels/ai/aiChatUtils';
import { buildNavigationPaletteActions } from '../src/renderer/src/components/command-palette/buildNavigationActions';

const SAMPLE_PNG_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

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

function TestHarness({
  api,
  tabs,
  activeTabId,
  settings,
  openInternalPage = vi.fn().mockResolvedValue(undefined),
  showToast = vi.fn(),
  children,
}: {
  api: AetherAPI;
  tabs: Tab[];
  activeTabId: string | null;
  settings?: Partial<BrowserSettings>;
  openInternalPage?: (page: string) => Promise<void>;
  showToast?: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  children: React.ReactNode;
}) {
  const activeTab = tabs.find((tab) => tab.id === activeTabId) ?? null;
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeTab?.workspaceId) ?? DEFAULT_WORKSPACES[0]!;
  const effectiveSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    personaPreset: 'ai-studio',
    aiPosture: 'pilot',
    aiProvider: 'ollama',
    aiModel: 'llama3.2',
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
        <ToastActionsContext.Provider value={{ showToast, dismissToast: vi.fn() }}>
          <TabsCoreContext.Provider
            value={{
              ready: true,
              tabs,
              workspaceTabs: tabs.filter((tab) => tab.workspaceId === activeWorkspace.id),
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
              openInternalPage,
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

describe('Faz 3: Aether Work, Pilot Skills, and Vision Attachments', () => {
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

  it('renders Pure-mode guard on WorkCanvasPage and navigates to AI settings', async () => {
    const api = createPreviewFallbackAPI();
    const openInternalPage = vi.fn().mockResolvedValue(undefined);

    render(
      <TestHarness
        api={api}
        tabs={[makeTab('tab-1', 'Alpha', 'https://alpha.example')]}
        activeTabId="tab-1"
        settings={{ aiPosture: 'pure' }}
        openInternalPage={openInternalPage}
      >
        <WorkCanvasPage />
      </TestHarness>
    );

    expect(screen.getByTestId('work-pure-locked')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /Open AI Settings/i }));
    await waitFor(() => {
      expect(openInternalPage).toHaveBeenCalledWith('aether://settings?section=ai');
    });
  });

  it('launches expedition, displays ws-pilot isolation badge, renders matrix citations safely, and exports Markdown', async () => {
    const baseApi = createPreviewFallbackAPI();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });

    const expedition: WorkExpedition = {
      id: 'exp-42',
      containerId: 'ws-pilot-exp-42',
      goal: 'Compare browsers',
      maxSteps: 8,
      stepsUsed: 3,
      status: 'completed',
      visitedOrigins: ['https://alpha.example', 'https://beta.example'],
      steps: [
        {
          stepIndex: 1,
          action: 'ExtractTab',
          targetUrl: 'https://alpha.example',
          summary: 'Extracted Alpha metrics',
          timestampUnix: 1_700_000_000,
        },
      ],
    };

    const canvas: WorkCanvas = {
      title: 'Browser Comparison',
      columns: ['RAM', 'Engine'],
      rows: [
        {
          entity: 'Alpha',
          cells: [
            {
              value: '155 MB',
              citations: [
                {
                  tabId: 'tab-1',
                  url: 'https://alpha.example/docs',
                  title: 'Alpha Docs',
                  quote: '155 MB working set',
                },
                {
                  tabId: 'tab-xss',
                  url: 'javascript:alert(1)',
                  title: 'Evil Script',
                  quote: 'blocked',
                },
              ],
            },
            {
              value: 'WebView2',
              citations: [],
            },
          ],
        },
      ],
      createdAtUnix: 1_700_000_000,
    };

    let workListener: ((payload: WorkUpdatedPayload) => void) | undefined;
    const workExpeditionStart = vi.fn().mockResolvedValue({ ok: true, expedition });
    const workCanvasGet = vi.fn().mockResolvedValue({
      ok: true,
      activeExpeditionId: null,
      expeditions: [],
      canvas: null,
    });
    const workCanvasExportMd = vi.fn().mockResolvedValue({
      ok: true,
      expeditionId: 'exp-42',
      title: 'Browser Comparison',
      markdown: '# Browser Comparison\n\n| Entity | RAM | Engine |\n| --- | --- | --- |',
    });
    const tabsActivate = vi.fn().mockResolvedValue(undefined);

    const api: AetherAPI = {
      ...baseApi,
      tabs: { ...baseApi.tabs, activate: tabsActivate },
      pilot: {
        ...baseApi.pilot!,
        workExpeditionStart,
        workCanvasGet,
        workCanvasExportMd,
      },
      on: {
        ...baseApi.on,
        workUpdated: (cb) => {
          workListener = cb;
          return () => {
            workListener = undefined;
          };
        },
      },
    };

    render(
      <TestHarness
        api={api}
        tabs={[
          makeTab('tab-1', 'Alpha Docs', 'https://alpha.example/docs'),
          makeTab('tab-2', 'Beta Specs', 'https://beta.example/specs'),
        ]}
        activeTabId="tab-1"
        settings={{ aiPosture: 'assist' }}
      >
        <WorkCanvasPage />
      </TestHarness>
    );

    const goalInput = screen.getByPlaceholderText(/Compare pricing/i);
    fireEvent.change(goalInput, { target: { value: 'Compare browsers' } });
    fireEvent.click(screen.getByRole('checkbox', { name: /Alpha Docs/i }));
    fireEvent.click(screen.getByRole('button', { name: /Start Expedition/i }));

    await waitFor(() => {
      expect(workExpeditionStart).toHaveBeenCalledWith({
        goal: 'Compare browsers',
        tabIds: ['tab-1'],
        maxSteps: 8,
      });
    });

    await act(async () => {
      workListener?.({
        expedition,
        canvas,
        expeditions: [expedition],
        activeExpeditionId: expedition.id,
      });
    });

    expect(screen.getByText('ws-pilot-exp-42')).toBeTruthy();
    expect(screen.getByText('3 / 8')).toBeTruthy();
    expect(screen.getByTestId('work-comparison-table')).toBeTruthy();
    expect(screen.getByText('155 MB')).toBeTruthy();
    expect(screen.getByText('WebView2')).toBeTruthy();

    const safeChip = screen.getByRole('button', { name: /Alpha Docs/i });
    const evilChip = screen.getByRole('button', { name: /Evil Script/i });
    expect((evilChip as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(evilChip);
    expect(tabsActivate).not.toHaveBeenCalled();

    fireEvent.click(safeChip);
    await waitFor(() => {
      expect(tabsActivate).toHaveBeenCalledWith('tab-1');
    });

    fireEvent.click(screen.getByRole('button', { name: /Export Markdown/i }));
    await waitFor(() => {
      expect(workCanvasExportMd).toHaveBeenCalledWith('exp-42');
      expect(writeText).toHaveBeenCalledWith(expect.stringContaining('# Browser Comparison'));
    });
    expect(screen.getByTestId('work-markdown-preview').textContent).toContain('Browser Comparison');
  });

  it('lists built-in skills, disables pilot-only skills in assist mode, runs, creates, and deletes custom skills', async () => {
    let skillsState: PilotSkillManifest[] = [
      {
        id: 'compare-tabs',
        name: 'Compare Open Tabs',
        description: 'Compare selected tabs',
        version: '1.0.0',
        maxSteps: 8,
        allowedTools: ['list_tabs', 'read_ax_tree'],
        promptTemplate: 'Compare: {{goal}}',
        requiredPosture: 'assist',
        minTierOverride: 0,
        builtIn: true,
      },
      {
        id: 'form-helper',
        name: 'Form Helper',
        description: 'Fill forms safely',
        version: '1.0.0',
        maxSteps: 6,
        allowedTools: ['read_ax_tree', 'type_text'],
        promptTemplate: 'Fill: {{goal}}',
        requiredPosture: 'pilot',
        minTierOverride: 2,
        builtIn: true,
      },
    ];

    const skillsList = vi.fn().mockImplementation(async () => ({
      ok: true,
      skills: [...skillsState],
    }));
    const skillsUpsert = vi.fn().mockImplementation(async (manifest: PilotSkillManifest) => {
      const saved = { ...manifest, builtIn: false };
      skillsState = [...skillsState.filter((s) => s.id !== saved.id), saved];
      return { ok: true, skill: saved, skills: [...skillsState] };
    });
    const skillsDelete = vi.fn().mockImplementation(async (id: string) => {
      skillsState = skillsState.filter((s) => s.id !== id);
      return { ok: true, deletedId: id, skills: [...skillsState] };
    });
    const skillsRun = vi.fn().mockResolvedValue({
      ok: true,
      kind: 'expedition',
      skillId: 'compare-tabs',
    });

    const baseApi = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...baseApi,
      pilot: {
        ...baseApi.pilot!,
        skillsList,
        skillsUpsert,
        skillsDelete,
        skillsRun,
      },
    };
    const onSkillExecuted = vi.fn();

    render(
      <AiSkillsDrawer
        api={api}
        activePosture="assist"
        activeTabId="tab-1"
        activeTabTitle="Alpha"
        onClose={vi.fn()}
        onSkillExecuted={onSkillExecuted}
        showToast={vi.fn()}
        tl={(_key, fallback) => fallback}
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Compare Open Tabs')).toBeTruthy();
      expect(screen.getByText('Form Helper')).toBeTruthy();
    });

    const requiresPilotBtn = screen.getByRole('button', { name: 'Requires Pilot' });
    expect((requiresPilotBtn as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'Run' }));
    await waitFor(() => {
      expect(skillsRun).toHaveBeenCalledWith({
        skillId: 'compare-tabs',
        goal: 'Compare Open Tabs: Alpha',
        tabId: 'tab-1',
      });
      expect(onSkillExecuted).toHaveBeenCalledTimes(1);
    });

    fireEvent.click(screen.getByRole('button', { name: /New Skill/i }));
    fireEvent.change(screen.getByLabelText(/Skill ID/i), { target: { value: 'custom-audit' } });
    fireEvent.change(screen.getByLabelText(/^Name$/i), { target: { value: 'Custom Audit' } });
    fireEvent.click(screen.getByRole('button', { name: /Save Skill/i }));

    await waitFor(() => {
      expect(skillsUpsert).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 'custom-audit',
          name: 'Custom Audit',
          minTierOverride: null,
          builtIn: false,
        })
      );
      expect(screen.getByText('Custom Audit')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'Delete: Custom Audit' }));
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));

    await waitFor(() => {
      expect(skillsDelete).toHaveBeenCalledWith('custom-audit');
      expect(screen.queryByText('Custom Audit')).toBeNull();
    });
  });

  it('captures tab screenshot, renders preview, forwards attachments to chatStream, removes attachment, and never persists base64 to localStorage', async () => {
    const baseApi = createPreviewFallbackAPI();
    const attachment: AiImageAttachment = {
      mimeType: 'image/png',
      base64Data: SAMPLE_PNG_BASE64,
      sourceTabId: 'tab-1',
      width: 1280,
      height: 720,
    };
    const captureTabScreenshot = vi.fn().mockResolvedValue({
      ok: true,
      attachment,
      isPrivate: false,
    });
    const chatStream = vi.fn().mockResolvedValue({
      ok: true,
      requestId: 'ai-vis-1',
      streaming: true,
      provider: 'ollama',
      model: 'llama3.2',
    });

    const api: AetherAPI = {
      ...baseApi,
      ai: {
        ...baseApi.ai,
        captureTabScreenshot,
        chatStream,
      },
    };

    render(
      <TestHarness
        api={api}
        tabs={[makeTab('tab-1', 'Docs', 'https://docs.example')]}
        activeTabId="tab-1"
        settings={{ aiPosture: 'assist' }}
      >
        <AiAssistantPanel />
      </TestHarness>
    );

    const captureBtn = screen.getByRole('button', { name: /Capture Page/i });
    fireEvent.click(captureBtn);

    await waitFor(() => {
      expect(captureTabScreenshot).toHaveBeenCalledWith('tab-1');
      expect(screen.getByTestId('ai-vision-strip')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: /Remove image 1/i }));
    await waitFor(() => {
      expect(screen.queryByTestId('ai-vision-strip')).toBeNull();
    });

    fireEvent.click(captureBtn);
    await waitFor(() => {
      expect(screen.getByTestId('ai-vision-strip')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: /Send/i }));
    await waitFor(() => {
      expect(chatStream).toHaveBeenCalledWith(
        expect.any(Array),
        expect.objectContaining({
          attachments: [attachment],
        })
      );
    });

    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    const persisted = localStorage.getItem(AI_CHAT_STORAGE_KEY) ?? '';
    expect(persisted).not.toContain(SAMPLE_PNG_BASE64);
  });

  it('returns null for AiAssistantPanel and hides Aether Work command palette action in Pure mode', () => {
    const api = createPreviewFallbackAPI();
    const { container } = render(
      <TestHarness
        api={api}
        tabs={[makeTab('tab-1', 'Docs', 'https://docs.example')]}
        activeTabId="tab-1"
        settings={{ aiPosture: 'pure' }}
      >
        <AiAssistantPanel />
      </TestHarness>
    );
    expect(container.innerHTML).toBe('');

    const commonArgs = {
      api,
      isWebPage: true,
      glanceEnabled: false,
      splitMaxPanes: 2,
      activeTab: makeTab('tab-1', 'Docs', 'https://docs.example'),
      activeTabId: 'tab-1',
      activeWorkspace: DEFAULT_WORKSPACES[0]!,
      splitViewShowing: false,
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left' as const, ratio: 0.5 },
      zenMode: false,
      lang: 'en',
      cmdCat: 'Commands',
      sc: () => undefined,
      t: (key: string) => key,
      toggleReaderMode: vi.fn().mockResolvedValue(undefined),
      openInternalPage: vi.fn().mockResolvedValue(undefined),
      setActivePopover: vi.fn(),
      setSidebarPanel: vi.fn(),
      setClearDataModalOpen: vi.fn(),
      setZenMode: vi.fn(),
      setVisualSwitcherOpen: vi.fn(),
      setQrModalOpen: vi.fn(),
      showToast: vi.fn(),
    };

    const pureActions = buildNavigationPaletteActions({
      ...commonArgs,
      settings: { ...DEFAULT_SETTINGS, aiPosture: 'pure' },
    });
    expect(pureActions.some((a) => a.id === 'cmd-work')).toBe(false);

    const assistActions = buildNavigationPaletteActions({
      ...commonArgs,
      settings: { ...DEFAULT_SETTINGS, aiPosture: 'assist' },
    });
    expect(assistActions.some((a) => a.id === 'cmd-work')).toBe(true);
  });

  it('keeps AiAssistantPanel.tsx under 1000 lines with exactly 2 Sparkles occurrences', () => {
    const panelPath = path.resolve(
      __dirname,
      '../src/renderer/src/components/panels/AiAssistantPanel.tsx'
    );
    const src = fs.readFileSync(panelPath, 'utf8');
    const lines = src.split(/\r?\n/).length;
    const sparklesCount = (src.match(/\bSparkles\b/g) ?? []).length;

    expect(lines).toBeLessThan(1000);
    expect(sparklesCount).toBe(2);
  });

  it('renders clickable product Link column, opens new tabs for distinct product URLs, activates exact matches, and blocks unsafe row URLs', async () => {
    const baseApi = createPreviewFallbackAPI();
    const tabsActivate = vi.fn().mockResolvedValue(undefined);
    const tabsCreate = vi.fn().mockResolvedValue({ id: 'tab-new' });
    const productNewUrl = 'https://www.trendyol.com/little-life/bisiklet-yaka-p-123';
    const productOpenUrl = 'https://www.trendyol.com/mini-ropa/geyik-tulum-p-456';
    const listingUrl = 'https://www.trendyol.com/kiz-bebek-tulum';

    const canvas: WorkCanvas = {
      title: 'Kız Bebek Tulumları',
      columns: ['Marka', 'Fiyat'],
      rows: [
        {
          entity: 'Little Life - Bisiklet Yaka',
          url: productNewUrl,
          cells: [
            {
              value: 'Little Life',
              citations: [
                {
                  tabId: 'tab-list',
                  url: productNewUrl,
                  title: 'Little Life - Bisiklet Yaka',
                  quote: '149,80 TL',
                },
              ],
            },
            { value: '149,80 TL', citations: [] },
          ],
        },
        {
          entity: 'Mini Ropa - Geyik Nakışlı',
          url: productOpenUrl,
          cells: [
            { value: 'Mini Ropa', citations: [] },
            { value: '749,90 TL', citations: [] },
          ],
        },
        {
          entity: 'Unsafe Item',
          url: 'javascript:alert(1)',
          cells: [
            { value: 'Evil', citations: [] },
            { value: '0 TL', citations: [] },
          ],
        },
      ],
      createdAtUnix: 1_700_000_000,
    };

    const api: AetherAPI = {
      ...baseApi,
      tabs: { ...baseApi.tabs, activate: tabsActivate, create: tabsCreate },
      pilot: {
        ...baseApi.pilot!,
        workCanvasGet: vi.fn().mockResolvedValue({
          ok: true,
          activeExpeditionId: 'exp-urls',
          expeditions: [],
          canvas,
        }),
      },
    };

    render(
      <TestHarness
        api={api}
        tabs={[
          makeTab('tab-list', 'Kız Bebek Tulum Modelleri', listingUrl),
          makeTab('tab-mini', 'Mini Ropa Ürün', productOpenUrl),
        ]}
        activeTabId="tab-list"
        settings={{ aiPosture: 'assist' }}
      >
        <WorkCanvasPage />
      </TestHarness>
    );

    await waitFor(() => {
      expect(screen.getByTestId('work-row-link-0')).toBeTruthy();
    });

    // Dedicated Link column header is shown.
    expect(screen.getByRole('columnheader', { name: 'Link' })).toBeTruthy();

    // Product URL differing from the open listing tab opens in a new active tab.
    fireEvent.click(screen.getByTestId('work-row-link-0'));
    await waitFor(() => {
      expect(tabsCreate).toHaveBeenCalledWith({ url: productNewUrl, activate: true });
    });
    expect(tabsActivate).not.toHaveBeenCalled();

    // Clicking the entity name button also opens the product URL directly.
    tabsCreate.mockClear();
    fireEvent.click(screen.getByRole('button', { name: /Little Life - Bisiklet Yaka/i }));
    await waitFor(() => {
      expect(tabsCreate).toHaveBeenCalledWith({ url: productNewUrl, activate: true });
    });

    // Product URL already open in a tab activates that exact tab instead of creating a duplicate.
    tabsCreate.mockClear();
    fireEvent.click(screen.getByTestId('work-row-link-1'));
    await waitFor(() => {
      expect(tabsActivate).toHaveBeenCalledWith('tab-mini');
    });
    expect(tabsCreate).not.toHaveBeenCalled();

    // Duplicate citation chip matching row.url is omitted in column 0.
    expect(screen.queryAllByRole('button', { name: /Little Life - Bisiklet Yaka/i })).toHaveLength(1);

    // Unsafe javascript: row URL is never rendered as a clickable link or entity button.
    expect(screen.queryByTestId('work-row-link-2')).toBeNull();
    expect(screen.queryByRole('button', { name: /Unsafe Item/i })).toBeNull();
    expect(screen.getByText('Unsafe Item')).toBeTruthy();
  });
});
