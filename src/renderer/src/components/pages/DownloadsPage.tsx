import React, { useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  FolderOpen,
  Pause,
  Play,
  RotateCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import { useDownloads, useSettings, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { computeItemDownloadProgress } from '../../utils/downloads';
import { formatBytes, formatSpeed } from '../../utils/format';

type DownloadFilter = 'all' | 'in-progress' | 'completed' | 'failed';

export const DownloadsPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api } = useSettings();
  const { downloads, clearUnreadDownload } = useDownloads();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<DownloadFilter>('all');

  useEffect(() => {
    clearUnreadDownload();
  }, [clearUnreadDownload]);

  const filteredDownloads = useMemo(() => {
    const q = search.trim().toLowerCase();
    return downloads.filter((dl) => {
      if (filter === 'in-progress' && dl.state !== 'progressing' && dl.state !== 'paused') {
        return false;
      }
      if (filter === 'completed' && dl.state !== 'completed') {
        return false;
      }
      if (filter === 'failed' && dl.state !== 'cancelled' && dl.state !== 'interrupted') {
        return false;
      }
      if (!q) return true;
      return (
        dl.filename.toLowerCase().includes(q) ||
        dl.url.toLowerCase().includes(q)
      );
    });
  }, [downloads, filter, search]);

  const filterPills: { id: DownloadFilter; label: string }[] = [
    { id: 'all', label: t('common.all') },
    { id: 'in-progress', label: t('downloads.filterInProgress') },
    { id: 'completed', label: t('downloads.filterCompleted') },
    { id: 'failed', label: t('downloads.failed') },
  ];

  const runAction = (action: () => Promise<unknown>) => {
    action().catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleDelete = async (id: string) => {
    try {
      const ok = await api.downloads.delete(id);
      if (ok) {
        showToast(t('downloads.deletedToast'), 'info');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const copySha = async (sha: string) => {
    try {
      await navigator.clipboard.writeText(sha);
      showToast(`SHA-256 · ${t('common.copy')}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRetry = async (id: string, url: string) => {
    try {
      const resumed = await api.downloads.resume(id).catch(() => false);
      if (!resumed && url) {
        await api.tabs.create({ url, activate: false });
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}
      >
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <Download className="w-5 h-5 text-accent" />
            {t('downloads.title')}
          </h1>
          {downloads.length > 0 && (
            <button
              type="button"
              onClick={() => runAction(() => api.downloads.clearCompleted())}
              className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px]"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t('downloads.clearCompleted')}
            </button>
          )}
        </div>

        <div className="space-y-2.5">
          <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
            <Search className="w-4 h-4 text-chrome-muted shrink-0" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t('downloads.searchPlaceholder')}
              aria-label={t('downloads.searchPlaceholder')}
              className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
            />
            {search && (
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => setSearch('')}
                className="p-0.5 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>

          <div className="flex items-center gap-1.5 flex-wrap">
            {filterPills.map((pill) => (
              <button
                key={pill.id}
                type="button"
                aria-pressed={filter === pill.id}
                onClick={() => setFilter(pill.id)}
                className={`h-7 px-2.5 rounded-full text-[11px] font-medium border transition-colors ${
                  filter === pill.id
                    ? 'bg-accent-soft border-accent text-chrome'
                    : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
                }`}
              >
                {pill.label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex-1 overflow-y-auto space-y-2.5">
          {downloads.length === 0 ? (
            <div className="text-center py-14 text-chrome-muted text-[13px] space-y-2">
              <Download className="w-8 h-8 mx-auto opacity-40" />
              <div>{t('downloads.empty')}</div>
              <div className="text-[11px]">{t('downloads.emptyDesc')}</div>
            </div>
          ) : filteredDownloads.length === 0 ? (
            <div className="text-center py-14 text-chrome-muted text-[13px] space-y-2">
              <Search className="w-8 h-8 mx-auto opacity-40" />
              <div>{t('downloads.noMatches')}</div>
            </div>
          ) : (
            filteredDownloads.map((dl) => {
              const { hasKnownTotal, percent: pct } = computeItemDownloadProgress(dl);
              const isFailed = dl.state === 'cancelled' || dl.state === 'interrupted';

              return (
                <div
                  key={dl.id}
                  className={`surface-specular p-3.5 rounded-2xl bg-chrome-surface border space-y-2 ${
                    dl.isDangerous
                      ? 'border-amber-500/60'
                      : isFailed
                        ? 'border-rose-500/40'
                        : 'border-chrome'
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="text-[13px] font-semibold truncate">{dl.filename}</span>
                        {dl.isDangerous && (
                          <span
                            title={dl.dangerReason || t('downloads.execRisk')}
                            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px] font-semibold shrink-0"
                          >
                            <AlertTriangle className="w-3 h-3" />
                            {t('downloads.execRisk')}
                          </span>
                        )}
                        {dl.state === 'completed' && !dl.isDangerous && (
                          <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                        )}
                        {isFailed && (
                          <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[10px] font-semibold shrink-0">
                            <ShieldAlert className="w-3 h-3" />
                            {t('downloads.failed')}
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] text-chrome-muted truncate">{dl.url}</div>
                      {dl.isDangerous && dl.dangerReason && (
                        <div className="mt-1 text-[11px] text-[var(--aether-warning-fg)]">
                          {dl.dangerReason}
                        </div>
                      )}
                    </div>

                    <div className="flex items-center gap-1 shrink-0">
                      {dl.state === 'progressing' && (
                        <>
                          <button
                            type="button"
                            aria-label={t('downloads.pause')}
                            title={t('downloads.pause')}
                            onClick={() => runAction(() => api.downloads.pause(dl.id))}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Pause className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('common.cancel')}
                            title={t('common.cancel')}
                            onClick={() => runAction(() => api.downloads.cancel(dl.id))}
                            className="p-1.5 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {dl.state === 'paused' && (
                        <>
                          <button
                            type="button"
                            aria-label={t('downloads.resume')}
                            title={t('downloads.resume')}
                            onClick={() => runAction(() => api.downloads.resume(dl.id))}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-[var(--aether-success-fg)]"
                          >
                            <Play className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('common.cancel')}
                            title={t('common.cancel')}
                            onClick={() => runAction(() => api.downloads.cancel(dl.id))}
                            className="p-1.5 rounded-lg hover:bg-rose-500/20 text-[var(--aether-danger-fg)]"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {isFailed && (
                        <button
                          type="button"
                          title={t('downloads.retry')}
                          onClick={() => handleRetry(dl.id, dl.url)}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[11px] font-medium"
                        >
                          <RotateCw className="w-3 h-3" />
                          {t('downloads.retry')}
                        </button>
                      )}
                      {dl.state === 'completed' && (
                        <>
                          <button
                            type="button"
                            aria-label={t('downloads.openFile')}
                            title={t('downloads.openFile')}
                            onClick={() => runAction(() => api.downloads.open(dl.id))}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome text-[11px]"
                          >
                            <ExternalLink className="w-3.5 h-3.5" />
                            {!compact && <span>{t('common.open')}</span>}
                          </button>
                          <button
                            type="button"
                            aria-label={t('downloads.showInFolder')}
                            title={t('downloads.showInFolder')}
                            onClick={() => runAction(() => api.downloads.showInFolder(dl.id))}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${dl.filename}`}
                        title={t('common.delete')}
                        onClick={() => void handleDelete(dl.id)}
                        className="p-1.5 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>

                  {/* Progress bar */}
                  {(dl.state === 'progressing' || dl.state === 'paused') && (
                    <div className="space-y-1">
                      <div className="h-1.5 rounded-full bg-chrome-bg overflow-hidden">
                        {hasKnownTotal ? (
                          <div
                            className="h-full bg-accent transition-[width] duration-200"
                            style={{ width: `${pct}%` }}
                          />
                        ) : (
                          <div className="h-full bg-accent aether-loading-bar" />
                        )}
                      </div>
                      <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                        <span>
                          {hasKnownTotal
                            ? `${formatBytes(dl.receivedBytes)} / ${formatBytes(dl.totalBytes)} (${pct}%)`
                            : `${formatBytes(dl.receivedBytes)} · ${t('downloads.indeterminate')}`}
                        </span>
                        <span>
                          {dl.state === 'paused'
                            ? t('downloads.paused')
                            : formatSpeed(dl.speedBytesPerSec)}
                        </span>
                      </div>
                    </div>
                  )}

                  {/* Completed metadata + SHA-256 verification status */}
                  {dl.state === 'completed' && (
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-chrome-muted pt-1.5 border-t border-chrome">
                      <span className="tabular-nums">
                        {formatBytes(dl.totalBytes || dl.receivedBytes)}
                      </span>
                      {dl.sha256 ? (
                        <button
                          type="button"
                          onClick={() => copySha(dl.sha256!)}
                          title={`${t('common.copy')} SHA-256: ${dl.sha256}`}
                          className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-lg bg-[var(--aether-success-bg)] border border-emerald-500/30 hover:border-accent font-mono text-[10px] text-[var(--aether-success-fg)]"
                        >
                          <ShieldCheck className="w-3 h-3 text-[var(--aether-success-fg)]" />
                          <span>SHA-256: {dl.sha256.slice(0, 14)}…</span>
                          <Copy className="w-2.5 h-2.5 opacity-80" />
                        </button>
                      ) : (
                        <span className="inline-flex items-center gap-1 text-[10px] text-chrome-muted">
                          <ShieldCheck className="w-3 h-3 opacity-60" />
                          SHA-256 —
                        </span>
                      )}
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
};
