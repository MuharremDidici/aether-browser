import React, { useCallback, useState } from 'react';
import { Columns2, Copy, ExternalLink, Eye, Loader2, Maximize2, X } from 'lucide-react';
import {
  useApi,
  useOverlayCore,
  useToast,
} from '../store/useBrowserStore';
import { stripTrackingParamsLocal } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getHostname, isSafeNavigationUrl } from '../utils/format';
import { ModalShell } from './ModalShell';

export const GlanceOverlay: React.FC = () => {
  const api = useApi();
  const { glance, closeGlance, promoteGlanceToTab, promoteGlanceToSplit } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);

  const isOpen = Boolean(glance?.open && glance?.url);
  const targetUrl = glance?.url ?? '';
  const safeUrl = isSafeNavigationUrl(targetUrl) ? targetUrl : '';
  const host = safeUrl ? getHostname(safeUrl) : '';

  const handleClose = useCallback(async () => {
    if (busy) return;
    await closeGlance?.();
  }, [busy, closeGlance]);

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
      if (glance?.sourceTabId) {
        copied = await api.tabs.copyCleanUrl(glance.sourceTabId, safeUrl);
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
  }, [safeUrl, glance?.sourceTabId, api, showToast, t]);

  if (!isOpen) return null;

  return (
    <ModalShell
      isOpen={isOpen}
      onClose={() => void handleClose()}
      ariaLabel={t('glance.title')}
      title={glance?.title || host || t('glance.title')}
      subtitle={safeUrl || targetUrl}
      closeLabel={t('glance.close')}
      closeDisabled={busy}
      maxWidthClassName="max-w-3xl"
      scrim={true}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Eye className="w-4 h-4" />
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
            className="btn-ghost h-7 px-2 rounded-lg text-[11px] font-medium gap-1 text-chrome-secondary hover:text-chrome disabled:opacity-45"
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
            className="btn-ghost h-7 px-2 rounded-lg text-[11px] font-medium gap-1 text-chrome-secondary hover:text-chrome disabled:opacity-45"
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
            className="inline-flex items-center gap-1 h-7 px-2.5 rounded-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 disabled:opacity-45"
          >
            <Maximize2 className="w-3.5 h-3.5" />
            <span>{t('glance.expandToTab')}</span>
          </button>
        </div>
      }
      footer={
        <div className="flex items-center justify-between gap-2 text-[11px] text-chrome-muted">
          <span className="truncate">{t('glance.openHint')}</span>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleClose()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11px] font-medium shrink-0"
          >
            <X className="w-3 h-3" />
            <span>{t('glance.close')}</span>
          </button>
        </div>
      }
    >
      <div
        data-aether-glance-frame="true"
        className="p-5 min-h-[300px] flex flex-col justify-between gap-4 bg-[var(--aether-tonal-surface-lowest)]"
      >
        <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome">
          <div className="flex items-center gap-2 min-w-0">
            <ExternalLink className="w-3.5 h-3.5 text-accent shrink-0" />
            <span className="text-[12px] font-mono text-chrome truncate">{safeUrl || targetUrl}</span>
          </div>
          {glance?.loading && (
            <Loader2 className="w-3.5 h-3.5 text-accent animate-spin shrink-0" />
          )}
        </div>

        <div className="flex-1 flex flex-col items-center justify-center text-center py-8 px-4 rounded-xl border border-dashed border-chrome bg-[var(--aether-tonal-surface)]/45">
          <div className="w-11 h-11 rounded-2xl bg-accent-soft text-accent flex items-center justify-center mb-3">
            <Eye className="w-5 h-5" />
          </div>
          <p className="text-[14px] font-semibold text-chrome max-w-md truncate">
            {glance?.title || host || t('glance.title')}
          </p>
          <p className="text-[12px] text-chrome-muted mt-1 max-w-md break-all">
            {host || safeUrl || targetUrl}
          </p>
        </div>
      </div>
    </ModalShell>
  );
};

GlanceOverlay.displayName = 'GlanceOverlay';
