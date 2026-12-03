import React, { useEffect, useState } from 'react';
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
import type { PermissionType } from '@shared/security-types';
import { usePermissionPrompt } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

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
  const { t } = useI18n();
  const [remember, setRemember] = useState(true);

  useEffect(() => {
    setRemember(true);
  }, [currentPrompt?.requestId]);

  useEffect(() => {
    if (!currentPrompt) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        void respondPermissionPrompt('deny', false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [currentPrompt, respondPermissionPrompt]);

  if (!currentPrompt) return null;

  const { label, icon } = getPermissionMeta(currentPrompt.permission, t);

  return (
    <div
      role="dialog"
      aria-label={t('permissions.promptTitle')}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      className="surface-popover fixed top-[calc(var(--aether-chrome-top)+8px)] left-4 z-40 w-[340px] max-w-[calc(100vw-32px)] rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3 text-chrome"
    >
      <div className="flex items-start gap-2.5">
        <div className="w-8 h-8 rounded-xl bg-accent-soft text-accent flex items-center justify-center shrink-0">
          {icon}
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="text-[13px] font-semibold truncate">
              {t('permissions.promptTitle')}
            </span>
            {pendingCount > 1 && (
              <span
                title={t('permissions.pendingCount', { count: pendingCount })}
                className="px-1.5 py-0.5 rounded-full bg-accent-soft text-accent text-[10px] font-semibold tabular-nums shrink-0"
              >
                1 / {pendingCount}
              </span>
            )}
          </div>
          <div className="text-[11px] text-chrome-muted font-mono truncate">
            {currentPrompt.origin}
          </div>
        </div>
        <button
          type="button"
          aria-label={t('permissions.deny')}
          onClick={() => void respondPermissionPrompt('deny', false)}
          className="btn-ghost p-1 shrink-0"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[12px] font-medium">
        <span className="text-accent shrink-0">{icon}</span>
        <span className="truncate">{label}</span>
      </div>

      <label className="flex items-center gap-2 text-[12px] text-chrome-muted cursor-pointer select-none">
        <input
          type="checkbox"
          checked={remember}
          onChange={(e) => setRemember(e.target.checked)}
          className="rounded border-chrome accent-[var(--aether-accent)]"
        />
        <span>{t('permissions.rememberChoice')}</span>
      </label>

      <div className="flex items-center justify-end gap-2 pt-0.5">
        <button
          type="button"
          onClick={() => void respondPermissionPrompt('deny', remember)}
          className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome"
        >
          {t('permissions.deny')}
        </button>
        <button
          type="button"
          onClick={() => void respondPermissionPrompt('allow', remember)}
          className="px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold"
        >
          {t('permissions.allow')}
        </button>
      </div>
    </div>
  );
};
