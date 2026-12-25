import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { CustomSearchEngine, OmniboxSuggestion, Tab, Workspace } from '@shared/types';
import { useCapabilities } from '../../store/useBrowserStore';
import {
  buildOmniboxSuggestions,
  extractCleanHost,
  parseOmniboxAiQuery,
  shouldFetchRemoteOmniboxSuggestions,
} from './omniboxUtils';

const EMPTY_OMNIBOX_SUGGESTIONS: OmniboxSuggestion[] = [];

export interface UseOmniboxSuggestionsParams {
  api: AetherAPI;
  omniboxContainerRef: React.RefObject<HTMLDivElement | null>;
  inputValue: string;
  isEditing: boolean;
  isComposing: boolean;
  hasManualSelection: boolean;
  isDirtyRef: React.MutableRefObject<boolean>;
  suppressInlineRef: React.MutableRefObject<boolean>;
  omniboxDropdownOpen: boolean;
  bookmarks: Parameters<typeof buildOmniboxSuggestions>[0]['bookmarks'];
  tabs: Tab[];
  activeTabId: string | null;
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaces: Workspace[];
  defaultSearchEngineId: string;
  customSearchEngines: CustomSearchEngine[];
}

export function useOmniboxSuggestions(p: UseOmniboxSuggestionsParams) {
  const {
    api,
    omniboxContainerRef,
    inputValue,
    isEditing,
    isComposing,
    hasManualSelection,
    isDirtyRef,
    suppressInlineRef,
    omniboxDropdownOpen,
    bookmarks,
    tabs,
    activeTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaces,
    defaultSearchEngineId,
    customSearchEngines,
  } = p;

  const capabilities = useCapabilities();
  const aiEnabled = capabilities.aiPosture !== 'pure';

  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [dropdownPos, setDropdownPos] = useState<{
    top: number;
    left: number;
    width: number;
  } | null>(null);
  const latestRemoteQueryRef = useRef<string>('');
  const remoteSuggestSeqRef = useRef<number>(0);

  const workspaceMap = useMemo(() => {
    const map = new Map<string, Workspace>();
    for (const ws of workspaces) map.set(ws.id, ws);
    return map;
  }, [workspaces]);

  useEffect(() => {
    if (!omniboxDropdownOpen) return;
    const q = inputValue.trim();
    if (
      !q ||
      q.startsWith('?') ||
      (aiEnabled && parseOmniboxAiQuery(q) !== null) ||
      !shouldFetchRemoteOmniboxSuggestions(q)
    ) {
      remoteSuggestSeqRef.current += 1;
      latestRemoteQueryRef.current = '';
      setRemoteSuggestions([]);
      return;
    }
    const seq = ++remoteSuggestSeqRef.current;
    const timer = window.setTimeout(async () => {
      try {
        const res = await api.omnibox.suggest(q);
        if (remoteSuggestSeqRef.current !== seq) return;
        latestRemoteQueryRef.current = q;
        setRemoteSuggestions(res);
      } catch {
        if (remoteSuggestSeqRef.current !== seq) return;
        latestRemoteQueryRef.current = q;
        setRemoteSuggestions([]);
      }
    }, 35);
    return () => window.clearTimeout(timer);
  }, [
    api,
    inputValue,
    omniboxDropdownOpen,
    activeWorkspaceId,
    activeWorkspace?.strictIsolation,
    aiEnabled,
  ]);

  const activeCustomEngine = useMemo(() => {
    const q = inputValue.trim();
    if (!q.startsWith('@') && !q.startsWith('!')) return null;
    const token = q.slice(1).split(/\s+/)[0]?.toLowerCase() ?? '';
    if (!token) return null;
    return customSearchEngines.find((e) => e.keyword.toLowerCase() === token) ?? null;
  }, [inputValue, customSearchEngines]);

  const suggestions = useMemo(() => {
    if (!omniboxDropdownOpen && !isEditing) {
      return EMPTY_OMNIBOX_SUGGESTIONS;
    }
    return buildOmniboxSuggestions({
      query: inputValue,
      bookmarks,
      tabs,
      activeTabId,
      activeWorkspaceId,
      activeWorkspace,
      workspaceMap,
      remoteSuggestions,
      defaultSearchEngineId,
      customSearchEngines,
      aiEnabled,
    });
  }, [
    omniboxDropdownOpen,
    isEditing,
    inputValue,
    bookmarks,
    tabs,
    activeTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaceMap,
    remoteSuggestions,
    defaultSearchEngineId,
    customSearchEngines,
    aiEnabled,
  ]);

  const inlineAutofill = useMemo(() => {
    const q = inputValue;
    if (
      !isEditing ||
      !isDirtyRef.current ||
      isComposing ||
      hasManualSelection ||
      suppressInlineRef.current ||
      q.trim() !== q ||
      q.length < 2 ||
      /\s/.test(q) ||
      q.startsWith('!') ||
      q.startsWith('@') ||
      q.startsWith('?') ||
      q.includes('://') ||
      (aiEnabled && parseOmniboxAiQuery(q) !== null)
    ) {
      return null;
    }
    const top = suggestions[0];
    if (!top || (top.type !== 'url' && top.type !== 'history' && top.type !== 'bookmark')) {
      return null;
    }
    const cleanHost = extractCleanHost(top.url);
    if (!cleanHost || !cleanHost.startsWith(q.toLowerCase()) || cleanHost.length <= q.length) {
      return null;
    }
    let hostRootUrl = `https://${cleanHost}`;
    try {
      const parsed = new URL(top.url);
      if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
        hostRootUrl = `${parsed.protocol}//${cleanHost}${parsed.port ? `:${parsed.port}` : ''}`;
      }
    } catch {
      // keep https://${cleanHost}
    }
    return { host: cleanHost, url: hostRootUrl };
  }, [
    inputValue,
    isEditing,
    isComposing,
    hasManualSelection,
    suggestions,
    isDirtyRef,
    suppressInlineRef,
    aiEnabled,
  ]);

  const inlineDisplayValue = useMemo(() => {
    if (!inlineAutofill) return inputValue;
    return `${inputValue}${inlineAutofill.host.slice(inputValue.length)}`;
  }, [inputValue, inlineAutofill]);

  useLayoutEffect(() => {
    if (!omniboxDropdownOpen || suggestions.length === 0 || typeof window === 'undefined') {
      setDropdownPos(null);
      return;
    }
    const updateBox = () => {
      const el = omniboxContainerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const vw = window.innerWidth || 1280;
      const maxAllowedWidth = Math.max(160, vw - 24);
      const desiredWidth = Math.min(
        maxAllowedWidth,
        Math.max(rect.width, Math.min(460, maxAllowedWidth))
      );
      const isRtl =
        typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
      const rawLeft = isRtl ? rect.right - desiredWidth : rect.left;
      const clampedLeft = Math.max(12, Math.min(rawLeft, vw - desiredWidth - 12));
      const next = {
        top: Math.round(rect.bottom + 6),
        left: Math.round(clampedLeft),
        width: Math.round(desiredWidth),
      };
      setDropdownPos((prev) =>
        prev && prev.top === next.top && prev.left === next.left && prev.width === next.width
          ? prev
          : next
      );
    };
    updateBox();
    const ro =
      typeof ResizeObserver !== 'undefined' && omniboxContainerRef.current
        ? new ResizeObserver(updateBox)
        : null;
    if (ro && omniboxContainerRef.current) ro.observe(omniboxContainerRef.current);
    window.addEventListener('resize', updateBox);
    window.addEventListener('scroll', updateBox, true);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', updateBox);
      window.removeEventListener('scroll', updateBox, true);
    };
  }, [omniboxDropdownOpen, suggestions.length, isEditing, omniboxContainerRef]);

  return {
    workspaceMap,
    activeCustomEngine,
    suggestions,
    inlineAutofill,
    inlineDisplayValue,
    dropdownPos,
    setRemoteSuggestions,
    latestRemoteQueryRef,
    remoteSuggestSeqRef,
  };
}
