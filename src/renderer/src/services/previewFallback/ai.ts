import type { AetherAPI } from '@shared/ipc';
import type {
  AiPosture,
  MemoryFact,
  PilotBoostResult,
  PilotRunState,
  PilotTidyResult,
  TabGroupColor,
} from '@shared/types';
import { getHostname } from '../../utils/format';
import type { ActiveAiStreamEntry, PreviewFallbackState } from './state';

export type PreviewAiDomain = Pick<AetherAPI, 'ai' | 'pilot'>;

export function createAiDomain(state: PreviewFallbackState): PreviewAiDomain {
  return {
    ai: {
      async chat(messages, options, draftConfig) {
        const last = messages[messages.length - 1]?.content ?? '';
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        return {
          ok: true,
          message: `Preview AI response for: ${last.slice(0, 80)}`,
          provider: resolvedDraft?.provider || state.settings.aiProvider,
          model: resolvedDraft?.model || state.settings.aiModel,
        };
      },
      async chatStream(messages, options, draftConfig) {
        const requestId = options?.requestId?.trim() || state.nextId('ai');
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        const provider = resolvedDraft?.provider || state.settings.aiProvider;
        const model = resolvedDraft?.model || state.settings.aiModel;
        if (!options?.summarizeLang && messages.length === 0) {
          return {
            ok: false,
            requestId,
            streaming: false,
            provider,
            model,
            error: 'No messages provided',
          };
        }
        const targetTab = options?.tabId
          ? state.tabs.find((x) => x.id === options.tabId)
          : undefined;
        const last = messages[messages.length - 1]?.content ?? '';
        const fullResponse = options?.summarizeLang
          ? `Preview summary for "${targetTab?.title ?? options.tabId ?? 'Current Page'}": concise highlights streamed token by token.`
          : `Preview AI response for: ${last.slice(0, 80)}`;
        const tokens = fullResponse.match(/\S+\s*/g) ?? [fullResponse];
        const streamState: ActiveAiStreamEntry = {
          timer: null,
          fullText: '',
          provider,
          model,
          cancelled: false,
        };
        state.activeAiStreams.set(requestId, streamState);

        let index = 0;
        const pumpNext = () => {
          if (streamState.cancelled || !state.activeAiStreams.has(requestId)) {
            return;
          }
          if (index < tokens.length) {
            const delta = tokens[index] ?? '';
            index += 1;
            streamState.fullText += delta;
            state.listeners.aiStreamChunk.forEach((cb) =>
              cb({
                requestId,
                delta,
                fullText: streamState.fullText,
                seq: index,
                provider,
                model,
              })
            );
            streamState.timer = setTimeout(pumpNext, 25);
            return;
          }
          state.activeAiStreams.delete(requestId);
          state.listeners.aiStreamDone.forEach((cb) =>
            cb({
              requestId,
              ok: true,
              fullText: streamState.fullText,
              cancelled: false,
              provider,
              model,
            })
          );
        };
        streamState.timer = setTimeout(pumpNext, 25);

        return {
          ok: true,
          requestId,
          streaming: true,
          provider,
          model,
        };
      },
      async summarizeTab(tabId) {
        const t = state.tabs.find((x) => x.id === tabId);
        return {
          ok: true,
          message: `Summary unavailable in standalone preview for "${t?.title ?? tabId}".`,
          provider: state.settings.aiProvider,
          model: state.settings.aiModel,
        };
      },
      async rewriteSelection(options) {
        const resolvedDraft = options.draftConfig;
        return {
          ok: true,
          message: `[${options.mode}] ${options.text.trim()}`,
          provider: resolvedDraft?.provider || state.settings.aiProvider,
          model: resolvedDraft?.model || state.settings.aiModel,
        };
      },
      async listModels() {
        return { ok: true, models: ['llama3.2', 'qwen3.5:9b'] };
      },
      async cancel(requestId?: string) {
        const cancelOne = (id: string) => {
          const entry = state.activeAiStreams.get(id);
          if (!entry) return;
          entry.cancelled = true;
          if (entry.timer !== null) {
            clearTimeout(entry.timer);
            entry.timer = null;
          }
          state.activeAiStreams.delete(id);
          state.listeners.aiStreamDone.forEach((cb) =>
            cb({
              requestId: id,
              ok: false,
              fullText: entry.fullText,
              cancelled: true,
              provider: entry.provider,
              model: entry.model,
              error: 'Request cancelled',
            })
          );
        };
        if (requestId) {
          cancelOne(requestId);
        } else {
          for (const id of Array.from(state.activeAiStreams.keys())) {
            cancelOne(id);
          }
        }
        return true;
      },
    },
    pilot: {
      async setPosture(posture: AiPosture) {
        state.pilotPosture = posture;
        state.settings = { ...state.settings, aiPosture: posture };
        if (posture === 'pure') {
          state.pendingCheckpoint = null;
        }
        state.emitSettings();
        state.emitPilotStatus();
        return state.getPilotStatusSnapshot();
      },
      async getStatus() {
        return state.getPilotStatusSnapshot();
      },
      async checkpointApprove(challengeId: string) {
        if (state.pendingCheckpoint?.id !== challengeId) return { ok: false };
        state.pendingCheckpoint = null;
        state.listeners.pilotCheckpoint.forEach((cb) => cb(null));
        state.emitPilotStatus();
        return { ok: true };
      },
      async checkpointReject(challengeId: string) {
        if (state.pendingCheckpoint?.id !== challengeId) return { ok: false };
        state.pendingCheckpoint = null;
        state.listeners.pilotCheckpoint.forEach((cb) => cb(null));
        state.emitPilotStatus();
        return { ok: true };
      },
      async tidyTabs(workspaceId = state.activeWorkspaceId): Promise<PilotTidyResult> {
        const wsTabs = state.tabs.filter((t) => t.workspaceId === workspaceId && !t.isPrivate);
        const byDomain = new Map<string, string[]>();
        for (const t of wsTabs) {
          const host = getHostname(t.url) || 'General';
          const list = byDomain.get(host) ?? [];
          list.push(t.id);
          byDomain.set(host, list);
        }
        const colors: TabGroupColor[] = ['indigo', 'emerald', 'cyan', 'amber', 'violet'];
        let i = 0;
        const groups = Array.from(byDomain.entries())
          .filter(([, ids]) => ids.length >= 2)
          .map(([name, tabIds]) => ({
            name,
            color: colors[i++ % colors.length] ?? 'indigo',
            tabIds,
          }));
        return { ok: true, groups };
      },
      async generateBoost(origin: string, prompt: string): Promise<PilotBoostResult> {
        return {
          ok: true,
          origin,
          css: `/* Generated boost for ${prompt.slice(0, 48)} */\nbody { line-height: 1.65; }`,
        };
      },
      async memoryList(query?: string) {
        const q = query?.trim().toLowerCase() ?? '';
        if (!q) return [...state.pilotMemories];
        return state.pilotMemories.filter(
          (f) =>
            f.key.toLowerCase().includes(q) ||
            f.value.toLowerCase().includes(q) ||
            f.tags.some((t) => t.toLowerCase().includes(q))
        );
      },
      async memoryUpsert(fact) {
        const now = Math.floor(Date.now() / 1000);
        const existing = fact.id ? state.pilotMemories.find((m) => m.id === fact.id) : undefined;
        if (existing) {
          const updated: MemoryFact = {
            ...existing,
            key: fact.key.trim(),
            value: fact.value.trim(),
            tags: fact.tags ?? existing.tags,
            userVerified: true,
            updatedAtUnix: now,
          };
          state.pilotMemories = state.pilotMemories.map((m) => (m.id === updated.id ? updated : m));
          return updated;
        }
        const created: MemoryFact = {
          id: state.nextId('mem'),
          key: fact.key.trim(),
          value: fact.value.trim(),
          sourceOrigin: fact.sourceOrigin ?? null,
          tags: fact.tags ?? [],
          userVerified: fact.userVerified ?? true,
          createdAtUnix: now,
          updatedAtUnix: now,
        };
        state.pilotMemories = [...state.pilotMemories, created];
        return created;
      },
      async memoryDelete(id: string) {
        const before = state.pilotMemories.length;
        state.pilotMemories = state.pilotMemories.filter((m) => m.id !== id);
        return state.pilotMemories.length < before;
      },
      async runStart(params) {
        const goal = params.goal.trim();
        if (!goal) {
          return { ok: false, error: 'Goal is required' };
        }
        const runId = state.nextId('pilot-run');
        const maxSteps = Math.max(1, Math.min(12, Math.round(params.maxSteps ?? 8)));
        const run: PilotRunState = {
          runId,
          tabId: params.tabId || state.activeTabId || 'tab-preview-1',
          goal,
          stepsUsed: 1,
          maxSteps,
          status: 'completed',
          steps: [
            {
              stepIndex: 1,
              toolName: 'read_ax_tree',
              riskTier: 0,
              summary: 'Preview mode completed without live WebView actions',
              status: 'completed',
              timestampMs: Date.now(),
            },
          ],
          finalAnswer: `Preview Pilot answer for: ${goal.slice(0, 80)}`,
        };
        state.pilotRuns.set(runId, run);
        state.listeners.pilotStepUpdated.forEach((cb) => cb(run));
        return { ok: true, run };
      },
      async runCancel(runId: string) {
        const existing = state.pilotRuns.get(runId);
        if (!existing) return { ok: false, error: `Unknown pilot runId: ${runId}` };
        const updated: PilotRunState =
          existing.status === 'running' || existing.status === 'paused-checkpoint'
            ? { ...existing, status: 'cancelled', error: 'Cancelled by user' }
            : existing;
        state.pilotRuns.set(runId, updated);
        state.listeners.pilotStepUpdated.forEach((cb) => cb(updated));
        return { ok: true, cancelled: true, run: updated };
      },
      async runStatus(runId?: string) {
        if (runId) {
          const run = state.pilotRuns.get(runId);
          return run ? { ok: true, run } : { ok: false, error: `Unknown pilot runId: ${runId}` };
        }
        const runs = Array.from(state.pilotRuns.values());
        const activeRun =
          runs.find((r) => r.status === 'running' || r.status === 'paused-checkpoint') ?? null;
        return { ok: true, runs, activeRun };
      },
    },
  };
}
