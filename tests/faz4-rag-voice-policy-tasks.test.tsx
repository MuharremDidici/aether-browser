// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  BrowserSettings,
  PilotTaskEventPayload,
  RagQueryResult,
  ScheduledPilotTask,
  Tab,
  VoiceSessionState,
  VoiceTranscriptPayload,
} from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import { AiPhase4Card } from '../src/renderer/src/components/settings/ai-import/AiPhase4Card';
import { AiRagCitationsDrawer } from '../src/renderer/src/components/panels/ai/AiRagCitationsDrawer';
import { AiVoiceIndicator } from '../src/renderer/src/components/panels/ai/AiVoiceIndicator';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';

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
    memoryKB: 28_000,
    cpuPercent: 0.1,
    lastActiveAt: Date.now(),
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    ...overrides,
  };
}

function TestHarness({
  api,
  tabs = [makeTab('tab-1', 'Docs', 'https://docs.example.com')],
  activeTabId = 'tab-1',
  settings,
  showToast = vi.fn(),
  children,
}: {
  api: AetherAPI;
  tabs?: Tab[];
  activeTabId?: string | null;
  settings?: Partial<BrowserSettings>;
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

describe('Faz 4: Local Hybrid RAG, Local Voice, Unified Policy & Bounded Scheduled Tasks', () => {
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

  it('AiPhase4Card renders Pure-mode dormant notice and skips backend calls in Pure mode', async () => {
    const baseApi = createPreviewFallbackAPI();
    const voiceStatus = vi.fn().mockResolvedValue({ ok: true });
    const tasksList = vi.fn().mockResolvedValue({ ok: true, tasks: [] });
    const api: AetherAPI = {
      ...baseApi,
      voice: { ...baseApi.voice!, status: voiceStatus },
      pilot: { ...baseApi.pilot!, tasksList },
    };

    render(
      <TestHarness api={api} settings={{ aiPosture: 'pure' }}>
        <AiPhase4Card compact={false} />
      </TestHarness>
    );

    expect(screen.getByTestId('ai-phase4-pure-notice')).toBeTruthy();
    expect(screen.getByText(/completely dormant/i)).toBeTruthy();
    expect(voiceStatus).not.toHaveBeenCalled();
    expect(tasksList).not.toHaveBeenCalled();
  });

  it('AiPhase4Card wires RAG reindex/search/clear and Local-Only Whisper download/start/stop', async () => {
    const baseApi = createPreviewFallbackAPI();
    const sampleResults: RagQueryResult[] = [
      {
        docId: 'bm:1',
        bm25Score: 1.4,
        vectorScore: 0.72,
        rrfScore: 0.032,
        kind: 'bookmark',
        workspaceId: 'ws-default',
        updatedAtUnix: 1_700_000_000,
        citation: {
          tabId: '',
          url: 'https://rust-lang.org/learn',
          title: 'Rust Handbook',
          quote: 'Learn systems programming safely',
        },
      },
      {
        docId: 'bm:unsafe',
        bm25Score: 0.8,
        vectorScore: 0.5,
        rrfScore: 0.015,
        kind: 'bookmark',
        workspaceId: 'ws-default',
        updatedAtUnix: 1_700_000_000,
        citation: {
          tabId: '',
          url: 'javascript:alert(1)',
          title: 'Unsafe Link',
          quote: 'Must not expose open button',
        },
      },
    ];

    const reindex = vi.fn().mockResolvedValue({
      ok: true,
      indexedCount: 12,
      skippedPrivateCount: 3,
      updatedAtUnix: 1_700_000_100,
    });
    const search = vi.fn().mockResolvedValue({
      ok: true,
      query: 'rust',
      results: sampleResults,
      indexedCount: 12,
    });
    const clear = vi.fn().mockResolvedValue({ ok: true, cleared: true });

    let currentVoice: VoiceSessionState = {
      enabled: false,
      modelId: 'ggml-base.en.bin',
      capturing: false,
      localOnly: true,
      modelInstalled: false,
      binaryAvailable: true,
      modelPath: null,
      lastTranscript: null,
      error: null,
    };
    const voiceStatus = vi.fn().mockImplementation(async () => ({ ok: true, state: currentVoice }));
    const modelDownload = vi.fn().mockImplementation(async ({ modelId }: { modelId: string }) => {
      currentVoice = { ...currentVoice, modelId, modelInstalled: true };
      return { ok: true, installed: true, state: currentVoice };
    });
    const voiceStart = vi.fn().mockImplementation(async ({ modelId }: { modelId?: string }) => {
      currentVoice = {
        ...currentVoice,
        modelId: modelId ?? currentVoice.modelId,
        enabled: true,
        capturing: true,
      };
      return { ok: true, state: currentVoice };
    });
    const voiceStop = vi.fn().mockImplementation(async () => {
      currentVoice = { ...currentVoice, enabled: false, capturing: false };
      return { ok: true, state: currentVoice };
    });

    const api: AetherAPI = {
      ...baseApi,
      rag: { reindex, search, clear },
      voice: {
        status: voiceStatus,
        modelDownload,
        start: voiceStart,
        stop: voiceStop,
      },
    };

    render(
      <TestHarness api={api}>
        <AiPhase4Card compact={false} />
      </TestHarness>
    );

    expect(screen.getByText(/Local-Only · Zero cloud audio upload/i)).toBeTruthy();

    // RAG reindex, quick search, and clear
    fireEvent.click(screen.getByRole('button', { name: /Reindex Now/i }));
    await waitFor(() => expect(reindex).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByText(/Indexed documents: 12/i)).toBeTruthy());
    expect(screen.getByText(/Excluded private: 3/i)).toBeTruthy();

    fireEvent.change(screen.getByPlaceholderText(/Quick search local bookmarks/i), {
      target: { value: 'rust' },
    });
    fireEvent.click(screen.getByRole('button', { name: /^Search$/i }));
    await waitFor(() =>
      expect(search).toHaveBeenCalledWith({ query: 'rust', limit: 5 })
    );
    expect(screen.getByText('Rust Handbook')).toBeTruthy();
    // Unsafe javascript: citation must not render an Open button.
    expect(screen.getAllByRole('button', { name: /^Open$/i })).toHaveLength(1);

    // 2-step confirmation for Clear Index (cancel leaves index intact, confirm clears)
    fireEvent.click(screen.getByRole('button', { name: /Clear Index/i }));
    expect(clear).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /^Cancel$/i }));
    expect(clear).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /Clear Index/i }));
    expect(clear).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /Clear local RAG index\?/i }));
    await waitFor(() => expect(clear).toHaveBeenCalledTimes(1));

    // Whisper model download + honest local .wav file picker (no fake live mic toggle)
    fireEvent.click(screen.getByRole('button', { name: /Download Model/i }));
    await waitFor(() =>
      expect(modelDownload).toHaveBeenCalledWith({ modelId: 'ggml-base.en.bin' })
    );

    expect(screen.queryByRole('button', { name: /Start Dictation/i })).toBeNull();
    expect(screen.getByRole('button', { name: /Transcribe Local WAV/i })).toBeTruthy();

    const wavInput = document.querySelector('input[type="file"][accept=".wav,audio/wav"]') as HTMLInputElement;
    expect(wavInput).toBeTruthy();
    const fakeWavBytes = new Uint8Array([0x52, 0x49, 0x46, 0x46]);
    const wavFile = new File([fakeWavBytes], 'sample.wav', { type: 'audio/wav' });
    fireEvent.change(wavInput, { target: { files: [wavFile] } });

    await waitFor(() =>
      expect(voiceStart).toHaveBeenCalledWith({
        modelId: 'ggml-base.en.bin',
        audioWavBase64: expect.any(String),
      })
    );
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Stop Dictation/i })).toBeTruthy()
    );

    fireEvent.click(screen.getByRole('button', { name: /Stop Dictation/i }));
    await waitFor(() => expect(voiceStop).toHaveBeenCalledTimes(1));
  });

  it('AiPhase4Card manages scheduled tasks CRUD and renders PausedForCheckpoint banner on event', async () => {
    const baseApi = createPreviewFallbackAPI();
    let taskEventCb: ((payload: PilotTaskEventPayload) => void) | null = null;
    let tasks: ScheduledPilotTask[] = [
      {
        id: 'task-1',
        name: 'Docs Monitor',
        skillId: 'compare-tabs',
        scheduleExpr: 'every:30m',
        workspaceId: 'ws-default',
        maxSteps: 4,
        maxDurationSecs: 60,
        allowedOrigins: ['https://docs.example.com'],
        enabled: true,
        lastRunStatus: 'idle',
      },
    ];

    const tasksList = vi.fn().mockImplementation(async () => ({ ok: true, tasks }));
    const tasksUpsert = vi.fn().mockImplementation(async (input) => {
      const created: ScheduledPilotTask = {
        ...input,
        id: 'task-2',
        lastRunStatus: 'idle',
      };
      tasks = [...tasks, created];
      return { ok: true, task: created, tasks };
    });
    const tasksPause = vi.fn().mockImplementation(async ({ id, paused }: { id: string; paused: boolean }) => {
      tasks = tasks.map((t) =>
        t.id === id ? { ...t, enabled: !paused, lastRunStatus: paused ? 'paused' : 'idle' } : t
      );
      return { ok: true, task: tasks.find((t) => t.id === id), tasks };
    });
    const tasksDelete = vi.fn().mockImplementation(async (id: string) => {
      tasks = tasks.filter((t) => t.id !== id);
      return { ok: true, deleted: true, deletedId: id, tasks };
    });

    const api: AetherAPI = {
      ...baseApi,
      pilot: {
        ...baseApi.pilot!,
        tasksList,
        tasksUpsert,
        tasksPause,
        tasksDelete,
      },
      on: {
        ...baseApi.on,
        pilotTaskEvent: (cb) => {
          taskEventCb = cb;
          return () => {
            taskEventCb = null;
          };
        },
      },
    };

    render(
      <TestHarness api={api}>
        <AiPhase4Card compact={false} />
      </TestHarness>
    );

    await waitFor(() => expect(screen.getByText('Docs Monitor')).toBeTruthy());

    // Create task
    fireEvent.click(screen.getByRole('button', { name: /Add Task/i }));
    fireEvent.change(screen.getByPlaceholderText(/Daily docs digest/i), {
      target: { value: 'Daily Brief' },
    });
    fireEvent.change(screen.getByPlaceholderText(/summarize-page/i), {
      target: { value: 'research-brief' },
    });
    fireEvent.change(screen.getByPlaceholderText(/https:\/\/docs\.example\.com/i), {
      target: { value: 'https://example.com' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Save Task/i }));

    await waitFor(() =>
      expect(tasksUpsert).toHaveBeenCalledWith(
        expect.objectContaining({
          name: 'Daily Brief',
          skillId: 'research-brief',
          allowedOrigins: ['https://example.com'],
        })
      )
    );
    await waitFor(() => expect(screen.getByText('Daily Brief')).toBeTruthy());

    // Pause task
    fireEvent.click(screen.getByRole('button', { name: /Pause: Docs Monitor/i }));
    await waitFor(() =>
      expect(tasksPause).toHaveBeenCalledWith({ id: 'task-1', paused: true })
    );

    // Emit PausedForCheckpoint event
    act(() => {
      const pausedTask: ScheduledPilotTask = {
        ...tasks[0]!,
        lastRunStatus: 'paused-checkpoint',
        pendingCheckpointReason: 'Tier-2 FormInput requires human approval',
      };
      taskEventCb?.({
        event: 'paused-checkpoint',
        task: pausedTask,
        tasks: [pausedTask, ...tasks.slice(1)],
        reason: 'Tier-2 FormInput requires human approval',
      });
    });

    const banner = await screen.findByTestId('tasks-checkpoint-banner');
    expect(banner.textContent).not.toContain('PausedForCheckpoint');
    expect(banner.textContent).toContain('Awaiting Approval');
    expect(banner.textContent).toContain('Tier-2 FormInput requires human approval');

    // Delete task (two-step inline confirmation)
    fireEvent.click(screen.getByRole('button', { name: /Delete: Daily Brief/i }));
    fireEvent.click(screen.getByRole('button', { name: /Confirm delete: Daily Brief/i }));
    await waitFor(() => expect(tasksDelete).toHaveBeenCalledWith('task-2'));
    await waitFor(() => expect(screen.queryByText('Daily Brief')).toBeNull());
  });

  it('AiRagCitationsDrawer searches via rag.search, blocks javascript: links, and quotes citations', async () => {
    const baseApi = createPreviewFallbackAPI();
    const search = vi.fn().mockResolvedValue({
      ok: true,
      query: 'policy',
      indexedCount: 2,
      results: [
        {
          docId: 'safe-1',
          bm25Score: 1.8,
          vectorScore: 0.9,
          rrfScore: 0.033,
          kind: 'bookmark',
          workspaceId: 'ws-default',
          updatedAtUnix: 1_700_000_000,
          citation: {
            tabId: '',
            url: 'https://docs.example.com/policy',
            title: 'Unified Policy Spec',
            quote: 'Single engine governs Pilot and MCP',
          },
        },
        {
          docId: 'xss-1',
          bm25Score: 1.0,
          vectorScore: 0.5,
          rrfScore: 0.012,
          kind: 'history',
          workspaceId: 'ws-default',
          updatedAtUnix: 1_700_000_000,
          citation: {
            tabId: '',
            url: 'javascript:alert(document.domain)',
            title: 'Evil Entry',
            quote: 'Do not make clickable',
          },
        },
      ],
    });
    const api: AetherAPI = {
      ...baseApi,
      rag: { ...baseApi.rag!, search },
    };
    const onQuoteInPrompt = vi.fn();
    const onOpenLink = vi.fn();

    render(
      <AiRagCitationsDrawer
        api={api}
        isPrivateMode={false}
        onClose={vi.fn()}
        onQuoteInPrompt={onQuoteInPrompt}
        onOpenLink={onOpenLink}
        showToast={vi.fn()}
        tl={(_k, fallback) => fallback}
      />
    );

    fireEvent.change(screen.getByPlaceholderText(/Search bookmarks, history/i), {
      target: { value: 'policy' },
    });
    fireEvent.click(screen.getByRole('button', { name: /^Search$/i }));

    await waitFor(() =>
      expect(search).toHaveBeenCalledWith({ query: 'policy', limit: 8 })
    );

    // Clickable safe citation chip works.
    const safeChip = screen.getByRole('button', { name: 'Unified Policy Spec' });
    fireEvent.click(safeChip);
    expect(onOpenLink).toHaveBeenCalledWith('https://docs.example.com/policy');

    // Unsafe javascript: entry must NOT render as a button link.
    expect(screen.queryByRole('button', { name: 'Evil Entry' })).toBeNull();
    expect(screen.getByText('Evil Entry')).toBeTruthy();

    // Insert quote into prompt.
    const quoteButtons = screen.getAllByRole('button', { name: /Quote in Prompt/i });
    fireEvent.click(quoteButtons[0]!);
    expect(onQuoteInPrompt).toHaveBeenCalledWith(
      '> "Single engine governs Pilot and MCP"\nSource: Unified Policy Spec (https://docs.example.com/policy)'
    );
  });

  it('AiVoiceIndicator toggles local dictation and appends event:voice-transcript text into composer', async () => {
    const baseApi = createPreviewFallbackAPI();
    let transcriptCb: ((payload: VoiceTranscriptPayload) => void) | null = null;
    const start = vi.fn().mockResolvedValue({
      ok: true,
      state: {
        enabled: true,
        modelId: 'ggml-base.en.bin',
        capturing: true,
        localOnly: true,
        modelInstalled: true,
        binaryAvailable: true,
      },
    });
    const stop = vi.fn().mockResolvedValue({
      ok: true,
      state: {
        enabled: false,
        modelId: 'ggml-base.en.bin',
        capturing: false,
        localOnly: true,
        modelInstalled: true,
        binaryAvailable: true,
      },
    });

    const api: AetherAPI = {
      ...baseApi,
      voice: {
        ...baseApi.voice!,
        status: vi.fn().mockResolvedValue({
          ok: true,
          state: {
            enabled: false,
            modelId: 'ggml-base.en.bin',
            capturing: false,
            localOnly: true,
            modelInstalled: true,
            binaryAvailable: true,
          },
        }),
        start,
        stop,
      },
      on: {
        ...baseApi.on,
        voiceTranscript: (cb) => {
          transcriptCb = cb;
          return () => {
            transcriptCb = null;
          };
        },
      },
    };

    const ComposerWrapper = () => {
      const [input, setInput] = React.useState('Summary:');
      return (
        <div>
          <input aria-label="composer" value={input} onChange={(e) => setInput(e.target.value)} />
          <AiVoiceIndicator
            api={api}
            onTranscript={(text) => setInput((prev) => `${prev} ${text}`.trim())}
            showToast={vi.fn()}
            tl={(_k, fallback) => fallback}
          />
        </div>
      );
    };

    render(<ComposerWrapper />);

    const micBtn = screen.getByTestId('ai-voice-indicator');
    fireEvent.click(micBtn);
    await waitFor(() => expect(start).toHaveBeenCalledWith({ modelId: 'ggml-base.en.bin' }));
    expect(micBtn.getAttribute('aria-pressed')).toBe('true');

    fireEvent.click(micBtn);
    await waitFor(() => expect(stop).toHaveBeenCalledTimes(1));
    expect(micBtn.getAttribute('aria-pressed')).toBe('false');

    act(() => {
      transcriptCb?.({
        text: 'compare memory usage',
        final: true,
        modelId: 'ggml-base.en.bin',
        localOnly: true,
        timestampUnix: 1_700_000_000,
      });
    });

    expect((screen.getByLabelText('composer') as HTMLInputElement).value).toBe(
      'Summary: compare memory usage'
    );
  });

  it('AiAssistantPanel stays null in Pure mode and adheres to size and Sparkles invariants', () => {
    const api = createPreviewFallbackAPI();
    const { container } = render(
      <TestHarness api={api} settings={{ aiPosture: 'pure' }}>
        <AiAssistantPanel />
      </TestHarness>
    );
    expect(container.innerHTML).toBe('');

    const panelPath = path.resolve(
      process.cwd(),
      'src/renderer/src/components/panels/AiAssistantPanel.tsx'
    );
    const source = fs.readFileSync(panelPath, 'utf8');
    const lines = source.split(/\r?\n/).length;
    const sparklesCount = (source.match(/Sparkles/g) ?? []).length;

    expect(lines).toBeLessThan(1000);
    expect(sparklesCount).toBe(0);
  });
});
