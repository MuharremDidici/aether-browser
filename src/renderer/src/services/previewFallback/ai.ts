import type { AetherAPI } from '@shared/ipc';
import type {
  AiPosture,
  MemoryFact,
  PilotBoostResult,
  PilotRunState,
  PilotSkillManifest,
  PilotTidyResult,
  RagQueryResult,
  ScheduledPilotTask,
  TabGroupColor,
  WorkCanvas,
  WorkExpedition,
} from '@shared/types';
import { getHostname } from '../../utils/format';
import { isSafeHttpUrl } from '../../utils/navigation';
import type { ActiveAiStreamEntry, PreviewFallbackState } from './state';

export type PreviewAiDomain = Pick<AetherAPI, 'ai' | 'pilot' | 'rag' | 'voice'>;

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
      async captureTabScreenshot(tabId?: string) {
        const targetTab = tabId
          ? state.tabs.find((x) => x.id === tabId)
          : state.tabs.find((x) => x.id === state.activeTabId);
        if (!targetTab) {
          return { ok: false, error: 'Tab not found' };
        }
        const ws = state.workspaces.find((w) => w.id === targetTab.workspaceId);
        const isPrivate = Boolean(
          targetTab.isPrivate ||
            targetTab.workspaceId === 'ws-private' ||
            ws?.isPrivate ||
            ws?.strictIsolation ||
            ws?.lockedByBiometric
        );
        if (isPrivate) {
          return {
            ok: false,
            isPrivate: true,
            error: 'Cannot capture screenshot of a private or protected tab',
          };
        }
        return {
          ok: true,
          attachment: {
            mimeType: 'image/png',
            base64Data:
              'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
            sourceTabId: targetTab.id,
            width: 1,
            height: 1,
          },
          isPrivate: false,
        };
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
      async tidyTabs(workspaceId = state.activeWorkspaceId, apply = false): Promise<PilotTidyResult> {
        const targetWs = state.workspaces.find((w) => w.id === workspaceId);
        if (apply) {
          const forbidden =
            workspaceId === 'ws-private' ||
            !targetWs ||
            targetWs.isPrivate ||
            targetWs.strictIsolation ||
            targetWs.lockedByBiometric ||
            targetWs.externalAgentPolicy === 'blocked' ||
            targetWs.externalAgentPolicy === 'read-only';
          if (forbidden) {
            return {
              ok: false,
              applied: false,
              groups: [],
              error: `Workspace '${workspaceId}' policy forbids mutating tidy_tabs(apply=true)`,
            };
          }
        }
        const wsTabs = state.tabs.filter((t) => {
          if (t.workspaceId !== workspaceId || t.isPrivate) return false;
          const ws = state.workspaces.find((w) => w.id === t.workspaceId);
          if (!ws || ws.isPrivate || ws.strictIsolation || ws.lockedByBiometric) return false;
          if (ws.externalAgentPolicy === 'blocked') return false;
          if (apply && ws.externalAgentPolicy === 'read-only') return false;
          return true;
        });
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
        if (apply && groups.length > 0) {
          let groupsChanged = false;
          let tabsChanged = false;
          for (const g of groups) {
            const existing = state.tabGroups.find(
              (grp) => grp.workspaceId === workspaceId && grp.name.toLowerCase() === g.name.toLowerCase()
            );
            const groupId = existing ? existing.id : state.nextId('grp');
            if (!existing) {
              state.tabGroups = [
                ...state.tabGroups,
                {
                  id: groupId,
                  name: g.name,
                  color: g.color,
                  collapsed: false,
                  workspaceId,
                },
              ];
              groupsChanged = true;
            }
            const idSet = new Set(g.tabIds);
            state.tabs = state.tabs.map((tab) => {
              if (tab.workspaceId === workspaceId && idSet.has(tab.id) && tab.groupId !== groupId) {
                tabsChanged = true;
                return { ...tab, groupId };
              }
              return tab;
            });
          }
          if (groupsChanged) state.emitGroups();
          if (tabsChanged) state.emitTabs();
        }
        return { ok: true, applied: Boolean(apply), groups };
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
      async skillsList() {
        return { ok: true, skills: [...state.pilotSkills] };
      },
      async skillsUpsert(manifest: PilotSkillManifest) {
        const saved: PilotSkillManifest = { ...manifest, builtIn: false };
        const exists = state.pilotSkills.some((s) => s.id === saved.id);
        state.pilotSkills = exists
          ? state.pilotSkills.map((s) => (s.id === saved.id ? saved : s))
          : [...state.pilotSkills, saved];
        return { ok: true, skill: saved, skills: [...state.pilotSkills] };
      },
      async skillsDelete(id: string) {
        const target = state.pilotSkills.find((s) => s.id === id);
        if (!target) return { ok: false, error: `Skill not found: ${id}` };
        if (target.builtIn) return { ok: false, error: 'Cannot delete built-in skill' };
        state.pilotSkills = state.pilotSkills.filter((s) => s.id !== id);
        return { ok: true, deletedId: id, skills: [...state.pilotSkills] };
      },
      async skillsRun(params) {
        const skill = state.pilotSkills.find((s) => s.id === params.skillId);
        if (!skill) return { ok: false, error: `Skill not found: ${params.skillId}` };
        if (skill.requiredPosture === 'pilot' && state.pilotPosture !== 'pilot') {
          return { ok: false, error: `Skill '${skill.id}' requires Pilot mode` };
        }
        if (skill.id === 'compare-tabs' || skill.id === 'research-brief') {
          const started = await this.workExpeditionStart?.({
            goal: params.goal || skill.name,
            tabIds: params.tabIds ?? (params.tabId ? [params.tabId] : undefined),
            maxSteps: skill.maxSteps,
          });
          return started
            ? { ...started, kind: 'expedition' as const, skillId: skill.id }
            : { ok: false, error: 'Work expedition unavailable' };
        }
        const startedRun = await this.runStart?.({
          goal: params.goal || skill.name,
          tabId: params.tabId,
          maxSteps: skill.maxSteps,
        });
        return startedRun?.ok
          ? { ok: true, kind: 'pilotRun' as const, skillId: skill.id, run: startedRun.run }
          : { ok: false, error: startedRun?.error || 'Skill run failed' };
      },
      async workExpeditionStart(params) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Aether Work is disabled in Pure mode' };
        }
        const goal = params.goal.trim();
        if (!goal) return { ok: false, error: 'Expedition goal cannot be empty' };
        const id = state.nextId('exp');
        const maxSteps = Math.max(1, Math.min(12, Math.round(params.maxSteps ?? 8)));
        const expedition: WorkExpedition = {
          id,
          containerId: `ws-pilot-${id}`,
          goal,
          maxSteps,
          stepsUsed: 1,
          status: 'completed',
          visitedOrigins: [],
          steps: [
            {
              stepIndex: 1,
              action: 'SynthesizeCanvas',
              targetUrl: '',
              summary: 'Preview comparison synthesized',
              timestampUnix: Math.floor(Date.now() / 1000),
            },
          ],
        };
        const canvas: WorkCanvas = {
          title: goal,
          columns: ['Summary'],
          rows: [
            {
              entity: 'Preview',
              cells: [{ value: 'Run in native Aether Browser for live synthesis.', citations: [] }],
            },
          ],
          createdAtUnix: Math.floor(Date.now() / 1000),
        };
        state.workExpeditions = [expedition, ...state.workExpeditions];
        state.workCanvases.set(id, canvas);
        state.activeWorkExpeditionId = id;
        state.listeners.workUpdated.forEach((cb) =>
          cb({
            expedition,
            canvas,
            expeditions: [...state.workExpeditions],
            activeExpeditionId: id,
          })
        );
        return { ok: true, expedition, canvas, expeditions: [...state.workExpeditions] };
      },
      async workExpeditionCancel(id: string) {
        const idx = state.workExpeditions.findIndex((e) => e.id === id);
        if (idx === -1) return { ok: false, error: `Expedition not found: ${id}` };
        const updated: WorkExpedition = { ...state.workExpeditions[idx]!, status: 'cancelled' };
        state.workExpeditions = state.workExpeditions.map((e) => (e.id === id ? updated : e));
        const canvas = state.workCanvases.get(id) ?? null;
        state.listeners.workUpdated.forEach((cb) =>
          cb({
            expedition: updated,
            canvas,
            expeditions: [...state.workExpeditions],
            activeExpeditionId: state.activeWorkExpeditionId,
          })
        );
        return { ok: true, cancelled: true, expedition: updated };
      },
      async workCanvasGet(expeditionId?: string) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Aether Work is disabled in Pure mode' };
        }
        const targetId = expeditionId ?? state.activeWorkExpeditionId ?? undefined;
        const canvas = targetId ? (state.workCanvases.get(targetId) ?? null) : null;
        return {
          ok: true,
          activeExpeditionId: state.activeWorkExpeditionId,
          expeditions: [...state.workExpeditions],
          canvas,
        };
      },
      async workCanvasExportMd(expeditionId?: string) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Aether Work is disabled in Pure mode' };
        }
        const targetId = expeditionId ?? state.activeWorkExpeditionId;
        const canvas = targetId ? state.workCanvases.get(targetId) : undefined;
        if (!targetId || !canvas) {
          return { ok: false, error: 'No work canvas available to export' };
        }
        const header = `| Entity | ${canvas.columns.join(' | ')} |`;
        const sep = `| --- | ${canvas.columns.map(() => '---').join(' | ')} |`;
        const rows = canvas.rows.map((r) => {
          const safeUrl = r.url ? isSafeHttpUrl(r.url) : null;
          const escText = (s: string) =>
            s.replace(/\]/g, '\\]').replace(/\(/g, '\\(').replace(/\)/g, '\\)');
          const escUrl = (u: string) =>
            u.replace(/\]/g, '%5D').replace(/\(/g, '%28').replace(/\)/g, '%29');
          const entityCol = safeUrl ? `[${escText(r.entity)}](${escUrl(safeUrl)})` : r.entity;
          return `| ${entityCol} | ${canvas.columns.map((_, i) => r.cells[i]?.value ?? '').join(' | ')} |`;
        });
        return {
          ok: true,
          expeditionId: targetId,
          title: canvas.title,
          markdown: `# ${canvas.title}\n\n${header}\n${sep}\n${rows.join('\n')}`,
        };
      },
      async tasksList() {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Scheduled tasks are disabled in Pure mode' };
        }
        return { ok: true, tasks: [...state.scheduledTasks] };
      },
      async tasksUpsert(task) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Scheduled tasks are disabled in Pure mode' };
        }
        if (task.workspaceId === 'ws-private') {
          return { ok: false, error: 'Scheduled tasks cannot run in private workspaces' };
        }
        const id = task.id?.trim() || state.nextId('task');
        const existing = state.scheduledTasks.find((t) => t.id === id);
        const saved: ScheduledPilotTask = {
          id,
          name: task.name.trim(),
          skillId: task.skillId.trim(),
          scheduleExpr: task.scheduleExpr.trim(),
          workspaceId: task.workspaceId,
          maxSteps: Math.max(1, Math.min(12, Math.trunc(task.maxSteps))),
          maxDurationSecs: Math.max(10, Math.min(300, Math.trunc(task.maxDurationSecs))),
          allowedOrigins: [...task.allowedOrigins],
          enabled: task.enabled,
          lastRunStatus: existing?.lastRunStatus ?? 'idle',
          lastRunAtUnix: existing?.lastRunAtUnix ?? null,
          pendingCheckpointReason: existing?.pendingCheckpointReason ?? null,
        };
        state.scheduledTasks = existing
          ? state.scheduledTasks.map((t) => (t.id === id ? saved : t))
          : [...state.scheduledTasks, saved];
        state.listeners.pilotTaskEvent.forEach((cb) =>
          cb({ event: 'upsert', task: saved, tasks: [...state.scheduledTasks], reason: null })
        );
        return { ok: true, task: saved, tasks: [...state.scheduledTasks] };
      },
      async tasksDelete(id: string) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Scheduled tasks are disabled in Pure mode' };
        }
        const before = state.scheduledTasks.length;
        state.scheduledTasks = state.scheduledTasks.filter((t) => t.id !== id);
        if (state.scheduledTasks.length === before) {
          return { ok: false, error: `Scheduled task not found: ${id}` };
        }
        state.listeners.pilotTaskEvent.forEach((cb) =>
          cb({ event: 'delete', task: null, tasks: [...state.scheduledTasks], reason: null })
        );
        return { ok: true, deleted: true, deletedId: id, tasks: [...state.scheduledTasks] };
      },
      async tasksPause({ id, paused }) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Scheduled tasks are disabled in Pure mode' };
        }
        const existing = state.scheduledTasks.find((t) => t.id === id);
        if (!existing) return { ok: false, error: `Scheduled task not found: ${id}` };
        const updated: ScheduledPilotTask = {
          ...existing,
          enabled: !paused,
          lastRunStatus: paused ? 'paused' : 'idle',
        };
        state.scheduledTasks = state.scheduledTasks.map((t) => (t.id === id ? updated : t));
        state.listeners.pilotTaskEvent.forEach((cb) =>
          cb({
            event: paused ? 'pause' : 'resume',
            task: updated,
            tasks: [...state.scheduledTasks],
            reason: updated.pendingCheckpointReason ?? null,
          })
        );
        return { ok: true, task: updated, tasks: [...state.scheduledTasks] };
      },
    },
    rag: {
      async reindex() {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Local RAG is disabled in Pure mode' };
        }
        const count = state.bookmarks.length + state.history.length;
        return {
          ok: true,
          indexedCount: count,
          skippedPrivateCount: 0,
          updatedAtUnix: Math.floor(Date.now() / 1000),
        };
      },
      async search({ query, limit = 10 }) {
        if (state.pilotPosture === 'pure') {
          return { ok: false, error: 'Local RAG is disabled in Pure mode' };
        }
        const q = query.trim().toLowerCase();
        const nowUnix = Math.floor(Date.now() / 1000);
        const bmResults: RagQueryResult[] = state.bookmarks
          .filter(
            (b) =>
              b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q)
          )
          .map((b) => ({
            docId: `bm:${b.id}`,
            bm25Score: 1,
            vectorScore: 0.8,
            rrfScore: 0.032,
            kind: 'bookmark' as const,
            workspaceId: 'ws-default',
            updatedAtUnix: Math.floor(b.createdAt / 1000) || nowUnix,
            citation: { tabId: '', url: b.url, title: b.title, quote: b.folder || b.title },
          }));
        const results = bmResults.slice(0, Math.max(1, limit));
        return {
          ok: true,
          query,
          results,
          indexedCount: state.bookmarks.length + state.history.length,
        };
      },
      async clear() {
        return { ok: true, cleared: true };
      },
    },
    voice: {
      async status() {
        if (state.pilotPosture === 'pure') {
          state.voiceState = {
            ...state.voiceState,
            enabled: false,
            capturing: false,
            localOnly: true,
            lastTranscript: null,
            error: null,
          };
        }
        return { ok: true, state: { ...state.voiceState } };
      },
      async start(params) {
        if (state.pilotPosture === 'pure') {
          return {
            ok: false,
            error: 'Local voice is disabled in Pure mode',
            state: { ...state.voiceState, enabled: false, capturing: false, localOnly: true },
          };
        }
        if (params?.modelId) state.voiceState = { ...state.voiceState, modelId: params.modelId };
        return {
          ok: false,
          error: 'Local Whisper binary/model unavailable in preview mode.',
          state: { ...state.voiceState, enabled: false, capturing: false, localOnly: true },
        };
      },
      async stop() {
        state.voiceState = { ...state.voiceState, enabled: false, capturing: false };
        return { ok: true, state: { ...state.voiceState } };
      },
      async modelDownload({ modelId, verifyOnly }) {
        if (state.pilotPosture === 'pure') {
          return {
            ok: false,
            installed: false,
            error: 'Local voice is disabled in Pure mode',
            state: { ...state.voiceState, enabled: false, capturing: false, localOnly: true },
          };
        }
        state.voiceState = { ...state.voiceState, modelId };
        return {
          ok: Boolean(verifyOnly),
          installed: false,
          ...(verifyOnly ? {} : { error: 'Model download is unavailable in preview mode.' }),
          state: { ...state.voiceState },
        };
      },
    },
  };
}
