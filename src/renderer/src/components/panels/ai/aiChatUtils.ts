import type { AiChatMessage } from '@shared/types';

export const AI_CHAT_STORAGE_KEY = 'aether:ai-chat-history:v1';
export const LEGACY_AI_CHAT_STORAGE_KEY = 'aether.ai.chatHistory';
export const AI_CHAT_MAX_MESSAGES = 80;
export const AI_PENDING_PROMPT_KEY = 'aether.ai.pendingPrompt';

export const AI_PROVIDER_DEFAULTS: Record<string, { endpoint: string; model: string }> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  lmstudio: { endpoint: 'http://127.0.0.1:1234/v1', model: 'local-model' },
  llamacpp: { endpoint: 'http://127.0.0.1:8080/v1', model: 'local-model' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

export const QUICK_PROVIDER_MODELS: Record<string, string[]> = {
  openai: ['gpt-4o-mini', 'gpt-4o', 'o3-mini'],
  anthropic: ['claude-3-5-sonnet-latest', 'claude-3-5-haiku-latest'],
};

export interface PanelChatMessage extends AiChatMessage {
  kind?: 'chat' | 'summarize';
  summarizeTabId?: string;
  summarizeLang?: string;
  isStreaming?: boolean;
  requestId?: string;
}

export interface ActiveStreamMeta {
  sessionKey: string;
  seq: number;
  kind?: 'chat' | 'summarize';
  summarizeTabId?: string;
  summarizeLang?: string;
}

export interface PendingStreamChunk {
  requestId: string;
  fullText: string;
  delta: string;
}

export function isVitestMockFn(fn: unknown): boolean {
  return typeof fn === 'function' && typeof (fn as { mock?: unknown }).mock === 'object';
}

export function capMessages(
  messages: PanelChatMessage[],
  limit = AI_CHAT_MAX_MESSAGES
): PanelChatMessage[] {
  return messages.length > limit ? messages.slice(-limit) : messages;
}

export function pruneClosedPrivateChats(
  prev: Record<string, PanelChatMessage[]>,
  openTabIds: ReadonlySet<string>,
  openWorkspaceIds: ReadonlySet<string>
): Record<string, PanelChatMessage[]> {
  let changed = false;
  const next: Record<string, PanelChatMessage[]> = {};
  for (const [key, list] of Object.entries(prev)) {
    if (key.startsWith('private:tab:')) {
      const tabId = key.slice('private:tab:'.length);
      if (tabId !== 'default' && !openTabIds.has(tabId)) {
        changed = true;
        continue;
      }
    } else if (key.startsWith('private:ws:')) {
      const wsId = key.slice('private:ws:'.length);
      if (!openWorkspaceIds.has(wsId)) {
        changed = true;
        continue;
      }
    }
    next[key] = list;
  }
  return changed ? next : prev;
}

export function normalizeChatHistoryForApi(history: PanelChatMessage[]): AiChatMessage[] {
  const out: AiChatMessage[] = [];
  for (const msg of history) {
    if (msg.isStreaming && !msg.content) continue;
    const clean: AiChatMessage = {
      role: msg.role,
      content: msg.content,
      ...(msg.timestamp !== undefined ? { timestamp: msg.timestamp } : {}),
    };
    const prev = out[out.length - 1];
    if (prev && prev.role === 'user' && clean.role === 'user') {
      out[out.length - 1] = {
        ...clean,
        content: `${prev.content}\n\n${clean.content}`,
      };
    } else {
      out.push(clean);
    }
  }
  return out;
}

export function parseStoredMessages(raw: string | null): PanelChatMessage[] {
  if (!raw) return [];
  const parsed: unknown = JSON.parse(raw);
  if (!Array.isArray(parsed)) return [];
  return parsed
    .filter((item): item is PanelChatMessage => {
      if (!item || typeof item !== 'object') return false;
      const candidate = item as Record<string, unknown>;
      if (candidate.role !== 'user' && candidate.role !== 'assistant') return false;
      if (typeof candidate.content !== 'string') return false;
      if (
        candidate.timestamp !== undefined &&
        (typeof candidate.timestamp !== 'number' || !Number.isFinite(candidate.timestamp))
      ) {
        return false;
      }
      return true;
    })
    .slice(-AI_CHAT_MAX_MESSAGES);
}

export function loadSavedMessages(): PanelChatMessage[] {
  try {
    const localRaw =
      typeof localStorage !== 'undefined' ? localStorage.getItem(AI_CHAT_STORAGE_KEY) : null;
    if (localRaw !== null) {
      return parseStoredMessages(localRaw);
    }
  } catch {
    return [];
  }

  try {
    const legacyRaw =
      typeof sessionStorage !== 'undefined'
        ? sessionStorage.getItem(LEGACY_AI_CHAT_STORAGE_KEY)
        : null;
    if (legacyRaw !== null) {
      const migrated = parseStoredMessages(legacyRaw);
      try {
        if (typeof localStorage !== 'undefined' && migrated.length > 0) {
          localStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(migrated));
        }
      } catch {
        // ignore storage write errors
      }
      try {
        if (typeof sessionStorage !== 'undefined') {
          sessionStorage.removeItem(LEGACY_AI_CHAT_STORAGE_KEY);
        }
      } catch {
        // ignore storage remove errors
      }
      return migrated;
    }
  } catch {
    // ignore storage errors
  }

  return [];
}

export function persistNormalMessages(messages: PanelChatMessage[]): void {
  try {
    if (typeof localStorage === 'undefined') return;
    if (messages.length === 0) {
      localStorage.removeItem(AI_CHAT_STORAGE_KEY);
      return;
    }
    const serializable = messages
      .filter((m) => !(m.isStreaming && !m.content))
      .map(({ isStreaming: _s, requestId: _r, ...rest }) => rest)
      .slice(-AI_CHAT_MAX_MESSAGES);
    localStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(serializable));
  } catch {
    // ignore storage errors
  }
}

export function applyChunkToMessages(
  prev: PanelChatMessage[],
  payload: PendingStreamChunk,
  meta: ActiveStreamMeta
): PanelChatMessage[] {
  const idx = prev.findIndex((m) => m.requestId === payload.requestId);
  if (idx === -1) {
    return capMessages([
      ...prev,
      {
        role: 'assistant',
        content: payload.fullText || payload.delta,
        timestamp: Date.now(),
        isStreaming: true,
        requestId: payload.requestId,
        ...(meta.kind ? { kind: meta.kind } : {}),
        ...(meta.summarizeTabId ? { summarizeTabId: meta.summarizeTabId } : {}),
        ...(meta.summarizeLang ? { summarizeLang: meta.summarizeLang } : {}),
      },
    ]);
  }
  const next = [...prev];
  const existing = next[idx]!;
  next[idx] = {
    ...existing,
    content: payload.fullText || `${existing.content}${payload.delta}`,
    isStreaming: true,
  };
  return next;
}
