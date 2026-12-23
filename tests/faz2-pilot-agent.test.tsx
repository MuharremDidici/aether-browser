// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { BrowserSettings, PilotRunState, PilotRunStatus, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';
import { PilotRunTimeline } from '../src/renderer/src/components/panels/ai/PilotRunTimeline';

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

function makeRunState(overrides: Partial<PilotRunState> = {}): PilotRunState {
  return {
    runId: 'pilot-run-1',
    tabId: 'tab-1',
    goal: 'Check latest release notes',
    stepsUsed: 2,
    maxSteps: 8,
    status: 'running',
    steps: [
      {
        stepIndex: 1,
        toolName: 'read_ax_tree',
        riskTier: 0,
        summary: 'Read accessibility tree',
        status: 'ok',
        timestampMs: 1_700_000_000_000,
      },
      {
        stepIndex: 2,
        toolName: 'click',
        riskTier: 1,
        summary: 'Clicked Releases link',
        status: 'ok',
        timestampMs: 1_700_000_001_000,
      },
    ],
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

describe('Faz 2 Pilot Agent UI', () => {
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

  it('renders PilotRunTimeline status pills, progress bar, T0-T3 badges, checkpoint banner, and Stop/Dismiss actions', () => {
    const tl = (_key: string, fallback: string) => fallback;
    const statuses: Array<{ status: PilotRunStatus; label: string; active: boolean }> = [
      { status: 'running', label: 'Running', active: true },
      { status: 'paused-checkpoint', label: 'Paused', active: true },
      { status: 'completed', label: 'Completed', active: false },
      { status: 'budget-exhausted', label: 'Budget reached', active: false },
      { status: 'cancelled', label: 'Cancelled', active: false },
      { status: 'failed', label: 'Failed', active: false },
    ];

    for (const entry of statuses) {
      const onCancel = vi.fn();
      const onDismiss = vi.fn();
      const run = makeRunState({
        status: entry.status,
        error: entry.status === 'failed' ? 'LLM endpoint unreachable' : undefined,
        steps: [
          { stepIndex: 1, toolName: 'read_ax_tree', riskTier: 0, summary: 'Read tree', status: 'ok', timestampMs: 1 },
          { stepIndex: 2, toolName: 'click', riskTier: 1, summary: 'Open tab', status: 'ok', timestampMs: 2 },
          { stepIndex: 3, toolName: 'type_text', riskTier: 2, summary: 'Type query', status: 'ok', timestampMs: 3 },
          { stepIndex: 4, toolName: 'click', riskTier: 3, summary: 'Submit payment', status: 'checkpoint', timestampMs: 4 },
        ],
        stepsUsed: 4,
        maxSteps: 8,
      });

      const { unmount } = render(
        <PilotRunTimeline run={run} onCancel={onCancel} onDismiss={onDismiss} tl={tl} />
      );

      expect(screen.getByText(entry.label)).toBeTruthy();

      const progressbar = screen.getByRole('progressbar');
      expect(progressbar.getAttribute('aria-valuenow')).toBe('4');
      expect(progressbar.getAttribute('aria-valuemax')).toBe('8');
      expect(screen.getByText('4 / 8')).toBeTruthy();

      expect(screen.getByText('T0')).toBeTruthy();
      expect(screen.getByText('T1')).toBeTruthy();
      expect(screen.getByText('T2')).toBeTruthy();
      expect(screen.getByText('T3')).toBeTruthy();

      if (entry.status === 'paused-checkpoint') {
        expect(screen.getByText('Awaiting approval in Checkpoint dialog')).toBeTruthy();
      } else {
        expect(screen.queryByText('Awaiting approval in Checkpoint dialog')).toBeNull();
      }

      if (entry.status === 'budget-exhausted') {
        expect(screen.getByText('Step budget reached before completion.')).toBeTruthy();
      }

      if (entry.status === 'failed') {
        expect(screen.getByText('LLM endpoint unreachable')).toBeTruthy();
      }

      if (entry.active) {
        fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
        expect(onCancel).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole('button', { name: 'Dismiss' })).toBeNull();
      } else {
        fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
        expect(onDismiss).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole('button', { name: 'Stop' })).toBeNull();
      }

      unmount();
    }
  });

  it('hides Pilot Agent toggle in assist posture and private mode, and shows it in pilot posture', () => {
    const api = createPreviewFallbackAPI();
    const publicTab = makeTab('tab-1', 'Docs', 'https://docs.example.com');
    const privateTab = makeTab('tab-priv', 'Secret', 'https://secret.example.com', { isPrivate: true });

    const { rerender } = render(
      <PanelHarness api={api} tabs={[publicTab]} activeTabId="tab-1" settings={{ aiPosture: 'assist' }}>
        <AiAssistantPanel />
      </PanelHarness>
    );
    expect(screen.queryByRole('button', { name: 'Pilot Agent' })).toBeNull();

    rerender(
      <PanelHarness api={api} tabs={[privateTab]} activeTabId="tab-priv" settings={{ aiPosture: 'pilot' }}>
        <AiAssistantPanel />
      </PanelHarness>
    );
    expect(screen.queryByRole('button', { name: 'Pilot Agent' })).toBeNull();

    rerender(
      <PanelHarness api={api} tabs={[publicTab]} activeTabId="tab-1" settings={{ aiPosture: 'pilot' }}>
        <AiAssistantPanel />
      </PanelHarness>
    );
    expect(screen.getByRole('button', { name: 'Pilot Agent' })).toBeTruthy();
  });

  it('submits Pilot runs with chosen step budget, cancels active run, and dedupes completed finalAnswer by runId', async () => {
    const api = createPreviewFallbackAPI();
    const stepListeners = new Set<(state: PilotRunState) => void>();
    const runStart = vi.fn(async (params: { goal: string; tabId?: string; maxSteps?: number }) => {
      const started = makeRunState({
        runId: 'pilot-run-dedupe',
        tabId: params.tabId ?? 'tab-1',
        goal: params.goal,
        stepsUsed: 0,
        maxSteps: params.maxSteps ?? 8,
        status: 'running',
        steps: [],
      });
      return { ok: true, run: started };
    });
    const runCancel = vi.fn(async (runId: string) => ({
      ok: true,
      cancelled: true,
      run: makeRunState({ runId, status: 'cancelled', error: 'Cancelled by user' }),
    }));

    const customApi: AetherAPI = {
      ...api,
      pilot: {
        ...api.pilot!,
        runStart,
        runCancel,
      },
      on: {
        ...api.on,
        pilotStepUpdated: (cb) => {
          stepListeners.add(cb);
          return () => stepListeners.delete(cb);
        },
      },
    };

    const tab = makeTab('tab-docs', 'Release Notes', 'https://releases.example.com');
    render(
      <PanelHarness api={customApi} tabs={[tab]} activeTabId="tab-docs" settings={{ aiPosture: 'pilot' }}>
        <AiAssistantPanel />
      </PanelHarness>
    );

    const toggle = screen.getByRole('button', { name: 'Pilot Agent' });
    expect(toggle.getAttribute('aria-pressed')).toBe('false');
    expect(screen.queryByRole('combobox', { name: 'Max Pilot steps' })).toBeNull();

    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-pressed')).toBe('true');

    const stepSelect = screen.getByRole('combobox', { name: 'Max Pilot steps' }) as HTMLSelectElement;
    const optionValues = Array.from(stepSelect.options).map((o) => o.value);
    expect(optionValues).toEqual(['4', '8', '12']);
    fireEvent.change(stepSelect, { target: { value: '12' } });
    expect(stepSelect.value).toBe('12');

    const composer = screen.getByRole('textbox') as HTMLTextAreaElement;
    fireEvent.change(composer, { target: { value: 'Find v2.0 changelog summary' } });
    fireEvent.click(screen.getByRole('button', { name: 'Send' }));

    await waitFor(() => {
      expect(runStart).toHaveBeenCalledWith({
        goal: 'Find v2.0 changelog summary',
        tabId: 'tab-docs',
        maxSteps: 12,
      });
    });

    await waitFor(() => {
      expect(screen.getByLabelText('Pilot agent run timeline')).toBeTruthy();
    });

    const completedPayload = makeRunState({
      runId: 'pilot-run-dedupe',
      tabId: 'tab-docs',
      goal: 'Find v2.0 changelog summary',
      stepsUsed: 2,
      maxSteps: 12,
      status: 'completed',
      finalAnswer: 'Version 2.0 shipped with faster startup.',
    });

    // Emit the same completed runId twice to verify deduplication.
    act(() => {
      for (const cb of stepListeners) cb(completedPayload);
    });
    act(() => {
      for (const cb of stepListeners) cb({ ...completedPayload });
    });

    await waitFor(() => {
      expect(screen.getAllByText('Version 2.0 shipped with faster startup.')).toHaveLength(1);
    });

    // Emit a new running state and test Stop button wiring.
    act(() => {
      for (const cb of stepListeners) {
        cb(
          makeRunState({
            runId: 'pilot-run-cancel',
            tabId: 'tab-docs',
            goal: 'Second run',
            status: 'running',
            stepsUsed: 1,
            maxSteps: 12,
          })
        );
      }
    });

    fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
    await waitFor(() => {
      expect(runCancel).toHaveBeenCalledWith('pilot-run-cancel');
    });
  });
});
