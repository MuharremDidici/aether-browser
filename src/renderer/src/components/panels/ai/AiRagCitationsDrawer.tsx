import React, { useEffect, useRef, useState } from 'react';
import { BookOpen, ExternalLink, FileText, Loader2, Search, Shield, X } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { RagQueryResult } from '@shared/types';
import { getHostname } from '../../../utils/format';
import { isSafeHttpUrl } from '../../../utils/navigation';

interface AiRagCitationsDrawerProps {
  api: AetherAPI;
  isPrivateMode: boolean;
  onClose: () => void;
  onQuoteInPrompt: (quoteText: string) => void;
  onOpenLink: (url: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  tl: (key: string, fallback: string) => string;
}

export const AiRagCitationsDrawer: React.FC<AiRagCitationsDrawerProps> = React.memo(
  ({ api, isPrivateMode, onClose, onQuoteInPrompt, onOpenLink, showToast, tl }) => {
    const [query, setQuery] = useState('');
    const [results, setResults] = useState<RagQueryResult[]>([]);
    const [loading, setLoading] = useState(false);
    const [hasSearched, setHasSearched] = useState(false);
    const mountedRef = useRef(true);
    const searchSeqRef = useRef(0);

    useEffect(() => {
      mountedRef.current = true;
      return () => {
        mountedRef.current = false;
      };
    }, []);

    const handleSearch = async (e: React.FormEvent) => {
      e.preventDefault();
      const q = query.trim();
      if (!q || loading) return;
      if (typeof api.rag?.search !== 'function') {
        showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error');
        return;
      }
      const seq = ++searchSeqRef.current;
      setLoading(true);
      setHasSearched(true);
      try {
        const res = await api.rag.search({ query: q, limit: 8 });
        if (!mountedRef.current || searchSeqRef.current !== seq) return;
        if (!res?.ok) {
          setResults([]);
          showToast(res?.error || tl('rag.searchFailed', 'Local RAG search failed.'), 'error');
          return;
        }
        setResults(Array.isArray(res.results) ? res.results : []);
      } catch {
        if (!mountedRef.current || searchSeqRef.current !== seq) return;
        setResults([]);
        showToast(tl('rag.searchFailed', 'Local RAG search failed.'), 'error');
      } finally {
        if (mountedRef.current && searchSeqRef.current === seq) setLoading(false);
      }
    };

    const handleQuote = (item: RagQueryResult) => {
      const safeUrl = isSafeHttpUrl(item.citation.url);
      const title =
        item.citation.title?.trim() ||
        (safeUrl ? getHostname(safeUrl) : tl('rag.kindNote', 'Note'));
      const snippet = item.citation.quote?.trim() || title;
      const sourceLine = safeUrl
        ? tl('rag.sourceWithUrl', 'Source: {title} ({url})')
            .replace('{title}', title)
            .replace('{url}', safeUrl)
        : tl('rag.sourceOnly', 'Source: {title}').replace('{title}', title);
      onQuoteInPrompt(`> "${snippet}"\n${sourceLine}`);
      showToast(tl('rag.quoted', 'Citation inserted into prompt.'), 'info');
    };

    const kindLabel = (kind: RagQueryResult['kind']) => {
      if (kind === 'bookmark') return tl('rag.kindBookmark', 'Bookmark');
      if (kind === 'note') return tl('rag.kindNote', 'Note');
      return tl('rag.kindHistory', 'History');
    };

    return (
      <div
        data-testid="ai-rag-drawer"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onClose();
          }
        }}
        className="rounded-ae-lg bg-tonal-tile shadow-ae-rest p-2.5 space-y-2 text-micro"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-caption font-semibold text-chrome truncate">
            <BookOpen aria-hidden="true" className="w-3 h-3 shrink-0 text-tonal-teal" />
            <span>{tl('rag.drawerTitle', 'Local Citations (RAG)')}</span>
          </span>
          <button
            type="button"
            aria-label={tl('common.close', 'Close')}
            onClick={onClose}
            className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface text-chrome-muted"
          >
            <X aria-hidden="true" className="w-3 h-3" />
          </button>
        </div>

        <div className="flex items-center gap-1 text-micro text-chrome-muted">
          <Shield aria-hidden="true" className="w-3 h-3 text-tonal-teal shrink-0" />
          <span className="truncate">
            {isPrivateMode
              ? tl('rag.privateExcludedShort', 'Private tab excluded from local index')
              : tl('rag.privacyBadge', 'Private, Forgetful & Strict tabs excluded')}
          </span>
        </div>

        <form onSubmit={(e) => void handleSearch(e)} className="flex items-center gap-1">
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={tl('rag.searchPlaceholder', 'Search bookmarks, history & notes…')}
            aria-label={tl('rag.searchPlaceholder', 'Search bookmarks, history & notes…')}
            className="flex-1 min-w-0 px-2 py-1 rounded-ae-sm bg-tonal-surface border border-transparent focus:border-accent text-micro text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
          />
          <button
            type="submit"
            disabled={!query.trim() || loading}
            aria-label={tl('rag.searchBtn', 'Search')}
            className="inline-flex items-center justify-center gap-1 min-w-6 min-h-6 px-2 py-1 rounded-ae-sm bg-tonal-indigo text-tonal-on-indigo text-micro font-semibold disabled:opacity-45 shrink-0"
          >
            {loading ? (
              <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin motion-reduce:animate-none" />
            ) : (
              <Search aria-hidden="true" className="w-3 h-3" />
            )}
          </button>
        </form>

        {loading ? (
          <div className="py-3 flex items-center justify-center text-chrome-muted">
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
          </div>
        ) : results.length === 0 ? (
          <p className="text-micro text-chrome-muted py-1">
            {hasSearched
              ? tl('rag.noResults', 'No matching local citations found.')
              : tl('rag.searchHint', 'Search offline across indexed bookmarks, history, and notes.')}
          </p>
        ) : (
          <div className="max-h-52 overflow-y-auto space-y-1.5">
            {results.map((item) => {
              const safeUrl = isSafeHttpUrl(item.citation.url);
              const chipLabel =
                item.citation.title?.trim() || (safeUrl ? getHostname(safeUrl) : tl('rag.kindNote', 'Note'));
              return (
                <div
                  key={item.docId}
                  className="p-2 rounded-ae-md bg-tonal-surface space-y-1"
                >
                  <div className="flex items-center justify-between gap-1.5 flex-wrap">
                    <span className="px-1.5 py-0.5 rounded-ae-sm bg-tonal-tile border border-[var(--aether-border)] text-micro font-medium text-chrome-secondary leading-none">
                      {kindLabel(item.kind)}
                    </span>
                    <span className="font-mono tabular-nums text-micro text-tonal-teal">
                      RRF {item.rrfScore.toFixed(3)}
                    </span>
                  </div>
                  {item.citation.quote && (
                    <p className="text-micro text-chrome-secondary leading-snug break-words line-clamp-2">
                      {item.citation.quote}
                    </p>
                  )}
                  <div className="flex items-center justify-between gap-1.5 flex-wrap pt-0.5">
                    {safeUrl ? (
                      <button
                        type="button"
                        onClick={() => onOpenLink(safeUrl)}
                        title={safeUrl}
                        className="inline-flex items-center gap-1 min-h-6 max-w-[165px] px-1.5 py-0.5 rounded-ae-sm bg-tonal-tile hover:bg-tonal-teal-soft hover:text-tonal-on-teal-soft border border-[var(--aether-border)] text-micro text-chrome-secondary transition-colors"
                      >
                        <ExternalLink aria-hidden="true" className="w-3 h-3 shrink-0" />
                        <span className="truncate">{chipLabel}</span>
                      </button>
                    ) : (
                      <span className="inline-flex items-center gap-1 max-w-[165px] px-1.5 py-0.5 rounded-ae-sm bg-tonal-tile border border-[var(--aether-border)] text-micro text-chrome-muted">
                        <FileText aria-hidden="true" className="w-3 h-3 shrink-0" />
                        <span className="truncate">{chipLabel}</span>
                      </span>
                    )}
                    <button
                      type="button"
                      onClick={() => handleQuote(item)}
                      className="inline-flex items-center gap-1 min-h-6 px-1.5 py-0.5 rounded-ae-sm bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-micro font-semibold shrink-0"
                    >
                      <span>{tl('rag.quoteInPrompt', 'Quote in Prompt')}</span>
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    );
  }
);
AiRagCitationsDrawer.displayName = 'AiRagCitationsDrawer';
