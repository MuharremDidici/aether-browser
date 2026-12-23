import { useCallback } from 'react';
import { SEARCH_ENGINES } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type {
  Bookmark,
  OmniboxSuggestion,
  SearchEngine,
  Tab,
  Workspace,
} from '@shared/types';
import {
  buildOmniboxSuggestions,
  buildSearchUrlForEngine,
  looksLikeUrlInput,
  parseOmniboxAiQuery,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
} from './omniboxUtils';
import { useCapabilities, useOverlayCore } from '../../store/useBrowserStore';
import { setPrivatePendingAiPrompt } from '../../utils/pendingAiPrompt';

interface UseOmniboxSubmitParams {
  api: AetherAPI;
  activeTabId: string | null;
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaceMap: Map<string, Workspace>;
  bookmarks: Bookmark[];
  tabs: Tab[];
  defaultSearchEngineId: string;
  customSearchEngines: SearchEngine[];
  inputValue: string;
  suggestions: OmniboxSuggestion[];
  omniboxDropdownOpen: boolean;
  safeSelectedIndex: number;
  inlineAutofill: { host: string; url: string } | null;
  hasManualSelectionRef: React.MutableRefObject<boolean>;
  latestRemoteQueryRef: React.MutableRefObject<string>;
  remoteSuggestSeqRef: React.MutableRefObject<number>;
  setRemoteSuggestions: React.Dispatch<React.SetStateAction<OmniboxSuggestion[]>>;
  finishNavigationUi: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export function useOmniboxSubmit({
  api,
  activeTabId,
  activeWorkspaceId,
  activeWorkspace,
  workspaceMap,
  bookmarks,
  tabs,
  defaultSearchEngineId,
  customSearchEngines,
  inputValue,
  suggestions,
  omniboxDropdownOpen,
  safeSelectedIndex,
  inlineAutofill,
  hasManualSelectionRef,
  latestRemoteQueryRef,
  remoteSuggestSeqRef,
  setRemoteSuggestions,
  finishNavigationUi,
  showToast,
  t,
}: UseOmniboxSubmitParams) {
  const capabilities = useCapabilities();
  const aiEnabled = capabilities.aiPosture !== 'pure';
  const { setSidebarPanel } = useOverlayCore();

  const dispatchAiPrompt = useCallback(
    (rawPrompt: string) => {
      const prompt = rawPrompt.trim();
      const activeTab = activeTabId ? tabs.find((tab) => tab.id === activeTabId) : undefined;
      const isPrivate = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
      if (prompt) {
        if (isPrivate) {
          setPrivatePendingAiPrompt(prompt, activeTabId);
        } else {
          try {
            sessionStorage.setItem('aether.ai.pendingPrompt', prompt);
          } catch {
            setPrivatePendingAiPrompt(prompt, activeTabId);
          }
        }
      }
      setSidebarPanel('ai');
      if (prompt && typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent('aether:ai-submit-prompt', {
            detail: { prompt, includeContext: true },
          })
        );
      }
    },
    [activeTabId, activeWorkspace?.isPrivate, setSidebarPanel, tabs]
  );

  const executeSuggestion = useCallback(
    async (item: OmniboxSuggestion, openInNewTab = false) => {
      finishNavigationUi();
      if ((item.type as string) === 'ai') {
        dispatchAiPrompt(item.url);
        return;
      }
      if (item.type === 'calculator') {
        try {
          await navigator.clipboard.writeText(item.url);
          showToast(`${t('common.copy')}: ${item.url}`, 'success');
        } catch {
          showToast(`= ${item.url}`, 'info');
        }
        return;
      }
      if (item.type === 'tab' && item.tabId) await api.tabs.activate(item.tabId);
      else if (!openInNewTab && activeTabId) await api.tabs.navigate(activeTabId, item.url);
      else await api.tabs.create({ url: item.url, activate: true });
    },
    [api, activeTabId, dispatchAiPrompt, finishNavigationUi, showToast, t]
  );

  const navigateOrCreate = useCallback(
    async (url: string, openInNewTab: boolean) => {
      if (!openInNewTab && activeTabId) await api.tabs.navigate(activeTabId, url);
      else await api.tabs.create({ url, activate: true });
    },
    [api, activeTabId]
  );

  const submitCurrentInput = useCallback(
    async (opts?: { openInNewTab?: boolean }) => {
      const openInNewTab = Boolean(opts?.openInNewTab);
      const raw = inputValue.trim();
      if (!raw) {
        finishNavigationUi();
        return;
      }
      const aiPrompt = aiEnabled ? parseOmniboxAiQuery(raw) : null;
      let activeSuggestions = suggestions;
      if (
        omniboxDropdownOpen &&
        latestRemoteQueryRef.current !== raw &&
        aiPrompt === null &&
        shouldFetchRemoteOmniboxSuggestions(raw)
      ) {
        const seq = ++remoteSuggestSeqRef.current;
        try {
          const freshRemote = await api.omnibox.suggest(raw);
          if (remoteSuggestSeqRef.current === seq) {
            latestRemoteQueryRef.current = raw;
            setRemoteSuggestions(freshRemote);
          }
          activeSuggestions = buildOmniboxSuggestions({
            query: inputValue,
            bookmarks,
            tabs,
            activeTabId,
            activeWorkspaceId,
            activeWorkspace,
            workspaceMap,
            remoteSuggestions: freshRemote,
            defaultSearchEngineId,
            customSearchEngines,
            aiEnabled,
          });
        } catch {
          // Fall back to already built local suggestions
        }
      }
      const targetIndex = hasManualSelectionRef.current
        ? Math.min(safeSelectedIndex, Math.max(0, activeSuggestions.length - 1))
        : 0;
      const chosen = activeSuggestions[targetIndex];
      if (inlineAutofill && !hasManualSelectionRef.current) {
        finishNavigationUi();
        await navigateOrCreate(inlineAutofill.url, openInNewTab);
        return;
      }
      if (
        shouldExecuteOmniboxSuggestion(
          chosen,
          hasManualSelectionRef.current,
          Boolean(inlineAutofill)
        )
      ) {
        await executeSuggestion(chosen, openInNewTab);
        return;
      }
      const defaultEngine =
        customSearchEngines.find((e) => e.id === defaultSearchEngineId) ??
        SEARCH_ENGINES.find((e) => e.id === defaultSearchEngineId) ??
        SEARCH_ENGINES[0]!;
      if (raw.startsWith('?')) {
        const forcedQuery = raw.slice(1).trim();
        finishNavigationUi();
        if (forcedQuery) {
          await navigateOrCreate(buildSearchUrlForEngine(defaultEngine, forcedQuery), openInNewTab);
        }
        return;
      }
      if (aiPrompt !== null) {
        finishNavigationUi();
        dispatchAiPrompt(aiPrompt);
        return;
      }
      const destination = !looksLikeUrlInput(raw)
        ? buildSearchUrlForEngine(defaultEngine, raw)
        : raw;
      finishNavigationUi();
      await navigateOrCreate(destination, openInNewTab);
    },
    [
      inputValue,
      suggestions,
      omniboxDropdownOpen,
      safeSelectedIndex,
      inlineAutofill,
      aiEnabled,
      dispatchAiPrompt,
      executeSuggestion,
      finishNavigationUi,
      navigateOrCreate,
      activeTabId,
      api,
      bookmarks,
      tabs,
      activeWorkspaceId,
      activeWorkspace,
      workspaceMap,
      defaultSearchEngineId,
      customSearchEngines,
      hasManualSelectionRef,
      latestRemoteQueryRef,
      remoteSuggestSeqRef,
      setRemoteSuggestions,
    ]
  );

  return { executeSuggestion, navigateOrCreate, submitCurrentInput };
}
