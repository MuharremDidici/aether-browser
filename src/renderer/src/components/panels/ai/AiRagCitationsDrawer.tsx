import React, { useState } from 'react';
import { BookOpen, ExternalLink, FileText, Loader2, Search, Shield, X } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { RagQueryResult } from '@shared/types';
import { getHostname } from '../../../utils/format';
import { isSafeHttpUrl } from '../../../utils/navigation';

// Structural cast until Wave-2 wires src/shared/ipc/api.ts.
interface RagApiSurface {
  rag?: {
    search?: (params: {
      query: string;
      limit?: number;
      workspaceId?: string;
    }) => Promise<{
      ok: boolean;
      query?: string;
      results?: RagQueryResult[];
      indexedCount?: number;
      error?: string;
    }>;
  };
}

export interface AiRagCitationsDrawerProps {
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
    const ragApi = api as unknown as RagApiSurface;
    const [query, setQuery] = useState('');
    const [results, setResults] = useState<RagQueryResult[]>([]);
    const [loading, setLoading] = useState(false);
    const [hasSearched, setHasSearched] = useState(false);

    const handleSearch = async (e: React.FormEvent) => {
      e.preventDefault();
      const q = query.trim();
      if (!q || loading) return;
      if (typeof ragApi.rag?.search !== 'function') {
        showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error');
        return;
      }
      setLoading(true);
      setHasSearched(true);
      try {
        const res = await ragApi.rag.search({ query: q, limit: 8 });
        if (!res?.ok) {
          setResults([]);
          showToast(res?.error || tl('rag.searchFailed', 'Local RAG search failed.'), 'error');
          return;
        }
        setResults(Array.isArray(res.results) ? res.results : []);
      } catch {
        setResults([]);
        showToast(tl('rag.searchFailed', 'Local RAG search failed.'), 'error');
      } finally {
        setLoading(false);
      }
    };

    const handleQuote = (item: RagQueryResult) => {
      const safeUrl = isSafeHttpUrl(item.citation.url);
      const title = item.citation.title?.trim() || (safeUrl ? getHostname(safeUrl) : 'Local Note');
      const snippet = item.citation.quote?.trim() || title;
      const sourceLine = safeUrl ? `Source: ${title} (${safeUrl})` : `Source: ${title}`;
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
        className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-2.5 space-y-2 text-[11px]"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] truncate">
            <BookOpen aria-hidden="true" className="w-3 h-3 shrink-0" />
            <span>{tl('rag.drawerTitle', 'Local Citations (RAG)')}</span>
          </span>
          <button
            type="button"
            aria-label={tl('common.close', 'Close')}
            onClick={onClose}
            className="p-0.5 rounded hover:bg-[var(--aether-tonal-surface)] text-chrome-muted"
          >
            <X aria-hidden="true" className="w-3 h-3" />
          </button>
        </div>

        <div className="flex items-center gap-1 text-[11px] text-chrome-muted">
          <Shield aria-hidden="true" className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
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
            className="flex-1 min-w-0 px-2 py-1 rounded-[6px] bg-[var(--aether-tonal-surface)] border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[11px] text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
          />
          <button
            type="submit"
            disabled={!query.trim() || loading}
            aria-label={tl('rag.searchBtn', 'Search')}
            className="inline-flex items-center gap-1 px-2 py-1 rounded-[6px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold disabled:opacity-45 shrink-0"
          >
            {loading ? (
              <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin" />
            ) : (
              <Search aria-hidden="true" className="w-3 h-3" />
            )}
          </button>
        </form>

        {loading ? (
          <div className="py-3 flex items-center justify-center text-chrome-muted">
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin" />
          </div>
        ) : results.length === 0 ? (
          <p className="text-[11px] text-chrome-muted py-1">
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
                  className="p-2 rounded-[8px] bg-[var(--aether-tonal-surface)] space-y-1"
                >
                  <div className="flex items-center justify-between gap-1.5 flex-wrap">
                    <span className="px-1.5 py-0.5 rounded-full bg-tonal-tile border border-[var(--aether-border)] text-[11px] font-medium text-chrome-secondary leading-none">
                      {kindLabel(item.kind)}
                    </span>
                    <span className="font-mono tabular-nums text-[11px] text-[var(--aether-tonal-teal)]">
                      RRF {item.rrfScore.toFixed(3)}
                    </span>
                  </div>
                  {item.citation.quote && (
                    <p className="text-[11px] text-chrome-secondary leading-snug break-words line-clamp-2">
                      {item.citation.quote}
                    </p>
                  )}
                  <div className="flex items-center justify-between gap-1.5 flex-wrap pt-0.5">
                    {safeUrl ? (
                      <button
                        type="button"
                        onClick={() => onOpenLink(safeUrl)}
                        title={safeUrl}
                        className="inline-flex items-center gap-1 max-w-[165px] px-1.5 py-0.5 rounded-full bg-tonal-tile hover:bg-[var(--aether-tonal-teal-soft)] hover:text-[var(--aether-tonal-on-teal-soft)] border border-[var(--aether-border)] text-[11px] text-chrome-secondary transition-colors"
                      >
                        <ExternalLink aria-hidden="true" className="w-2.5 h-2.5 shrink-0" />
                        <span className="truncate">{chipLabel}</span>
                      </button>
                    ) : (
                      <span className="inline-flex items-center gap-1 max-w-[165px] px-1.5 py-0.5 rounded-full bg-tonal-tile border border-[var(--aether-border)] text-[11px] text-chrome-muted">
                        <FileText aria-hidden="true" className="w-2.5 h-2.5 shrink-0" />
                        <span className="truncate">{chipLabel}</span>
                      </span>
                    )}
                    <button
                      type="button"
                      onClick={() => handleQuote(item)}
                      className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold shrink-0"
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
