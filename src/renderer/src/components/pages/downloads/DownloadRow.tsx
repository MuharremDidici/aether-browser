import React from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  ExternalLink,
  FolderOpen,
  Link2,
  Pause,
  Play,
  RotateCw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import type { DownloadItem } from '@shared/types';
import { useI18n } from '../../../i18n';
import { renderDownloadFileIcon } from '../../../utils/downloadIcons';
import { computeItemDownloadProgress } from '../../../utils/downloads';
import { formatBytes, formatSpeed } from '../../../utils/format';
import { formatEtaSeconds, isCopyableDownloadUrl } from './downloadPageUtils';

interface DownloadRowProps {
  dl: DownloadItem;
  compact: boolean;
  isCopiedSha: boolean;
  isCopiedUrl: boolean;
  isConfirmingDelete: boolean;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onRetry: (id: string, url: string) => void;
  onOpen: (dl: DownloadItem) => void;
  onShowInFolder: (id: string) => void;
  onCopyUrl: (id: string, url: string) => void;
  onRequestDelete: (id: string) => void;
  onCancelDelete: () => void;
  onConfirmDelete: (id: string) => void;
  onCopySha: (id: string, sha: string) => void;
}

export const DownloadRow: React.FC<DownloadRowProps> = React.memo(
  ({
    dl,
    compact,
    isCopiedSha,
    isCopiedUrl,
    isConfirmingDelete,
    onPause,
    onResume,
    onCancel,
    onRetry,
    onOpen,
    onShowInFolder,
    onCopyUrl,
    onRequestDelete,
    onCancelDelete,
    onConfirmDelete,
    onCopySha,
  }) => {
    const { t } = useI18n();
    const { hasKnownTotal, percent: pct } = computeItemDownloadProgress(dl);
    const isFailed = dl.state === 'cancelled' || dl.state === 'interrupted';
    const canCopyUrl = isCopyableDownloadUrl(dl.url);

    return (
      <div
        className={`p-4 rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] space-y-2.5 transition-colors ${
          dl.isDangerous
            ? 'ring-1 ring-[var(--aether-warning-border)]'
            : isFailed
              ? 'ring-1 ring-[var(--aether-danger-border)]'
              : 'hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 flex-1 flex items-start gap-2.5">
            <div className="mt-0.5">{renderDownloadFileIcon(dl.filename, dl.mimeType, 'badge')}</div>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-body font-semibold truncate">{dl.filename}</span>
                {dl.isDangerous && (
                  <span
                    title={dl.dangerReason || t('downloads.execRisk')}
                    className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0"
                  >
                    <AlertTriangle className="w-3 h-3" />
                    {t('downloads.execRisk')}
                  </span>
                )}
                {dl.state === 'progressing' && (
                  <span className="aether-badge bg-accent-soft text-accent shrink-0">
                    {t('downloads.filterInProgress')}
                  </span>
                )}
                {dl.state === 'paused' && (
                  <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0">
                    {t('downloads.paused')}
                  </span>
                )}
                {dl.state === 'completed' && !dl.isDangerous && (
                  <span className="aether-badge bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] shrink-0">
                    <CheckCircle2 className="w-3 h-3" />
                    {t('downloads.filterCompleted')}
                  </span>
                )}
                {isFailed && (
                  <span className="aether-badge bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] shrink-0">
                    <ShieldAlert className="w-3 h-3" />
                    {t('downloads.failed')}
                  </span>
                )}
              </div>
              <div className="text-caption text-chrome-muted truncate">{dl.url}</div>
              {dl.isDangerous && dl.dangerReason && (
                <div className="mt-1 text-caption text-status-warning-fg">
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
                  onClick={() => onPause(dl.id)}
                  className="btn-ghost w-7 h-7"
                >
                  <Pause className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  title={t('common.cancel')}
                  onClick={() => onCancel(dl.id)}
                  className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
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
                  onClick={() => onResume(dl.id)}
                  className="btn-ghost w-7 h-7 text-[var(--aether-success-fg)]"
                >
                  <Play className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  title={t('common.cancel')}
                  onClick={() => onCancel(dl.id)}
                  className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </>
            )}
            {isFailed && (
              <button
                type="button"
                title={t('downloads.retry')}
                onClick={() => onRetry(dl.id, dl.url)}
                className="aether-btn-primary px-2.5 py-1 rounded-ae-md text-caption"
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
                  onClick={() => onOpen(dl)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome active:scale-95 transition-[background-color,color,transform] duration-ae-micro text-caption"
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  {!compact && <span>{t('common.open')}</span>}
                </button>
                <button
                  type="button"
                  aria-label={t('downloads.showInFolder')}
                  title={t('downloads.showInFolder')}
                  onClick={() => onShowInFolder(dl.id)}
                  className="btn-ghost w-7 h-7"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                </button>
              </>
            )}
            {canCopyUrl && (
              <button
                type="button"
                aria-label={t('downloads.copyUrl')}
                title={t('downloads.copyUrl')}
                onClick={() => onCopyUrl(dl.id, dl.url)}
                className={`btn-ghost w-7 h-7 ${
                  isCopiedUrl ? 'text-[var(--aether-success-fg)]' : ''
                }`}
              >
                {isCopiedUrl ? <Check className="w-3.5 h-3.5" /> : <Link2 className="w-3.5 h-3.5" />}
              </button>
            )}
            <button
              type="button"
              aria-label={`${t('common.delete')} ${dl.filename}`}
              title={t('common.delete')}
              onClick={() => onRequestDelete(dl.id)}
              className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {isConfirmingDelete && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-ae-xl bg-status-danger-bg border border-status-danger-border text-caption">
            <span className="text-status-danger-fg font-medium">
              {t('downloads.confirmRemove')}
            </span>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={() => onConfirmDelete(dl.id)}
                className="aether-btn-danger px-2.5 py-1 rounded-ae-lg text-caption"
              >
                {t('common.confirm')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="aether-btn-secondary px-2.5 py-1 rounded-ae-lg text-caption"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}

        {(dl.state === 'progressing' || dl.state === 'paused') && (
          <div className="space-y-1">
            <div
              role="progressbar"
              aria-label={dl.filename}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={hasKnownTotal ? pct : undefined}
              className="h-1.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden"
            >
              {hasKnownTotal ? (
                <div
                  className={`h-full w-full origin-left rtl:origin-right rounded-full transition-transform duration-ae-micro ease-ae-out ${
                    dl.state === 'paused' ? 'bg-[var(--aether-warning-fg)]' : 'bg-[var(--aether-tonal-teal)]'
                  }`}
                  style={{ transform: `scaleX(${Math.max(0, Math.min(100, pct)) / 100})` }}
                />
              ) : dl.state === 'paused' ? (
                <div className="h-full w-1/3 rounded-full bg-chrome-muted opacity-60" />
              ) : (
                <div className="h-full rounded-full bg-[var(--aether-tonal-teal)] aether-loading-bar" />
              )}
            </div>
            <div className="flex items-center justify-between text-caption text-chrome-muted tabular-nums">
              <span>
                {hasKnownTotal
                  ? `${formatBytes(dl.receivedBytes)} / ${formatBytes(dl.totalBytes)} (${pct}%)`
                  : `${formatBytes(dl.receivedBytes)} · ${
                      dl.state === 'paused'
                        ? t('downloads.paused')
                        : t('downloads.indeterminate')
                    }`}
              </span>
              <span className="tabular-nums">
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

        {dl.state === 'completed' && (
          <div className="flex flex-wrap items-center justify-between gap-2 text-caption text-chrome-muted pt-2 border-t border-chrome">
            <span className="font-mono tabular-nums">{formatBytes(dl.totalBytes || dl.receivedBytes)}</span>
            {dl.sha256 ? (
              <button
                type="button"
                onClick={() => onCopySha(dl.id, dl.sha256!)}
                title={`${t('common.copy')} SHA-256: ${dl.sha256}`}
                className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 font-mono text-micro"
              >
                <ShieldCheck className="w-3 h-3 shrink-0" />
                <span>SHA-256: {dl.sha256.slice(0, 14)}…</span>
                {isCopiedSha ? <Check className="w-3 h-3" /> : <Copy className="w-2.5 h-2.5 opacity-80" />}
              </button>
            ) : (
              <span className="inline-flex items-center gap-1 text-micro text-chrome-muted">
                <ShieldCheck className="w-3 h-3 opacity-60" />
                SHA-256 —
              </span>
            )}
          </div>
        )}
      </div>
    );
  }
);
DownloadRow.displayName = 'DownloadRow';
