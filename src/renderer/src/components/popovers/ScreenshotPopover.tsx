import React, { useState } from 'react';
import { Camera, Check, Copy, Download, FileImage, Loader2, Maximize } from 'lucide-react';
import type { ScreenshotResult } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useTabs,
  useTelemetry,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const ScreenshotPopover: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useTelemetry();
  const { activePopover, setActivePopover } = useOverlay();
  const { activeTabId } = useTabs();
  const { t } = useI18n();

  const [capturing, setCapturing] = useState<'visible' | 'full' | null>(null);
  const [result, setResult] = useState<ScreenshotResult | null>(null);
  const [copied, setCopied] = useState(false);

  if (activePopover !== 'screenshot') return null;

  const capture = async (mode: 'visible' | 'full') => {
    if (!activeTabId) return;
    setCapturing(mode);
    setCopied(false);
    try {
      const res = await api.tabs.captureScreenshot(activeTabId, mode);
      if (res && res.ok) {
        setResult(res);
        showToast(t('screenshot.savedToast'), 'success');
      } else {
        showToast(t('screenshot.title'), 'info');
      }
    } catch {
      showToast(t('screenshot.title'), 'info');
    } finally {
      setCapturing(null);
    }
  };

  const handleCopy = async () => {
    if (!result?.dataUrl) return;
    try {
      const resp = await fetch(result.dataUrl);
      const blob = await resp.blob();
      if (typeof ClipboardItem !== 'undefined' && navigator.clipboard?.write) {
        await navigator.clipboard.write([new ClipboardItem({ [blob.type || 'image/png']: blob })]);
      } else {
        await navigator.clipboard.writeText(result.savedPath || result.dataUrl);
      }
      setCopied(true);
      showToast(t('screenshot.copy'), 'success');
      setTimeout(() => setCopied(false), 1800);
    } catch {
      await navigator.clipboard?.writeText(result.savedPath || '').catch(() => {});
      showToast(t('screenshot.copy'), 'info');
    }
  };

  const handleDownload = () => {
    if (!result?.dataUrl) return;
    const a = document.createElement('a');
    a.href = result.dataUrl;
    a.download = `aether-snapshot-${Date.now()}.png`;
    a.click();
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t('screenshot.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-20 w-[336px] max-w-[calc(100vw-16px)] rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2">
          <Camera className="w-4 h-4 text-accent" />
          <span className="text-[14px] font-semibold">{t('screenshot.title')}</span>
        </div>

        <div className="grid grid-cols-2 gap-2">
          <button
            type="button"
            disabled={!activeTabId || capturing !== null}
            onClick={() => capture('visible')}
            className="flex flex-col items-center justify-center gap-1.5 p-3 rounded-xl bg-chrome-bg border border-chrome hover:border-accent text-[12px] font-medium disabled:opacity-50"
          >
            {capturing === 'visible' ? (
              <Loader2 className="w-5 h-5 text-accent animate-spin" />
            ) : (
              <Camera className="w-5 h-5 text-accent" />
            )}
            <span>{t('screenshot.visible')}</span>
          </button>

          <button
            type="button"
            disabled={!activeTabId || capturing !== null}
            onClick={() => capture('full')}
            className="flex flex-col items-center justify-center gap-1.5 p-3 rounded-xl bg-chrome-bg border border-chrome hover:border-accent text-[12px] font-medium disabled:opacity-50"
          >
            {capturing === 'full' ? (
              <Loader2 className="w-5 h-5 text-emerald-400 animate-spin" />
            ) : (
              <Maximize className="w-5 h-5 text-emerald-400" />
            )}
            <span>{t('screenshot.fullPage')}</span>
          </button>
        </div>

        {result && (
          <div className="space-y-2 pt-2 border-t border-chrome">
            {result.dataUrl ? (
              <div className="rounded-xl overflow-hidden border border-chrome bg-chrome-bg max-h-44 flex items-center justify-center">
                <img
                  src={result.dataUrl}
                  alt={t('screenshot.title')}
                  className="max-h-44 w-full object-contain"
                />
              </div>
            ) : (
              <div className="flex items-center gap-2 p-2.5 rounded-xl bg-chrome-bg border border-chrome text-[11px] text-chrome-muted">
                <FileImage className="w-4 h-4 text-emerald-400 shrink-0" />
                <span className="truncate font-mono">{result.savedPath}</span>
              </div>
            )}

            {result.savedPath && (
              <div className="text-[10px] text-chrome-muted font-mono truncate px-1" title={result.savedPath}>
                {result.savedPath}
              </div>
            )}

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={handleCopy}
                className="flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90"
              >
                {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                {t('screenshot.copy')}
              </button>
              {result.dataUrl && (
                <button
                  type="button"
                  onClick={handleDownload}
                  className="flex items-center justify-center gap-1 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
                >
                  <Download className="w-3.5 h-3.5" />
                  PNG
                </button>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
