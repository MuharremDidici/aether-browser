import React from 'react';
import { AlertCircle, X } from 'lucide-react';

interface AiPanelAlertsProps {
  confirmClear: boolean;
  needsKey: boolean;
  needsEndpoint: boolean;
  errorBanner: string | null;
  stoppedNotice: boolean;
  onConfirmClear: () => void;
  onCancelClear: () => void;
  onOpenAiSettings: () => void;
  onDismissError: () => void;
  onDismissStopped: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const AiPanelAlerts: React.FC<AiPanelAlertsProps> = ({
  confirmClear,
  needsKey,
  needsEndpoint,
  errorBanner,
  stoppedNotice,
  onConfirmClear,
  onCancelClear,
  onOpenAiSettings,
  onDismissError,
  onDismissStopped,
  t,
}) => (
  <>
    {confirmClear && (
      <div className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption">
        <span className="text-status-danger-fg font-semibold break-words">{t('ai.clearConfirmPrompt')}</span>
        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            onClick={onConfirmClear}
            className="aether-btn-danger min-h-6 inline-flex items-center justify-center py-0.5 px-2 text-caption"
          >
            {t('ai.clear')}
          </button>
          <button
            type="button"
            onClick={onCancelClear}
            className="min-h-6 inline-flex items-center justify-center px-2 py-0.5 rounded-ae-sm bg-tonal-tile text-chrome text-caption font-medium shadow-ae-rest"
          >
            {t('common.cancel')}
          </button>
        </div>
      </div>
    )}
    {needsKey && (
      <button
        type="button"
        onClick={onOpenAiSettings}
        className="w-full text-start px-2.5 py-2 rounded-ae-lg bg-status-warning-bg border border-status-warning-border text-caption font-medium text-status-warning-fg hover:opacity-90 transition-opacity"
      >
        {t('ai.apiKey')} → {t('settings.title')}
      </button>
    )}
    {needsEndpoint && (
      <button
        type="button"
        onClick={onOpenAiSettings}
        className="w-full text-start px-2.5 py-2 rounded-ae-lg bg-status-warning-bg border border-status-warning-border text-caption font-medium text-status-warning-fg hover:opacity-90 transition-opacity"
      >
        {t('ai.endpoint')} → {t('settings.title')}
      </button>
    )}
    {errorBanner && (
      <div
        role="alert"
        className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption text-status-danger-fg"
      >
        <span className="flex items-start gap-1.5 min-w-0">
          <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
          <span className="break-words">{errorBanner}</span>
        </span>
        <button
          type="button"
          aria-label={t('common.dismiss')}
          onClick={onDismissError}
          className="shrink-0 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface"
        >
          <X className="w-3 h-3" />
        </button>
      </div>
    )}
    {stoppedNotice && (
      <div
        role="status"
        className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-ae-lg bg-status-warning-bg border border-status-warning-border text-caption text-status-warning-fg"
      >
        <span className="break-words">{t('ai.stoppedClientNotice')}</span>
        <button
          type="button"
          aria-label={t('common.dismiss')}
          onClick={onDismissStopped}
          className="shrink-0 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface"
        >
          <X className="w-3 h-3" />
        </button>
      </div>
    )}
  </>
);
