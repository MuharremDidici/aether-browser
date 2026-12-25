import { logIgnoredError } from './logIgnoredError';
import {
  clearPrivatePendingAiPrompt,
  consumePrivatePendingAiPrompt,
  setPrivatePendingAiPrompt,
} from './pendingAiPrompt';

export const AI_SUBMIT_PROMPT_EVENT = 'aether:ai-submit-prompt';
export const AI_PREFILL_PROMPT_EVENT = 'aether:ai-prefill';
export const AI_PENDING_PROMPT_KEY = 'aether.ai.pendingPrompt';
export const AI_PENDING_CONTEXT_TABS_KEY = 'aether.ai.pendingContextTabIds';

export interface AiSubmitPromptDetail {
  prompt?: string;
  includeContext?: boolean;
  contextTabIds?: string[];
  mode?: 'ask' | 'rewrite';
  rewriteText?: string;
}

export interface HandoffAiPromptOptions {
  prompt: string;
  isPrivate: boolean;
  submit?: boolean;
  tabId?: string | null;
  includeContext?: boolean;
  contextTabIds?: readonly string[];
  setSidebarPanel: (panel: 'ai') => void;
  setCommandPaletteOpen?: (open: boolean) => void;
}

export interface PendingAiPromptResult {
  prompt: string;
  contextTabIds: string[];
  submit: boolean;
}

let pendingNormalSubmitFlag = false;
let pendingPrivateSubmitFlag = false;

function removeNormalSessionKeys(): void {
  try {
    if (typeof sessionStorage !== 'undefined') {
      sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
      sessionStorage.removeItem(AI_PENDING_CONTEXT_TABS_KEY);
    }
  } catch (err) {
    logIgnoredError('aiPromptHandoff.removeSessionStorage', err);
  }
}

/**
 * Unified AI prompt handoff covering all four combinations:
 * - Normal + Closed (writes `sessionStorage` + opens sidebar)
 * - Normal + Open (dispatches submit/prefill event + opens sidebar)
 * - Private + Closed (keeps prompt strictly in-memory via `pendingAiPrompt` + opens sidebar)
 * - Private + Open (keeps prompt strictly in-memory + dispatches submit/prefill event)
 *
 * Private prompts are NEVER written to `localStorage` or `sessionStorage`.
 */
export function handoffAiPrompt({
  prompt,
  isPrivate,
  submit = false,
  tabId = null,
  includeContext,
  contextTabIds,
  setSidebarPanel,
  setCommandPaletteOpen,
}: HandoffAiPromptOptions): void {
  setCommandPaletteOpen?.(false);
  const trimmed = prompt.trim();
  const safeContextTabIds =
    !isPrivate && Array.isArray(contextTabIds)
      ? contextTabIds.filter((id): id is string => typeof id === 'string' && id.length > 0)
      : [];

  if (trimmed) {
    if (isPrivate) {
      pendingPrivateSubmitFlag = Boolean(submit);
      setPrivatePendingAiPrompt(trimmed, tabId);
    } else {
      pendingPrivateSubmitFlag = false;
      clearPrivatePendingAiPrompt();
      pendingNormalSubmitFlag = Boolean(submit);
      try {
        if (typeof sessionStorage !== 'undefined') {
          sessionStorage.setItem(AI_PENDING_PROMPT_KEY, trimmed);
          if (safeContextTabIds.length > 0) {
            sessionStorage.setItem(
              AI_PENDING_CONTEXT_TABS_KEY,
              JSON.stringify(safeContextTabIds)
            );
          } else {
            sessionStorage.removeItem(AI_PENDING_CONTEXT_TABS_KEY);
          }
        } else {
          setPrivatePendingAiPrompt(trimmed, tabId);
        }
      } catch (err) {
        logIgnoredError('aiPromptHandoff.writeSessionStorage', err);
        setPrivatePendingAiPrompt(trimmed, tabId);
      }
    }
  }

  setSidebarPanel('ai');

  if (!trimmed || typeof window === 'undefined') {
    return;
  }

  if (submit) {
    const detail: AiSubmitPromptDetail = {
      prompt: trimmed,
      includeContext: isPrivate
        ? false
        : typeof includeContext === 'boolean'
          ? includeContext
          : safeContextTabIds.length > 0,
      ...(safeContextTabIds.length > 0 ? { contextTabIds: safeContextTabIds } : {}),
    };
    window.dispatchEvent(new CustomEvent<AiSubmitPromptDetail>(AI_SUBMIT_PROMPT_EVENT, { detail }));
  } else {
    window.dispatchEvent(new CustomEvent<string>(AI_PREFILL_PROMPT_EVENT, { detail: trimmed }));
  }
}

/**
 * Consumes any pending AI prompt for the current privacy mode.
 * Private mode only reads the in-memory slot (never `sessionStorage`).
 */
export function consumePendingAiPrompt(
  isPrivate: boolean,
  currentTabId?: string | null
): PendingAiPromptResult {
  if (isPrivate) {
    const prompt = consumePrivatePendingAiPrompt(currentTabId);
    const submit = prompt ? pendingPrivateSubmitFlag : false;
    pendingPrivateSubmitFlag = false;
    return { prompt, contextTabIds: [], submit };
  }

  let prompt = '';
  let contextTabIds: string[] = [];
  try {
    if (typeof sessionStorage !== 'undefined') {
      prompt = sessionStorage.getItem(AI_PENDING_PROMPT_KEY)?.trim() ?? '';
      sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
      const rawTabs = sessionStorage.getItem(AI_PENDING_CONTEXT_TABS_KEY);
      if (rawTabs) {
        const parsed: unknown = JSON.parse(rawTabs);
        if (Array.isArray(parsed)) {
          contextTabIds = parsed.filter((id): id is string => typeof id === 'string');
        }
      }
      sessionStorage.removeItem(AI_PENDING_CONTEXT_TABS_KEY);
    }
  } catch (err) {
    logIgnoredError('aiPromptHandoff.consumeSessionStorage', err);
  }

  if (!prompt) {
    // Handles non-private fallback when sessionStorage threw during handoff
    prompt = consumePrivatePendingAiPrompt(currentTabId);
  } else {
    clearPrivatePendingAiPrompt();
  }

  const submit = prompt ? pendingNormalSubmitFlag : false;
  pendingNormalSubmitFlag = false;
  return { prompt, contextTabIds, submit };
}

/**
 * Clears pending AI handoff state for the active privacy mode (and always clears in-memory private state).
 */
export function clearPendingAiPrompt(isPrivate?: boolean): void {
  pendingPrivateSubmitFlag = false;
  clearPrivatePendingAiPrompt();
  if (!isPrivate) {
    pendingNormalSubmitFlag = false;
    removeNormalSessionKeys();
  }
}
