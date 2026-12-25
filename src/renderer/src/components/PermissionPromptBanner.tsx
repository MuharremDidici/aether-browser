import React, { useCallback, useEffect, useId, useState } from 'react';
import {
  Bell,
  Camera,
  Clipboard,
  ExternalLink,
  MapPin,
  Maximize2,
  Mic,
  MousePointer,
  Music,
  ShieldQuestion,
  Usb,
  Volume2,
  X,
} from 'lucide-react';
import type { PermissionDecision, PermissionType } from '@shared/security-types';
import { usePermissionPrompt, usePopoverState } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { Checkbox } from './Checkbox';

function getPermissionMeta(
  permission: PermissionType | string,
  t: (key: string) => string
): { label: string; icon: React.ReactNode } {
  const iconClass = 'w-4 h-4 shrink-0';
  switch (permission) {
    case 'camera':
      return { label: t('siteInfo.camera'), icon: <Camera className={iconClass} /> };
    case 'microphone':
      return { label: t('siteInfo.microphone'), icon: <Mic className={iconClass} /> };
    case 'geolocation':
      return { label: t('siteInfo.location'), icon: <MapPin className={iconClass} /> };
    case 'notifications':
      return { label: t('siteInfo.notifications'), icon: <Bell className={iconClass} /> };
    case 'clipboard-read':
      return { label: t('siteInfo.clipboard'), icon: <Clipboard className={iconClass} /> };
    case 'clipboard-sanitized-write':
      return { label: t('permissions.clipboardWrite'), icon: <Clipboard className={iconClass} /> };
    case 'openExternal':
      return { label: t('siteInfo.externalApps'), icon: <ExternalLink className={iconClass} /> };
    case 'media':
      return { label: t('media.title'), icon: <Volume2 className={iconClass} /> };
    case 'midi':
      return { label: t('permissions.midi'), icon: <Music className={iconClass} /> };
    case 'usb':
      return { label: t('permissions.usb'), icon: <Usb className={iconClass} /> };
    case 'serial':
      return { label: t('permissions.serial'), icon: <Usb className={iconClass} /> };
    case 'hid':
      return { label: t('permissions.hid'), icon: <Usb className={iconClass} /> };
    case 'pointerLock':
      return { label: t('permissions.pointerLock'), icon: <MousePointer className={iconClass} /> };
    case 'fullscreen':
      return { label: t('permissions.fullscreen'), icon: <Maximize2 className={iconClass} /> };
    default:
      return { label: String(permission), icon: <ShieldQuestion className={iconClass} /> };
  }
}

export const PermissionPromptBanner: React.FC = () => {
  const { currentPrompt, pendingCount, respondPermissionPrompt } = usePermissionPrompt();
  const { activePopover } = usePopoverState();
  const { t } = useI18n();
  const [remember, setRemember] = useState(false);
  const [busy, setBusy] = useState(false);
  const titleId = useId();
  const descId = useId();

  useEffect(() => {
    setRemember(false);
    setBusy(false);
  }, [currentPrompt?.requestId]);

  const handleRespond = useCallback(
    async (decision: PermissionDecision, rememberChoice: boolean) => {
      if (busy) return;
      setBusy(true);
      try {
        await respondPermissionPrompt(decision, rememberChoice);
      } finally {
        setBusy(false);
      }
    },
    [busy, respondPermissionPrompt]
  );

  useEffect(() => {
    if (!currentPrompt || typeof window === 'undefined') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && activePopover === 'none' && !busy) {
        e.preventDefault();
        void handleRespond('deny', false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [currentPrompt, activePopover, busy, handleRespond]);

  if (!currentPrompt) return null;

  const { label, icon } = getPermissionMeta(currentPrompt.permission, t);
  const displayLabel =
    currentPrompt.permission === 'openExternal' && currentPrompt.targetAppName
      ? t('permissions.openExternalApp', { app: currentPrompt.targetAppName })
      : label;

  return (
    <div
      role="region"
      aria-live="assertive"
      aria-atomic="true"
      aria-labelledby={titleId}
      aria-describedby={descId}
      data-aether-permission-banner="true"
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      className="aether-pop-in surface-popover fixed top-[calc(var(--aether-chrome-top)+8px)] start-[calc(var(--aether-left-offset,0px)+16px)] z-popover w-[340px] max-w-[calc(100vw-var(--aether-left-offset,0px)-var(--aether-sidebar-offset,0px)-32px)] rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-3 text-chrome"
    >
      <div className="flex items-start gap-2.5">
        <div className="w-8 h-8 rounded-ae-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
          {icon}
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span id={titleId} className="font-display text-body font-semibold truncate">
              {t('permissions.promptTitle')}
            </span>
            {pendingCount > 1 && (
              <span
                title={t('permissions.pendingCount', { count: pendingCount })}
                className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-micro font-semibold tabular-nums shrink-0"
              >
                1 / {pendingCount}
              </span>
            )}
          </div>
          <div id={descId} className="text-micro text-chrome-muted font-mono truncate">
            {currentPrompt.origin} — {displayLabel}
          </div>
        </div>
        <button
          type="button"
          disabled={busy}
          aria-label={t('permissions.deny')}
          onClick={() => void handleRespond('deny', false)}
          className="btn-ghost min-w-6 min-h-6 w-6 h-6 inline-flex items-center justify-center rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] shrink-0 disabled:opacity-45"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption font-medium">
        <span className="truncate">{displayLabel}</span>
        {currentPrompt.permission === 'openExternal' && currentPrompt.protocolScheme && (
          <span className="px-1.5 py-0.5 rounded-ae-md bg-[var(--aether-tonal-surface)] text-chrome-muted font-mono text-micro shrink-0">
            {currentPrompt.protocolScheme}://
          </span>
        )}
      </div>

      <Checkbox
        checked={remember}
        onChange={setRemember}
        disabled={busy}
        label={t('permissions.rememberChoice')}
      />

      <div className="flex items-center justify-end gap-2 pt-0.5">
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleRespond('deny', remember)}
          className="px-3 py-1.5 rounded-ae-xl bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-caption font-medium text-chrome disabled:opacity-45 disabled:cursor-not-allowed transition-colors"
        >
          {t('permissions.deny')}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleRespond('allow', remember)}
          className="px-3.5 py-1.5 rounded-ae-xl bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-caption font-semibold disabled:opacity-45 disabled:cursor-not-allowed transition-opacity"
        >
          {t('permissions.allow')}
        </button>
      </div>
    </div>
  );
};
