import React, { useRef, useState, type MutableRefObject } from 'react';
import { Database, ExternalLink, Loader2, RefreshCw, Search, Shield, Trash2 } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { RagQueryResult } from '@shared/types';
import type { ToastTone } from '../../../../store/types';
import { getHostname } from '../../../../utils/format';
import { fireAndForgetIpc } from '../../../../utils/ipcHelpers';
import { isSafeHttpUrl } from '../../../../utils/navigation';
import { SHIELD_BADGE_CLS } from './phase4Constants';

interface AiRagSubsectionProps {
  api: AetherAPI;
  mountedRef: MutableRefObject<boolean>;
  showToast: (message: string, tone?: ToastTone) => void;
  tl: (key: string, fallback: string) => string;
}

export const AiRagSubsection: React.FC<AiRagSubsectionProps> = ({
  api,
  mountedRef,
  showToast,
  tl,
}) => {
  const [ragQuery, setRagQuery] = useState('');
  const [ragResults, setRagResults] = useState<RagQueryResult[]>([]);
  const [ragIndexedCount, setRagIndexedCount] = useState<number | null>(null);
  const [ragSkippedCount, setRagSkippedCount] = useState<number | null>(null);
  const [ragBusy, setRagBusy] = useState<'idle' | 'reindex' | 'search' | 'clear'>('idle');
  const [confirmClearRag, setConfirmClearRag] = useState(false);
  const ragBusyRef = useRef<'idle' | 'reindex' | 'search' | 'clear'>('idle');

  const setBusy = (next: 'idle' | 'reindex' | 'search' | 'clear') => {
    ragBusyRef.current = next;
    if (mountedRef.current) setRagBusy(next);
  };

  const handleOpenCitation = (url: string) => {
    const safeUrl = isSafeHttpUrl(url);
    if (!safeUrl) {
      showToast(tl('rag.invalidCitationUrl', 'Blocked unsafe citation URL.'), 'error');
      return;
    }
    fireAndForgetIpc(api.tabs.create({ url: safeUrl, activate: true }), {
      label: 'AiPhase4Card.openCitation',
      notify: showToast,
      errorMessage: tl('common.actionFailed', 'Action failed'),
    });
  };

  const handleRagReindex = async () => {
    if (ragBusyRef.current !== 'idle') return;
    if (typeof api.rag?.reindex !== 'function') {
      showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error');
      return;
    }
    setBusy('reindex');
    try {
      const res = await api.rag.reindex();
      if (!mountedRef.current) return;
      if (!res?.ok) {
        showToast(res?.error || tl('rag.reindexFailed', 'RAG reindex failed.'), 'error');
        return;
      }
      setRagIndexedCount(typeof res.indexedCount === 'number' ? res.indexedCount : null);
      setRagSkippedCount(
        typeof res.skippedPrivateCount === 'number' ? res.skippedPrivateCount : null
      );
      showToast(tl('rag.reindexDone', 'Local RAG index updated.'), 'success');
    } catch (err) {
      if (!mountedRef.current) return;
      showToast(
        err instanceof Error ? err.message : tl('rag.reindexFailed', 'RAG reindex failed.'),
        'error'
      );
    } finally {
      setBusy('idle');
    }
  };

  const handleRagClear = async () => {
    if (ragBusyRef.current !== 'idle') return;
    if (typeof api.rag?.clear !== 'function') {
      showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error');
      return;
    }
    setBusy('clear');
    setConfirmClearRag(false);
    try {
      const res = await api.rag.clear();
      if (!mountedRef.current) return;
      if (!res?.ok) {
        showToast(res?.error || tl('rag.clearFailed', 'Failed to clear RAG index.'), 'error');
        return;
      }
      setRagResults([]);
      setRagIndexedCount(0);
      setRagSkippedCount(null);
      showToast(tl('rag.cleared', 'Local RAG index cleared.'), 'info');
    } catch {
      if (!mountedRef.current) return;
      showToast(tl('rag.clearFailed', 'Failed to clear RAG index.'), 'error');
    } finally {
      setBusy('idle');
    }
  };

  const handleRagSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const q = ragQuery.trim();
    if (!q || ragBusyRef.current !== 'idle') return;
    if (typeof api.rag?.search !== 'function') {
      showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error');
      return;
    }
    setBusy('search');
    try {
      const res = await api.rag.search({ query: q, limit: 5 });
      if (!mountedRef.current) return;
      if (!res?.ok) {
        showToast(res?.error || tl('rag.searchFailed', 'Local RAG search failed.'), 'error');
        return;
      }
      setRagResults(Array.isArray(res.results) ? res.results : []);
      if (typeof res.indexedCount === 'number') setRagIndexedCount(res.indexedCount);
    } catch {
      if (!mountedRef.current) return;
      showToast(tl('rag.searchFailed', 'Local RAG search failed.'), 'error');
    } finally {
      setBusy('idle');
    }
  };

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 flex-wrap">
          <Database aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
          <span className="text-body font-semibold text-chrome">
            {tl('rag.sectionTitle', 'Local Hybrid RAG')}
          </span>
          <span className={SHIELD_BADGE_CLS}>
            <Shield aria-hidden="true" className="w-3 h-3 shrink-0" />
            <span>{tl('rag.privacyBadge', 'Private, Forgetful & Strict tabs excluded')}</span>
          </span>
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={ragBusy !== 'idle'}
            onClick={() => void handleRagReindex()}
            className="aether-btn-secondary px-2.5 py-1 text-caption"
          >
            <RefreshCw
              aria-hidden="true"
              className={`w-3 h-3 ${ragBusy === 'reindex' ? 'animate-spin motion-reduce:animate-none' : ''}`}
            />
            <span>{tl('rag.reindexNow', 'Reindex Now')}</span>
          </button>
          {confirmClearRag ? (
            <div className="inline-flex items-center gap-1.5">
              <span className="text-caption text-[var(--aether-danger-fg)] font-medium">
                {tl('aiPhase4.clearRagConfirm', 'Clear local RAG index?')}
              </span>
              <button
                type="button"
                disabled={ragBusy !== 'idle'}
                onClick={() => void handleRagClear()}
                aria-label={tl('aiPhase4.clearRagConfirm', 'Clear local RAG index?')}
                className="aether-btn-danger px-2.5 py-1 text-caption"
              >
                {tl('common.clear', 'Clear')}
              </button>
              <button
                type="button"
                disabled={ragBusy !== 'idle'}
                onClick={() => setConfirmClearRag(false)}
                className="aether-btn-secondary px-2 py-1 text-caption"
              >
                {tl('common.cancel', 'Cancel')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              disabled={ragBusy !== 'idle'}
              onClick={() => setConfirmClearRag(true)}
              className="aether-btn-danger px-2.5 py-1 text-caption"
            >
              <Trash2 aria-hidden="true" className="w-3 h-3" />
              <span>{tl('rag.clearIndex', 'Clear Index')}</span>
            </button>
          )}
        </div>
      </div>

      {ragIndexedCount !== null && (
        <p className="text-caption font-mono tabular-nums text-chrome-muted">
          {tl('rag.indexedCountLabel', 'Indexed documents')}: {ragIndexedCount}
          {ragSkippedCount !== null && ragSkippedCount > 0
            ? ` · ${tl('rag.skippedPrivateLabel', 'Excluded private')}: ${ragSkippedCount}`
            : ''}
        </p>
      )}

      <form onSubmit={(e) => void handleRagSearch(e)} className="flex items-center gap-1.5">
        <input
          type="text"
          value={ragQuery}
          onChange={(e) => setRagQuery(e.target.value)}
          placeholder={tl('rag.quickSearchPlaceholder', 'Quick search local bookmarks, history, notes…')}
          aria-label={tl('rag.quickSearchPlaceholder', 'Quick search local bookmarks, history, notes…')}
          className="aether-input flex-1 min-w-0 text-caption"
        />
        <button
          type="submit"
          disabled={!ragQuery.trim() || ragBusy !== 'idle'}
          className="aether-btn-primary px-3 py-1.5 text-caption shrink-0"
        >
          {ragBusy === 'search' ? (
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
          ) : (
            <Search aria-hidden="true" className="w-3.5 h-3.5" />
          )}
          <span>{tl('rag.searchBtn', 'Search')}</span>
        </button>
      </form>

      {ragResults.length > 0 && (
        <div className="space-y-1.5 pt-0.5">
          {ragResults.map((result) => {
            const safeUrl = isSafeHttpUrl(result.citation.url);
            return (
              <div
                key={result.docId}
                className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <span className="aether-badge bg-tonal-surface text-chrome-muted font-mono uppercase">
                      {result.kind}
                    </span>
                    <span className="font-mono tabular-nums text-micro text-[var(--aether-tonal-teal)]">
                      RRF {result.rrfScore.toFixed(3)}
                    </span>
                    <span className="font-medium text-chrome truncate">
                      {result.citation.title || getHostname(result.citation.url)}
                    </span>
                  </div>
                  {result.citation.quote && (
                    <p className="text-caption text-chrome-muted truncate">
                      {result.citation.quote}
                    </p>
                  )}
                </div>
                {safeUrl && (
                  <button
                    type="button"
                    onClick={() => handleOpenCitation(result.citation.url)}
                    className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-teal-soft hover:text-[var(--aether-tonal-on-teal-soft)] text-caption font-medium shrink-0"
                  >
                    <ExternalLink aria-hidden="true" className="w-3 h-3" />
                    <span>{tl('rag.openCitation', 'Open')}</span>
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
