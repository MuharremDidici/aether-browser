import React, { useEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { useFindResult, useOverlay, useSettings, useTabsCore } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const FindBar: React.FC = () => {
  const { api } = useSettings();
  const { activeTab, activeTabId } = useTabsCore();
  const { findResult } = useFindResult();
  const { findBarOpen, setFindBarOpen } = useOverlay();
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const isInternal = Boolean(activeTab?.url?.startsWith('aether://'));

  useEffect(() => {
    if (findBarOpen) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [findBarOpen]);

  useEffect(() => {
    const onFocusFindBar = () => {
      inputRef.current?.focus();
      inputRef.current?.select();
    };
    const onFindNext = () => {
      if (!activeTabId || !query || isInternal) return;
      api.tabs
        .findInPage(activeTabId, query, { forward: true, matchCase, findNext: true })
        .catch(() => {});
    };
    const onFindPrev = () => {
      if (!activeTabId || !query || isInternal) return;
      api.tabs
        .findInPage(activeTabId, query, { forward: false, matchCase, findNext: true })
        .catch(() => {});
    };
    window.addEventListener('aether:focus-findbar', onFocusFindBar);
    window.addEventListener('aether:find-next', onFindNext);
    window.addEventListener('aether:find-prev', onFindPrev);
    return () => {
      window.removeEventListener('aether:focus-findbar', onFocusFindBar);
      window.removeEventListener('aether:find-next', onFindNext);
      window.removeEventListener('aether:find-prev', onFindPrev);
    };
  }, [api, activeTabId, query, matchCase, isInternal]);

  useEffect(() => {
    if (!findBarOpen || !activeTabId) return;
    if (!query || isInternal) {
      api.tabs.stopFind(activeTabId).catch(() => {});
      return;
    }
    const timer = window.setTimeout(() => {
      api.tabs
        .findInPage(activeTabId, query, { forward: true, matchCase, findNext: false })
        .catch(() => {});
    }, 60);
    return () => window.clearTimeout(timer);
  }, [api, activeTabId, query, matchCase, findBarOpen, isInternal]);

  if (!findBarOpen) return null;

  const handleClose = () => {
    setFindBarOpen(false);
    if (activeTabId) api.tabs.stopFind(activeTabId).catch(() => {});
  };

  const findNext = (forward: boolean) => {
    if (!activeTabId || !query || isInternal) return;
    api.tabs
      .findInPage(activeTabId, query, { forward, matchCase, findNext: true })
      .catch(() => {});
  };

  const hasNoMatches =
    Boolean(query) && findResult !== null && findResult.tabId === activeTabId && findResult.matches === 0;

  const countText =
    query && findResult && findResult.tabId === activeTabId
      ? `${findResult.activeMatchOrdinal}/${findResult.matches}`
      : query
        ? '0/0'
        : '';

  return (
    <div
      role="search"
      aria-label={t('find.placeholder')}
      className="flex items-center justify-end h-[38px] px-3 gap-1.5 bg-chrome-surface border-b border-chrome shrink-0 select-none"
    >
      <div
        className={`flex items-center gap-1.5 h-7 px-2.5 rounded-lg bg-chrome-bg border ${
          hasNoMatches
            ? 'border-rose-500/70 focus-within:border-rose-500'
            : 'border-chrome focus-within:border-accent'
        }`}
      >
        <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        <input
          ref={inputRef}
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              findNext(!e.shiftKey);
            } else if (e.key === 'Escape') {
              e.preventDefault();
              handleClose();
            }
          }}
          placeholder={t('find.placeholder')}
          aria-label={t('find.placeholder')}
          className="w-56 bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
        />
        {countText && (
          <span
            title={hasNoMatches ? t('find.noMatches') : undefined}
            className={`text-[11px] font-mono px-1 tabular-nums ${
              hasNoMatches ? 'text-[var(--aether-danger-fg)] font-semibold' : 'text-chrome-muted'
            }`}
          >
            {countText}
          </span>
        )}
      </div>

      <button
        type="button"
        aria-label={t('find.matchCase')}
        aria-pressed={matchCase}
        title={t('find.matchCase')}
        onClick={() => setMatchCase((v) => !v)}
        className={`h-7 px-2 rounded-lg text-[11px] font-mono font-bold transition-colors ${
          matchCase ? 'bg-accent text-[var(--aether-accent-fg)]' : 'btn-ghost'
        }`}
      >
        Aa
      </button>

      <button
        type="button"
        aria-label={t('find.prevMatch')}
        title={t('find.prevMatch')}
        onClick={() => findNext(false)}
        className="btn-ghost w-7 h-7"
      >
        <ChevronUp className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        aria-label={t('find.nextMatch')}
        title={t('find.nextMatch')}
        onClick={() => findNext(true)}
        className="btn-ghost w-7 h-7"
      >
        <ChevronDown className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        aria-label={t('common.close')}
        onClick={handleClose}
        className="btn-ghost w-7 h-7"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
};
