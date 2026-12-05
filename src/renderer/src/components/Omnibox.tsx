import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ClipboardPaste,
  Globe,
  Lock,
  Sparkles,
  X,
} from 'lucide-react';
import type { OmniboxSuggestion } from '@shared/types';
import {
  useBookmarks,
  useOmniboxOverlay,
  useOverlay,
  useSettings,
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
import { OmniboxSuggestions } from './omnibox/OmniboxSuggestions';
import {
  buildOmniboxSuggestions,
  expandCtrlEnterHost,
  extractCleanHost,
  shouldExecuteOmniboxSuggestion,
  shouldFetchRemoteOmniboxSuggestions,
  splitUrlForDisplay,
} from './omnibox/omniboxUtils';

export const Omnibox: React.FC = () => {
  const { api, settings, boosts } = useSettings();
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
  const { activePopover, setActivePopover } = useOverlay();
  const {
    omniboxDropdownOpen,
    setOmniboxDropdownOpen,
    omniboxFocusTrigger,
  } = useOmniboxOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const inputRef = useRef<HTMLInputElement>(null);
  const [inputValue, setInputValue] = useState('');
  const [isEditing, setIsEditing] = useState(false);
  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [bookmarkPopoverOpen, setBookmarkPopoverOpen] = useState(false);
  const [bmTitle, setBmTitle] = useState('');
  const [bmFolder, setBmFolder] = useState('Bookmarks Bar');

  const isWebPage = Boolean(activeTab && !activeTab.url.startsWith('aether://'));
  const existingBookmark = useMemo(() => {
    if (!activeTab || !isWebPage) return null;
    return bookmarks.find((b) => b.url === activeTab.url) ?? null;
  }, [bookmarks, activeTab, isWebPage]);
  const isBookmarked = Boolean(existingBookmark);

  const bookmarkFolders = useMemo(() => {
    const set = new Set<string>(['Bookmarks Bar']);
    for (const b of bookmarks) set.add(b.folder || 'Bookmarks Bar');
    return Array.from(set);
  }, [bookmarks]);

  useEffect(() => {
    setBookmarkPopoverOpen(false);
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
  const selectAllOnMouseUpRef = useRef(false);
  const mouseDownXRef = useRef<number | null>(null);
  const suppressNextDropdownRef = useRef(false);
  const suppressInlineRef = useRef(false);
  const hasManualSelectionRef = useRef(false);
  const latestRemoteQueryRef = useRef<string>('');
  const remoteSuggestSeqRef = useRef<number>(0);
  const focusRafRef = useRef<number | null>(null);
  const focusTimerRef = useRef<number | null>(null);
  const blurTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return api.on.dismissOverlays(() => {
      setBookmarkPopoverOpen(false);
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
      if (blurTimerRef.current !== null) {
        window.clearTimeout(blurTimerRef.current);
        blurTimerRef.current = null;
      }
    },
    [cancelPendingFocus]
  );

  const focusInputReliably = useCallback(
    (selectAll = true) => {
      cancelPendingFocus();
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
    [cancelPendingFocus]
  );

  const prevTabIdRef = useRef<string | null>(null);
  useEffect(() => {
    const url = activeTab?.url ?? '';
    const isNewTab = !url || url === 'aether://newtab';
    const tabChanged = (activeTab?.id ?? null) !== prevTabIdRef.current;
    prevTabIdRef.current = activeTab?.id ?? null;

    if (!activeTab) {
      isDirtyRef.current = false;
      lastSyncedUrlRef.current = '';
      setInputValue('');
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      return;
    }

    if (tabChanged) {
      isDirtyRef.current = false;
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
      if (isNewTab) {
        suppressNextDropdownRef.current = true;
        setOmniboxDropdownOpen(false);
        focusInputReliably(false);
      }
      return;
    }

    const inputFocused = document.activeElement === inputRef.current;
    if (!inputFocused && !isDirtyRef.current && url !== lastSyncedUrlRef.current) {
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
    }
  }, [activeTab, activeTab?.id, activeTab?.url, focusInputReliably, setOmniboxDropdownOpen]);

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
    if (!q || q.startsWith('?')) {
      remoteSuggestSeqRef.current += 1;
      latestRemoteQueryRef.current = '';
      setRemoteSuggestions([]);
      return;
    }
    if (latestRemoteQueryRef.current !== q) {
      setRemoteSuggestions([]);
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

  const suggestions = useMemo(
    () =>
      buildOmniboxSuggestions({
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
      }),
    [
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
    ]
  );

  const inlineAutofill = useMemo(() => {
    const q = inputValue.trim();
    if (
      !isEditing ||
      suppressInlineRef.current ||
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
    return {
      host: cleanHost,
      url: top.url,
    };
  }, [inputValue, isEditing, suggestions]);

  useEffect(() => {
    setSelectedIndex(0);
    hasManualSelectionRef.current = false;
  }, [suggestions.length, inputValue]);

  const safeSelectedIndex =
    suggestions.length > 0 ? Math.min(selectedIndex, suggestions.length - 1) : 0;

  const finishNavigationUi = useCallback(() => {
    cancelPendingFocus();
    isDirtyRef.current = false;
    suppressInlineRef.current = false;
    hasManualSelectionRef.current = false;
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
      if (inlineAutofill) {
        finishNavigationUi();
        if (!openInNewTab && activeTabId) {
          await api.tabs.navigate(activeTabId, inlineAutofill.url);
        } else {
          await api.tabs.create({ url: inlineAutofill.url, activate: true });
        }
        return;
      }
      if (raw.startsWith('?')) {
        finishNavigationUi();
        return;
      }
      finishNavigationUi();
      if (!openInNewTab && activeTabId) {
        await api.tabs.navigate(activeTabId, raw);
      } else {
        await api.tabs.create({ url: raw, activate: true });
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
    if (e.key === 'Backspace' || e.key === 'Delete') {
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
      setSelectedIndex((i) => Math.min(i + 1, Math.max(0, suggestions.length - 1)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      hasManualSelectionRef.current = true;
      setSelectedIndex((i) => Math.max(i - 1, 0));
    } else if (
      e.key === 'ArrowRight' &&
      inlineAutofill &&
      inputRef.current &&
      inputRef.current.selectionStart === inputValue.length &&
      inputRef.current.selectionEnd === inputValue.length
    ) {
      e.preventDefault();
      isDirtyRef.current = true;
      setInputValue(inlineAutofill.host);
    } else if (e.key === 'Tab' && inlineAutofill) {
      e.preventDefault();
      isDirtyRef.current = true;
      setInputValue(inlineAutofill.host);
    } else if (e.key === 'Tab' && omniboxDropdownOpen && suggestions[safeSelectedIndex]) {
      e.preventDefault();
      const s = suggestions[safeSelectedIndex];
      isDirtyRef.current = true;
      setInputValue(s.type === 'calculator' ? s.url : s.url || s.title);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      cancelPendingFocus();
      isDirtyRef.current = false;
      suppressInlineRef.current = false;
      hasManualSelectionRef.current = false;
      const url = activeTab?.url ?? '';
      lastSyncedUrlRef.current = url;
      setInputValue(url === 'aether://newtab' ? '' : url);
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      inputRef.current?.blur();
    }
  };

  const handlePasteAndGo = async () => {
    try {
      const clip = (await navigator.clipboard.readText()).trim();
      if (!clip) {
        showToast(t('omnibox.clipboardEmpty'), 'info');
        return;
      }
      finishNavigationUi();
      setInputValue(clip);
      if (activeTabId) {
        await api.tabs.navigate(activeTabId, clip);
      } else {
        await api.tabs.create({ url: clip, activate: true });
      }
    } catch {
      showToast(t('omnibox.clipboardError'), 'error');
    }
  };

  const handleOpenBookmarkPopover = async () => {
    if (!activeTab || !isWebPage) return;
    if (existingBookmark) {
      setBmTitle(existingBookmark.title);
      setBmFolder(existingBookmark.folder || 'Bookmarks Bar');
      setBookmarkPopoverOpen(true);
      return;
    }
    const defaultTitle = activeTab.title || activeTab.url;
    await api.bookmarks.add({
      title: defaultTitle,
      url: activeTab.url,
      favicon: activeTab.favicon,
      folder: 'Bookmarks Bar',
    });
    await refreshBookmarks();
    setBmTitle(defaultTitle);
    setBmFolder('Bookmarks Bar');
    setBookmarkPopoverOpen(true);
    showToast(t('toolbar.bookmarkPage'), 'success');
  };

  const handleSaveBookmarkPopover = async (folderOverride?: string) => {
    if (!existingBookmark) {
      setBookmarkPopoverOpen(false);
      return;
    }
    const targetFolder = (folderOverride ?? bmFolder).trim() || 'Bookmarks Bar';
    await api.bookmarks.update(existingBookmark.id, {
      title: bmTitle.trim() || existingBookmark.title,
      folder: targetFolder,
    });
    await refreshBookmarks();
    setBookmarkPopoverOpen(false);
    showToast(t('bookmarks.savedToast'), 'success');
  };

  const handleRemoveBookmarkPopover = async () => {
    if (!existingBookmark) return;
    await api.bookmarks.remove(existingBookmark.id);
    await refreshBookmarks();
    setBookmarkPopoverOpen(false);
    showToast(t('toolbar.removeBookmark'), 'info');
  };

  const secState =
    activeSiteSecurity?.state ??
    (activeTab?.url.startsWith('https://')
      ? 'secure'
      : activeTab?.url.startsWith('aether://')
        ? 'internal'
        : 'insecure');

  const renderSecurityIcon = () => {
    if (secState === 'internal') return <Sparkles className="w-3.5 h-3.5 text-accent" />;
    if (secState === 'secure') return <Lock className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />;
    if (secState === 'warning' || secState === 'insecure') {
      return <AlertTriangle className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />;
    }
    return <Globe className="w-3.5 h-3.5 text-chrome-muted" />;
  };

  const displayedInputValue = !activeTab && !isEditing ? '' : inputValue;
  const displayParts = !isEditing ? splitUrlForDisplay(displayedInputValue) : null;

  return (
    <div className="relative flex-1 min-w-0 max-w-3xl mx-auto">
      <form
        onSubmit={handleSubmit}
        className={`aether-omnibox flex items-center h-[34px] rounded-full bg-chrome-bg border px-2.5 gap-1.5 transition-colors ${
          omniboxDropdownOpen || isEditing
            ? 'border-accent ring-2 ring-[var(--aether-accent-soft)] bg-chrome-surface'
            : 'border-chrome hover:border-[var(--aether-border-strong)]'
        }`}
      >
        <button
          type="button"
          aria-label={t('omnibox.siteSecurity')}
          title={t('siteInfo.permissions')}
          onClick={() => setActivePopover(activePopover === 'site-info' ? 'none' : 'site-info')}
          className="flex items-center justify-center w-6 h-6 rounded-lg hover:bg-chrome-hover shrink-0"
        >
          {renderSecurityIcon()}
        </button>

        {isEditing && activeCustomEngine && (
          <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[11px] font-semibold shrink-0">
            {activeCustomEngine.name}
          </span>
        )}

        <div
          className="relative flex-1 min-w-0 h-full flex items-center cursor-text"
          onClick={() => {
            setIsEditing(true);
            inputRef.current?.focus();
          }}
        >
          {displayParts && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 flex items-center text-[13px] truncate select-none"
            >
              <span className="text-chrome-muted/70">{displayParts.protocol}</span>
              <span className="text-chrome font-medium">{displayParts.host}</span>
              <span className="text-chrome-muted truncate">{displayParts.rest}</span>
            </div>
          )}
          <input
            ref={inputRef}
            type="text"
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
              setInputValue(e.target.value);
              if (!omniboxDropdownOpen) setOmniboxDropdownOpen(true);
            }}
            onPaste={() => {
              isDirtyRef.current = true;
              setIsEditing(true);
              setOmniboxDropdownOpen(true);
            }}
            onMouseDown={(e) => {
              mouseDownXRef.current = e.clientX;
              if (!omniboxDropdownOpen) {
                suppressNextDropdownRef.current = false;
                setOmniboxDropdownOpen(true);
              }
            }}
            onFocus={(e) => {
              if (blurTimerRef.current !== null) {
                window.clearTimeout(blurTimerRef.current);
                blurTimerRef.current = null;
              }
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
            onBlur={() => {
              selectAllOnMouseUpRef.current = false;
              if (blurTimerRef.current !== null) {
                window.clearTimeout(blurTimerRef.current);
              }
              blurTimerRef.current = window.setTimeout(() => {
                blurTimerRef.current = null;
                if (document.activeElement === inputRef.current) return;
                setOmniboxDropdownOpen(false);
                if (!isDirtyRef.current) {
                  setIsEditing(false);
                }
              }, 140);
            }}
            onKeyDown={handleKeyDown}
            placeholder={t('omnibox.placeholder')}
            className={`w-full bg-transparent text-[13px] outline-none placeholder:text-chrome-muted ${
              displayParts ? 'text-transparent caret-transparent' : 'text-chrome'
            }`}
            spellCheck={false}
            autoComplete="off"
          />
          {isEditing && inputValue.length > 0 && (
            <button
              type="button"
              tabIndex={-1}
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onMouseDown={(e) => {
                e.preventDefault();
                isDirtyRef.current = true;
                setInputValue('');
                inputRef.current?.focus();
              }}
              className="p-0.5 rounded-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
          {isEditing && (
            <button
              type="button"
              tabIndex={-1}
              aria-label={t('omnibox.pasteAndGo')}
              title={t('omnibox.pasteAndGo')}
              onMouseDown={(e) => {
                e.preventDefault();
              }}
              onClick={() => void handlePasteAndGo()}
              className="p-1 rounded-full text-chrome-muted hover:text-accent hover:bg-chrome-hover shrink-0"
            >
              <ClipboardPaste className="w-3.5 h-3.5" />
            </button>
          )}
          {inlineAutofill && (
            <button
              type="button"
              tabIndex={-1}
              onMouseDown={(e) => {
                e.preventDefault();
                isDirtyRef.current = true;
                setInputValue(inlineAutofill.host);
                inputRef.current?.focus();
              }}
              className="hidden sm:inline-flex items-center gap-1 ml-1 px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[11px] font-medium shrink-0 hover:opacity-90"
            >
              <span className="truncate max-w-[160px]">→ {inlineAutofill.host}</span>
              <span className="text-[9px] opacity-75 font-mono">↵</span>
            </button>
          )}
        </div>

        <OmniboxActions
          activeTab={activeTab}
          activeWorkspace={activeWorkspace}
          isWebPage={isWebPage}
          isBookmarked={isBookmarked}
          isTranslated={isTranslated}
          hasActiveBoost={hasActiveBoost}
          bookmarkPopoverOpen={bookmarkPopoverOpen}
          onOpenBookmarkPopover={handleOpenBookmarkPopover}
          onToggleReaderMode={toggleReaderMode}
        />
      </form>

      <BookmarkEditPopover
        open={bookmarkPopoverOpen}
        bookmark={existingBookmark}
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
        <OmniboxSuggestions
          suggestions={suggestions}
          selectedIndex={safeSelectedIndex}
          inputValue={inputValue}
          activeWorkspaceId={activeWorkspaceId}
          workspaceMap={workspaceMap}
          onSelect={executeSuggestion}
          onHover={(idx) => {
            hasManualSelectionRef.current = true;
            setSelectedIndex(idx);
          }}
        />
      )}
    </div>
  );
};
