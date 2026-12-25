import React, { useCallback, useState } from 'react';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { useI18n } from '../i18n';

export interface ChromeErrorBoundaryProps {
  children: React.ReactNode;
  scope?: string;
  resetKey?: string;
  onReset?: () => void;
}

/**
 * Localized ErrorBoundary wrapper for lazy chrome bars and overlay groups (FE-03).
 * Retries locally without forcing a full shell reload.
 */
export const ChromeErrorBoundary: React.FC<ChromeErrorBoundaryProps> = ({
  children,
  scope,
  resetKey,
  onReset,
}) => {
  const { t } = useI18n();
  const [attempt, setAttempt] = useState(0);

  const handleReset = useCallback(() => {
    setAttempt((n) => n + 1);
    onReset?.();
  }, [onReset]);

  return (
    <ErrorBoundary
      key={`${scope ?? 'chrome'}-${resetKey ?? ''}-${attempt}`}
      title={t('error.genericTitle')}
      description={t('error.genericDesc')}
      reloadLabel={t('toolbar.reload')}
      onReset={handleReset}
    >
      {children}
    </ErrorBoundary>
  );
};
