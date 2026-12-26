import React, { useEffect } from 'react';
import { AlertCircle, CheckCircle2, Info, Shield, X } from 'lucide-react';
import { type ToastTone, useSidebarState, useToast, useToastList } from '../store/useBrowserStore';
import { hasActiveFocusTrap } from '../hooks/useFocusTrap';
import { useI18n } from '../i18n';

export const ToastContainer: React.FC = React.memo(() => {
  const { toasts } = useToastList();
  const { dismissToast } = useToast();
  const { sidebarPanel } = useSidebarState();
  const { t } = useI18n();

  useEffect(() => {
    if (toasts.length === 0 || typeof window === 'undefined') return;
    const latestId = toasts[toasts.length - 1]?.id;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || !latestId) return;
      if (hasActiveFocusTrap()) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable)
      ) {
        return;
      }
      e.preventDefault();
      dismissToast(latestId);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [toasts, dismissToast]);

  const renderIcon = (tone: ToastTone) => {
    if (tone === 'success') return <CheckCircle2 className="w-3.5 h-3.5 text-tonal-teal shrink-0" />;
    if (tone === 'shield') return <Shield className="w-3.5 h-3.5 text-tonal-teal shrink-0" />;
    if (tone === 'error') return <AlertCircle className="w-3.5 h-3.5 text-status-danger-fg shrink-0" />;
    return <Info className="w-3.5 h-3.5 text-tonal-indigo shrink-0" />;
  };

  const politeToasts = toasts.filter((item) => item.tone !== 'error');
  const errorToasts = toasts.filter((item) => item.tone === 'error');

  const renderToast = (tItem: (typeof toasts)[number]) => (
    <div
      key={tItem.id}
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      className={`aether-pop-in surface-popover pointer-events-auto flex items-center gap-2.5 px-3.5 py-2.5 rounded-ae-xl bg-tonal-surface-low text-caption font-medium text-chrome transition-colors ${
        tItem.tone === 'error'
          ? 'ring-1 ring-status-danger-border'
          : tItem.tone === 'success' || tItem.tone === 'shield'
            ? 'ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-teal)_30%,transparent)]'
            : ''
      }`}
    >
      {renderIcon(tItem.tone)}
      <span className="flex-1 leading-snug">{tItem.message}</span>
      <button
        type="button"
        aria-label={t('common.dismiss')}
        onClick={() => dismissToast(tItem.id)}
        className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-colors shrink-0"
      >
        <X className="w-3 h-3" />
      </button>
    </div>
  );

  // Keep polite & assertive live regions permanently mounted so assistive tech announces dynamic insertions.
  return (
    <div
      data-sidebar-open={sidebarPanel !== 'none' ? 'true' : 'false'}
      style={{ insetInlineEnd: 'calc(var(--aether-sidebar-offset, 0px) + 16px)' }}
      className="fixed bottom-4 z-toast flex flex-col gap-1.5 pointer-events-none max-w-xs"
    >
      <div role="status" aria-live="polite" className="flex flex-col gap-1.5 empty:hidden">
        {politeToasts.map(renderToast)}
      </div>
      <div
        role="alert"
        aria-live="assertive"
        aria-label={t('toast.errorRegion')}
        className="flex flex-col gap-1.5 empty:hidden"
      >
        {errorToasts.map(renderToast)}
      </div>
    </div>
  );
});

ToastContainer.displayName = 'ToastContainer';
