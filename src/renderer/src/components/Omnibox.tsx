import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  EyeOff,
  Globe,
  Lock,
  X,
} from 'lucide-react';
import { BOOKMARKS_BAR_FOLDER_ID, SEARCH_ENGINES } from '@shared/constants';
import type { OmniboxSuggestion } from '@shared/types';
import {
  useApi,
  useBookmarks,
  useBoosts,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useSiteSecurity,
  useTabsCore,
  useToast,
  useTranslateStates,
} from '../store/useBrowserStore';
import { isBoostActive } from '../services/aetherClient';
import { useI18n } from '../i18n';
import {
  BookmarkEditPopover,
  OmniboxActions,
} from './omnibox/OmniboxActions';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { OmniboxSuggestions } from './omnibox/OmniboxSuggestions';
import { AetherPageMark } from './TabItem';
import {
  buildOmniboxSuggestions,
  buildSearchUrlForEngine,
  elideHostPreservingRegistrableDomain,
  expandCtrlEnterHost,
  extractCleanHost,
  looksLikeUrlInput,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
  splitUrlForDisplay,
} from './omnibox/omniboxUtils';

const EMPTY_OMNIBOX_SUGGESTIONS: OmniboxSuggestion[] = [];

export const Omnibox: React.FC<{
  compactIsland?: boolean;
  captionInline?: boolean;
}> = React.memo(({
  compactIsland = false,
  captionInline = false,
}) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { boosts } = useBoosts();
  const {
    tabs,
    activeTab,
    activeTabId,
    workspaces,
    activeWorkspaceId,
    activeWorkspace,
    toggleReaderMode,
  } = useTabsCore();
  const { activeSiteSecurity } = useSiteSecurity();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { translateStates } = useTranslateStates();
  const { activePopover, setActivePopover } = useOverlayCore();
  const {
    omniboxDropdownOpen,
    setOmniboxDropdownOpen,
    omniboxFocusTrigger,
  } = useOmniboxOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const inputRef = useRef<HTMLInputElement>(null);
  const omniboxContainerRef = useRef<HTMLDivElement>(null);
  const urlSlotRef = useRef<HTMLDivElement>(null);
  const bookmarkBtnRef = useRef<HTMLButtonElement>(null);
  const [inputValue, setInputValue] = useState('');
  const [isEditing, setIsEditing] = useState(false);
  const [isComposing, setIsComposing] = useState(false);
  const [hasManualSelection, setHasManualSelection] = useState(false);
  const [urlSlotWidth, setUrlSlotWidth] = useState(0);
  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [bookmarkPopoverOpen, setBookmarkPopoverOpen] = useState(false);
  const [bookmarkPending, setBookmarkPending] = useState(false);
  const [pageActionsOpen, setPageActionsOpen] = useState(false);
  const [bmTitle, setBmTitle] = useState('');
  const [bmFolder, setBmFolder] = useState(BOOKMARKS_BAR_FOLDER_ID);
  const [dropdownPos, setDropdownPos] = useState<{
    top: number;
    left: number;
    width: number;
  } | null>(null);

  const isWebPage = Boolean(activeTab && !activeTab.url.startsWith('aether://'));
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const existingBookmark = useMemo(() => {
    if (!activeTab || !isWebPage) return null;
    return bookmarks.find((b) => b.url === activeTab.url) ?? null;
  }, [bookmarks, activeTab, isWebPage]);
  const isBookmarked = Boolean(existingBookmark);

  const bookmarkFolders = useMemo(() => {
    const set = new Set<string>([BOOKMARKS_BAR_FOLDER_ID]);
    for (const b of bookmarks) set.add(b.folder || BOOKMARKS_BAR_FOLDER_ID);
    return Array.from(set);
  }, [bookmarks]);

  useEffect(() => {
    setBookmarkPopoverOpen(false);
    setPageActionsOpen(false);
  }, [activeTab?.id, activeTab?.url]);

  const isTranslated = Boolean(activeTabId && translateStates[activeTabId]?.translated);
  const hasActiveBoost = useMemo(() => {
    if (!activeTab || !isWebPage) return false;
    try {
      const origin = new URL(activeTab.url).origin;
      return isBoostActive(boosts[origin]);
    } catch {
      return false;
    }
  }, [activeTab, isWebPage, boosts]);

  const isDirtyRef = useRef(false);
  const lastSyncedUrlRef = useRef<string>('');
  const activeTabUrlRef = useRef<string>(activeTab?.url ?? '');
  activeTabUrlRef.current = activeTab?.url ?? '';
  const selectAllOnMouseUpRef = useRef(false);
  const mouseDownXRef = useRef<number | null>(null);
  const suppressNextDropdownRef = useRef(false);
  const suppressInlineRef = useRef(false);
  const isComposingRef = useRef(false);
  const hasManualSelectionRef = useRef(false);
  const latestRemoteQueryRef = useRef<string>('');
  const remoteSuggestSeqRef = useRef<number>(0);
  const focusRafRef = useRef<number | null>(null);
  const focusTimerRef = useRef<number | null>(null);
  const blurTimerRef = useRef<number | null>(null);

  const cancelPendingBlur = useCallback(() => {
    if (blurTimerRef.current !== null) {
      window.clearTimeout(blurTimerRef.current);
      blurTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    return api.on.dismissOverlays(() => {
      setBookmarkPopoverOpen(false);
      setPageActionsOpen(false);
      setOmniboxDropdownOpen(false);
      if (!isDirtyRef.current) {
        setIsEditing(false);
      }
    });
  }, [api, setOmniboxDropdownOpen]);

  const cancelPendingFocus = useCallback(() => {
    if (focusRafRef.current !== null) {
      window.cancelAnimationFrame(focusRafRef.current);
      focusRafRef.current = null;
    }
    if (focusTimerRef.current !== null) {
      window.clearTimeout(focusTimerRef.current);
      focusTimerRef.current = null;
    }
  }, []);

  useEffect(
    () => () => {
      cancelPendingFocus();
      cancelPendingBlur();
    },
    [cancelPendingFocus, cancelPendingBlur]
  );

  const focusInputReliably = useCallback(
    (selectAll = true) => {
      cancelPendingFocus();
      cancelPendingBlur();
      const focusOnce = (allowSelect: boolean) => {
        const el = inputRef.current;
        if (!el) return;
        if (document.activeElement !== el) {
          el.focus();
        }
        if (allowSelect && selectAll && el.value && !isDirtyRef.current) {
          el.select();
        }
      };
      setIsEditing(true);
      focusOnce(true);
      focusRafRef.current = window.requestAnimationFrame(() => {
        focusRafRef.current = null;
        focusOnce(false);
      });
      focusTimerRef.current = window.setTimeout(() => {
        focusTimerRef.current = null;
        focusOnce(false);
      }, 35);
    },
    [cancelPendingFocus, cancelPendingBlur]
  );

  useLayoutEffect(() => {
    const el = urlSlotRef.current;
    if (!el || typeof window === 'undefined') return;
    const sync = () => {
      const w = el.clientWidth;
      setUrlSlotWidth((prev) => (prev === w ? prev : w));
    };
    sync();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(sync) : null;
    ro?.observe(el);
    window.addEventListener('resize', sync);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', sync);
    };
  }, []);

  const prevTabIdRef = useRef<string | null>(null);
  useEffect(() => {
    const url = activeTab?.url ?? '';
    const isNewTab = !url || url === 'aether://newtab';
    const tabChanged = (activeTab?.id ?? null) !== prevTabIdRef.current;
    prevTabIdRef.current = activeTab?.id ?? null;

    if (!activeTab) {
      cancelPendingBlur();
      isDirtyRef.current = false;
      lastSyncedUrlRef.current = '';
      setInputValue('');
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      setIsComposing(false);
      setHasManualSelection(false);
      return;
    }

    if (tabChanged) {
      cancelPendingBlur();
      isDirtyRef.current = false;
      suppressInlineRef.current = false;
      isComposingRef.current = false;
      hasManualSelectionRef.current = false;
      setIsComposing(false);
      setHasManualSelection(false);
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
      if (isNewTab) {
        suppressNextDropdownRef.current = true;
        setOmniboxDropdownOpen(false);
        focusInputReliably(false);
      } else {
        setOmniboxDropdownOpen(false);
        setIsEditing(false);
      }
      return;
    }

    const inputFocused = document.activeElement === inputRef.current;
    if (!inputFocused && !isDirtyRef.current && url !== lastSyncedUrlRef.current) {
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
    }
  }, [activeTab, activeTab?.id, activeTab?.url, cancelPendingBlur, focusInputReliably, setOmniboxDropdownOpen]);

  useEffect(() => {
    if (omniboxFocusTrigger > 0) {
      focusInputReliably(true);
    }
  }, [omniboxFocusTrigger, focusInputReliably]);

  const workspaceMap = useMemo(() => {
    const map = new Map<string, (typeof workspaces)[number]>();
    for (const ws of workspaces) map.set(ws.id, ws);
    return map;
  }, [workspaces]);

  useEffect(() => {
    if (!omniboxDropdownOpen) return;
    const q = inputValue.trim();
    if (!q || q.startsWith('?') || !shouldFetchRemoteOmniboxSuggestions(q)) {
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
  }, [api, inputValue, omniboxDropdownOpen, activeWorkspaceId, activeWorkspace?.strictIsolation]);

  const activeCustomEngine = useMemo(() => {
    const q = inputValue.trim();
    if (!q.startsWith('@') && !q.startsWith('!')) return null;
    const token = q.slice(1).split(/\s+/)[0]?.toLowerCase() ?? '';
    if (!token) return null;
    return (
      settings.customSearchEngines.find((e) => e.keyword.toLowerCase() === token) ?? null
    );
  }, [inputValue, settings.customSearchEngines]);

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
      defaultSearchEngineId: settings.defaultSearchEngineId,
      customSearchEngines: settings.customSearchEngines,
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
    settings.defaultSearchEngineId,
    settings.customSearchEngines,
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
      q.includes('://')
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
    return {
      host: cleanHost,
      url: hostRootUrl,
    };
  }, [inputValue, isEditing, isComposing, hasManualSelection, suggestions]);

  const inlineDisplayValue = useMemo(() => {
    if (!inlineAutofill) return inputValue;
    return `${inputValue}${inlineAutofill.host.slice(inputValue.length)}`;
  }, [inputValue, inlineAutofill]);

  useLayoutEffect(() => {
    if (!inlineAutofill || !isEditing || isComposingRef.current) return;
    if (suppressInlineRef.current) return;
    const el = inputRef.current;
    if (!el || document.activeElement !== el) return;
    const typedLen = inputValue.length;
    const totalLen = inlineDisplayValue.length;
    if (totalLen > typedLen) {
      try {
        el.setSelectionRange(typedLen, totalLen);
      } catch {
        // ignore if input is not selectable
      }
    }
  }, [inlineAutofill, isEditing, inputValue, inlineDisplayValue]);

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
      const clampedLeft = Math.max(12, Math.min(rect.left, vw - desiredWidth - 12));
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
    if (ro && omniboxContainerRef.current) {
      ro.observe(omniboxContainerRef.current);
    }
    window.addEventListener('resize', updateBox);
    window.addEventListener('scroll', updateBox, true);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', updateBox);
      window.removeEventListener('scroll', updateBox, true);
    };
  }, [omniboxDropdownOpen, suggestions.length, isEditing]);

  useEffect(() => {
    setSelectedIndex(0);
    hasManualSelectionRef.current = false;
    setHasManualSelection(false);
  }, [suggestions.length, inputValue]);

  const safeSelectedIndex =
    suggestions.length > 0 ? Math.min(selectedIndex, suggestions.length - 1) : 0;

  const finishNavigationUi = useCallback(() => {
    cancelPendingFocus();
    isDirtyRef.current = false;
    suppressInlineRef.current = false;
    hasManualSelectionRef.current = false;
    setHasManualSelection(false);
    setIsComposing(false);
    setOmniboxDropdownOpen(false);
    setIsEditing(false);
    inputRef.current?.blur();
  }, [cancelPendingFocus, setOmniboxDropdownOpen]);

  const executeSuggestion = useCallback(
    async (item: OmniboxSuggestion, openInNewTab = false) => {
      finishNavigationUi();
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
        await api.tabs.activate(item.tabId);
      } else if (!openInNewTab && activeTabId) {
        await api.tabs.navigate(activeTabId, item.url);
      } else {
        await api.tabs.create({ url: item.url, activate: true });
      }
    },
    [api, activeTabId, finishNavigationUi, showToast, t]
  );

  const submitCurrentInput = useCallback(
    async (opts?: { openInNewTab?: boolean }) => {
      const openInNewTab = Boolean(opts?.openInNewTab);
      const raw = inputValue.trim();
      if (!raw) {
        finishNavigationUi();
        return;
      }

      let activeSuggestions = suggestions;
      if (
        omniboxDropdownOpen &&
        latestRemoteQueryRef.current !== raw &&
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
            defaultSearchEngineId: settings.defaultSearchEngineId,
            customSearchEngines: settings.customSearchEngines,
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
        if (!openInNewTab && activeTabId) {
          await api.tabs.navigate(activeTabId, inlineAutofill.url);
        } else {
          await api.tabs.create({ url: inlineAutofill.url, activate: true });
        }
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
      if (raw.startsWith('?')) {
        const forcedQuery = raw.slice(1).trim();
        finishNavigationUi();
        if (!forcedQuery) return;
        const defaultEngine =
          settings.customSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
          SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ??
          SEARCH_ENGINES[0]!;
        const searchUrl = buildSearchUrlForEngine(defaultEngine, forcedQuery);
        if (!openInNewTab && activeTabId) {
          await api.tabs.navigate(activeTabId, searchUrl);
        } else {
          await api.tabs.create({ url: searchUrl, activate: true });
        }
        return;
      }

      const defaultEngine =
        settings.customSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
        SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ??
        SEARCH_ENGINES[0]!;
      const destination = !looksLikeUrlInput(raw)
        ? buildSearchUrlForEngine(defaultEngine, raw)
        : raw;

      finishNavigationUi();
      if (!openInNewTab && activeTabId) {
        await api.tabs.navigate(activeTabId, destination);
      } else {
        await api.tabs.create({ url: destination, activate: true });
      }
    },
    [
      inputValue,
      suggestions,
      omniboxDropdownOpen,
      safeSelectedIndex,
      inlineAutofill,
      executeSuggestion,
      finishNavigationUi,
      activeTabId,
      api,
      bookmarks,
      tabs,
      activeWorkspaceId,
      activeWorkspace,
      workspaceMap,
      settings.defaultSearchEngineId,
      settings.customSearchEngines,
    ]
  );

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    await submitCurrentInput();
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;

    if (e.key === 'Backspace' || e.key === 'Delete' || e.key === 'ArrowLeft' || e.key === 'Home' || e.key === 'End') {
      suppressInlineRef.current = true;
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      suppressInlineRef.current = false;
    }

    if (e.key === 'Enter') {
      e.preventDefault();
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        const expanded = expandCtrlEnterHost(inputValue);
        if (expanded) {
          finishNavigationUi();
          if (!e.shiftKey && activeTabId) {
            void api.tabs.navigate(activeTabId, expanded);
          } else {
            void api.tabs.create({ url: expanded, activate: true });
          }
          return;
        }
      }
      void submitCurrentInput({ openInNewTab: e.altKey });
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (!omniboxDropdownOpen) {
        setOmniboxDropdownOpen(true);
      }
      hasManualSelectionRef.current = true;
      setHasManualSelection(true);
      setSelectedIndex((i) => Math.min(i + 1, Math.max(0, suggestions.length - 1)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      hasManualSelectionRef.current = true;
      setHasManualSelection(true);
      if (!omniboxDropdownOpen) {
        setOmniboxDropdownOpen(true);
        setSelectedIndex(Math.max(0, suggestions.length - 1));
      } else {
        setSelectedIndex((i) => Math.max(i - 1, 0));
      }
    } else if (
      e.key === 'ArrowRight' &&
      inlineAutofill &&
      inputRef.current &&
      inputRef.current.selectionStart === inputValue.length &&
      inputRef.current.selectionEnd === inlineDisplayValue.length
    ) {
      e.preventDefault();
      suppressInlineRef.current = true;
      isDirtyRef.current = true;
      setInputValue(inlineAutofill.host);
      window.requestAnimationFrame(() => {
        const el = inputRef.current;
        if (el) {
          const len = inlineAutofill.host.length;
          el.setSelectionRange(len, len);
        }
      });
    } else if (e.key === 'Tab' && inlineAutofill) {
      e.preventDefault();
      suppressInlineRef.current = true;
      isDirtyRef.current = true;
      setInputValue(inlineAutofill.host);
      window.requestAnimationFrame(() => {
        const el = inputRef.current;
        if (el) {
          const len = inlineAutofill.host.length;
          el.setSelectionRange(len, len);
        }
      });
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      cancelPendingFocus();
      cancelPendingBlur();
      isDirtyRef.current = false;
      suppressInlineRef.current = false;
      isComposingRef.current = false;
      hasManualSelectionRef.current = false;
      setIsComposing(false);
      setHasManualSelection(false);
      const url = activeTabUrlRef.current;
      lastSyncedUrlRef.current = url;
      setInputValue(url === 'aether://newtab' ? '' : url);
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      inputRef.current?.blur();
    }
  };

  const handleClearInput = useCallback(() => {
    cancelPendingBlur();
    cancelPendingFocus();
    isDirtyRef.current = true;
    suppressInlineRef.current = true;
    hasManualSelectionRef.current = false;
    setHasManualSelection(false);
    setInputValue('');
    setIsEditing(true);
    const el = inputRef.current;
    if (el && document.activeElement !== el) {
      el.focus();
    }
  }, [cancelPendingBlur, cancelPendingFocus]);

  const handleBeforeActionOpen = useCallback(() => {
    cancelPendingBlur();
    setOmniboxDropdownOpen(false);
    setBookmarkPopoverOpen(false);
  }, [cancelPendingBlur, setOmniboxDropdownOpen]);

  const handleOpenBookmarkPopover = useCallback(async () => {
    if (!activeTab || !isWebPage) return;
    cancelPendingBlur();
    setOmniboxDropdownOpen(false);
    setPageActionsOpen(false);
    setActivePopover('none');
    if (existingBookmark) {
      setBmTitle(existingBookmark.title);
      setBmFolder(existingBookmark.folder || BOOKMARKS_BAR_FOLDER_ID);
      setBookmarkPopoverOpen(true);
      return;
    }
    setBookmarkPending(true);
    try {
      const defaultTitle = activeTab.title || activeTab.url;
      await api.bookmarks.add({
        title: defaultTitle,
        url: activeTab.url,
        favicon: activeTab.favicon,
        folder: BOOKMARKS_BAR_FOLDER_ID,
      });
      await refreshBookmarks();
      setBmTitle(defaultTitle);
      setBmFolder(BOOKMARKS_BAR_FOLDER_ID);
      setBookmarkPopoverOpen(true);
      showToast(t('toolbar.bookmarkPage'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBookmarkPending(false);
    }
  }, [
    activeTab,
    isWebPage,
    existingBookmark,
    api,
    refreshBookmarks,
    showToast,
    t,
    cancelPendingBlur,
    setOmniboxDropdownOpen,
    setActivePopover,
  ]);

  useEffect(() => {
    const onOpenBookmark = (e: Event) => {
      if (!activeTab || !isWebPage) return;
      e.preventDefault();
      void handleOpenBookmarkPopover();
    };
    const onFocusSearch = () => {
      cancelPendingBlur();
      isDirtyRef.current = true;
      suppressInlineRef.current = true;
      setInputValue((prev) => (prev.startsWith('?') ? prev : '? '));
      setIsEditing(true);
      setOmniboxDropdownOpen(true);
      window.requestAnimationFrame(() => {
        const el = inputRef.current;
        if (!el) return;
        el.focus();
        const len = el.value.length;
        el.setSelectionRange(len, len);
      });
    };
    window.addEventListener('aether:open-bookmark-popover', onOpenBookmark);
    window.addEventListener('aether:focus-omnibox-search', onFocusSearch);
    return () => {
      window.removeEventListener('aether:open-bookmark-popover', onOpenBookmark);
      window.removeEventListener('aether:focus-omnibox-search', onFocusSearch);
    };
  }, [activeTab, isWebPage, handleOpenBookmarkPopover, cancelPendingBlur, setOmniboxDropdownOpen]);

  const handleSaveBookmarkPopover = async (folderOverride?: string) => {
    if (!existingBookmark) {
      setBookmarkPopoverOpen(false);
      return;
    }
    const targetFolder = (folderOverride ?? bmFolder).trim() || BOOKMARKS_BAR_FOLDER_ID;
    try {
      await api.bookmarks.update(existingBookmark.id, {
        title: bmTitle.trim() || existingBookmark.title,
        folder: targetFolder,
      });
      await refreshBookmarks();
      setBookmarkPopoverOpen(false);
      showToast(t('bookmarks.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRemoveBookmarkPopover = async () => {
    if (!existingBookmark) return;
    try {
      await api.bookmarks.remove(existingBookmark.id);
      await refreshBookmarks();
      setBookmarkPopoverOpen(false);
      showToast(t('toolbar.removeBookmark'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const isInternalTab =
    !activeTab ||
    !activeTab.url ||
    activeTab.url.startsWith('aether://') ||
    activeTab.url === 'about:blank';

  const secState = isInternalTab
    ? 'internal'
    : activeSiteSecurity?.state ??
      (activeTab.url.startsWith('https://') ? 'secure' : 'insecure');

  const renderSecurityIcon = () => {
    if (secState === 'internal') return <AetherPageMark className="w-3.5 h-3.5 text-accent" />;
    if (secState === 'secure') return <Lock className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />;
    if (secState === 'warning' || secState === 'insecure') {
      return <AlertTriangle className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />;
    }
    return <Globe className="w-3.5 h-3.5 text-chrome-muted" />;
  };

  const displayedInputValue = !activeTab && !isEditing ? '' : isEditing ? inlineDisplayValue : inputValue;
  const rawDisplayParts = !isEditing ? splitUrlForDisplay(displayedInputValue) : null;
  const maxHostChars =
    urlSlotWidth > 0
      ? Math.max(18, Math.floor((urlSlotWidth - (rawDisplayParts?.rest ? 48 : 12)) / 7.5))
      : 0;
  const displayParts = rawDisplayParts
    ? {
        ...rawDisplayParts,
        host:
          maxHostChars > 0
            ? elideHostPreservingRegistrableDomain(rawDisplayParts.host, maxHostChars)
            : rawDisplayParts.host,
      }
    : null;
  const isCaptionPopoverOpen =
    activePopover === 'site-info' ||
    activePopover === 'shield' ||
    activePopover === 'translate' ||
    activePopover === 'boost' ||
    activePopover === 'password';
  const isCaptionActive =
    !captionInline ||
    isEditing ||
    omniboxDropdownOpen ||
    bookmarkPopoverOpen ||
    bookmarkPending ||
    pageActionsOpen ||
    isCaptionPopoverOpen;
  const captionIdleHost = displayParts?.host ?? '';
  const captionIdleText = !isInternalTab
    ? captionIdleHost || displayedInputValue
    : !activeTab?.url || activeTab.url === 'aether://newtab'
      ? t('omnibox.placeholder')
      : activeTab.url;

  const closeOnBlur = useCallback(() => {
    setOmniboxDropdownOpen(false);
    const liveValue = inputRef.current?.value ?? '';
    if (!isDirtyRef.current || liveValue.trim() === '') {
      isDirtyRef.current = false;
      suppressInlineRef.current = false;
      const url = activeTabUrlRef.current;
      setInputValue(!url || url === 'aether://newtab' ? '' : url);
      setIsEditing(false);
    }
  }, [setOmniboxDropdownOpen]);

  const isInsideOmniboxFocusZone = (node: Node | null): boolean => {
    if (!node) return false;
    if (
      omniboxContainerRef.current?.contains(node) ||
      document.getElementById('aether-omnibox-listbox')?.contains(node)
    ) {
      return true;
    }
    return node instanceof Element && Boolean(node.closest('[role="dialog"]'));
  };

  const scheduleBlurCheck = (e?: React.FocusEvent<HTMLElement>) => {
    selectAllOnMouseUpRef.current = false;
    isComposingRef.current = false;
    setIsComposing(false);
    cancelPendingBlur();

    const related = e?.relatedTarget as Node | null;
    if (related) {
      if (isInsideOmniboxFocusZone(related)) {
        return;
      }
      closeOnBlur();
      return;
    }

    blurTimerRef.current = window.setTimeout(() => {
      blurTimerRef.current = null;
      const activeEl = document.activeElement;
      if (activeEl === inputRef.current || isInsideOmniboxFocusZone(activeEl)) {
        return;
      }
      closeOnBlur();
    }, 0);
  };

  return (
    <div
      ref={omniboxContainerRef}
      className={
        captionInline
          ? 'relative flex-1 min-w-0 max-w-[460px]'
          : compactIsland
            ? 'relative w-full min-w-0'
            : 'relative flex-1 min-w-0 max-w-3xl mx-auto'
      }
    >
      <form
        onSubmit={handleSubmit}
        onBlur={scheduleBlurCheck}
        data-private-mode={isPrivateMode ? 'true' : undefined}
        data-caption-inline={captionInline ? 'true' : undefined}
        data-no-drag={captionInline ? 'true' : undefined}
        className={`aether-omnibox app-no-drag flex items-center rounded-full border transition-[background-color,border-color,box-shadow] duration-150 ${
          captionInline
            ? isCaptionActive
              ? isPrivateMode
                ? 'h-[28px] px-2.5 gap-1.5 border-[var(--aether-private-border)] bg-chrome-surface shadow-[0_0_0_2px_var(--aether-private-border)]'
                : 'h-[28px] px-2.5 gap-1.5 border-accent bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[0_0_0_2px_var(--aether-accent-ring)]'
              : isPrivateMode
                ? 'group h-[28px] px-2.5 gap-1.5 border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] hover:bg-[var(--aether-private-bg-hover)]'
                : 'group h-[28px] px-2.5 gap-1.5 border-chrome bg-chrome-surface/65 hover:bg-chrome-elevated/85 hover:border-chrome-strong'
            : `h-[32px] px-2.5 gap-1.5 ${
                omniboxDropdownOpen || isEditing
                  ? isPrivateMode
                    ? 'border-[var(--aether-private-border)] shadow-[0_0_0_2px_var(--aether-private-border)] bg-chrome-surface'
                    : 'border-accent shadow-[0_0_0_3px_var(--aether-accent-ring),var(--aether-shadow-rest)] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))]'
                  : isPrivateMode
                    ? 'bg-chrome-input border-[var(--aether-private-border)] hover:border-chrome-strong shadow-[inset_0_1px_1px_rgba(0,0,0,0.05)]'
                    : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border-[var(--aether-tonal-surface-high)] hover:border-[var(--aether-tonal-surface-highest)] shadow-[var(--aether-shadow-rest)]'
              }`
        }`}
      >
        {isPrivateMode && (
          <span
            data-omnibox-private-pill="true"
            title={t('private.badge')}
            aria-label={t('private.badge')}
            className={`inline-flex items-center justify-center rounded-full bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] border border-[var(--aether-private-border)] shrink-0 ${
              captionInline || compactIsland
                ? 'w-5 h-5'
                : 'gap-1 h-5 px-2 text-[11px] font-semibold'
            }`}
          >
            <EyeOff className="w-3 h-3 text-[var(--aether-private-fg)] shrink-0" />
            {!captionInline && !compactIsland && <span>{t('private.badge')}</span>}
          </span>
        )}
        <button
          type="button"
          aria-label={t('omnibox.siteSecurity')}
          aria-expanded={activePopover === 'site-info'}
          title={t('siteInfo.permissions')}
          onMouseDown={(e) => {
            if (e.button === 0) e.preventDefault();
          }}
          onClick={() => {
            cancelPendingBlur();
            setOmniboxDropdownOpen(false);
            setBookmarkPopoverOpen(false);
            setPageActionsOpen(false);
            setActivePopover(activePopover === 'site-info' ? 'none' : 'site-info');
          }}
          className={`flex items-center justify-center rounded-full transition-colors shrink-0 ${
            captionInline ? 'w-5 h-5' : 'w-6 h-6'
          } ${
            activePopover === 'site-info'
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : secState === 'insecure' || secState === 'warning'
                ? 'bg-[var(--aether-warning-bg)] hover:opacity-90'
                : 'hover:bg-[var(--aether-tonal-surface-high)]'
          }`}
        >
          {renderSecurityIcon()}
        </button>

        {isEditing && activeCustomEngine && (
          <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold shrink-0">
            {activeCustomEngine.name}
          </span>
        )}

        <div
          ref={urlSlotRef}
          className="relative flex-1 min-w-[120px] h-full flex items-center cursor-text"
          onClick={() => {
            setIsEditing(true);
            inputRef.current?.focus();
          }}
        >
          {captionInline && !isCaptionActive ? (
            <span
              dir="ltr"
              style={{ unicodeBidi: 'isolate' }}
              title={activeTab?.url || undefined}
              className={`text-[12px] truncate select-none leading-none ${
                !isInternalTab
                  ? 'font-medium text-chrome-secondary group-hover:text-chrome'
                  : 'text-chrome-muted'
              }`}
            >
              {captionIdleText}
            </span>
          ) : (
            displayParts && (
              <div
                aria-hidden="true"
                dir="ltr"
                style={{ unicodeBidi: 'isolate' }}
                className="pointer-events-none absolute inset-0 flex items-center text-[13px] truncate select-none"
              >
                <span className="text-chrome-muted/65">{displayParts.protocol}</span>
                <span className="font-medium text-chrome">{displayParts.host}</span>
                <span className="text-chrome-muted truncate">{displayParts.rest}</span>
              </div>
            )
          )}
          <input
            ref={inputRef}
            type="text"
            dir="ltr"
            style={{ unicodeBidi: 'isolate' }}
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={omniboxDropdownOpen && suggestions.length > 0}
            aria-controls="aether-omnibox-listbox"
            aria-activedescendant={
              omniboxDropdownOpen && suggestions[safeSelectedIndex]
                ? `aether-omnibox-opt-${safeSelectedIndex}`
                : undefined
            }
            aria-label={t('omnibox.placeholder')}
            value={displayedInputValue}
            onChange={(e) => {
              isDirtyRef.current = true;
              hasManualSelectionRef.current = false;
              setHasManualSelection(false);
              setInputValue(e.target.value);
              if (!omniboxDropdownOpen) setOmniboxDropdownOpen(true);
            }}
            onCompositionStart={() => {
              isComposingRef.current = true;
              setIsComposing(true);
            }}
            onCompositionEnd={() => {
              isComposingRef.current = false;
              setIsComposing(false);
            }}
            onPaste={() => {
              isDirtyRef.current = true;
              suppressInlineRef.current = true;
              hasManualSelectionRef.current = false;
              setHasManualSelection(false);
              setIsEditing(true);
              setOmniboxDropdownOpen(true);
            }}
            onMouseDown={(e) => {
              mouseDownXRef.current = e.clientX;
              if (inlineAutofill) {
                suppressInlineRef.current = true;
              }
              if (!omniboxDropdownOpen) {
                suppressNextDropdownRef.current = false;
                setOmniboxDropdownOpen(true);
              }
            }}
            onFocus={(e) => {
              cancelPendingBlur();
              setIsEditing(true);
              if (suppressNextDropdownRef.current) {
                suppressNextDropdownRef.current = false;
              } else {
                setOmniboxDropdownOpen(true);
              }
              setActivePopover('none');
              setBookmarkPopoverOpen(false);
              if (!isDirtyRef.current && e.target.value) {
                selectAllOnMouseUpRef.current = true;
                e.target.select();
              }
            }}
            onMouseUp={(e) => {
              const moved =
                mouseDownXRef.current !== null && Math.abs(e.clientX - mouseDownXRef.current) >= 4;
              mouseDownXRef.current = null;
              if (selectAllOnMouseUpRef.current) {
                if (!moved) {
                  e.preventDefault();
                }
                selectAllOnMouseUpRef.current = false;
              }
            }}
            onKeyDown={handleKeyDown}
            title={!isEditing ? activeTab?.url || undefined : undefined}
            placeholder={t('omnibox.placeholder')}
            className={
              captionInline && !isCaptionActive
                ? 'absolute inset-0 w-full h-full opacity-0 cursor-text outline-none'
                : `w-full bg-transparent text-[13px] font-normal outline-none placeholder:text-chrome-muted ${
                    displayParts ? 'text-transparent caret-transparent' : 'text-chrome'
                  }`
            }
            spellCheck={false}
            autoComplete="off"
          />
          {isEditing && inputValue.length > 0 && (
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onMouseDown={(e) => {
                if (e.button !== 0) return;
                e.preventDefault();
                e.stopPropagation();
                handleClearInput();
              }}
              onClick={(e) => {
                e.stopPropagation();
                if (inputValue.length > 0) {
                  handleClearInput();
                }
              }}
              className="flex items-center justify-center w-6 h-6 rounded-full text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] shrink-0 transition-colors"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        {(!captionInline || isCaptionActive) && (
          <OmniboxActions
            activeTab={activeTab}
            activeWorkspace={activeWorkspace}
            hideWorkspaceBadge={compactIsland || captionInline}
            compact={compactIsland || (urlSlotWidth > 0 && urlSlotWidth < 140)}
            isWebPage={isWebPage}
            isBookmarked={isBookmarked}
            isTranslated={isTranslated}
            hasActiveBoost={hasActiveBoost}
            bookmarkPopoverOpen={bookmarkPopoverOpen}
            bookmarkBtnRef={bookmarkBtnRef}
            pageActionsOpen={pageActionsOpen}
            onPageActionsOpenChange={setPageActionsOpen}
            onBeforeActionOpen={handleBeforeActionOpen}
            onOpenBookmarkPopover={handleOpenBookmarkPopover}
            onToggleReaderMode={toggleReaderMode}
          />
        )}
      </form>

      <BookmarkEditPopover
        open={bookmarkPopoverOpen}
        bookmark={existingBookmark}
        anchorRef={bookmarkBtnRef}
        title={bmTitle}
        folder={bmFolder}
        folders={bookmarkFolders}
        onChangeTitle={setBmTitle}
        onChangeFolder={setBmFolder}
        onSave={handleSaveBookmarkPopover}
        onRemove={handleRemoveBookmarkPopover}
        onClose={() => setBookmarkPopoverOpen(false)}
      />

      {omniboxDropdownOpen && suggestions.length > 0 && (
        <FloatingLayerPortal>
          <OmniboxSuggestions
            suggestions={suggestions}
            selectedIndex={safeSelectedIndex}
            inputValue={inputValue}
            activeWorkspaceId={activeWorkspaceId}
            workspaceMap={workspaceMap}
            positionClassName="fixed z-50"
            topClassName=""
            panelClassName="max-w-[calc(100vw-24px)]"
            style={
              dropdownPos
                ? {
                    top: `${dropdownPos.top}px`,
                    left: `${dropdownPos.left}px`,
                    width: `${dropdownPos.width}px`,
                  }
                : undefined
            }
            onSelect={executeSuggestion}
            onHover={(idx) => {
              hasManualSelectionRef.current = true;
              setSelectedIndex(idx);
            }}
          />
        </FloatingLayerPortal>
      )}
    </div>
  );
});

Omnibox.displayName = 'Omnibox';
