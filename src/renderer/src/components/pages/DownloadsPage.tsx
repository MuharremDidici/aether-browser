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
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatBytes, formatSpeed } from '../../utils/format';

export const DownloadsPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, downloads, showToast } = useBrowser();
  const { t } = useI18n();

  const copySha = async (sha: string) => {
    try {
      await navigator.clipboard.writeText(sha);
      showToast('SHA-256 checksum copied');
    } catch {
      showToast('Could not copy checksum');
    }
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}>
        <div className="flex items-center justify-between gap-2">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <Download className="w-5 h-5 text-accent" />
            {t('downloads.title')}
          </h1>
          {downloads.length > 0 && (
            <button
              type="button"
              onClick={() => api.downloads.clearCompleted()}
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

              return (
                <div
                  key={dl.id}
                  className={`p-3.5 rounded-2xl bg-chrome-surface border space-y-2 ${
                    dl.isDangerous ? 'border-amber-500/60' : 'border-chrome'
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="text-[13px] font-semibold truncate">{dl.filename}</span>
                        {dl.isDangerous && (
                          <span
                            title={dl.dangerReason || 'Potentially dangerous executable or script'}
                            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-400 text-[10px] font-semibold shrink-0"
                          >
                            <AlertTriangle className="w-3 h-3" />
                            Executable Risk
                          </span>
                        )}
                        {dl.state === 'completed' && !dl.isDangerous && (
                          <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                        )}
                      </div>
                      <div className="text-[11px] text-chrome-muted truncate">{dl.url}</div>
                    </div>

                    <div className="flex items-center gap-1 shrink-0">
                      {dl.state === 'progressing' && (
                        <>
                          <button
                            type="button"
                            title="Pause"
                            onClick={() => api.downloads.pause(dl.id)}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Pause className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            title="Cancel"
                            onClick={() => api.downloads.cancel(dl.id)}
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
                            title="Resume"
                            onClick={() => api.downloads.resume(dl.id)}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-emerald-400"
                          >
                            <Play className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            title="Cancel"
                            onClick={() => api.downloads.cancel(dl.id)}
                            className="p-1.5 rounded-lg hover:bg-rose-500/20 text-rose-400"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {dl.state === 'completed' && (
                        <>
                          <button
                            type="button"
                            title="Open file"
                            onClick={() => api.downloads.open(dl.id)}
                            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <ExternalLink className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            title="Show in folder"
                            onClick={() => api.downloads.showInFolder(dl.id)}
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
                          {dl.state === 'paused' ? 'Paused' : formatSpeed(dl.speedBytesPerSec)}
                        </span>
                      </div>
                    </div>
                  )}

                  {/* Completed metadata + SHA-256 */}
                  {dl.state === 'completed' && (
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-chrome-muted pt-1 border-t border-chrome">
                      <span>{formatBytes(dl.totalBytes || dl.receivedBytes)}</span>
                      {dl.sha256 && (
                        <button
                          type="button"
                          onClick={() => copySha(dl.sha256!)}
                          title={`Copy SHA-256: ${dl.sha256}`}
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-chrome-bg border border-chrome hover:border-accent font-mono text-[10px]"
                        >
                          <ShieldCheck className="w-3 h-3 text-emerald-400" />
                          SHA-256: {dl.sha256.slice(0, 14)}…
                          <Copy className="w-2.5 h-2.5" />
                        </button>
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
