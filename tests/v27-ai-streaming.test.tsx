// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { IPC_EVENTS, IPC_INVOKE } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  AiStreamChunkPayload,
  AiStreamDonePayload,
  BrowserSettings,
  Tab,
} from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createNativeRustAPI,
  getChannelTimeoutMs,
  resetNativeTransportRefs,
  type NativeIpcWindow,
} from '../src/renderer/src/services/nativeTransport';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
} from '../src/renderer/src/store/contexts';
import { AiAssistantPanel } from '../src/renderer/src/components/panels/AiAssistantPanel';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    title: 'Example Docs',
    url: 'https://example.com/docs',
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

function AiPanelTestWrapper({
  children,
  api,
  tabs,
  activeTabId,
  settings,
  showToast = vi.fn(),
}: {
  children: React.ReactNode;
  api: AetherAPI;
  tabs?: Tab[];
  activeTabId?: string | null;
  settings?: Partial<BrowserSettings>;
  showToast?: NonNullable<React.ContextType<typeof ToastActionsContext>>['showToast'];
}) {
  const effectiveTabs = tabs ?? [makeTab()];
  const effectiveActiveId =
    activeTabId !== undefined ? activeTabId : (effectiveTabs[0]?.id ?? null);
  const activeTab = effectiveTabs.find((t) => t.id === effectiveActiveId) ?? null;
  const activeWorkspace =
    DEFAULT_WORKSPACES.find((w) => w.id === activeTab?.workspaceId) ?? DEFAULT_WORKSPACES[0]!;
  const effectiveSettings: BrowserSettings = {
    ...DEFAULT_SETTINGS,
    personaPreset: 'ai-studio',
    aiPosture: 'assist',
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
              tabs: effectiveTabs,
              workspaceTabs: effectiveTabs,
              activeTabId: effectiveActiveId,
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

describe('v2.7 AI Token-by-Token Streaming', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
    cleanup();
    resetNativeTransportRefs();
  });

  it('registers IPC streaming channels, 30s start-ack timeout, and nativeTransport event wiring', async () => {
    expect(IPC_INVOKE.AI_CHAT_STREAM).toBe('ai:chat-stream');
    expect(IPC_EVENTS.AI_STREAM_CHUNK).toBe('event:ai-stream-chunk');
    expect(IPC_EVENTS.AI_STREAM_DONE).toBe('event:ai-stream-done');
    expect(getChannelTimeoutMs(IPC_INVOKE.AI_CHAT_STREAM)).toBe(30_000);

    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const mockWin: NativeIpcWindow = {};
    const api = createNativeRustAPI(
      {
        postMessage(raw) {
          const msg = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          sent.push(msg);
          queueMicrotask(() => {
            mockWin.__aetherResolve?.(msg.id, true, {
              ok: true,
              requestId: 'req-native-1',
              streaming: true,
              provider: 'ollama',
              model: 'llama3.2',
            });
          });
        },
      },
      mockWin
    );

    const chunks: AiStreamChunkPayload[] = [];
    const dones: AiStreamDonePayload[] = [];
    const unsubChunk = api.on.aiStreamChunk((p) => chunks.push(p));
    const unsubDone = api.on.aiStreamDone((p) => dones.push(p));

    const ack = await api.ai.chatStream(
      [{ role: 'user', content: 'Hello' }],
      { tabId: 'tab-1', includePageContext: false, requestId: 'req-native-1' }
    );
    expect(ack).toMatchObject({ ok: true, requestId: 'req-native-1', streaming: true });
    expect(sent[0]?.channel).toBe('ai:chat-stream');

    mockWin.__aetherEmit?.('event:ai-stream-chunk', {
      requestId: 'req-native-1',
      delta: 'Hi ',
      fullText: 'Hi ',
      seq: 1,
    });
    mockWin.__aetherEmit?.('event:ai-stream-done', {
      requestId: 'req-native-1',
      ok: true,
      fullText: 'Hi there!',
      cancelled: false,
    });

    expect(chunks).toHaveLength(1);
    expect(chunks[0]?.delta).toBe('Hi ');
    expect(dones).toHaveLength(1);
    expect(dones[0]?.fullText).toBe('Hi there!');

    unsubChunk();
    unsubDone();
  });

  it('previewFallback streams incremental tokens and stops cleanly on ai.cancel', async () => {
    vi.useFakeTimers();
    const api = createPreviewFallbackAPI();
    const chunks: AiStreamChunkPayload[] = [];
    const dones: AiStreamDonePayload[] = [];
    const unsubChunk = api.on.aiStreamChunk((p) => chunks.push(p));
    const unsubDone = api.on.aiStreamDone((p) => dones.push(p));

    const start = await api.ai.chatStream(
      [{ role: 'user', content: 'Explain quantum computing' }],
      { requestId: 'prev-1' }
    );
    expect(start.ok).toBe(true);
    expect(start.streaming).toBe(true);

    await vi.advanceTimersByTimeAsync(60);
    expect(chunks.length).toBeGreaterThanOrEqual(2);
    expect(dones).toHaveLength(0);

    await api.ai.cancel('prev-1');
    expect(dones).toHaveLength(1);
    expect(dones[0]?.ok).toBe(false);
    expect(dones[0]?.cancelled).toBe(true);
    expect(dones[0]?.fullText.length).toBeGreaterThan(0);

    const chunkCountAtCancel = chunks.length;
    await vi.advanceTimersByTimeAsync(500);
    expect(chunks.length).toBe(chunkCountAtCancel);

    unsubChunk();
    unsubDone();
  });

  it('AiAssistantPanel renders live incremental chunks, hides Copy/Regenerate while streaming, and preserves partial text on Stop', async () => {
    const api = createPreviewFallbackAPI();
    let chunkCb: ((p: AiStreamChunkPayload) => void) | null = null;
    let doneCb: ((p: AiStreamDonePayload) => void) | null = null;
    let activeReqId = '';

    vi.spyOn(api.on, 'aiStreamChunk').mockImplementation((cb) => {
      chunkCb = cb;
      return () => {
        chunkCb = null;
      };
    });
    vi.spyOn(api.on, 'aiStreamDone').mockImplementation((cb) => {
      doneCb = cb;
      return () => {
        doneCb = null;
      };
    });
    vi.spyOn(api.ai, 'chatStream').mockImplementation(async (_msgs, opts) => {
      activeReqId = opts?.requestId ?? 'req-ui-1';
      return {
        ok: true,
        requestId: activeReqId,
        streaming: true,
        provider: 'ollama',
        model: 'llama3.2',
      };
    });
    const cancelSpy = vi.spyOn(api.ai, 'cancel').mockResolvedValue(true);
    const showToast = vi.fn();

    render(
      <AiPanelTestWrapper api={api} showToast={showToast}>
        <AiAssistantPanel />
      </AiPanelTestWrapper>
    );

    const textarea = screen.getByLabelText(
      translateCached('en', 'ai.placeholder')
    ) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: 'Stream a reply' } });
    fireEvent.submit(textarea.closest('form')!);

    await waitFor(() => expect(activeReqId).not.toBe(''));

    // Emit incremental tokens (coalesced via requestAnimationFrame)
    act(() => {
      chunkCb?.({
        requestId: activeReqId,
        delta: 'Hello ',
        fullText: 'Hello ',
        seq: 1,
      });
    });
    await waitFor(() => expect(screen.getByText('Hello')).toBeTruthy());
    // Action buttons hidden while streaming
    expect(screen.queryByRole('button', { name: translateCached('en', 'ai.copy') })).toBeNull();
    expect(
      screen.queryByRole('button', { name: translateCached('en', 'ai.regenerate') })
    ).toBeNull();

    act(() => {
      chunkCb?.({
        requestId: activeReqId,
        delta: 'world!',
        fullText: 'Hello world!',
        seq: 2,
      });
    });
    await waitFor(() => expect(screen.getByText('Hello world!')).toBeTruthy());

    // Stop mid-stream -> calls ai.cancel, preserves partial text, shows stoppedNotice, no error toast
    const stopBtn = screen.getAllByRole('button', { name: translateCached('en', 'ai.stop') })[0]!;
    fireEvent.click(stopBtn);
    expect(cancelSpy).toHaveBeenCalledWith(activeReqId);
    expect(screen.getByText('Hello world!')).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'ai.stoppedClientNotice'))).toBeTruthy();
    expect(showToast).not.toHaveBeenCalled();

    // Late terminal cancelled event from Rust does not duplicate errors
    act(() => {
      doneCb?.({
        requestId: activeReqId,
        ok: false,
        cancelled: true,
        fullText: 'Hello world!',
        error: 'Request cancelled',
      });
    });
    expect(showToast).not.toHaveBeenCalled();

    // Subsequent prompt completes cleanly and reveals Copy/Regenerate
    fireEvent.change(textarea, { target: { value: 'Second prompt' } });
    fireEvent.submit(textarea.closest('form')!);
    await waitFor(() => expect(cancelSpy).toHaveBeenCalledTimes(1));

    act(() => {
      chunkCb?.({
        requestId: activeReqId,
        delta: 'Complete answer',
        fullText: 'Complete answer',
        seq: 1,
      });
      doneCb?.({
        requestId: activeReqId,
        ok: true,
        fullText: 'Complete answer',
        cancelled: false,
      });
    });

    await waitFor(() => {
      expect(screen.getByText('Complete answer')).toBeTruthy();
      expect(
        screen.getAllByRole('button', { name: translateCached('en', 'ai.copy') }).length
      ).toBeGreaterThanOrEqual(1);
    });
  });

  it('isolates in-flight streams between Normal and Private sessions and supports streaming Summarize', async () => {
    const api = createPreviewFallbackAPI();
    let chunkCb: ((p: AiStreamChunkPayload) => void) | null = null;
    let doneCb: ((p: AiStreamDonePayload) => void) | null = null;
    const capturedIds: Array<{ reqId: string; summarizeLang?: string }> = [];

    vi.spyOn(api.on, 'aiStreamChunk').mockImplementation((cb) => {
      chunkCb = cb;
      return () => {
        chunkCb = null;
      };
    });
    vi.spyOn(api.on, 'aiStreamDone').mockImplementation((cb) => {
      doneCb = cb;
      return () => {
        doneCb = null;
      };
    });
    vi.spyOn(api.ai, 'chatStream').mockImplementation(async (_msgs, opts) => {
      const reqId = opts?.requestId ?? 'req-iso';
      capturedIds.push({ reqId, summarizeLang: opts?.summarizeLang });
      return {
        ok: true,
        requestId: reqId,
        streaming: true,
        provider: 'ollama',
        model: 'llama3.2',
      };
    });

    const normalTab = makeTab({ id: 'tab-n', isPrivate: false, url: 'https://docs.example' });
    const privateTab = makeTab({ id: 'tab-p', isPrivate: true, url: 'https://secret.example' });

    const { rerender } = render(
      <AiPanelTestWrapper api={api} tabs={[normalTab, privateTab]} activeTabId="tab-n">
        <AiAssistantPanel />
      </AiPanelTestWrapper>
    );

    // Click Summarize This Page -> invokes chatStream with summarizeLang
    const summarizeBtn = screen.getAllByRole('button', {
      name: translateCached('en', 'ai.summarizePage'),
    })[0]!;
    fireEvent.click(summarizeBtn);
    await waitFor(() => expect(capturedIds).toHaveLength(1));
    expect(capturedIds[0]?.summarizeLang).toBe('en');
    const normalReqId = capturedIds[0]!.reqId;

    // Switch to Private tab while Normal stream is in flight
    rerender(
      <AiPanelTestWrapper api={api} tabs={[normalTab, privateTab]} activeTabId="tab-p">
        <AiAssistantPanel />
      </AiPanelTestWrapper>
    );

    act(() => {
      chunkCb?.({
        requestId: normalReqId,
        delta: 'Normal-only summary chunk',
        fullText: 'Normal-only summary chunk',
        seq: 1,
      });
      doneCb?.({
        requestId: normalReqId,
        ok: true,
        fullText: 'Normal-only summary chunk',
        cancelled: false,
      });
    });

    // Private session must NOT render Normal session's streamed message
    expect(screen.queryByText('Normal-only summary chunk')).toBeNull();

    // Switch back to Normal tab -> streamed summary is present and finalized
    rerender(
      <AiPanelTestWrapper api={api} tabs={[normalTab, privateTab]} activeTabId="tab-n">
        <AiAssistantPanel />
      </AiPanelTestWrapper>
    );
    expect(screen.getByText('Normal-only summary chunk')).toBeTruthy();
  });
});
