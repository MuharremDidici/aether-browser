import React from 'react';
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
  ShieldAlert,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import { useSettings, useTabs, useTelemetry } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatBytes, formatSpeed } from '../../utils/format';

export const DownloadsPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api } = useSettings();
  const { downloads } = useTabs();
  const { showToast } = useTelemetry();
  const { t } = useI18n();

  const copySha = async (sha: string) => {
    try {
      await navigator.clipboard.writeText(sha);
      showToast(`SHA-256 · ${t('common.copy')}`, 'success');
    } catch {
      showToast(t('common.copy'), 'info');
    }
  };

  const handleRetry = async (id: string, url: string) => {
    try {
      const resumed = await api.downloads.resume(id).catch(() => false);
      if (!resumed && url) {
        await api.tabs.create({ url, activate: false });
      }
    } catch {
      // ignore
    }
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}
      >
        <div className="flex items-center justify-between gap-2">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <Download className="w-5 h-5 text-accent" />
            {t('downloads.title')}
          </h1>
          {downloads.length > 0 && (
            <button
              type="button"
              onClick={() => api.downloads.clearCompleted().catch(() => {})}
              className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px]"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t('downloads.clearCompleted')}
            </button>
          )}
        </div>

        <div className="flex-1 overflow-y-auto space-y-2.5">
          {downloads.length === 0 ? (
            <div className="text-center py-14 text-chrome-muted text-[13px] space-y-2">
              <Download className="w-8 h-8 mx-auto opacity-40" />
              <div>{t('downloads.empty')}</div>
              <div className="text-[11px]">{t('downloads.emptyDesc')}</div>
            </div>
          ) : (
            downloads.map((dl) => {
              const pct =
                dl.totalBytes > 0
                  ? Math.min(100, Math.round((dl.receivedBytes / dl.totalBytes) * 100))
                  : dl.state === 'completed'
                    ? 100
                    : 0;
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
                          <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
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
                            title={t('downloads.pause')}
                            onClick={() => api.downloads.pause(dl.id).catch(() => {})}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Pause className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            title={t('common.cancel')}
                            onClick={() => api.downloads.cancel(dl.id).catch(() => {})}
                            className="p-1.5 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {dl.state === 'paused' && (
                        <>
                          <button
                            type="button"
                            title={t('downloads.resume')}
                            onClick={() => api.downloads.resume(dl.id).catch(() => {})}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-emerald-400"
                          >
                            <Play className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            title={t('common.cancel')}
                            onClick={() => api.downloads.cancel(dl.id).catch(() => {})}
                            className="p-1.5 rounded-lg hover:bg-rose-500/20 text-rose-400"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {isFailed && (
                        <button
                          type="button"
                          title={t('toolbar.reload')}
                          onClick={() => handleRetry(dl.id, dl.url)}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[11px] font-medium"
                        >
                          <RotateCw className="w-3 h-3" />
                          {t('downloads.resume')}
                        </button>
                      )}
                      {dl.state === 'completed' && (
                        <>
                          <button
                            type="button"
                            title={t('downloads.openFile')}
                            onClick={() => api.downloads.open(dl.id).catch(() => {})}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome text-[11px]"
                          >
                            <ExternalLink className="w-3.5 h-3.5" />
                            {!compact && <span>{t('common.open')}</span>}
                          </button>
                          <button
                            type="button"
                            title={t('downloads.showInFolder')}
                            onClick={() => api.downloads.showInFolder(dl.id).catch(() => {})}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                    </div>
                  </div>

                  {/* Progress bar */}
                  {(dl.state === 'progressing' || dl.state === 'paused') && (
                    <div className="space-y-1">
                      <div className="h-1.5 rounded-full bg-chrome-bg overflow-hidden">
                        <div
                          className="h-full bg-accent transition-[width] duration-150"
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                      <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                        <span>
                          {formatBytes(dl.receivedBytes)} / {formatBytes(dl.totalBytes)} ({pct}%)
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
                          <ShieldCheck className="w-3 h-3 text-emerald-400" />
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
