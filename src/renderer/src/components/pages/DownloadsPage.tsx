import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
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
import type { DownloadItem } from '@shared/types';
import { useApi, useDownloads, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { renderDownloadFileIcon } from '../../utils/downloadIcons';
import { computeItemDownloadProgress } from '../../utils/downloads';
import { formatBytes, formatSpeed, isSafeNavigationUrl } from '../../utils/format';
import { ModalShell } from '../ModalShell';

type DownloadFilter = 'all' | 'in-progress' | 'completed' | 'failed';
const DOWNLOADS_PAGE_SIZE = 50;

function formatEtaSeconds(
  remainingBytes: number,
  speedBytesPerSec: number,
  units: { sec: string; min: string; hour: string }
): string | null {
  if (remainingBytes <= 0 || speedBytesPerSec <= 0) return null;
  const secs = Math.ceil(remainingBytes / speedBytesPerSec);
  if (!Number.isFinite(secs) || secs <= 0) return null;
  if (secs < 60) return `${secs}${units.sec}`;
  const mins = Math.floor(secs / 60);
  const remSecs = secs % 60;
  if (mins < 60) {
    return remSecs > 0 ? `${mins}${units.min} ${remSecs}${units.sec}` : `${mins}${units.min}`;
  }
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hrs}${units.hour} ${remMins}${units.min}` : `${hrs}${units.hour}`;
}

export const DownloadsPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { downloads, clearUnreadDownload } = useDownloads();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<DownloadFilter>('all');
  const [visibleCount, setVisibleCount] = useState(DOWNLOADS_PAGE_SIZE);
  const [confirmClearCompleted, setConfirmClearCompleted] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [confirmDangerousItem, setConfirmDangerousItem] = useState<DownloadItem | null>(null);
  const [copiedShaId, setCopiedShaId] = useState<string | null>(null);
  const shaTimerRef = useRef<number | null>(null);

  useEffect(() => {
    clearUnreadDownload();
  }, [clearUnreadDownload]);

  useEffect(() => {
    return () => {
      if (shaTimerRef.current !== null) {
        window.clearTimeout(shaTimerRef.current);
      }
    };
  }, []);

  const counts = useMemo(() => {
    let inProgress = 0;
    let completed = 0;
    let failed = 0;
    for (const dl of downloads) {
      if (dl.state === 'progressing' || dl.state === 'paused') inProgress++;
      else if (dl.state === 'completed') completed++;
      else if (dl.state === 'cancelled' || dl.state === 'interrupted') failed++;
    }
    return {
      all: downloads.length,
      'in-progress': inProgress,
      completed,
      failed,
    };
  }, [downloads]);

  const hasClearable = counts.completed > 0 || counts.failed > 0;

  useEffect(() => {
    if (!hasClearable) setConfirmClearCompleted(false);
  }, [hasClearable]);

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
      return dl.filename.toLowerCase().includes(q) || dl.url.toLowerCase().includes(q);
    });
  }, [downloads, filter, search]);

  useEffect(() => {
    setVisibleCount(DOWNLOADS_PAGE_SIZE);
  }, [search, filter]);

  const visibleDownloads = useMemo(
    () => filteredDownloads.slice(0, visibleCount),
    [filteredDownloads, visibleCount]
  );

  const groupedDownloads = useMemo(() => {
    const now = new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfYesterday = startOfToday - 86_400_000;

    const today = { label: t('history.today'), items: [] as DownloadItem[] };
    const yesterday = { label: t('history.yesterday'), items: [] as DownloadItem[] };
    const older = { label: t('history.older'), items: [] as DownloadItem[] };

    for (const dl of visibleDownloads) {
      const ts = dl.completedAt || dl.startedAt;
      if (ts >= startOfToday) today.items.push(dl);
      else if (ts >= startOfYesterday) yesterday.items.push(dl);
      else older.items.push(dl);
    }

    return [today, yesterday, older].filter((g) => g.items.length > 0);
  }, [visibleDownloads, t]);

  const filterPills: { id: DownloadFilter; label: string; count: number }[] = [
    { id: 'all', label: t('common.all'), count: counts.all },
    { id: 'in-progress', label: t('downloads.filterInProgress'), count: counts['in-progress'] },
    { id: 'completed', label: t('downloads.filterCompleted'), count: counts.completed },
    { id: 'failed', label: t('downloads.failed'), count: counts.failed },
  ];

  const runAction = (action: () => Promise<unknown>) => {
    action().catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleOpenDownload = (dl: DownloadItem) => {
    if (dl.isDangerous) {
      setConfirmDangerousItem(dl);
      return;
    }
    runAction(() => api.downloads.open(dl.id));
  };

  const handleDelete = async (id: string) => {
    try {
      const ok = await api.downloads.delete(id);
      if (ok) {
        showToast(t('downloads.deletedToast'), 'info');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const copySha = async (id: string, sha: string) => {
    try {
      await navigator.clipboard.writeText(sha);
      setCopiedShaId(id);
      if (shaTimerRef.current !== null) window.clearTimeout(shaTimerRef.current);
      shaTimerRef.current = window.setTimeout(() => {
        setCopiedShaId(null);
        shaTimerRef.current = null;
      }, 1600);
      showToast(`SHA-256 · ${t('common.copy')}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRetry = async (id: string, url: string) => {
    try {
      const resumed = await api.downloads.resume(id).catch(() => false);
      if (!resumed && url) {
        if (!isSafeNavigationUrl(url)) {
          showToast(t('common.actionFailed'), 'error');
          return;
        }
        await api.tabs.create({ url, activate: false });
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        <div className="flex items-center justify-between gap-2.5 flex-wrap shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-xl bg-accent-soft text-accent flex items-center justify-center shrink-0">
              <Download className="w-4 h-4" />
            </div>
            <h1 className="text-xl font-bold tracking-tight truncate">{t('downloads.title')}</h1>
            {counts['in-progress'] > 0 && (
              <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[11px] font-semibold tabular-nums">
                {t('downloads.activeCount', { count: counts['in-progress'] })}
              </span>
            )}
          </div>
          {hasClearable &&
            (confirmClearCompleted ? (
              <div className="flex flex-wrap items-center gap-2 px-3 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px]">
                <span className="text-[var(--aether-danger-fg)] font-medium">
                  {t('downloads.confirmClearCompleted')}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      setConfirmClearCompleted(false);
                      runAction(() => api.downloads.clearCompleted());
                    }}
                    className="px-2.5 py-1 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
                  >
                    {t('common.confirm')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmClearCompleted(false)}
                    className="px-2.5 py-1 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmClearCompleted(true)}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t('downloads.clearCompleted')}
              </button>
            ))}
        </div>

        <div className="space-y-2.5 shrink-0">
          <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
            <Search className="w-4 h-4 text-chrome-muted shrink-0" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t('downloads.searchPlaceholder')}
              aria-label={t('downloads.searchPlaceholder')}
              className="flex-1 min-w-0 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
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
                {pill.label} ({pill.count})
              </button>
            ))}
          </div>
        </div>

        <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
          {downloads.length === 0 ? (
            <div className="aether-card rounded-2xl text-center py-14 px-6 text-chrome-muted text-[13px] space-y-2.5">
              <div className="w-11 h-11 mx-auto rounded-2xl bg-accent-soft text-accent flex items-center justify-center">
                <Download className="w-5 h-5" />
              </div>
              <div className="text-[14px] font-semibold text-chrome">{t('downloads.empty')}</div>
              <div className="text-[12px] max-w-sm mx-auto leading-relaxed">
                {t('downloads.emptyDesc')}
              </div>
            </div>
          ) : groupedDownloads.length === 0 ? (
            <div className="aether-card rounded-2xl text-center py-14 px-6 text-chrome-muted text-[13px] space-y-2.5">
              <Search className="w-7 h-7 mx-auto opacity-45" />
              <div>{t('downloads.noMatches')}</div>
            </div>
          ) : (
            groupedDownloads.map((group) => (
              <div key={group.label} className="space-y-2">
                <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
                  {group.label}
                </div>
                {group.items.map((dl) => {
                  const { hasKnownTotal, percent: pct } = computeItemDownloadProgress(dl);
                  const isFailed = dl.state === 'cancelled' || dl.state === 'interrupted';

                  return (
                    <div
                      key={dl.id}
                      className={`surface-specular p-3.5 rounded-2xl bg-chrome-surface border space-y-2 ${
                        dl.isDangerous
                          ? 'border-[var(--aether-warning-border)]'
                          : isFailed
                            ? 'border-[var(--aether-danger-border)]'
                            : 'border-chrome'
                      }`}
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 flex-1 flex items-start gap-2.5">
                          <div className="mt-0.5">
                            {renderDownloadFileIcon(dl.filename, dl.mimeType, 'badge')}
                          </div>
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-2 flex-wrap">
                              <span className="text-[13px] font-semibold truncate">
                                {dl.filename}
                              </span>
                              {dl.isDangerous && (
                                <span
                                  title={dl.dangerReason || t('downloads.execRisk')}
                                  className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px] font-semibold shrink-0"
                                >
                                  <AlertTriangle className="w-3 h-3" />
                                  {t('downloads.execRisk')}
                                </span>
                              )}
                              {dl.state === 'completed' && !dl.isDangerous && (
                                <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                              )}
                              {isFailed && (
                                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold shrink-0">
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
                                className="p-1.5 rounded-lg hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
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
                                className="p-1.5 rounded-lg hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
                              >
                                <X className="w-3.5 h-3.5" />
                              </button>
                            </>
                          )}
                          {isFailed && (
                            <button
                              type="button"
                              title={t('downloads.retry')}
                              onClick={() => void handleRetry(dl.id, dl.url)}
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
                                onClick={() => handleOpenDownload(dl)}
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
                            onClick={() => setConfirmDeleteId(dl.id)}
                            className="p-1.5 rounded-lg hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>

                      {confirmDeleteId === dl.id && (
                        <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[11.5px]">
                          <span className="text-[var(--aether-danger-fg)] font-medium">
                            {t('downloads.confirmRemove')}
                          </span>
                          <div className="flex items-center gap-1.5 shrink-0">
                            <button
                              type="button"
                              onClick={() => {
                                setConfirmDeleteId(null);
                                void handleDelete(dl.id);
                              }}
                              className="px-2.5 py-1 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold hover:opacity-90"
                            >
                              {t('common.confirm')}
                            </button>
                            <button
                              type="button"
                              onClick={() => setConfirmDeleteId(null)}
                              className="px-2.5 py-1 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px]"
                            >
                              {t('common.cancel')}
                            </button>
                          </div>
                        </div>
                      )}

                      {/* Progress bar */}
                      {(dl.state === 'progressing' || dl.state === 'paused') && (
                        <div className="space-y-1">
                          <div
                            role="progressbar"
                            aria-label={dl.filename}
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-valuenow={hasKnownTotal ? pct : undefined}
                            className="h-1.5 rounded-full bg-chrome-bg overflow-hidden"
                          >
                            {hasKnownTotal ? (
                              <div
                                className={`h-full transition-[width] duration-200 ${
                                  dl.state === 'paused' ? 'bg-chrome-muted' : 'bg-accent'
                                }`}
                                style={{ width: `${pct}%` }}
                              />
                            ) : dl.state === 'paused' ? (
                              <div className="h-full w-1/3 bg-chrome-muted opacity-60" />
                            ) : (
                              <div className="h-full bg-accent aether-loading-bar" />
                            )}
                          </div>
                          <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                            <span>
                              {hasKnownTotal
                                ? `${formatBytes(dl.receivedBytes)} / ${formatBytes(dl.totalBytes)} (${pct}%)`
                                : `${formatBytes(dl.receivedBytes)} · ${
                                    dl.state === 'paused'
                                      ? t('downloads.paused')
                                      : t('downloads.indeterminate')
                                  }`}
                            </span>
                            <span>
                              {dl.state === 'paused'
                                ? t('downloads.paused')
                                : (() => {
                                    const speed = formatSpeed(dl.speedBytesPerSec);
                                    const eta = hasKnownTotal
                                      ? formatEtaSeconds(
                                          Math.max(0, dl.totalBytes - dl.receivedBytes),
                                          dl.speedBytesPerSec,
                                          {
                                            sec: t('common.unitSecShort'),
                                            min: t('common.unitMinShort'),
                                            hour: t('common.unitHourShort'),
                                          }
                                        )
                                      : null;
                                    return eta ? `${speed} · ~${eta}` : speed;
                                  })()}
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
                              onClick={() => void copySha(dl.id, dl.sha256!)}
                              title={`${t('common.copy')} SHA-256: ${dl.sha256}`}
                              className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-lg bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] hover:border-accent font-mono text-[11px] text-[var(--aether-success-fg)]"
                            >
                              <ShieldCheck className="w-3 h-3 text-[var(--aether-success-fg)]" />
                              <span>SHA-256: {dl.sha256.slice(0, 14)}…</span>
                              {copiedShaId === dl.id ? (
                                <Check className="w-3 h-3" />
                              ) : (
                                <Copy className="w-2.5 h-2.5 opacity-80" />
                              )}
                            </button>
                          ) : (
                            <span className="inline-flex items-center gap-1 text-[11px] text-chrome-muted">
                              <ShieldCheck className="w-3 h-3 opacity-60" />
                              SHA-256 —
                            </span>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            ))
          )}
          {filteredDownloads.length > visibleCount && (
            <div className="flex justify-center pt-2">
              <button
                type="button"
                onClick={() => setVisibleCount((c) => c + DOWNLOADS_PAGE_SIZE)}
                className="px-4 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:border-accent text-[12px] font-medium text-chrome-muted hover:text-chrome"
              >
                {t('common.loadMore')} ({filteredDownloads.length - visibleCount})
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Dangerous File Confirmation Dialog */}
      <ModalShell
        isOpen={confirmDangerousItem !== null}
        onClose={() => setConfirmDangerousItem(null)}
        ariaLabel={t('downloads.execRisk')}
        title={t('downloads.execRisk')}
        icon={<AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
        closeLabel={t('common.close')}
        maxWidthClassName="max-w-sm"
        scrim
      >
        {confirmDangerousItem && (
          <div className="p-5 space-y-4">
            <p className="text-[12.5px] leading-relaxed text-chrome">
              {t('downloads.confirmDangerous', { name: confirmDangerousItem.filename })}
            </p>
            {confirmDangerousItem.dangerReason && (
              <div className="px-3 py-2 rounded-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11.5px] text-[var(--aether-warning-fg)]">
                {confirmDangerousItem.dangerReason}
              </div>
            )}
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmDangerousItem(null)}
                className="px-3 py-1.5 rounded-xl bg-chrome-elevated hover:bg-chrome-hover text-[12px]"
              >
                {t('common.cancel')}
              </button>
              <button
                type="button"
                onClick={() => {
                  const id = confirmDangerousItem.id;
                  setConfirmDangerousItem(null);
                  runAction(() => api.downloads.open(id, true));
                }}
                className="px-3.5 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold hover:opacity-90"
              >
                {t('downloads.openAnyway')}
              </button>
            </div>
          </div>
        )}
      </ModalShell>
    </div>
  );
};
