import React, { useCallback, useEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { useActiveTab, useApi, useFindBarState, useFindResult, useTabsList } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { logIgnoredError } from '../utils/logIgnoredError';

const FIND_MARK_ATTR = 'data-aether-find-mark';
const FIND_HIGHLIGHT_KEY = 'aether-find';
const FIND_ACTIVE_HIGHLIGHT_KEY = 'aether-find-active';
const FIND_HIGHLIGHT_STYLE_ID = 'aether-find-highlight-style';

type InternalMatch =
  | { kind: 'range'; range: Range }
  | { kind: 'mark'; element: HTMLElement };

interface CssHighlightRegistryLike {
  set: (name: string, highlight: unknown) => void;
  delete: (name: string) => void;
}

function isCssHighlightRegistry(value: unknown): value is CssHighlightRegistryLike {
  return (
    typeof value === 'object' &&
    value !== null &&
    'set' in value &&
    typeof value.set === 'function' &&
    'delete' in value &&
    typeof value.delete === 'function'
  );
}

function hasCssHighlights(css: object): css is { highlights: unknown } {
  return 'highlights' in css;
}

function getCssHighlightsRegistry(): CssHighlightRegistryLike | null {
  if (typeof CSS === 'undefined' || typeof Highlight === 'undefined') {
    return null;
  }
  if (hasCssHighlights(CSS) && isCssHighlightRegistry(CSS.highlights)) {
    return CSS.highlights;
  }
  return null;
}

function ensureCssHighlightStyles(): void {
  if (typeof document === 'undefined' || document.getElementById(FIND_HIGHLIGHT_STYLE_ID)) {
    return;
  }
  const style = document.createElement('style');
  style.id = FIND_HIGHLIGHT_STYLE_ID;
  style.textContent = [
    `::highlight(${FIND_HIGHLIGHT_KEY}) { background-color: var(--aether-warning-bg); color: inherit; }`,
    `::highlight(${FIND_ACTIVE_HIGHLIGHT_KEY}) { background-color: var(--aether-accent); color: var(--aether-accent-fg); }`,
  ].join('\n');
  document.head?.appendChild(style);
}

function clearInternalHighlights(): void {
  if (typeof document === 'undefined') return;
  const registry = getCssHighlightsRegistry();
  if (registry) {
    registry.delete(FIND_HIGHLIGHT_KEY);
    registry.delete(FIND_ACTIVE_HIGHLIGHT_KEY);
  }
  const marks = document.querySelectorAll(`mark[${FIND_MARK_ATTR}="true"]`);
  marks.forEach((mark) => {
    const parent = mark.parentNode;
    if (!parent) return;
    parent.replaceChild(document.createTextNode(mark.textContent ?? ''), mark);
    parent.normalize();
  });
}

function getPreferredScrollBehavior(): ScrollBehavior {
  if (typeof window === 'undefined') return 'auto';
  const prefersReduced = Boolean(
    window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
  );
  return prefersReduced ? 'auto' : 'smooth';
}

function scrollRangeIntoView(range: Range, behavior: ScrollBehavior): void {
  const container = range.startContainer;
  const targetEl =
    container.nodeType === Node.ELEMENT_NODE
      ? (container as HTMLElement)
      : container.parentElement;
  if (!targetEl) return;

  if (typeof range.getBoundingClientRect !== 'function' || typeof window === 'undefined') {
    targetEl.scrollIntoView?.({ block: 'center', behavior });
    return;
  }

  const rect = range.getBoundingClientRect();
  if (rect.width === 0 && rect.height === 0) {
    targetEl.scrollIntoView?.({ block: 'center', behavior });
    return;
  }

  let scrollParent: HTMLElement | null = targetEl.parentElement;
  while (scrollParent) {
    const overflowY = window.getComputedStyle(scrollParent).overflowY;
    if (
      (overflowY === 'auto' || overflowY === 'scroll' || overflowY === 'overlay') &&
      scrollParent.scrollHeight > scrollParent.clientHeight
    ) {
      break;
    }
    scrollParent = scrollParent.parentElement;
  }

  if (scrollParent) {
    const parentRect = scrollParent.getBoundingClientRect();
    const margin = 24;
    if (rect.top < parentRect.top + margin || rect.bottom > parentRect.bottom - margin) {
      const delta = rect.top - parentRect.top - (parentRect.height - rect.height) / 2;
      scrollParent.scrollTo?.({
        top: Math.max(0, scrollParent.scrollTop + delta),
        behavior,
      });
    }
  } else {
    const vh = window.innerHeight || 800;
    if (rect.top < 24 || rect.bottom > vh - 24) {
      const delta = rect.top - (vh - rect.height) / 2;
      window.scrollBy?.({ top: delta, behavior });
    }
  }
}

function applyActiveMatchStyle(matches: InternalMatch[], activeIdx: number): void {
  const scrollBehavior = getPreferredScrollBehavior();
  const registry = getCssHighlightsRegistry();

  if (registry && matches.every((m) => m.kind === 'range')) {
    ensureCssHighlightStyles();
    const inactiveRanges: Range[] = [];
    let activeRange: Range | null = null;
    matches.forEach((m, idx) => {
      if (m.kind !== 'range') return;
      if (idx === activeIdx) activeRange = m.range;
      else inactiveRanges.push(m.range);
    });
    if (inactiveRanges.length > 0) {
      registry.set(FIND_HIGHLIGHT_KEY, new Highlight(...inactiveRanges));
    } else {
      registry.delete(FIND_HIGHLIGHT_KEY);
    }
    if (activeRange) {
      registry.set(FIND_ACTIVE_HIGHLIGHT_KEY, new Highlight(activeRange));
      scrollRangeIntoView(activeRange, scrollBehavior);
    } else {
      registry.delete(FIND_ACTIVE_HIGHLIGHT_KEY);
    }
    return;
  }

  matches.forEach((m, idx) => {
    if (m.kind !== 'mark') return;
    const el = m.element;
    if (idx === activeIdx) {
      el.style.backgroundColor = 'var(--aether-accent)';
      el.style.color = 'var(--aether-accent-fg)';
      el.style.borderRadius = '2px';
      el.scrollIntoView({ block: 'center', behavior: scrollBehavior });
    } else {
      el.style.backgroundColor = 'var(--aether-warning-bg)';
      el.style.color = 'inherit';
      el.style.borderRadius = '2px';
    }
  });
}

interface TextMatchSpan {
  start: number;
  end: number;
}

/**
 * Finds all occurrences of `query` in `value`, preserving exact UTF-16 offsets in `value`
 * even when case-folding changes string length (e.g. Turkish `'İ'` -> `'i\u0307'`).
 */
function findTextMatchSpans(value: string, query: string, matchCase: boolean): TextMatchSpan[] {
  if (!value || !query) return [];
  if (matchCase) {
    const spans: TextMatchSpan[] = [];
    let idx = value.indexOf(query);
    while (idx !== -1) {
      spans.push({ start: idx, end: idx + query.length });
      idx = value.indexOf(query, idx + query.length);
    }
    return spans;
  }

  const needle = query.toLowerCase();
  if (!needle) return [];

  let folded = '';
  const origStarts: number[] = [];
  const origEnds: number[] = [];

  for (let i = 0; i < value.length; ) {
    const cp = value.codePointAt(i);
    const cpLen = cp !== undefined && cp > 0xffff ? 2 : 1;
    const end = i + cpLen;
    const partFolded = value.slice(i, end).toLowerCase();
    for (let j = 0; j < partFolded.length; j++) {
      origStarts.push(i);
      origEnds.push(end);
    }
    folded += partFolded;
    i = end;
  }

  const spans: TextMatchSpan[] = [];
  let searchFrom = 0;
  while (searchFrom <= folded.length - needle.length) {
    const idx = folded.indexOf(needle, searchFrom);
    if (idx === -1) break;
    const lastFoldedIdx = idx + needle.length - 1;
    const start = origStarts[idx];
    const end = origEnds[lastFoldedIdx];
    if (start !== undefined && end !== undefined && end > start) {
      spans.push({ start, end });
    }
    searchFrom = idx + needle.length;
  }
  return spans;
}

function findActiveInternalRoot(splitView?: {
  enabled: boolean;
  activePane: 'left' | 'right';
  activePaneIndex?: number;
  activeTabId?: string | null;
}): HTMLElement | null {
  if (typeof document === 'undefined') return null;
  const roots = Array.from(
    document.querySelectorAll<HTMLElement>('[data-aether-internal-root="true"]')
  );
  if (roots.length === 0) return null;
  if (!splitView?.enabled || roots.length === 1) {
    return roots[0] ?? null;
  }
  if (splitView.activeTabId) {
    const byTabId = roots.find((r) => r.dataset.paneTabId === splitView.activeTabId);
    if (byTabId) return byTabId;
  }
  if (typeof splitView.activePaneIndex === 'number') {
    const byIndex = roots.find((r) => r.dataset.splitPane === String(splitView.activePaneIndex));
    if (byIndex) return byIndex;
  }
  const explicit = roots.find((r) => r.dataset.splitPane === splitView.activePane);
  if (explicit) return explicit;
  if (splitView.activePane === 'right') {
    return (
      roots.find(
        (r) =>
          Boolean(r.style.insetInlineStart) ||
          Boolean(r.style.left) ||
          r.classList.contains('end-0') ||
          r.classList.contains('right-0')
      ) ??
      roots[roots.length - 1] ??
      null
    );
  }
  return (
    roots.find(
      (r) =>
        Boolean(r.style.width) ||
        r.classList.contains('start-0') ||
        r.classList.contains('left-0')
    ) ??
    roots[0] ??
    null
  );
}

function highlightInternalMatches(
  query: string,
  matchCase: boolean,
  splitView?: {
    enabled: boolean;
    activePane: 'left' | 'right';
    activePaneIndex?: number;
    activeTabId?: string | null;
  }
): InternalMatch[] {
  clearInternalHighlights();
  if (!query || typeof document === 'undefined') return [];
  const root = findActiveInternalRoot(splitView);
  if (!root) return [];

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

  // Prefer non-destructive CSS Custom Highlight API so React-owned text nodes stay intact
  if (getCssHighlightsRegistry()) {
    const matches: InternalMatch[] = [];
    for (const textNode of textNodes) {
      const value = textNode.nodeValue ?? '';
      const spans = findTextMatchSpans(value, query, matchCase);
      for (const span of spans) {
        const range = document.createRange();
        range.setStart(textNode, span.start);
        range.setEnd(textNode, span.end);
        matches.push({ kind: 'range', range });
      }
    }
    return matches;
  }

  // Fallback for environments lacking CSS.highlights
  const createdMarks: InternalMatch[] = [];
  for (const textNode of textNodes) {
    const value = textNode.nodeValue ?? '';
    const spans = findTextMatchSpans(value, query, matchCase);
    if (spans.length === 0) continue;

    const frag = document.createDocumentFragment();
    let cursor = 0;
    for (const span of spans) {
      if (span.start > cursor) {
        frag.appendChild(document.createTextNode(value.slice(cursor, span.start)));
      }
      const mark = document.createElement('mark');
      mark.setAttribute(FIND_MARK_ATTR, 'true');
      mark.textContent = value.slice(span.start, span.end);
      frag.appendChild(mark);
      createdMarks.push({ kind: 'mark', element: mark });
      cursor = span.end;
    }
    if (cursor < value.length) {
      frag.appendChild(document.createTextNode(value.slice(cursor)));
    }
    textNode.parentNode?.replaceChild(frag, textNode);
  }

  return createdMarks;
}

export const FindBar: React.FC = () => {
  const api = useApi();
  const { activeTab, activeTabId } = useActiveTab();
  const { splitView } = useTabsList();
  const { findResult } = useFindResult();
  const { findBarOpen, setFindBarOpen } = useFindBarState();
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const [internalState, setInternalState] = useState<{ active: number; total: number }>({
    active: 0,
    total: 0,
  });
  const [isSearching, setIsSearching] = useState(false);
  const internalMatchesRef = useRef<InternalMatch[]>([]);
  const internalIdxRef = useRef(0);
  const searchSeqRef = useRef(0);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const prevTabIdRef = useRef<string | null>(activeTabId);
  const inputRef = useRef<HTMLInputElement>(null);
  const isInternal = Boolean(
    !activeTab || activeTab.url.startsWith('aether://') || activeTab.url === 'about:blank'
  );
  const isSplitShowing = isSplitViewShowingForTab(splitView, activeTabId);

  useEffect(() => {
    const prevTabId = prevTabIdRef.current;
    if (prevTabId && prevTabId !== activeTabId) {
      fireAndForgetIpc(api.tabs.stopFind(prevTabId), { label: 'FindBar.stopFindTabSwitch' });
    }
    prevTabIdRef.current = activeTabId;
  }, [api, activeTabId]);

  useEffect(() => {
    if (findBarOpen) {
      if (!wasOpenRef.current && typeof document !== 'undefined') {
        const active = document.activeElement;
        previousFocusRef.current = active instanceof HTMLElement ? active : null;
      }
      wasOpenRef.current = true;
      inputRef.current?.focus();
      inputRef.current?.select();
    } else {
      if (wasOpenRef.current) {
        wasOpenRef.current = false;
        if (activeTabId) {
          fireAndForgetIpc(api.tabs.stopFind(activeTabId), { label: 'FindBar.stopFindExternalClose' });
        }
        const prev = previousFocusRef.current;
        previousFocusRef.current = null;
        if (prev && prev.isConnected) {
          prev.focus();
        }
      }
      clearInternalHighlights();
      internalMatchesRef.current = [];
      setInternalState({ active: 0, total: 0 });
      setIsSearching(false);
    }
  }, [api, activeTabId, findBarOpen]);

  useEffect(() => {
    if (findResult && findResult.tabId === activeTabId) {
      setIsSearching(false);
    }
  }, [findResult, activeTabId]);

  useEffect(() => {
    return () => {
      clearInternalHighlights();
    };
  }, []);

  const stepInternalMatch = useCallback((forward: boolean) => {
    const matches = internalMatchesRef.current;
    if (matches.length === 0) return;
    const next = forward
      ? (internalIdxRef.current + 1) % matches.length
      : (internalIdxRef.current - 1 + matches.length) % matches.length;
    internalIdxRef.current = next;
    applyActiveMatchStyle(matches, next);
    setInternalState({ active: next + 1, total: matches.length });
  }, []);

  const findNext = useCallback(
    (forward: boolean) => {
      if (!query) return;
      if (isInternal) {
        stepInternalMatch(forward);
        return;
      }
      if (!activeTabId) return;
      const seq = ++searchSeqRef.current;
      setIsSearching(true);
      api.tabs
        .findInPage(activeTabId, query, { forward, matchCase, findNext: true })
        .catch((err) => logIgnoredError('FindBar.findInPage', err))
        .finally(() => {
          if (searchSeqRef.current === seq) {
            setIsSearching(false);
          }
        });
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
      setIsSearching(false);
      if (activeTabId) {
        api.tabs.stopFind(activeTabId).catch((err) => logIgnoredError('FindBar.stopFind', err));
      }
      const timer = window.setTimeout(() => {
        if (!query) {
          clearInternalHighlights();
          internalMatchesRef.current = [];
          setInternalState({ active: 0, total: 0 });
          return;
        }
        const matches = highlightInternalMatches(query, matchCase, {
          enabled: isSplitShowing,
          activePane: splitView.activePane,
          activePaneIndex: splitView.activePaneIndex,
          activeTabId,
        });
        internalMatchesRef.current = matches;
        internalIdxRef.current = 0;
        if (matches.length > 0) {
          applyActiveMatchStyle(matches, 0);
          setInternalState({ active: 1, total: matches.length });
        } else {
          setInternalState({ active: 0, total: 0 });
        }
      }, 60);
      return () => {
        window.clearTimeout(timer);
      };
    }

    clearInternalHighlights();
    internalMatchesRef.current = [];
    if (!activeTabId) {
      setIsSearching(false);
      return;
    }
    if (!query) {
      setIsSearching(false);
      api.tabs.stopFind(activeTabId).catch((err) => logIgnoredError('FindBar.stopFind', err));
      return;
    }
    const seq = ++searchSeqRef.current;
    setIsSearching(true);
    const timer = window.setTimeout(() => {
      api.tabs
        .findInPage(activeTabId, query, { forward: true, matchCase, findNext: false })
        .catch((err) => logIgnoredError('FindBar.findInPage', err))
        .finally(() => {
          if (searchSeqRef.current === seq) {
            setIsSearching(false);
          }
        });
    }, 60);
    return () => {
      window.clearTimeout(timer);
    };
  }, [
    api,
    activeTabId,
    activeTab?.url,
    query,
    matchCase,
    findBarOpen,
    isInternal,
    isSplitShowing,
    splitView.activePane,
    splitView.activePaneIndex,
  ]);

  if (!findBarOpen) return null;

  const handleClose = () => {
    clearInternalHighlights();
    internalMatchesRef.current = [];
    setIsSearching(false);
    setFindBarOpen(false);
    if (activeTabId) {
      api.tabs.stopFind(activeTabId).catch((err) => logIgnoredError('FindBar.stopFind', err));
    }
  };

  const hasNoMatches = isInternal
    ? Boolean(query) && internalState.total === 0
    : Boolean(query) &&
      !isSearching &&
      findResult !== null &&
      findResult.tabId === activeTabId &&
      findResult.matches === 0;

  const canStepMatches = Boolean(query) &&
    !hasNoMatches &&
    (isInternal
      ? internalState.total > 0
      : Boolean(findResult && findResult.tabId === activeTabId && findResult.matches > 0));

  const countText = isInternal
    ? query
      ? `${internalState.active}/${internalState.total}`
      : ''
    : !query
      ? ''
      : isSearching
        ? '…'
        : findResult && findResult.tabId === activeTabId
          ? `${findResult.activeMatchOrdinal}/${findResult.matches}`
          : '0/0';

  return (
    <div
      role="search"
      aria-label={t('find.placeholder')}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.keyCode === 229) return;
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          handleClose();
        }
      }}
      className="flex items-center justify-end h-[38px] px-3 gap-1.5 bg-[var(--aether-tonal-surface-low)] border-t border-[var(--aether-tonal-surface-high)] shrink-0 select-none"
    >
      <div
        className={`flex items-center gap-1.5 h-7 px-2.5 min-w-0 rounded-ae-xl bg-tonal-tile shadow-ae-rest transition-[box-shadow] ${
          hasNoMatches
            ? 'ring-1 ring-[var(--aether-danger-border)] focus-within:ring-2 focus-within:ring-[var(--aether-danger-fg)]'
            : 'focus-within:ring-2 focus-within:ring-[var(--aether-tonal-indigo)]'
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
            }
          }}
          placeholder={t('find.placeholder')}
          aria-label={t('find.placeholder')}
          className="w-36 sm:w-56 min-w-0 bg-transparent text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
        />
        <span
          aria-live="polite"
          aria-atomic="true"
          title={hasNoMatches ? t('find.noMatches') : undefined}
          className={
            countText
              ? `text-micro font-mono px-1 tabular-nums ${
                  hasNoMatches ? 'text-[var(--aether-danger-fg)] font-semibold' : 'text-chrome-muted'
                }`
              : 'sr-only'
          }
        >
          {countText}
          {hasNoMatches ? <span className="sr-only"> — {t('find.noMatches')}</span> : null}
        </span>
      </div>

      <button
        type="button"
        aria-label={t('find.matchCase')}
        aria-pressed={matchCase}
        title={t('find.matchCase')}
        onClick={() => setMatchCase((v) => !v)}
        className={`h-7 px-2 rounded-ae-lg text-micro font-mono font-bold transition-colors ${
          matchCase
            ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
            : 'btn-ghost hover:bg-[var(--aether-tonal-surface-high)]'
        }`}
      >
        Aa
      </button>

      <button
        type="button"
        disabled={!canStepMatches}
        aria-label={t('find.prevMatch')}
        title={t('find.prevMatch')}
        onClick={() => findNext(false)}
        className="btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)]"
      >
        <ChevronUp className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        disabled={!canStepMatches}
        aria-label={t('find.nextMatch')}
        title={t('find.nextMatch')}
        onClick={() => findNext(true)}
        className="btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)]"
      >
        <ChevronDown className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        aria-label={t('common.close')}
        onClick={handleClose}
        className="btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)]"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
};
