import React from 'react';
import { AlertCircle, CheckCircle2, Info, Shield, X } from 'lucide-react';
import { useOverlayCore, useToast, useToastList, type ToastTone } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const ToastContainer: React.FC = React.memo(() => {
  const { toasts } = useToastList();
  const { dismissToast } = useToast();
  const { sidebarPanel } = useOverlayCore();
  const { t } = useI18n();

  if (toasts.length === 0) return null;

  const renderIcon = (tone: ToastTone) => {
    if (tone === 'success') return <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />;
    if (tone === 'shield') return <Shield className="w-3.5 h-3.5 text-accent shrink-0" />;
    if (tone === 'error') return <AlertCircle className="w-3.5 h-3.5 text-[var(--aether-danger-fg)] shrink-0" />;
    return <Info className="w-3.5 h-3.5 text-[var(--aether-info-fg)] shrink-0" />;
  };

  return (
    <div
      aria-live="polite"
      data-sidebar-open={sidebarPanel !== 'none' ? 'true' : 'false'}
      style={{ right: 'calc(var(--aether-sidebar-offset, 0px) + 16px)' }}
      className="fixed bottom-4 z-50 flex flex-col gap-1.5 pointer-events-none max-w-xs"
    >
      {toasts.map((tItem) => (
        <div
          key={tItem.id}
          data-aether-cutout="true"
          data-aether-cutout-persistent="true"
          onClick={() => dismissToast(tItem.id)}
          className={`aether-pop-in surface-popover pointer-events-auto flex items-center gap-2.5 px-3.5 py-2 rounded-xl bg-chrome-surface border text-[12px] font-medium text-chrome cursor-pointer hover:border-accent transition-colors ${
            tItem.tone === 'error'
              ? 'border-[var(--aether-danger-border)]'
              : tItem.tone === 'success'
                ? 'border-[var(--aether-success-border)]'
                : 'border-chrome-strong'
          }`}
        >
          {renderIcon(tItem.tone)}
          <span className="flex-1 leading-snug">{tItem.message}</span>
          <button
            type="button"
            aria-label={t('common.dismiss')}
            onClick={(e) => {
              e.stopPropagation();
              dismissToast(tItem.id);
            }}
            className="p-0.5 rounded text-chrome-muted hover:text-chrome"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      ))}
    </div>
  );
});

ToastContainer.displayName = 'ToastContainer';
