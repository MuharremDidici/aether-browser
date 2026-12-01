import React, { useEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { useOverlay, useSettings, useTabs } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const FindBar: React.FC = () => {
  const { api } = useSettings();
  const { activeTabId, findResult } = useTabs();
  const { findBarOpen, setFindBarOpen } = useOverlay();
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (findBarOpen) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [findBarOpen]);

  useEffect(() => {
    if (!findBarOpen || !activeTabId) return;
    if (!query) {
      api.tabs.stopFind(activeTabId).catch(() => {});
      return;
    }
    api.tabs
      .findInPage(activeTabId, query, { forward: true, matchCase, findNext: false })
      .catch(() => {});
  }, [api, activeTabId, query, matchCase, findBarOpen]);

  if (!findBarOpen) return null;

  const handleClose = () => {
    setFindBarOpen(false);
    if (activeTabId) api.tabs.stopFind(activeTabId).catch(() => {});
  };

  const findNext = (forward: boolean) => {
    if (!activeTabId || !query) return;
    api.tabs
      .findInPage(activeTabId, query, { forward, matchCase, findNext: true })
      .catch(() => {});
  };

  const countText =
    query && findResult && findResult.tabId === activeTabId
      ? `${findResult.activeMatchOrdinal}/${findResult.matches}`
      : query
        ? '0/0'
        : '';

  return (
    <div className="flex items-center justify-end h-[38px] px-3 gap-1.5 bg-chrome-surface border-b border-chrome shrink-0 select-none">
      <div className="flex items-center gap-1.5 h-7 px-2.5 rounded-lg bg-chrome-bg border border-chrome focus-within:border-accent">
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
          className="w-56 bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
        />
        {countText && (
          <span className="text-[11px] font-mono text-chrome-muted px-1 tabular-nums">
            {countText}
          </span>
        )}
      </div>

      <button
        type="button"
        title={t('find.matchCase')}
        onClick={() => setMatchCase((v) => !v)}
        className={`h-7 px-2 rounded-lg text-[11px] font-mono font-bold transition-colors ${
          matchCase ? 'bg-accent text-white' : 'btn-ghost'
        }`}
      >
        Aa
      </button>

      <button
        type="button"
        aria-label="Previous match"
        onClick={() => findNext(false)}
        className="btn-ghost w-7 h-7"
      >
        <ChevronUp className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        aria-label="Next match"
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
