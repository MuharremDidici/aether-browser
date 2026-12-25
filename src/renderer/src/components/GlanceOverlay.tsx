import React, { useCallback, useEffect, useState } from 'react';
import {
  Columns2,
  Copy,
  ExternalLink,
  Eye,
  Loader2,
  Lock,
  Maximize2,
  ShieldAlert,
  X,
} from 'lucide-react';
import { useApi, useGlanceState, useToast } from '../store/useBrowserStore';
import { isNativeRustBridgeAvailable, stripTrackingParamsLocal } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getHostname, isSafeNavigationUrl } from '../utils/format';
import { ModalShell } from './ModalShell';

interface NormalizedGlanceView {
  open: boolean;
  url: string;
  title: string;
  sourceTabId: string | null;
  faviconUrl: string | null;
  loading: boolean;
}

function isSafeFaviconUrl(raw: string): boolean {
  const lower = raw.trim().toLowerCase();
  return (
    lower.startsWith('https://') ||
    lower.startsWith('http://') ||
    lower.startsWith('data:image/png;') ||
    lower.startsWith('data:image/jpeg;') ||
    lower.startsWith('data:image/webp;')
  );
}

/** Supports both frontend `GlanceState` (`open`, `sourceTabId`) and Rust `ipc_v4.rs` (`isOpen`, `parentTabId`, `faviconUrl`). */
function normalizeGlanceView(raw: unknown): NormalizedGlanceView {
  if (!raw || typeof raw !== 'object') {
    return { open: false, url: '', title: '', sourceTabId: null, faviconUrl: null, loading: false };
  }
  const rec = raw as Record<string, unknown>;
  const openFlag = rec.open === true || rec.isOpen === true;
  const url = typeof rec.url === 'string' ? rec.url.trim() : '';
  const title = typeof rec.title === 'string' ? rec.title.trim() : '';
  const sourceTabId =
    typeof rec.sourceTabId === 'string' && rec.sourceTabId
      ? rec.sourceTabId
      : typeof rec.parentTabId === 'string' && rec.parentTabId
        ? rec.parentTabId
        : null;
  const rawFav = typeof rec.faviconUrl === 'string' ? rec.faviconUrl.trim() : '';
  const faviconUrl = rawFav && isSafeFaviconUrl(rawFav) ? rawFav : null;
  return {
    open: openFlag && url.length > 0,
    url,
    title,
    sourceTabId,
    faviconUrl,
    loading: rec.loading === true,
  };
}

export const GlanceOverlay: React.FC = () => {
  const api = useApi();
  const { glance, closeGlance, promoteGlanceToTab, promoteGlanceToSplit } = useGlanceState();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);

  const view = normalizeGlanceView(glance);
  const isOpen = view.open;
  const targetUrl = view.url;
  const safeUrl = isSafeNavigationUrl(targetUrl) ? targetUrl : '';
  const isHttps = safeUrl.toLowerCase().startsWith('https://');
  const host = safeUrl ? getHostname(safeUrl) : '';
  const isNativeStage = isNativeRustBridgeAvailable() && Boolean(safeUrl);

  useEffect(() => {
    if (!isOpen || typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    const raf = window.requestAnimationFrame(() => {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts-now'));
    });
    return () => {
      window.cancelAnimationFrame(raf);
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    };
  }, [isOpen, safeUrl, view.loading]);

  const handleClose = useCallback(async () => {
    if (busy) return;
    try {
      if (closeGlance) {
        await closeGlance();
      } else {
        await api.glance?.close();
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [busy, closeGlance, api, showToast, t]);

  const handleExpandToTab = useCallback(async () => {
    if (busy || !safeUrl) return;
    setBusy(true);
    try {
      if (promoteGlanceToTab) {
        await promoteGlanceToTab();
      } else {
        await api.glance?.promoteToTab();
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  }, [busy, safeUrl, promoteGlanceToTab, api, showToast, t]);

  const handleOpenInSplit = useCallback(async () => {
    if (busy || !safeUrl) return;
    setBusy(true);
    try {
      if (promoteGlanceToSplit) {
        await promoteGlanceToSplit();
      } else {
        await api.glance?.promoteToSplit();
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  }, [busy, safeUrl, promoteGlanceToSplit, api, showToast, t]);

  const handleCopyCleanUrl = useCallback(async () => {
    if (!safeUrl) return;
    try {
      let copied = '';
      if (view.sourceTabId) {
        copied = await api.tabs.copyCleanUrl(view.sourceTabId, safeUrl);
      }
      if (!copied) {
        copied = stripTrackingParamsLocal(safeUrl);
        if (copied && typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(copied);
        }
      }
      showToast(copied ? t('qr.copiedClean') : t('common.actionFailed'), copied ? 'success' : 'error');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [safeUrl, view.sourceTabId, api, showToast, t]);

  if (!isOpen) return null;

  return (
    <ModalShell
      isOpen={isOpen}
      onClose={() => void handleClose()}
      ariaLabel={t('glance.title')}
      title={view.title || host || t('glance.title')}
      subtitle={safeUrl || targetUrl}
      closeLabel={t('glance.close')}
      closeDisabled={busy}
      maxWidthClassName="max-w-3xl"
      scrim={true}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center overflow-hidden">
          {view.faviconUrl ? (
            <img
              src={view.faviconUrl}
              alt=""
              className="w-4 h-4 object-contain"
              referrerPolicy="no-referrer"
            />
          ) : (
            <Eye className="w-4 h-4" />
          )}
        </div>
      }
      headerExtra={
        <div className="flex items-center gap-1">
          <button
            type="button"
            disabled={busy || !safeUrl}
            onClick={() => void handleCopyCleanUrl()}
            title={t('qr.copyClean')}
            aria-label={t('qr.copyClean')}
            className="btn-ghost h-7 px-2 rounded-ae-md text-micro font-medium gap-1 text-chrome-secondary hover:text-chrome disabled:opacity-45"
          >
            <Copy className="w-3.5 h-3.5" />
            <span className="hidden sm:inline">{t('qr.copyClean')}</span>
          </button>
          <button
            type="button"
            disabled={busy || !safeUrl}
            onClick={() => void handleOpenInSplit()}
            title={t('glance.openInSplit')}
            aria-label={t('glance.openInSplit')}
            className="btn-ghost h-7 px-2 rounded-ae-md text-micro font-medium gap-1 text-chrome-secondary hover:text-chrome disabled:opacity-45"
          >
            <Columns2 className="w-3.5 h-3.5" />
            <span className="hidden sm:inline">{t('glance.openInSplit')}</span>
          </button>
          <button
            type="button"
            disabled={busy || !safeUrl}
            onClick={() => void handleExpandToTab()}
            title={t('glance.expandToTab')}
            aria-label={t('glance.expandToTab')}
            className="aether-btn-primary h-7 px-2.5 rounded-ae-md text-micro gap-1"
          >
            <Maximize2 className="w-3.5 h-3.5" />
            <span>{t('glance.expandToTab')}</span>
          </button>
        </div>
      }
      footer={
        <div className="flex items-center justify-between gap-2 text-micro text-chrome-muted">
          <span className="truncate">{t('glance.openHint')}</span>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleClose()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-micro font-medium shrink-0 transition-colors duration-ae-micro ease-ae-out"
          >
            <X className="w-3 h-3" />
            <span>{t('glance.close')}</span>
          </button>
        </div>
      }
    >
      <div
        data-aether-glance-frame="true"
        data-glance-native={isNativeStage ? 'true' : 'false'}
        className={`min-h-[300px] flex flex-col justify-between gap-4 ${
          isNativeStage ? 'p-3 bg-transparent' : 'p-5 bg-tonal-surface-lowest'
        }`}
      >
        {isNativeStage ? (
          view.loading ? (
            <div className="flex-1 flex flex-col items-center justify-center text-center py-8 px-4 gap-2 text-caption text-chrome-muted">
              <Loader2 className="w-4 h-4 text-accent animate-spin motion-reduce:animate-none shrink-0" />
              <span>{t('glance.loading')}</span>
            </div>
          ) : null
        ) : (
          <>
            <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-xl bg-tonal-surface border border-chrome">
              <div className="flex items-center gap-2 min-w-0">
                {!safeUrl ? (
                  <ShieldAlert className="w-3.5 h-3.5 text-status-danger-fg shrink-0" />
                ) : isHttps ? (
                  <Lock className="w-3.5 h-3.5 text-tonal-teal shrink-0" />
                ) : (
                  <ExternalLink className="w-3.5 h-3.5 text-accent shrink-0" />
                )}
                <span className="text-caption font-mono text-chrome truncate">
                  {safeUrl || targetUrl}
                </span>
              </div>
              {view.loading && (
                <Loader2 className="w-3.5 h-3.5 text-accent animate-spin motion-reduce:animate-none shrink-0" />
              )}
            </div>

            <div className="flex-1 flex flex-col items-center justify-center text-center py-8 px-4 rounded-ae-xl bg-tonal-surface/65">
              <div
                className={`w-11 h-11 rounded-ae-xl flex items-center justify-center mb-3 ${
                  safeUrl
                    ? 'bg-accent-soft text-accent'
                    : 'bg-status-danger-bg text-status-danger-fg'
                }`}
              >
                {safeUrl ? <Eye className="w-5 h-5" /> : <ShieldAlert className="w-5 h-5" />}
              </div>
              <p className="text-subhead font-semibold text-chrome max-w-md truncate">
                {safeUrl ? view.title || host || t('glance.title') : t('glance.unsafeUrl')}
              </p>
              <p className="text-caption text-chrome-muted mt-1 max-w-md break-all">
                {safeUrl ? host || safeUrl : targetUrl}
              </p>
              {safeUrl && (
                <p className="text-micro text-chrome-muted mt-3 max-w-md">
                  {view.loading ? t('glance.loading') : t('glance.previewNote')}
                </p>
              )}
            </div>
          </>
        )}
      </div>
    </ModalShell>
  );
};

GlanceOverlay.displayName = 'GlanceOverlay';
