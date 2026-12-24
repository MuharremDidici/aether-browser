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
    if (tone === 'success') return <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />;
    if (tone === 'shield') return <Shield className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />;
    if (tone === 'error') return <AlertCircle className="w-3.5 h-3.5 text-[var(--aether-danger-fg)] shrink-0" />;
    return <Info className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />;
  };

  const politeToasts = toasts.filter((item) => item.tone !== 'error');
  const errorToasts = toasts.filter((item) => item.tone === 'error');

  const renderToast = (tItem: (typeof toasts)[number]) => (
    <div
      key={tItem.id}
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      onClick={() => dismissToast(tItem.id)}
      className={`aether-pop-in surface-popover pointer-events-auto flex items-center gap-2.5 px-3.5 py-2.5 rounded-ae-xl bg-[var(--aether-tonal-surface-low)] text-caption font-medium text-chrome cursor-pointer hover:bg-tonal-tile transition-colors ${
        tItem.tone === 'error'
          ? 'ring-1 ring-[var(--aether-danger-border)]'
          : tItem.tone === 'success' || tItem.tone === 'shield'
            ? 'ring-1 ring-[var(--aether-tonal-teal)]/30'
            : ''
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
        className="p-0.5 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
      >
        <X className="w-3 h-3" />
      </button>
    </div>
  );

  return (
    <div
      data-sidebar-open={sidebarPanel !== 'none' ? 'true' : 'false'}
      style={{ insetInlineEnd: 'calc(var(--aether-sidebar-offset, 0px) + 16px)' }}
      className="fixed bottom-4 z-toast flex flex-col gap-1.5 pointer-events-none max-w-xs"
    >
      {politeToasts.length > 0 && (
        <div role="status" aria-live="polite" className="flex flex-col gap-1.5">
          {politeToasts.map(renderToast)}
        </div>
      )}
      {errorToasts.length > 0 && (
        <div
          role="alert"
          aria-live="assertive"
          aria-label={t('toast.errorRegion')}
          className="flex flex-col gap-1.5"
        >
          {errorToasts.map(renderToast)}
        </div>
      )}
    </div>
  );
});

ToastContainer.displayName = 'ToastContainer';
