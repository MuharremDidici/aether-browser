import React from 'react';
import { AlertCircle, CheckCircle2, Info, Shield, X } from 'lucide-react';
import { useToast, useToastList, type ToastTone } from '../store/useBrowserStore';

export const ToastContainer: React.FC = () => {
  const { toasts } = useToastList();
  const { dismissToast } = useToast();

  if (toasts.length === 0) return null;

  const renderIcon = (tone: ToastTone) => {
    if (tone === 'success') return <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />;
    if (tone === 'shield') return <Shield className="w-3.5 h-3.5 text-accent shrink-0" />;
    if (tone === 'error') return <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />;
    return <Info className="w-3.5 h-3.5 text-cyan-400 shrink-0" />;
  };

  return (
    <div
      aria-live="polite"
      className="fixed bottom-4 right-4 z-50 flex flex-col gap-1.5 pointer-events-none max-w-xs"
    >
      {toasts.map((t) => (
        <div
          key={t.id}
          data-aether-cutout="true"
          onClick={() => dismissToast(t.id)}
          className={`surface-popover pointer-events-auto flex items-center gap-2 px-3 py-2 rounded-xl bg-chrome-surface border text-[12px] font-medium text-chrome cursor-pointer hover:border-accent ${
            t.tone === 'error' ? 'border-rose-500/50' : 'border-chrome'
          }`}
        >
          {renderIcon(t.tone)}
          <span className="flex-1 leading-snug">{t.message}</span>
          <button
            type="button"
            aria-label="Dismiss notification"
            onClick={(e) => {
              e.stopPropagation();
              dismissToast(t.id);
            }}
            className="p-0.5 rounded text-chrome-muted hover:text-chrome"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      ))}
    </div>
  );
};
