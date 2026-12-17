import React, { useEffect, useRef, useState } from 'react';
import {
  Camera,
  Check,
  Copy,
  Crop,
  Download,
  FileImage,
  FolderOpen,
  Loader2,
  Maximize,
  X,
} from 'lucide-react';
import {
  useApi,
  useAutofillOverlay,
  useDownloads,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

function dataUrlToBlob(dataUrl: string): Blob | null {
  const match = /^data:([^;,]+)?(?:;base64)?,(.*)$/i.exec(dataUrl);
  if (!match) return null;
  const mime = match[1] || 'image/png';
  const payload = match[2] ?? '';
  if (/;base64,/i.test(dataUrl)) {
    const binary = atob(payload);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    return new Blob([bytes], { type: mime });
  }
  return new Blob([decodeURIComponent(payload)], { type: mime });
}

export const ScreenshotPopover: React.FC = () => {
  const api = useApi();
  const { downloads } = useDownloads();
  const { showToast } = useToast();
  const { activePopover, setActivePopover, setRegionCaptureOpen } = useOverlayCore();
  const { lastScreenshot, setLastScreenshot } = useAutofillOverlay();
  const { activeTabId } = useTabsCore();
  const { t } = useI18n();

  const [capturing, setCapturing] = useState<'visible' | 'full' | null>(null);
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);
  const result = lastScreenshot;

  const isOpen = activePopover === 'screenshot';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('screenshot'),
    ariaLabelButtonSelector(t('screenshot.title')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
    ariaLabelButtonSelector(t('toolbar.menu')),
  ]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

  const scheduleCopiedReset = () => {
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      copyTimerRef.current = null;
      setCopied(false);
    }, 1800);
  };

  if (!isOpen) return null;

  const capture = async (mode: 'visible' | 'full') => {
    if (!activeTabId) return;
    setCapturing(mode);
    setCopied(false);
    try {
      const res = await api.tabs.captureScreenshot(activeTabId, mode);
      if (res && res.ok) {
        setLastScreenshot(res);
        showToast(t('screenshot.savedToast'), 'success');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setCapturing(null);
    }
  };

  const handleStartRegionCapture = () => {
    if (!activeTabId) return;
    setCopied(false);
    setActivePopover('none');
    setRegionCaptureOpen(true);
  };

  const handleCopy = async () => {
    if (!result?.dataUrl && !result?.savedPath) return;
    try {
      if (result.dataUrl && typeof ClipboardItem !== 'undefined' && navigator.clipboard?.write) {
        const blob =
          dataUrlToBlob(result.dataUrl) ?? (await (await fetch(result.dataUrl)).blob());
        await navigator.clipboard.write([new ClipboardItem({ [blob.type || 'image/png']: blob })]);
      } else if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(result.savedPath || result.dataUrl);
      } else {
        throw new Error('Clipboard unavailable');
      }
      setCopied(true);
      showToast(t('common.copied'), 'success');
      scheduleCopiedReset();
    } catch {
      try {
        const fallbackText = result.savedPath || result.dataUrl;
        if (fallbackText && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(fallbackText);
          setCopied(true);
          showToast(t('common.copied'), 'info');
          scheduleCopiedReset();
          return;
        }
      } catch {
        // fall through to error toast
      }
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleShowInFolder = async () => {
    if (!result?.savedPath) return;
    try {
      const matched = downloads.find((d) => d.savePath === result.savedPath);
      const ok = matched
        ? await api.downloads.showInFolder(matched.id)
        : api.shell?.showFileInFolder
          ? await api.shell.showFileInFolder(result.savedPath)
          : false;
      if (!ok) {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(result.savedPath);
        }
        showToast(result.savedPath, 'info');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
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
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('screenshot.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[348px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Camera className="w-3.5 h-3.5" />
        </div>
      }
      title={t('screenshot.title')}
    >
      <div className="p-3.5 space-y-3">
        <div className="grid grid-cols-3 gap-2">
          <button
            type="button"
            disabled={!activeTabId || capturing !== null}
            onClick={() => void capture('visible')}
            className="flex flex-col items-center justify-center gap-1.5 p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11px] font-semibold text-chrome disabled:opacity-45 transition-colors"
          >
            {capturing === 'visible' ? (
              <Loader2 className="w-5 h-5 text-[var(--aether-tonal-indigo)] animate-spin" />
            ) : (
              <Camera className="w-5 h-5 text-[var(--aether-tonal-indigo)]" />
            )}
            <span className="text-center leading-tight">{t('screenshot.visible')}</span>
          </button>

          <button
            type="button"
            disabled={!activeTabId || capturing !== null}
            onClick={() => void capture('full')}
            className="flex flex-col items-center justify-center gap-1.5 p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11px] font-semibold text-chrome disabled:opacity-45 transition-colors"
          >
            {capturing === 'full' ? (
              <Loader2 className="w-5 h-5 text-[var(--aether-tonal-teal)] animate-spin" />
            ) : (
              <Maximize className="w-5 h-5 text-[var(--aether-tonal-teal)]" />
            )}
            <span className="text-center leading-tight">{t('screenshot.fullPage')}</span>
          </button>

          <button
            type="button"
            disabled={!activeTabId || capturing !== null}
            onClick={handleStartRegionCapture}
            className="flex flex-col items-center justify-center gap-1.5 p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11px] font-semibold text-chrome disabled:opacity-45 transition-colors"
          >
            <Crop className="w-5 h-5 text-[var(--aether-tonal-indigo)]" />
            <span className="text-center leading-tight">{t('screenshot.region')}</span>
          </button>
        </div>

        {result && (
          <div className="space-y-2.5 pt-2.5 border-t border-[var(--aether-border)]/60">
            <div className="relative">
              {result.dataUrl ? (
                <div className="rounded-[12px] overflow-hidden bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] max-h-44 flex items-center justify-center">
                  <img
                    src={result.dataUrl}
                    alt={t('screenshot.title')}
                    className="max-h-44 w-full object-contain"
                  />
                </div>
              ) : (
                <div className="flex items-center gap-2 p-2.5 pr-8 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] text-chrome-muted">
                  <FileImage className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                  <span className="truncate font-mono">{result.savedPath}</span>
                </div>
              )}
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => setLastScreenshot(null)}
                className="absolute top-1.5 right-1.5 w-6 h-6 rounded-[8px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))]/95 shadow-[var(--aether-shadow-rest)] flex items-center justify-center text-chrome-muted hover:text-chrome transition-colors"
              >
                <X className="w-3 h-3" />
              </button>
            </div>

            {result.width > 0 && result.height > 0 && (
              <div className="flex items-center justify-between text-[11px] text-chrome-muted px-0.5">
                <span>{t('screenshot.dimensions')}</span>
                <span className="font-mono font-semibold text-[var(--aether-tonal-teal)] tabular-nums">
                  {result.width} × {result.height}
                </span>
              </div>
            )}

            {result.savedPath && (
              <div
                className="text-[11px] text-chrome-muted font-mono truncate px-0.5"
                title={result.savedPath}
              >
                {result.savedPath}
              </div>
            )}

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                disabled={!result.dataUrl && !result.savedPath}
                onClick={() => void handleCopy()}
                className="inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 px-2.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold hover:opacity-95 disabled:opacity-45"
              >
                {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                <span>{copied ? t('common.copied') : t('screenshot.copy')}</span>
              </button>
              {result.savedPath && (
                <button
                  type="button"
                  title={t('downloads.showInFolder')}
                  aria-label={t('downloads.showInFolder')}
                  onClick={() => void handleShowInFolder()}
                  className="aether-btn-secondary px-2.5 py-1.5 rounded-[10px]"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                </button>
              )}
              {result.dataUrl && (
                <button
                  type="button"
                  onClick={handleDownload}
                  className="aether-btn-secondary px-3 py-1.5 text-[11.5px] rounded-[10px]"
                >
                  <Download className="w-3.5 h-3.5" />
                  PNG
                </button>
              )}
            </div>
          </div>
        )}
      </div>
    </AnchoredPopover>
  );
};
