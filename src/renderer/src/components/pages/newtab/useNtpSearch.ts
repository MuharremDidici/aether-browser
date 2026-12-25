import { useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  Bookmark,
  OmniboxSuggestion,
  SearchEngine,
  Tab,
  Workspace,
} from '@shared/types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import {
  buildOmniboxSuggestions,
  buildSearchUrlForEngine,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
} from '../../omnibox/omniboxUtils';
import { isDirectUrlOrBang } from './ntpTypes';

interface UseNtpSearchParams {
  api: AetherAPI;
  bookmarks: Bookmark[];
  tabs: Tab[];
  resolvedTabId: string | null;
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaces: Workspace[];
  activeEngine: SearchEngine;
  allSearchEngines: SearchEngine[];
  openUrl: (url: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export function useNtpSearch({
  api,
  bookmarks,
  tabs,
  resolvedTabId,
  activeWorkspaceId,
  activeWorkspace,
  workspaces,
  activeEngine,
  allSearchEngines,
  openUrl,
  showToast,
  t,
}: UseNtpSearchParams) {
  const [query, setQuery] = useState('');
  const [searchFocused, setSearchFocused] = useState(false);
  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const latestRemoteQueryRef = useRef<string>('');
  const remoteSuggestSeqRef = useRef<number>(0);
  const submitSeqRef = useRef<number>(0);
  const hasManualSelectionRef = useRef(false);
  const mountedRef = useRef(true);
  const latestQueryRef = useLatestRef(query);
  const latestTabIdRef = useLatestRef(resolvedTabId);
  const latestWorkspaceIdRef = useLatestRef(activeWorkspaceId);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      remoteSuggestSeqRef.current += 1;
      submitSeqRef.current += 1;
    };
  }, []);

  const workspaceMap = useMemo(() => {
    const map = new Map<string, Workspace>();
    for (const ws of workspaces) map.set(ws.id, ws);
    return map;
  }, [workspaces]);

  useEffect(() => {
    const q = query.trim();
    if (!searchFocused || !shouldFetchRemoteOmniboxSuggestions(q)) {
      remoteSuggestSeqRef.current += 1;
      latestRemoteQueryRef.current = '';
      setRemoteSuggestions([]);
      return;
    }
    let active = true;
    if (latestRemoteQueryRef.current !== q) setRemoteSuggestions([]);
    const seq = ++remoteSuggestSeqRef.current;
    const timer = window.setTimeout(async () => {
      try {
        const res = await api.omnibox.suggest(q);
        if (!active || !mountedRef.current || remoteSuggestSeqRef.current !== seq) return;
        latestRemoteQueryRef.current = q;
        setRemoteSuggestions(res);
      } catch {
        if (!active || !mountedRef.current || remoteSuggestSeqRef.current !== seq) return;
        latestRemoteQueryRef.current = q;
        setRemoteSuggestions([]);
      }
    }, 35);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [api, query, searchFocused, activeWorkspaceId, activeWorkspace?.strictIsolation]);

  const ntpSuggestions = useMemo(() => {
    if (!query.trim()) return [];
    return buildOmniboxSuggestions({
      query,
      bookmarks,
      tabs,
      activeTabId: resolvedTabId,
      activeWorkspaceId,
      activeWorkspace,
      workspaceMap,
      remoteSuggestions,
      defaultSearchEngineId: activeEngine.id,
      customSearchEngines: allSearchEngines,
    });
  }, [
    query,
    bookmarks,
    tabs,
    resolvedTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaceMap,
    remoteSuggestions,
    activeEngine.id,
    allSearchEngines,
  ]);

  useEffect(() => {
    setSelectedIndex(0);
    hasManualSelectionRef.current = false;
  }, [ntpSuggestions.length, query]);

  const safeSelectedIndex =
    ntpSuggestions.length > 0 ? Math.min(selectedIndex, ntpSuggestions.length - 1) : 0;

  const executeNtpSuggestion = async (item: OmniboxSuggestion) => {
    setSearchFocused(false);
    if (item.type === 'calculator') {
      try {
        await navigator.clipboard.writeText(item.url);
        showToast(`${t('common.copy')}: ${item.url}`, 'success');
      } catch {
        showToast(`= ${item.url}`, 'info');
      }
      return;
    }
    if (item.type === 'tab' && item.tabId) {
      try {
        const targetTab = tabs.find((tab) => tab.id === item.tabId);
        if (targetTab && targetTab.workspaceId !== activeWorkspaceId) {
          await api.workspaces.switch(targetTab.workspaceId);
        }
        await api.tabs.activate(item.tabId);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
      return;
    }
    openUrl(item.url);
  };

  const handleSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const q = query.trim();
    if (!q) return;

    const submitSeq = ++submitSeqRef.current;
    const startTabId = resolvedTabId;
    const startWorkspaceId = activeWorkspaceId;
    let activeSuggestions = ntpSuggestions;
    if (latestRemoteQueryRef.current !== q && shouldFetchRemoteOmniboxSuggestions(q)) {
      const seq = ++remoteSuggestSeqRef.current;
      try {
        const freshRemote = await api.omnibox.suggest(q);
        if (
          !mountedRef.current ||
          submitSeqRef.current !== submitSeq ||
          latestQueryRef.current.trim() !== q ||
          latestTabIdRef.current !== startTabId ||
          latestWorkspaceIdRef.current !== startWorkspaceId
        ) {
          return;
        }
        if (remoteSuggestSeqRef.current === seq) {
          latestRemoteQueryRef.current = q;
          setRemoteSuggestions(freshRemote);
        }
        activeSuggestions = buildOmniboxSuggestions({
          query,
          bookmarks,
          tabs,
          activeTabId: resolvedTabId,
          activeWorkspaceId,
          activeWorkspace,
          workspaceMap,
          remoteSuggestions: freshRemote,
          defaultSearchEngineId: activeEngine.id,
          customSearchEngines: allSearchEngines,
        });
      } catch {
        if (
          !mountedRef.current ||
          submitSeqRef.current !== submitSeq ||
          latestQueryRef.current.trim() !== q ||
          latestTabIdRef.current !== startTabId ||
          latestWorkspaceIdRef.current !== startWorkspaceId
        ) {
          return;
        }
        // Fall back to local suggestions
      }
    }

    const targetIdx = hasManualSelectionRef.current
      ? Math.min(safeSelectedIndex, Math.max(0, activeSuggestions.length - 1))
      : 0;
    const chosen = activeSuggestions[targetIdx];
    if (shouldExecuteOmniboxSuggestion(chosen, hasManualSelectionRef.current, false)) {
      await executeNtpSuggestion(chosen);
      return;
    }

    if (q.startsWith('?')) {
      const forcedTerm = q.slice(1).trim();
      if (forcedTerm) openUrl(buildSearchUrlForEngine(activeEngine, forcedTerm));
      return;
    }

    const kwMatch = q.match(/^[@!]([a-z0-9_-]+)\s+(.+)$/i);
    if (kwMatch && kwMatch[1] && kwMatch[2]) {
      const kw = kwMatch[1].toLowerCase();
      const term = kwMatch[2].trim();
      const matched = allSearchEngines.find((eng) => eng.keyword.toLowerCase() === kw);
      if (matched && term) {
        openUrl(buildSearchUrlForEngine(matched, term));
        return;
      }
    }

    if (isDirectUrlOrBang(q)) {
      openUrl(q);
      return;
    }

    openUrl(buildSearchUrlForEngine(activeEngine, q));
  };

  return {
    query,
    setQuery,
    searchFocused,
    setSearchFocused,
    ntpSuggestions,
    safeSelectedIndex,
    setSelectedIndex,
    hasManualSelectionRef,
    workspaceMap,
    executeNtpSuggestion,
    handleSearch,
  };
}
