import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Settings2, Shield, ShieldOff, Star } from 'lucide-react';
import type { Tab } from '@shared/types';
import {
  useActiveTabIdSelector,
  useApi,
  useBookmarks,
  useBoosts,
  useOmniboxOverlay,
  usePopoverState,
  useSettingsCore,
  useSiteSecurity,
  useTabsActions,
  useTabSelector,
  useToast,
  useTranslateStates,
  useWorkspacesSelector,
  type TabSelectorState,
} from '../store/useBrowserStore';
import { isBoostActive } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useLatestRef } from '../hooks/useLatestRef';
import { BookmarkEditPopover, OmniboxActions } from './omnibox/OmniboxActions';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { OmniboxSuggestions } from './omnibox/OmniboxSuggestions';
import {
  OmniboxClearButton,
  OmniboxPrivatePill,
  OmniboxSecurityButton,
  OmniboxUrlOverlay,
} from './omnibox/OmniboxUrlDisplay';
import { useOmniboxBookmark } from './omnibox/useOmniboxBookmark';
import { useOmniboxFocusLifecycle } from './omnibox/useOmniboxFocusLifecycle';
import { useOmniboxSubmit } from './omnibox/useOmniboxSubmit';
import { useOmniboxSuggestions } from './omnibox/useOmniboxSuggestions';
import { elideHostPreservingRegistrableDomain, expandCtrlEnterHost, splitUrlForDisplay } from './omnibox/omniboxUtils';

const EMPTY_OMNIBOX_TABS: Tab[] = [];
const selectOmniboxActiveTab = (state: TabSelectorState) => state.activeTab;

function isUrlLikeDraft(raw: string): boolean {
  const v = raw.trim();
  if (!v) return true;
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(v)) return true;
  if (/^aether:\/\//i.test(v) || /^about:/i.test(v)) return true;
  if (/^localhost(?::\d+)?(?:\/|$)/i.test(v)) return true;
  if (/\s/.test(v)) return false;
  return /^[^\s]+\.[^\s]{2,}/i.test(v);
}

export const Omnibox: React.FC<{
  compactIsland?: boolean;
  captionInline?: boolean;
}> = React.memo(({ compactIsland = false, captionInline = false }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { boosts } = useBoosts();
  const { workspaces, activeWorkspaceId, activeWorkspace } = useWorkspacesSelector();
  const activeTab = useTabSelector(selectOmniboxActiveTab);
  const activeTabId = useActiveTabIdSelector();
  const { toggleReaderMode } = useTabsActions();
  const { activeSiteSecurity } = useSiteSecurity();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { translateStates } = useTranslateStates();
  const { activePopover, setActivePopover } = usePopoverState();
  const { omniboxDropdownOpen, setOmniboxDropdownOpen, omniboxFocusTrigger } =
    useOmniboxOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const inputRef = useRef<HTMLInputElement>(null);
  const omniboxContainerRef = useRef<HTMLDivElement>(null);
  const urlSlotRef = useRef<HTMLDivElement>(null);
  const bookmarkBtnRef = useRef<HTMLButtonElement>(null);
  const pageActionsBtnRef = useRef<HTMLButtonElement>(null);
  const [inputValue, setInputValue] = useState('');
  const [isEditing, setIsEditing] = useState(false);
  const [isComposing, setIsComposing] = useState(false);
  const [hasManualSelection, setHasManualSelection] = useState(false);
  const [urlSlotWidth, setUrlSlotWidth] = useState(0);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [bookmarkPopoverOpen, setBookmarkPopoverOpen] = useState(false);
  const [pageActionsOpen, setPageActionsOpen] = useState(false);
  const tabs = useTabSelector(
    useCallback(
      (state: TabSelectorState) =>
        isEditing || omniboxDropdownOpen ? state.tabs : EMPTY_OMNIBOX_TABS,
      [isEditing, omniboxDropdownOpen]
    )
  );

  const isWebPage = Boolean(activeTab && !activeTab.url.startsWith('aether://'));
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  const activeTranslateState = activeTabId ? translateStates[activeTabId] ?? null : null;
  const isTranslated = Boolean(activeTranslateState?.translated);
  const hasActiveBoost = useMemo(() => {
    if (!activeTab || !isWebPage) return false;
    try {
      return isBoostActive(boosts[new URL(activeTab.url).origin]);
    } catch {
      return false;
    }
  }, [activeTab, isWebPage, boosts]);

  const isDirtyRef = useRef(false);
  const lastSyncedUrlRef = useRef<string>('');
  const activeTabUrlRef = useLatestRef<string>(activeTab?.url ?? '');
  const selectAllOnMouseUpRef = useRef(false);
  const mouseDownXRef = useRef<number | null>(null);
  const suppressNextDropdownRef = useRef(false);
  const suppressInlineRef = useRef(false);
  const isComposingRef = useRef(false);
  const hasManualSelectionRef = useRef(false);

  const { cancelPendingBlur, cancelPendingFocus, scheduleBlurCheck } = useOmniboxFocusLifecycle({
    api,
    activeTab,
    omniboxFocusTrigger,
    urlSlotRef,
    inputRef,
    omniboxContainerRef,
    isDirtyRef,
    lastSyncedUrlRef,
    activeTabUrlRef,
    selectAllOnMouseUpRef,
    suppressNextDropdownRef,
    suppressInlineRef,
    isComposingRef,
    hasManualSelectionRef,
    setInputValue,
    setIsEditing,
    setIsComposing,
    setHasManualSelection,
    setUrlSlotWidth,
    setOmniboxDropdownOpen,
    setBookmarkPopoverOpen,
    setPageActionsOpen,
  });

  const {
    workspaceMap,
    activeCustomEngine,
    suggestions,
    inlineAutofill,
    inlineDisplayValue,
    dropdownPos,
    setRemoteSuggestions,
    latestRemoteQueryRef,
    remoteSuggestSeqRef,
  } = useOmniboxSuggestions({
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
    defaultSearchEngineId: settings.defaultSearchEngineId,
    customSearchEngines: settings.customSearchEngines,
  });

  useLayoutEffect(() => {
    if (!inlineAutofill || !isEditing || isComposingRef.current) return;
    if (suppressInlineRef.current) return;
    const el = inputRef.current;
    if (!el || document.activeElement !== el) return;
    if (inlineDisplayValue.length > inputValue.length) {
      try {
        el.setSelectionRange(inputValue.length, inlineDisplayValue.length);
      } catch {
        // ignore if input is not selectable
      }
    }
  }, [inlineAutofill, isEditing, inputValue, inlineDisplayValue]);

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

  const { executeSuggestion, navigateOrCreate, submitCurrentInput } = useOmniboxSubmit({
    api,
    activeTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaceMap,
    bookmarks,
    tabs,
    defaultSearchEngineId: settings.defaultSearchEngineId,
    customSearchEngines: settings.customSearchEngines,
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
  });

  const acceptInlineHost = () => {
    if (!inlineAutofill) return;
    suppressInlineRef.current = true;
    isDirtyRef.current = true;
    setInputValue(inlineAutofill.host);
    window.requestAnimationFrame(() => {
      const el = inputRef.current;
      if (el) el.setSelectionRange(inlineAutofill.host.length, inlineAutofill.host.length);
    });
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (['Backspace', 'Delete', 'ArrowLeft', 'Home', 'End'].includes(e.key)) {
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
          void navigateOrCreate(expanded, e.shiftKey);
          return;
        }
      }
      void submitCurrentInput({ openInNewTab: e.altKey });
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (!omniboxDropdownOpen) setOmniboxDropdownOpen(true);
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
      acceptInlineHost();
    } else if (e.key === 'Tab' && inlineAutofill) {
      e.preventDefault();
      acceptInlineHost();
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
    if (inputRef.current && document.activeElement !== inputRef.current) inputRef.current.focus();
  }, [cancelPendingBlur, cancelPendingFocus]);

  const handleBeforeActionOpen = useCallback(() => {
    cancelPendingBlur();
    setOmniboxDropdownOpen(false);
    setBookmarkPopoverOpen(false);
  }, [cancelPendingBlur, setOmniboxDropdownOpen]);

  const {
    bookmarkPending,
    bmTitle,
    setBmTitle,
    bmFolder,
    setBmFolder,
    existingBookmark,
    isBookmarked,
    bookmarkFolders,
    handleOpenBookmarkPopover,
    handleSaveBookmark,
    handleRemoveBookmark,
  } = useOmniboxBookmark({
    api,
    activeTab,
    isWebPage,
    bookmarks,
    refreshBookmarks,
    inputRef,
    isDirtyRef,
    suppressInlineRef,
    cancelPendingBlur,
    setInputValue,
    setIsEditing,
    setOmniboxDropdownOpen,
    setActivePopover,
    setPageActionsOpen,
    setBookmarkPopoverOpen,
    showToast,
    t,
  });

  const isInternalTab =
    !activeTab || !activeTab.url || activeTab.url.startsWith('aether://') || activeTab.url === 'about:blank';
  const secState = isInternalTab
    ? 'internal'
    : activeSiteSecurity?.state ?? (activeTab.url.startsWith('https://') ? 'secure' : 'insecure');
  const displayedInputValue = !activeTab && !isEditing ? '' : isEditing ? inlineDisplayValue : inputValue;
  const rawDisplayParts = !isEditing ? splitUrlForDisplay(displayedInputValue) : null;
  const maxHostChars =
    urlSlotWidth > 0 ? Math.max(18, Math.floor((urlSlotWidth - (rawDisplayParts?.rest ? 48 : 12)) / 7.5)) : 0;
  const displayParts = rawDisplayParts
    ? {
        ...rawDisplayParts,
        host: maxHostChars > 0 ? elideHostPreservingRegistrableDomain(rawDisplayParts.host, maxHostChars) : rawDisplayParts.host,
      }
    : null;
  const isCaptionPopoverOpen =
    activePopover === 'site-info' ||
    activePopover === 'shield' ||
    activePopover === 'translate' ||
    activePopover === 'boost' ||
    activePopover === 'password';
  const isCaptionActive =
    !captionInline || isEditing || omniboxDropdownOpen || bookmarkPopoverOpen || bookmarkPending || pageActionsOpen || isCaptionPopoverOpen;
  const captionIdleText = !isInternalTab
    ? displayParts?.host || displayedInputValue
    : !activeTab?.url || activeTab.url === 'aether://newtab'
      ? t('omnibox.placeholder')
      : activeTab.url;

  return (
    <div
      ref={omniboxContainerRef}
      className={
        captionInline
          ? 'relative w-full min-w-0 max-w-[560px] mx-auto'
          : compactIsland
            ? 'relative w-full min-w-0'
            : 'relative flex-1 min-w-0 max-w-3xl mx-auto'
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submitCurrentInput();
        }}
        onClick={(e) => {
          if (
            captionInline &&
            !isCaptionActive &&
            !(e.target as HTMLElement | null)?.closest('button')
          ) {
            setIsEditing(true);
            inputRef.current?.focus();
          }
        }}
        onBlur={scheduleBlurCheck}
        data-private-mode={isPrivateMode ? 'true' : undefined}
        data-caption-inline={captionInline ? 'true' : undefined}
        data-no-drag={captionInline ? 'true' : undefined}
        className={`aether-omnibox app-no-drag rounded-full border transition-[background-color,border-color,box-shadow] duration-ae-state ease-ae-out ${
          captionInline && !isCaptionActive
            ? 'grid grid-cols-[1fr_minmax(0,auto)_1fr] items-center cursor-text'
            : 'flex items-center'
        } ${
          captionInline
            ? isCaptionActive
              ? isPrivateMode
                ? 'h-[28px] px-2.5 gap-1.5 border-status-private-border bg-chrome-surface ring-2 ring-[var(--aether-private-border)]'
                : 'h-[28px] px-2.5 gap-1.5 border-accent bg-tonal-tile shadow-ae-focus'
              : isPrivateMode
                ? 'group h-[28px] px-2 gap-1.5 border-status-private-border bg-[var(--aether-private-bg)] hover:bg-[var(--aether-private-bg-hover)]'
                : 'group h-[28px] px-2 gap-1.5 border-chrome bg-chrome-surface/65 hover:bg-chrome-elevated/85 hover:border-chrome-strong'
            : `h-[32px] px-2.5 gap-1.5 ${
                omniboxDropdownOpen || isEditing
                  ? isPrivateMode
                    ? 'border-status-private-border ring-2 ring-[var(--aether-private-border)] bg-chrome-surface'
                    : 'border-accent shadow-ae-focus bg-tonal-tile'
                  : isPrivateMode
                    ? 'bg-chrome-input border-status-private-border hover:border-chrome-strong shadow-ae-rest'
                    : 'bg-tonal-tile border-tonal-surface-high hover:border-tonal-surface-highest shadow-ae-rest'
              }`
        }`}
      >
        {captionInline && !isCaptionActive ? (
          <div className="flex items-center gap-1 justify-self-start shrink-0">
            {isPrivateMode && <OmniboxPrivatePill compact label={t('private.badge')} />}
            <OmniboxSecurityButton
              secState={secState}
              isSiteInfoOpen={false}
              siteSecurityLabel={t('omnibox.siteSecurity')}
              permissionsTitle={t('siteInfo.permissions')}
              onClick={() => {
                cancelPendingBlur();
                setOmniboxDropdownOpen(false);
                setBookmarkPopoverOpen(false);
                setPageActionsOpen(false);
                setActivePopover('site-info');
              }}
            />
          </div>
        ) : (
          <>
            {isPrivateMode && (
              <OmniboxPrivatePill compact={captionInline || compactIsland} label={t('private.badge')} />
            )}
            <OmniboxSecurityButton
              secState={secState}
              isSiteInfoOpen={activePopover === 'site-info'}
              siteSecurityLabel={t('omnibox.siteSecurity')}
              permissionsTitle={t('siteInfo.permissions')}
              onClick={() => {
                cancelPendingBlur();
                setOmniboxDropdownOpen(false);
                setBookmarkPopoverOpen(false);
                setPageActionsOpen(false);
                setActivePopover(activePopover === 'site-info' ? 'none' : 'site-info');
              }}
            />
            {isEditing && activeCustomEngine && (
              <span className="px-2 py-0.5 rounded-full bg-tonal-teal-soft text-[var(--aether-tonal-on-teal-soft)] text-micro font-semibold shrink-0">
                {activeCustomEngine.name}
              </span>
            )}
          </>
        )}
        <div
          ref={urlSlotRef}
          className={`relative min-w-0 h-full flex items-center cursor-text ${
            captionInline && !isCaptionActive ? 'justify-self-center justify-center max-w-full' : 'flex-1'
          }`}
          onClick={() => {
            setIsEditing(true);
            inputRef.current?.focus();
          }}
        >
          <OmniboxUrlOverlay
            captionInline={captionInline}
            isCaptionActive={isCaptionActive}
            isInternalTab={isInternalTab}
            activeTabUrl={activeTab?.url}
            captionIdleText={captionIdleText}
            displayParts={displayParts}
          />
          <input
            ref={inputRef}
            type="text"
            dir={isEditing && displayedInputValue.trim() && !isUrlLikeDraft(displayedInputValue) ? 'auto' : 'ltr'}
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
              if (inlineAutofill) suppressInlineRef.current = true;
              if (!omniboxDropdownOpen) {
                suppressNextDropdownRef.current = false;
                setOmniboxDropdownOpen(true);
              }
            }}
            onFocus={(e) => {
              cancelPendingBlur();
              setIsEditing(true);
              if (suppressNextDropdownRef.current) suppressNextDropdownRef.current = false;
              else setOmniboxDropdownOpen(true);
              setActivePopover('none');
              setBookmarkPopoverOpen(false);
              if (!isDirtyRef.current && e.target.value) {
                selectAllOnMouseUpRef.current = true;
                e.target.select();
              }
            }}
            onMouseUp={(e) => {
              const moved = mouseDownXRef.current !== null && Math.abs(e.clientX - mouseDownXRef.current) >= 4;
              mouseDownXRef.current = null;
              if (selectAllOnMouseUpRef.current) {
                if (!moved) e.preventDefault();
                selectAllOnMouseUpRef.current = false;
              }
            }}
            onKeyDown={handleKeyDown}
            title={!isEditing ? activeTab?.url || undefined : undefined}
            placeholder={t('omnibox.placeholder')}
            className={
              captionInline && !isCaptionActive
                ? 'absolute inset-0 w-full h-full opacity-0 cursor-text focus-visible:outline-none'
                : `w-full bg-transparent text-body font-normal focus-visible:outline-none placeholder:text-chrome-muted ${
                    displayParts ? 'text-transparent caret-transparent' : 'text-chrome'
                  }`
            }
            spellCheck={false}
            autoComplete="off"
          />
          {isEditing && inputValue.length > 0 && (
            <OmniboxClearButton label={t('common.clear')} hasValue={inputValue.length > 0} onClear={handleClearInput} />
          )}
        </div>
        {captionInline && !isCaptionActive && (
          <div className="flex items-center gap-0.5 justify-self-end shrink-0">
            {!isInternalTab ? (
              <>
                <button
                  ref={pageActionsBtnRef}
                  type="button"
                  aria-label={`${t('toolbar.moreTools')}: ${t('boost.title')}`}
                  aria-expanded={pageActionsOpen}
                  title={`${t('reader.title')} · ${t('toolbar.translate')} · ${t('boost.title')} · ${t('qr.title')}`}
                  onMouseDown={(e) => {
                    if (e.button === 0) e.preventDefault();
                  }}
                  onClick={(e) => {
                    e.stopPropagation();
                    handleBeforeActionOpen();
                    setActivePopover('none');
                    setPageActionsOpen(true);
                  }}
                  className={`flex items-center justify-center w-6 h-6 rounded-full transition-[opacity,background-color,color] duration-ae-micro ease-ae-out shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:opacity-100 ${
                    hasActiveBoost || isTranslated
                      ? 'bg-tonal-teal-soft text-tonal-on-teal-soft opacity-100'
                      : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high opacity-60 group-hover:opacity-100 group-focus-within:opacity-100'
                  }`}
                >
                  <Settings2 className="w-3.5 h-3.5" strokeWidth={1.75} />
                </button>
                <button
                  ref={bookmarkBtnRef}
                  type="button"
                  aria-label={isBookmarked ? t('bookmarks.editBookmark') : t('toolbar.bookmarkPage')}
                  aria-expanded={bookmarkPopoverOpen}
                  title={isBookmarked ? t('bookmarks.editBookmark') : t('toolbar.bookmarkPage')}
                  onMouseDown={(e) => {
                    if (e.button === 0) e.preventDefault();
                  }}
                  onClick={(e) => {
                    e.stopPropagation();
                    handleBeforeActionOpen();
                    handleOpenBookmarkPopover();
                  }}
                  className={`flex items-center justify-center w-6 h-6 rounded-full transition-[opacity,background-color,color] duration-ae-micro ease-ae-out shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:opacity-100 ${
                    isBookmarked
                      ? 'text-[var(--aether-warning-fg)] hover:bg-tonal-surface-high opacity-100'
                      : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high opacity-60 group-hover:opacity-100 group-focus-within:opacity-100'
                  }`}
                >
                  <Star
                    className={`w-3.5 h-3.5 ${isBookmarked ? 'fill-current' : ''}`}
                    strokeWidth={1.75}
                  />
                </button>
                <button
                  type="button"
                  data-popover-trigger="shield"
                  aria-label={t('shield.title')}
                  aria-expanded={false}
                  title={`${t('shield.title')} · ${
                    settings.shield.enabled ? t('shell.shieldActive') : t('shield.paused')
                  }${
                    (activeTab?.blockedCount ?? 0) > 0
                      ? ` · ${t('shell.blockedCount', { count: String(activeTab?.blockedCount ?? 0) })}`
                      : ''
                  }`}
                  onMouseDown={(e) => {
                    if (e.button === 0) e.preventDefault();
                  }}
                  onClick={(e) => {
                    e.stopPropagation();
                    cancelPendingBlur();
                    setOmniboxDropdownOpen(false);
                    setBookmarkPopoverOpen(false);
                    setPageActionsOpen(false);
                    setActivePopover('shield');
                  }}
                  className={`inline-flex items-center justify-center h-6 min-h-6 rounded-full shrink-0 transition-colors duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                    (activeTab?.blockedCount ?? 0) > 0 ? 'px-1.5 gap-1' : 'w-6 min-w-6'
                  } ${
                    settings.shield.enabled
                      ? (activeTab?.blockedCount ?? 0) > 0
                        ? 'bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90'
                        : 'text-tonal-teal hover:bg-tonal-surface-high'
                      : 'text-status-danger-fg hover:bg-status-danger-bg'
                  }`}
                >
                  {settings.shield.enabled ? (
                    <Shield className="w-3.5 h-3.5 text-tonal-teal shrink-0" strokeWidth={1.75} />
                  ) : (
                    <ShieldOff className="w-3.5 h-3.5 text-status-danger-fg shrink-0" strokeWidth={1.75} />
                  )}
                  {(activeTab?.blockedCount ?? 0) > 0 && (
                    <span className="font-mono text-micro font-semibold tabular-nums leading-none">
                      {activeTab?.blockedCount}
                    </span>
                  )}
                </button>
              </>
            ) : (
              <span aria-hidden="true" className="w-6 h-6 shrink-0" />
            )}
          </div>
        )}
        {(!captionInline || isCaptionActive) && (
          <OmniboxActions
            activeTab={activeTab}
            activeWorkspace={activeWorkspace}
            hideWorkspaceBadge={compactIsland || captionInline}
            compact={compactIsland || (urlSlotWidth > 0 && urlSlotWidth < 140)}
            isWebPage={isWebPage}
            isBookmarked={isBookmarked}
            isTranslated={isTranslated}
            translateState={activeTranslateState}
            hasActiveBoost={hasActiveBoost}
            bookmarkPopoverOpen={bookmarkPopoverOpen}
            bookmarkBtnRef={bookmarkBtnRef}
            pageActionsBtnRef={pageActionsBtnRef}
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
        onSave={handleSaveBookmark}
        onRemove={handleRemoveBookmark}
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
            positionClassName="fixed z-omnibox"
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
