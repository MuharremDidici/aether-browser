import React, { useCallback, useEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { useFindResult, useOverlay, useSettings, useTabsCore } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

const FIND_MARK_ATTR = 'data-aether-find-mark';

function clearInternalHighlights(): void {
  if (typeof document === 'undefined') return;
  const marks = document.querySelectorAll(`mark[${FIND_MARK_ATTR}="true"]`);
  marks.forEach((mark) => {
    const parent = mark.parentNode;
    if (!parent) return;
    parent.replaceChild(document.createTextNode(mark.textContent ?? ''), mark);
    parent.normalize();
  });
}

function applyActiveMarkStyle(marks: HTMLElement[], activeIdx: number): void {
  marks.forEach((el, idx) => {
    if (idx === activeIdx) {
      el.style.backgroundColor = 'var(--aether-accent)';
      el.style.color = 'var(--aether-accent-fg)';
      el.style.borderRadius = '2px';
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
    } else {
      el.style.backgroundColor = 'rgba(250, 204, 21, 0.35)';
      el.style.color = 'inherit';
      el.style.borderRadius = '2px';
    }
  });
}

function highlightInternalMatches(query: string, matchCase: boolean): HTMLElement[] {
  clearInternalHighlights();
  if (!query || typeof document === 'undefined') return [];
  const root = document.querySelector<HTMLElement>('[data-aether-internal-root="true"]');
  if (!root) return [];

  const needle = matchCase ? query : query.toLowerCase();
  const textNodes: Text[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      const parent = node.parentElement;
      if (!parent) return NodeFilter.FILTER_REJECT;
      const tag = parent.tagName;
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') {
        return NodeFilter.FILTER_REJECT;
      }
      if (!node.nodeValue) return NodeFilter.FILTER_REJECT;
      return NodeFilter.FILTER_ACCEPT;
    },
  });

  let current = walker.nextNode();
  while (current) {
    textNodes.push(current as Text);
    current = walker.nextNode();
  }

  const createdMarks: HTMLElement[] = [];
  for (const textNode of textNodes) {
    const value = textNode.nodeValue ?? '';
    const haystack = matchCase ? value : value.toLowerCase();
    let idx = haystack.indexOf(needle);
    if (idx === -1) continue;

    const frag = document.createDocumentFragment();
    let cursor = 0;
    while (idx !== -1) {
      if (idx > cursor) {
        frag.appendChild(document.createTextNode(value.slice(cursor, idx)));
      }
      const mark = document.createElement('mark');
      mark.setAttribute(FIND_MARK_ATTR, 'true');
      mark.textContent = value.slice(idx, idx + query.length);
      frag.appendChild(mark);
      createdMarks.push(mark);
      cursor = idx + query.length;
      idx = haystack.indexOf(needle, cursor);
    }
    if (cursor < value.length) {
      frag.appendChild(document.createTextNode(value.slice(cursor)));
    }
    textNode.parentNode?.replaceChild(frag, textNode);
  }

  return createdMarks;
}

export const FindBar: React.FC = () => {
  const { api } = useSettings();
  const { activeTab, activeTabId } = useTabsCore();
  const { findResult } = useFindResult();
  const { findBarOpen, setFindBarOpen } = useOverlay();
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const [internalState, setInternalState] = useState<{ active: number; total: number }>({
    active: 0,
    total: 0,
  });
  const internalMarksRef = useRef<HTMLElement[]>([]);
  const internalIdxRef = useRef(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const isInternal = Boolean(!activeTab || activeTab.url.startsWith('aether://'));

  useEffect(() => {
    if (findBarOpen) {
      inputRef.current?.focus();
      inputRef.current?.select();
    } else {
      clearInternalHighlights();
      internalMarksRef.current = [];
      setInternalState({ active: 0, total: 0 });
    }
  }, [findBarOpen]);

  useEffect(() => {
    return () => {
      clearInternalHighlights();
    };
  }, []);

  const stepInternalMatch = useCallback((forward: boolean) => {
    const marks = internalMarksRef.current;
    if (marks.length === 0) return;
    const next = forward
      ? (internalIdxRef.current + 1) % marks.length
      : (internalIdxRef.current - 1 + marks.length) % marks.length;
    internalIdxRef.current = next;
    applyActiveMarkStyle(marks, next);
    setInternalState({ active: next + 1, total: marks.length });
  }, []);

  const findNext = useCallback(
    (forward: boolean) => {
      if (!query) return;
      if (isInternal) {
        stepInternalMatch(forward);
        return;
      }
      if (!activeTabId) return;
      api.tabs
        .findInPage(activeTabId, query, { forward, matchCase, findNext: true })
        .catch(() => {});
    },
    [api, activeTabId, query, matchCase, isInternal, stepInternalMatch]
  );

  useEffect(() => {
    const onFocusFindBar = () => {
      inputRef.current?.focus();
      inputRef.current?.select();
    };
    const onFindNext = () => findNext(true);
    const onFindPrev = () => findNext(false);
    window.addEventListener('aether:focus-findbar', onFocusFindBar);
    window.addEventListener('aether:find-next', onFindNext);
    window.addEventListener('aether:find-prev', onFindPrev);
    return () => {
      window.removeEventListener('aether:focus-findbar', onFocusFindBar);
      window.removeEventListener('aether:find-next', onFindNext);
      window.removeEventListener('aether:find-prev', onFindPrev);
    };
  }, [findNext]);

  useEffect(() => {
    if (!findBarOpen) return;
    if (isInternal) {
      if (activeTabId) api.tabs.stopFind(activeTabId).catch(() => {});
      const timer = window.setTimeout(() => {
        if (!query) {
          clearInternalHighlights();
          internalMarksRef.current = [];
          setInternalState({ active: 0, total: 0 });
          return;
        }
        const marks = highlightInternalMatches(query, matchCase);
        internalMarksRef.current = marks;
        internalIdxRef.current = 0;
        if (marks.length > 0) {
          applyActiveMarkStyle(marks, 0);
          setInternalState({ active: 1, total: marks.length });
        } else {
          setInternalState({ active: 0, total: 0 });
        }
      }, 60);
      return () => {
        window.clearTimeout(timer);
      };
    }

    clearInternalHighlights();
    internalMarksRef.current = [];
    if (!activeTabId) return;
    if (!query) {
      api.tabs.stopFind(activeTabId).catch(() => {});
      return;
    }
    const timer = window.setTimeout(() => {
      api.tabs
        .findInPage(activeTabId, query, { forward: true, matchCase, findNext: false })
        .catch(() => {});
    }, 60);
    return () => window.clearTimeout(timer);
  }, [api, activeTabId, activeTab?.url, query, matchCase, findBarOpen, isInternal]);

  if (!findBarOpen) return null;

  const handleClose = () => {
    clearInternalHighlights();
    internalMarksRef.current = [];
    setFindBarOpen(false);
    if (activeTabId) api.tabs.stopFind(activeTabId).catch(() => {});
  };

  const hasNoMatches = isInternal
    ? Boolean(query) && internalState.total === 0
    : Boolean(query) &&
      findResult !== null &&
      findResult.tabId === activeTabId &&
      findResult.matches === 0;

  const countText = isInternal
    ? query
      ? `${internalState.active}/${internalState.total}`
      : ''
    : query && findResult && findResult.tabId === activeTabId
      ? `${findResult.activeMatchOrdinal}/${findResult.matches}`
      : query
        ? '0/0'
        : '';

  return (
    <div
      role="search"
      aria-label={t('find.placeholder')}
      className="flex items-center justify-end h-[38px] px-3 gap-1.5 bg-chrome-surface border-t border-chrome shrink-0 select-none"
    >
      <div
        className={`flex items-center gap-1.5 h-7 px-2.5 min-w-0 rounded-lg bg-chrome-input border transition-[border-color,box-shadow] ${
          hasNoMatches
            ? 'border-[var(--aether-danger-border)] focus-within:border-[var(--aether-danger-fg)]'
            : 'border-chrome focus-within:border-accent focus-within:bg-chrome-surface focus-within:shadow-[0_0_0_2px_var(--aether-accent-ring)]'
        }`}
      >
        <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        <input
          ref={inputRef}
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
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
          className="w-36 sm:w-56 min-w-0 bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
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
